// バス通りの使いどころ。バスの路線が通り、車が混んでいる道路の区間を選び出し、地図の印と札に使う。
// 空いている道路や、バスの通らない道路をバス通りにしても、移動はほとんど速くならない。

import { SEGMENT_STRIDE } from "../protocol/messages.ts";
import { BUS_STREET_CODE } from "./lanes.ts";
import type { RailLineInfo } from "./lines.ts";
import type { Tile } from "./roads.ts";

/** 1 日のうちいちばん混むときの段階。chizu-wasm の day_crowding の値で、0 は届いていないか、高速道路である。 */
export type DayCrowding = 0 | 1 | 2 | 3;
/** バス通りが効く、混み具合の段階の下限（混む）。 */
const HELPED_LEVEL = 2;

export type BusStreetUse = {
  from: Tile;
  to: Tile;
  /** 通っているバスの路線の数。 */
  lines: number;
  level: DayCrowding;
  /** いまの種類を変えると効くか。すでにバス通りなら false にする。 */
  helps: boolean;
};

/** 直線 a → b と c → d が、同じ線の上で 1 歩以上重なるか。 */
function overlaps(a: Tile, b: Tile, c: Tile, d: Tile): boolean {
  const [dx, dy] = [b.x - a.x, b.y - a.y];
  const off = (p: Tile) => (p.x - a.x) * dy - (p.y - a.y) * dx;
  if ((dx === 0 && dy === 0) || off(c) !== 0 || off(d) !== 0) {
    return false;
  }
  const along = (p: Tile) => (dx !== 0 ? p.x : p.y);
  const lo = Math.max(Math.min(along(a), along(b)), Math.min(along(c), along(d)));
  const hi = Math.min(Math.max(along(a), along(b)), Math.max(along(c), along(d)));
  return hi - lo >= 1;
}

/**
 * バスの路線が通る区間を挙げる。segments は chizu-wasm の road_segments、levels は同じ並びの day_crowding の値である。
 * 道路網と値の版が違って長さが合わないときは、値が届いていないものとして扱う。
 */
export function busStreetUses(
  segments: ArrayLike<number>,
  levels: ArrayLike<number>,
  lines: readonly RailLineInfo[],
): BusStreetUse[] {
  const known = levels.length === segments.length / SEGMENT_STRIDE;
  const uses: BusStreetUse[] = [];
  for (let i = 0; i + SEGMENT_STRIDE <= segments.length; i += SEGMENT_STRIDE) {
    const from = { x: segments[i] ?? 0, y: segments[i + 1] ?? 0 };
    const to = { x: segments[i + 2] ?? 0, y: segments[i + 3] ?? 0 };
    const passing = lines.filter((l) => l.tracks.some((t) => overlaps(from, to, t.a, t.b)));
    if (passing.length > 0) {
      const level = known ? ((levels[i / SEGMENT_STRIDE] ?? 0) as DayCrowding) : 0;
      const helps = level >= HELPED_LEVEL && segments[i + 4] !== BUS_STREET_CODE;
      uses.push({ from, to, lines: passing.length, level, helps });
    }
  }
  return uses;
}
