import { describe, expect, it } from "vitest";
import { demolishText, parseServiceSite } from "./service-site.ts";

describe("parseServiceSite", () => {
  it("置けないマスと消える建物を読む", () => {
    expect(parseServiceSite([5, 2, 1, 3, -4, 4, -4, 10, 11, 12, 13])).toEqual({
      displacedHouseholds: 5,
      blocked: [
        { x: 3, y: -4 },
        { x: 4, y: -4 },
      ],
      buildings: [{ min: { x: 10, y: 11 }, max: { x: 12, y: 13 } }],
    });
  });

  it("届いていないものと、個数の合わないものは読まない", () => {
    expect(parseServiceSite(undefined)).toBeNull();
    expect(parseServiceSite([])).toBeNull();
    expect(parseServiceSite([0, 1, 0, 3])).toBeNull();
  });
});

describe("demolishText", () => {
  const box = { min: { x: 0, y: 0 }, max: { x: 1, y: 1 } };

  it("消える棟の数と、家をなくす世帯の数を出す", () => {
    expect(demolishText({ displacedHouseholds: 0, blocked: [], buildings: [] })).toBe("");
    expect(demolishText({ displacedHouseholds: 0, blocked: [], buildings: [box] })).toBe(
      "消える：建物 1 棟",
    );
    expect(demolishText({ displacedHouseholds: 1200, blocked: [], buildings: [box, box] })).toBe(
      "消える：建物 2 棟・家をなくす世帯 1,200",
    );
  });
});
