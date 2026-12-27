import { describe, expect, it } from "vitest";
import { burntSites, fireNotices, isFires, newlyEnded, parseFires } from "./fires.ts";
import { noticeLook } from "./notice-look.ts";

describe("街の火事", () => {
  it("燃えている建物と終わった火事を分けて読む", () => {
    const values = [1, 10.5, 12, 300, 80, 900, 30, 40, 0, 600, 50, 60, 1];
    expect(isFires(values)).toBe(true);
    const fires = parseFires(values);
    expect(fires).toEqual({
      burning: [{ x: 10.5, y: 12, ticksLeft: 300, cover: 80 }],
      ended: [
        { tick: 900, x: 30, y: 40, saved: false },
        { tick: 600, x: 50, y: 60, saved: true },
      ],
    });
    expect(burntSites(fires)).toEqual([{ x: 30, y: 40 }]);
  });

  it("焼け落ちた建物があるときだけ知らせる", () => {
    expect(fireNotices(parseFires([1, 10, 12, 300, 80, 600, 50, 60, 1]))).toEqual([]);
    const [notice] = fireNotices(parseFires([0, 900, 30, 40, 0, 600, 50, 60, 1]));
    expect(notice?.details[0]).toBe("この 1 日に 1 棟が焼け落ち、1 棟を消し止めた");
    expect(notice?.jump?.targets).toEqual([{ x: 30, y: 40 }]);
    expect(notice && noticeLook(notice).tools).toEqual(["service-FireHouse"]);
  });
});

describe("前に見たときのあとに終わった火事", () => {
  const fire = { x: 10.5, y: 12, ticksLeft: 5, cover: 80 };
  const old = { tick: 100, x: 60, y: 60, saved: true };
  const before = { burning: [fire], ended: [old] };

  it("炎を出していた建物の真ん中で、終わり方を返す", () => {
    for (const saved of [true, false]) {
      const now = { burning: [], ended: [{ tick: 900, x: 11, y: 14, saved }, old] };
      expect(newlyEnded(before, now)).toEqual([{ at: { x: 10.5, y: 12 }, saved }]);
    }
  });

  it("1 日前の火事が消えるのと同時に終わっても、見落とさない", () => {
    const now = { burning: [], ended: [{ tick: 900, x: 11, y: 14, saved: true }] };
    expect(newlyEnded(before, now)).toHaveLength(1);
  });

  it("燃え続けている建物と、取り壊した建物では、何も返さない", () => {
    expect(newlyEnded(before, before)).toEqual([]);
    expect(newlyEnded(before, { ...before, burning: [] })).toEqual([]);
  });
});
