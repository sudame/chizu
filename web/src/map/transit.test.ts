import { describe, expect, test } from "vitest";
import { TRAFFIC_LEVELS } from "./layers.ts";
import type { RailLineInfo } from "./lines.ts";
import { VERTEX_FLOATS } from "./roads.ts";
import type { RailStation } from "./station.ts";
import { STATION_WALK_RADIUS } from "./tools.ts";
import {
  BUNDLE_HALF,
  CROWD_LEVELS,
  crowdLevel,
  householdsText,
  parseRailStats,
  RAIL_STATS_HEADER,
  RAIL_STATS_LINE,
  RAIL_STATS_STATION,
  stationCrowded,
  stationRadius,
  transitMeshes,
  transitTexts,
  WAITING_ALERT,
} from "./transit.ts";

// 駅 1 つ：添え字、世代、min の x、y、出入口 2 つの x、y、あるか、世帯、車を持てない世帯、待つ人、乗った人、直近 24 時間に乗った人と降りた人、残ったか、ほかの駅と重なる世帯
const station = (over: Partial<Record<number, number>> = {}): number[] => {
  const base = [3, 0, 10, 20, 12, 22, 1, 0, 0, 0, 40, 6, 5, 100, 50, 40, 0, 30];
  return base.map((v, i) => over[i] ?? v);
};
const line = (over: Partial<Record<number, number>> = {}): number[] => {
  const base = [0, 0, 450, 300, 12, 1, 80, 2, 0, 8, 1, 400, 900, 50];
  return base.map((v, i) => over[i] ?? v);
};
// 路線の並びのあとに続く、線路ごとの乗車率は crowds に渡す
const data = (
  stations: number[][],
  lines: number[][],
  crowds: number[] = [],
  gaveUp = 7,
  evicted = 2,
) => [
  stations.length,
  lines.length,
  gaveUp,
  evicted,
  ...stations.flat(),
  ...lines.flat(),
  ...crowds,
];

describe("rail_stats を読む", () => {
  test("駅と路線の数を、見出しと並びの個数どおりに読む", () => {
    expect(RAIL_STATS_HEADER).toBe(4);
    const stats = parseRailStats(500, data([station(), station({ 0: 4, 12: 150 })], [line()]));
    expect(stats.tick).toBe(500);
    expect([stats.gaveUp, stats.evicted]).toEqual([7, 2]);
    expect(stats.stations).toHaveLength(2);
    expect(stats.stations[0]).toMatchObject({
      index: 3,
      min: { x: 10, y: 20 },
      doors: [{ x: 12, y: 22 }],
      households: 40,
      carless: 6,
      waiting: 5,
      boarded: 100,
      dayBoarded: 50,
      dayAlighted: 40,
      leftBehind: false,
      shared: 30,
    });
    expect(stats.stations[1]?.waiting).toBe(150);
    expect(stats.lines).toEqual([
      {
        index: 0,
        generation: 0,
        loadPermille: 450,
        boarded: 300,
        waiting: 12,
        leftBehindStops: 1,
        aboard: 80,
        running: 2,
        trackPermille: [],
        fare: 8,
        ownFare: true,
        dayFares: 400,
        upkeep: 900,
        dayBoarded: 50,
      },
    ]);
  });

  test("線路ごとの乗車率を、路線の順に分けて読む", () => {
    const lines = [line({ 8: 2 }), line({ 0: 1, 8: 0 }), line({ 0: 2, 8: 1 })];
    const stats = parseRailStats(0, data([station()], lines, [100, 200, 300]));
    expect(stats.lines.map((l) => l.trackPermille)).toEqual([[100, 200], [], [300]]);
  });

  test("出入口は、ある側だけを読む", () => {
    const doors = (over: Partial<Record<number, number>>) =>
      parseRailStats(0, data([station(over)], [])).stations[0]?.doors;
    expect(doors({ 6: 0 })).toEqual([]);
    expect(doors({ 7: 12, 8: 18, 9: 1 })).toEqual([
      { x: 12, y: 22 },
      { x: 12, y: 18 },
    ]);
  });

  test("途中で切れた数は、読めたところまでにする", () => {
    const full = data([station(), station()], [line()]);
    expect(
      parseRailStats(0, full.slice(0, RAIL_STATS_HEADER + RAIL_STATS_STATION + 3)),
    ).toMatchObject({ stations: [{ index: 3 }], lines: [] });
    expect(parseRailStats(0, full.slice(0, full.length - 1)).lines).toHaveLength(0);
    expect(RAIL_STATS_LINE).toBe(14);
    expect(parseRailStats(0, []).stations).toEqual([]);
  });
});

describe("混み具合と駅の丸", () => {
  test("乗車率から、座れる、立つ、すし詰め、乗りきれないの段を選ぶ", () => {
    expect([0, 349, 350, 699, 700, 999, 1000, 5000].map(crowdLevel)).toEqual([
      0, 0, 1, 1, 2, 2, 3, 3,
    ]);
    expect(CROWD_LEVELS.map((l) => l.color)).toEqual(TRAFFIC_LEVELS.map((l) => l.color));
  });

  test("駅の丸は乗り降りが多いほど大きく、上限で止まる", () => {
    expect(stationRadius(0)).toBeLessThan(stationRadius(100));
    expect(stationRadius(1_000_000)).toBe(5);
  });

  test("乗りきれない人が残ったか、待つ人が多い駅に印を付ける", () => {
    const [ok, left, many] = parseRailStats(
      0,
      data([station(), station({ 16: 1 }), station({ 12: WAITING_ALERT })], []),
    ).stations;
    expect([ok, left, many].map((s) => s !== undefined && stationCrowded(s))).toEqual([
      false,
      true,
      true,
    ]);
  });
});

describe("メッシュ", () => {
  const info = (over: Partial<RailLineInfo> = {}): RailLineInfo => ({
    index: 0,
    generation: 0,
    looped: false,
    trains: 2,
    cap: 4,
    allowed: 2,
    turnCap: 16,
    turnLimit: null,
    capLimit: null,
    turnZone: null,
    stopped: false,
    headway: 300,
    roundTrip: 600,
    stations: [],
    tracks: [{ a: { x: 12, y: 22 }, b: { x: 112, y: 22 } }],
    waitPlaces: 3,
    sharedWith: [],
    ...over,
  });
  const sites: RailStation[] = [
    { min: { x: 10, y: 20 }, max: { x: 19, y: 22 }, toward: { x: 0, y: 1 }, doors: [] },
  ];

  test("円は出入口から描き、出入口のない駅には描かない", () => {
    const stats = parseRailStats(0, data([station()], [line()]));
    const m = transitMeshes([info()], sites, stats);
    // 円は多角形の三角形と縁の線で、頂点がある
    expect(m.circles.vertexCount).toBeGreaterThan(0);
    const none = parseRailStats(0, data([station({ 6: 0 })], [line()]));
    expect(transitMeshes([info()], sites, none).circles.vertexCount).toBe(0);
    expect(STATION_WALK_RADIUS).toBe(64);
  });

  test("出入口が 2 つある駅は、合わせた範囲を 1 つだけ描き、どちらの出入口からも半径まで届く", () => {
    const one = parseRailStats(0, data([station()], []));
    const two = parseRailStats(0, data([station({ 7: 12, 8: 18, 9: 1 })], []));
    const mesh = transitMeshes([], sites, two).circles;
    // 円を 2 つ重ねるより少ない頂点で済む
    const single = transitMeshes([], sites, one).circles.vertexCount;
    expect(mesh.vertexCount).toBeLessThan(single * 1.2);
    const words = mesh.build();
    const ys = Array.from(
      { length: mesh.vertexCount },
      (_, k) => words[k * VERTEX_FLOATS + 1] ?? 0,
    );
    expect(Math.max(...ys) + mesh.origin.y).toBeCloseTo(22.5 + 64, 3);
    expect(Math.min(...ys) + mesh.origin.y).toBeCloseTo(18.5 - 64, 3);
  });

  test("駅のあいだごとに、混み具合の色で縁取り、混むほど太くする", () => {
    const tracks = [
      { a: { x: 12, y: 22 }, b: { x: 112, y: 22 } },
      { a: { x: 112, y: 22 }, b: { x: 212, y: 22 } },
    ];
    const mesh = (crowds: number[]) =>
      transitMeshes(
        [info({ tracks })],
        sites,
        parseRailStats(0, data([station()], [line({ 8: 2 })], crowds)),
      ).lines;
    const quiet = mesh([0, 0]);
    const mixed = mesh([0, 1000]);
    expect(mixed.vertexCount).toBe(quiet.vertexCount);
    const [q, m] = [[...quiet.build()], [...mixed.build()]];
    // 縁取り、白い隙間、線の順に、それぞれ線路の順に積む。変わるのは 2 本めの線路の縁取りだけである
    const piece = q.length / 6;
    expect(m.slice(0, piece)).toEqual(q.slice(0, piece));
    expect(m.slice(piece, 2 * piece)).not.toEqual(q.slice(piece, 2 * piece));
    expect(m.slice(2 * piece)).toEqual(q.slice(2 * piece));
    // 縁の中心線からの距離は 5 番めの数
    expect(m[piece + 4]).toBeGreaterThan(q[piece + 4] ?? 0);
  });

  test("並んだ路線がどれだけ混んでいても、縁取りは重ならず、束の外の側だけが太くなる", () => {
    const lines = [0, 1, 2].map((index) => info({ index }));
    const edges = (loads: number[]) => {
      const rows = lines.map((l) => line({ 0: l.index, 8: 1 }));
      const words = transitMeshes(
        lines,
        sites,
        parseRailStats(0, data([station()], rows, loads)),
      ).lines.build();
      // 縁取り 3 本ぶんの、左右の縁の位置（マス）
      return lines
        .map((_, k) =>
          [0, 1].map((v) => {
            const i = (k * 6 + v) * VERTEX_FLOATS;
            return (words[i + 3] ?? 0) * (words[i + 4] ?? 0);
          }),
        )
        .map((pair) => pair.sort((a, b) => a - b))
        .sort((a, b) => (a[0] ?? 0) - (b[0] ?? 0));
    };
    const [quiet, busy] = [edges([0, 0, 0]), edges([700, 1000, 700])];
    expect(busy[0]?.[1]).toBeCloseTo(busy[1]?.[0] ?? 0, 5);
    expect(busy[1]?.[1]).toBeCloseTo(busy[2]?.[0] ?? 0, 5);
    expect(busy[1]).toEqual(quiet[1]);
    expect(busy[0]?.[0]).toBeLessThan(quiet[0]?.[0] ?? 0);
    expect(busy[2]?.[1]).toBeGreaterThan(quiet[2]?.[1] ?? 0);
  });

  test("同じ線路を何本の路線が通っても、束は線路の真ん中に載り、隣と隙間なく並ぶ", () => {
    for (const n of [1, 2, 3, 4, 6]) {
      const lines = Array.from({ length: n }, (_, index) => info({ index }));
      const mesh = transitMeshes(lines, sites, null).lines;
      const words = mesh.build();
      // 空いた縁取り n 本ぶんの、縁の位置。マスと、画面での下限の両方を見る
      const edges = (word: 4 | 5) =>
        Array.from({ length: n }, (_, k) =>
          [1, 0].map((v) => {
            const i = (k * 6 + v) * VERTEX_FLOATS;
            return (words[i + 3] ?? 0) * (words[i + word] ?? 0);
          }),
        ).sort((a, b) => (a[0] ?? 0) - (b[0] ?? 0));
      for (const word of [4, 5] as const) {
        const all = edges(word);
        const flat = all.flat();
        expect(Math.min(...flat) + Math.max(...flat)).toBeCloseTo(0, 5);
        for (const [k, [low]] of all.entries()) {
          const before = all[k - 1];
          if (before !== undefined && n <= 4) {
            expect(low).toBeCloseTo(before[1] ?? 0, 5);
          }
        }
      }
      expect(Math.max(...edges(4).flat())).toBeLessThanOrEqual(BUNDLE_HALF + 1e-6);
    }
  });

  test("高架と坂を通る路線は、床版の上に描くメッシュに分ける", () => {
    const stats = parseRailStats(0, data([station()], [line({ 8: 1 })], [0]));
    const mesh = (high: boolean) =>
      transitMeshes(
        [
          info({
            tracks: [{ a: { x: 0, y: 0 }, b: high ? { x: 9, y: 0, high } : { x: 9, y: 0 } }],
          }),
        ],
        sites,
        stats,
      );
    const [ground, ramp] = [mesh(false), mesh(true)];
    expect(ground.highLines.vertexCount).toBe(0);
    expect(ramp.lines.vertexCount).toBe(0);
    expect(ramp.highLines.vertexCount).toBe(ground.lines.vertexCount);
  });

  test("止まっている路線と、列車のいない路線には縁取りを付けない", () => {
    const stats = parseRailStats(0, data([station()], [line({ 8: 1 })], [1000]));
    const count = (over: Partial<RailLineInfo>) =>
      transitMeshes([info(over)], sites, stats).lines.vertexCount;
    expect(count({ stopped: true })).toBe(count({}) / 3);
    expect(count({ allowed: 0 })).toBe(count({}) / 3);
  });

  test("乗りきれない人がいる駅は、赤の輪を重ねるぶん頂点が増える", () => {
    const plain = parseRailStats(0, data([station()], []));
    const crowded = parseRailStats(0, data([station({ 16: 1 })], []));
    const a = transitMeshes([], sites, plain).stations.vertexCount;
    const b = transitMeshes([], sites, crowded).stations.vertexCount;
    expect(b).toBeGreaterThan(a);
  });
});

describe("世帯の数の文", () => {
  test("車を持てない世帯がいれば添える", () => {
    expect(householdsText({ households: 1200, carless: 0 })).toBe("1,200 世帯");
    expect(householdsText({ households: 1200, carless: 35 })).toBe("1,200 世帯（車を持てない 35）");
  });

  test("出入口のある駅の敷地の真ん中に文字を置く", () => {
    const sites: RailStation[] = [
      { min: { x: 10, y: 20 }, max: { x: 19, y: 22 }, toward: { x: 0, y: 1 }, doors: [] },
      { min: { x: 50, y: 20 }, max: { x: 59, y: 22 }, toward: { x: 0, y: 1 }, doors: [] },
    ];
    const stats = parseRailStats(0, data([station(), station({ 2: 50, 6: 0 })], []));
    expect(transitTexts(sites, stats)).toEqual([
      { x: 15, y: 21.5, text: "40 世帯（車を持てない 6）", short: "40 世帯" },
    ]);
    expect(transitTexts(sites, null)).toEqual([]);
  });
});
