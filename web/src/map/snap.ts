// 道路を引くときの、既存の道路への吸い付きと、つながりの判定。DOM に触らないので Vitest で確かめられる。

import { NODE_STRIDE, SEGMENT_STRIDE } from "../protocol/messages.ts";
import { HIGHWAY_CODE } from "./lanes.ts";
import type { Tile } from "./roads.ts";
import {
  MAX_ROAD_TILES,
  ROTATION_STEPS,
  serviceFootprint,
  snapToEightDirections,
} from "./tools.ts";

/** 寄って見ているときの吸い付く範囲（マス）。縦横斜めに数える。 */
export const SNAP_RADIUS = 1;
/** どれだけ引いて見ていても、これより遠くへは吸い付けない（マス）。 */
export const MAX_SNAP_RADIUS = 6;
/** 吸い付く範囲の、画面での大きさ（CSS ピクセル）。指は細かく狙えないので広くする。 */
const SNAP_PX = 8;
const TOUCH_SNAP_PX = 16;

/**
 * 倍率に合わせた吸い付く範囲（マス）。引いて見るほど 1 マスが小さくなって狙えないので、
 * 画面での大きさがそろうように広げる。
 */
export function snapRadius(zoom: number, touch: boolean): number {
  const tiles = Math.round((touch ? TOUCH_SNAP_PX : SNAP_PX) / zoom);
  return Math.min(MAX_SNAP_RADIUS, Math.max(SNAP_RADIUS, tiles));
}

/**
 * 道路のマスの種類。node は区間の端（つなげるところ）、road は区間の途中。
 * 高速道路の途中と、外の世界につながる外側の端は、中核が道路をつなぐことを断るので、
 * 吸い付き先にもつながりにも数えない。
 */
export type RoadTileKind = "node" | "road" | "highway" | "outside";

const RANK: Record<RoadTileKind, number> = { highway: 1, road: 1, node: 2, outside: 3 };

type SegmentLine = { ax: number; ay: number; bx: number; by: number; highway: boolean };

/** マスの土地の様子。まだ届いていないマスは null。 */
export type LandAt = (t: Tile) => { owned: boolean; water: boolean } | null;

/** 道路が通るマスの索引。 */
export type RoadIndex = {
  readonly tiles: ReadonlyMap<string, RoadTileKind>;
  readonly size: number;
  readonly segments: readonly SegmentLine[];
  /** マスを通る区間の番号。 */
  readonly through: ReadonlyMap<string, readonly number[]>;
};

const key = (x: number, y: number) => `${x},${y}`;

export const EMPTY_ROAD_INDEX: RoadIndex = {
  tiles: new Map(),
  size: 0,
  segments: [],
  through: new Map(),
};

/** マス t が、区間の直線の上にあるか。 */
function onLine(s: SegmentLine, t: Tile): boolean {
  const dx = s.bx - s.ax;
  const dy = s.by - s.ay;
  const len = Math.max(Math.abs(dx), Math.abs(dy));
  const k = Math.max(Math.abs(t.x - s.ax), Math.abs(t.y - s.ay));
  return k <= len && t.x === s.ax + Math.sign(dx) * k && t.y === s.ay + Math.sign(dy) * k;
}

/**
 * Worker から届いた区間とノードから、道路が通るマスの索引を作る。
 * ノードの 4 つ目の数は、外の世界につながる外側の端なら 1 である。
 */
export function buildRoadIndex(segments: Float64Array, nodes: Float64Array): RoadIndex {
  const tiles = new Map<string, RoadTileKind>();
  const lines: SegmentLine[] = [];
  const through = new Map<string, number[]>();
  const mark = (x: number, y: number, kind: RoadTileKind) => {
    const k = key(x, y);
    const old = tiles.get(k);
    if (old === undefined || RANK[kind] > RANK[old]) {
      tiles.set(k, kind);
    }
  };
  for (let i = 0; i + SEGMENT_STRIDE <= segments.length; i += SEGMENT_STRIDE) {
    const [ax = 0, ay = 0, bx = 0, by = 0, kind = 0] = segments.subarray(i, i + SEGMENT_STRIDE);
    const dx = bx - ax;
    const dy = by - ay;
    const len = Math.max(Math.abs(dx), Math.abs(dy));
    const straight = dx === 0 || dy === 0 || Math.abs(dx) === Math.abs(dy);
    const highway = kind === HIGHWAY_CODE;
    const inner: RoadTileKind = highway ? "highway" : "road";
    const id = lines.length;
    lines.push({ ax, ay, bx, by, highway });
    const pass = (x: number, y: number) => {
      const k = key(x, y);
      const list = through.get(k);
      if (list === undefined) {
        through.set(k, [id]);
      } else {
        list.push(id);
      }
    };
    if (straight) {
      for (let k = 1; k < len; k++) {
        mark(ax + Math.sign(dx) * k, ay + Math.sign(dy) * k, inner);
        pass(ax + Math.sign(dx) * k, ay + Math.sign(dy) * k);
      }
    }
    // 高速道路の端がどちらの端かは、ノードから分かる
    mark(ax, ay, highway ? "highway" : "node");
    mark(bx, by, highway ? "highway" : "node");
    pass(ax, ay);
    pass(bx, by);
  }
  for (let i = 0; i + NODE_STRIDE <= nodes.length; i += NODE_STRIDE) {
    mark(nodes[i] ?? 0, nodes[i + 1] ?? 0, nodes[i + 3] === 1 ? "outside" : "node");
  }
  return { tiles, size: tiles.size, segments: lines, through };
}

/**
 * 中核の check_road が断る道路か（高速道路の途中を通る、既存の道路と同じ歩みを共有する、
 * 斜めの角で既存の斜めの道路と交わる）。マスが建設できる土地かは見ない。
 */
export function isRefused(index: RoadIndex, from: Tile, to: Tile): boolean {
  const lines = index.segments;
  const through = (t: Tile) => index.through.get(key(t.x, t.y)) ?? [];
  const sharesStep = (p: Tile, q: Tile) =>
    through(p).some((id) => {
      const s = lines[id];
      return s !== undefined && onLine(s, q);
    });
  const tiles = [...lineTiles(from, to)];
  for (const t of tiles) {
    const kind = index.tiles.get(key(t.x, t.y));
    if (kind !== "node" && through(t).some((id) => lines[id]?.highway === true)) {
      return true;
    }
  }
  const diagonal = from.x !== to.x && from.y !== to.y;
  for (let k = 0; k + 1 < tiles.length; k++) {
    const p = tiles[k] as Tile;
    const q = tiles[k + 1] as Tile;
    if (sharesStep(p, q)) {
      return true;
    }
    if (diagonal && sharesStep({ x: q.x, y: p.y }, { x: p.x, y: q.y })) {
      return true;
    }
  }
  return false;
}

/** つなげるマスか。高速道路の途中は含まない。 */
function connectable(index: RoadIndex, t: Tile): RoadTileKind | null {
  const kind = index.tiles.get(key(t.x, t.y));
  return kind === "node" || kind === "road" ? kind : null;
}

/** 道路のマスか。高速道路の途中も含む。 */
export function isRoadTile(index: RoadIndex, t: Tile): boolean {
  return index.tiles.has(key(t.x, t.y));
}

/** 区画を塗れる奥行き（マス）。縦横の道路は chizu-core の ZONE_DEPTH、斜めの道路は DIAGONAL_LOT_SIDE と同じ。 */
const ZONE_DEPTH = 6;
const DIAGONAL_ZONE_DEPTH = 2;

/**
 * 道路のマス road へ、縦か横の向き toward に面した間口から、奥へ何マスまで区画を塗れるか。
 * 高速道路と、向きに沿って延びる道路（行き止まりの先など）には面せないので 0。
 */
export function zoneDepthFrom(index: RoadIndex, road: Tile, toward: Tile): number {
  let depth = 0;
  for (const id of index.through.get(key(road.x, road.y)) ?? []) {
    const s = index.segments[id];
    if (s === undefined || s.highway) {
      continue;
    }
    const [dx, dy] = [s.bx - s.ax, s.by - s.ay];
    if (dx !== 0 && dy !== 0) {
      depth = Math.max(depth, DIAGONAL_ZONE_DEPTH);
    } else if (dx * toward.x + dy * toward.y === 0) {
      depth = ZONE_DEPTH;
    }
  }
  return depth;
}

/** 斜めの道路へ向かう向き。中核と同じ順に調べる。 */
const DIAGONALS: readonly Tile[] = [
  { x: 1, y: -1 },
  { x: 1, y: 1 },
  { x: -1, y: 1 },
  { x: -1, y: -1 },
];

/**
 * マス front が、斜めの道路に面した間口になる向き（x と y が 1 か -1）。面していなければ null。
 * 横と縦の隣のマスを、高速道路でない同じ斜めの区間が続けて通るときに面する（中核の `Network::frontage` と同じ）。
 */
export function diagonalFront(index: RoadIndex, front: Tile): Tile | null {
  for (const toward of DIAGONALS) {
    const across = { x: front.x, y: front.y + toward.y };
    for (const id of index.through.get(key(front.x + toward.x, front.y)) ?? []) {
      const s = index.segments[id];
      if (s !== undefined && !s.highway && s.ax !== s.bx && s.ay !== s.by && onLine(s, across)) {
        return toward;
      }
    }
  }
  return null;
}

const aligned = (from: Tile, to: Tile) => {
  const dx = Math.abs(to.x - from.x);
  const dy = Math.abs(to.y - from.y);
  return dx === 0 || dy === 0 || dx === dy;
};

/**
 * `around` の周り（radius マス）にある、つなげる道路のマスのうち最良のもの。
 * 近いものを選び、端は 1 マス遠くても途中より優先する。同じなら `prefer` に近いものを選ぶ。
 * `accept` が偽のマスは選ばない。
 */
function nearestRoad(
  index: RoadIndex,
  around: Tile,
  prefer: Tile,
  radius: number,
  accept: (t: Tile) => boolean,
): Tile | null {
  let best: { tile: Tile; rank: number; dist: number } | null = null;
  for (let dy = -radius; dy <= radius; dy++) {
    for (let dx = -radius; dx <= radius; dx++) {
      const tile = { x: around.x + dx, y: around.y + dy };
      const kind = connectable(index, tile);
      if (kind === null || !accept(tile)) {
        continue;
      }
      const rank = Math.max(Math.abs(dx), Math.abs(dy)) - (kind === "node" ? 1.5 : 0);
      const dist = (tile.x - prefer.x) ** 2 + (tile.y - prefer.y) ** 2;
      if (best === null || rank < best.rank || (rank === best.rank && dist < best.dist)) {
        best = { tile, rank, dist };
      }
    }
  }
  return best?.tile ?? null;
}

/** 周り（radius マス）を通る高速道路の、道路をつなげる端。高速道路がないか、つなげる端がなければ null。 */
function highwayJoint(index: RoadIndex, around: Tile, radius: number): Tile | null {
  for (let dy = -radius; dy <= radius; dy++) {
    for (let dx = -radius; dx <= radius; dx++) {
      for (const id of index.through.get(key(around.x + dx, around.y + dy)) ?? []) {
        const s = index.segments[id];
        if (s?.highway !== true) {
          continue;
        }
        for (const end of [
          { x: s.ax, y: s.ay },
          { x: s.bx, y: s.by },
        ]) {
          if (index.tiles.get(key(end.x, end.y)) === "node") {
            return end;
          }
        }
      }
    }
  }
  return null;
}

/**
 * 始点にするマスを、近くの道路の端か区間の上のマスに吸い付ける。道路の上ならそのまま。
 * 高速道路の途中にはつなげないので、そこを押したら、つなげる端を始点にする。
 * 買っていない土地では、どのみち道路を始められないので、高速道路の近くを押したときも同じにする。
 */
export function snapRoadStart(
  index: RoadIndex,
  cursor: Tile,
  radius = SNAP_RADIUS,
  land: LandAt = () => null,
): Tile {
  if (connectable(index, cursor) !== null) {
    return cursor;
  }
  return (
    nearestRoad(index, cursor, cursor, radius, () => true) ??
    highwayJoint(index, cursor, land(cursor)?.owned === false ? radius : 0) ??
    cursor
  );
}

/** 始点から見て、a と b が同じ向き（8 方向）にあるか。 */
const sameDirection = (start: Tile, a: Tile, b: Tile) =>
  Math.sign(a.x - start.x) === Math.sign(b.x - start.x) &&
  Math.sign(a.y - start.y) === Math.sign(b.y - start.y);

/**
 * 終点を求める。まず始点から 8 方向のどれかに寄せ、その終点の近くに道路があれば吸い付ける。
 * 吸い付けたあとも始点から縦横か 45 度の直線にならない道路は選ばない。
 * すぐ隣（SNAP_RADIUS）より遠い道路へは、引いた直線をまっすぐ延ばして届くときだけ吸い付ける。
 * 曲がった道路にも、もう通り越した道路へ戻る短い道路にもしない。
 */
export function snapRoadEnd(
  index: RoadIndex,
  start: Tile,
  cursor: Tile,
  radius = SNAP_RADIUS,
): Tile {
  const line = snapToEightDirections(start, cursor);
  if (connectable(index, line) !== null) {
    return line;
  }
  const passed = new Set([...lineTiles(start, line)].map((t) => key(t.x, t.y)));
  const near = nearestRoad(index, line, cursor, radius, (t) => {
    const len = Math.max(Math.abs(t.x - start.x), Math.abs(t.y - start.y));
    const back = Math.max(Math.abs(t.x - line.x), Math.abs(t.y - line.y));
    if (back > SNAP_RADIUS && (passed.has(key(t.x, t.y)) || !sameDirection(start, line, t))) {
      return false;
    }
    return len > 0 && len <= MAX_ROAD_TILES && aligned(start, t) && !isRefused(index, start, t);
  });
  return near ?? line;
}

/** 始点から終点までの直線のマス。両端を含む。 */
function* lineTiles(from: Tile, to: Tile): Generator<Tile> {
  const len = Math.max(Math.abs(to.x - from.x), Math.abs(to.y - from.y));
  const sx = Math.sign(to.x - from.x);
  const sy = Math.sign(to.y - from.y);
  for (let k = 0; k <= len; k++) {
    yield { x: from.x + sx * k, y: from.y + sy * k };
  }
}

/**
 * 引こうとしている道路が、既存のどの道路ともつながらないか。
 * 道路が 1 本もない街では、比べるものがないので偽にする。
 */
export function isDisconnected(index: RoadIndex, from: Tile, to: Tile): boolean {
  if (index.size === 0) {
    return false;
  }
  for (const t of lineTiles(from, to)) {
    if (connectable(index, t) !== null) {
      return false;
    }
  }
  return true;
}

/** 道路が通れない土地の理由。中核も断るものだけを、押す前に示す。通れるか分からないときは null。 */
export function landRefusal(land: LandAt, from: Tile, to: Tile): string | null {
  let water = false;
  for (const t of lineTiles(from, to)) {
    const at = land(t);
    if (at?.owned === false) {
      return "買っていない土地を通る";
    }
    water ||= at?.water === true;
  }
  return water ? "水辺を通る" : null;
}

/** つながらない道路をプレビューで知らせる文。 */
export const DISCONNECTED_NOTICE =
  "既存の道路につながらない：電気と水道が届かず、区画が建たない（Alt を押すと吸い付かない）";

/**
 * 道路の始点と終点を求める。始点を決めていなければ、始点はカーソルを吸い付けたマスで、終点も同じにする。
 * `noSnap`（Alt を押している）なら吸い付けず、終点は8方向に寄せるだけにする。
 */
export function roadEndpoints(
  index: RoadIndex,
  start: Tile | null,
  cursor: Tile,
  noSnap: boolean,
  radius = SNAP_RADIUS,
  land: LandAt = () => null,
): { from: Tile; to: Tile } {
  if (start === null) {
    const from = noSnap ? cursor : snapRoadStart(index, cursor, radius, land);
    return { from, to: from };
  }
  const to = noSnap
    ? snapToEightDirections(start, cursor)
    : snapRoadEnd(index, start, cursor, radius);
  return { from: start, to };
}

/** 施設を置く間口のマスと向き。rotation が null なら、向きは中核の答えから決める。 */
export type FacilitySpot = { at: Tile; rotation: number | null };

/**
 * 施設を、カーソルから radius マスまでの道路沿いへ寄せる。間口の全体が高速道路でない道路に面し、
 * 敷地が道路、水辺、買っていない土地、occupied（ほかの施設の敷地）に掛からない置き方のうち、
 * 敷地がカーソルにいちばん近いものを選ぶ。同じ近さなら、敷地の真ん中がカーソルに近いものにする。
 * rotation を渡すと、その向きだけを探す。なければ null。線路と重なるかは見ない。
 */
export function facilitySpot(
  index: RoadIndex,
  cursor: Tile,
  size: { width: number; depth: number },
  radius: number,
  rotation: number | null,
  land: LandAt = () => null,
  occupied: readonly { min: Tile; max: Tile }[] = [],
): FacilitySpot | null {
  const rotations = rotation === null ? [0, 1, 2, 3] : [rotation];
  const fits = (at: Tile, r: number, { min, max }: { min: Tile; max: Tile }): boolean => {
    const [dx, dy] = ROTATION_STEPS[r] ?? [0, -1];
    for (let i = 0; i < size.width; i++) {
      if (connectable(index, { x: at.x - dy * i + dx, y: at.y + dx * i + dy }) === null) {
        return false;
      }
    }
    if (
      occupied.some(
        (o) => o.min.x <= max.x && min.x <= o.max.x && o.min.y <= max.y && min.y <= o.max.y,
      )
    ) {
      return false;
    }
    for (let y = min.y; y <= max.y; y++) {
      for (let x = min.x; x <= max.x; x++) {
        const ground = land({ x, y });
        if (index.tiles.has(key(x, y)) || ground?.owned === false || ground?.water === true) {
          return false;
        }
      }
    }
    return true;
  };
  // 間口のマスは敷地の角なので、敷地の大きさのぶんだけ広く探す
  const reach = radius + Math.max(size.width, size.depth) - 1;
  let best: { at: Tile; rotation: number; gap: number; center: number } | null = null;
  for (let dy = -reach; dy <= reach; dy++) {
    for (let dx = -reach; dx <= reach; dx++) {
      const at = { x: cursor.x + dx, y: cursor.y + dy };
      for (const r of rotations) {
        const site = serviceFootprint(at, r, size.width, size.depth);
        const { min, max } = site;
        const gx = Math.max(min.x - cursor.x, 0, cursor.x - max.x);
        const gy = Math.max(min.y - cursor.y, 0, cursor.y - max.y);
        const gap = gx * gx + gy * gy;
        const center =
          ((min.x + max.x) / 2 - cursor.x) ** 2 + ((min.y + max.y) / 2 - cursor.y) ** 2;
        const nearer =
          best === null || gap < best.gap || (gap === best.gap && center < best.center);
        if (Math.max(gx, gy) <= radius && nearer && fits(at, r, site)) {
          best = { at, rotation: r, gap, center };
        }
      }
    }
  }
  return best === null ? null : { at: best.at, rotation: best.rotation };
}
