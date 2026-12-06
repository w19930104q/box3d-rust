use super::*;
use box3d_rust::body::create_body;
use box3d_rust::compound::{
    create_compound, CompoundCapsuleDef, CompoundDef, CompoundHullDef, CompoundMeshDef,
    CompoundSphereDef,
};
use box3d_rust::geometry::{default_surface_material, Capsule, Sphere};
use box3d_rust::hull::make_box_hull;
use box3d_rust::math_functions::{
    make_quat_from_axis_angle, Pos, Transform, Vec3, QUAT_IDENTITY, VEC3_AXIS_Y, VEC3_ZERO,
};
use box3d_rust::mesh::create_box_mesh;
use box3d_rust::recording::Recording;
use box3d_rust::shape::{create_baked_compound_shape, create_sphere_shape};
use box3d_rust::types::{default_body_def, default_shape_def, default_world_def, BodyType};
use box3d_rust::world::{world_start_recording, world_stop_recording, World};

#[derive(Debug, PartialEq)]
struct GeometryRecord {
    ordinal: i32,
    kind: i32,
    center: Vec3,
    center2: Vec3,
    radius: f32,
    float_count: usize,
    first_vertex: (f32, f32, f32),
}

fn parse_geometry_records(buf: &[f32]) -> Vec<GeometryRecord> {
    const KIND_TRI: i32 = RKIND_TRI as i32;
    const KIND_SPHERE: i32 = RKIND_SPHERE as i32;
    const KIND_CAPSULE: i32 = RKIND_CAPSULE as i32;

    let mut records = Vec::new();
    let mut i = 0;
    while i + 1 < buf.len() {
        let ordinal = buf[i] as i32;
        let kind = buf[i + 1] as i32;
        i += 2;
        match kind {
            KIND_SPHERE => {
                records.push(GeometryRecord {
                    ordinal,
                    kind,
                    center: Vec3 {
                        x: buf[i],
                        y: buf[i + 1],
                        z: buf[i + 2],
                    },
                    radius: buf[i + 3],
                    center2: VEC3_ZERO,
                    float_count: 0,
                    first_vertex: (0.0, 0.0, 0.0),
                });
                i += 4;
            }
            KIND_CAPSULE => {
                let center = Vec3 {
                    x: buf[i],
                    y: buf[i + 1],
                    z: buf[i + 2],
                };
                let center2 = Vec3 {
                    x: buf[i + 3],
                    y: buf[i + 4],
                    z: buf[i + 5],
                };
                let radius = buf[i + 6];
                records.push(GeometryRecord {
                    ordinal,
                    kind,
                    center,
                    center2,
                    radius,
                    float_count: 0,
                    first_vertex: (0.0, 0.0, 0.0),
                });
                i += 7;
            }
            KIND_TRI => {
                let float_count = buf[i] as usize;
                let first_vertex = (buf[i + 1], buf[i + 2], buf[i + 3]);
                records.push(GeometryRecord {
                    ordinal,
                    kind,
                    center: VEC3_ZERO,
                    center2: VEC3_ZERO,
                    radius: 0.0,
                    float_count,
                    first_vertex,
                });
                i += 1 + float_count;
            }
            other => panic!("unexpected replay geometry kind {other}"),
        }
    }
    records
}

#[test]
fn compound_children_render_with_styles_alongside_plain_rigid_body() {
    let material = default_surface_material();
    let hull = make_box_hull(1.0, 1.0, 1.0);
    let hull_transform = Transform {
        p: Vec3 {
            x: 2.0,
            y: 3.0,
            z: 4.0,
        },
        q: QUAT_IDENTITY,
    };
    let compound_sphere = Sphere {
        center: Vec3 {
            x: -1.0,
            y: 0.0,
            z: 0.0,
        },
        radius: 0.25,
    };
    let compound_capsule = Capsule {
        center1: Vec3 {
            x: 0.0,
            y: 1.0,
            z: 0.0,
        },
        center2: Vec3 {
            x: 0.0,
            y: 2.0,
            z: 0.0,
        },
        radius: 0.1,
    };
    let mesh = create_box_mesh(
        VEC3_ZERO,
        Vec3 {
            x: 0.25,
            y: 0.25,
            z: 0.25,
        },
        false,
    )
    .expect("box mesh");
    let compound = create_compound(&CompoundDef {
        capsules: &[CompoundCapsuleDef {
            capsule: compound_capsule,
            material,
        }],
        hulls: &[CompoundHullDef {
            hull: &hull.base,
            transform: hull_transform,
            material,
        }],
        spheres: &[CompoundSphereDef {
            sphere: compound_sphere,
            material,
        }],
        meshes: &[CompoundMeshDef {
            mesh_data: &mesh,
            transform: Transform {
                p: Vec3 {
                    x: 0.0,
                    y: -2.0,
                    z: 0.0,
                },
                q: make_quat_from_axis_angle(VEC3_AXIS_Y, std::f32::consts::FRAC_PI_2),
            },
            scale: Vec3 {
                x: 1.0,
                y: 1.0,
                z: 1.0,
            },
            materials: &[material],
        }],
    })
    .expect("compound");

    let mut world = World::new(&default_world_def());
    world_start_recording(&mut world, Recording::new(0));

    let mut compound_body_def = default_body_def();
    compound_body_def.type_ = BodyType::Static;
    compound_body_def.position = Pos {
        x: 10.0 as _,
        y: 0.0 as _,
        z: 0.0 as _,
    };
    let compound_body = create_body(&mut world, &compound_body_def);
    create_baked_compound_shape(&mut world, compound_body, &default_shape_def(), &compound);

    let mut plain_body_def = default_body_def();
    plain_body_def.type_ = BodyType::Dynamic;
    plain_body_def.position = Pos {
        x: 0.0 as _,
        y: 5.0 as _,
        z: 0.0 as _,
    };
    let plain_body = create_body(&mut world, &plain_body_def);
    create_sphere_shape(
        &mut world,
        plain_body,
        &default_shape_def(),
        &Sphere {
            center: VEC3_ZERO,
            radius: 0.5,
        },
    );
    world.step(1.0 / 60.0, 4);

    let recording = world_stop_recording(&mut world).expect("recording");
    let loaded = replay_load(recording.data());
    assert!(loaded, "replay must load the recording");
    while replay_frame() < replay_frame_count() {
        replay_step();
    }
    assert_eq!(replay_body_count(), 2);
    let raw_geometry = replay_scene_geometry();
    let records = parse_geometry_records(&raw_geometry);
    assert_eq!(
        records.len(),
        5,
        "compound capsule, hull, mesh, and sphere plus plain sphere"
    );
    assert_eq!(records[0].ordinal, 0);
    assert_eq!(records[0].kind, RKIND_CAPSULE as i32);
    assert_eq!(records[0].center, compound_capsule.center1);
    assert_eq!(records[0].center2, compound_capsule.center2);
    assert_eq!(records[0].radius, compound_capsule.radius);
    assert_eq!(records[1].ordinal, 0);
    assert_eq!(records[1].kind, RKIND_TRI as i32);
    let tri_count = records[1].float_count / 9;
    assert!(tri_count > 0);
    let first_baked_vertex = records[1].first_vertex;
    assert!(
        [
            (1.0, 2.0, 3.0),
            (1.0, 2.0, 5.0),
            (1.0, 4.0, 3.0),
            (1.0, 4.0, 5.0),
            (3.0, 2.0, 3.0),
            (3.0, 2.0, 5.0),
            (3.0, 4.0, 3.0),
            (3.0, 4.0, 5.0),
        ]
        .contains(&first_baked_vertex),
        "hull child transform must be baked into body-local triangle vertices: {first_baked_vertex:?}"
    );
    assert_eq!(records[2].ordinal, 0);
    assert_eq!(records[2].kind, RKIND_TRI as i32);
    assert_eq!(records[3].ordinal, 0);
    assert_eq!(records[3].kind, RKIND_SPHERE as i32);
    assert_eq!(records[3].center, compound_sphere.center);
    assert_eq!(records[3].radius, compound_sphere.radius);
    assert_eq!(records[4].ordinal, 1);
    assert_eq!(records[4].kind, RKIND_SPHERE as i32);

    let mesh_float_count = records[2].float_count;
    assert_eq!(mesh_float_count % 9, 0);
    assert!(mesh_float_count > 0);
    let first_mesh_vertex = records[2].first_vertex;
    let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
    assert!(
        [
            (-0.25, -2.25, 0.25),
            (-0.25, -2.25, -0.25),
            (-0.25, -1.75, 0.25),
            (-0.25, -1.75, -0.25),
            (0.25, -2.25, 0.25),
            (0.25, -2.25, -0.25),
            (0.25, -1.75, 0.25),
            (0.25, -1.75, -0.25),
        ]
        .iter()
        .any(|(x, y, z)| {
            close(first_mesh_vertex.0, *x)
                && close(first_mesh_vertex.1, *y)
                && close(first_mesh_vertex.2, *z)
        }),
        "mesh child rotation, transform, and scale must be baked: {first_mesh_vertex:?}"
    );

    let styles = replay_shape_styles();
    assert_eq!(styles.len(), records.len());
    assert_ne!(styles[0], 0, "compound children receive engine style");
    assert_eq!(styles[0], styles[3], "compound children share parent style");
    assert_ne!(styles[4], 0, "plain rigid body keeps engine style");
    replay_unload();
}
