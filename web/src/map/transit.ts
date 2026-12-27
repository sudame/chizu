// 主題図「公共交通」（docs/map-style.md の「主題図」）。駅とバス停まで歩ける範囲、路線、駅を、薄めた地図の上に重ねる。
// 値は chizu-wasm の rail_stats が、1 秒ほどごとに送る。列車ごとの混み具合は、列車の描き方（trains.ts）が屋根の濃さで見せる。

import {
  BUS_WALK_RADIUS,
  type BusStats,
  type BusStop,
  type BusStopStat,
  type ChangeWalk,
  changeSteps,
} from "./bus.ts";
import { joinSplit, miterCorners, splitShared, trackLanes } from "./line-lanes.ts";
import { isBusLine, lineColorCode, MAX_LANES, type RailLineInfo } from "./lines.ts";
import { type Color, hex } from "./palette.ts";
import { parseDoors } from "./rail.ts";
import { type CoursePiece, coursePieces, isHigh, type NodeCuts } from "./rail-course.ts";
import { type BandEdge, type BandEdges, Geometry, type Tile } from "./roads.ts";
import type { RailStation } from "./station.ts";
import { STATION_WALK_RADIUS } from "./tools.ts";

/** chizu-wasm の rail_stats の見出しの数と、駅 1 つ、路線 1 本の数の個数。 */
export const RAIL_STATS_HEADER = 4;
export const RAIL_STATS_STATION = 18;
export const RAIL_STATS_LINE = 14;

export type StationStat = {
  index: number;
  generation: number;
  /** 駅の敷地の min のマス。 */
  min: Tile;
  /** 駅の出入口のマス。駅舎の側、反対側の順に並べ、道路に面していない側は入らない。 */
  doors: Tile[];
  /** 徒歩圏の世帯の数と、そのうち車を持てない世帯の数。 */
  households: number;
  carless: number;
  waiting: number;
  /** 始まりからの乗った人。 */
  boarded: number;
  /** 直近 24 時間に乗った人と降りた人。 */
  dayBoarded: number;
  dayAlighted: number;
  /** 直前に乗りきれず人が残ったか。 */
  leftBehind: boolean;
  /** 徒歩圏の世帯のうち、ほかの駅の徒歩圏にも入る世帯の数。 */
  shared: number;
};

export type LineStat = {
  index: number;
  generation: number;
  /** いちばん混んだ列車の乗車率（‰）。 */
  loadPermille: number;
  boarded: number;
  waiting: number;
  leftBehindStops: number;
  aboard: number;
  running: number;
  /** 1 回の乗車の運賃と、街の運賃に従わず自分の運賃を決めているか。 */
  fare: number;
  ownFare: boolean;
  /** 直近 24 時間の運賃の収入、1 日の維持費、直近 24 時間に乗った人。 */
  dayFares: number;
  upkeep: number;
  dayBoarded: number;
  /** 通る線路ごとの、いまの時間帯のふだんの乗車率（‰）。`RailLineInfo` の `tracks` と同じ順である。 */
  trackPermille: number[];
};

export type RailStats = {
  tick: number;
  /** 待ちきれずに歩いた人と、途中で歩きに戻った人（どちらも始まりからの積み上げ）。 */
  gaveUp: number;
  evicted: number;
  stations: StationStat[];
  lines: LineStat[];
};

/** 路線の数の並びの中で、運賃と収支が始まる位置。鉄道とバスで同じである。 */
export const LINE_MONEY = 9;

/** 路線の運賃と収支を、数の並びの `i` 番目から読む。 */
export function lineMoneyAt(data: ArrayLike<number>, i: number) {
  const at = (k: number) => data[i + k] ?? 0;
  return {
    fare: at(0),
    ownFare: at(1) === 1,
    dayFares: at(2),
    upkeep: at(3),
    dayBoarded: at(4),
  };
}

/** chizu-wasm の rail_stats の数の並びを読む。壊れていたら、読めたところまでにする。 */
export function parseRailStats(tick: number, data: ArrayLike<number>): RailStats {
  const at = (i: number) => data[i] ?? 0;
  const stationCount = at(0);
  const lineCount = at(1);
  const stations: StationStat[] = [];
  for (let k = 0; k < stationCount; k++) {
    const i = RAIL_STATS_HEADER + k * RAIL_STATS_STATION;
    if (i + RAIL_STATS_STATION > data.length) {
      break;
    }
    stations.push({
      index: at(i),
      generation: at(i + 1),
      min: { x: at(i + 2), y: at(i + 3) },
      doors: parseDoors(data, i + 4),
      households: at(i + 10),
      carless: at(i + 11),
      waiting: at(i + 12),
      boarded: at(i + 13),
      dayBoarded: at(i + 14),
      dayAlighted: at(i + 15),
      leftBehind: at(i + 16) === 1,
      shared: at(i + 17),
    });
  }
  const lines: LineStat[] = [];
  const linesAt = RAIL_STATS_HEADER + stationCount * RAIL_STATS_STATION;
  // 線路ごとの乗車率は、すべての路線の行のあとに、路線の順に並ぶ
  let tracksAt = linesAt + lineCount * RAIL_STATS_LINE;
  for (let k = 0; k < lineCount; k++) {
    const i = linesAt + k * RAIL_STATS_LINE;
    if (i + RAIL_STATS_LINE > data.length) {
      break;
    }
    const trackCount = at(i + 8);
    const trackPermille = Array.from({ length: trackCount }, (_, t) => at(tracksAt + t));
    tracksAt += trackCount;
    lines.push({
      index: at(i),
      generation: at(i + 1),
      loadPermille: at(i + 2),
      boarded: at(i + 3),
      waiting: at(i + 4),
      leftBehindStops: at(i + 5),
      aboard: at(i + 6),
      running: at(i + 7),
      ...lineMoneyAt(data, i + LINE_MONEY),
      trackPermille,
    });
  }
  return { tick, gaveUp: at(2), evicted: at(3), stations, lines };
}

/** 駅の ID を文字にしたもの。 */
export function stationKey(s: { index: number; generation: number }): string {
  return `${s.index}.${s.generation}`;
}

// 色
const BLUE = "#1a73e8";
/** 歩ける範囲の塗りと縁。 */
export const CATCHMENT_FILL: Color = hex(BLUE, 0.12);
export const CATCHMENT_EDGE: Color = hex(BLUE, 0.5);
/**
 * 駅の丸の色（交通の系統の灰青の 40%）。施設の記号は丸の上に重なるので、記号より外にはみ出す大きさで乗り降りの数を見せる。
 */
export const STATION_RING_COLOR: Color = hex("#5f6b7a", 0.4);
/** 乗りきれない人がいる駅の印（赤の 55%）。 */
export const STATION_ALERT_COLOR: Color = hex("#ea4335", 0.55);
/** 止まっている路線の線。 */
export const STOPPED_LINE_COLOR: Color = hex("#9aa0a6");

/** 歩ける範囲の縁の太さ（画面のピクセル）。 */
const CATCHMENT_EDGE_PX = 1.5;

/** 路線の色の線の半分の太さ（マス）と、画面での下限（ピクセル）。 */
export const LINE_HALF = 0.3;
export const LINE_PX = 1.2;
/**
 * 横に並べた路線の束の、中心線から外の縁まで（空いているとき）の幅の上限（マス）。束を線路（中心線から片側 0.4 マス）の
 * 上に載せ、線路から離れて見えないようにする。本数が増えたら、1 本ずつを細くして収める。
 */
export const BUNDLE_HALF = 0.8;
/** 並べる路線が 1 本増えるごとに、画面での太さの下限を細くする割合。引いたときも束が線路から広がりすぎない。 */
const BUNDLE_PX_SHRINK = 0.25;
/** 混み具合の縁取りの幅（マス）の、空いている段と、いちばん混んだ段での値。線の片側に足す。 */
export const CROWD_BAND_MIN = 0.25;
export const CROWD_BAND_MAX = 0.75;
/** 縁取りの画面での幅の下限（ピクセル）の、空いている段と、いちばん混んだ段での値。 */
export const CROWD_PX_MIN = 1.5;
export const CROWD_PX_MAX = 3.5;

/** 路線の色と縁取りの色のあいだの白い隙間の幅（マス）と、画面での下限（ピクセル）。緑の路線の空いた縁取りも見分けられる。 */
const GAP = 0.12;
const GAP_PX = 1;
const GAP_COLOR: Color = hex("#ffffff");

/**
 * 混み具合の段。座れる、立つ、すし詰め、乗りきれない、の順で、色は交通の主題図の「空いている」から「詰まっている」と
 * そろえる。`from` は、その段になる乗車率（‰）である。座れる段の境目は、chizu-core の SEATED_PERMILLE と同じ。
 */
export const CROWD_LEVELS: readonly { label: string; from: number; color: Color }[] = [
  { label: "座れる", from: 0, color: hex("#63d668") },
  { label: "立つ人が多い", from: 350, color: hex("#ff974d") },
  { label: "すし詰め", from: 700, color: hex("#f23c32") },
  { label: "乗りきれない", from: 1000, color: hex("#811f1f") },
];

/** 乗車率（‰）の、混み具合の段の番号。 */
export function crowdLevel(permille: number): number {
  return CROWD_LEVELS.reduce((best, level, i) => (permille >= level.from ? i : best), 0);
}

/** 駅の丸の半径（マス）。直近 24 時間の乗り降りの数の平方根に比べて大きくし、上限で止める。 */
export function stationRadius(rides: number): number {
  return Math.min(1.6 + 0.12 * Math.sqrt(Math.max(rides, 0)), 5);
}

/** バス停の丸の半径の下限（px）。 */
export const BUS_STOP_PX = 7;

/** バス停の丸の半径（マス）。`stat` は、数がまだ届いていなければ undefined である。 */
export const busStopRadius = (stat: BusStopStat | undefined): number =>
  stationRadius(stat === undefined ? 0 : stat.dayBoarded + stat.dayAlighted) * 0.7;

/** 乗りきれない印を出す、待っている人の数。 */
export const WAITING_ALERT = 100;

/** 駅に乗りきれない人がいる印を出すか。直前の列車に乗りきれなかったか、待っている人が多い。 */
export function stationCrowded(s: StationStat): boolean {
  return s.leftBehind || s.waiting >= WAITING_ALERT;
}

export type TransitMeshes = {
  circles: Geometry;
  lines: Geometry;
  /** 高架と坂の上の路線。高架の床版の上に描く。 */
  highLines: Geometry;
  stations: Geometry;
};

/** マスの真ん中。 */
export const tileCenter = (t: Tile): Tile => ({ x: t.x + 0.5, y: t.y + 0.5 });

const center = (st: RailStation): { x: number; y: number } => ({
  x: (st.min.x + st.max.x + 1) / 2,
  y: (st.min.y + st.max.y + 1) / 2,
});

/**
 * 公共交通の主題図のメッシュを作る。
 * - 円：駅の出入口とバス停のマスの真ん中から、歩く範囲（中核が駅を探す物差しと同じ）。すべてを合わせた 1 つの範囲にし、
 *   数が増えても濃くしない。どこから先が届かないかが、外側の縁だけで分かる
 * - 路線：路線の色の線を、駅のあいだごとの混み具合の色で縁取る。混んだ段ほど縁を太くする。上りと下りで同じ線路を
 *   通るなら、混んだほうの色にする。止まっている路線は灰色の細い線にし、列車のいない路線は縁を付けない
 * - 歩いて乗り換えられる所：2 つの停留所か駅を、歩く人の色の点でつなぐ
 * - バス停：駅より小さい丸。乗り降りの数と乗りきれない印は駅と同じ
 * - 駅：灰青の丸。大きさは直近 24 時間の乗り降りの数で変え、乗りきれない人がいる駅は赤の輪を重ねる
 */
export function transitMeshes(
  lines: readonly RailLineInfo[],
  stations: readonly RailStation[],
  stats: RailStats | null,
  buses: { stops: readonly BusStop[]; stats: BusStats | null } = { stops: [], stats: null },
  cuts: NodeCuts = new Map(),
  changes: readonly ChangeWalk[] = [],
): TransitMeshes {
  const origin = stations[0]?.min ?? buses.stops[0]?.at ?? lines[0]?.tracks[0]?.a ?? { x: 0, y: 0 };
  const meshes: TransitMeshes = {
    circles: new Geometry(origin),
    lines: new Geometry(origin),
    highLines: new Geometry(origin),
    stations: new Geometry(origin),
  };
  const statOf = new Map(stats?.stations.map((s) => [`${s.min.x},${s.min.y}`, s]));
  meshes.circles.reach(
    [
      ...(stats?.stations ?? []).flatMap((s) =>
        s.doors.map((d) => ({ ...tileCenter(d), radius: STATION_WALK_RADIUS })),
      ),
      ...buses.stops.map((s) => ({ ...tileCenter(s.at), radius: BUS_WALK_RADIUS })),
    ],
    CATCHMENT_FILL,
    CATCHMENT_EDGE,
    CATCHMENT_EDGE_PX,
  );
  const busStat = new Map(buses.stats?.stops.map((s) => [stationKey(s), s]));
  const loads = [...(stats?.lines ?? []), ...(buses.stats?.lines ?? [])];
  addLines(meshes, lines, new Map(loads.map((l) => [stationKey(l), l])), cuts);
  for (const change of changes) {
    changeSteps(meshes.stations, change);
  }
  for (const stop of buses.stops) {
    const s = busStat.get(stationKey(stop));
    const [x, y] = [stop.at.x + 0.5, stop.at.y + 0.5];
    const r = busStopRadius(s);
    if (s !== undefined && (s.leftBehind || s.waiting >= WAITING_ALERT)) {
      meshes.stations.disc(x, y, r + 0.8, STATION_ALERT_COLOR, 10, 24);
    }
    meshes.stations.disc(x, y, r, STATION_RING_COLOR, BUS_STOP_PX, 24);
    meshes.stations.disc(x, y, r * 0.5, GAP_COLOR, 3.5, 24);
  }
  for (const st of stations) {
    const stat = statOf.get(`${st.min.x},${st.min.y}`);
    const c = center(st);
    const r = stationRadius(stat === undefined ? 0 : stat.dayBoarded + stat.dayAlighted);
    if (stat !== undefined && stationCrowded(stat)) {
      meshes.stations.disc(c.x, c.y, r + 0.8, STATION_ALERT_COLOR, 13, 24);
    }
    meshes.stations.disc(c.x, c.y, r, STATION_RING_COLOR, 11, 24);
  }
  return meshes;
}

/** 空いている路線 1 本の、縁取りまで入れた半分の幅。並べる間隔は、この幅どうしが隙間なく接する値にする。 */
const LANE: BandEdge = {
  at: LINE_HALF + GAP + CROWD_BAND_MIN,
  px: LINE_PX + GAP_PX + CROWD_PX_MIN,
};

/**
 * 並べた路線 1 本の、中心の位置（線路の中心線から、片を進む向きの右が正）と、太さの倍率。`outer` は、左と右の側が
 * 束の外に面しているかである。
 */
type Lane = { center: BandEdge; scale: BandEdge; outer: readonly [boolean, boolean] };

/** `count` 本の路線が通る線路での、`slot` 番めの路線の置き方。`side` は道なりの右を正にする向きである。 */
function placeLane(count: number, slot: number, side: number): Lane {
  const lanes = Math.min(count, MAX_LANES);
  const scale = {
    at: Math.min(1, BUNDLE_HALF / (lanes * LANE.at)),
    px: 1 / (1 + BUNDLE_PX_SHRINK * (lanes - 1)),
  };
  // 並べきれない路線は最後の位置に束ねる
  const steps = side * (2 * Math.min(slot, lanes - 1) - (lanes - 1));
  return {
    center: { at: steps * LANE.at * scale.at, px: steps * LANE.px * scale.px },
    scale,
    outer: [steps === 1 - lanes, steps === lanes - 1],
  };
}

const ONE_LANE = placeLane(1, 0, 1);

const NO_EXTRA: BandEdge = { at: 0, px: 0 };

/** 路線の中心から両側に `half` の太さの帯の縁。束の外に面した側だけ、`extra` を足す。 */
function laneEdges({ center, scale, outer }: Lane, half: BandEdge, extra: BandEdge): BandEdges {
  const edge = (side: 0 | 1): BandEdge => {
    const sign = side === 0 ? -1 : 1;
    const more = outer[side] ? extra : NO_EXTRA;
    return {
      at: center.at + sign * (half.at + more.at) * scale.at,
      px: center.px + sign * (half.px + more.px) * scale.px,
    };
  };
  return [edge(0), edge(1)];
}

/** 片に沿って、路線の帯を引く。片の始まりと終わりで置き方が違えば、なめらかに移る。 */
function laneBand(
  g: Geometry,
  course: CoursePiece,
  [from, to]: readonly [Lane, Lane],
  half: BandEdge,
  color: Color,
  extra = NO_EXTRA,
): void {
  const [start, end] = [laneEdges(from, half, extra), laneEdges(to, half, extra)];
  g.band(course.points, course.length, start, end, color);
}

function addLines(
  meshes: Pick<TransitMeshes, "lines" | "highLines">,
  lines: readonly RailLineInfo[],
  stats: ReadonlyMap<string, LineStat>,
  cuts: NodeCuts,
): void {
  // 鉄道の線路は、どの路線も同じ線路網の 1 本ずつを通るので、分けなくても端が合う
  const buses = lines.filter((l) => l.tracks.length > 0 && isBusLine(l));
  const split = [
    ...lines
      .filter((l) => l.tracks.length > 0 && !isBusLine(l))
      .map((line) => ({ line, tracks: line.tracks, from: line.tracks.map((_, t) => [t]) })),
    ...splitShared(buses).flatMap((parts, i) => {
      const line = buses[i];
      return line === undefined ? [] : [{ line, ...parts }];
    }),
  ];
  const laid = trackLanes(split.map(({ line, tracks }) => ({ index: line.index, tracks })));
  const live = split.map((parts, i) => {
    const lanes = laid[i] ?? [];
    return isBusLine(parts.line)
      ? { line: parts.line, ...joinSplit(parts, lanes) }
      : { ...parts, lanes };
  });
  type Piece = {
    course: CoursePiece;
    ends: [Lane, Lane];
    line: RailLineInfo;
    level: number;
  };
  const pieces: Piece[] = [];
  for (const { line, tracks, from, lanes } of live) {
    const stat = stats.get(`${line.index}.${line.generation}`);
    for (const course of miterCorners(coursePieces(tracks, cuts), tracks)) {
      const [first = ONE_LANE, last = first] = course.tracks.map(({ track, forward }) => {
        const lane = lanes[track];
        return lane && placeLane(lane.count, lane.slot, forward ? lane.side : -lane.side);
      });
      // つなぎと、1 本の路線が重ねて通る道は、混んだほうの色にする
      const load = Math.max(
        ...course.tracks
          .flatMap((t) => from[t.track] ?? [])
          .map((t) => stat?.trackPermille[t] ?? 0),
      );
      pieces.push({ course, ends: [first, last], line, level: crowdLevel(load) });
    }
  }
  const meshOf = (p: Piece) => (isHigh(p.course) ? meshes.highLines : meshes.lines);
  // 縁取りをすべて引いてから線を重ねる。折れ目で、隣の線路の縁取りが線にかからない。
  // 混んで太くなる分は束の外の側にだけ足し、並んだ路線の縁取りの色を隠さない
  const running = pieces.filter((p) => !p.line.stopped && p.line.allowed > 0);
  for (const p of running) {
    const t = p.level / (CROWD_LEVELS.length - 1);
    const extra = {
      at: (CROWD_BAND_MAX - CROWD_BAND_MIN) * t,
      px: (CROWD_PX_MAX - CROWD_PX_MIN) * t,
    };
    const color = CROWD_LEVELS[p.level]?.color ?? hex("#63d668");
    laneBand(meshOf(p), p.course, p.ends, LANE, color, extra);
  }
  const gap = { at: LINE_HALF + GAP, px: LINE_PX + GAP_PX };
  for (const p of running) {
    laneBand(meshOf(p), p.course, p.ends, gap, GAP_COLOR);
  }
  for (const p of pieces) {
    const dim = p.line.stopped;
    const base = dim ? STOPPED_LINE_COLOR : hex(lineColorCode(p.line.index));
    // 走らせる列車が 0 本の路線は薄く描く
    const color: Color = p.line.allowed === 0 && !dim ? [base[0], base[1], base[2], 0.5] : base;
    const half = { at: LINE_HALF * (dim ? 0.6 : 1), px: LINE_PX };
    laneBand(meshOf(p), p.course, p.ends, half, color);
  }
}

/**
 * 地図に重ねる文字 1 つ。座標はマスの単位。`text` は車を持てない世帯まで書いた文、`short` は世帯の数だけの文である。
 * 引いたときは、駅どうしが近くて文字が重なるので、短い文にする。
 */
export type TransitText = { x: number; y: number; text: string; short: string };

/** 駅の徒歩圏の世帯の数を、駅の丸の下に書く。車を持てない世帯がいれば添える。 */
export function transitTexts(
  stations: readonly RailStation[],
  stats: RailStats | null,
): TransitText[] {
  const statOf = new Map(stats?.stations.map((s) => [`${s.min.x},${s.min.y}`, s]));
  const out: TransitText[] = [];
  for (const st of stations) {
    const stat = statOf.get(`${st.min.x},${st.min.y}`);
    if (stat === undefined || stat.doors.length === 0) {
      continue;
    }
    const c = center(st);
    out.push({
      x: c.x,
      y: c.y,
      text: householdsText(stat),
      short: householdsText({ households: stat.households, carless: 0 }),
    });
  }
  return out;
}

/** 駅を置く前の答え（chizu-wasm の station_probe の、向き 1 つぶん）を読む。置けない向きは null。 */
export function parseStationProbe(
  data: readonly number[] | null | undefined,
): { households: number; carless: number; doors: Tile[] } | null {
  if (data === null || data === undefined) {
    return null;
  }
  const doors: Tile[] = [];
  for (let i = 2; i + 1 < data.length; i += 2) {
    doors.push({ x: data[i] ?? 0, y: data[i + 1] ?? 0 });
  }
  return { households: data[0] ?? 0, carless: data[1] ?? 0, doors };
}

/** 徒歩圏の世帯の文。 */
export function householdsText(s: Pick<StationStat, "households" | "carless">): string {
  const n = s.households.toLocaleString("ja-JP");
  return s.carless > 0
    ? `${n} 世帯（車を持てない ${s.carless.toLocaleString("ja-JP")}）`
    : `${n} 世帯`;
}
