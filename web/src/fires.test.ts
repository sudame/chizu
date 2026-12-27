import { describe, expect, it } from "vitest";
import { fireNotices, isFires, parseFires } from "./fires.ts";
import { noticeLook } from "./notice-look.ts";

describe("街の火事", () => {
  it("燃えている建物と焼け跡を分けて読む", () => {
    const values = [1, 2, 10.5, 12, 30, 40, 50, 60];
    expect(isFires(values)).toBe(true);
    expect(parseFires(values)).toEqual({
      burning: [{ x: 10.5, y: 12 }],
      saved: 2,
      burnt: [
        { x: 30, y: 40 },
        { x: 50, y: 60 },
      ],
    });
  });

  it("焼け落ちた建物があるときだけ知らせる", () => {
    expect(fireNotices(parseFires([1, 2, 10, 12]))).toEqual([]);
    const [notice] = fireNotices(parseFires([0, 2, 30, 40]));
    expect(notice?.details[0]).toBe("この 1 日に 1 棟が焼け落ち、2 棟を消し止めた");
    expect(notice?.jump?.targets).toEqual([{ x: 30, y: 40 }]);
    expect(notice && noticeLook(notice).tools).toEqual(["service-FireHouse"]);
  });
});
