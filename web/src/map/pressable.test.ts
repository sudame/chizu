import { describe, expect, it, test } from "vitest";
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
  const view = { zoom: 8, reach: 2, transit: false, onSite: false };

  it("寄せ幅の中でいちばん近いバス停を選ぶ", () => {
    expect(stopNear(stops, { x: 12.2, y: 10.5 }, view)).toBe(stops[1]);
    expect(stopNear(stops, { x: 10.5, y: 13 }, view)).toBeNull();
  });

  it("引いた地図でも、ふだんは離れたバス停を選ばず、主題図では丸の大きさまで選ぶ", () => {
    const far = { ...view, zoom: 1, reach: 20 };
    expect(stopNear(stops, { x: 10.5, y: 15 }, far)).toBeNull();
    expect(stopNear(stops, { x: 10.5, y: 15 }, { ...far, transit: true })).toBe(stops[0]);
  });

  it("ふだんは建物に譲り、主題図では丸を選ぶ", () => {
    const on = { ...view, onSite: true };
    expect(stopNear(stops, { x: 10.5, y: 11 }, on)).toBeNull();
    expect(stopNear(stops, { x: 10.5, y: 11 }, { ...on, transit: true })).toBe(stops[0]);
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
