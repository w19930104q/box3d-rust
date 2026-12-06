// Whole-recording query search panel for the Replay viewer.
//
// The Rust `QueryIndex` is the source of truth: it scans the recording's framed
// query ops once and returns JSON. This module only renders the search box,
// result/current-frame lists, and timeline markers; clicking a result asks the
// existing player/keyframe seek path to move to the indexed frame.

import type { Box3dWasm } from "./wasm.ts";

export interface ReplayQueryEntry {
  ordinal: number;
  frame: number;
  frameSequence: number;
  kind: number;
  tagKey: string;
  tagId: string;
  tagName: string;
  recordedCount: number;
  origin: [number, number, number];
  translation: [number, number, number];
  aabbMin: [number, number, number];
  aabbMax: [number, number, number];
  proxyCount: number;
  proxyRadius: number;
  capsuleA: [number, number, number];
  capsuleB: [number, number, number];
  capsuleRadius: number;
  categoryBits: string;
  maskBits: string;
}

interface ReplayQuerySearchResponse {
  total: number;
  returned: number;
  limit: number;
  entries: ReplayQueryEntry[];
}

interface QueryMarker {
  frame: number;
  count: number;
}

export const QUERY_KIND_LABELS: Record<number, string> = {
  0: "AABB Overlap",
  1: "Shape Overlap",
  2: "Ray Cast",
  3: "Shape Cast",
  4: "Ray Closest",
  5: "Mover Cast",
  6: "Mover Collide",
};

export const QUERY_KIND_OPTIONS = [
  { value: -1, label: "All kinds" },
  { value: 0, label: "AABB Overlap" },
  { value: 1, label: "Shape Overlap" },
  { value: 2, label: "Ray Cast" },
  { value: 3, label: "Shape Cast" },
  { value: 4, label: "Ray Closest" },
  { value: 5, label: "Mover Cast" },
  { value: 6, label: "Mover Collide" },
] as const;

const SEARCH_LIMIT = 100;
const SEARCH_DEBOUNCE_MS = 120;

export function queryKindLabel(kind: number): string {
  return QUERY_KIND_LABELS[kind] ?? `Query kind ${kind}`;
}

function formatNumber(value: number): string {
  if (!Number.isFinite(value)) return "—";
  const rounded = Number(value.toFixed(2));
  return String(rounded);
}

export function formatVec3(value: readonly number[] | null | undefined): string {
  if (!value || value.length < 3) return "—";
  return `(${formatNumber(value[0]!)}, ${formatNumber(value[1]!)}, ${formatNumber(value[2]!)})`;
}

function addVec3(
  a: readonly number[],
  b: readonly number[],
): [number, number, number] {
  return [a[0]! + b[0]!, a[1]! + b[1]!, a[2]! + b[2]!];
}

export function formatFrameTime(frame: number, timeStep: number): string {
  if (timeStep > 0 && Number.isFinite(timeStep)) {
    return `t≈${(frame * timeStep).toFixed(2)}s`;
  }
  return `frame ${frame}`;
}

/** One-line probe description used by both search and current-frame rows. */
export function queryProbeSummary(entry: ReplayQueryEntry): string {
  let probe: string;
  switch (entry.kind) {
    case 0:
      probe = `AABB ${formatVec3(entry.aabbMin)} → ${formatVec3(entry.aabbMax)}`;
      break;
    case 1:
      probe =
        `origin ${formatVec3(entry.origin)} · proxy ${entry.proxyCount} pts / r=${formatNumber(entry.proxyRadius)}`;
      break;
    case 2:
      probe =
        `ray ${formatVec3(entry.origin)} → ${formatVec3(addVec3(entry.origin, entry.translation))}`;
      break;
    case 3:
      probe =
        `shape cast ${formatVec3(entry.origin)} · ${entry.proxyCount} pts / r=${formatNumber(entry.proxyRadius)} · Δ${formatVec3(entry.translation)}`;
      break;
    case 4:
      probe =
        `closest ray ${formatVec3(entry.origin)} → ${formatVec3(addVec3(entry.origin, entry.translation))}`;
      break;
    case 5:
      probe =
        `capsule cast ${formatVec3(entry.capsuleA)} → ${formatVec3(entry.capsuleB)} r=${formatNumber(entry.capsuleRadius)} · Δ${formatVec3(entry.translation)}`;
      break;
    case 6:
      probe =
        `capsule collide ${formatVec3(entry.capsuleA)} → ${formatVec3(entry.capsuleB)} r=${formatNumber(entry.capsuleRadius)}`;
      break;
    default:
      probe = "no probe parameters";
  }
  const count = entry.recordedCount >= 0 ? ` · recorded ${entry.recordedCount}` : "";
  return `${probe}${count}`;
}

export function queryDetailLines(entry: ReplayQueryEntry, timeStep: number): Array<[string, string]> {
  return [
    ["Ordinal", `#${entry.ordinal + 1}`],
    ["Frame", `${entry.frame} · in-frame #${entry.frameSequence + 1} · ${formatFrameTime(entry.frame, timeStep)}`],
    ["Kind", queryKindLabel(entry.kind)],
    ["Tag", entry.tagName ? `${entry.tagName} (id ${entry.tagId})` : "Untagged"],
    ["Probe", queryProbeSummary(entry)],
    ["Filter", `category 0x${entry.categoryBits} · mask 0x${entry.maskBits}`],
  ];
}

export interface ReplayQueryPanelOptions {
  markerLayer: HTMLElement;
  onJumpEntry: (entry: ReplayQueryEntry) => void;
  onSeekFrame: (frame: number) => void;
}

export interface ReplayQueryPanel {
  root: HTMLElement;
  reload: () => void;
  setFrame: (frame: number) => void;
}

export function createReplayQueryPanel(
  wasm: Box3dWasm,
  options: ReplayQueryPanelOptions,
): ReplayQueryPanel {
  let selectedOrdinal: number | null = null;
  let currentFrame = 0;
  let markers: QueryMarker[] = [];
  let searchTimer: ReturnType<typeof setTimeout> | undefined;

  const root = document.createElement("div");
  root.className = "control-group replay-query-group";

  const heading = document.createElement("div");
  heading.className = "replay-query-heading";
  const headingText = document.createElement("span");
  headingText.textContent = "Query Search";
  const totalBadge = document.createElement("span");
  totalBadge.className = "replay-query-total";
  heading.append(headingText, totalBadge);

  const searchInput = document.createElement("input");
  searchInput.type = "search";
  searchInput.className = "control-text replay-query-input";
  searchInput.placeholder = "Search tag, kind, frame, or coordinates";
  searchInput.autocomplete = "off";
  searchInput.spellcheck = false;
  searchInput.setAttribute("aria-label", "Search all spatial queries in this recording");

  const filterRow = document.createElement("div");
  filterRow.className = "control-row replay-query-filter-row";
  const kindSelect = document.createElement("select");
  kindSelect.className = "replay-query-kind-select";
  kindSelect.setAttribute("aria-label", "Filter query kind");
  for (const option of QUERY_KIND_OPTIONS) {
    const el = document.createElement("option");
    el.value = String(option.value);
    el.textContent = option.label;
    if (option.value === -1) el.selected = true;
    kindSelect.appendChild(el);
  }
  filterRow.appendChild(kindSelect);

  const status = document.createElement("div");
  status.className = "replay-query-status";

  const resultList = document.createElement("div");
  resultList.className = "replay-query-list";
  resultList.setAttribute("aria-label", "Matching query records");

  const detail = document.createElement("div");
  detail.className = "replay-query-detail";

  const currentHeading = document.createElement("div");
  currentHeading.className = "replay-query-current-heading";
  const currentTitle = document.createElement("span");
  currentTitle.textContent = "Queries at Current Frame";
  const currentCount = document.createElement("span");
  currentCount.className = "replay-query-current-count";
  currentHeading.append(currentTitle, currentCount);

  const currentList = document.createElement("div");
  currentList.className = "replay-query-list replay-query-current-list";
  currentList.setAttribute("aria-label", "Queries at the current timeline frame");

  root.append(
    heading,
    searchInput,
    filterRow,
    status,
    resultList,
    detail,
    currentHeading,
    currentList,
  );

  function makeRow(entry: ReplayQueryEntry, compact: boolean): HTMLButtonElement {
    const row = document.createElement("button");
    row.type = "button";
    row.className =
      "replay-query-row" +
      (compact ? " compact" : "") +
      (entry.ordinal === selectedOrdinal ? " active" : "");
    row.dataset.ordinal = String(entry.ordinal);

    const top = document.createElement("span");
    top.className = "replay-query-row-top";
    const frame = document.createElement("span");
    frame.className = "replay-query-frame";
    frame.textContent = `F${entry.frame}`;
    const kind = document.createElement("span");
    kind.className = "replay-query-kind";
    kind.textContent = queryKindLabel(entry.kind);
    const tag = document.createElement("span");
    tag.className = "replay-query-tag";
    tag.textContent = entry.tagName ? entry.tagName : "untagged";
    top.append(frame, kind, tag);

    const desc = document.createElement("span");
    desc.className = "replay-query-desc";
    desc.textContent = queryProbeSummary(entry);

    row.append(top, desc);
    row.title = queryDetailLines(entry, wasm.replay_time_step())
      .map(([key, value]) => `${key}: ${value}`)
      .join("\n");
    row.addEventListener("click", () => selectEntry(entry));
    return row;
  }

  function markSelectedRows() {
    root.querySelectorAll<HTMLButtonElement>(".replay-query-row").forEach((row) => {
      row.classList.toggle("active", row.dataset.ordinal === String(selectedOrdinal));
    });
  }

  function renderDetail(entry: ReplayQueryEntry) {
    detail.replaceChildren();
    const grid = document.createElement("dl");
    grid.className = "replay-query-detail-grid";
    for (const [key, value] of queryDetailLines(entry, wasm.replay_time_step())) {
      const dt = document.createElement("dt");
      dt.textContent = key;
      const dd = document.createElement("dd");
      dd.textContent = value;
      grid.append(dt, dd);
    }
    detail.appendChild(grid);
  }

  function selectEntry(entry: ReplayQueryEntry) {
    selectedOrdinal = entry.ordinal;
    markSelectedRows();
    renderDetail(entry);
    options.onJumpEntry(entry);
  }

  function renderSearchResults(response: ReplayQuerySearchResponse) {
    totalBadge.textContent = response.total > 0 ? String(response.total) : "";
    resultList.replaceChildren();

    if (response.total === 0) {
      const empty = document.createElement("div");
      empty.className = "replay-query-empty";
      empty.textContent = "No spatial queries match this recording.";
      resultList.appendChild(empty);
      status.textContent = "Try clearing the search or choosing another kind.";
      return;
    }

    if (response.returned < response.total) {
      status.textContent = `${response.total} matches; showing first ${response.returned}. Refine by tag, coordinate, or frame.`;
    } else {
      status.textContent = `${response.total} queries found. Click a result to jump to its frame.`;
    }

    for (const entry of response.entries) {
      resultList.appendChild(makeRow(entry, false));
    }
    resultList.scrollTop = 0;
  }

  function runSearch() {
    const query = searchInput.value.trim();
    const kind = Number(kindSelect.value);
    let response: ReplayQuerySearchResponse;
    try {
      response = JSON.parse(
        wasm.replay_query_search(query, kind, SEARCH_LIMIT),
      ) as ReplayQuerySearchResponse;
    } catch (error) {
      console.error("replay query search failed", error);
      response = { total: 0, returned: 0, limit: SEARCH_LIMIT, entries: [] };
    }
    renderSearchResults(response);
  }

  function scheduleSearch() {
    if (searchTimer !== undefined) clearTimeout(searchTimer);
    searchTimer = setTimeout(runSearch, SEARCH_DEBOUNCE_MS);
  }

  function renderMarkers() {
    options.markerLayer.replaceChildren();
    const totalFrames = wasm.replay_frame_count();
    for (const marker of markers) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "replay-query-marker";
      button.dataset.frame = String(marker.frame);
      const label = `Frame ${marker.frame} · ${marker.count} query${marker.count === 1 ? "" : "ies"}`;
      button.title = label;
      button.setAttribute("aria-label", label);
      const percent =
        totalFrames > 0 ? Math.min(100, Math.max(0, (marker.frame / totalFrames) * 100)) : 0;
      button.style.left = `${percent}%`;
      button.addEventListener("click", () => options.onSeekFrame(marker.frame));
      options.markerLayer.appendChild(button);
    }
    updateMarkerActive();
  }

  function updateMarkerActive() {
    options.markerLayer
      .querySelectorAll<HTMLButtonElement>(".replay-query-marker")
      .forEach((marker) => {
        marker.classList.toggle("active", Number(marker.dataset.frame) === currentFrame);
      });
  }

  function updateCurrentFrame(frame: number) {
    currentFrame = frame;
    updateMarkerActive();
    currentList.replaceChildren();

    let entries: ReplayQueryEntry[] = [];
    try {
      entries = JSON.parse(wasm.replay_query_frame(frame)) as ReplayQueryEntry[];
    } catch (error) {
      console.error("replay current-frame query load failed", error);
    }

    currentCount.textContent = entries.length > 0 ? String(entries.length) : "";
    if (entries.length === 0) {
      const empty = document.createElement("div");
      empty.className = "replay-query-empty replay-query-current-empty";
      empty.textContent = `Frame ${frame} has no recorded spatial queries.`;
      currentList.appendChild(empty);
      return;
    }

    for (const entry of entries) currentList.appendChild(makeRow(entry, true));
    markSelectedRows();
  }

  searchInput.addEventListener("input", scheduleSearch);
  kindSelect.addEventListener("change", runSearch);

  return {
    root,
    reload() {
      selectedOrdinal = null;
      currentFrame = wasm.replay_frame();
      searchInput.value = "";
      kindSelect.value = "-1";
      detail.replaceChildren();
      try {
        const parsed = JSON.parse(wasm.replay_query_markers()) as QueryMarker[];
        markers = Array.isArray(parsed) ? parsed : [];
      } catch (error) {
        console.error("replay query markers load failed", error);
        markers = [];
      }
      renderMarkers();
      runSearch();
      updateCurrentFrame(currentFrame);
    },
    setFrame(frame: number) {
      if (frame === currentFrame) return;
      updateCurrentFrame(frame);
    },
  };
}
