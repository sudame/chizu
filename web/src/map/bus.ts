// 路線バスの、届いた数の読み方と、道路を押して路線を引く道具と、停留所の描き方。
// バスの路線は、鉄道の路線と同じ一覧と主題図に並べるので、同じ形（`RailLineInfo`）にして渡す。

import type { CommandMessage } from "../protocol/messages.ts";
import type { BusGrip, InsertHandle } from "./bus-grip.ts";
import type { LineRef } from "./line-tool.ts";
import { lineColorCode, MAX_LINE_TRAINS, type RailLineInfo } from "./lines.ts";
import { WALKER_COLOR } from "./mover-colors.ts";
import { type Color, hex } from "./palette.ts";
import { Geometry, type Tile, type Triangle } from "./roads.ts";
import { LINE_MONEY, type LineStat, lineMoneyAt } from "./transit.ts";

/** バス停まで歩く範囲（マス）。chizu-core の BUS_WALK_RADIUS と同じ。 */
export const BUS_WALK_RADIUS = 40;

/** 降りた所から歩いて乗り換えられる距離（マス）。chizu-core の CHANGE_WALK_RADIUS と同じ。 */
export const CHANGE_WALK_RADIUS = 25;

/** chizu-wasm の buses の数の個数。 */
const NETWORK_STOP = 6;
const NETWORK_CALL = 6;
const NETWORK_LINE = 8;
const STATS_STOP = 7;
const STATS_LINE = 14;

/** バス停。`at` はバスの停まるマス、`step` は道路の向きである。 */
export type BusStop = { index: number; generation: number; at: Tile; step: Tile };

/** 路線の停留所。`middle` は次の停留所までの道の真ん中で、往復する路線の終点では null。 */
export type BusCall = { index: number; generation: number; at: Tile; middle: Tile | null };

export type BusLineInfo = RailLineInfo & { calls: BusCall[] };

export type BusNetwork = { stops: BusStop[]; lines: BusLineInfo[] };

/** バス停と路線の数の並びを読む。 */
export function parseBusNetwork(data: ArrayLike<number>): BusNetwork {
  const at = (i: number) => data[i] ?? 0;
  const tile = (i: number): Tile => ({ x: at(i), y: at(i + 1) });
  const stops = Array.from({ length: at(0) }, (_, k) => {
    const i = 2 + k * NETWORK_STOP;
    return { index: at(i), generation: at(i + 1), at: tile(i + 2), step: tile(i + 4) };
  });
  const lines: BusLineInfo[] = [];
  let i = 2 + stops.length * NETWORK_STOP;
  for (let k = 0; k < at(1); k++) {
    const buses = at(i + 3);
    const calls = Array.from({ length: at(i + 6) }, (_, s) => {
      const c = i + NETWORK_LINE + s * NETWORK_CALL;
      const middle = Number.isNaN(at(c + 4)) ? null : tile(c + 4);
      return { index: at(c), generation: at(c + 1), at: tile(c + 2), middle };
    });
    const tracksAt = i + NETWORK_LINE + calls.length * NETWORK_CALL;
    const tracks = Array.from({ length: at(i + 7) }, (_, t) => ({
      a: tile(tracksAt + t * 4),
      b: tile(tracksAt + t * 4 + 2),
    }));
    lines.push({
      index: at(i),
      generation: at(i + 1),
      looped: at(i + 2) === 1,
      trains: buses,
      cap: MAX_LINE_TRAINS,
      allowed: buses,
      turnCap: MAX_LINE_TRAINS,
      turnLimit: null,
      capLimit: null,
      turnZone: null,
      stopped: false,
      headway: at(i + 4),
      roundTrip: at(i + 5),
      stations: calls.map((c) => c.at),
      calls,
      tracks,
      waitPlaces: 0,
      sharedWith: [],
    });
    i = tracksAt + tracks.length * 4;
  }
  return { stops, lines };
}

/** 歩いて乗り換えられる 2 か所。 */
export type ChangeWalk = { a: Tile; b: Tile };

/** 地図に出す、歩いて乗り換えられるバス停と駅の組の並びを読む。どの組を出すかは chizu-wasm の buses が絞る。 */
export function parseChanges(data: ArrayLike<number>): ChangeWalk[] {
  const at = (i: number) => data[i] ?? 0;
  return Array.from({ length: Math.floor(data.length / 4) }, (_, k) => ({
    a: { x: at(k * 4), y: at(k * 4 + 1) },
    b: { x: at(k * 4 + 2), y: at(k * 4 + 3) },
  }));
}

/** 足あとの間隔と半径（マス）と、画面での半径の下限（ピクセル）。白い縁は、路線の色の上でも見分けるために付ける。 */
const STEP_GAP = 2;
const STEP_HALF = 0.42;
const STEP_PX = 2;
const STEP_EDGE = 0.25;
const STEP_EDGE_PX = 1.2;

/** 歩いて乗り換えられる 2 か所のあいだに、歩く人と同じ紫の点を並べる。 */
export function changeSteps(g: Geometry, { a, b }: ChangeWalk): void {
  const count = Math.max(1, Math.round(Math.hypot(b.x - a.x, b.y - a.y) / STEP_GAP));
  const [r, green, blue] = WALKER_COLOR;
  for (const [half, px, color] of [
    [STEP_HALF + STEP_EDGE, STEP_PX + STEP_EDGE_PX, hex("#ffffff")],
    [STEP_HALF, STEP_PX, [r, green, blue, 1] as Color],
  ] as const) {
    for (let k = 0; k <= count; k++) {
      const t = k / count;
      g.disc(a.x + (b.x - a.x) * t + 0.5, a.y + (b.y - a.y) * t + 0.5, half, color, px, 8);
    }
  }
}

export type BusStopStat = {
  index: number;
  generation: number;
  waiting: number;
  boarded: number;
  dayBoarded: number;
  dayAlighted: number;
  leftBehind: boolean;
};

export type BusStats = { stops: BusStopStat[]; lines: LineStat[] };

/** バス停と路線の、混み具合と乗る人の数の並びを読む。 */
export function parseBusStats(data: ArrayLike<number>): BusStats {
  const at = (i: number) => data[i] ?? 0;
  const stops = Array.from({ length: at(0) }, (_, k) => {
    const i = 2 + k * STATS_STOP;
    return {
      index: at(i),
      generation: at(i + 1),
      waiting: at(i + 2),
      boarded: at(i + 3),
      dayBoarded: at(i + 4),
      dayAlighted: at(i + 5),
      leftBehind: at(i + 6) === 1,
    };
  });
  const linesAt = 2 + stops.length * STATS_STOP;
  let tracksAt = linesAt + at(1) * STATS_LINE;
  const lines = Array.from({ length: at(1) }, (_, k) => {
    const i = linesAt + k * STATS_LINE;
    const count = at(i + 8);
    const from = tracksAt;
    tracksAt += count;
    return {
      index: at(i),
      generation: at(i + 1),
      loadPermille: at(i + 2),
      boarded: at(i + 3),
      waiting: at(i + 4),
      leftBehindStops: at(i + 5),
      aboard: at(i + 6),
      running: at(i + 7),
      ...lineMoneyAt(data, i + LINE_MONEY),
      trackPermille: Array.from({ length: count }, (_, t) => at(from + t)),
    };
  });
  return { stops, lines };
}

/** 道路を押してバスの路線を引く道具の、途中の状態。 */
export type BusDraft = {
  /** 路線ができるまでの、最初の停留所。 */
  first: Tile | null;
  /** 路線を作るコマンドを送り、できた路線がまだ届いていない。 */
  pending: boolean;
  /** 延ばす路線。押した所を、終点の先に足していく。 */
  extend: LineRef | null;
};

export const EMPTY_BUS_DRAFT: BusDraft = { first: null, pending: false, extend: null };

/** 道路のマス `at` を押したときの、コマンドと次の状態。 */
export function pressBusStop(
  draft: BusDraft,
  at: Tile,
): { command: CommandMessage | null; draft: BusDraft } {
  if (draft.pending) {
    return { command: null, draft };
  }
  if (draft.extend !== null) {
    const { index, generation } = draft.extend;
    return {
      command: {
        kind: "ExtendBusLine",
        lineIndex: index,
        lineGeneration: generation,
        atX: at.x,
        atY: at.y,
      },
      draft,
    };
  }
  const first = draft.first;
  if (first === null) {
    return { command: null, draft: { ...draft, first: at } };
  }
  return {
    command: { kind: "CreateBusLine", fromX: first.x, fromY: first.y, toX: at.x, toY: at.y },
    draft: { first, pending: true, extend: null },
  };
}

const refKey = (l: LineRef) => `${l.index}.${l.generation}`;

/** 延ばしている路線。消えていれば null。 */
export function busTarget<T extends RailLineInfo>(draft: BusDraft, lines: readonly T[]): T | null {
  const e = draft.extend;
  return e === null ? null : (lines.find((l) => refKey(l) === refKey(e)) ?? null);
}

/** 路線の一覧が届いたあとの状態。できた路線は続けて延ばせるようにし、消えたか環状になった路線は手放す。 */
export function adoptBusLines(
  draft: BusDraft,
  lines: readonly RailLineInfo[],
  known: ReadonlySet<string>,
): BusDraft {
  if (draft.pending) {
    const made = lines.find((l) => !known.has(refKey(l)));
    return made === undefined
      ? draft
      : {
          first: null,
          pending: false,
          extend: { index: made.index, generation: made.generation },
        };
  }
  const target = busTarget(draft, lines);
  return draft.extend !== null && (target === null || target.looped) ? EMPTY_BUS_DRAFT : draft;
}

const WHITE: Color = hex("#ffffff");
const INK: Color = hex("#202124");
/** どの路線の色でもない、押す前の停留所の色。 */
const PENDING_COLOR = "#5f6b7a";

/** 停留所の丸い標識。路線の色の丸に白い輪を重ね、縮小しても数ピクセルを残す。 */
export function stopSign(g: Geometry, x: number, y: number, r: number, color: Color): void {
  g.disc(x, y, r, WHITE, r * 10, 24);
  g.disc(x, y, r * 0.78, color, r * 7.8, 24);
  g.disc(x, y, r * 0.36, WHITE, r * 3.6, 24);
}

/** 停留所を使う最初の路線の色。 */
function stopColor(stop: Tile, lines: readonly RailLineInfo[]): Color {
  const line = lines.find((l) => l.stations.some((s) => s.x === stop.x && s.y === stop.y));
  return hex(line === undefined ? PENDING_COLOR : lineColorCode(line.index));
}

/** ふだんの地図の停留所。道路の両側の歩道に標識を立てる。 */
export function busStopMesh(net: BusNetwork): Geometry {
  const g = new Geometry(net.stops[0]?.at ?? { x: 0, y: 0 });
  for (const s of net.stops) {
    const len = Math.hypot(s.step.x, s.step.y) || 1;
    const [nx, ny] = [(-s.step.y / len) * 0.44, (s.step.x / len) * 0.44];
    for (const side of [-1, 1]) {
      const [x, y] = [s.at.x + 0.5 + nx * side, s.at.y + 0.5 + ny * side];
      g.disc(x, y, 0.15, INK, 0);
      g.disc(x, y, 0.13, stopColor(s.at, net.lines), 0);
      g.disc(x, y, 0.06, WHITE, 0);
    }
  }
  return g;
}

const PLUS_ARM = 0.16;
/** 半分の大きさを 1 とした「＋」。 */
const PLUS: Triangle[] = [
  [1, PLUS_ARM],
  [PLUS_ARM, 1],
].flatMap(([w = 0, h = 0]): Triangle[] => [
  [
    [-w, -h],
    [w, -h],
    [w, h],
  ],
  [
    [-w, -h],
    [w, h],
    [-w, h],
  ],
]);

/** 路線の途中をつまむ印。白い丸に、路線の色の「＋」を描く。 */
function insertSign(g: Geometry, at: Tile, color: Color): void {
  const [x, y] = [at.x + 0.5, at.y + 0.5];
  g.disc(x, y, 0.7, color, 9, 24);
  g.disc(x, y, 0.56, WHITE, 7.2, 24);
  g.shape(x, y, 0.36, color, PLUS, 4.6);
}

/** 途中をつまめる路線。延ばす路線を選んでいれば、それだけにする。 */
export function openLines(net: BusNetwork, draft: BusDraft): BusLineInfo[] {
  const target = busTarget(draft, net.lines);
  return target === null ? net.lines : [target];
}

const tileKey = (t: Tile) => `${t.x},${t.y}`;
const REFUSED: Color = hex("#d93025");
const LIFTED: Color = hex("#9aa0a6");

type Next = { at: Tile; ok: boolean } | null;

/** 次に決まる停留所と、そこから乗れる範囲と、歩いて乗り換えられる所。`own` は乗り換える先に数えないマス。 */
function nextStop(
  g: Geometry,
  net: BusNetwork,
  next: Next,
  color: Color,
  own: ReadonlySet<string>,
  stationDoors: readonly (readonly Tile[])[],
): void {
  if (next?.ok) {
    // 置く前に、ここから歩いて乗り換えられる、ほかの路線の停留所と駅を見せる
    const distance = (t: Tile) => Math.hypot(t.x - next.at.x, t.y - next.at.y);
    // 出入口が 2 つある駅は、近いほうへ歩く
    const doors = stationDoors.flatMap((d) =>
      [...d].sort((a, b) => distance(a) - distance(b)).slice(0, 1),
    );
    for (const at of [...net.stops.map((s) => s.at), ...doors]) {
      const far = distance(at);
      if (far > 0 && far <= CHANGE_WALK_RADIUS && !own.has(tileKey(at))) {
        changeSteps(g, { a: next.at, b: at });
      }
    }
    const [r, green, b] = color;
    g.circle(
      next.at.x + 0.5,
      next.at.y + 0.5,
      BUS_WALK_RADIUS,
      [r, green, b, 0.08],
      [r, green, b, 0.9],
      2,
    );
  }
}

/** 停留所 `mine` のうち、路線 `lines` のほかに停まる路線がないマス。乗り換える先がない。 */
function onlyOn(net: BusNetwork, lines: readonly RailLineInfo[], mine: readonly Tile[]) {
  const rest = net.lines.filter((l) => !lines.some((x) => refKey(x) === refKey(l)));
  const others = new Set(rest.flatMap((l) => l.stations.map(tileKey)));
  return new Set(mine.map(tileKey).filter((k) => !others.has(k)));
}

/** 道具を使っているあいだに重ねる、路線の停留所と、次に決まる停留所と、そこまでの線。 */
export function busPreview(
  net: BusNetwork,
  draft: BusDraft,
  next: Next,
  stationDoors: readonly (readonly Tile[])[] = [],
  handles: readonly InsertHandle[] = [],
): Geometry {
  const target = busTarget(draft, net.lines);
  const last = target?.stations.at(-1) ?? draft.first;
  const g = new Geometry(last ?? next?.at ?? net.stops[0]?.at ?? { x: 0, y: 0 });
  const color = hex(target === null ? "#1a73e8" : lineColorCode(target.index));
  if (last !== null && last !== undefined && next !== null) {
    const [r, green, b] = next.ok ? color : REFUSED;
    g.segment(last, next.at, 0.35, [r, green, b, 0.5], 3);
  }
  const mine = target?.stations ?? (draft.first === null ? [] : [draft.first]);
  const own = onlyOn(net, target === null ? [] : [target], mine);
  nextStop(g, net, next, color, own, stationDoors);
  for (const { line, at } of handles) {
    insertSign(g, at, hex(lineColorCode(line.index)));
  }
  for (const s of net.stops) {
    stopSign(g, s.at.x + 0.5, s.at.y + 0.5, 0.7, stopColor(s.at, net.lines));
  }
  for (const s of mine) {
    stopSign(g, s.x + 0.5, s.y + 0.5, 1.1, color);
  }
  if (next !== null) {
    stopSign(g, next.at.x + 0.5, next.at.y + 0.5, 1.1, next.ok ? color : REFUSED);
  }
  return g;
}

/** 停留所か路線の途中をつまんでいるあいだに重ねる、となりの停留所からの線と、離すと決まる停留所。 */
export function gripPreview(
  net: BusNetwork,
  grip: BusGrip,
  next: Next,
  stationDoors: readonly (readonly Tile[])[] = [],
): Geometry {
  const g = new Geometry(grip.at);
  const color = hex(grip.links[0]?.color ?? PENDING_COLOR);
  if (next !== null) {
    for (const { from, color: code } of grip.links) {
      const [r, green, b] = next.ok ? hex(code) : REFUSED;
      g.segment(from, next.at, 0.35, [r, green, b, 0.6], 3);
    }
  }
  const ref = grip.kind === "move" ? grip.stop : null;
  const has = (l: BusLineInfo) =>
    grip.kind === "insert"
      ? refKey(l) === refKey(grip.line)
      : l.calls.some((c) => ref !== null && refKey(c) === refKey(ref));
  const own = onlyOn(net, net.lines.filter(has), grip.taken);
  if (grip.kind === "move") {
    own.add(tileKey(grip.at));
  }
  nextStop(g, net, next, color, own, stationDoors);
  for (const s of net.stops) {
    const lifted = grip.kind === "move" && tileKey(s.at) === tileKey(grip.at);
    stopSign(g, s.at.x + 0.5, s.at.y + 0.5, 0.7, lifted ? LIFTED : stopColor(s.at, net.lines));
  }
  if (next !== null) {
    stopSign(g, next.at.x + 0.5, next.at.y + 0.5, 1.4, next.ok ? color : REFUSED);
  }
  return g;
}
