// 線路と駅の描き方（docs/map-style.md の「鉄道」）。線路は複線の 1 組を、中核の線路 1 本（ノードからノードまで）ごとに
// 描き、折れるノードは円弧でつなぐ（rail-course.ts）。段ごとに描き方を替える。
// - 引き：`#80868b` の線（太さは道路の中と同じ）
// - 標準：`#5f6368` の線の中に白の破線（地理院地図の鉄道の記号）
// - 寄り：道床の面に、上りと下りの 2 本の線路（レールは 1px の 2 本ずつ）
// - 細部：枕木
// 高架と坂は、地図アプリの立体交差と同じく、線路の両脇に白い縁と細い線を付けて、下を通る道路と線路を途切れさせる。
// 寄りでは、明るい床版の両端に高欄の線を引き、下に薄い影を落とす。坂では、縁と影が高さに合わせて広がる。
// 高架は別のメッシュにし、下を通る車と人と列車のあとに描く（renderer.ts の drawAbove）。
// 駅の敷地の面は施設の描き方（roads.ts の facilities）が引きから描く。ここでは寄りの段で、ホームの面と駅舎を描き足す。

import {
  RAIL_CROSSING_STRIDE,
  RAIL_STATION_STRIDE,
  RAIL_TRACK_STRIDE,
} from "../protocol/messages.ts";
import { carriagewayHalfWidth, roadHalfWidth, SIDEWALK_WIDTH } from "./lanes.ts";
import { hex } from "./palette.ts";
import {
  type CoursePiece,
  coursePieces,
  isHigh,
  nodeCuts,
  type RailEnd,
  railEnds,
  ribbon,
  tileKey,
} from "./rail-course.ts";
import { Geometry, type Tile } from "./roads.ts";

export const RAIL_FAR_COLOR = hex("#80868b");
export const RAIL_MID_COLOR = hex("#5f6368");
export const RAIL_DASH_COLOR = hex("#ffffff");
export const RAIL_BED_COLOR = hex("#d8d3c7");
export const RAIL_RAIL_COLOR = hex("#80868b");
export const RAIL_SLEEPER_COLOR = hex("#bdb6a8");
/** 高架の床版と、両端の高欄の線と、下に落ちる影。 */
export const DECK_COLOR = hex("#eceae5");
export const DECK_EDGE_COLOR = hex("#7d8590");
const DECK_SHADOW_COLOR = hex("#202124", 0.16);
/** 引きと標準で、線の両脇に付ける白い縁と、その外の細い線の幅（ピクセル）。 */
const CASING_COLOR = hex("#ffffff");
const CASING_PX = 1.6;
const CASING_EDGE_PX = 0.9;
/** 寄りの高欄の線の幅（ピクセル）。 */
const DECK_EDGE_PX = 1.4;
/** 高架の影を、右下へずらす長さ（マス）。 */
const DECK_SHADOW_SHIFT = 0.16;
export const STATION_PLATFORM_COLOR = hex("#dadce0");
export const STATION_BUILDING_COLOR = hex("#c5ccd5");
export const STATION_BUILDING_EDGE_COLOR = hex("#8f98a5");
export const STATION_PLATFORM_LINE_COLOR = hex("#ffffff");
/** 出入口の印の丸（駅の記号と同じ交通の系統の灰青）と矢印、道路がなくてまだ開いていない出入口の印。 */
export const DOOR_MARK_COLOR = hex("#5f6b7a");
const DOOR_ARROW_COLOR = hex("#ffffff");
const DOOR_CLOSED_COLOR = hex("#9aa0a6");

/** 引きと標準の線の、世界の半分の幅（マス）。道路の「中」（0.80）と同じ。 */
export const RAIL_LINE_HALF = 0.4;
/** 引きと標準の線の、画面の半分の幅の下限（ピクセル）。太さの下限 2px の半分。 */
export const RAIL_LINE_MIN_PX = 1;
/** 標準の線の中の白の破線の、半分の幅（マス）と下限（ピクセル）と周期（ピクセル）。 */
const DASH_HALF = 0.1;
const DASH_MIN_PX = 0.5;
const DASH_PERIOD_PX = 8;
/** 寄りの道床の半分の幅（マス）。1 マスの幅いっぱいである。 */
const BED_HALF = 0.5;
/** 複線の、上りと下りの線路の中心が、線路の中心線から離れる幅（マス）。 */
export const TRACK_OFFSET = 0.2;
/** 線路 1 本の 2 本のレールが、線路の中心から離れる幅（マス）。軌間 1,067mm の半分ほどである。 */
const RAIL_OFFSET = 0.065;
/** レールの、画面の半分の幅（ピクセル）。1px の線にする。 */
const RAIL_MIN_PX = 0.5;
/** 枕木の、世界の間隔（マス）と、枕木の長さの半分（マス）。間隔は 0.6m で、負にして世界の距離で破線にする。 */
const SLEEPER_PERIOD = 0.075;
const SLEEPER_HALF = 0.14;
/** 駅舎を、駅の間口の両端からこれだけ（マス）内側に置く。 */
const BUILDING_MARGIN = 1;
/** 駅舎の、道路の側の列のうち、道路に近い側の厚み（マス）と、道路の側の縁からの余白（マス）。 */
const BUILDING_DEPTH = 0.5;
const BUILDING_EDGE_GAP = 0.05;
/** 反対側の駅舎の間口の半分と、線路をまたぐ通路の幅の半分（マス）。 */
const BACK_HALL_HALF = 1.5;
const PASSAGE_HALF = 0.3;
/** 出入口の印の半径と白い縁の幅（マス）と、画面での半径の下限（ピクセル）。 */
const DOOR_MARK_HALF = 0.42;
const DOOR_MARK_EDGE = 0.08;
const DOOR_MARK_MIN_PX = 5;
/** ホームの端の白線を、ホームの線路側の縁から離す幅（マス）。 */
const PLATFORM_LINE_GAP = 0.08;
const PLATFORM_LINE_HALF = 0.03;

/** 線路 1 本。`cutA` と `cutB` は、a の端と b の端で円弧に譲る長さ（マス）で、折れない端は 0 である。 */
export type RailTrack = {
  a: RailEnd;
  b: RailEnd;
  station: boolean;
  cutA: number;
  cutB: number;
};
/** 駅。`doors` は出入口の前の道路のマスで、駅舎の側、線路をはさんだ反対側の順に並べる。道路に面していない側は入らない。 */
export type RailStation = { min: Tile; max: Tile; toward: Tile; doors: Tile[] };

/** chizu-wasm の rail_tracks の数の並びを読む。 */
export function parseTracks(data: ArrayLike<number>): RailTrack[] {
  const out: RailTrack[] = [];
  for (let i = 0; i + RAIL_TRACK_STRIDE <= data.length; i += RAIL_TRACK_STRIDE) {
    const n = (k: number) => data[i + k] ?? 0;
    out.push({
      ...railEnds(n(0), n(1), n(2), n(3), n(7)),
      station: n(4) === 1,
      cutA: n(5),
      cutB: n(6),
    });
  }
  return out;
}

/** 終点の駅の外で、列車が隣の線路へ移るわたり線の中心線。chizu-wasm の rail_crossovers の並びを読む。 */
export function parseCrossovers(data: ArrayLike<number>): { x: number; y: number }[][] {
  const out: { x: number; y: number }[][] = [];
  let i = 0;
  while (i < data.length) {
    const count = data[i] ?? 0;
    out.push(
      Array.from({ length: count }, (_, k) => ({
        x: data[i + 1 + k * 2] ?? 0,
        y: data[i + 2 + k * 2] ?? 0,
      })),
    );
    i += 1 + count * 2;
  }
  return out;
}

/** chizu-wasm の door_cells の、出入口 2 つぶんの `[x, y, あるか（0 か 1）]` を、`i` 番目の数から読む。 */
export function parseDoors(data: ArrayLike<number>, i: number): Tile[] {
  return [i, i + 3]
    .filter((k) => data[k + 2] === 1)
    .map((k) => ({ x: data[k] ?? 0, y: data[k + 1] ?? 0 }));
}

/** chizu-wasm の rail_stations の数の並びを読む。 */
export function parseStations(data: ArrayLike<number>): RailStation[] {
  const out: RailStation[] = [];
  for (let i = 0; i + RAIL_STATION_STRIDE <= data.length; i += RAIL_STATION_STRIDE) {
    out.push({
      min: { x: data[i] ?? 0, y: data[i + 1] ?? 0 },
      max: { x: data[i + 2] ?? 0, y: data[i + 3] ?? 0 },
      toward: { x: data[i + 4] ?? 0, y: data[i + 5] ?? 0 },
      doors: parseDoors(data, i + 6),
    });
  }
  return out;
}

export type RailMeshes = {
  /** 引き。 */
  far: Geometry;
  /** 標準。 */
  mid: Geometry;
  /** 寄り。道床の面。 */
  bed: Geometry;
  /** 寄り。レール。 */
  rails: Geometry;
  /** 細部。枕木。 */
  sleepers: Geometry;
  /** 寄り。駅のホームの面と駅舎。 */
  station: Geometry;
  /** 細部。ホームの端の白線。 */
  stationFine: Geometry;
  /** 寄り。反対側の駅舎、線路をまたぐ通路、出入口の印。列車と人より上に描く。 */
  stationOver: Geometry;
  /** 高架と坂。段の分け方は地上の線路と同じで、`deck` は影、高欄、床版である。 */
  high: Record<"far" | "mid" | "deck" | "rails" | "sleepers", Geometry>;
};

/**
 * 駅の敷地を、道路の側から数えた 3 列に分けるための座標。`s` は間口に沿った位置、`d` は敷地の真ん中から
 * 道路へ向かう位置で、どちらもマスの単位である。列 0 が道路の側（駅舎とホーム）、列 1 が線路、列 2 が奥のホーム。
 */
export function stationFrame(st: RailStation): {
  point: (s: number, d: number) => { x: number; y: number };
  frontage: number;
} {
  const [ux, uy] = [st.toward.x, st.toward.y];
  const [fx, fy] = [-uy, ux];
  const cx = (st.min.x + st.max.x + 1) / 2;
  const cy = (st.min.y + st.max.y + 1) / 2;
  const frontage = ux !== 0 ? st.max.y - st.min.y + 1 : st.max.x - st.min.x + 1;
  return {
    point: (s, d) => ({ x: cx + fx * s + ux * d, y: cy + fy * s + uy * d }),
    frontage,
  };
}

/** 駅の敷地の中の長方形（間口の位置 s0〜s1、道路への位置 d0〜d1）を塗る。 */
function stationBox(
  g: Geometry,
  st: RailStation,
  s0: number,
  s1: number,
  d0: number,
  d1: number,
  color: readonly [number, number, number, number],
): void {
  const { point } = stationFrame(st);
  const p = point(s0, d0);
  const q = point(s1, d1);
  g.box(Math.min(p.x, q.x), Math.min(p.y, q.y), Math.max(p.x, q.x), Math.max(p.y, q.y), color);
}

function stationOutline(
  g: Geometry,
  st: RailStation,
  s0: number,
  s1: number,
  d0: number,
  d1: number,
): void {
  const { point } = stationFrame(st);
  const p = point(s0, d0);
  const q = point(s1, d1);
  g.outline(
    Math.min(p.x, q.x),
    Math.min(p.y, q.y),
    Math.max(p.x, q.x),
    Math.max(p.y, q.y),
    STATION_BUILDING_EDGE_COLOR,
    1,
  );
}

/** 出入口が両側にある駅の、反対側の小さな駅舎と、2 つの駅舎を結んで線路をまたぐ通路。 */
function addPassage(g: Geometry, st: RailStation): void {
  const { frontage } = stationFrame(st);
  const cx = (st.min.x + st.max.x + 1) / 2;
  const cy = (st.min.y + st.max.y + 1) / 2;
  // 敷地の真ん中から道路へ向かう向きの位置が負なら、反対側の出入口である
  const back = st.doors.find(
    (t) => (t.x + 0.5 - cx) * st.toward.x + (t.y + 0.5 - cy) * st.toward.y < 0,
  );
  if (back === undefined) {
    return;
  }
  const along = (back.x + 0.5 - cx) * -st.toward.y + (back.y + 0.5 - cy) * st.toward.x;
  const end = frontage / 2 - BUILDING_MARGIN;
  const clamp = (half: number) => Math.min(Math.max(along, half - end), end - half);
  const edge = 1.5 - BUILDING_EDGE_GAP;
  const hall = clamp(BACK_HALL_HALF);
  const box = [hall - BACK_HALL_HALF, hall + BACK_HALL_HALF, -edge, BUILDING_DEPTH - edge] as const;
  stationBox(g, st, ...box, STATION_BUILDING_COLOR);
  stationOutline(g, st, ...box);
  const s = clamp(PASSAGE_HALF);
  const bridge = [s - PASSAGE_HALF, s + PASSAGE_HALF, BUILDING_DEPTH - edge, edge - BUILDING_DEPTH];
  const [s0 = 0, s1 = 0, d0 = 0, d1 = 0] = bridge;
  stationBox(g, st, s0, s1, d0, d1, STATION_BUILDING_COLOR);
  stationOutline(g, st, s0, s1, d0, d1);
}

/** 出入口の印の中心と、中へ向かう向き。敷地の縁の、出入口のマス `door` にいちばん近いマスの前に置く。 */
export function doorMarkAt(min: Tile, max: Tile, door: Tile): { at: Tile; into: Tile } {
  const x = Math.min(Math.max(door.x, min.x), max.x);
  const y = Math.min(Math.max(door.y, min.y), max.y);
  const up = door.y > max.y ? 1 : door.y < min.y ? -1 : 0;
  // 縁のどちらかの外にある。上下の外でなければ左右の外である
  const side = up !== 0 ? 0 : door.x > max.x ? 1 : -1;
  return {
    at: { x: x + 0.5 + side / 2, y: y + 0.5 + up / 2 },
    into: { x: -side, y: -up },
  };
}

/**
 * 出入口の印。白い縁の丸に、駅の中へ向かう矢印を描く。`open` が偽なら、道路を引けば開く出入口として、
 * 中を抜いた薄い印にする。
 */
export function doorMark(g: Geometry, min: Tile, max: Tile, door: Tile, open = true): void {
  const { at, into } = doorMarkAt(min, max, door);
  const { x, y } = at;
  const ring = open ? DOOR_MARK_COLOR : DOOR_CLOSED_COLOR;
  if (open) {
    g.disc(x, y, DOOR_MARK_HALF + DOOR_MARK_EDGE, DOOR_ARROW_COLOR, DOOR_MARK_MIN_PX + 1, 24);
    g.disc(x, y, DOOR_MARK_HALF, ring, DOOR_MARK_MIN_PX, 24);
  } else {
    g.disc(x, y, DOOR_MARK_HALF + DOOR_MARK_EDGE, ring, DOOR_MARK_MIN_PX + 1, 24);
    g.disc(x, y, DOOR_MARK_HALF, DOOR_ARROW_COLOR, DOOR_MARK_MIN_PX, 24);
  }
  const [ux, uy] = [into.x, into.y];
  const p = (along: number, across: number): [number, number] => [
    x + (ux * along - uy * across) * DOOR_MARK_HALF,
    y + (uy * along + ux * across) * DOOR_MARK_HALF,
  ];
  g.polygon([p(0.65, 0), p(-0.4, 0.6), p(-0.4, -0.6)], open ? DOOR_ARROW_COLOR : ring);
}

/** 駅を置く前の出入口の印。裏に道路がなければ、道路を引けば開く所に、中を抜いた印を出す。 */
export function stationDoorMarks(g: Geometry, min: Tile, max: Tile, doors: readonly Tile[]): void {
  const [front, back] = doors;
  if (front === undefined) {
    return;
  }
  doorMark(g, min, max, front);
  if (back !== undefined) {
    doorMark(g, min, max, back);
    return;
  }
  const { at, into } = doorMarkAt(min, max, front);
  const [w, h] = [max.x - min.x + 1, max.y - min.y + 1];
  // 敷地をはさんだ真向かいの、1 マス外側
  const across = {
    x: Math.floor(at.x - into.x / 2 + into.x * (w + 1)),
    y: Math.floor(at.y - into.y / 2 + into.y * (h + 1)),
  };
  doorMark(g, min, max, across, false);
}

type RailPiece = Pick<CoursePiece, "points" | "length" | "heights">;

/** 行き止まりの端から、マスの縁まで半マス伸ばす片。`station` は、駅の線路の端か。 */
type Cap = { piece: RailPiece; station: boolean };

function deadEnds(tracks: readonly RailTrack[]): Cap[] {
  const ends = new Map<string, number>();
  for (const t of tracks.flatMap(({ a, b }) => [a, b])) {
    ends.set(tileKey(t), (ends.get(tileKey(t)) ?? 0) + 1);
  }
  const out: Cap[] = [];
  for (const { a, b, station } of tracks) {
    for (const [end, from] of [
      [a, b],
      [b, a],
    ] as const) {
      if (ends.get(tileKey(end)) !== 1) {
        continue;
      }
      const c = { x: end.x + 0.5, y: end.y + 0.5 };
      const len = Math.hypot(end.x - from.x, end.y - from.y);
      const [ux, uy] = [(end.x - from.x) / len, (end.y - from.y) / len];
      const points = [
        { ...c, nx: -uy, ny: ux, along: 0 },
        { x: c.x + ux / 2, y: c.y + uy / 2, nx: -uy, ny: ux, along: 0.5 },
      ];
      const height = end.high ? 1 : 0;
      out.push({ piece: { points, length: 0.5, heights: [height, height] }, station });
    }
  }
  return out;
}

/** 上りと下りの、レールと枕木。 */
function addTrackPair(rails: Geometry, sleepers: Geometry, piece: RailPiece): void {
  // 隣の片とのあいだで枕木の間隔が乱れないよう、周期を少しだけ伸び縮みさせて、片にちょうど並べる
  const period = piece.length / Math.max(1, Math.round(piece.length / SLEEPER_PERIOD));
  for (const side of [-1, 1]) {
    const lane = side * TRACK_OFFSET;
    ribbon(sleepers, piece, lane, lane, SLEEPER_HALF, RAIL_SLEEPER_COLOR, 0, -period);
    for (const rail of [-1, 1]) {
      const o = lane + rail * RAIL_OFFSET;
      ribbon(rails, piece, o, o, 0, RAIL_RAIL_COLOR, RAIL_MIN_PX);
    }
  }
}

/** 標準の線の中の、白の破線。 */
function addDashes(g: Geometry, pieces: readonly RailPiece[]): void {
  for (const piece of pieces) {
    ribbon(g, piece, 0, 0, DASH_HALF, RAIL_DASH_COLOR, DASH_MIN_PX, DASH_PERIOD_PX);
  }
}

/** 地上の線路。標準の破線は、端の丸のあとに重ねる（addDashes）。 */
function addRails(m: RailMeshes, pieces: readonly RailPiece[], caps: readonly Cap[]): void {
  for (const piece of pieces) {
    ribbon(m.far, piece, 0, 0, RAIL_LINE_HALF, RAIL_FAR_COLOR, RAIL_LINE_MIN_PX);
    ribbon(m.mid, piece, 0, 0, RAIL_LINE_HALF, RAIL_MID_COLOR, RAIL_LINE_MIN_PX);
    ribbon(m.bed, piece, 0, 0, BED_HALF, RAIL_BED_COLOR, 0);
    addTrackPair(m.rails, m.sleepers, piece);
  }
  for (const { piece, station } of caps) {
    ribbon(m.bed, piece, 0, 0, BED_HALF, RAIL_BED_COLOR, 0);
    if (station) {
      addTrackPair(m.rails, m.sleepers, piece);
    }
  }
}

/** 高架と坂。縁は、下にあるものを途切れさせる。ほかの高架の線にかからないよう、縁をすべて引いてから線を重ねる。 */
function addViaducts(
  m: RailMeshes["high"],
  pieces: readonly RailPiece[],
  caps: readonly Cap[],
): void {
  const wide = (piece: RailPiece, px: number) =>
    [piece.heights[0] * px, piece.heights[1] * px] as const;
  for (const [px, color] of [
    [CASING_PX + CASING_EDGE_PX, DECK_EDGE_COLOR],
    [CASING_PX, CASING_COLOR],
  ] as const) {
    for (const piece of pieces) {
      for (const g of [m.far, m.mid]) {
        ribbon(g, piece, 0, 0, RAIL_LINE_HALF, color, RAIL_LINE_MIN_PX, 0, wide(piece, px));
      }
    }
  }
  for (const piece of pieces) {
    ribbon(m.far, piece, 0, 0, RAIL_LINE_HALF, RAIL_FAR_COLOR, RAIL_LINE_MIN_PX);
    ribbon(m.mid, piece, 0, 0, RAIL_LINE_HALF, RAIL_MID_COLOR, RAIL_LINE_MIN_PX);
    addTrackPair(m.rails, m.sleepers, piece);
  }
  addDashes(m.mid, pieces);
  const decks = [...pieces, ...caps.map((c) => c.piece)];
  for (const piece of decks) {
    const shifted = piece.points.map((p) => {
      const t = piece.length > 0 ? p.along / piece.length : 0;
      const height = piece.heights[0] + (piece.heights[1] - piece.heights[0]) * t;
      const by = DECK_SHADOW_SHIFT * height;
      return { ...p, x: p.x + by, y: p.y + by };
    });
    ribbon(m.deck, { ...piece, points: shifted }, 0, 0, BED_HALF, DECK_SHADOW_COLOR, 0);
  }
  for (const piece of decks) {
    ribbon(m.deck, piece, 0, 0, BED_HALF, DECK_EDGE_COLOR, 0, 0, wide(piece, DECK_EDGE_PX));
  }
  for (const piece of decks) {
    ribbon(m.deck, piece, 0, 0, BED_HALF, DECK_COLOR, 0);
  }
}

function isHighTrack({ a, b }: RailTrack): boolean {
  return a.high === true || b.high === true;
}

/** 線路の、マスの幅の中に点があるか。 */
function passes({ a, b }: RailTrack, p: { x: number; y: number }): boolean {
  const [dx, dy] = [b.x - a.x, b.y - a.y];
  const [px, py] = [p.x - a.x - 0.5, p.y - a.y - 0.5];
  const len = Math.hypot(dx, dy);
  const along = (px * dx + py * dy) / len;
  const across = Math.abs(px * dy - py * dx) / len;
  return along >= 0 && along <= len && across < BED_HALF;
}

/** 線路と駅の頂点。線路も駅もなければ、どれも空である。 */
export function railMeshes(
  tracks: readonly RailTrack[],
  stations: readonly RailStation[],
  crossovers: readonly (readonly { x: number; y: number }[])[] = [],
): RailMeshes {
  const origin = tracks[0]?.a ?? stations[0]?.min ?? { x: 0, y: 0 };
  const meshes: RailMeshes = {
    far: new Geometry(origin),
    mid: new Geometry(origin),
    bed: new Geometry(origin),
    rails: new Geometry(origin),
    sleepers: new Geometry(origin),
    station: new Geometry(origin),
    stationFine: new Geometry(origin),
    stationOver: new Geometry(origin),
    high: {
      far: new Geometry(origin),
      mid: new Geometry(origin),
      deck: new Geometry(origin),
      rails: new Geometry(origin),
      sleepers: new Geometry(origin),
    },
  };
  const cuts = nodeCuts(tracks);
  const pieces = coursePieces(tracks, cuts);
  const caps = deadEnds(tracks);
  addRails(
    meshes,
    pieces.filter((p) => !isHigh(p)),
    caps.filter((c) => !isHigh(c.piece)),
  );
  // 線は、端に丸を置いて、つなぎ目と行き止まりを滑らかにする
  for (const end of tracks.flatMap((t) => [t.a, t.b])) {
    if (!end.high && !cuts.has(tileKey(end))) {
      const [x, y] = [end.x + 0.5, end.y + 0.5];
      meshes.far.disc(x, y, RAIL_LINE_HALF, RAIL_FAR_COLOR, RAIL_LINE_MIN_PX);
      meshes.mid.disc(x, y, RAIL_LINE_HALF, RAIL_MID_COLOR, RAIL_LINE_MIN_PX);
    }
  }
  addDashes(
    meshes.mid,
    pieces.filter((p) => !isHigh(p)),
  );
  addViaducts(
    meshes.high,
    pieces.filter(isHigh),
    caps.filter((c) => isHigh(c.piece)),
  );
  for (const line of crossovers) {
    // 坂の上のわたり線は、床版に隠れないよう高架のレールと一緒に描く
    const middle = line[line.length >> 1];
    const over = middle !== undefined && tracks.some((t) => isHighTrack(t) && passes(t, middle));
    const rails = over ? meshes.high.rails : meshes.rails;
    const points = line.map((p, k) => {
      const q = line[Math.max(k - 1, 0)] ?? p;
      const r = line[Math.min(k + 1, line.length - 1)] ?? p;
      const len = Math.hypot(r.x - q.x, r.y - q.y) || 1;
      return { ...p, nx: -(r.y - q.y) / len, ny: (r.x - q.x) / len, along: 0 };
    });
    for (const o of [-RAIL_OFFSET, RAIL_OFFSET]) {
      ribbon(rails, { points, length: 0 }, o, o, 0, RAIL_RAIL_COLOR, RAIL_MIN_PX);
    }
  }
  for (const st of stations) {
    const { frontage } = stationFrame(st);
    const half = frontage / 2;
    // 道路の側の列と奥の列は、ホームの面。道路の側の列には、道路に近い側に駅舎を置く
    stationBox(meshes.station, st, -half, half, 0.5, 1.5, STATION_PLATFORM_COLOR);
    stationBox(meshes.station, st, -half, half, -1.5, -0.5, STATION_PLATFORM_COLOR);
    const s0 = -half + BUILDING_MARGIN;
    const s1 = half - BUILDING_MARGIN;
    const d0 = 1.5 - BUILDING_EDGE_GAP - BUILDING_DEPTH;
    const d1 = 1.5 - BUILDING_EDGE_GAP;
    stationBox(meshes.station, st, s0, s1, d0, d1, STATION_BUILDING_COLOR);
    stationOutline(meshes.station, st, s0, s1, d0, d1);
    // 細部では、ホームの線路側の縁に白線を引く
    const { point } = stationFrame(st);
    for (const d of [0.5 + PLATFORM_LINE_GAP, -0.5 - PLATFORM_LINE_GAP]) {
      const p = point(-half + 0.2, d);
      const q = point(half - 0.2, d);
      meshes.stationFine.line(
        p.x,
        p.y,
        q.x,
        q.y,
        PLATFORM_LINE_HALF,
        STATION_PLATFORM_LINE_COLOR,
        RAIL_MIN_PX,
      );
    }
    addPassage(meshes.stationOver, st);
    for (const door of st.doors) {
      doorMark(meshes.stationOver, st.min, st.max, door);
    }
  }
  return meshes;
}

// 踏切の描き方（docs/map-style.md の「踏切」）。踏切のマスは道路の区間の途中にあり、線路が横切る。
// 寄りから、道路の上に踏板を敷いてレールを通し、車道の両端に黄と黒の縞を引き、遮断機の台と警報灯を置く。
// 閉じているあいだは、遮断機の棒を下ろして警報灯を交互に点ける。閉じているかは毎 tick 変わるので、
// 形の決まっている踏切（messages の rail）と、閉じている踏切の一覧（三重バッファの枠）を分けて受け取る。

export const CROSSING_PANEL_COLOR = hex("#cbc6ba");
export const CROSSING_YELLOW = hex("#fbbc04");
export const CROSSING_BLACK = hex("#202124");
export const CROSSING_POST_COLOR = hex("#3c4043");
export const CROSSING_LAMP_OFF_COLOR = hex("#7d5b58");
export const CROSSING_RED = hex("#ea4335");
export const CROSSING_ARM_WHITE = hex("#ffffff");
const CROSSING_GLOW_COLOR: readonly [number, number, number, number] = [
  CROSSING_RED[0],
  CROSSING_RED[1],
  CROSSING_RED[2],
  0.4,
];

/** 縞の厚み（道路に沿う向き、マス）と、縞 1 本の長さ（道路に直角の向き、マス）。 */
const STRIPE_THICK = 0.06;
const STRIPE_LEN = 0.08;
/** 遮断機の台を、踏切のマスの端から内側へ置く幅（マス）。端の縞に棒が重ならないようにする。 */
const POST_INSET = 0.12;
/** 警報灯 2 つの間隔の半分（マス）と、台の半分の太さ、灯火の半径、光の輪の半径。 */
const LAMP_GAP = 0.05;
const POST_HALF = 0.045;
const LAMP_RADIUS = 0.04;
const GLOW_RADIUS = 0.14;
/** 灯火の画面での半径の下限（ピクセル）。 */
const LAMP_MIN_PX = 1.5;
/** 遮断機の棒の半分の太さ（マス）と下限（ピクセル）。 */
const ARM_HALF = 0.03;
const ARM_MIN_PX = 1.25;
/** 棒の白い印の長さ（マス）。 */
const ARM_MARK = 0.05;
/** 棒の先を、道路の中心線から離しておく幅（マス）。 */
const ARM_END_GAP = 0.02;

export type RailCrossing = {
  /** 踏切のマス。 */
  at: Tile;
  /** 道路の 1 歩（向きの正負は決まっていない）。 */
  road: Tile;
  /** 線路の 1 歩。 */
  rail: Tile;
  /** 道路の種類の番号。 */
  kind: number;
};

/** chizu-wasm の rail_crossings の数の並びを読む。 */
export function parseCrossings(data: ArrayLike<number>): RailCrossing[] {
  const out: RailCrossing[] = [];
  for (let i = 0; i + RAIL_CROSSING_STRIDE <= data.length; i += RAIL_CROSSING_STRIDE) {
    out.push({
      at: { x: data[i] ?? 0, y: data[i + 1] ?? 0 },
      road: { x: data[i + 2] ?? 0, y: data[i + 3] ?? 0 },
      rail: { x: data[i + 4] ?? 0, y: data[i + 5] ?? 0 },
      kind: data[i + 6] ?? 1,
    });
  }
  return out;
}

/** 踏切のマスの座標系。`u` は道路に沿う向き、`n` は道路に直角の向き、`h` は道路に沿うマスの半分の長さである。 */
function crossingFrame(c: RailCrossing) {
  const len = Math.hypot(c.road.x, c.road.y) || 1;
  const [ux, uy] = [c.road.x / len, c.road.y / len];
  const rl = Math.hypot(c.rail.x, c.rail.y) || 1;
  return {
    cx: c.at.x + 0.5,
    cy: c.at.y + 0.5,
    ux,
    uy,
    nx: -uy,
    ny: ux,
    rx: c.rail.x / rl,
    ry: c.rail.y / rl,
    h: len / 2,
    roadHalf: roadHalfWidth(c.kind),
    carriage: carriagewayHalfWidth(c.kind),
  };
}

type CrossingFrame = ReturnType<typeof crossingFrame>;

/** 道路に沿って `s`、直角に `t` だけ踏切の中心から離れた点。 */
function frameAt(f: CrossingFrame, s: number, t: number): [number, number] {
  return [f.cx + f.ux * s + f.nx * t, f.cy + f.uy * s + f.ny * t];
}

/** 道路に沿って `s0`〜`s1`、直角に `t0`〜`t1` の長方形（踏切の中心から測る）を塗る。 */
function frameBox(
  g: Geometry,
  f: CrossingFrame,
  s0: number,
  s1: number,
  t0: number,
  t1: number,
  color: readonly [number, number, number, number],
): void {
  g.polygon(
    [frameAt(f, s0, t0), frameAt(f, s1, t0), frameAt(f, s1, t1), frameAt(f, s0, t1)],
    color,
  );
}

/**
 * 遮断機の台の位置と、棒を下ろす向き。左側通行なので、踏切に入ってくる車線は、入ってくる向きの左にある。
 * 道路に沿う向き `u` に進む車は、`-u` の端から入り、左の `-n` の側を通る。
 */
function posts(f: CrossingFrame): { s: number; side: number; at: [number, number] }[] {
  const lateral = f.roadHalf - SIDEWALK_WIDTH / 2;
  return [
    { s: -(f.h - POST_INSET), side: -1 },
    { s: f.h - POST_INSET, side: 1 },
  ].map((p) => ({ ...p, at: frameAt(f, p.s, p.side * lateral) }));
}

/** 台の上の 2 つの警報灯の位置。 */
function lamps(
  f: CrossingFrame,
  at: readonly [number, number],
): [[number, number], [number, number]] {
  return [
    [at[0] + f.ux * LAMP_GAP, at[1] + f.uy * LAMP_GAP],
    [at[0] - f.ux * LAMP_GAP, at[1] - f.uy * LAMP_GAP],
  ];
}

export type CrossingMeshes = {
  /** 寄りから。踏板、レール、縞、遮断機の台と消えている警報灯。 */
  base: Geometry;
};

/** 形の決まっている踏切の頂点。踏切がなければ空である。 */
export function crossingMeshes(crossings: readonly RailCrossing[]): CrossingMeshes {
  const first = crossings[0];
  const g = new Geometry(first?.at ?? { x: 0, y: 0 });
  for (const c of crossings) {
    const f = crossingFrame(c);
    frameBox(g, f, -f.h, f.h, -f.roadHalf, f.roadHalf, CROSSING_PANEL_COLOR);
    // レールは、踏板の上を道路に直角に通す。線路が道路と斜めに交わるときは、踏板の端まで延ばす
    const across = Math.max(Math.abs(f.rx * f.nx + f.ry * f.ny), 0.5);
    const reach = f.roadHalf / across;
    const [mx, my] = [-f.ry, f.rx];
    for (const lane of [-TRACK_OFFSET, TRACK_OFFSET]) {
      for (const rail of [-RAIL_OFFSET, RAIL_OFFSET]) {
        const o = lane + rail;
        g.line(
          f.cx + mx * o - f.rx * reach,
          f.cy + my * o - f.ry * reach,
          f.cx + mx * o + f.rx * reach,
          f.cy + my * o + f.ry * reach,
          0,
          RAIL_RAIL_COLOR,
          RAIL_MIN_PX,
        );
      }
    }
    // 車道の両端の縞。黒の帯に、黄の印を 1 つおきに重ねる
    const pairs = Math.max(1, Math.round(f.carriage / STRIPE_LEN));
    const step = (2 * f.carriage) / (2 * pairs);
    for (const s of [-(f.h - STRIPE_THICK / 2), f.h - STRIPE_THICK / 2]) {
      frameBox(
        g,
        f,
        s - STRIPE_THICK / 2,
        s + STRIPE_THICK / 2,
        -f.carriage,
        f.carriage,
        CROSSING_BLACK,
      );
      for (let k = 0; k < 2 * pairs; k += 2) {
        const t0 = -f.carriage + k * step;
        frameBox(g, f, s - STRIPE_THICK / 2, s + STRIPE_THICK / 2, t0, t0 + step, CROSSING_YELLOW);
      }
    }
    for (const post of posts(f)) {
      const [a, b] = lamps(f, post.at);
      g.line(a[0], a[1], b[0], b[1], POST_HALF, CROSSING_POST_COLOR, LAMP_MIN_PX);
      for (const p of [a, b]) {
        g.disc(p[0], p[1], LAMP_RADIUS, CROSSING_LAMP_OFF_COLOR, LAMP_MIN_PX);
      }
    }
  }
  return { base: g };
}

export type ClosedCrossingMeshes = {
  /** 下ろした遮断機の棒。 */
  arms: Geometry;
  /** 点いている警報灯。交互に点くので、一方の灯火だけを集めた 2 組にする。 */
  lampsA: Geometry;
  lampsB: Geometry;
};

/** 閉じている踏切 `closed`（マスの x, y の組の並び）の、棒と警報灯の頂点。形が分かっていない踏切は飛ばす。 */
export function closedCrossingMeshes(
  crossings: ReadonlyMap<string, RailCrossing>,
  closed: ArrayLike<number>,
): ClosedCrossingMeshes {
  const first = crossings.get(`${closed[0] ?? 0},${closed[1] ?? 0}`);
  const origin = first?.at ?? { x: 0, y: 0 };
  const out = {
    arms: new Geometry(origin),
    lampsA: new Geometry(origin),
    lampsB: new Geometry(origin),
  };
  for (let i = 0; i + 2 <= closed.length; i += 2) {
    const c = crossings.get(`${closed[i]},${closed[i + 1]}`);
    if (c === undefined) {
      continue;
    }
    const f = crossingFrame(c);
    for (const post of posts(f)) {
      // 棒は、台から道路の中心線の手前まで、入ってくる車線の上に下ろす
      const end = frameAt(f, post.s, post.side * ARM_END_GAP);
      out.arms.line(post.at[0], post.at[1], end[0], end[1], ARM_HALF, CROSSING_RED, ARM_MIN_PX);
      const length = Math.hypot(end[0] - post.at[0], end[1] - post.at[1]);
      const marks = Math.max(1, Math.floor(length / (ARM_MARK * 2)));
      for (let k = 1; k < marks; k += 2) {
        const t0 = k / marks;
        const t1 = (k + 1) / marks;
        out.arms.line(
          post.at[0] + (end[0] - post.at[0]) * t0,
          post.at[1] + (end[1] - post.at[1]) * t0,
          post.at[0] + (end[0] - post.at[0]) * t1,
          post.at[1] + (end[1] - post.at[1]) * t1,
          ARM_HALF,
          CROSSING_ARM_WHITE,
          ARM_MIN_PX,
        );
      }
      const [a, b] = lamps(f, post.at);
      [a, b].forEach((p, k) => {
        const g = k === 0 ? out.lampsA : out.lampsB;
        g.disc(p[0], p[1], GLOW_RADIUS, CROSSING_GLOW_COLOR, LAMP_MIN_PX * 2.5);
        g.disc(p[0], p[1], LAMP_RADIUS, CROSSING_RED, LAMP_MIN_PX);
      });
    }
  }
  return out;
}
