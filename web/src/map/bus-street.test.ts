import { expect, test } from "vitest";
import { parseBusNetwork } from "./bus.ts";
import { busStreetUses } from "./bus-street.ts";
import { BUS_STREET_CODE } from "./lanes.ts";
import { BUS_ID } from "./lines.ts";

// (5, 0) から (40, 0) を通り、(40, 10) まで曲がる路線
const { lines } = parseBusNetwork([
  ...[0, 1],
  ...[BUS_ID, 0, 0, 2, 90, 180, 2, 2],
  ...[BUS_ID, 0, 5, 0, 27, 0],
  ...[BUS_ID + 1, 0, 40, 10, Number.NaN, Number.NaN],
  ...[5, 0, 40, 0, 40, 0, 40, 10],
]);
const SEGMENTS = [
  [0, 0, 20, 0, 0, 0],
  [20, 0, 40, 0, BUS_STREET_CODE, 0],
  [40, 0, 40, 30, 0, 0],
  // 路線と端の 1 マスでだけ接する道と、平行な道
  [40, 0, 60, 0, 0, 0],
  [0, 4, 40, 4, 0, 0],
].flat();

test("バスの路線が通る区間のうち、長く待たされ、まだバス通りでないものを効くとする", () => {
  const uses = busStreetUses(SEGMENTS, [3, 3, 2, 3, 3], lines);
  expect(uses.map((u) => [u.from, u.lines, u.level, u.helps])).toEqual([
    [{ x: 0, y: 0 }, 1, 3, true],
    [{ x: 20, y: 0 }, 1, 3, false],
    [{ x: 40, y: 0 }, 1, 2, false],
  ]);
});

test("待ちの長さが届いていなければ、効くとしない", () => {
  expect(busStreetUses(SEGMENTS, [], lines).map((u) => u.helps)).toEqual([false, false, false]);
});
