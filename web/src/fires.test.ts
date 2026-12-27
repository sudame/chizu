import { describe, expect, it } from "vitest";
import { endedFires, fireNotices, isFires, parseFires } from "./fires.ts";
import { noticeLook } from "./notice-look.ts";

describe("街の火事", () => {
  it("燃えている建物と焼け跡を分けて読む", () => {
    const values = [1, 2, 10.5, 12, 300, 80, 30, 40, 50, 60];
    expect(isFires(values)).toBe(true);
    expect(parseFires(values)).toEqual({
      burning: [{ x: 10.5, y: 12, ticksLeft: 300, cover: 80 }],
      saved: 2,
      burnt: [
        { x: 30, y: 40 },
        { x: 50, y: 60 },
      ],
    });
  });

  it("焼け落ちた建物があるときだけ知らせる", () => {
    expect(fireNotices(parseFires([1, 2, 10, 12, 300, 80]))).toEqual([]);
    const [notice] = fireNotices(parseFires([0, 2, 30, 40]));
    expect(notice?.details[0]).toBe("この 1 日に 1 棟が焼け落ち、2 棟を消し止めた");
    expect(notice?.jump?.targets).toEqual([{ x: 30, y: 40 }]);
    expect(notice && noticeLook(notice).tools).toEqual(["service-FireHouse"]);
  });
});

describe("火事の終わり方", () => {
  const fire = { x: 10.5, y: 12, ticksLeft: 5, cover: 80 };
  const before = { burning: [fire], saved: 1, burnt: [{ x: 60, y: 60 }] };

  it("新しい焼け跡がそばにあれば、焼け落ちた", () => {
    const now = { burning: [], saved: 2, burnt: [{ x: 11, y: 14 }, ...before.burnt] };
    expect(endedFires(before, now)).toEqual([{ at: fire, saved: false }]);
  });

  it("消し止めた数が増えていれば、消し止めた", () => {
    expect(endedFires(before, { ...before, burning: [], saved: 2 })).toEqual([
      { at: fire, saved: true },
    ]);
  });

  it("燃え続けている建物と、取り壊した建物では、何も返さない", () => {
    expect(endedFires(before, { ...before, burning: [{ ...fire, ticksLeft: 1 }] })).toEqual([]);
    expect(endedFires(before, { ...before, burning: [] })).toEqual([]);
  });
});
