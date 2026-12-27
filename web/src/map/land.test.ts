import { describe, expect, test } from "vitest";
import { landBeside, landOffer } from "./land.ts";

/** x が 0 以下のチャンクを買ってあり、x が 3 以上は手元にない。 */
const owned = (cx: number) => (cx >= 3 ? null : cx <= 0);
const overview = { chunkPrice: 75_000, bought: 1, slots: 6, nextPopulation: 250 };

test("買った土地に辺で接する、まだ買っていない土地を挙げる", () => {
  const chunks = [-1, 0, 1, 2].flatMap((cx) =>
    [-1, 0, 1].map((cy) => ({ cx, cy, owned: cy === 0 && (cx === 0 || cx === 1) })),
  );
  expect(landBeside(chunks).map((c) => [c.cx, c.cy])).toEqual([
    [-1, 0],
    [0, -1],
    [0, 1],
    [1, -1],
    [1, 1],
    [2, 0],
  ]);
});

describe("landOffer", () => {
  test("買えるなら、値段と残りの数を出す", () => {
    expect(landOffer(owned, { cx: 1, cy: 0 }, overview, 75_000)).toEqual({
      state: "ok",
      text: "押すと買う：値段 75,000・買える土地の残り 5",
    });
  });

  test("買ってある、接していない、枠がない、お金が足りないを断る", () => {
    const text = (cx: number, o = overview, money = 500_000) => {
      const offer = landOffer(owned, { cx, cy: 0 }, o, money);
      return offer.text;
    };
    expect(text(0)).toBe("もう買ってある土地");
    expect(text(1, { ...overview, bought: 6 })).toContain("人口が 250 人に届くと増える");
    expect(text(1, overview, 74_999)).toContain("所持金が足りない");
    const far = landOffer((cx) => cx <= 0, { cx: 2, cy: 0 }, overview, 500_000);
    expect(far).toEqual({ state: "denied", text: "買えない：買った土地に接していない" });
  });

  test("隣が手元になければ、断らない", () => {
    expect(landOffer(owned, { cx: 3, cy: 0 }, overview, 500_000).state).toBe("ok");
  });
});
