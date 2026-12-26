import { describe, expect, test } from "vitest";
import { TILE_BUILDING, TILE_ROAD, TILE_ZONABLE, TILE_ZONE_SHIFT } from "../protocol/messages.ts";
import type { TileBox } from "./pressable.ts";
import { snapZoneToRoad, type TileByteAt } from "./zone-snap.ts";

const HOME = 5;
const SHOP = 2;
const box = (x0: number, y0: number, x1: number, y1: number): TileBox => ({
  min: { x: x0, y: y0 },
  max: { x: x1, y: y1 },
});

/** x = 0 を縦に通る道路と、その両側 6 マスの塗れるマス。over で一部を差し替える。 */
const street =
  (over: Record<string, number> = {}): TileByteAt =>
  ({ x, y }) =>
    over[`${x},${y}`] ?? (x === 0 ? TILE_ROAD : Math.abs(x) <= 6 ? TILE_ZONABLE : 0);

describe("区画を道路の際まで伸ばす", () => {
  test("道路から 1〜3 マス離して引いた長方形は、道路の際まで伸びる", () => {
    expect(snapZoneToRoad(box(2, 0, 5, 9), HOME, street(), 256)).toEqual(box(1, 0, 5, 9));
    expect(snapZoneToRoad(box(-6, 0, -4, 9), HOME, street(), 256)).toEqual(box(-6, 0, -1, 9));
  });

  test("離れすぎた長方形、道路に面した長方形、道路をまたぐ長方形は変えない", () => {
    for (const b of [box(5, 0, 6, 9), box(1, 0, 4, 9), box(-3, 0, 3, 9), box(20, 0, 25, 9)]) {
      expect(snapZoneToRoad(b, HOME, street(), 256)).toBe(b);
    }
  });

  test("両側に道路があれば、近いほうへ伸びる", () => {
    const two: TileByteAt = ({ x }) => (x === 0 || x === 10 ? TILE_ROAD : TILE_ZONABLE);
    expect(snapZoneToRoad(box(4, 0, 8, 5), HOME, two, 256)).toEqual(box(4, 0, 9, 5));
  });

  test("間に別の区画があれば塗り替えず、同じ区画に続いていれば伸ばさない", () => {
    const shop = TILE_ZONABLE | (SHOP << TILE_ZONE_SHIFT);
    const home = TILE_ZONABLE | (HOME << TILE_ZONE_SHIFT);
    const b = box(2, 0, 4, 1);
    expect(snapZoneToRoad(b, HOME, street({ "1,1": shop }), 256)).toBe(b);
    expect(snapZoneToRoad(b, HOME, street({ "1,0": home, "1,1": home }), 256)).toBe(b);
  });

  test("間を建物が塞いでいれば伸ばさず、塞いでいない列があれば伸ばす", () => {
    const b = box(2, 0, 4, 1);
    const wall = TILE_ZONABLE | TILE_BUILDING;
    expect(snapZoneToRoad(b, HOME, street({ "1,0": wall, "1,1": wall }), 256)).toBe(b);
    expect(snapZoneToRoad(b, HOME, street({ "1,0": wall }), 256)).toEqual(box(1, 0, 4, 1));
  });

  test("伸ばすと 1 辺の上限を超えるときは変えない", () => {
    const b = box(2, 0, 5, 3);
    expect(snapZoneToRoad(b, HOME, street(), 4)).toBe(b);
  });
});
