// 区画を塗る長方形を、すぐそばの道路まで伸ばす。
// 区画は道路に面したマスから途切れずに続く所にしか塗れない（chizu-core の `paint_zone`）。
// 道路から 1 マス離して引きずっただけで 1 マスも塗れずに断られるので、間のマスも塗る形に直して送る。

import { TILE_BUILDING, TILE_ZONABLE, TILE_ZONE_SHIFT } from "../protocol/messages.ts";
import type { TileBox } from "./pressable.ts";
import type { Tile } from "./roads.ts";

/** 道路との間に空いていても、埋めて塗るマスの数。区画の奥行きの半分まで。 */
export const ZONE_SNAP_GAP = 3;
/** 道路から区画を塗れる奥行きの上限。 */
const MAX_DEPTH = 6;

/** 手元の地図。 */
export type ZoneGround = {
  /** マスのバイト。届いていないマスは null。 */
  byteAt: (at: Tile) => number | null;
  /** 道路のマスへ toward の向きに面した間口から、奥へ塗れるマスの数。面せなければ 0（`zoneDepthFrom`）。 */
  depthFrom: (road: Tile, toward: Tile) => number;
};

const SIDES: readonly Tile[] = [
  { x: -1, y: 0 },
  { x: 1, y: 0 },
  { x: 0, y: -1 },
  { x: 0, y: 1 },
];

const zoneOf = (byte: number): number => (byte >> TILE_ZONE_SHIFT) & 7;
const step = (t: Tile, d: Tile, n: number): Tile => ({ x: t.x + d.x * n, y: t.y + d.y * n });

/** 長方形の、side の側の辺のマス。 */
function edgeOf({ min, max }: TileBox, side: Tile): Tile[] {
  const tiles: Tile[] = [];
  if (side.x !== 0) {
    for (let y = min.y; y <= max.y; y++) {
      tiles.push({ x: side.x < 0 ? min.x : max.x, y });
    }
  } else {
    for (let x = min.x; x <= max.x; x++) {
      tiles.push({ x, y: side.y < 0 ? min.y : max.y });
    }
  }
  return tiles;
}

/**
 * どこかの辺を 1〜3 マス先の道路の際まで伸ばすと、引いた範囲のうち塗れるマスが増えるとき、
 * いちばん増える辺を伸ばして返す。増えなければ、そのまま返す。
 * 伸ばす所に別の区画があるときは、頼まれていない塗り替えになるので伸ばさない。
 */
export function snapZoneToRoad(
  box: TileBox,
  zone: number,
  { byteAt, depthFrom }: ZoneGround,
  maxSide: number,
): TileBox {
  const { min, max } = box;
  const inBox = (t: Tile) => t.x >= min.x && t.x <= max.x && t.y >= min.y && t.y <= max.y;
  const isEmpty = (t: Tile) => {
    const b = byteAt(t);
    return b !== null && (b & TILE_ZONABLE) !== 0 && (b & TILE_BUILDING) === 0;
  };
  /** 伸ばさなくても、どれかの向きの道路から途切れずに続くマスか。 */
  const reachable = (t: Tile) =>
    SIDES.some((d) => {
      for (let n = 1; n <= MAX_DEPTH; n++) {
        const at = step(t, d, n);
        if (depthFrom(at, d) >= n) {
          return true;
        }
        if (!isEmpty(at) || !(inBox(at) || zoneOf(byteAt(at) ?? 0) === zone)) {
          return false;
        }
      }
      return false;
    });

  let best: { side: Tile; gap: number; gain: number } | null = null;
  for (const side of SIDES) {
    const edge = edgeOf(box, side);
    // 道路まで gap マス空いた列で、伸ばすと新しく塗れるようになるマスの数
    const gains = new Array<number>(ZONE_SNAP_GAP + 1).fill(0);
    for (const start of edge) {
      let gap = 0;
      while (gap <= ZONE_SNAP_GAP && depthFrom(step(start, side, gap + 1), side) === 0) {
        gap++;
        if (!isEmpty(step(start, side, gap))) {
          gap = ZONE_SNAP_GAP + 1;
        }
      }
      if (gap === 0 || gap > ZONE_SNAP_GAP) {
        continue;
      }
      const depth = depthFrom(step(start, side, gap + 1), side) - gap;
      for (let n = 0; n < depth; n++) {
        const t = step(start, side, -n);
        if (!inBox(t) || !isEmpty(t)) {
          break;
        }
        if (!reachable(t)) {
          gains[gap] = (gains[gap] ?? 0) + 1;
        }
      }
    }
    let gain = 0;
    for (let gap = 1; gap <= ZONE_SNAP_GAP; gap++) {
      const other = edge.some((t) => {
        const z = zoneOf(byteAt(step(t, side, gap)) ?? 0);
        return z !== 0 && z !== zone;
      });
      if (other) {
        break;
      }
      gain += gains[gap] ?? 0;
      if (gain > 0 && (best === null || gain > best.gain)) {
        best = { side, gap, gain };
      }
    }
  }
  if (best === null) {
    return box;
  }
  const { side, gap } = best;
  const grown = {
    min: { x: min.x - (side.x < 0 ? gap : 0), y: min.y - (side.y < 0 ? gap : 0) },
    max: { x: max.x + (side.x > 0 ? gap : 0), y: max.y + (side.y > 0 ? gap : 0) },
  };
  return grown.max.x - grown.min.x < maxSide && grown.max.y - grown.min.y < maxSide ? grown : box;
}
