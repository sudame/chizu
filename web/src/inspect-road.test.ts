import { describe, expect, it } from "vitest";
import {
  flowCommand,
  parseRoadDetail,
  peakHour,
  ROAD_HEADER,
  type RoadScope,
  roadCard,
} from "./inspect-road.ts";
import type { RoadView } from "./inspector.ts";

const VIEW: RoadView = {
  kind: "road",
  target: [4, 1, 0],
  name: "小さな道路",
  highway: false,
  congestion: 3,
};
const hours = (over: Record<number, number>) => Array.from({ length: 24 }, (_, h) => over[h] ?? 0);
const HEADER = [
  ...[0, 5, 10, 6, 0.5, 5.5, 9.5, 5.5, 7],
  ...hours({ 7: 60, 17: 30 }),
  ...hours({ 7: 900, 17: 600 }),
  ...[2, 1, 4, 0, 0, 0, 2, 2, 5, -20, 5, 40, 30],
  // 通りは区間の先まで続く。区間は a から b への一方通行で、逆向きと両方の向きを選べ、通りの端まではどちらにもできない
  ...[0.5, 5.5, 20.5, 5.5, 1, 6, 2, 4],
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
  const card = (data: number[], scope?: RoadScope, view = VIEW) => {
    const d = parseRoadDetail(data);
    if (d === null) {
      throw new Error("道路を読めない");
    }
    return roadCard(view, d, scope);
  };

  it("混む時間帯の棒に色を付け、いまの時間帯に印を付ける", () => {
    const html = card(DATA);
    expect(html.match(/class="hour /g)).toHaveLength(24);
    expect(html).toContain('class="hour bad now" title="7 時台：60 台、詰まる"');
    expect(html).toContain('class="hour mid" title="17 時台：30 台、混む"');
    expect(html).toContain("いちばん多いのは 7 時台の 60 台。混むのは 7 時台、17 時台");
    expect(html).toContain("<span>1 日に通る車</span><b>90</b> 台<small>7 時台が最多</small>");
    expect(html).toContain("<small>いま</small>渋滞");
  });

  it("行き先を区画ごとにまとめ、通らない手段は出さない", () => {
    const html = card(DATA);
    expect(html).toContain('aria-label="工場へ行く 4"');
    expect(html).toContain('aria-label="街の外へ行く 1"');
    expect(html).toContain("移動中の歩く人");
    expect(html).not.toContain("移動中のトラック");
  });

  /** 向きのボタンの、左からの向きと、押した形か、選べないか。 */
  const ways = (html: string) =>
    [...html.matchAll(/data-road-way="(\w+)"[^>]*aria-pressed="(\w+)"( disabled)?/g)].map((m) => [
      m[1],
      m[2] === "true" ? "now" : m[3] === undefined ? "open" : "closed",
    ]);

  it("向きのボタンを地図の左右の順に並べ、いまの向きと選べない向きを示す", () => {
    const html = card(DATA);
    expect(ways(html)).toEqual([
      ["back", "open"],
      ["both", "open"],
      ["along", "now"],
    ]);
    expect(html).toContain('title="西への一方通行"');
    // 右向きの矢印の絵を、道路の向きに回す
    expect(html.match(/rotate: -?\d+deg/g)?.slice(2)).toEqual([
      "rotate: 180deg",
      "rotate: 0deg",
      "rotate: 0deg",
    ]);
  });

  it("通りの端までを選ぶと、通りの向きを示す。区間ごとに違う通りは、どれも押した形にしない", () => {
    expect(ways(card(DATA, "street"))).toEqual([
      ["back", "closed"],
      ["both", "open"],
      ["along", "closed"],
    ]);
    // 薄い矢印があるときだけ、押せない理由を添える
    expect(card(DATA, "street")).toContain("選べない");
    expect(card(DATA)).not.toContain("選べない");
  });

  it("ボタンに短い言葉を添え、範囲、向きの順に並べる", () => {
    const texts = [...card(DATA).matchAll(/<small>([^<]+)<\/small><\/button>/g)].map((m) => m[1]);
    expect(texts).toEqual(["この区間だけ", "通りの端まで", "一方通行", "両方向", "一方通行"]);
  });

  it("通りの一部でない道路には範囲のボタンを出さず、高速道路には向きのボタンも出さない", () => {
    expect(card(DATA)).toContain('data-road-scope="street"');
    const alone = [...HEADER.slice(0, 70), 0.5, 5.5, 9.5, 5.5, 0, 3, 0, 3, ...PATHS, ...ENDS];
    expect(card(alone)).not.toContain("data-road-scope");
    expect(card(DATA, "segment", { ...VIEW, highway: true })).not.toContain("data-road-way");
  });

  it("車も人も通らない道路では、棒だけを出す", () => {
    const quiet = [
      ...HEADER.slice(0, 9),
      ...Array(48 + 6 + 3).fill(0),
      0,
      5,
      10,
      6,
      0.5,
      5.5,
      9.5,
      5.5,
      0,
      0,
      0,
      0,
    ];
    const html = card(quiet);
    expect(html).toContain("車は通っていない");
    expect(html).not.toContain("data-inspect-fit");
  });
});

describe("flowCommand", () => {
  it("選んだ向きを、範囲の端のマスから端のマスへのコマンドにする", () => {
    const flows = parseRoadDetail(DATA)?.flows;
    if (flows === undefined) {
      throw new Error("道路を読めない");
    }
    const [a, b] = [
      { fromX: 0, fromY: 5, toX: 9, toY: 5 },
      { fromX: 20, fromY: 5, toX: 0, toY: 5 },
    ];
    expect(flowCommand(flows.segment, "along")).toEqual({ kind: "SetOneWay", ...a, on: true });
    expect(flowCommand(flows.segment, "both")).toEqual({ kind: "SetOneWay", ...a, on: false });
    expect(flowCommand(flows.street, "back")).toEqual({ kind: "SetOneWay", ...b, on: true });
  });
});

describe("peakHour", () => {
  it("いちばん多い時間帯を返し、1 台も通らなければ null", () => {
    expect(peakHour(hours({ 7: 60, 17: 30 }))).toBe(7);
    expect(peakHour(hours({}))).toBeNull();
  });
});
