import { describe, expect, test } from "vitest";
import { GOALS_LENGTH } from "../goals.ts";
import { CITY_STATS_LENGTH } from "./city-stats.ts";
import { CHUNK_AREA, isWorkerToMain, OVERVIEW_LENGTH } from "./messages.ts";

describe("isWorkerToMain", () => {
  const ready = {
    kind: "ready",
    memory: new SharedArrayBuffer(8),
    snapshotOffset: 0,
    threads: 4,
    crossOriginIsolated: true,
    n: 3,
    sum: 6n,
    roadCosts: [250, 450, 750, 8000, 11314],
    turnLaneCost: 1500,
    serviceTable: [60000, 4, 4, 0, 25000, 2, 2, 0, 3000, 2, 2, 12, 72000, 4, 4, 240],
    seed: "0",
  };
  const roads = {
    kind: "roads",
    revision: 1,
    segments: new Float64Array([0, 0, 4, 0, 1, 0]),
    nodes: new Float64Array([0, 0, 1, 0, 0, 4, 0, 1, 0, 0]),
    turnLanes: new Float64Array(),
  };
  const chunk = { cx: -1, cy: 2, version: 3, owned: true, tiles: new ArrayBuffer(CHUNK_AREA) };

  test("正しい形のメッセージを受け入れる", () => {
    expect(isWorkerToMain(ready)).toBe(true);
    const { seed: _, ...noSeed } = ready;
    expect(isWorkerToMain(noSeed)).toBe(false);
    expect(isWorkerToMain({ kind: "error", message: "失敗" })).toBe(true);
    expect(isWorkerToMain({ kind: "chunks", chunks: [chunk] })).toBe(true);
    expect(isWorkerToMain({ kind: "chunks", chunks: [] })).toBe(true);
    expect(isWorkerToMain(roads)).toBe(true);
    const probe = { kind: "service-probe", service: "WaterPump", x: 3, y: -4 };
    const answer = { ...probe, sites: [[], [0, 0, 0], [], []], carless: 0, doors: [] };
    expect(isWorkerToMain({ ...answer, results: [null, "道路に面していない", null, null] })).toBe(
      true,
    );
    expect(isWorkerToMain({ ...answer, results: [null, null, null] })).toBe(false);
    expect(isWorkerToMain({ ...answer, results: [null, 1, null, null] })).toBe(false);
    // 敷地の様子は 4 つの向きの数の並びで届く
    expect(isWorkerToMain({ ...answer, results: [null, null, null, null], sites: [[]] })).toBe(
      false,
    );
    // 共同の駐車場の届く範囲の世帯の数が、数でなければ受け取らない
    expect(
      isWorkerToMain({ ...answer, results: [null, null, null, null], carless: undefined }),
    ).toBe(false);
    // 駅の向きごとの出入口は配列で届く
    expect(isWorkerToMain({ ...answer, results: [null, null, null, null], doors: 3 })).toBe(false);
    const stats = {
      kind: "rail-stats",
      tick: 10,
      stats: new Float64Array(4),
      buses: new Float64Array(2),
      changes: new Float64Array(0),
    };
    expect(isWorkerToMain(stats)).toBe(true);
    expect(isWorkerToMain({ ...stats, tick: 1.5 })).toBe(false);
    expect(isWorkerToMain({ ...stats, stats: [0, 0, 0, 0] })).toBe(false);
    const stop = { kind: "bus-probe", x: 3, y: 4, reason: null, atX: 3, atY: 5, existing: false };
    expect(isWorkerToMain({ ...stop, cost: 200 })).toBe(true);
    expect(isWorkerToMain({ ...stop, cost: null })).toBe(false);
    const inspect = { kind: "inspect", query: { kind: "tile", x: 3, y: -4 }, info: [], detail: [] };
    expect(isWorkerToMain(inspect)).toBe(true);
    expect(isWorkerToMain({ ...inspect, info: [2, 1, 1200, 1200] })).toBe(true);
    expect(isWorkerToMain({ ...inspect, info: ["a"] })).toBe(false);
    expect(isWorkerToMain({ ...inspect, query: { kind: "tile", x: 1.5, y: 0 } })).toBe(false);
    const byTarget = { kind: "target", target: [1, 5, 2] };
    expect(isWorkerToMain({ ...inspect, query: byTarget })).toBe(true);
    expect(isWorkerToMain({ ...inspect, query: { kind: "target", target: [1, 5] } })).toBe(false);
    const buildings = {
      kind: "buildings",
      buildings: new Float64Array(7),
      facilities: new Float64Array(5),
      lots: new Float64Array(0),
      stats: [...Array.from({ length: CITY_STATS_LENGTH }, (_, i) => i), 0, 0, 0, 0],
      tick: 0,
    };
    expect(isWorkerToMain({ ...buildings, facilities: new Float64Array(4) })).toBe(false);
    expect(isWorkerToMain(buildings)).toBe(true);
    expect(isWorkerToMain({ ...buildings, buildings: new Float64Array(5) })).toBe(false);
    expect(isWorkerToMain({ ...buildings, stats: [1, 2] })).toBe(false);
    expect(isWorkerToMain({ ...buildings, tick: undefined })).toBe(false);
    // 駐車場の形は、見出しの長方形と枠の並びの数のとおりに続く
    const lot = [10, 12, 3, 0, 1, 1, 0, 0, 10, 12, 11, 13, 10, 12, 11, 13, 1, 0, 3];
    // 私道の敷地は、私道と家の長方形が続く
    const lane = [10, 12, 1, 0, 1, 1, 1, 1, ...[10, 12, 11, 13], ...[10, 12, 11, 13, 1, 0, 1]];
    const laneLot = [...lane, ...[10, 12, 10.375, 15], ...[11, 12, 12, 13]];
    expect(isWorkerToMain({ ...buildings, lots: new Float64Array(laneLot) })).toBe(true);
    expect(isWorkerToMain({ ...buildings, lots: new Float64Array(lane) })).toBe(false);
    expect(isWorkerToMain({ ...buildings, lots: new Float64Array(lot) })).toBe(true);
    expect(isWorkerToMain({ ...buildings, lots: new Float64Array([...lot, ...lot]) })).toBe(true);
    expect(isWorkerToMain({ ...buildings, lots: new Float64Array(lot.slice(0, -1)) })).toBe(false);
    expect(isWorkerToMain({ ...buildings, lots: new Float64Array([...lot, 1]) })).toBe(false);
    expect(isWorkerToMain({ ...buildings, lots: undefined })).toBe(false);
    const overview = {
      kind: "overview",
      overview: Array.from({ length: OVERVIEW_LENGTH }, (_, i) => i),
      goals: Array.from({ length: GOALS_LENGTH }, (_, i) => i),
      stalls: [40, 12, 3],
      isolated: [10, -59, 1],
      lotShortage: [0, 1, 0, 0],
      parkingShortage: [12, 30, 1, 5],
      carless: [3, 2, 1, 0, 0, 0, 12, 20, 3],
      fires: [1, 10.5, 12, 300, 80, 900, 30, 40, 0],
      land: [0, 0, -1, 0],
      tick: 3600,
    };
    expect(isWorkerToMain(overview)).toBe(true);
    expect(isWorkerToMain({ ...overview, goals: [1] })).toBe(false);
    expect(isWorkerToMain({ ...overview, goals: undefined })).toBe(false);
    expect(isWorkerToMain({ ...overview, stalls: [] })).toBe(true);
    expect(isWorkerToMain({ ...overview, stalls: [1, 2] })).toBe(false);
    expect(isWorkerToMain({ ...overview, stalls: undefined })).toBe(false);
    expect(isWorkerToMain({ ...overview, isolated: [] })).toBe(true);
    expect(isWorkerToMain({ ...overview, isolated: [1, 2] })).toBe(false);
    expect(isWorkerToMain({ ...overview, isolated: undefined })).toBe(false);
    expect(isWorkerToMain({ ...overview, lotShortage: [0, 1] })).toBe(false);
    expect(isWorkerToMain({ ...overview, lotShortage: undefined })).toBe(false);
    expect(isWorkerToMain({ ...overview, parkingShortage: [] })).toBe(true);
    expect(isWorkerToMain({ ...overview, parkingShortage: [1, 2, 3] })).toBe(false);
    expect(isWorkerToMain({ ...overview, parkingShortage: undefined })).toBe(false);
    // 車を持てない世帯は、固定の 5 つのあとに 3 つずつの区切りが続く
    expect(isWorkerToMain({ ...overview, carless: [0, 0, 0, 0, 0, 0] })).toBe(true);
    expect(isWorkerToMain({ ...overview, carless: [0, 0, 0, 0, 0] })).toBe(false);
    expect(isWorkerToMain({ ...overview, carless: [0, 0, 0, 0, 0, 0, 1, 2] })).toBe(false);
    expect(isWorkerToMain({ ...overview, carless: undefined })).toBe(false);
    // 火事は、固定の 2 つのあとに、燃えている建物と焼け跡の位置が続く
    expect(isWorkerToMain({ ...overview, fires: [0] })).toBe(true);
    expect(isWorkerToMain({ ...overview, fires: [1, 10, 12] })).toBe(false);
    expect(isWorkerToMain({ ...overview, fires: [0, 1] })).toBe(false);
    expect(isWorkerToMain({ ...overview, fires: undefined })).toBe(false);
    expect(isWorkerToMain({ ...overview, land: [1] })).toBe(false);
    expect(isWorkerToMain({ ...overview, land: undefined })).toBe(false);
    expect(isWorkerToMain({ ...overview, tick: undefined })).toBe(false);
    expect(isWorkerToMain({ ...overview, overview: [1, 2] })).toBe(false);
    expect(
      isWorkerToMain({
        ...overview,
        overview: Array.from({ length: OVERVIEW_LENGTH }, (_, i) => (i === 8 ? "8" : i)),
      }),
    ).toBe(false);
    expect(isWorkerToMain({ kind: "outcome", id: 3, seq: 1, outcome: "Denied", reason: "x" })).toBe(
      true,
    );
    expect(isWorkerToMain({ kind: "outcome", id: 4, outcome: "Rejected" })).toBe(true);
    const layer = { cx: 0, cy: -1, version: 5, values: new ArrayBuffer(CHUNK_AREA) };
    expect(isWorkerToMain({ kind: "layer-chunks", layer: 1, chunks: [layer] })).toBe(true);
    expect(
      isWorkerToMain({
        kind: "layer-chunks",
        layer: 1,
        chunks: [{ ...layer, values: new ArrayBuffer(8) }],
      }),
    ).toBe(false);
  });

  test("形の違うメッセージを捨てる", () => {
    expect(isWorkerToMain(null)).toBe(false);
    expect(isWorkerToMain({ ...ready, memory: new ArrayBuffer(8) })).toBe(false);
    expect(isWorkerToMain({ ...ready, sum: 6 })).toBe(false);
    expect(isWorkerToMain({ kind: "unknown" })).toBe(false);
    expect(
      isWorkerToMain({ kind: "chunks", chunks: [{ ...chunk, tiles: new ArrayBuffer(8) }] }),
    ).toBe(false);
    expect(isWorkerToMain({ kind: "chunks", chunks: [{ ...chunk, cx: 0.5 }] })).toBe(false);
    expect(isWorkerToMain({ ...roads, segments: new Float64Array(4) })).toBe(false);
    expect(isWorkerToMain({ ...roads, nodes: [0, 0, 1, 0, 0] })).toBe(false);
    expect(isWorkerToMain({ kind: "mover-paths", data: new Float64Array([1, 0, 0]) })).toBe(true);
    expect(isWorkerToMain({ kind: "mover-paths", data: [1, 0, 0] })).toBe(false);
    expect(isWorkerToMain({ kind: "mover-paths", data: new Float64Array(2) })).toBe(false);
    expect(isWorkerToMain({ kind: "parked", data: new Float64Array([10, 20, 3, 1]) })).toBe(true);
    expect(isWorkerToMain({ kind: "parked", data: new Float64Array() })).toBe(true);
    expect(isWorkerToMain({ kind: "parked", data: new Float64Array(3) })).toBe(false);
    expect(isWorkerToMain({ kind: "parked", data: [10, 20, 3, 1] })).toBe(false);
    expect(isWorkerToMain({ kind: "outcome", outcome: "Applied" })).toBe(false);
    const denied = { kind: "outcome", id: 1, outcome: "Denied" };
    expect(isWorkerToMain({ ...denied, railGaps: [1, 2, 3, 4], railTurns: [5, 6] })).toBe(true);
    expect(isWorkerToMain({ ...denied, railGaps: [1, 2] })).toBe(false);
    expect(isWorkerToMain({ kind: "outcome", id: 1, seq: "1", outcome: "Applied" })).toBe(false);
    expect(isWorkerToMain({ type: "wasm_bindgen_worker_ready" })).toBe(false);
  });
});
