import { describe, expect, test } from "vitest";
import { CHUNK_SIDE, TILE_WATER } from "../protocol/messages.ts";
import { SHORE_LEVEL, SHORE_SIDE, type Shore, shoreOf } from "./shore.ts";

/** 世界のマスが水かを決める関数から、チャンク (cx, cy) のマスを作る。 */
function tiles(cx: number, cy: number, water: (x: number, y: number) => boolean): Uint8Array {
  return Uint8Array.from({ length: CHUNK_SIDE * CHUNK_SIDE }, (_, i) =>
    water(cx * CHUNK_SIDE + (i % CHUNK_SIDE), cy * CHUNK_SIDE + Math.floor(i / CHUNK_SIDE))
      ? TILE_WATER
      : 0,
  );
}
const shoreAt = (cx: number, cy: number, water: (x: number, y: number) => boolean) =>
  shoreOf((dx, dy) => tiles(cx + dx, cy + dy, water));
const field = (shore: Shore) => {
  if (shore.kind !== "mixed") {
    throw new Error(`岸がない：${shore.kind}`);
  }
  return (x: number, y: number) => shore.field[(y + 1) * SHORE_SIDE + x + 1] ?? 0;
};

describe("shoreOf", () => {
  test("水だけ、陸だけのチャンクは、濃さを作らない", () => {
    expect(shoreAt(0, 0, () => false)).toEqual({ kind: "land" });
    expect(shoreAt(0, 0, () => true)).toEqual({ kind: "water" });
  });

  test("マスの真ん中では、1 マスの池や中洲も、水と陸が入れ替わらない", () => {
    const water = (x: number, y: number) => (x === 10 && y === 10) || (x > 40 && x + y !== 90);
    const at = field(shoreAt(0, 0, water));
    for (let y = 0; y < CHUNK_SIDE; y++) {
      for (let x = 0; x < CHUNK_SIDE; x++) {
        expect(at(x, y) > SHORE_LEVEL, `${x},${y}`).toBe(water(x, y));
      }
    }
  });

  test("隣り合うチャンクの境目で、濃さが食い違わない", () => {
    const water = (x: number, y: number) => (x - 64) ** 2 + (y - 30) ** 2 < 200;
    const left = field(shoreAt(0, 0, water));
    const right = field(shoreAt(1, 0, water));
    for (let y = -1; y <= CHUNK_SIDE; y++) {
      expect(left(CHUNK_SIDE, y)).toBe(right(0, y));
      expect(left(CHUNK_SIDE - 1, y)).toBe(right(-1, y));
    }
  });

  test("ゆるい斜めの岸で、1 マスの段がならされる", () => {
    // 4 マス進むごとに 1 マス下がる岸。濃さが半分になる高さを、列ごとに求める
    const at = field(shoreAt(0, 0, (x, y) => y >= 20 + Math.floor(x / 4)));
    const heights = Array.from({ length: 24 }, (_, i) => {
      const x = 16 + i;
      let y = 0;
      while (at(x, y + 1) < SHORE_LEVEL) {
        y++;
      }
      return y + (SHORE_LEVEL - at(x, y)) / (at(x, y + 1) - at(x, y));
    });
    const steps = heights.slice(1).map((h, i) => h - (heights[i] ?? 0));
    expect(Math.max(...steps)).toBeLessThan(0.5);
  });

  test("隣が届いていなければ、端のマスが続くものとする", () => {
    const own = tiles(0, 0, () => true);
    expect(shoreOf((dx, dy) => (dx === 0 && dy === 0 ? own : undefined))).toEqual({
      kind: "water",
    });
  });
});
