import { expect, test } from "vitest";
import { nearestTarget, signalJunctions, targetReach } from "./targets.ts";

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
