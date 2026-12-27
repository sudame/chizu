// 線路を曲線でつないだ形（docs/map-style.md の「鉄道」）。中核の線路は 8 方向の直線で、ノードで 45 度まで折れる。
// 折れるノードの前後を円弧で丸める。円弧の端をノードから離す長さは chizu-wasm の rail_course.rs が決め、
// 列車の道筋も同じ長さで丸めるので、列車は描いた線路の上を外れない。
//
// 線路の並びは、まっすぐな部分（線路ごと）と、つなぎの部分（折れるノードを通り抜けられる線路の組ごと）の
// 片（CoursePiece）に分ける。分岐では、根元から先の 2 本へのつなぎを両方描くので、分岐器の形になる。

import type { Color } from "./palette.ts";
import type { Geometry, Tile } from "./roads.ts";

/** 中心線の上の点。`nx`、`ny` は進む向きの右の法線、`along` は片の始まりからの長さ（マス）である。 */
export type CoursePoint = { x: number; y: number; nx: number; ny: number; along: number };

/** 線路の端。 */
export type TrackEnd = "a" | "b";

export type CoursePiece = {
  points: CoursePoint[];
  length: number;
  /**
   * 片が通る線路の番号と、片を進む向きが線路の a から b の向きと同じか。まっすぐな部分は 1 本、つなぎは入る線路と
   * 出る線路の 2 本である。
   */
  tracks: readonly { track: number; forward: boolean }[];
  /** 片の始まりと終わりの高さ。地上は 0、高架は 1 で、坂はそのあいだを変わる。 */
  heights: readonly [number, number];
};

/** 片が、地上より高い所を通るか。 */
export const isHigh = (piece: Pick<CoursePiece, "heights">): boolean =>
  piece.heights[0] > 0 || piece.heights[1] > 0;

/** 円弧 1 つを分ける数。 */
const ARC_STEPS = 12;

/** 線路の端のマス。高架の端は `high` を立てる。同じマスでも、地上と高架の端は別のノードである。 */
export type RailEnd = Tile & { high?: true };

/** chizu-wasm の高さの番号（a の端が高架なら 1、b の端が高架なら 2 の和）を付けた、線路の両端。 */
export function railEnds(ax: number, ay: number, bx: number, by: number, level: number) {
  const end = (x: number, y: number, high: boolean): RailEnd =>
    high ? { x, y, high: true } : { x, y };
  return { a: end(ax, ay, (level & 1) !== 0), b: end(bx, by, (level & 2) !== 0) };
}

export const tileKey = (t: RailEnd): string => `${t.x},${t.y}${t.high ? ",high" : ""}`;

/** 折れるノードごとの、円弧の端をノードから離す長さ（マス）。 */
export type NodeCuts = ReadonlyMap<string, number>;

export function nodeCuts(
  tracks: readonly { a: RailEnd; b: RailEnd; cutA: number; cutB: number }[],
): NodeCuts {
  const out = new Map<string, number>();
  for (const t of tracks) {
    if (t.cutA > 0) {
      out.set(tileKey(t.a), t.cutA);
    }
    if (t.cutB > 0) {
      out.set(tileKey(t.b), t.cutB);
    }
  }
  return out;
}

/** 直線の 2 点。 */
function straight(ax: number, ay: number, bx: number, by: number): CoursePoint[] {
  const length = Math.hypot(bx - ax, by - ay);
  const [nx, ny] = [-(by - ay) / length, (bx - ax) / length];
  return [
    { x: ax, y: ay, nx, ny, along: 0 },
    { x: bx, y: by, nx, ny, along: length },
  ];
}

/** 角 (x, y) を、向き `d0` から `d1` へ、角の `cut` だけ手前から `cut` だけ先まで丸めた円弧。 */
function arc(
  x: number,
  y: number,
  d0: readonly [number, number],
  d1: readonly [number, number],
  cut: number,
): CoursePoint[] {
  const cross = d0[0] * d1[1] - d0[1] * d1[0];
  const turn = Math.atan2(cross, d0[0] * d1[0] + d0[1] * d1[1]);
  const radius = cut / Math.tan(turn / 2);
  const right = [-d0[1], d0[0]] as const;
  return Array.from({ length: ARC_STEPS + 1 }, (_, k) => {
    const a = (turn * k) / ARC_STEPS;
    const [sin, cos] = [Math.sin(a), Math.cos(a)];
    const forward = radius * sin - cut;
    const side = radius * (1 - cos);
    return {
      x: x + d0[0] * forward + right[0] * side,
      y: y + d0[1] * forward + right[1] * side,
      nx: right[0] * cos - d0[0] * sin,
      ny: right[1] * cos - d0[1] * sin,
      along: radius * a,
    };
  });
}

// 折れるノードから出る線路の端。`out` はノードから遠ざかる向き
type Arm = { track: number; end: TrackEnd; out: [number, number] };

/** 線路 `from` から入って `to` へ出る向きの内積。列車が通り抜けられるのは、まっすぐか 45 度の曲がりだけである。 */
const through = (from: Arm, to: Arm) => -from.out[0] * to.out[0] - from.out[1] * to.out[1];
const PASSABLE = 0.5;

/**
 * 線路の並びを片に分ける。`cuts` にないノードでは、線路をノードの中心まで描く。つなぎは、`tracks` の中の組だけを作る
 * ので、路線が通る線路だけを渡せば、路線が通らない分岐の先へは延びない。
 */
export function coursePieces(
  tracks: readonly { a: RailEnd; b: RailEnd }[],
  cuts: NodeCuts,
): CoursePiece[] {
  const pieces: CoursePiece[] = [];
  const nodes = new Map<string, Arm[]>();
  tracks.forEach(({ a, b }, track) => {
    const length = Math.hypot(b.x - a.x, b.y - a.y);
    if (length === 0) {
      return;
    }
    const [ux, uy] = [(b.x - a.x) / length, (b.y - a.y) / length];
    for (const [end, tile, sign] of [
      ["a", a, 1],
      ["b", b, -1],
    ] as const) {
      const key = tileKey(tile);
      if (cuts.has(key)) {
        const list = nodes.get(key) ?? [];
        list.push({ track, end, out: [ux * sign, uy * sign] });
        nodes.set(key, list);
      }
    }
  });
  // つなぎの相手が並びの中にない端は、円弧に譲らずにノードの中心まで描く
  const cutOf = (track: number, tile: RailEnd): number => {
    const arms = nodes.get(tileKey(tile)) ?? [];
    const self = arms.find((arm) => arm.track === track);
    const joined =
      self !== undefined && arms.some((arm) => arm !== self && through(self, arm) >= PASSABLE);
    return joined ? (cuts.get(tileKey(tile)) ?? 0) : 0;
  };
  tracks.forEach(({ a, b }, track) => {
    const length = Math.hypot(b.x - a.x, b.y - a.y);
    if (length === 0) {
      return;
    }
    const [ux, uy] = [(b.x - a.x) / length, (b.y - a.y) / length];
    const cutA = cutOf(track, a);
    const cutB = cutOf(track, b);
    if (length - cutA - cutB > 1e-6) {
      const points = straight(
        a.x + 0.5 + ux * cutA,
        a.y + 0.5 + uy * cutA,
        b.x + 0.5 - ux * cutB,
        b.y + 0.5 - uy * cutB,
      );
      pieces.push({
        points,
        length: length - cutA - cutB,
        tracks: [{ track, forward: true }],
        heights: [a.high ? 1 : 0, b.high ? 1 : 0],
      });
    }
  });
  for (const [key, arms] of nodes) {
    const cut = cuts.get(key) ?? 0;
    const [x = 0, y = 0] = key.split(",").map((v) => Number(v) + 0.5);
    arms.forEach((from, i) => {
      for (const to of arms.slice(i + 1)) {
        const d0 = [-from.out[0], -from.out[1]] as const;
        const dot = through(from, to);
        if (dot < PASSABLE) {
          continue;
        }
        const points =
          dot > 0.99
            ? straight(x - d0[0] * cut, y - d0[1] * cut, x + d0[0] * cut, y + d0[1] * cut)
            : arc(x, y, d0, to.out, cut);
        pieces.push({
          points,
          length: points.at(-1)?.along ?? 0,
          tracks: [
            { track: from.track, forward: from.end === "b" },
            { track: to.track, forward: to.end === "a" },
          ],
          heights: key.endsWith("high") ? [1, 1] : [0, 0],
        });
      }
    });
  }
  return pieces;
}

/**
 * 片に沿った帯を描く。中心線から右へ、始まりで `offset0`、終わりで `offset1`（マス）ずらす。`style` の
 * `period` は破線の周期で、正なら画面のピクセル、負なら世界の距離（マス）である。`extra` は、片の始まりと終わりで
 * 半分の太さに足す画面のピクセル数である。
 */
export function ribbon(
  g: Geometry,
  piece: Pick<CoursePiece, "points" | "length">,
  offset0: number,
  offset1: number,
  half: number,
  color: Color,
  min: number,
  period = 0,
  extra: readonly [number, number] = [0, 0],
): void {
  g.ribbon(
    piece.points.map((p) => {
      const t = piece.length > 0 ? p.along / piece.length : 0;
      const o = offset0 + (offset1 - offset0) * t;
      const wide = extra[0] + (extra[1] - extra[0]) * t;
      return { ...p, x: p.x + p.nx * o, y: p.y + p.ny * o, extra: wide };
    }),
    half,
    color,
    min,
    period,
  );
}

/** 線路ごとの横へのずれ（a から b への右が正）を、片を進む向きの、始まりと終わりのずれに直す。 */
export function pieceOffsets(
  piece: CoursePiece,
  offsetOf: (track: number) => number,
): [number, number] {
  const signed = piece.tracks.map(({ track, forward }) => (forward ? 1 : -1) * offsetOf(track));
  const first = signed[0] ?? 0;
  return [first, signed[1] ?? first];
}
