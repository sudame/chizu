import { expect, test } from "vitest";
import { SEGMENT_STRIDE } from "../protocol/messages.ts";
import { nearestTarget, segmentAt, signalJunctions, targetReach } from "./targets.ts";

const NODES = [
  [10, 10, 3, 0, 0],
  [20, 10, 4, 0, 0],
  [30, 10, 2, 0, 0],
].flat();
// (20, 10) の信号の 2 つの腕
const LIGHTS = [
  [20, 10, 1, 0, 1],
  [20, 10, -1, 0, 1],
].flat();

test("道路が 3 本以上集まる交差点を、信号の有無とともに挙げる", () => {
  const box = (x: number, y: number) => ({ min: { x, y }, max: { x, y } });
  expect(signalJunctions(NODES, LIGHTS)).toEqual([
    { ...box(10, 10), lit: false },
    { ...box(20, 10), lit: true },
  ]);
});

test("押した位置に近い候補を選び、離れすぎたものは選ばない", () => {
  const box = (x: number, y: number) => ({ min: { x, y }, max: { x, y } });
  const targets = [box(10, 10), box(16, 10)];
  expect(nearestTarget(targets, { x: 12.5, y: 10.5 }, 3)).toBe(targets[0]);
  expect(nearestTarget(targets, { x: 14.5, y: 10.5 }, 3)).toBe(targets[1]);
  expect(nearestTarget(targets, { x: 10.5, y: 20 }, 3)).toBeNull();
  // 範囲の中を押せば、いくら寄っていても選ぶ
  expect(nearestTarget(targets, { x: 10.9, y: 10.1 }, 0)).toBe(targets[0]);
});

test("引いて見るほど、指ではさらに、離れた所からでも選ぶ", () => {
  expect(targetReach(4, false)).toBe(3);
  expect(targetReach(4, true)).toBe(6);
  expect(targetReach(48, false)).toBe(0.25);
});

test("押した位置に近い区間を選び、高速道路を押したら何も選ばない", () => {
  const segments = [
    [10, 10, 30, 10, 1, 0],
    [30, 10, 30, 30, 2, 0],
    [10, 12, 30, 12, 4, 0],
  ].flat();
  expect(segmentAt(segments, { x: 20.5, y: 11.2 }, 2)).toEqual({
    from: { x: 10, y: 10 },
    to: { x: 30, y: 10 },
    near: { x: 20, y: 10 },
    kind: 1,
  });
  expect(segmentAt(segments, { x: 20.5, y: 12.5 }, 2)).toBeNull();
  expect(segmentAt(segments, { x: 30.5, y: 20 }, 0)).toEqual({
    from: { x: 30, y: 10 },
    to: { x: 30, y: 30 },
    near: { x: 30, y: 20 },
    kind: 2,
  });
  expect(segmentAt(segments, { x: 20, y: 25 }, 2)).toBeNull();
});

test("右上がりの斜めの道路でも、選んだマスは道路の上にある", () => {
  const segments = new Array(SEGMENT_STRIDE).fill(0);
  segments.splice(0, 4, 0, 5, 5, 0);
  for (let x = 0; x < 5; x += 0.25) {
    const near = segmentAt(segments, { x: x + 0.5, y: 5.5 - x }, 1)?.near;
    expect((near?.x ?? 0) + (near?.y ?? 0)).toBe(5);
  }
});
