// Framework-neutral parsing and change detection for the Replay viewer's
// per-frame geometry stream.
//
// The WASM player restores the exact world for every seek/step. The browser
// renderer, however, owns Three.js meshes and geometries. Shape replacement can
// keep the same body ordinal, shape count, and style-array length while the
// geometry record changes (sphere radius, capsule endpoints, or a hull/mesh
// contour). The cache therefore fingerprints the complete geometry stream and
// rebuilds only when that content changes.

export const REPLAY_GEOMETRY_KIND_TRIANGLES = 0 as const;
export const REPLAY_GEOMETRY_KIND_SPHERE = 1 as const;
export const REPLAY_GEOMETRY_KIND_CAPSULE = 2 as const;

export type ReplayGeometryKind =
  | typeof REPLAY_GEOMETRY_KIND_TRIANGLES
  | typeof REPLAY_GEOMETRY_KIND_SPHERE
  | typeof REPLAY_GEOMETRY_KIND_CAPSULE;

export type Vec3Tuple = readonly [number, number, number];

export interface ReplayGeometryShape {
  /** Creation ordinal of the owning body, matching replay_body_transforms(). */
  readonly ordinal: number;
  readonly kind: ReplayGeometryKind;
  /** Sphere/capsule first local center. Unused for triangle records. */
  readonly center: Vec3Tuple;
  /** Capsule second local center. */
  readonly center2: Vec3Tuple;
  readonly radius: number;
  /** Copied body-local triangle floats for kind 0; null for primitives. */
  readonly triangles: Float32Array | null;
}

export interface ReplayGeometryUpdate {
  readonly changed: boolean;
  readonly fingerprint: number;
  readonly shapes: readonly ReplayGeometryShape[];
}

/**
 * Parse the self-describing stream produced by `replay_scene_geometry`.
 * Triangle floats are copied because the WASM-returned typed array may be a
 * view into memory reused by the next boundary call.
 */
export function parseReplayGeometry(buffer: Float32Array): ReplayGeometryShape[] {
  const shapes: ReplayGeometryShape[] = [];
  let i = 0;

  while (i + 1 < buffer.length) {
    const ordinal = buffer[i]!;
    const kind = buffer[i + 1]!;
    i += 2;

    if (kind === REPLAY_GEOMETRY_KIND_SPHERE) {
      const center: Vec3Tuple = [buffer[i]!, buffer[i + 1]!, buffer[i + 2]!];
      const radius = buffer[i + 3]!;
      i += 4;
      shapes.push({
        ordinal,
        kind: REPLAY_GEOMETRY_KIND_SPHERE,
        center,
        center2: [0, 0, 0],
        radius,
        triangles: null,
      });
      continue;
    }

    if (kind === REPLAY_GEOMETRY_KIND_CAPSULE) {
      const center: Vec3Tuple = [buffer[i]!, buffer[i + 1]!, buffer[i + 2]!];
      const center2: Vec3Tuple = [buffer[i + 3]!, buffer[i + 4]!, buffer[i + 5]!];
      const radius = buffer[i + 6]!;
      i += 7;
      shapes.push({
        ordinal,
        kind: REPLAY_GEOMETRY_KIND_CAPSULE,
        center,
        center2,
        radius,
        triangles: null,
      });
      continue;
    }

    // Kind 0 (and any forward-compatible triangle-like record): floatCount is
    // followed by floatCount body-local vertex floats.
    const floatCount = Math.max(0, Math.trunc(buffer[i]!));
    i += 1;
    const triangles = buffer.slice(i, i + floatCount);
    i += floatCount;
    shapes.push({
      ordinal,
      kind: REPLAY_GEOMETRY_KIND_TRIANGLES,
      center: [0, 0, 0],
      center2: [0, 0, 0],
      radius: 0,
      triangles,
    });
  }

  return shapes;
}

/**
 * Stable 53-bit content fingerprint for change detection inside one page
 * session. It hashes the exact IEEE-754 bytes (including the stream length
 * seed), so a replacement with the same record count still invalidates.
 */
export function replayGeometryFingerprint(buffer: Float32Array): number {
  const bytes = new Uint8Array(buffer.buffer, buffer.byteOffset, buffer.byteLength);
  let h1 = 0xdeadbeef ^ (buffer.byteLength | 0);
  let h2 = 0x41c6ce57 ^ (buffer.byteLength | 0);

  for (let i = 0; i < bytes.length; i += 1) {
    const value = bytes[i]!;
    h1 = Math.imul(h1 ^ value, 2654435761);
    h2 = Math.imul(h2 ^ value, 1597334677);
  }

  h1 = Math.imul(h1 ^ (h1 >>> 16), 2246822507) ^ Math.imul(h2 ^ (h2 >>> 13), 3266489909);
  h2 = Math.imul(h2 ^ (h2 >>> 16), 2246822507) ^ Math.imul(h1 ^ (h1 >>> 13), 3266489909);

  return 4294967296 * (2097151 & h2) + (h1 >>> 0);
}

/**
 * Remembers the last rendered geometry stream. Call `sync()` once per frame;
 * it returns the parsed records only when the current frame's geometry differs.
 * A seek backward through a replacement produces a different fingerprint and
 * therefore rebuilds the old contour just as a seek forward rebuilds the new
 * contour.
 */
export class ReplayGeometryCache {
  private fingerprint: number | null = null;
  private shapes: readonly ReplayGeometryShape[] = [];

  constructor(private readonly readBuffer: () => Float32Array) {}

  sync(): ReplayGeometryUpdate {
    const buffer = this.readBuffer();
    const fingerprint = replayGeometryFingerprint(buffer);

    if (this.fingerprint === fingerprint) {
      return { changed: false, fingerprint, shapes: this.shapes };
    }

    const shapes = parseReplayGeometry(buffer);
    this.fingerprint = fingerprint;
    this.shapes = shapes;
    return { changed: true, fingerprint, shapes };
  }

  reset(): void {
    this.fingerprint = null;
    this.shapes = [];
  }
}
