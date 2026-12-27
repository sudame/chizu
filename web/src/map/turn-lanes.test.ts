import { describe, expect, test } from "vitest";
import { carriagewayHalfWidth } from "./lanes.ts";
import { hex } from "./palette.ts";
import { Geometry, roadMarkingGeometry, roadMeshes, VERTEX_FLOATS } from "./roads.ts";
import {
  builtTurnLanes,
  parseTurnLanes,
  pickTurnLane,
  shiftedCenter,
  squeezedWidth,
  turnLaneAt,
  turnLaneCommand,
  turnLaneMark,
} from "./turn-lanes.ts";

// (10, 10) の交差点の、西の腕（右折レーンあり）と、北東の腕（作れる）
const ARMS = parseTurnLanes([10, 10, -1, 0, 1, 0.6, 4.1, 10, 10, 1, -1, 0, 0.9, 4.4]);

describe("右折レーンの形", () => {
  test("車道の幅は変えず、車線を 1 本増やす", () => {
    for (const [kind, lanes] of [
      [1, 1],
      [2, 2],
      [3, 3],
    ] as const) {
      expect(squeezedWidth(kind) * (2 * lanes + 1)).toBeCloseTo(2 * carriagewayHalfWidth(kind));
      // 中央線は、対向の車線がちょうど収まる所まで寄る
      expect(shiftedCenter(kind) + carriagewayHalfWidth(kind)).toBeCloseTo(
        squeezedWidth(kind) * lanes,
      );
    }
  });

  test("右折レーンのある腕の手前だけ、線と矢印を引く", () => {
    // 小の道路の十字路。ふだんは線がない
    const segments = new Float64Array(
      [
        [0, 10, 10, 10, 1, 0],
        [10, 10, 20, 10, 1, 0],
        [10, 0, 10, 10, 1, 0],
      ].flat(),
    );
    const nodes = new Float64Array(
      [
        [10, 10, 3, 0, 0b111111111],
        [0, 10, 1, 0, 0],
      ].flat(),
    );
    const plain = roadMarkingGeometry(segments, nodes);
    expect(plain.vertexCount).toBe(0);
    const g = roadMarkingGeometry(segments, nodes, builtTurnLanes(ARMS));
    expect(g.vertexCount).toBeGreaterThan(0);
    const data = g.build();
    for (let v = 0; v < g.vertexCount; v++) {
      // 頂点の先頭 2 つは、基準のマスからの相対の位置である
      const x = (data[v * VERTEX_FLOATS] ?? 0) + g.origin.x;
      expect(x).toBeGreaterThanOrEqual(10.5 - 4.1 - 1e-5);
      expect(x).toBeLessThan(10.5);
    }
    expect(roadMeshes(segments, nodes, builtTurnLanes(ARMS)).lanes.vertexCount).toBeGreaterThan(
      roadMeshes(segments, nodes).lanes.vertexCount,
    );
  });
});

describe("右折レーンの腕を選ぶ", () => {
  test("交差点のマスと腕の向きで引く。長さ 1 に直した斜めの向きでも引ける", () => {
    const all = builtTurnLanes(ARMS.map((a) => ({ ...a, built: true })));
    const at = { x: 10, y: 10 };
    expect(turnLaneAt(all, at, -1, 0)).toBeDefined();
    expect(turnLaneAt(all, at, Math.SQRT1_2, -Math.SQRT1_2)?.dy).toBe(-1);
    expect(turnLaneAt(all, at, 1, 0)).toBeUndefined();
    // 作れるだけの腕は、描く表に入れない
    expect(builtTurnLanes(ARMS).size).toBe(1);
  });

  test("足す道具ならない腕、外す道具ならある腕のうち、帯に近いものを選ぶ", () => {
    // 西の腕の帯は (6.4, 10.3) から (9.9, 10.3) まで延びる
    const beside = { x: 7, y: 10.6 };
    expect(pickTurnLane(ARMS, beside, false, 1)).toBe(0);
    expect(pickTurnLane(ARMS, beside, true, 1)).toBeNull();
    expect(pickTurnLane(ARMS, { x: 13, y: 8 }, true, 1)).toBe(1);
    expect(pickTurnLane(ARMS, { x: 2, y: 10 }, false, 1)).toBeNull();
  });

  test("腕を指すコマンドを作る", () => {
    const [west] = ARMS;
    expect(west && turnLaneCommand(west, false)).toEqual({
      kind: "SetTurnLane",
      x: 10,
      y: 10,
      dx: -1,
      dy: 0,
      on: false,
    });
  });

  test("印は、入ってくる車の車線の側に付く", () => {
    const [west] = ARMS;
    const g = new Geometry({ x: 0, y: 0 });
    if (west !== undefined) {
      turnLaneMark(g, west, hex("#ff0000"), null);
    }
    const data = g.build();
    // 西の腕から入る車は東へ進むので、左側通行では北（y の小さい側）の車線を走る
    expect(data[1]).toBeLessThan(10.5);
  });
});
