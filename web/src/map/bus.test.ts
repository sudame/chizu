import { describe, expect, it } from "vitest";
import {
  adoptBusLines,
  type BusDraft,
  busPreview,
  busStopMesh,
  busTarget,
  EMPTY_BUS_DRAFT,
  parseBusNetwork,
  parseBusStats,
  parseChanges,
  pressBusStop,
} from "./bus.ts";
import { BUS_ID, lineColorIndex, lineName } from "./lines.ts";
import { transitMeshes } from "./transit.ts";

const STOPS = [
  [BUS_ID, 0, 8, 0, 1, 0],
  [BUS_ID + 1, 0, 40, 24, 0, 1],
];
const LINE = [BUS_ID, 3, 0, 2, 90, 180, 2, 2];
const NETWORK = [
  ...[2, 1],
  ...STOPS.flat(),
  ...LINE,
  ...[BUS_ID, 0, 8, 0, 36, 0],
  ...[BUS_ID + 1, 0, 40, 24, Number.NaN, Number.NaN],
  ...[8, 0, 40, 0, 40, 0, 40, 24],
];
const STATS = [
  ...[2, 1],
  ...[BUS_ID, 0, 4, 20, 9, 8, 1],
  ...[BUS_ID + 1, 0, 0, 7, 6, 5, 0],
  ...[BUS_ID, 3, 500, 27, 4, 1, 40, 2, 2, 5, 0, 60, 310, 12],
  ...[800, 100],
];

describe("届いた数の読み方", () => {
  it("バス停と路線を、鉄道の路線と同じ形に読む", () => {
    const net = parseBusNetwork(NETWORK);
    expect(net.stops.map((s) => s.at)).toEqual([
      { x: 8, y: 0 },
      { x: 40, y: 24 },
    ]);
    const [line] = net.lines;
    expect(line).toMatchObject({ generation: 3, trains: 2, allowed: 2, headway: 90 });
    expect(line?.stations).toEqual([
      { x: 8, y: 0 },
      { x: 40, y: 24 },
    ]);
    expect(line?.calls.map((c) => c.middle)).toEqual([{ x: 36, y: 0 }, null]);
    expect(line?.tracks[1]).toEqual({ a: { x: 40, y: 0 }, b: { x: 40, y: 24 } });
    expect(busStopMesh(net).vertexCount).toBeGreaterThan(0);
  });

  it("混み具合を、路線の通る道の順に読む", () => {
    const stats = parseBusStats(STATS);
    expect(stats.stops[0]).toMatchObject({ waiting: 4, leftBehind: true });
    expect(stats.lines[0]).toMatchObject({ running: 2, trackPermille: [800, 100] });
  });

  it("路線の運賃と収支を読む", () => {
    const [line] = parseBusStats(STATS).lines;
    const money = { fare: 5, ownFare: false, dayFares: 60, upkeep: 310, dayBoarded: 12 };
    expect(line).toMatchObject(money);
  });

  it("主題図では、バスだけの街でも円と線と丸を描く", () => {
    const net = parseBusNetwork(NETWORK);
    const buses = { stops: net.stops, stats: parseBusStats(STATS) };
    const { highLines, ...ground } = transitMeshes(net.lines, [], null, buses);
    for (const mesh of Object.values(ground)) {
      expect(mesh.vertexCount).toBeGreaterThan(0);
    }
    // 高架の路線の分は、高架を通る路線がなければ空である
    expect(highLines.vertexCount).toBe(0);
  });
});

describe("路線の名前と色", () => {
  it("はじめのバスの路線は、はじめの鉄道の路線と違う色で、名前でバスだと分かる", () => {
    expect(lineColorIndex(BUS_ID)).not.toBe(lineColorIndex(0));
    expect(lineName(BUS_ID)).toBe("桃のバス");
    expect(lineName(BUS_ID + 8)).toBe("桃のバス（2）");
  });
});

describe("道路を押して引く", () => {
  const [a, b, c] = [
    { x: 8, y: 0 },
    { x: 40, y: 24 },
    { x: 9, y: 9 },
  ];
  const net = parseBusNetwork(NETWORK);
  const press = (draft: BusDraft, at: { x: number; y: number }) => pressBusStop(draft, at);

  it("2 か所押すと路線ができ、続けて押すと延びる", () => {
    const first = press(EMPTY_BUS_DRAFT, a);
    expect(first.command).toBeNull();
    const second = press(first.draft, b);
    expect(second.command).toMatchObject({ kind: "CreateBusLine", fromX: 8, toY: 24 });
    // できた路線が届くまでは、押しても何も送らない
    expect(press(second.draft, c).command).toBeNull();
    const made = adoptBusLines(second.draft, net.lines, new Set());
    expect(busTarget(made, net.lines)?.index).toBe(BUS_ID);
    expect(press(made, c).command).toMatchObject({ kind: "ExtendBusLine", lineGeneration: 3 });
  });

  it("前からある路線を、できた路線と取り違えない", () => {
    const pending = press(press(EMPTY_BUS_DRAFT, a).draft, b).draft;
    expect(adoptBusLines(pending, net.lines, new Set([`${BUS_ID}.3`]))).toBe(pending);
  });

  it("環状になった路線と、消えた路線は手放す", () => {
    const draft: BusDraft = { ...EMPTY_BUS_DRAFT, extend: { index: BUS_ID, generation: 3 } };
    expect(adoptBusLines(draft, net.lines, new Set())).toBe(draft);
    const looped = net.lines.map((l) => ({ ...l, looped: true }));
    expect(adoptBusLines(draft, looped, new Set())).toBe(EMPTY_BUS_DRAFT);
    expect(adoptBusLines(draft, [], new Set())).toBe(EMPTY_BUS_DRAFT);
  });
});

describe("歩いて乗り換えられる所", () => {
  const net = parseBusNetwork(NETWORK);
  const other = { ...EMPTY_BUS_DRAFT, first: { x: 100, y: 100 } };
  const preview = (x: number, doors: { x: number; y: number }[][] = []) =>
    busPreview(net, other, { at: { x, y: 0 }, ok: true }, doors).vertexCount;

  it("届いた組を読み、主題図で点につなぐ", () => {
    const changes = parseChanges([8, 0, 20, 0]);
    expect(changes).toEqual([{ a: { x: 8, y: 0 }, b: { x: 20, y: 0 } }]);
    const draw = (list: typeof changes) =>
      transitMeshes(net.lines, [], null, { stops: net.stops, stats: null }, new Map(), list)
        .stations.vertexCount;
    expect(draw(changes)).toBeGreaterThan(draw([]));
  });

  it("置く前に、200m 以内の停留所と駅へだけ点を出す", () => {
    const alone = preview(-40);
    expect(preview(-10)).toBeGreaterThan(alone);
    expect(preview(-40, [[{ x: -40, y: 20 }]])).toBeGreaterThan(alone);
    expect(preview(-40, [[{ x: -40, y: 30 }]])).toBe(alone);
    // 出入口が 2 つある駅は、近いほうへだけ出す
    const near = { x: -40, y: 16 };
    expect(preview(-40, [[{ x: -40, y: 20 }, near]])).toBe(preview(-40, [[near]]));
  });

  it("延ばしている路線だけが停まる所には点を出さず、ほかの路線も停まる所には出す", () => {
    const extend = { index: BUS_ID, generation: 3 };
    const draw = (lines: typeof net.lines, x: number) =>
      busPreview({ ...net, lines }, { ...EMPTY_BUS_DRAFT, extend }, { at: { x, y: 0 }, ok: true })
        .vertexCount;
    expect(draw(net.lines, -10)).toBe(draw(net.lines, -40));
    const both = net.lines.flatMap((l) => [l, { ...l, index: BUS_ID + 1 }]);
    expect(draw(both, -10)).toBeGreaterThan(draw(both, -40));
  });
});
