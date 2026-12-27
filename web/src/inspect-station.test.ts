import { describe, expect, it } from "vitest";
import {
  crowdPicture,
  FLOW_HEADER,
  parseStationDetail,
  STATION_HEADER,
  type StationDetail,
  stationCard,
  stopRows,
} from "./inspect-station.ts";
import type { StationView } from "./inspector.ts";

const AREA = [10, 20, 20, 23];
/** 家から 3 人、消えた建物から 1 人が来て乗り、2 人が乗り換え、駅とバス停で降りた。降りた人はいない。 */
const DATA = [
  ...AREA,
  ...[6, 2, 1, 3, 0, 0, 0, 0, 1, 1, 2, 2, 0, 0, 40, 40],
  ...[5, 6, 1, 5, 3],
  ...[30, 20, 39, 22, 0, 5],
  ...[25, 25, 25, 25, 1, 1],
  ...[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, ...AREA],
];
const parsed = () => parseStationDetail(DATA) as StationDetail;

const VIEW: StationView = {
  kind: "station",
  target: [3, 0, 0],
  waiting: 12,
  boarded: 5,
  alighted: 6,
  households: 40,
  carless: 0,
  workers: 9,
  missed: 5,
  missedDay: 70,
  lines: [0, 1],
  walkedIn: 0,
  walkSeconds: null,
  walkGapSeconds: null,
};
const nameOf = ({ x }: { x: number }) => (x === 10 ? "西<駅" : "東駅");

describe("parseStationDetail", () => {
  it("乗った人と降りた人の流れを読む", () => {
    const d = parsed();
    expect(d.board.changed).toBe(2);
    expect(d.board.people).toBe(6);
    expect(d.board.zones).toEqual([1, 3, 0, 0, 0, 0]);
    expect(d.board.places).toEqual([{ x: 5, y: 6, zone: 1, role: "travel", count: 3 }]);
    expect(d.board.stops.map((s) => [s.kind, s.count])).toEqual([
      ["station", 5],
      ["bus", 1],
    ]);
    expect(d.board.bounds).toEqual({ minX: 0, minY: 0, maxX: 40, maxY: 40 });
    expect(d.alight).toMatchObject({ people: 0, places: [], stops: [] });
  });

  it("空か、長さの合わない並びは読まない", () => {
    expect(parseStationDetail([])).toBeNull();
    expect(parseStationDetail(DATA.slice(0, STATION_HEADER + FLOW_HEADER))).toBeNull();
    expect(parseStationDetail([...DATA, 0])).toBeNull();
  });
});

describe("crowdPicture", () => {
  const cells = (waiting: number, missed: number) =>
    [...crowdPicture({ waiting, missed }).matchAll(/<i( class="(\w+)")?>/g)].map((m) => m[2] ?? "");

  it("人の形 1 つを 10 人とし、乗り損ねた人を先に並べる", () => {
    const got = cells(35, 12);
    expect(got).toHaveLength(40);
    expect(got.slice(0, 5)).toEqual(["missed", "missed", "waiting", "waiting", ""]);
  });

  it("列車 1 本の定員より多くても、はみ出さない", () => {
    expect(cells(900, 900).every((c) => c === "missed")).toBe(true);
    expect(cells(900, 900)).toHaveLength(40);
    expect(cells(0, 0).every((c) => c === "")).toBe(true);
  });
});

describe("stationCard", () => {
  it("どの数にも言葉と単位を添え、来た所と降りた駅を並べる", () => {
    const html = stationCard(VIEW, parsed(), "board", nameOf);
    expect(html).toContain("西&lt;駅");
    expect(html).toMatch(/いま待っている人<\/span><b>12<small> 人/);
    expect(html).toMatch(/列車に乗り損ねた人<\/span><b>5<small> 人/);
    expect(html).toMatch(/直近 24 時間に乗り損ねた人<\/span><b>70<small> 人/);
    expect(html.split("line-pill").length - 1).toBe(2);
    expect(html).toMatch(
      /どこから来たか.*家.*乗り換え.*今はない建物.*どの駅で降りたか.*東駅.*バス停/,
    );
  });

  it("使った人がいなければ、まだいないと出す", () => {
    const html = stationCard(VIEW, parsed(), "alight", nameOf);
    expect(html).toContain("まだいない");
    expect(html).not.toContain("data-inspect-fit");
    expect(html).toMatch(/data-station-side="alight" aria-pressed="true"/);
  });
});

describe("stopRows", () => {
  it("多い順に 4 つまで並べ、残りをまとめる", () => {
    const f = parsed().board;
    const stops = [9, 8, 7, 6, 5, 4].map((count, x) => ({
      min: { x: 100 + x, y: 0 },
      max: { x: 100 + x, y: 0 },
      kind: "station" as const,
      count,
    }));
    const rows = stopRows({ ...f, people: 39, stops }, ({ x }) => `駅${x}`);
    expect(rows.map((r) => [r.label, r.count])).toEqual([
      ["駅100", 9],
      ["駅101", 8],
      ["駅102", 7],
      ["駅103", 6],
      ["ほかの駅", 9],
    ]);
  });
});
