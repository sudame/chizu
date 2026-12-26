// 区画を塗る長方形を、すぐそばの道路まで伸ばす。
// 区画は道路に面したマスから途切れずに続く所にしか塗れない（chizu-core の `paint_zone`）。
// 道路から 1 マス離して引きずっただけで 1 マスも塗れずに断られるので、間のマスも塗る形に直して送る。

import { TILE_BUILDING, TILE_ROAD, TILE_ZONABLE, TILE_ZONE_SHIFT } from "../protocol/messages.ts";
import type { TileBox } from "./pressable.ts";
import type { Tile } from "./roads.ts";

/** 道路との間に空いていても、埋めて塗るマスの数。区画の奥行きの半分まで。 */
export const ZONE_SNAP_GAP = 3;

/** マスのバイト。届いていないマスは null。 */
export type TileByteAt = (at: Tile) => number | null;

type Side = { dx: number; dy: number };
const SIDES: readonly Side[] = [
  { dx: -1, dy: 0 },
  { dx: 1, dy: 0 },
  { dx: 0, dy: -1 },
  { dx: 0, dy: 1 },
];

/** 長方形の、side の側の辺から外へ step マス離れた 1 列のマス。step が 0 なら辺のマス。 */
function* edgeLine({ min, max }: TileBox, { dx, dy }: Side, step: number): Generator<Tile> {
  if (dx !== 0) {
    const x = (dx < 0 ? min.x : max.x) + dx * step;
    for (let y = min.y; y <= max.y; y++) {
      yield { x, y };
    }
  } else {
    const y = (dy < 0 ? min.y : max.y) + dy * step;
    for (let x = min.x; x <= max.x; x++) {
      yield { x, y };
    }
  }
}

const zoneOf = (byte: number): number => (byte >> TILE_ZONE_SHIFT) & 7;

/**
 * side の側へ何マス伸ばせば道路に届くか。届かないか、間に別の区画や建物、塗れないマスがあれば null。
 * 0 は、もう道路に面しているか、同じ区画に続いていて、伸ばさなくても塗れることを表す。
 */
function gapToRoad(box: TileBox, side: Side, zone: number, byteAt: TileByteAt): number | null {
  // 辺のマスから外へ途切れずにたどれている列だけを見る
  let open = [...edgeLine(box, side, 0)].map((t) => {
    const b = byteAt(t);
    return b !== null && (b & TILE_ZONABLE) !== 0 && (b & TILE_BUILDING) === 0;
  });
  for (let step = 1; step <= ZONE_SNAP_GAP + 1; step++) {
    const line = [...edgeLine(box, side, step)].map((t) => byteAt(t) ?? 0);
    if (line.some((b, i) => open[i] && (b & TILE_ROAD) !== 0)) {
      return step - 1;
    }
    if (step === 1 && line.some((b, i) => open[i] && zoneOf(b) === zone)) {
      return 0;
    }
    // 別の区画は、頼まれていないのに塗り替えない
    if (line.some((b) => zoneOf(b) !== 0 && zoneOf(b) !== zone)) {
      return null;
    }
    open = open.map((o, i) => {
      const b = line[i] ?? 0;
      return o && (b & TILE_ZONABLE) !== 0 && (b & TILE_BUILDING) === 0;
    });
  }
  return null;
}

/**
 * どの辺も道路に面していない長方形を、いちばん近い道路の際まで伸ばす。
 * すでに塗れる長方形、近くに道路がない長方形、伸ばすと 1 辺が maxSide を超える長方形は、そのまま返す。
 */
export function snapZoneToRoad(
  box: TileBox,
  zone: number,
  byteAt: TileByteAt,
  maxSide: number,
): TileBox {
  // 道路が中を通っていれば、そこから塗れる
  for (let y = box.min.y; y <= box.max.y; y++) {
    for (let x = box.min.x; x <= box.max.x; x++) {
      if (((byteAt({ x, y }) ?? 0) & TILE_ROAD) !== 0) {
        return box;
      }
    }
  }
  let best: { side: Side; gap: number } | null = null;
  for (const side of SIDES) {
    const gap = gapToRoad(box, side, zone, byteAt);
    if (gap === 0) {
      return box;
    }
    if (gap !== null && (best === null || gap < best.gap)) {
      best = { side, gap };
    }
  }
  if (best === null) {
    return box;
  }
  const { side, gap } = best;
  const min = {
    x: box.min.x - (side.dx < 0 ? gap : 0),
    y: box.min.y - (side.dy < 0 ? gap : 0),
  };
  const max = {
    x: box.max.x + (side.dx > 0 ? gap : 0),
    y: box.max.y + (side.dy > 0 ? gap : 0),
  };
  return max.x - min.x < maxSide && max.y - min.y < maxSide ? { min, max } : box;
}
