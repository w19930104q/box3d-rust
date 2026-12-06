//! Mass properties for baked compound shapes.
//!
//! The pinned Box3D reference only creates baked compounds on static bodies, so its
//! per-shape mass dispatch leaves compounds at zero mass. The Rust product now supports
//! switching a baked-compound body to dynamic/kinematic. Each baked child carries its
//! own geometry and local transform; this module sums the child mass tensors in the
//! compound frame and reduces them to one `MassData` about the compound centre of mass.
//!
//! SPDX-FileCopyrightText: 2026 Erin Catto
//! SPDX-License-Identifier: MIT

use super::types::{get_compound_child, ChildGeometry, CompoundData};
use crate::geometry::{compute_capsule_mass, compute_hull_mass, compute_sphere_mass, MassData};
use crate::math_functions::{
    aabb_center, aabb_extents, add_mm, box_inertia, mul_add, mul_sv, rotate_inertia, steiner,
    sub_mm, transform_point, MAT3_ZERO, TRANSFORM_IDENTITY, VEC3_ZERO,
};
use crate::mesh::compute_mesh_aabb;

/// Compute the aggregate mass data of a baked compound using one density for the whole
/// compound shape. Child transforms are applied to both their centres and central
/// inertia tensors before parallel-axis accumulation.
pub(crate) fn compute_compound_mass(compound: &CompoundData, density: f32) -> MassData {
    let child_count =
        compound.capsule_count + compound.hull_count + compound.mesh_count + compound.sphere_count;

    let mut total_mass = 0.0f32;
    let mut centre_sum = VEC3_ZERO;
    let mut inertia_about_compound_origin = MAT3_ZERO;

    for child_index in 0..child_count {
        let child = get_compound_child(compound, child_index);

        let child_mass = match child.geometry {
            ChildGeometry::Capsule(capsule) => compute_capsule_mass(&capsule, density),
            ChildGeometry::Hull(hull) => compute_hull_mass(hull, density),
            ChildGeometry::Sphere(sphere) => compute_sphere_mass(&sphere, density),
            ChildGeometry::Mesh(mesh) => compute_mesh_child_mass(&mesh, density),
        };

        if child_mass.mass == 0.0 {
            continue;
        }

        let child_centre = transform_point(child.transform, child_mass.center);
        let rotated_inertia = rotate_inertia(child.transform.q, child_mass.inertia);
        let inertia_about_origin = add_mm(rotated_inertia, steiner(child_mass.mass, child_centre));

        total_mass += child_mass.mass;
        centre_sum = mul_add(centre_sum, child_mass.mass, child_centre);
        inertia_about_compound_origin = add_mm(inertia_about_compound_origin, inertia_about_origin);
    }

    if total_mass == 0.0 {
        return MassData::default();
    }

    let centre = mul_sv(1.0 / total_mass, centre_sum);
    let inertia_about_centre = sub_mm(inertia_about_compound_origin, steiner(total_mass, centre));

    MassData {
        mass: total_mass,
        center: centre,
        inertia: inertia_about_centre,
    }
}

/// Mass proxy for a baked triangle-mesh child.
///
/// Box3D's mesh path is a collision surface rather than a solid volume kernel, so
/// the port has no triangle-tetrahedron mass function. The mesh's scaled bounds
/// form a conservative solid box: this gives a mesh-only baked compound finite
/// mass and inertia when made dynamic. Collision still uses the exact triangle BVH;
/// only the rigid-body mass properties use this proxy.
fn compute_mesh_child_mass(mesh: &crate::mesh::Mesh<'_>, density: f32) -> MassData {
    if density == 0.0 {
        return MassData::default();
    }

    let aabb = compute_mesh_aabb(mesh.data, TRANSFORM_IDENTITY, mesh.scale);
    let half_extents = aabb_extents(aabb);
    let full_extents = mul_sv(2.0, half_extents);
    let volume = full_extents.x * full_extents.y * full_extents.z;
    if volume <= 0.0 {
        return MassData::default();
    }

    let mass = density * volume;
    MassData {
        mass,
        center: aabb_center(aabb),
        inertia: box_inertia(mass, aabb.lower_bound, aabb.upper_bound),
    }
}
