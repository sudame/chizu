import { describe, expect, test } from "vitest";
import { railHeightMarks, rampReach, rampsFit } from "./rail-preview.ts";
import { Geometry, VERTEX_FLOATS } from "./roads.ts";

const from = { x: 0, y: 0 };

/** 頂点の x の並び。線の両端の点である。 */
function xs(ramps: [number, number], high: boolean, to = { x: 20, y: 0 }): number[] {
  const g = new Geometry(from);
  railHeightMarks(g, from, to, ramps, high);
  const data = g.build();
  return Array.from({ length: g.vertexCount }, (_, k) => data[k * VERTEX_FLOATS] ?? 0);
}

describe("線路を引く前の高さの印", () => {
  test("地上の線路には印がない", () => {
    expect(xs([0, 0], false)).toEqual([]);
  });

  test("高架は、坂を除いた所の両脇に線を引く", () => {
    const marks = xs([0, 0], true);
    expect([Math.min(...marks), Math.max(...marks)]).toEqual([0.5, 20.5]);
  });

  test("坂には、上る向きの山形を 1 マスごとに置く", () => {
    // 山形 1 つは、線 2 本（頂点 12 個）である。地上の線路が高架へ上がる坂は、終点へ向かって上る
    const marks = xs([0, 9], false);
    expect(marks).toHaveLength(9 * 12);
    expect(Math.min(...marks)).toBeGreaterThan(11);
  });

  test("坂が収まらなければ、要る長さまで延ばした終点を返す", () => {
    const short = { x: 5, y: 0 };
    expect(rampsFit(from, short, [9, 0])).toBe(false);
    expect(rampReach(from, short, [9, 0])).toEqual({ x: 9, y: 0 });
    expect(rampReach(from, { x: -5, y: 5 }, [7, 7])).toEqual({ x: -14, y: 14 });
    expect(rampReach(from, { x: 12, y: 0 }, [9, 0])).toEqual({ x: 12, y: 0 });
    expect(xs([9, 0], true, short)).toEqual([]);
  });
});
