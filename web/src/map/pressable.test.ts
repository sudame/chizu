import { describe, expect, test } from "vitest";
import { BUILDING_STRIDE, FACILITY_STRIDE, RAIL_TRACK_STRIDE } from "../protocol/messages.ts";
import { fingerTile, pressableAt, stopNear } from "./pressable.ts";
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

describe("stopNear", () => {
  const stops = [{ at: { x: 10, y: 10 } }, { at: { x: 13, y: 10 } }];
  const plain = { reach: 2, drawn: () => 0, site: null };
  const block = (x: number, y: number) => ({ min: { x, y }, max: { x: x + 3, y: y + 3 } });

  test("寄せ幅の中でいちばん近いバス停を選ぶ", () => {
    expect(stopNear(stops, { x: 12.2, y: 10.5 }, plain)).toBe(stops[1]);
    expect(stopNear(stops, { x: 10.5, y: 13 }, plain)).toBeNull();
    // 引いて見て寄せ幅が広がっても、遠いバス停は選ばない
    expect(stopNear(stops, { x: 10.5, y: 15 }, { ...plain, reach: 20 })).toBeNull();
  });

  test("主題図では、建物の上でも丸の中なら選び、丸の外では建物に譲る", () => {
    const site = block(9, 11);
    const on = (r: number) => ({ ...plain, drawn: () => r, site });
    expect(stopNear(stops, { x: 10.5, y: 13 }, on(2.8))).toBe(stops[0]);
    expect(stopNear(stops, { x: 10.5, y: 12 }, on(1.2))).toBeNull();
    expect(stopNear(stops, { x: 10.5, y: 11.2 }, on(0))).toBeNull();
  });

  test("指を寄せた先の建物とバス停では、近いほうを選ぶ", () => {
    const at = { x: 10.5, y: 12.4 };
    const view = { ...plain, reach: 3 };
    expect(stopNear(stops, at, { ...view, site: block(9, 13) })).toBeNull();
    expect(stopNear(stops, at, { ...view, site: block(9, 15) })).toBe(stops[0]);
  });
});

describe("fingerTile", () => {
  test("指の下にものがあれば、近くに別のものがあっても押したマスのままにする", () => {
    expect(fingerTile({ x: 5.9, y: 1.5 }, 4, city)).toEqual({ x: 5, y: 1 });
  });

  test("外したら、16px までのいちばん近いもののマスにする", () => {
    expect(fingerTile({ x: 20.5, y: 3.5 }, 4, city)).toEqual({ x: 20, y: 0 });
    expect(fingerTile({ x: 7.2, y: 1.5 }, 4, city)).toEqual({ x: 5, y: 1 });
    expect(fingerTile({ x: 20.5, y: 3.5 }, 8, city)).toEqual({ x: 20, y: 3 });
  });

  test("引いて見ても、6 マスより遠いものは選ばない", () => {
    expect(fingerTile({ x: 20.5, y: 8.5 }, 0.5, city)).toEqual({ x: 20, y: 8 });
  });

  test("線路は、渡したときだけ選ぶ", () => {
    const tracks = row(RAIL_TRACK_STRIDE, [40, 40, 44, 44]);
    expect(fingerTile({ x: 42.5, y: 44.5 }, 4, city, tracks)).toEqual({ x: 43, y: 43 });
    expect(fingerTile({ x: 42.5, y: 44.5 }, 4, city)).toEqual({ x: 42, y: 44 });
  });
});
