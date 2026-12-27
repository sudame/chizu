import { describe, expect, it } from "vitest";
import { badgeAt, breakCenters, parseRailBreaks } from "./rail-breaks.ts";

describe("線路の途切れた所の印", () => {
  it("数の並びを読み、印の真ん中を出す", () => {
    const breaks = parseRailBreaks([1, 2, 1, 10], [5, 6]);
    expect(breaks).toEqual({
      gaps: [{ from: { x: 1, y: 2 }, to: { x: 1, y: 10 } }],
      turns: [{ x: 5, y: 6 }],
    });
    expect(breaks && breakCenters(breaks)).toEqual([
      { x: 1.5, y: 6.5 },
      { x: 5.5, y: 6.5 },
    ]);
    expect(parseRailBreaks()).toBeNull();
  });
  it("長い切れ目では線の真ん中に、短い切れ目では線の横に絵を置く", () => {
    expect(badgeAt({ x: 0, y: 0 }, { x: 100, y: 0 })).toEqual({ x: 50, y: 0 });
    expect(badgeAt({ x: 0, y: 0 }, { x: 0, y: 20 })).toEqual({ x: 34, y: 10 });
    expect(badgeAt({ x: 20, y: 0 }, { x: 0, y: 0 })).toEqual({ x: 10, y: -34 });
  });
});
