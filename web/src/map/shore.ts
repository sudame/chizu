// 岸の線をなめらかに描くための、水の濃さ。マスごとの水と陸をぼかした値を CPU で作り、
// シェーダーがマスの真ん中どうしの間をつないで、濃さが半分の所を岸にする。DOM に触らないので Vitest で確かめられる。

import { CHUNK_SIDE, TILE_WATER } from "../protocol/messages.ts";

/** 濃さの並びの 1 辺。チャンクのマスに、隣のチャンクの 1 マスずつを足す。 */
export const SHORE_SIDE = CHUNK_SIDE + 2;
/** 濃さの半分。これより濃い所が水になる。 */
export const SHORE_LEVEL = 128;
/**
 * ぼかした濃さを、マスの真ん中で水と陸が入れ替わらないように直す。建てられるマスかどうかの見た目を、中核とそろえるためである。
 * 幅 1 マスの川や陸は、ぼかすと反対の側へ大きく寄る。寄ったぶんより少し多く戻すと、およそ 1 マスの幅になり、斜めでも途切れない。
 */
function keepSide(level: number, water: boolean): number {
  const over = water ? SHORE_LEVEL - level : level - SHORE_LEVEL;
  if (over < -5) {
    return level;
  }
  const back = 5 + Math.max(0, over) * 1.25;
  return Math.min(255, Math.max(0, Math.round(SHORE_LEVEL + (water ? back : -back))));
}
/** ぼかす重み。横と縦に 1 回ずつかける。和は 64 である。 */
const KERNEL = [1, 6, 15, 20, 15, 6, 1];
const KERNEL_SUM = 64;
const RADIUS = (KERNEL.length - 1) / 2;

/** チャンクの水の様子。岸のないチャンクは、濃さを作らずに塗る。 */
export type Shore =
  | { kind: "land" }
  | { kind: "water" }
  | { kind: "mixed"; field: Uint8Array<ArrayBuffer> };

/**
 * チャンクの水の濃さを作る。`tilesAt(dx, dy)` は隣（-1〜1）のチャンクのマスで、まだ届いていなければ undefined を返す。
 * 届いていない隣は、いちばん近い手元のマスが続くものとする。両側が届いていれば、チャンクの境目の濃さは両側で同じになる。
 */
export function shoreOf(tilesAt: (dx: number, dy: number) => Uint8Array | undefined): Shore {
  // ぼかしと、隣の 1 マスの濃さに要る幅
  const pad = RADIUS + 1;
  const side = CHUNK_SIDE + 2 * pad;
  const water = new Uint8Array(side * side);
  const clamp = (v: number) => Math.min(CHUNK_SIDE - 1, Math.max(0, v));
  const chunkOf = (v: number) => (v < 0 ? -1 : v >= CHUNK_SIDE ? 1 : 0);
  const own = tilesAt(0, 0);
  const around = [-1, 0, 1].map((dy) => [-1, 0, 1].map((dx) => tilesAt(dx, dy)));
  let wet = 0;
  for (let y = 0; y < side; y++) {
    for (let x = 0; x < side; x++) {
      const tx = x - pad;
      const ty = y - pad;
      const [dx, dy] = [chunkOf(tx), chunkOf(ty)];
      const near = around[dy + 1]?.[dx + 1];
      const tile =
        near === undefined
          ? own?.[clamp(ty) * CHUNK_SIDE + clamp(tx)]
          : near[(ty - dy * CHUNK_SIDE) * CHUNK_SIDE + (tx - dx * CHUNK_SIDE)];
      if (((tile ?? 0) & TILE_WATER) !== 0) {
        water[y * side + x] = 1;
        wet++;
      }
    }
  }
  if (wet === 0) {
    return { kind: "land" };
  }
  if (wet === side * side) {
    return { kind: "water" };
  }
  const across = new Uint8Array(side * side);
  for (let y = 0; y < side; y++) {
    for (let x = RADIUS; x < side - RADIUS; x++) {
      let sum = 0;
      for (let k = 0; k < KERNEL.length; k++) {
        sum += (KERNEL[k] ?? 0) * (water[y * side + x + k - RADIUS] ?? 0);
      }
      across[y * side + x] = sum;
    }
  }
  const field = new Uint8Array(SHORE_SIDE * SHORE_SIDE);
  for (let y = 0; y < SHORE_SIDE; y++) {
    for (let x = 0; x < SHORE_SIDE; x++) {
      const at = (y + RADIUS) * side + x + RADIUS;
      let sum = 0;
      for (let k = 0; k < KERNEL.length; k++) {
        sum += (KERNEL[k] ?? 0) * (across[at + (k - RADIUS) * side] ?? 0);
      }
      const level = Math.round((sum * 255) / (KERNEL_SUM * KERNEL_SUM));
      field[y * SHORE_SIDE + x] = keepSide(level, water[at] === 1);
    }
  }
  return { kind: "mixed", field };
}
