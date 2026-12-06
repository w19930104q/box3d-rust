// Whole-recording query index tests. `include!`d into
// `recording_replay_tests.rs`, so it shares that module's imports.
//
// The index is a static op-stream scan: these tests assert frame association,
// tag resolution, kind/parameter decoding, and search behavior without relying
// on the per-frame player store.

/// The frame-query scene helper records one AABB per frame and optionally a
/// tagged ray on the last frame.
#[test]
fn query_index_frames_tags_and_search() {
    use crate::recording::query_index::QueryKindFilter;
    use crate::recording::query_replay::RecQueryKind;
    use crate::recording::RecPlayer;

    let rec = record_frame_query_scene(12, true);
    assert!(validate_replay(rec.data(), 1));

    let player = RecPlayer::create(rec.data(), 1).expect("player");
    // Creating the player builds the index during load; no frame has stepped.
    assert_eq!(player.get_frame(), 0);

    let index = player.query_index();
    assert_eq!(index.len(), 13);

    let aabbs = index.search("", QueryKindFilter::Kind(RecQueryKind::OverlapAabb), 100);
    assert_eq!(aabbs.total_matches, 12);
    assert_eq!(aabbs.entries.len(), 12);
    assert!(aabbs.entries.iter().all(|e| e.frame >= 1 && e.frame <= 12));

    let tagged = index.search("probe", QueryKindFilter::All, 100);
    assert_eq!(tagged.total_matches, 1);
    let ray = tagged.entries[0];
    assert_eq!(ray.ordinal, 12);
    assert_eq!(ray.frame, 12);
    assert_eq!(ray.frame_sequence, 1);
    assert_eq!(ray.kind, RecQueryKind::CastRay);
    assert_eq!(ray.tag_id, 77);
    assert_eq!(ray.tag_name, "probe");
    assert_eq!(ray.origin, [0.0, 6.0, 0.0]);
    assert_eq!(ray.translation, [0.0, -8.0, 0.0]);
    assert!(ray.recorded_count > 0);

    // Coordinate terms are searchable even when the tag is absent.
    let downward = index.search("-8", QueryKindFilter::All, 100);
    assert_eq!(downward.total_matches, 1);
    assert_eq!(downward.entries[0].ordinal, 12);

    // Chinese kind aliases keep the browser search useful for Chinese users.
    let rays = index.search("射线", QueryKindFilter::All, 100);
    assert_eq!(rays.total_matches, 1);

    let last_frame = index.for_frame(12);
    assert_eq!(last_frame.len(), 2);
    assert_eq!(last_frame[0].kind, RecQueryKind::OverlapAabb);
    assert_eq!(last_frame[1].kind, RecQueryKind::CastRay);

    let markers = index.frame_markers();
    assert_eq!(markers.len(), 12);
    assert_eq!(markers[0].frame, 1);
    assert_eq!(markers[0].count, 1);
    assert_eq!(markers.last().unwrap().frame, 12);
    assert_eq!(markers.last().unwrap().count, 2);

    let expected_key = Recording::hash_query_tag(77, "probe");

    // The indexed frame mapping agrees with the existing seek/frame-query path.
    let mut seek_player = RecPlayer::create(rec.data(), 1).expect("player");
    seek_player.seek_frame(12);
    assert!(!player.has_diverged());
    assert!(!seek_player.has_diverged());
    assert_eq!(seek_player.get_frame(), 12);
    assert_eq!(seek_player.get_frame_query_count(), 2);
    assert_eq!(seek_player.get_frame_query(1).unwrap().key, expected_key);
    assert_eq!(
        seek_player.resolve_tag(expected_key).unwrap().query_name,
        "probe"
    );
}

/// Record all seven query kinds for three frames and decode every request shape.
#[test]
fn query_index_decodes_all_query_kinds() {
    use crate::distance::make_proxy;
    use crate::geometry::Capsule;
    use crate::math_functions::{Aabb, Pos, Vec3, VEC3_ZERO};
    use crate::recording::query_replay::RecQueryKind;
    use crate::recording::RecPlayer;
    use crate::types::default_query_filter;
    use crate::world::{
        world_cast_mover, world_cast_ray, world_cast_ray_closest, world_cast_shape,
        world_collide_mover, world_overlap_aabb, world_overlap_shape,
    };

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
    create_hull_shape(&mut world, ground_id, &default_shape_def(), &ground_box.base);

    world_start_recording(&mut world, Recording::new(0));
    let filter = default_query_filter();

    for _ in 0..3 {
        let origin = Pos {
            x: 0.0,
            y: 6.0,
            z: 0.0,
        };
        let translation = Vec3 {
            x: 0.0,
            y: -8.0,
            z: 0.0,
        };
        let aabb = Aabb {
            lower_bound: Vec3 {
                x: -5.0,
                y: -1.0,
                z: -5.0,
            },
            upper_bound: Vec3 {
                x: 5.0,
                y: 6.0,
                z: 5.0,
            },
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

        world_overlap_aabb(&world, aabb, &filter, |_| true);
        world_overlap_shape(&world, origin, &proxy, &filter, |_| true);
        world_cast_ray(
            &world,
            origin,
            translation,
            &filter,
            |_id, _p, _n, fraction, _m, _t, _c| fraction,
        );
        world_cast_ray_closest(&world, origin, translation, &filter);
        world_cast_shape(
            &world,
            origin,
            &proxy,
            translation,
            &filter,
            |_id, _p, _n, fraction, _m, _t, _c| fraction,
        );
        let mut mover_filter = |_id| true;
        world_cast_mover(
            &world,
            origin,
            &mover,
            translation,
            &filter,
            Some(&mut mover_filter),
        );
        world_collide_mover(&world, origin, &mover, &filter, |_, _| true);
        world.step(1.0 / 60.0, 4);
    }

    let rec = world_stop_recording(&mut world).expect("recording active");
    assert!(validate_replay(rec.data(), 1));
    let player = RecPlayer::create(rec.data(), 1).expect("player");
    let index = player.query_index();

    assert_eq!(index.len(), 21);
    let expected_kinds = [
        RecQueryKind::OverlapAabb,
        RecQueryKind::OverlapShape,
        RecQueryKind::CastRay,
        RecQueryKind::CastRayClosest,
        RecQueryKind::CastShape,
        RecQueryKind::CastMover,
        RecQueryKind::CollideMover,
    ];

    for frame in 1..=3 {
        let entries = index.for_frame(frame);
        assert_eq!(entries.len(), 7);
        for (entry, expected) in entries.iter().zip(expected_kinds) {
            assert_eq!(entry.frame, frame);
            assert_eq!(entry.kind, expected);
            assert!(entry.recorded_count >= 0, "{:?} lost result count", entry.kind);
        }

        assert_eq!(entries[0].aabb_min, [-5.0, -1.0, -5.0]);
        assert_eq!(entries[0].aabb_max, [5.0, 6.0, 5.0]);
        assert!(entries[0].recorded_count > 0);

        assert_eq!(entries[1].origin, [0.0, 6.0, 0.0]);
        assert_eq!(entries[1].proxy_count, 1);
        assert_eq!(entries[1].proxy_radius, 0.5);

        assert_eq!(entries[2].translation, [0.0, -8.0, 0.0]);
        assert!(entries[2].recorded_count > 0);

        assert_eq!(entries[4].proxy_count, 1);
        assert_eq!(entries[4].translation, [0.0, -8.0, 0.0]);

        assert_eq!(entries[5].capsule_center1, [0.0, 0.0, 0.0]);
        assert_eq!(entries[5].capsule_center2, [0.0, 1.0, 0.0]);
        assert_eq!(entries[5].capsule_radius, 0.3);
        assert_eq!(entries[5].translation, [0.0, -8.0, 0.0]);

        assert_eq!(entries[6].capsule_center2, [0.0, 1.0, 0.0]);
        assert_eq!(entries[6].capsule_radius, 0.3);
    }
}

/// The tracked query-search demo fixture is a wasm32-header recording with
/// 120 frames and all seven query kinds on every frame.
#[cfg(not(feature = "double-precision"))]
#[test]
fn bundled_query_sample_indexes_and_replays() {
    use crate::recording::query_index::QueryKindFilter;
    use crate::recording::query_replay::RecQueryKind;
    use crate::recording::{RecHeader, RecPlayer};

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("demo/public/recordings/query-sample.b3rec");
    let raw = std::fs::read(&path).expect("read query-sample.b3rec");
    let header = RecHeader::from_bytes(&raw).expect("query sample header");
    assert_eq!(header.pointer_width, 4);

    let mut host_data = raw;
    host_data[8] = std::mem::size_of::<*const ()>() as u8;
    assert!(validate_replay(&host_data, 1));

    let mut player = RecPlayer::create(&host_data, 1).expect("query sample loads");
    assert_eq!(player.get_frame_count(), 120);
    let index = player.query_index();
    assert_eq!(index.len(), 840);
    assert_eq!(index.frame_markers().len(), 120);

    let tagged = index.search("query-demo", QueryKindFilter::All, 10);
    assert_eq!(tagged.total_matches, 840);
    assert_eq!(tagged.entries.len(), 10);

    let rays = index.search("", QueryKindFilter::Kind(RecQueryKind::CastRay), 1_000);
    assert_eq!(rays.total_matches, 120);
    assert_eq!(rays.entries.len(), 120);

    player.seek_frame(120);
    assert!(!player.has_diverged());
    assert_eq!(player.get_frame(), 120);
    assert_eq!(player.get_frame_query_count(), 7);
}
