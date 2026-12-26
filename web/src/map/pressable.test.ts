import { describe, expect, test } from "vitest";
import { BUILDING_STRIDE, FACILITY_STRIDE } from "../protocol/messages.ts";
import { pressableAt } from "./pressable.ts";
import { EMPTY_ROAD_INDEX, type RoadTileKind } from "./snap.ts";

const row = (stride: number, box: number[]) => [...box, ...Array(stride - box.length).fill(0)];
const city = {
  buildings: [...row(BUILDING_STRIDE, [0, 0, 1, 1]), ...row(BUILDING_STRIDE, [4, 0, 5, 2])],
  facilities: row(FACILITY_STRIDE, [-6, -6, -3, -3]),
  stations: [{ min: { x: 10, y: 10 }, max: { x: 13, y: 11 } }],
  roads: {
    ...EMPTY_ROAD_INDEX,
    tiles: new Map<string, RoadTileKind>([
      ["20,0", "road"],
      ["21,0", "highway"],
      ["5,2", "road"],
    ]),
  },
};

describe("pressableAt", () => {
  test("建物、施設、駅の、端のマスまで押せる", () => {
    expect(pressableAt({ x: 5, y: 2 }, city)).toEqual({ min: { x: 4, y: 0 }, max: { x: 5, y: 2 } });
    expect(pressableAt({ x: -3, y: -6 }, city)?.min).toEqual({ x: -6, y: -6 });
    expect(pressableAt({ x: 13, y: 11 }, city)?.min).toEqual({ x: 10, y: 10 });
  });

  test("道路は、高速道路も、指しているマスだけを返す", () => {
    for (const at of [
      { x: 20, y: 0 },
      { x: 21, y: 0 },
    ]) {
      expect(pressableAt(at, city)).toEqual({ min: at, max: at });
    }
  });

  test("すぐ外と何もない所は押せない", () => {
    for (const at of [
      { x: 2, y: 0 },
      { x: 6, y: 2 },
      { x: -2, y: -3 },
      { x: 14, y: 11 },
    ]) {
      expect(pressableAt(at, city)).toBeNull();
    }
  });
});
