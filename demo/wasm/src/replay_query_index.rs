//! Browser bindings for the whole-recording replay query index.
//!
//! The index is built by [`box3d_rust::recording::QueryIndex`] with a single
//! framed-op scan. These functions only serialize already-indexed entries; they
//! do not step the replay world or scan the recording again.

use box3d_rust::recording::{QueryIndexEntry, QueryKindFilter};
use wasm_bindgen::prelude::*;

use crate::replay_demo::{json_escape, with_player};

/// Search the complete loaded recording. `kind` uses `RecQueryKind`'s repr:
/// `-1`/unknown = all kinds. `limit` is capped to keep the browser list and
/// JSON payload bounded; `total` always counts all matches.
#[wasm_bindgen]
pub fn replay_query_search(query: &str, kind: i32, limit: i32) -> String {
    with_player(|player| {
        let filter = QueryKindFilter::from_i32(kind);
        let limit = limit.clamp(1, 1_000) as usize;
        let result = player.query_index().search(query, filter, limit);
        let mut out = String::new();
        out.push_str(&format!(
            "{{\"total\":{},\"returned\":{},\"limit\":{},\"entries\":[",
            result.total_matches,
            result.entries.len(),
            limit
        ));
        for (i, entry) in result.entries.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            push_entry_json(&mut out, entry);
        }
        out.push_str("]}");
        out
    })
    .unwrap_or_else(|| r#"{"total":0,"returned":0,"limit":0,"entries":[]}"#.to_string())
}

/// Return all indexed queries that produced the player frame `frame`, in op
/// order. Used by the current-frame query list while scrubbing/playing.
#[wasm_bindgen]
pub fn replay_query_frame(frame: i32) -> String {
    with_player(|player| serialize_entries(player.query_index().for_frame(frame)))
        .unwrap_or_else(|| "[]".to_string())
}

/// Aggregated timeline markers: `[{"frame":12,"count":2}, ...]`, one row per
/// frame containing at least one recorded query.
#[wasm_bindgen]
pub fn replay_query_markers() -> String {
    with_player(|player| {
        let markers = player.query_index().frame_markers();
        let mut out = String::from("[");
        for (i, marker) in markers.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"frame\":{},\"count\":{}}}",
                marker.frame, marker.count
            ));
        }
        out.push(']');
        out
    })
    .unwrap_or_else(|| "[]".to_string())
}

fn serialize_entries(entries: &[QueryIndexEntry]) -> String {
    let mut out = String::from("[");
    for (i, entry) in entries.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_entry_json(&mut out, entry);
    }
    out.push(']');
    out
}

fn push_entry_json(out: &mut String, e: &QueryIndexEntry) {
    out.push_str(&format!(
        "{{\"ordinal\":{ordinal},\"frame\":{frame},\"frameSequence\":{frameSequence},\
         \"kind\":{kind},\"tagKey\":\"{tagKey}\",\"tagId\":\"{tagId}\",\
         \"tagName\":\"{tagName}\",\"recordedCount\":{recordedCount},\
         \"origin\":",
        ordinal = e.ordinal,
        frame = e.frame,
        frameSequence = e.frame_sequence,
        kind = e.kind as i32,
        tagKey = e.tag_key,
        tagId = e.tag_id,
        tagName = json_escape(&e.tag_name),
        recordedCount = e.recorded_count,
    ));
    push_array3(out, e.origin);
    out.push_str(",\"translation\":");
    push_array3(out, e.translation);
    out.push_str(",\"aabbMin\":");
    push_array3(out, e.aabb_min);
    out.push_str(",\"aabbMax\":");
    push_array3(out, e.aabb_max);
    out.push_str(&format!(
        ",\"proxyCount\":{},\"proxyRadius\":{}",
        e.proxy_count,
        float_json(e.proxy_radius),
    ));
    out.push_str(",\"capsuleA\":");
    push_array3(out, e.capsule_center1);
    out.push_str(",\"capsuleB\":");
    push_array3(out, e.capsule_center2);
    out.push_str(&format!(
        ",\"capsuleRadius\":{},\"categoryBits\":\"{:x}\",\"maskBits\":\"{:x}\"}}",
        float_json(e.capsule_radius),
        e.category_bits,
        e.mask_bits,
    ));
}

fn push_array3(out: &mut String, value: [f32; 3]) {
    out.push('[');
    out.push_str(&float_json(value[0]));
    out.push(',');
    out.push_str(&float_json(value[1]));
    out.push(',');
    out.push_str(&float_json(value[2]));
    out.push(']');
}

fn float_json(value: f32) -> String {
    if value.is_finite() {
        format!("{value}")
    } else {
        "0".to_string()
    }
}
