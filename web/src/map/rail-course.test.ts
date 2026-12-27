import { describe, expect, test } from "vitest";
import { coursePieces, nodeCuts, pieceOffsets } from "./rail-course.ts";

// 東へ進んで (10, 0) で、まっすぐ (20, 0) と、北東の (16, -6) に分かれる分岐
const branch = [
  { a: { x: 0, y: 0 }, b: { x: 10, y: 0 }, cutA: 0, cutB: 3 },
  { a: { x: 10, y: 0 }, b: { x: 20, y: 0 }, cutA: 3, cutB: 0 },
  { a: { x: 16, y: -6 }, b: { x: 10, y: 0 }, cutA: 0, cutB: 3 },
];

describe("線路の片", () => {
  test("分岐は、根元から先の 2 本へのつなぎを作り、先どうしはつながない", () => {
    const pieces = coursePieces(branch, nodeCuts(branch));
    const joins = pieces.filter((p) => p.tracks.length === 2);
    expect(joins.map((p) => p.tracks.map((t) => t.track))).toEqual([
      [0, 1],
      [0, 2],
    ]);
    expect(pieces.length).toBe(5);
  });

  test("つなぎの両端は、まっすぐな部分の端と同じ点と向きになる", () => {
    const pieces = coursePieces(branch, nodeCuts(branch));
    const join = pieces.find((p) => p.tracks[1]?.track === 2);
    const [first, last] = [join?.points[0], join?.points.at(-1)];
    expect([first?.x, first?.y]).toEqual([7.5, 0.5]);
    expect([first?.nx, first?.ny]).toEqual([-0, 1].map((v) => expect.closeTo(v, 9)));
    const k = Math.SQRT1_2;
    expect(last?.x).toBeCloseTo(10.5 + 3 * k, 9);
    expect(last?.y).toBeCloseTo(0.5 - 3 * k, 9);
    // 北東へ進むときの右は南東
    expect(last?.nx).toBeCloseTo(k, 9);
    expect(last?.ny).toBeCloseTo(k, 9);
  });

  test("路線が通らない分岐の先へは、つなぎを作らない", () => {
    const pieces = coursePieces(branch.slice(0, 2), nodeCuts(branch));
    expect(pieces.length).toBe(3);
  });

  test("つなぎの相手がない端は、ノードの中心まで描く", () => {
    const pieces = coursePieces(branch.slice(0, 1), nodeCuts(branch));
    expect(pieces.map((p) => p.length)).toEqual([10]);
  });

  test("横へのずれは、線路の向きが逆ならつなぎの上で符号が変わる", () => {
    const pieces = coursePieces(branch, nodeCuts(branch));
    const join = pieces.find((p) => p.tracks[1]?.track === 2);
    if (join === undefined) {
      throw new Error("つなぎがない");
    }
    expect(pieceOffsets(join, () => 0.2)).toEqual([0.2, -0.2]);
  });
});
