import { test, expect } from "bun:test";

import {
  REPLAY_GEOMETRY_KIND_CAPSULE,
  REPLAY_GEOMETRY_KIND_SPHERE,
  REPLAY_GEOMETRY_KIND_TRIANGLES,
  ReplayGeometryCache,
  parseReplayGeometry,
  replayGeometryFingerprint,
} from "../src/replay-geometry.ts";

function sphereStream(radius: number, ordinal = 0): Float32Array {
  // [ordinal, kind, cx, cy, cz, radius]
  return Float32Array.of(ordinal, REPLAY_GEOMETRY_KIND_SPHERE, 0, 0, 0, radius);
}

function capsuleStream(radius: number, ordinal = 0): Float32Array {
  // [ordinal, kind, c1xyz, c2xyz, radius]
  return Float32Array.of(
    ordinal,
    REPLAY_GEOMETRY_KIND_CAPSULE,
    0, 0, -1,
    0, 0, 1,
    radius,
  );
}

function triangleStream(vertices: readonly number[], ordinal = 0): Float32Array {
  // [ordinal, kind, floatCount, vertex floats...]
  return Float32Array.from([ordinal, REPLAY_GEOMETRY_KIND_TRIANGLES, vertices.length, ...vertices]);
}

const TRIANGLE_VERTICES = [
  -1, 0, -1,
  1, 0, -1,
  0, 2, -1,
];

test("parseReplayGeometry reads every wire record and copies triangle data", () => {
  const buffer = Float32Array.from([
    ...sphereStream(0.5, 7),
    ...capsuleStream(0.25, 8),
    ...triangleStream(TRIANGLE_VERTICES, 9),
  ]);

  const shapes = parseReplayGeometry(buffer);

  expect(shapes).toHaveLength(3);
  expect(shapes[0]).toMatchObject({
    ordinal: 7,
    kind: REPLAY_GEOMETRY_KIND_SPHERE,
    radius: 0.5,
    center: [0, 0, 0],
  });
  expect(shapes[1]).toMatchObject({
    ordinal: 8,
    kind: REPLAY_GEOMETRY_KIND_CAPSULE,
    radius: 0.25,
    center: [0, 0, -1],
    center2: [0, 0, 1],
  });
  expect(shapes[2]?.ordinal).toBe(9);
  expect(shapes[2]?.kind).toBe(REPLAY_GEOMETRY_KIND_TRIANGLES);
  expect(Array.from(shapes[2]!.triangles!)).toEqual(TRIANGLE_VERTICES);

  // The parser owns a copy, so mutating the source stream cannot alter a record.
  buffer[buffer.length - 1] = 1234;
  expect(shapes[2]!.triangles![shapes[2]!.triangles!.length - 1]).toBe(-1);
});

test("fingerprint changes for a same-count shape replacement and scalar edits", () => {
  const oldSphere = sphereStream(0.5);
  const newSphere = sphereStream(0.75);
  const replacementContour = triangleStream(TRIANGLE_VERTICES);

  expect(replayGeometryFingerprint(oldSphere)).not.toBe(
    replayGeometryFingerprint(newSphere),
  );
  expect(replayGeometryFingerprint(oldSphere)).not.toBe(
    replayGeometryFingerprint(replacementContour),
  );
  expect(replayGeometryFingerprint(replacementContour)).toBe(
    replayGeometryFingerprint(triangleStream([...TRIANGLE_VERTICES])),
  );
});

test("geometry cache rebuilds at replacement and on both seek directions", () => {
  // Frame sequence around a replacement at frame 30:
  // frame 0..29 uses a 0.5 m sphere; frame 30 onward uses a triangle contour.
  const frames: Float32Array[] = [
    sphereStream(0.5),
    sphereStream(0.5),
    triangleStream(TRIANGLE_VERTICES),
    sphereStream(0.5), // scrub back before the replacement
    triangleStream(TRIANGLE_VERTICES), // scrub forward past it again
  ];
  let frameIndex = 0;
  const cache = new ReplayGeometryCache(() => frames[frameIndex]!);

  const initial = cache.sync();
  expect(initial.changed).toBe(true);
  expect(initial.shapes[0]).toMatchObject({ kind: REPLAY_GEOMETRY_KIND_SPHERE, radius: 0.5 });

  // Re-rendering the same frame must not rebuild the mesh set.
  expect(cache.sync().changed).toBe(false);

  frameIndex = 2;
  const afterReplacement = cache.sync();
  expect(afterReplacement.changed).toBe(true);
  expect(afterReplacement.shapes[0]?.kind).toBe(REPLAY_GEOMETRY_KIND_TRIANGLES);
  expect(Array.from(afterReplacement.shapes[0]!.triangles!)).toEqual(TRIANGLE_VERTICES);

  frameIndex = 3;
  const backwardSeek = cache.sync();
  expect(backwardSeek.changed).toBe(true);
  expect(backwardSeek.shapes[0]).toMatchObject({
    kind: REPLAY_GEOMETRY_KIND_SPHERE,
    radius: 0.5,
  });

  frameIndex = 4;
  const forwardSeek = cache.sync();
  expect(forwardSeek.changed).toBe(true);
  expect(forwardSeek.shapes[0]?.kind).toBe(REPLAY_GEOMETRY_KIND_TRIANGLES);

  cache.reset();
  frameIndex = 0;
  expect(cache.sync().changed).toBe(true);
  expect(cache.sync().changed).toBe(false);
});

test("geometry cache reports no change for an unchanged capsule stream", () => {
  const buffer = capsuleStream(0.4);
  const cache = new ReplayGeometryCache(() => buffer);

  expect(cache.sync().changed).toBe(true);
  expect(cache.sync().changed).toBe(false);
});
