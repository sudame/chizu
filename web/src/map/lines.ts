// 路線の色、一覧の読み方、地図に路線を重ねる描き方（docs/map-style.md の「鉄道」の路線）。
// 路線は中核の `RailLine` で、駅の並びと、通る線路を持つ。色は路線の添え字の順に 8 色を回して当てる。

import { hex } from "./palette.ts";
import {
  coursePieces,
  isHigh,
  type NodeCuts,
  pieceOffsets,
  type RailEnd,
  railEnds,
  ribbon,
} from "./rail-course.ts";
import { Geometry, type Tile } from "./roads.ts";

/** 路線の色。路線の添え字の順に当てる。車の色の表と、道路と信号の色から離してある（docs/design.md の 3.10 の 8）。 */
export const LINE_COLORS: readonly string[] = [
  "#0079c2",
  "#009944",
  "#f39800",
  "#8f76d6",
  "#e85298",
  "#00a7db",
  "#9c5e31",
  "#b0a400",
];
/** 色の呼び名。路線の名前に使う。 */
export const LINE_COLOR_NAMES: readonly string[] = [
  "青",
  "緑",
  "橙",
  "紫",
  "桃",
  "水",
  "茶",
  "黄緑",
];

/** chizu-wasm の rail_lines の、路線ごとの見出しの数の個数。 */
export const LINE_HEADER = 26;
/** rail_lines の、路線が通る線路 1 本の数の個数。 */
const LINE_TRACK_STRIDE = 5;
/** 本数の上限。chizu-core の MAX_LINE_TRAINS と同じ。 */
export const MAX_LINE_TRAINS = 16;

/** バスの路線の添え字に足してある数。chizu-core の BUS_ID と同じ。 */
export const BUS_ID = 2 ** 31;

/** バスの路線か。 */
export function isBusLine(line: { index: number }): boolean {
  return line.index >= BUS_ID;
}

/**
 * 路線の色の番号。chizu-wasm の trains::line_color と buses::bus_color と同じ。
 * バスの路線は、はじめの鉄道の路線と同じ色にならないよう 4 つずらす。
 */
export function lineColorIndex(index: number): number {
  return (index + (index >= BUS_ID ? 4 : 0)) % LINE_COLORS.length;
}

/** 路線の色（`#rrggbb`）。 */
export function lineColorCode(index: number): string {
  return LINE_COLORS[lineColorIndex(index)] ?? "#0079c2";
}

/** 路線の名前。色の呼び名に「線」を付け、8 本を超える路線には、同じ色の何本目かを添える。 */
export function lineName(index: number): string {
  const name = `${LINE_COLOR_NAMES[lineColorIndex(index)] ?? ""}${index >= BUS_ID ? "のバス" : "線"}`;
  const round = Math.floor((index % BUS_ID) / LINE_COLORS.length);
  return round === 0 ? name : `${name}（${round + 1}）`;
}

export type RailLineInfo = {
  /** 路線の ID。路線のコマンドで路線を指すのに使う。 */
  index: number;
  generation: number;
  looped: boolean;
  /** 遊ぶ人が決めた本数。 */
  trains: number;
  /** 行き詰まりを防ぐ本数の上限。 */
  cap: number;
  /** 走らせる本数（決めた本数を、上限と終点で折り返せる本数に抑えたもの）。 */
  allowed: number;
  /** 終点の駅で折り返せる本数。これより多く決めても、走らせる本数は増えない。 */
  turnCap: number;
  /** 終点で折り返せる本数が上限より少ないとき、その本数を決めている終点。そうでなければ null。 */
  turnLimit: TurnLimit | null;
  /** 上限を決めているもの。上限が 16 なら null（上限に抑えられていない）。 */
  capLimit: CapLimit | null;
  /** 終点で折り返せる本数が上限より少なく、区画の分け直しで路線の分が下がっているとき、その分け前。そうでなければ null。 */
  turnZone: ZoneShare | null;
  /** 線路が変わって進路を選べなくなった。 */
  stopped: boolean;
  /** 運転間隔（tick）。列車がなければ 0。 */
  headway: number;
  /** 1 周の見込み（tick）。 */
  roundTrip: number;
  /** 駅の並び。駅の敷地の min のマスで指す。 */
  stations: Tile[];
  /** 通る線路（重ならないもの）。 */
  tracks: { a: RailEnd; b: RailEnd }[];
  /** 待てる所の数。2 つ未満だと上限は 0 になる。 */
  waitPlaces: number;
  /** 上限が 0 のとき、進路を共有しているほかの路線。上限が 0 でなければ空。 */
  sharedWith: LineRef[];
};

type LineRef = { index: number; generation: number };

/** 共有の区画の枠と、そのうち路線の分け前。 */
export type ZoneShare = {
  /** 区画の枠（押さえた範囲の終わりを区画に置ける列車の数）。 */
  room: number;
  /** 枠のうち、この路線の分。 */
  share: number;
  /** 同じ枠を分ける、本数 1 以上のほかの路線の数。 */
  sharedLines: number;
};

/** 上限を決めているもの。待てる所の数か、共有の区画の分け前。 */
export type CapLimit = { kind: "waitPlaces" } | ({ kind: "zone" } & ZoneShare);

/** 終点で折り返せる本数を決めている終点。 */
export type TurnLimit = {
  /** 終点の駅。敷地の min のマスで指す。ほかの路線が折り返すホームを通り抜ける路線では、そのホームの駅である。 */
  station: Tile;
  /** 列車が折り返せるホームの数（1 か 2）。駅の線路をほかの路線も通る終点は 1 である。 */
  platforms: number;
  /** 同じホームを使う（着いて折り返すか、通り抜ける）ほかの路線の数。このホームの時間を分け合っている。 */
  sharedLines: number;
};

/** 決めても走らせられる本数の上限。行き詰まりを防ぐ上限と、終点で折り返せる本数の小さいほう。 */
export function lineLimit(line: RailLineInfo): number {
  return Math.min(line.cap, line.turnCap);
}

/** chizu-wasm の rail_lines の数の並びを読む。壊れていたら、読めたところまでにする。 */
export function parseLines(data: ArrayLike<number>): RailLineInfo[] {
  const out: RailLineInfo[] = [];
  let i = 0;
  while (i + LINE_HEADER <= data.length) {
    const at = (k: number) => data[i + k] ?? 0;
    const stationCount = at(9);
    const trackCount = at(10);
    const sharedCount = at(12);
    const sharedAt = i + LINE_HEADER + stationCount * 2 + trackCount * LINE_TRACK_STRIDE;
    const end = sharedAt + sharedCount * 2;
    if (end > data.length) {
      break;
    }
    const stations: Tile[] = [];
    for (let k = 0; k < stationCount; k++) {
      const p = i + LINE_HEADER + k * 2;
      stations.push({ x: data[p] ?? 0, y: data[p + 1] ?? 0 });
    }
    const tracks: RailLineInfo["tracks"] = [];
    for (let k = 0; k < trackCount; k++) {
      const p = i + LINE_HEADER + stationCount * 2 + k * LINE_TRACK_STRIDE;
      const n = (i: number) => data[p + i] ?? 0;
      tracks.push(railEnds(n(0), n(1), n(2), n(3), n(4)));
    }
    const sharedWith: LineRef[] = [];
    for (let k = 0; k < sharedCount; k++) {
      sharedWith.push({
        index: data[sharedAt + k * 2] ?? 0,
        generation: data[sharedAt + k * 2 + 1] ?? 0,
      });
    }
    out.push({
      index: at(0),
      generation: at(1),
      looped: at(2) === 1,
      trains: at(3),
      cap: at(4),
      allowed: at(5),
      turnCap: at(13),
      turnLimit:
        at(14) > 0
          ? { platforms: at(14), station: { x: at(15), y: at(16) }, sharedLines: at(17) }
          : null,
      capLimit:
        at(18) === 1
          ? { kind: "waitPlaces" }
          : at(18) === 2
            ? { kind: "zone", room: at(19), share: at(20), sharedLines: at(21) }
            : null,
      turnZone: at(22) === 1 ? { room: at(23), share: at(24), sharedLines: at(25) } : null,
      stopped: at(6) === 1,
      headway: at(7),
      roundTrip: at(8),
      stations,
      tracks,
      waitPlaces: at(11),
      sharedWith,
    });
    i = end;
  }
  return out;
}

/**
 * 1 tick が移動の何秒か。時計では 1 tick が 12 秒だが、移動は時計より 12 倍遅い尺度で進めるので、
 * 移動の上では 1 tick が 1 秒にあたる（docs/design.md の 1.6 と 3.10 の 8）。
 */
const MOVE_SECONDS_PER_TICK = 1;

/** tick の長さを、移動の分で書く。運転間隔や 1 周の時間に使う。 */
export function moveMinutes(ticks: number): string {
  const minutes = (ticks * MOVE_SECONDS_PER_TICK) / 60;
  return minutes < 10
    ? `${(Math.round(minutes * 10) / 10).toFixed(1)} 分`
    : `${Math.round(minutes)} 分`;
}

/** 路線の線の半分の太さ（マス）。引きと標準では、線路の太さ（0.8 マス）の中に収まる太さにする。 */
export const LINE_HALF = 0.22;
/** 引きと標準の線の、画面の半分の太さの下限（ピクセル）。 */
export const LINE_MIN_PX = 1.2;
/** 寄りと細部では、複線の真ん中（2 本の線路のあいだ）に細く引く。 */
export const LINE_NEAR_HALF = 0.05;
export const LINE_NEAR_MIN_PX = 0.8;

/** 線路の幅（マス）。並べる線は、隙間を含めてこの幅に収める。 */
export const TRACK_WIDTH = 0.8;
/** 線と線の隙間は、線の太さのこの割合。 */
export const LINE_GAP_RATIO = 0.1;
/** 1 本の線路の上に並べる線の数の上限。これより多い路線は、最後の 1 本の位置に重ねて束ねる。 */
export const MAX_LANES = 4;

/**
 * 同じ線路を通る路線が `count` 本あるときの並べ方。
 * 並べる本数は `MAX_LANES` までで、1 本の太さ（半分）と、隣の線との中心の間隔を返す。
 * 本数が増えても、半分の太さは 0 や負にならず、並べた幅は線路の幅（`TRACK_WIDTH`）を超えない。
 */
export function laneLayout(count: number): { lanes: number; half: number; pitch: number } {
  const lanes = Math.max(1, Math.min(count, MAX_LANES));
  const unit = 1 + LINE_GAP_RATIO;
  const half = Math.min(LINE_HALF, TRACK_WIDTH / (2 * unit * lanes));
  return { lanes, half, pitch: 2 * half * unit };
}

export type LineMeshes = {
  /** 引きと標準。 */
  far: Geometry;
  /** 寄りと細部。 */
  near: Geometry;
  /** 高架と坂の上の、引きと標準、寄りと細部。 */
  highFar: Geometry;
  highNear: Geometry;
};

/**
 * 路線を線路の上に路線の色で重ねる。止まっている路線は描かない。
 * 同じ線路を通る路線が複数あるときは、路線の添え字の順に横へ並べる（線路の幅に収まるよう太さを抑え、並べきれない分は最後の位置に束ねる）。
 * 線路の曲線（`cuts`）に沿わせる。
 */
export function lineMeshes(lines: readonly RailLineInfo[], cuts: NodeCuts = new Map()): LineMeshes {
  const live = lines.filter((l) => !l.stopped && l.tracks.length > 0);
  const origin = live[0]?.tracks[0]?.a ?? { x: 0, y: 0 };
  const meshes: LineMeshes = {
    far: new Geometry(origin),
    near: new Geometry(origin),
    highFar: new Geometry(origin),
    highNear: new Geometry(origin),
  };
  // 線路ごとに通る路線の添え字を集める。向きによらず同じ線路として数える
  const key = (a: Tile, b: Tile) => {
    const first = a.x < b.x || (a.x === b.x && a.y <= b.y);
    const [p, q] = first ? [a, b] : [b, a];
    return `${p.x},${p.y},${q.x},${q.y}`;
  };
  const users = new Map<string, number[]>();
  for (const line of live) {
    for (const { a, b } of line.tracks) {
      const k = key(a, b);
      const list = users.get(k);
      if (list === undefined) {
        users.set(k, [line.index]);
      } else {
        list.push(line.index);
      }
    }
  }
  for (const list of users.values()) {
    list.sort((x, y) => x - y);
  }
  for (const line of live) {
    const color = hex(lineColorCode(line.index));
    const lanes = line.tracks.map(({ a, b }) => {
      const list = users.get(key(a, b)) ?? [line.index];
      const { lanes, half, pitch } = laneLayout(list.length);
      // 並べきれない路線は最後の位置に束ねる
      const slot = Math.min(list.indexOf(line.index), lanes - 1);
      // a から b への右が正。線路の中心線を中心に、lanes 本を等しい幅で並べる
      const offset = (slot - (lanes - 1) / 2) * pitch;
      const forward = a.x < b.x || (a.x === b.x && a.y <= b.y);
      return { shift: forward ? offset : -offset, half };
    });
    for (const piece of coursePieces(line.tracks, cuts)) {
      const [from, to] = pieceOffsets(piece, (t) => lanes[t]?.shift ?? 0);
      const half = Math.min(...piece.tracks.map((t) => lanes[t.track]?.half ?? LINE_HALF));
      const nearHalf = Math.min(LINE_NEAR_HALF, half);
      const k = nearHalf / half;
      const [far, near] = isHigh(piece)
        ? [meshes.highFar, meshes.highNear]
        : [meshes.far, meshes.near];
      ribbon(far, piece, from, to, half, color, LINE_MIN_PX);
      ribbon(near, piece, from * k, to * k, nearHalf, color, LINE_NEAR_MIN_PX);
    }
  }
  return meshes;
}

/** 路線が駅 `at`（敷地の min のマス）に止まるか。 */
export function stopsAt(line: RailLineInfo, at: Tile): boolean {
  return line.stations.some((s) => s.x === at.x && s.y === at.y);
}

/** 路線の駅の並びを、始点から終点（環状なら始点に戻る）の順に、名前をつないだ文にする。 */
export function stationChain(line: RailLineInfo, nameOf: (t: Tile) => string): string {
  const names = line.stations.map(nameOf);
  if (line.looped && names.length > 0) {
    names.push(names[0] ?? "");
  }
  return names.join(" → ");
}
