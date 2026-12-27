import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import type { PlatformRecord } from "./platform-crowd.ts";
import type { RailStation } from "./station.ts";
import { groupCrowd, sameCrowds, stationCrowds, TRAIN_CAPACITY } from "./station-crowd.ts";

const station = (x: number): RailStation => ({
  min: { x, y: 0 },
  max: { x: x + 9, y: 2 },
  toward: { x: 0, y: 1 },
  doors: [],
});
const record = (x: number, front: boolean, waiting: number, missed = 0): PlatformRecord => ({
  x,
  y: 0,
  front,
  waiting,
  missed,
  alighted: 0,
});

describe("stationCrowds", () => {
  it("定員は chizu-core と同じ", () => {
    const core = readFileSync("../crates/chizu-core/src/rail/rider.rs", "utf8");
    const found = core.match(/pub const TRAIN_CAPACITY: usize = (\d+);/);
    expect(Number(found?.[1])).toBe(TRAIN_CAPACITY);
  });

  it("2 つのホームを足し、定員に占める割合を輪にする", () => {
    const got = stationCrowds(
      [station(0), station(20), station(40)],
      [record(0, true, 100), record(0, false, 100), record(20, true, 5)],
    );
    // 人の少ない駅と、いない駅には付けない
    expect([...got]).toEqual([["5,1.5", { fill: 12, level: 1, missed: 0 }]]);
  });

  it("乗り損ねた人がいれば、いちばん混んだ色にし、輪は 1 周で止める", () => {
    const got = stationCrowds(
      [station(0), station(20)],
      [record(0, true, 6, 6), record(20, true, 2000)],
    );
    expect(got.get("5,1.5")).toEqual({ fill: 1, level: 3, missed: 6 });
    expect(got.get("25,1.5")).toEqual({ fill: 24, level: 3, missed: 0 });
  });

  it("まとまりの記号は、いちばん混んだ駅の輪と、乗り損ねた人の合計にする", () => {
    const got = stationCrowds(
      [station(0), station(20)],
      [record(0, true, 100, 30), record(20, true, 200, 12)],
    );
    const members = [
      { x: 5, y: 1.5 },
      { x: 25, y: 1.5 },
    ];
    expect(groupCrowd(got, members)).toEqual({ fill: 12, level: 3, missed: 42 });
    expect(groupCrowd(got, [{ x: 99, y: 0 }])).toBeNull();
    expect(sameCrowds(got, new Map(got))).toBe(true);
    expect(sameCrowds(got, new Map())).toBe(false);
  });
});
