import { describe, expect, test } from "vitest";
import { type Lot, lotKey } from "./lots.ts";
import {
  filledSlots,
  PARKED_CAR_WORDS,
  ParkedCache,
  type ParkedCars,
  parkedCarId,
  parkedCars,
  parseIndoorParked,
  parseParked,
  slotsOf,
} from "./parked.ts";

type Strip = Lot["strips"][number];

// 建物 (10, 20) の西の列は、枠が南北に 4 つ並び、車は東から入る。もう 1 本は北の帯で、枠が東西に 2 つ並び、南から入る
const LOT: Lot = {
  surface: 6,
  indoor: 0,
  faces: [],
  strips: [
    { x0: 10, y0: 20, x1: 10.625, y1: 21.25, openX: 1, openY: 0, count: 4 },
    { x0: 11, y0: 22, x1: 11.625, y1: 22.625, openX: 0, openY: 1, count: 2 },
  ],
  lanes: [],
  houses: [],
};
const LOTS = new Map([[lotKey(10, 20), LOT]]);
const VIEW = { minX: 0, minY: 0, maxX: 40, maxY: 40 };
const only = (n: number) => new Map([[lotKey(10, 20), n]]);

/** 並べた車の、ワールド座標の位置と、向き（度）と、色を決める番号。 */
function carsOf(cars: ParkedCars) {
  const floats = new Float32Array(cars.words.buffer);
  return Array.from({ length: cars.count }, (_, i) => {
    const at = i * PARKED_CAR_WORDS;
    return {
      x: (floats[at] ?? 0) + cars.origin.x,
      y: (floats[at + 1] ?? 0) + cars.origin.y,
      degrees: ((cars.words[at + 2] ?? 0) * 360) / 65536,
      id: cars.words[at + 3],
    };
  });
}

describe("停めてある台数", () => {
  test("建物の左上のマスで引ける表に直す", () => {
    const m = parseParked(new Float64Array([10, 20, 3, 0, 30, 40, 1, 0]));
    expect(m.get("10,20")).toBe(3);
    expect(m.get("30,40")).toBe(1);
    expect(parseParked(new Float64Array([1, 2, 3])).size).toBe(0);
  });

  test("建物の中の台数は、1 台以上ある建物だけを引ける", () => {
    const m = parseIndoorParked(new Float64Array([10, 20, 9, 4, 30, 40, 1, 0]));
    expect(m.get("10,20")).toBe(4);
    expect(m.has("30,40")).toBe(false);
  });
});

describe("枠の埋め方", () => {
  test("枠は並びの順に先頭から詰める", () => {
    expect(filledSlots(LOT, 0)).toHaveLength(0);
    expect(filledSlots(LOT, 3).map((f) => f.index)).toEqual([0, 1, 2]);
    expect(filledSlots(LOT, 5).map((f) => f.index)).toEqual([0, 1, 2, 3, 4]);
  });

  test("平面の枠より多い台数は、建物の中にあるので枠の数でとどめる", () => {
    expect(filledSlots(LOT, 99)).toHaveLength(6);
  });

  test("枠の中心は、並びの長い辺に沿って等間隔に並び、車は入る側の反対へ鼻を向ける", () => {
    const slots = slotsOf(LOT.strips[0] as Strip);
    expect(slots.map((s) => s.cy)).toEqual([20.15625, 20.46875, 20.78125, 21.09375]);
    expect(slots.every((s) => s.alongX && s.cx === 10.3125)).toBe(true);
    expect(slots.every((s) => s.forward === -1)).toBe(true);
  });
});

describe("停まっている車の並び", () => {
  test("停めてある台数ぶんの車が、それぞれの枠の真ん中に並ぶ", () => {
    // 範囲の角が原点でなくても、ワールド座標は変わらない
    for (const rect of [VIEW, { ...VIEW, minX: 7, minY: 3 }]) {
      for (const n of [1, 3, 6]) {
        const all = carsOf(parkedCars(LOTS, only(n), rect));
        const slots = filledSlots(LOT, n);
        expect(all).toHaveLength(n);
        for (const [i, car] of all.entries()) {
          expect(car.x).toBeCloseTo(slots[i]?.slot.cx ?? Number.NaN, 5);
          expect(car.y).toBeCloseTo(slots[i]?.slot.cy ?? Number.NaN, 5);
        }
      }
    }
  });

  test("車は、入る側の反対（枠の奥）へ鼻を向ける", () => {
    const facing = (openX: number, openY: number) => {
      const strip = { x0: 10, y0: 20, x1: 11, y1: 21, openX, openY, count: 1 } as Strip;
      const lots = new Map([[lotKey(10, 20), { ...LOT, strips: [strip] }]]);
      return carsOf(parkedCars(lots, only(1), VIEW))[0]?.degrees;
    };
    // 0 度は東（x の正）、90 度は南（y の正）
    expect(facing(-1, 0)).toBe(0);
    expect(facing(0, -1)).toBe(90);
    expect(facing(1, 0)).toBe(180);
    expect(facing(0, 1)).toBe(270);
  });

  test("停めていない建物と、形のない建物には並べない", () => {
    const parked = new Map([
      [lotKey(10, 20), 0],
      [lotKey(50, 50), 4],
    ]);
    expect(parkedCars(LOTS, parked, VIEW).count).toBe(0);
  });

  test("見えている範囲の外の駐車場は並べない", () => {
    const far = { minX: 100, minY: 100, maxX: 120, maxY: 120 };
    expect(parkedCars(LOTS, only(4), far).count).toBe(0);
  });

  test("台数が増えても、すでに停まっている枠の車の色と位置は変わらない", () => {
    const a = carsOf(parkedCars(LOTS, only(3), VIEW));
    const b = carsOf(parkedCars(LOTS, only(5), VIEW));
    expect(b.slice(0, 3)).toEqual(a);
    expect(a.map((c) => c.id)).toEqual([0, 1, 2].map((i) => parkedCarId(10, 20, i)));
  });
});

describe("ParkedCache", () => {
  const fresh = () => {
    const c = new ParkedCache();
    c.setLots(LOTS);
    c.setParked(only(4));
    return c;
  };

  test("寄りの段より引いているあいだは作らない", () => {
    const c = fresh();
    expect(c.update(8, VIEW)).toBeNull();
    expect(c.builds).toBe(0);
    expect(c.update(16, VIEW)?.count).toBe(4);
  });

  test("何も変わらないあいだは作り直さず、台数が変わると作り直す", () => {
    const c = fresh();
    expect(c.update(16, VIEW)).not.toBeNull();
    expect(c.update(16, VIEW)).toBeNull();
    expect(c.builds).toBe(1);
    c.setParked(only(2));
    expect(c.update(16, VIEW)?.count).toBe(2);
    expect(c.builds).toBe(2);
  });

  test("lots にない鍵（平面の枠のない建物）の台数が変わっても、作り直さない", () => {
    const c = fresh();
    expect(c.update(16, VIEW)).not.toBeNull();
    c.setParked(
      new Map([
        [lotKey(10, 20), 4],
        [lotKey(30, 30), 5],
      ]),
    );
    expect(c.update(16, VIEW)).toBeNull();
    c.setParked(
      new Map([
        [lotKey(10, 20), 4],
        [lotKey(30, 30), 9],
      ]),
    );
    expect(c.update(16, VIEW)).toBeNull();
    c.setParked(only(4));
    expect(c.update(16, VIEW)).toBeNull();
    expect(c.builds).toBe(1);
  });

  test("作った範囲の外の台数だけが変わっても、作り直さない", () => {
    const lots = new Map([
      [lotKey(10, 20), LOT],
      [
        lotKey(200, 200),
        {
          ...LOT,
          strips: [{ x0: 200, y0: 200, x1: 200.6, y1: 201, openX: 1, openY: 0, count: 3 }],
        },
      ],
    ]);
    const c = new ParkedCache();
    c.setLots(lots);
    c.setParked(
      new Map([
        [lotKey(10, 20), 4],
        [lotKey(200, 200), 1],
      ]),
    );
    expect(c.update(16, VIEW)).not.toBeNull();
    c.setParked(
      new Map([
        [lotKey(10, 20), 4],
        [lotKey(200, 200), 3],
      ]),
    );
    expect(c.update(16, VIEW)).toBeNull();
    c.setParked(new Map([[lotKey(10, 20), 4]]));
    expect(c.update(16, VIEW)).toBeNull();
    c.setParked(new Map([[lotKey(10, 20), 3]]));
    expect(c.update(16, VIEW)?.count).toBe(3);
  });

  test("倍率だけが変わっても並べ直さず、駐車場の形が変わると並べ直す", () => {
    const c = fresh();
    expect(c.update(16, VIEW)?.count).toBe(4);
    expect(c.update(40, VIEW)).toBeNull();
    c.setLots(new Map());
    expect(c.update(40, VIEW)?.count).toBe(0);
  });

  test("画面が作った範囲を出たら作り直す", () => {
    const c = fresh();
    c.update(16, { minX: 0, minY: 0, maxX: 20, maxY: 20 });
    expect(c.update(16, { minX: 2, minY: 2, maxX: 18, maxY: 18 })).toBeNull();
    expect(c.update(16, { minX: 30, minY: 30, maxX: 40, maxY: 40 })).not.toBeNull();
  });
});
