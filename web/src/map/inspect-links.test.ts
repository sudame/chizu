import { describe, expect, it } from "vitest";
import type { InspectLink } from "../inspect-detail.ts";
import { bundleLinks, bundlePaths, chevrons, linkPath } from "./inspect-links.ts";

const link = (over: Partial<InspectLink>): InspectLink => ({
  x: 20,
  y: 10,
  zone: 3,
  role: "commute",
  count: 1,
  ...over,
});
const self = { x: 10, y: 10 };
const origin = { x: 8, y: 8 };

describe("bundleLinks", () => {
  it("家からは行き先へ、職場へは家から描く", () => {
    const start = (fromSelf: boolean) => bundleLinks([link({})], self, fromSelf, origin)[0]?.d;
    expect(start(true)).toBe(linkPath({ x: 2, y: 2 }, { x: 12, y: 2 }));
    expect(start(false)).toBe(linkPath({ x: 12, y: 2 }, { x: 2, y: 2 }));
  });

  it("見た目の同じ線を 1 つにまとめ、人数の多い線、通勤でない用、受け持ちを分ける", () => {
    const links = [
      link({}),
      link({ x: 30 }),
      link({ count: 12 }),
      link({ role: "errand" }),
      link({ role: "service", count: 80 }),
    ];
    const bundles = bundleLinks(links, self, true, origin);
    expect(bundles.map((b) => [b.width, b.dotted])).toEqual([
      [2.5, false],
      [6, false],
      [2.5, true],
      [1.5, false],
    ]);
  });
});

describe("bundlePaths", () => {
  it("行く道を来る道の上に置き、多いほど太くする", () => {
    const path = (coming: number, onward: number) => ({
      ax: 1,
      ay: 2,
      bx: 5,
      by: 2,
      coming,
      onward,
    });
    const bundles = bundlePaths([path(0, 12), path(1, 1), path(4, 0), path(0, 15)], { x: 1, y: 2 });
    expect(bundles.map((b) => b.onward)).toEqual([false, true, true]);
    expect(bundles[1]?.width).toBeLessThan(bundles[2]?.width ?? 0);
    expect(bundles[2]?.d).toBe("M0 0L4 0M0 0L4 0");
  });
});

describe("chevrons", () => {
  it("一方通行の道路にだけ、車の通る向きの山形を並べる", () => {
    const line = { ax: 0, ay: 0, bx: 0, by: 10 };
    expect(chevrons({ line, now: "both", can: [] })).toEqual([]);
    expect(chevrons({ line, now: null, can: [] })).toEqual([]);
    expect(chevrons({ line, now: "along", can: [] })).toEqual([
      { x: 0, y: 2.5, angle: 90 },
      { x: 0, y: 7.5, angle: 90 },
    ]);
    expect(chevrons({ line, now: "back", can: [] })[0]?.angle).toBe(270);
  });
});
