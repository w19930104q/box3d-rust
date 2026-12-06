// Pure formatting/selection metadata for the Replay query search panel.
// The Rust index behavior is covered by `recording_replay_tests_query_index.rs`;
// these tests lock the browser-facing summary text used in result rows/details.

import { test, expect } from "bun:test";
import {
  formatFrameTime,
  formatVec3,
  queryDetailLines,
  queryKindLabel,
  queryProbeSummary,
  type ReplayQueryEntry,
} from "../src/replay-query-panel.ts";

function entry(overrides: Partial<ReplayQueryEntry> = {}): ReplayQueryEntry {
  return {
    ordinal: 11,
    frame: 12,
    frameSequence: 1,
    kind: 2,
    tagKey: "123456789",
    tagId: "77",
    tagName: "probe",
    recordedCount: 3,
    origin: [0, 6, 0],
    translation: [0, -8, 0],
    aabbMin: [-5, -1, -5],
    aabbMax: [5, 6, 5],
    proxyCount: 1,
    proxyRadius: 0.5,
    proxyPoints: [[0, 0, 0]],
    capsuleA: [0, 0, 0],
    capsuleB: [0, 1, 0],
    capsuleRadius: 0.3,
    categoryBits: "ffffffffffffffff",
    maskBits: "ffffffffffffffff",
    ...overrides,
  };
}

test("query kind labels cover every Rust RecQueryKind repr", () => {
  expect([0, 1, 2, 3, 4, 5, 6].map(queryKindLabel)).toEqual([
    "AABB Overlap",
    "Shape Overlap",
    "Ray Cast",
    "Shape Cast",
    "Ray Closest",
    "Mover Cast",
    "Mover Collide",
  ]);
  expect(queryKindLabel(99)).toContain("99");
});

test("formats vectors and frame time", () => {
  expect(formatVec3([1.234, -2.5, 0])).toBe("(1.23, -2.5, 0)");
  expect(formatVec3(null)).toBe("—");
  expect(formatFrameTime(12, 1 / 60)).toBe("t≈0.20s");
  expect(formatFrameTime(12, 0)).toBe("frame 12");
});

test("ray summary shows origin, endpoint, and recorded count", () => {
  const summary = queryProbeSummary(entry());
  expect(summary).toContain("ray (0, 6, 0) → (0, -2, 0)");
  expect(summary).toContain("recorded 3");
});

test("AABB summary uses both bounds", () => {
  const summary = queryProbeSummary(entry({ kind: 0, recordedCount: 7 }));
  expect(summary).toContain("AABB (-5, -1, -5) → (5, 6, 5)");
  expect(summary).toContain("recorded 7");
});

test("mover summary includes capsule and translation", () => {
  const summary = queryProbeSummary(entry({ kind: 5 }));
  expect(summary).toContain("capsule cast (0, 0, 0) → (0, 1, 0)");
  expect(summary).toContain("r=0.3");
  expect(summary).toContain("Δ(0, -8, 0)");
});

test("detail lines expose frame order, tag, time, and filter bits", () => {
  const lines = queryDetailLines(entry(), 1 / 60);
  const text = lines.map(([key, value]) => `${key}: ${value}`).join("\n");
  expect(text).toContain("Ordinal: #12");
  expect(text).toContain("Frame: 12 · in-frame #2 · t≈0.20s");
  expect(text).toContain("Kind: Ray Cast");
  expect(text).toContain("Tag: probe (id 77)");
  expect(text).toContain("Filter: category 0xffffffffffffffff · mask 0xffffffffffffffff");
});
