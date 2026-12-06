//! Regenerate the tracked Replay query-search fixture
//! (`demo/public/recordings/query-sample.b3rec`):
//!
//! ```sh
//! cargo run --example make_query_sample
//! ```
//!
//! The scene runs 120 frames and issues all seven recorded query kinds once per
//! frame, all tagged `query-demo`. The wire format is pointer-width independent;
//! the header's pointer-width byte is rewritten to 4 so the wasm32 browser player
//! accepts the fixture directly. The native Rust test rewrites that byte back to
//! the host width before replaying.

use box3d_rust::body::create_body;
use box3d_rust::distance::make_proxy;
use box3d_rust::geometry::{Capsule, Sphere};
use box3d_rust::hull::make_box_hull;
use box3d_rust::math_functions::{Aabb, Pos, Vec3, VEC3_ZERO};
use box3d_rust::recording::Recording;
use box3d_rust::shape::{create_hull_shape, create_sphere_shape};
use box3d_rust::types::{
    default_body_def, default_query_filter, default_shape_def, default_world_def, BodyType,
};
use box3d_rust::world::{
    world_cast_mover, world_cast_ray, world_cast_ray_closest, world_cast_shape,
    world_collide_mover, world_overlap_aabb, world_overlap_shape, world_set_gravity,
    world_start_recording, world_stop_recording, World,
};

fn world_pos(x: f32, y: f32, z: f32) -> Pos {
    #[cfg(not(feature = "double-precision"))]
    {
        Pos { x, y, z }
    }
    #[cfg(feature = "double-precision")]
    {
        Pos {
            x: x as f64,
            y: y as f64,
            z: z as f64,
        }
    }
}

fn main() {
    let mut world = World::new(&default_world_def());
    world_set_gravity(
        &mut world,
        Vec3 {
            x: 0.0,
            y: -10.0,
            z: 0.0,
        },
    );

    let mut ground_def = default_body_def();
    ground_def.type_ = BodyType::Static;
    let ground_id = create_body(&mut world, &ground_def);
    let ground_box = make_box_hull(20.0, 1.0, 20.0);
    create_hull_shape(
        &mut world,
        ground_id,
        &default_shape_def(),
        &ground_box.base,
    );

    for i in 0..6 {
        let mut body_def = default_body_def();
        body_def.type_ = BodyType::Dynamic;
        body_def.position = world_pos((i as f32 - 2.5) * 1.4, 4.0 + i as f32 * 0.7, 0.0);
        let body_id = create_body(&mut world, &body_def);
        let mut shape_def = default_shape_def();
        shape_def.density = 1.0;
        create_sphere_shape(
            &mut world,
            body_id,
            &shape_def,
            &Sphere {
                center: VEC3_ZERO,
                radius: 0.45,
            },
        );
    }

    world_start_recording(&mut world, Recording::new(0));
    let mut tagged = default_query_filter();
    tagged.id = 20261206;
    tagged.name = "query-demo".to_string();

    for _ in 0..120 {
        let aabb = Aabb {
            lower_bound: Vec3 {
                x: -8.0,
                y: -1.0,
                z: -8.0,
            },
            upper_bound: Vec3 {
                x: 8.0,
                y: 8.0,
                z: 8.0,
            },
        };
        let origin = world_pos(0.0, 7.0, 0.0);
        let translation = Vec3 {
            x: 0.0,
            y: -10.0,
            z: 0.0,
        };
        let proxy = make_proxy(&[VEC3_ZERO], 0.5);
        let mover = Capsule {
            center1: VEC3_ZERO,
            center2: Vec3 {
                x: 0.0,
                y: 1.0,
                z: 0.0,
            },
            radius: 0.3,
        };

        world_overlap_aabb(&world, aabb, &tagged, |_| true);
        world_overlap_shape(&world, origin, &proxy, &tagged, |_| true);
        world_cast_ray(
            &world,
            origin,
            translation,
            &tagged,
            |_id, _p, _n, fraction, _m, _t, _c| fraction,
        );
        world_cast_ray_closest(&world, origin, translation, &tagged);
        world_cast_shape(
            &world,
            origin,
            &proxy,
            translation,
            &tagged,
            |_id, _p, _n, fraction, _m, _t, _c| fraction,
        );
        let mut mover_filter = |_id| true;
        world_cast_mover(
            &world,
            origin,
            &mover,
            translation,
            &tagged,
            Some(&mut mover_filter),
        );
        world_collide_mover(&world, origin, &mover, &tagged, |_, _| true);
        world.step(1.0 / 60.0, 4);
    }

    let recording = world_stop_recording(&mut world).expect("recording active");
    let mut bytes = recording.data().to_vec();
    assert_eq!(bytes[8], std::mem::size_of::<*const ()>() as u8);
    // The browser player is wasm32; the wire format is pointer-width independent.
    bytes[8] = 4;
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("demo/public/recordings/query-sample.b3rec");
    std::fs::write(&output, &bytes).expect("write query sample");
    println!("wrote query-sample.b3rec: {} bytes", bytes.len());
}
