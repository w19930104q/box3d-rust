//! Whole-recording spatial-query index.
//!
//! The browser replay viewer previously had to drive the player through every
//! frame and query the per-frame store to build a search index. That performs
//! the recorded simulation and state-hash checks once per search session, which
//! is exactly the repeated full replay the long-recording UX must avoid.
//!
//! Every query request is already a framed op in the `.b3rec` stream. This
//! module walks those frames once, decodes only the request header (and the
//! leading recorded result count), resolves the optional interned tag, and
//! stores a compact searchable entry. It never touches [`crate::world::World`]
//! and therefore never steps the simulation or restores keyframes.
//!
//! Frame numbering matches [`crate::recording::RecPlayer::get_frame`]: query
//! ops written before a `Step` belong to the frame reached after that step.

use crate::math_functions::Pos;
use crate::recording::buffer::SnapReader;
use crate::recording::ops::RecOp;
use crate::recording::query_replay::RecQueryKind;
use crate::recording::session::RecTag;

/// One indexed spatial query. Coordinates are narrowed to `f32` at this
/// presentation boundary; the live per-frame [`crate::recording::FrameQuery`]
/// still retains the engine's native precision.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryIndexEntry {
    /// Zero-based position in the complete recording's query sequence.
    pub ordinal: u32,
    /// Player frame at which the query's preceding `Step` lands.
    pub frame: i32,
    /// Zero-based position among queries in the same frame, in op order.
    pub frame_sequence: u32,
    pub kind: RecQueryKind,
    /// Interned tag key (`0` for an untagged query).
    pub tag_key: u64,
    /// Application-supplied tag id from the query filter.
    pub tag_id: u64,
    /// Resolved tag/query name; empty for untagged recordings.
    pub tag_name: String,
    /// Leading count stored by the query writer. For closest-ray this is the
    /// recorded boolean converted to 0/1; `-1` when the payload is truncated.
    pub recorded_count: i32,
    pub origin: [f32; 3],
    /// Ray/shape/mover translation, or the unused zero vector for AABB and
    /// collide-mover queries.
    pub translation: [f32; 3],
    pub aabb_min: [f32; 3],
    pub aabb_max: [f32; 3],
    pub proxy_count: i32,
    pub proxy_radius: f32,
    pub capsule_center1: [f32; 3],
    pub capsule_center2: [f32; 3],
    pub capsule_radius: f32,
    pub category_bits: u64,
    pub mask_bits: u64,
}

impl QueryIndexEntry {
    fn matches_term(&self, term: &str) -> bool {
        let tag = self.tag_name.to_lowercase();
        if tag.contains(term) {
            return true;
        }
        if kind_search_text(self.kind).contains(term) {
            return true;
        }
        if self.frame.to_string().contains(term)
            || self.frame_sequence.to_string().contains(term)
            || self.ordinal.to_string().contains(term)
            || self.recorded_count.to_string().contains(term)
            || self.category_bits.to_string().contains(term)
            || self.mask_bits.to_string().contains(term)
            || format!("{:x}", self.category_bits).contains(term)
            || format!("{:x}", self.mask_bits).contains(term)
        {
            return true;
        }

        let numeric_values = [
            self.origin[0],
            self.origin[1],
            self.origin[2],
            self.translation[0],
            self.translation[1],
            self.translation[2],
            self.aabb_min[0],
            self.aabb_min[1],
            self.aabb_min[2],
            self.aabb_max[0],
            self.aabb_max[1],
            self.aabb_max[2],
            self.proxy_radius,
            self.capsule_center1[0],
            self.capsule_center1[1],
            self.capsule_center1[2],
            self.capsule_center2[0],
            self.capsule_center2[1],
            self.capsule_center2[2],
            self.capsule_radius,
        ];
        numeric_values
            .into_iter()
            .any(|v| format_number(v).contains(term) || format!("{v:.3}").contains(term))
    }
}

/// Kind filter for query search. `-1` / unknown values mean every query kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QueryKindFilter {
    #[default]
    All,
    Kind(RecQueryKind),
}

impl QueryKindFilter {
    pub fn from_i32(value: i32) -> Self {
        match value {
            0 => Self::Kind(RecQueryKind::OverlapAabb),
            1 => Self::Kind(RecQueryKind::OverlapShape),
            2 => Self::Kind(RecQueryKind::CastRay),
            3 => Self::Kind(RecQueryKind::CastShape),
            4 => Self::Kind(RecQueryKind::CastRayClosest),
            5 => Self::Kind(RecQueryKind::CastMover),
            6 => Self::Kind(RecQueryKind::CollideMover),
            _ => Self::All,
        }
    }

    fn matches(self, kind: RecQueryKind) -> bool {
        match self {
            Self::All => true,
            Self::Kind(wanted) => wanted == kind,
        }
    }
}

/// A linear, read-only index over all query ops in one recording.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QueryIndex {
    entries: Vec<QueryIndexEntry>,
}

impl QueryIndex {
    /// Scan `[header_end, registry_end)` as framed ops. `tags` is the loaded
    /// trailing tag table; duplicate keys resolve to the last table entry,
    /// matching [`crate::recording::RecPlayer::resolve_tag`].
    pub fn scan(data: &[u8], header_end: usize, registry_end: usize, tags: &[RecTag]) -> Self {
        let mut entries = Vec::new();
        let mut cursor = header_end;
        let mut frame = 1;
        let mut frame_sequence = 0u32;
        let mut ordinal = 0u32;
        let mut pending_tag_key = 0u64;

        while cursor + 4 <= registry_end {
            let opcode = data[cursor];
            let payload_len = (data[cursor + 1] as u32
                | ((data[cursor + 2] as u32) << 8)
                | ((data[cursor + 3] as u32) << 16)) as usize;
            let payload_start = cursor + 4;
            let payload_end = match payload_start.checked_add(payload_len) {
                Some(end) if end <= registry_end && end <= data.len() => end,
                _ => break,
            };
            cursor = payload_end;

            let op = match RecOp::from_u8(opcode) {
                Some(op) => op,
                None => continue,
            };

            match op {
                RecOp::Step => {
                    // The block before this Step is the query set for the frame
                    // whose playback ends at this step.
                    frame += 1;
                    frame_sequence = 0;
                    pending_tag_key = 0;
                }
                RecOp::QueryTag => {
                    if payload_len >= 8 {
                        pending_tag_key = u64::from_le_bytes(
                            data[payload_start..payload_start + 8].try_into().unwrap(),
                        );
                    }
                }
                RecOp::DestroyWorld => break,
                query_op if query_kind(query_op).is_some() => {
                    let kind = query_kind(query_op).expect("query op checked above");
                    let payload = &data[payload_start..payload_end];
                    let mut entry = parse_query_entry(
                        payload,
                        ordinal,
                        frame,
                        frame_sequence,
                        kind,
                        pending_tag_key,
                        tags,
                    );
                    entry.ordinal = ordinal;
                    entries.push(entry);
                    ordinal += 1;
                    frame_sequence += 1;
                    pending_tag_key = 0;
                }
                _ => {}
            }
        }

        Self { entries }
    }

    pub fn entries(&self) -> &[QueryIndexEntry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Return entries whose text and kind match `query`. Multiple whitespace
    /// terms must all match. Results remain in recording order. `limit` caps
    /// the returned slice while [`QuerySearchResult::total_matches`] counts all
    /// matches.
    pub fn search(
        &self,
        query: &str,
        kind: QueryKindFilter,
        limit: usize,
    ) -> QuerySearchResult<'_> {
        let terms: Vec<String> = query
            .split_whitespace()
            .map(|term| term.to_lowercase())
            .collect();
        let limit = limit.max(1);
        let mut total_matches = 0usize;
        let mut entries = Vec::with_capacity(limit.min(self.entries.len()));
        for entry in &self.entries {
            let matches =
                kind.matches(entry.kind) && terms.iter().all(|term| entry.matches_term(term));
            if !matches {
                continue;
            }
            total_matches += 1;
            if entries.len() < limit {
                entries.push(entry);
            }
        }
        QuerySearchResult {
            total_matches,
            entries,
        }
    }

    /// All queries associated with one player frame, in op order.
    pub fn for_frame(&self, frame: i32) -> &[QueryIndexEntry] {
        // Entries are appended in frame order; a linear scan keeps this simple
        // and avoids another index structure that must stay in sync.
        let start = self
            .entries
            .iter()
            .position(|entry| entry.frame >= frame)
            .unwrap_or(self.entries.len());
        let end = self.entries[start..]
            .iter()
            .position(|entry| entry.frame > frame)
            .map(|offset| start + offset)
            .unwrap_or(self.entries.len());
        &self.entries[start..end]
    }

    /// Aggregated marker counts for the timeline overlay, one row per frame
    /// that contains at least one query.
    pub fn frame_markers(&self) -> Vec<FrameQueryMarker> {
        let mut markers = Vec::new();
        for entry in &self.entries {
            let same_frame = markers
                .last()
                .is_some_and(|marker: &FrameQueryMarker| marker.frame == entry.frame);
            if same_frame {
                let marker = markers.last_mut().expect("marker checked");
                marker.count += 1;
            } else {
                markers.push(FrameQueryMarker {
                    frame: entry.frame,
                    count: 1,
                });
            }
        }
        markers
    }
}

/// A timeline marker for one frame containing queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameQueryMarker {
    pub frame: i32,
    pub count: u32,
}

/// Borrowed search result.
#[derive(Debug, Clone)]
pub struct QuerySearchResult<'a> {
    pub total_matches: usize,
    pub entries: Vec<&'a QueryIndexEntry>,
}

fn query_kind(op: RecOp) -> Option<RecQueryKind> {
    match op {
        RecOp::QueryOverlapAABB => Some(RecQueryKind::OverlapAabb),
        RecOp::QueryOverlapShape => Some(RecQueryKind::OverlapShape),
        RecOp::QueryCastRay => Some(RecQueryKind::CastRay),
        RecOp::QueryCastShape => Some(RecQueryKind::CastShape),
        RecOp::QueryCastRayClosest => Some(RecQueryKind::CastRayClosest),
        RecOp::QueryCastMover => Some(RecQueryKind::CastMover),
        RecOp::QueryCollideMover => Some(RecQueryKind::CollideMover),
        _ => None,
    }
}

fn parse_query_entry(
    payload: &[u8],
    ordinal: u32,
    frame: i32,
    frame_sequence: u32,
    kind: RecQueryKind,
    tag_key: u64,
    tags: &[RecTag],
) -> QueryIndexEntry {
    let mut reader = SnapReader::new(payload);
    let _world_id = reader.world_id();

    let mut entry = QueryIndexEntry {
        ordinal,
        frame,
        frame_sequence,
        kind,
        tag_key,
        tag_id: 0,
        tag_name: String::new(),
        recorded_count: -1,
        origin: [0.0; 3],
        translation: [0.0; 3],
        aabb_min: [0.0; 3],
        aabb_max: [0.0; 3],
        proxy_count: 0,
        proxy_radius: 0.0,
        capsule_center1: [0.0; 3],
        capsule_center2: [0.0; 3],
        capsule_radius: 0.0,
        category_bits: u64::MAX,
        mask_bits: u64::MAX,
    };

    match kind {
        RecQueryKind::OverlapAabb => {
            let aabb = reader.aabb();
            entry.aabb_min = vec3_array(aabb.lower_bound);
            entry.aabb_max = vec3_array(aabb.upper_bound);
            let filter = reader.query_filter();
            entry.category_bits = filter.category_bits;
            entry.mask_bits = filter.mask_bits;
            if reader.ok {
                entry.recorded_count = reader.u32() as i32;
            }
        }
        RecQueryKind::OverlapShape => {
            entry.origin = pos_array(reader.pos());
            read_shape_proxy(&mut reader, &mut entry);
            let filter = reader.query_filter();
            entry.category_bits = filter.category_bits;
            entry.mask_bits = filter.mask_bits;
            if reader.ok {
                entry.recorded_count = reader.u32() as i32;
            }
        }
        RecQueryKind::CastRay => {
            entry.origin = pos_array(reader.pos());
            entry.translation = vec3_array(reader.vec3());
            let filter = reader.query_filter();
            entry.category_bits = filter.category_bits;
            entry.mask_bits = filter.mask_bits;
            if reader.ok {
                entry.recorded_count = reader.u32() as i32;
            }
        }
        RecQueryKind::CastShape => {
            entry.origin = pos_array(reader.pos());
            read_shape_proxy(&mut reader, &mut entry);
            entry.translation = vec3_array(reader.vec3());
            let filter = reader.query_filter();
            entry.category_bits = filter.category_bits;
            entry.mask_bits = filter.mask_bits;
            if reader.ok {
                entry.recorded_count = reader.u32() as i32;
            }
        }
        RecQueryKind::CastRayClosest => {
            entry.origin = pos_array(reader.pos());
            entry.translation = vec3_array(reader.vec3());
            let filter = reader.query_filter();
            entry.category_bits = filter.category_bits;
            entry.mask_bits = filter.mask_bits;
            // This writer emits one RayResult rather than a count prefix.
            if reader.ok {
                let _shape_id = reader.shape_id();
                let _point = reader.pos();
                let _normal = reader.vec3();
                let _material_id = reader.u64();
                let _fraction = reader.f32();
                let _triangle_index = reader.i32();
                let _child_index = reader.i32();
                let hit = reader.bool();
                if reader.ok {
                    entry.recorded_count = i32::from(hit);
                }
            }
        }
        RecQueryKind::CastMover => {
            entry.origin = pos_array(reader.pos());
            let capsule = reader.capsule();
            entry.capsule_center1 = vec3_array(capsule.center1);
            entry.capsule_center2 = vec3_array(capsule.center2);
            entry.capsule_radius = capsule.radius;
            entry.translation = vec3_array(reader.vec3());
            let filter = reader.query_filter();
            entry.category_bits = filter.category_bits;
            entry.mask_bits = filter.mask_bits;
            if reader.ok {
                entry.recorded_count = reader.u32() as i32;
            }
        }
        RecQueryKind::CollideMover => {
            entry.origin = pos_array(reader.pos());
            let capsule = reader.capsule();
            entry.capsule_center1 = vec3_array(capsule.center1);
            entry.capsule_center2 = vec3_array(capsule.center2);
            entry.capsule_radius = capsule.radius;
            let filter = reader.query_filter();
            entry.category_bits = filter.category_bits;
            entry.mask_bits = filter.mask_bits;
            if reader.ok {
                entry.recorded_count = reader.u32() as i32;
            }
        }
    }

    if tag_key != 0 {
        if let Some(tag) = tags.iter().rev().find(|tag| tag.key == tag_key) {
            entry.tag_id = tag.id;
            entry.tag_name = tag.query_name.clone();
        }
    }

    entry
}

fn read_shape_proxy(reader: &mut SnapReader<'_>, entry: &mut QueryIndexEntry) {
    let proxy = reader.shape_proxy();
    entry.proxy_count = proxy.count;
    entry.proxy_radius = proxy.radius;
}

fn vec3_array(v: crate::math_functions::Vec3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn pos_array(p: Pos) -> [f32; 3] {
    #[cfg(not(feature = "double-precision"))]
    {
        [p.x, p.y, p.z]
    }
    #[cfg(feature = "double-precision")]
    {
        [p.x as f32, p.y as f32, p.z as f32]
    }
}

fn format_number(v: f32) -> String {
    if v.is_finite() {
        format!("{v}")
    } else {
        "0".to_string()
    }
}

fn kind_search_text(kind: RecQueryKind) -> &'static str {
    match kind {
        RecQueryKind::OverlapAabb => "overlap aabb 重叠 包围盒",
        RecQueryKind::OverlapShape => "overlap shape 重叠 形状",
        RecQueryKind::CastRay => "cast ray raycast ray 射线 光线",
        RecQueryKind::CastShape => "cast shape 形状 扫掠 投射",
        RecQueryKind::CastRayClosest => "closest ray 最近 射线 光线",
        RecQueryKind::CastMover => "cast mover 移动体 扫掠",
        RecQueryKind::CollideMover => "collide mover 移动体 碰撞",
    }
}
