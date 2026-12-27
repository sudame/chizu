import { describe, expect, test } from "vitest";
import { railMeshes } from "./rail.ts";
import { Geometry, VERTEX_FLOATS } from "./roads.ts";
import { doorMarkAt, ROOF_LIT_COLOR, stationDoorMarks, stationFrame } from "./station.ts";

describe("駅の出入口", () => {
  const [min, max] = [
    { x: 3, y: 7 },
    { x: 12, y: 9 },
  ];

  test("印は、出入口の前の敷地の縁に置き、駅の中を指す", () => {
    expect(doorMarkAt(min, max, { x: 5, y: 10 })).toEqual({
      at: { x: 5.5, y: 10 },
      into: { x: -0, y: -1 },
    });
    expect(doorMarkAt(min, max, { x: 5, y: 6 }).at).toEqual({ x: 5.5, y: 7 });
    // 出入口のマスが敷地の角の外にずれていても、縁のマスの真ん中に置く
    expect(doorMarkAt(min, max, { x: 2, y: 10 }).at).toEqual({ x: 3.5, y: 10 });
    expect(doorMarkAt(min, max, { x: 13, y: 8 })).toEqual({
      at: { x: 13, y: 8.5 },
      into: { x: -1, y: -0 },
    });
  });

  test("両側に出入口がある駅だけ、線路をまたぐ跨線橋を描く", () => {
    // 線路の中心線（y = 8.5）をまたぐ、屋根の色の三角形があるか。先に描く影は数えない
    const crosses = (doors: { x: number; y: number }[]) => {
      const { stationOver: g } = railMeshes([], [{ min, max, toward: { x: 0, y: 1 }, doors }]);
      const data = g.build();
      const roof = Math.fround(ROOF_LIT_COLOR[0]);
      for (let i = 0; i < data.length; i += 3 * VERTEX_FLOATS) {
        const ys = [0, 1, 2].map((k) => (data[i + k * VERTEX_FLOATS + 1] ?? 0) + g.origin.y);
        if (data[i + 6] === roof && Math.min(...ys) < 8 && Math.max(...ys) > 9) {
          return true;
        }
      }
      return false;
    };
    const [front, back] = [
      { x: 5, y: 10 },
      { x: 5, y: 6 },
    ];
    expect(crosses([])).toBe(false);
    expect(crosses([front])).toBe(false);
    expect(crosses([front, back])).toBe(true);
    expect(crosses([back])).toBe(true);
  });

  test("置く前は、裏に道路がなくても、真向かいに薄い印を出す", () => {
    const words = (doors: { x: number; y: number }[]) => {
      const g = new Geometry({ x: 0, y: 0 });
      stationDoorMarks(g, min, max, doors);
      return [...g.build()];
    };
    const closed = words([{ x: 5, y: 10 }]);
    const open = words([
      { x: 5, y: 10 },
      { x: 5, y: 6 },
    ]);
    expect(closed).toHaveLength(open.length);
    // 位置は同じで、色だけが違う
    const spots = (w: number[]) => w.filter((_, i) => i % VERTEX_FLOATS < 2);
    expect(spots(closed)).toEqual(spots(open));
    expect(closed).not.toEqual(open);
  });
});

describe("駅の敷地の座標", () => {
  const south = { min: { x: 3, y: 7 }, max: { x: 12, y: 9 }, toward: { x: 0, y: 1 }, doors: [] };
  const north = { min: { x: 3, y: 7 }, max: { x: 12, y: 9 }, toward: { x: 0, y: -1 }, doors: [] };
  const east = { min: { x: 3, y: 7 }, max: { x: 5, y: 16 }, toward: { x: 1, y: 0 }, doors: [] };

  test("間口の長さは道路に沿う辺の長さである", () => {
    expect(stationFrame(south).frontage).toBe(10);
    expect(stationFrame(east).frontage).toBe(10);
  });

  test("道路の側へ進むと、敷地の道路に面した辺に着く", () => {
    // 敷地は y 7〜9 なので、南の道路に面した辺は y = 10、真ん中は y = 8.5
    expect(stationFrame(south).point(0, 1.5).y).toBe(10);
    expect(stationFrame(south).point(0, 0).y).toBe(8.5);
    expect(stationFrame(north).point(0, 1.5).y).toBe(7);
    expect(stationFrame(east).point(0, 1.5).x).toBe(6);
  });
});

describe("駅の絵の範囲", () => {
  test("向きと出入口の位置によらず、画面のピクセルでずらす影を除いて、ひさしの分しか敷地から出ない", () => {
    const min = { x: 3, y: 7 };
    const PORCH_OUT = 0.1;
    for (const [ux, uy] of [
      [0, 1],
      [0, -1],
      [1, 0],
      [-1, 0],
    ] as const) {
      const max = ux === 0 ? { x: 12, y: 9 } : { x: 5, y: 16 };
      // 出入口は、間口の `k` 番目のマスの前の道路にある
      const doorAt = (side: number, k: number) =>
        ux === 0
          ? { x: min.x + k, y: uy * side > 0 ? max.y + 1 : min.y - 1 }
          : { x: ux * side > 0 ? max.x + 1 : min.x - 1, y: min.y + k };
      for (const [front, back] of [
        [null, null],
        [0, null],
        [null, 9],
        [9, 9],
        [0, 9],
        [9, 0],
        [4, 5],
      ] as const) {
        const doors = [
          ...(front === null ? [] : [doorAt(1, front)]),
          ...(back === null ? [] : [doorAt(-1, back)]),
        ];
        const m = railMeshes([], [{ min, max, toward: { x: ux, y: uy }, doors }]);
        for (const g of [m.station, m.stationFine, m.stationOver]) {
          const data = g.build();
          const at = (offset: number) =>
            Array.from(data).filter((_, i) => i % VERTEX_FLOATS === offset);
          const xs = at(0).map((x) => x + g.origin.x);
          const ys = at(1).map((y) => y + g.origin.y);
          const e = PORCH_OUT + 1e-5;
          expect(Math.min(...xs)).toBeGreaterThanOrEqual(min.x - e);
          expect(Math.max(...xs)).toBeLessThanOrEqual(max.x + 1 + e);
          expect(Math.min(...ys)).toBeGreaterThanOrEqual(min.y - e);
          expect(Math.max(...ys)).toBeLessThanOrEqual(max.y + 1 + e);
        }
      }
    }
  });
});
