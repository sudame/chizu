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
  test("岸の線がかかる範囲だけを四角で覆う", () => {
    // 岸は x が 22 の縦の線なので、20〜24 のかたまりだけにかかる
    const shore = shoreAt(0, 0, (x) => x >= 22);
    const cover = shore.kind === "mixed" ? [...shore.cover].map((v) => v * CHUNK_SIDE) : [];
    expect(cover).toHaveLength(16 * 12);
    const xs = cover.filter((_, i) => i % 2 === 0);
    const ys = cover.filter((_, i) => i % 2 === 1);
    expect([Math.min(...xs), Math.max(...xs)]).toEqual([20, 24]);
    expect([Math.min(...ys), Math.max(...ys)]).toEqual([0, CHUNK_SIDE]);
    // かたまりの境目の上の横の岸は、上下のかたまりにかかり、横につながった四角が 2 つになる
    const edge = shoreAt(0, 0, (_, y) => y >= 56);
    expect(edge.kind === "mixed" && edge.cover.length).toBe(2 * 12);
  });
  test("水だけ、陸だけのチャンクは、濃さを作らない", () => {
    expect(shoreAt(0, 0, () => false)).toEqual({ kind: "land" });
    expect(shoreAt(0, 0, () => true)).toEqual({ kind: "water" });
  });

  test("四角で覆わない範囲では、濃さの水と陸がマスと食い違わない", () => {
    const water = (x: number, y: number) => (x - 30) ** 2 + (y - 25) ** 2 < 300 || x === y + 20;
    const shore = shoreAt(0, 0, water);
    const at = field(shore);
    const covered = new Set<number>();
    const cover = shore.kind === "mixed" ? [...shore.cover].map((v) => v * CHUNK_SIDE) : [];
    // 四角 1 つは、左上から始まり右下を 5 つめに持つ 6 つの頂点である
    for (let i = 0; i < cover.length; i += 12) {
      const [x0 = 0, y0 = 0] = cover.slice(i, i + 2);
      const [x1 = 0, y1 = 0] = cover.slice(i + 8, i + 10);
      for (let y = y0; y < y1; y++) {
        for (let x = x0; x < x1; x++) {
          covered.add(y * CHUNK_SIDE + x);
        }
      }
    }
    expect(covered.size).toBeLessThan(CHUNK_SIDE ** 2 / 2);
    for (let y = 0; y < CHUNK_SIDE; y++) {
      for (let x = 0; x < CHUNK_SIDE; x++) {
        if (covered.has(y * CHUNK_SIDE + x)) {
          continue;
        }
        // マスの中の補間が読む、まわりの 1 マスも同じ側にある
        for (const [dx, dy] of [-1, 0, 1].flatMap((dy) => [-1, 0, 1].map((dx) => [dx, dy]))) {
          expect(at(x + (dx ?? 0), y + (dy ?? 0)) > SHORE_LEVEL, `${x},${y}`).toBe(water(x, y));
        }
      }
    }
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

  test("幅 1 マスの川は、およそ 1 マスの幅で、斜めでも途切れない", () => {
    const straight = field(shoreAt(0, 0, (_, y) => y === 20));
    // 川の真ん中から岸までの長さ（マス）
    const half = (straight(9, 20) - SHORE_LEVEL) / (straight(9, 20) - straight(9, 21));
    expect(half).toBeGreaterThan(0.4);
    expect(half).toBeLessThan(0.7);
    const slant = field(shoreAt(0, 0, (x, y) => x === y));
    const between = (slant(20, 20) + slant(21, 21) + slant(20, 21) + slant(21, 20)) / 4;
    expect(between).toBeGreaterThan(SHORE_LEVEL);
  });

  test("隣り合うチャンクの境目で、濃さが食い違わない", () => {
    const water = (x: number, y: number) => (x - 64) ** 2 + (y - 60) ** 2 < 200;
    const left = field(shoreAt(0, 0, water));
    const right = field(shoreAt(1, 0, water));
    for (let y = -1; y <= CHUNK_SIDE; y++) {
      expect(left(CHUNK_SIDE, y)).toBe(right(0, y));
      expect(left(CHUNK_SIDE - 1, y)).toBe(right(-1, y));
    }
    const below = field(shoreAt(0, 1, water));
    const corner = field(shoreAt(1, 1, water));
    for (let x = -1; x <= CHUNK_SIDE; x++) {
      expect(left(x, CHUNK_SIDE)).toBe(below(x, 0));
      expect(left(x, CHUNK_SIDE - 1)).toBe(below(x, -1));
    }
    expect(left(CHUNK_SIDE, CHUNK_SIDE)).toBe(corner(0, 0));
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
