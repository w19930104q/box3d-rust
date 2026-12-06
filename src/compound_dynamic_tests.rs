//! Regression coverage for baked compounds on dynamic/kinematic bodies.
//!
//! The pinned C implementation treats baked compounds as static-only. The product
//! extension keeps the serialized compound representation and query kernels unchanged
//! while wiring the same shape into dynamic mass, broad-phase expansion, and contacts.
//!
//! SPDX-FileCopyrightText: 2026 Erin Catto
//! SPDX-License-Identifier: MIT

use crate::body::{
    body_get_contact_capacity, body_get_contact_data, body_get_position, create_body,
};
use crate::compound::{
    create_compound, CompoundDef, CompoundHullDef, CompoundMeshDef, CompoundSphereDef,
};
use crate::geometry::{compute_sphere_mass, default_surface_material, Sphere};
use crate::hull::make_box_hull;
use crate::math_functions::{
    length, Pos, Transform, Vec3, QUAT_IDENTITY, TRANSFORM_IDENTITY, VEC3_ONE, VEC3_ZERO,
};
use crate::mesh::create_box_mesh;
use crate::recording::{clone_world_via_snapshot, hash_world_state};
use crate::shape::{
    create_baked_compound_shape, create_hull_shape, create_sphere_shape, shape_compute_mass_data,
};
use crate::types::{default_body_def, default_shape_def, default_world_def, BodyType};
use crate::world::World;

#[test]
fn dynamic_compound_created_directly_has_mass_and_falls() {
    let mut world = World::new(&default_world_def());

    let floor_hull = make_box_hull(10.0, 1.0, 10.0);
    let mut floor_def = default_body_def();
    floor_def.type_ = BodyType::Static;
    floor_def.position = Pos {
        x: 0.0,
        y: -1.0,
        z: 0.0,
    };
    let floor = create_body(&mut world, &floor_def);
    create_hull_shape(&mut world, floor, &default_shape_def(), &floor_hull.base);

    let cube = make_box_hull(0.5, 0.5, 0.5);
    let hulls = [CompoundHullDef {
        hull: &cube.base,
        transform: Transform {
            p: VEC3_ZERO,
            q: QUAT_IDENTITY,
        },
        material: default_surface_material(),
    }];
    let compound = create_compound(&CompoundDef {
        hulls: &hulls,
        ..CompoundDef::default()
    })
    .expect("compound");

    let mut body_def = default_body_def();
    body_def.type_ = BodyType::Dynamic;
    body_def.position = Pos {
        x: 0.0,
        y: 2.5,
        z: 0.0,
    };
    body_def.enable_sleep = false;
    let body = create_body(&mut world, &body_def);

    let mut shape_def = default_shape_def();
    shape_def.density = 1.0;
    let shape_id = create_baked_compound_shape(&mut world, body, &shape_def, &compound);
    assert_ne!(shape_id.index1, 0);
    assert_eq!(crate::body::body_get_mass(&world, body), cube.base.volume);

    let start_y = body_get_position(&world, body).y;
    for _ in 0..20 {
        world.step(1.0 / 60.0, 4);
    }
    assert!(body_get_position(&world, body).y < start_y - 0.3);

    for _ in 0..180 {
        world.step(1.0 / 60.0, 4);
    }
    let y = body_get_position(&world, body).y;
    assert!(
        (y - 0.5).abs() < 0.08,
        "direct dynamic compound rested at y={y}"
    );
}

#[test]
fn dynamic_compound_expands_against_dynamic_sphere_in_self_tree() {
    let mut world_def = default_world_def();
    world_def.gravity = VEC3_ZERO;
    let mut world = World::new(&world_def);

    let cube = make_box_hull(0.5, 0.5, 0.5);
    let hulls = [CompoundHullDef {
        hull: &cube.base,
        transform: Transform {
            p: VEC3_ZERO,
            q: QUAT_IDENTITY,
        },
        material: default_surface_material(),
    }];
    let compound = create_compound(&CompoundDef {
        hulls: &hulls,
        ..CompoundDef::default()
    })
    .expect("compound");

    let mut compound_def = default_body_def();
    compound_def.type_ = BodyType::Dynamic;
    compound_def.enable_sleep = false;
    let compound_body = create_body(&mut world, &compound_def);
    let compound_shape =
        create_baked_compound_shape(&mut world, compound_body, &default_shape_def(), &compound);
    assert_ne!(compound_shape.index1, 0);

    // The sphere overlaps the bottom face of the compound cube by 0.1 m. Both proxies
    // are in the dynamic tree, so this exercises compound expansion in self-pairs.
    let mut sphere_def = default_body_def();
    sphere_def.type_ = BodyType::Dynamic;
    sphere_def.position = Pos {
        x: 0.0,
        y: -0.9,
        z: 0.0,
    };
    sphere_def.enable_sleep = false;
    let sphere_body = create_body(&mut world, &sphere_def);
    let mut sphere_shape_def = default_shape_def();
    sphere_shape_def.density = 1.0;
    let sphere_shape = create_sphere_shape(
        &mut world,
        sphere_body,
        &sphere_shape_def,
        &Sphere {
            center: VEC3_ZERO,
            radius: 0.5,
        },
    );
    assert_ne!(sphere_shape.index1, 0);

    world.step(0.0, 1);

    assert!(
        body_get_contact_capacity(&world, compound_body) > 0,
        "dynamic compound should have a contact edge with the dynamic sphere"
    );
    let contacts = body_get_contact_data(&world, compound_body, 16);
    assert_eq!(
        contacts.len(),
        1,
        "expected one expanded compound child contact"
    );
    let contact = &contacts[0];
    assert!(
        contact.shape_id_a == compound_shape || contact.shape_id_b == compound_shape,
        "contact should reference the baked compound shape: {contact:?}"
    );
    assert!(
        contact.shape_id_a == sphere_shape || contact.shape_id_b == sphere_shape,
        "contact should reference the dynamic sphere shape: {contact:?}"
    );
    assert!(!contact.manifolds.is_empty());
}

#[test]
fn compound_mass_aggregates_offset_children_in_compound_frame() {
    let mut world = World::new(&default_world_def());
    let body = create_body(&mut world, &default_body_def());
    let material = default_surface_material();
    let spheres = [
        CompoundSphereDef {
            sphere: Sphere {
                center: Vec3 {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                },
                radius: 0.5,
            },
            material,
        },
        CompoundSphereDef {
            sphere: Sphere {
                center: Vec3 {
                    x: -1.0,
                    y: 0.0,
                    z: 0.0,
                },
                radius: 0.5,
            },
            material,
        },
    ];
    let compound = create_compound(&CompoundDef {
        spheres: &spheres,
        ..CompoundDef::default()
    })
    .expect("compound");

    let mut shape_def = default_shape_def();
    shape_def.density = 2.0;
    let shape_id = create_baked_compound_shape(&mut world, body, &shape_def, &compound);
    let mass = shape_compute_mass_data(&world, shape_id);

    let child = compute_sphere_mass(
        &Sphere {
            center: Vec3 {
                x: 1.0,
                y: 0.0,
                z: 0.0,
            },
            radius: 0.5,
        },
        2.0,
    );
    assert!((mass.mass - 2.0 * child.mass).abs() < 1e-5);
    assert!(
        length(mass.center) < 1e-6,
        "symmetric children centre at origin: {mass:?}"
    );

    // Each sphere has central y/z inertia 0.4*m*r^2 and its offset parallel-axis
    // contribution is m*1^2 around the y and z axes.
    let expected_yz = 2.0 * (child.inertia.cy.y + child.mass);
    assert!(
        (mass.inertia.cy.y - expected_yz).abs() < 1e-4,
        "aggregate y inertia mismatch: {} vs {expected_yz}",
        mass.inertia.cy.y
    );
    assert!(
        (mass.inertia.cz.z - expected_yz).abs() < 1e-4,
        "aggregate z inertia mismatch: {} vs {expected_yz}",
        mass.inertia.cz.z
    );
    assert!(
        (mass.inertia.cx.x - 2.0 * child.inertia.cx.x).abs() < 1e-4,
        "x inertia should only contain the sphere central inertia because offsets are on x"
    );
}

#[test]
fn dynamic_compound_snapshot_roundtrip_matches_continuation() {
    let mut world = World::new(&default_world_def());

    let floor_hull = make_box_hull(10.0, 1.0, 10.0);
    let mut floor_def = default_body_def();
    floor_def.type_ = BodyType::Static;
    floor_def.position = Pos {
        x: 0.0,
        y: -1.0,
        z: 0.0,
    };
    let floor = create_body(&mut world, &floor_def);
    create_hull_shape(&mut world, floor, &default_shape_def(), &floor_hull.base);

    let cube = make_box_hull(0.5, 0.5, 0.5);
    let hulls = [CompoundHullDef {
        hull: &cube.base,
        transform: Transform {
            p: VEC3_ZERO,
            q: QUAT_IDENTITY,
        },
        material: default_surface_material(),
    }];
    let compound = create_compound(&CompoundDef {
        hulls: &hulls,
        ..CompoundDef::default()
    })
    .expect("compound");

    let mut body_def = default_body_def();
    body_def.type_ = BodyType::Dynamic;
    body_def.position = Pos {
        x: 0.0,
        y: 3.0,
        z: 0.0,
    };
    body_def.enable_sleep = false;
    let body = create_body(&mut world, &body_def);
    let mut shape_def = default_shape_def();
    shape_def.density = 1.0;
    create_baked_compound_shape(&mut world, body, &shape_def, &compound);

    for _ in 0..60 {
        world.step(1.0 / 60.0, 4);
    }

    let snapshot_hash = hash_world_state(&world);
    let mut restored = clone_world_via_snapshot(&world).expect("dynamic compound snapshot");
    assert_eq!(hash_world_state(&restored), snapshot_hash);
    assert_eq!(
        body_get_position(&restored, body),
        body_get_position(&world, body)
    );

    for _ in 0..30 {
        world.step(1.0 / 60.0, 4);
        restored.step(1.0 / 60.0, 4);
    }
    assert_eq!(hash_world_state(&restored), hash_world_state(&world));
}

#[test]
fn mesh_only_compound_gets_aabb_mass_and_falls() {
    let mut world = World::new(&default_world_def());

    let floor_hull = make_box_hull(10.0, 1.0, 10.0);
    let mut floor_def = default_body_def();
    floor_def.type_ = BodyType::Static;
    floor_def.position = Pos {
        x: 0.0,
        y: -1.0,
        z: 0.0,
    };
    let floor = create_body(&mut world, &floor_def);
    create_hull_shape(&mut world, floor, &default_shape_def(), &floor_hull.base);

    // A closed 1 m box mesh whose vertices span [-0.5, 0.5] on every axis.
    let mesh = create_box_mesh(VEC3_ZERO, Vec3::new(0.5, 0.5, 0.5), false).expect("box mesh");
    let material = default_surface_material();
    let meshes = [CompoundMeshDef {
        mesh_data: &mesh,
        transform: TRANSFORM_IDENTITY,
        scale: VEC3_ONE,
        materials: &[material],
    }];
    let compound = create_compound(&CompoundDef {
        meshes: &meshes,
        ..CompoundDef::default()
    })
    .expect("mesh compound");

    let mut body_def = default_body_def();
    body_def.type_ = BodyType::Dynamic;
    body_def.position = Pos {
        x: 0.0,
        y: 2.5,
        z: 0.0,
    };
    body_def.enable_sleep = false;
    let body = create_body(&mut world, &body_def);

    let mut shape_def = default_shape_def();
    shape_def.density = 1.0;
    let shape_id = create_baked_compound_shape(&mut world, body, &shape_def, &compound);
    assert_ne!(shape_id.index1, 0);
    assert!(
        (crate::body::body_get_mass(&world, body) - 1.0).abs() < 1e-5,
        "mesh AABB proxy should give a 1 m^3 compound mass"
    );

    let start_y = body_get_position(&world, body).y;
    for _ in 0..20 {
        world.step(1.0 / 60.0, 4);
    }
    assert!(
        body_get_position(&world, body).y < start_y - 0.3,
        "mesh-only baked compound should fall: start={start_y}, now={}",
        body_get_position(&world, body).y
    );
}
