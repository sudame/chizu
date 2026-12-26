import { describe, expect, it } from "vitest";
import { DETAIL_HEADER, linkBounds, parseInspectDetail } from "./inspect-detail.ts";

// 範囲、人の数、子ども、大人、高齢者、職なし、居場所 6 つ、客、幸福度と 6 つの点、通勤の秒、世帯、線の数（削る前、後）、上限 2 つ
const HEADER = [
  10, 20, 14, 24, 3, 1, 2, 0, 1, 1, 1, 0, 0, 1, 0, 0, 72, 90, 100, 40, 60, 20, 80, 1500, 2, 5, 2,
  160, 24,
];
const HOUSEHOLDS = [2, 1, 80, 0, 70, 1, 1, 30];
const LINKS = [30.5, 40, 3, 1, 1, -5, 22, 2, 2, 1];
const HOME_DETAIL = [...HEADER, ...HOUSEHOLDS, ...LINKS];

describe("parseInspectDetail", () => {
  it("世帯ごとの住民と、つながる建物を読む", () => {
    expect(HEADER).toHaveLength(DETAIL_HEADER);
    const d = parseInspectDetail(HOME_DETAIL);
    expect(d).toMatchObject({
      area: { minX: 10, minY: 20, maxX: 14, maxY: 24 },
      people: 3,
      stages: { child: 1, adult: 2, elder: 0 },
      jobless: 1,
      places: { home: 1, work: 1, shop: 0, walking: 0, driving: 1, riding: 0 },
      happiness: { total: 72, commute: 90, public: 80 },
      commuteSeconds: 1500,
      linkTotal: 5,
    });
    expect(d?.households).toEqual([
      [
        { stage: "adult", happiness: 80 },
        { stage: "child", happiness: 70 },
      ],
      [{ stage: "adult", happiness: 30 }],
    ]);
    expect(d?.links).toEqual([
      { x: 30.5, y: 40, zone: 3, role: "commute", count: 1 },
      { x: -5, y: 22, zone: 2, role: "shopping", count: 1 },
    ]);
  });

  it("空か、途中で切れた並びは読まない", () => {
    expect(parseInspectDetail([])).toBeNull();
    expect(parseInspectDetail(HOME_DETAIL.slice(0, -1))).toBeNull();
  });

  it("押したものと行き先のすべてを囲む", () => {
    const d = parseInspectDetail(HOME_DETAIL);
    expect(d && linkBounds(d)).toEqual({ minX: -5, minY: 20, maxX: 30.5, maxY: 40 });
  });
});
