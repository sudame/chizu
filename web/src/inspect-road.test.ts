import { describe, expect, it } from "vitest";
import { parseRoadDetail, peakHour, ROAD_HEADER, roadCard } from "./inspect-road.ts";
import type { RoadView } from "./inspector.ts";

const VIEW: RoadView = { kind: "road", target: [4, 1, 0], name: "小さな道路", congestion: 3 };
const hours = (over: Record<number, number>) => Array.from({ length: 24 }, (_, h) => over[h] ?? 0);
const HEADER = [
  ...[0, 5, 10, 6, 0.5, 5.5, 9.5, 5.5, 7],
  ...hours({ 7: 60, 17: 30 }),
  ...hours({ 7: 900, 17: 600 }),
  ...[2, 1, 4, 0, 0, 0, 2, 2, 5, -20, 5, 40, 30],
];
const PATHS = [9.5, 5.5, 20.5, 5.5, 0, 5, -20, 5.5, 0.5, 5.5, 3, 0];
const ENDS = [40, 30, 3, 5, 4, 15, 6, 0, 5, 1];
const DATA = [...HEADER, ...PATHS, ...ENDS];

describe("parseRoadDetail", () => {
  it("時間帯の数、道筋、行き先を読む", () => {
    expect(HEADER).toHaveLength(ROAD_HEADER);
    const d = parseRoadDetail(DATA);
    expect(d).toMatchObject({
      line: { ax: 0.5, ay: 5.5, bx: 9.5, by: 5.5 },
      hour: 7,
      movers: [2, 1, 4, 0, 0, 0],
      bounds: { minX: -20, minY: 5, maxX: 40, maxY: 30 },
    });
    expect(d?.cars[17]).toBe(30);
    expect(d?.busy[7]).toBe(900);
    expect(d?.paths).toEqual([
      { ax: 9.5, ay: 5.5, bx: 20.5, by: 5.5, coming: 0, onward: 5 },
      { ax: -20, ay: 5.5, bx: 0.5, by: 5.5, coming: 3, onward: 0 },
    ]);
    expect(d?.ends).toEqual([
      { x: 40, y: 30, zone: 3, role: "travel", count: 4 },
      { x: 15, y: 6, zone: 0, role: "travel", count: 1 },
    ]);
  });

  it("空か、長さが合わなければ null", () => {
    expect(parseRoadDetail([])).toBeNull();
    expect(parseRoadDetail(DATA.slice(0, -1))).toBeNull();
  });
});

describe("roadCard", () => {
  const card = (data: number[]) => {
    const d = parseRoadDetail(data);
    if (d === null) {
      throw new Error("道路を読めない");
    }
    return roadCard(VIEW, d);
  };

  it("混む時間帯の棒に色を付け、いまの時間帯に印を付ける", () => {
    const html = card(DATA);
    expect(html.match(/class="hour /g)).toHaveLength(24);
    expect(html).toContain('class="hour bad now" title="7 時台：60 台、詰まる"');
    expect(html).toContain('class="hour mid" title="17 時台：30 台、混む"');
    expect(html).toContain("いちばん多いのは 7 時台の 60 台。混むのは 7 時台、17 時台");
    expect(html).toContain('aria-label="直近 24 時間に通った車 90/24h"');
  });

  it("行き先を区画ごとにまとめ、通らない手段は出さない", () => {
    const html = card(DATA);
    expect(html).toContain('aria-label="工場へ行く 4"');
    expect(html).toContain('aria-label="街の外へ行く 1"');
    expect(html).toContain("移動中の歩く人");
    expect(html).not.toContain("移動中のトラック");
  });

  it("車も人も通らない道路では、棒だけを出す", () => {
    const quiet = [...HEADER.slice(0, 9), ...Array(48 + 6 + 3).fill(0), 0, 5, 10, 6];
    const html = card(quiet);
    expect(html).toContain("車は通っていない");
    expect(html).not.toContain("data-inspect-fit");
  });
});

describe("peakHour", () => {
  it("いちばん多い時間帯を返し、1 台も通らなければ null", () => {
    expect(peakHour(hours({ 7: 60, 17: 30 }))).toBe(7);
    expect(peakHour(hours({}))).toBeNull();
  });
});
