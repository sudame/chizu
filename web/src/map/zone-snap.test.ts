import { describe, expect, test } from "vitest";
import {
  SEGMENT_STRIDE,
  TILE_BUILDING,
  TILE_ZONABLE,
  TILE_ZONE_SHIFT,
} from "../protocol/messages.ts";
import type { TileBox } from "./pressable.ts";
import { buildRoadIndex, diagonalFront, isRoadTile, zoneDepthFrom } from "./snap.ts";
import { paintableRuns, snapZoneToRoad, type ZoneGround } from "./zone-snap.ts";

const HOME = 5;
const SHOP = 2;
const HOMES = TILE_ZONABLE | (HOME << TILE_ZONE_SHIFT);
const SHOPS = TILE_ZONABLE | (SHOP << TILE_ZONE_SHIFT);
const box = (x0: number, y0: number, x1: number, y1: number): TileBox => ({
  min: { x: x0, y: y0 },
  max: { x: x1, y: y1 },
});

type Road = [number, number, number, number, number];
const STREET: Road = [0, -40, 0, 40, 0];

/** 道路と、上に載っているもの。道路のほかはどこも空いた土地とする。 */
function ground(roads: Road[], over: [TileBox, number][] = []): ZoneGround {
  const rows = new Float64Array(roads.length * SEGMENT_STRIDE);
  roads.forEach((r, i) => {
    rows.set(r, i * SEGMENT_STRIDE);
  });
  const index = buildRoadIndex(rows, new Float64Array());
  return {
    byteAt: (t) =>
      isRoadTile(index, t)
        ? 0
        : (over.find(
            ([b]) => t.x >= b.min.x && t.x <= b.max.x && t.y >= b.min.y && t.y <= b.max.y,
          )?.[1] ?? TILE_ZONABLE),
    depthFrom: (road, toward) => zoneDepthFrom(index, road, toward),
    diagonalFront: (front) => diagonalFront(index, front),
  };
}
const snap = (b: TileBox, g: ZoneGround, maxSide = 256) => snapZoneToRoad(b, HOME, g, maxSide);

describe("区画を道路の際まで伸ばす", () => {
  test("道路から 1〜3 マス離して引いた長方形は、道路の際まで伸びる", () => {
    const g = ground([STREET]);
    expect(snap(box(2, 0, 5, 9), g)).toEqual(box(1, 0, 5, 9));
    expect(snap(box(-6, 0, -4, 9), g)).toEqual(box(-6, 0, -1, 9));
  });

  test("離れすぎた長方形、道路に面した長方形、道路をまたぐ長方形は変えない", () => {
    const g = ground([STREET]);
    for (const b of [box(5, 0, 6, 9), box(1, 0, 4, 9), box(-3, 0, 3, 9), box(20, 0, 25, 9)]) {
      expect(snap(b, g)).toBe(b);
    }
  });

  test("片側の道路からすべて塗れるときは、反対の道路へ伸ばさない", () => {
    const b = box(1, 0, 5, 9);
    expect(snap(b, ground([STREET, [7, -40, 7, 40, 0]]))).toBe(b);
  });

  test("街区の角では、塗れるマスが多く増える辺を伸ばす", () => {
    const g = ground([STREET, [-40, 0, 40, 0, 0]]);
    expect(snap(box(2, 3, 20, 6), g)).toEqual(box(2, 1, 20, 6));
    expect(snap(box(1, 2, 20, 5), g)).toEqual(box(1, 1, 20, 5));
  });

  test("同じ区画に横や背中で接していても、道路まで伸ばす", () => {
    const row = ground([[-40, 0, 40, 0, 0]], [[box(1, 1, 10, 6), HOMES]]);
    expect(snap(box(11, 2, 20, 5), row)).toEqual(box(11, 1, 20, 5));
    const back = ground(
      [
        [-40, 0, 40, 0, 0],
        [-40, 13, 40, 13, 0],
      ],
      [[box(0, 1, 9, 6), HOMES]],
    );
    expect(snap(box(0, 7, 9, 11), back)).toEqual(box(0, 7, 9, 12));
  });

  test("道路との間がすべて同じ区画なら、伸ばさなくても塗れる", () => {
    const b = box(2, 0, 4, 9);
    expect(snap(b, ground([STREET], [[box(1, 0, 1, 9), HOMES]]))).toBe(b);
    // 一部だけなら、残りの列のために伸ばす
    expect(snap(b, ground([STREET], [[box(1, 0, 1, 3), HOMES]]))).toEqual(box(1, 0, 4, 9));
  });

  test("間に別の区画があれば塗り替えない", () => {
    const b = box(2, 0, 4, 9);
    expect(snap(b, ground([STREET], [[box(1, 3, 1, 3), SHOPS]]))).toBe(b);
  });

  test("間を建物が塞いでいれば伸ばさず、塞いでいない列があれば伸ばす", () => {
    const b = box(2, 0, 4, 1);
    const built = HOMES | TILE_BUILDING;
    expect(snap(b, ground([STREET], [[box(1, 0, 1, 1), built]]))).toBe(b);
    expect(snap(b, ground([STREET], [[box(1, 0, 1, 0), built]]))).toEqual(box(1, 0, 4, 1));
  });

  test("高速道路と、行き止まりの先へは伸ばさない", () => {
    const highway: Road = [7, -40, 7, 40, 3];
    expect(snap(box(3, 0, 5, 9), ground([STREET, highway]))).toEqual(box(1, 0, 5, 9));
    const b = box(-1, 2, 1, 5);
    expect(snap(b, ground([[0, -40, 0, 0, 0]]))).toBe(b);
  });

  test("伸ばすと 1 辺の上限を超えるときは変えない", () => {
    const b = box(2, 0, 5, 3);
    expect(snap(b, ground([STREET]), 4)).toBe(b);
  });
});

describe("引きずった範囲のうち、塗れるマス", () => {
  const runs = (b: TileBox, g: ZoneGround) => paintableRuns(b, HOME, g);

  test("道路から 6 マスまでを、道路をよけて返す", () => {
    expect(runs(box(-9, 0, 9, 0), ground([STREET]))).toEqual([box(-6, 0, -1, 0), box(1, 0, 6, 0)]);
  });

  test("建物のマスと、その奥の、道路から切れたマスは返さない", () => {
    const built = ground([STREET], [[box(2, 0, 3, 0), HOMES | TILE_BUILDING]]);
    expect(runs(box(1, 0, 6, 1), built)).toEqual([box(1, 0, 1, 0), box(1, 1, 6, 1)]);
  });

  test("道路に届かない範囲では、何も返さない", () => {
    expect(runs(box(3, 0, 6, 2), ground([STREET]))).toEqual([]);
  });

  test("塗った区画の奥には続き、別の区画の奥には続かない", () => {
    const front = (byte: number) => ground([STREET], [[box(1, 0, 2, 0), byte]]);
    expect(runs(box(3, 0, 9, 0), front(HOMES))).toEqual([box(3, 0, 6, 0)]);
    expect(runs(box(3, 0, 9, 0), front(SHOPS))).toEqual([]);
  });

  test("斜めの道路沿いでは、間口を角にした 2 マス四方まで塗れる", () => {
    const g = ground([[0, 0, 30, 30, 0]]);
    // (10, 10) を通る道路の右側の 3 マス
    expect(runs(box(8, 8, 18, 12), g)).toContainEqual(box(11, 10, 13, 10));
    // 正方形の残りが範囲の外なら、間口の 1 マスだけ
    expect(runs(box(12, 11, 13, 11), g)).toEqual([box(12, 11, 12, 11)]);
  });
});
test("斜めの道路の両側では、中核の paint_zone と同じマスになる", () => {
  const g = ground([[35, 35, 60, 60, 0]]);
  // 同じ範囲を chizu-cli で塗ると 23 マスになる
  expect(paintableRuns(box(43, 43, 53, 47), HOME, g)).toEqual([
    box(44, 43, 46, 43),
    box(43, 44, 43, 44),
    box(45, 44, 47, 44),
    box(43, 45, 44, 45),
    box(46, 45, 48, 45),
    box(43, 46, 45, 46),
    box(47, 46, 49, 46),
    box(44, 47, 46, 47),
    box(48, 47, 49, 47),
  ]);
});
