// 押した道路の、時間帯ごとの交通量と、いま通る人と車の手段、行き先、道筋。chizu-wasm の inspect_road の数を読み、欄の絵にする。

import { chip, head, icon, n, stat, zoneName } from "./inspect-card.ts";
import {
  type InspectLink,
  LINK_LENGTH,
  parseLinks,
  type Rect,
  zonesByCount,
} from "./inspect-detail.ts";
import type { RoadView } from "./inspector.ts";

/** 見出しの数の個数と、道筋の区間 1 つの数の個数。chizu-wasm の inspect_road::HEADER と PATH と同じ。 */
export const ROAD_HEADER = 70;
const PATH_LENGTH = 6;
const HOURS = 24;

/** 手段。chizu-core の RoadMover の番号の順。 */
const MOVERS = [
  ["walk", "歩く人"],
  ["rail", "駅へ行き来する人"],
  ["car", "車"],
  ["truck", "トラック"],
  ["van", "宅配の車"],
  ["bus", "路線バス"],
] as const;

/** 混み具合の割合（千分率）の、混む、詰まるとみなす境目。 */
const BUSY = 500;
const JAMMED = 800;

type Line = { ax: number; ay: number; bx: number; by: number };
/** 道筋の区間。`coming` は押した道路に着くまでに、`onward` は抜けてから通る数。 */
export type RoadPath = Line & { coming: number; onward: number };

export type RoadDetail = {
  area: Rect;
  line: Line;
  /** いまの時間帯。 */
  hour: number;
  /** 時間帯ごとの直近 24 時間の車の台数と、流せる台数に対する割合（千分率）。 */
  cars: number[];
  busy: number[];
  /** いま移動していて、この道路を通る主体の数。並びは MOVERS と同じ。 */
  movers: number[];
  paths: RoadPath[];
  /** 行き先。zone が 0 なら街の外。 */
  ends: InspectLink[];
  bounds: Rect;
};

/** 数の並びを読む。空か、長さが合わなければ null。 */
export function parseRoadDetail(data: ArrayLike<number>): RoadDetail | null {
  const at = (i: number) => data[i] ?? 0;
  const [paths, ends] = [at(63), at(64)];
  const endsAt = ROAD_HEADER + paths * PATH_LENGTH;
  if (data.length < ROAD_HEADER || data.length !== endsAt + ends * LINK_LENGTH) {
    return null;
  }
  const list = (from: number, count: number) =>
    Array.from({ length: count }, (_, i) => at(from + i));
  const line = (i: number): Line => ({ ax: at(i), ay: at(i + 1), bx: at(i + 2), by: at(i + 3) });
  const rect = (i: number): Rect => ({
    minX: at(i),
    minY: at(i + 1),
    maxX: at(i + 2),
    maxY: at(i + 3),
  });
  return {
    area: rect(0),
    line: line(4),
    hour: at(8),
    cars: list(9, HOURS),
    busy: list(33, HOURS),
    movers: list(57, MOVERS.length),
    paths: Array.from({ length: paths }, (_, k) => {
      const i = ROAD_HEADER + k * PATH_LENGTH;
      return { ...line(i), coming: at(i + 4), onward: at(i + 5) };
    }),
    ends: parseLinks(data, endsAt, ends),
    bounds: rect(66),
  };
}

/** 車のいちばん多い時間帯。1 台も通らなければ null。 */
export function peakHour(cars: readonly number[]): number | null {
  const most = Math.max(...cars);
  return most > 0 ? cars.indexOf(most) : null;
}

const toneOfBusy = (permille: number) =>
  permille >= JAMMED ? "bad" : permille >= BUSY ? "mid" : "free";
const BUSY_NAMES = { free: "空いている", mid: "混む", bad: "詰まる" } as const;

/** 0 時から 23 時までの棒。高さが台数、色が混み具合で、いまの時間帯に印を付ける。 */
function hourBars(d: RoadDetail): string {
  const most = Math.max(...d.cars, 1);
  const bars = d.cars.map((cars, h) => {
    const tone = toneOfBusy(d.busy[h] ?? 0);
    const label = `${h} 時台：${n(cars)} 台、${BUSY_NAMES[tone]}`;
    const height = cars === 0 ? 0 : Math.max((cars / most) * 100, 4);
    return `<span class="hour ${tone}${h === d.hour ? " now" : ""}" title="${label}"><i style="height: ${height.toFixed(1)}%"></i></span>`;
  });
  const ticks = [0, 6, 12, 18].map((h) => `<small>${h}</small>`);
  const peak = peakHour(d.cars);
  const heavy = d.busy.flatMap((b, h) => (toneOfBusy(b) === "free" ? [] : [`${h} 時台`]));
  const label =
    peak === null
      ? "直近 24 時間に車は通っていない"
      : `直近 24 時間の車の数。いちばん多いのは ${peak} 時台の ${n(d.cars[peak] ?? 0)} 台。${heavy.length === 0 ? "混む時間帯はない" : `混むのは ${heavy.join("、")}`}`;
  return `<div class="hours" role="img" aria-label="${label}"><div class="bars">${bars.join("")}</div><div class="ticks">${ticks.join("")}</div></div>`;
}

const CONGESTION = [
  ["good", "空いている"],
  ["good", "やや混んでいる"],
  ["mid", "混んでいる"],
  ["bad", "詰まっている"],
] as const;

export function roadCard(view: RoadView, d: RoadDetail): string {
  const [tone, state] = CONGESTION[view.congestion] ?? CONGESTION[0];
  const lanes = `<span class="mark road" title="${view.name}" role="img" aria-label="${view.name}">${icon("road")}</span>`;
  const now = `<span class="face ${tone}" title="いま${state}" role="img" aria-label="いま${state}">${icon("car")}${icon(tone === "good" ? "face-good" : tone === "mid" ? "face-mid" : "face-bad")}</span>`;
  const peak = peakHour(d.cars);
  const total = d.cars.reduce((a, b) => a + b, 0);
  const movers = MOVERS.map(([name, title], i) => ({ name, title, count: d.movers[i] ?? 0 }))
    .filter((m) => m.count > 0)
    .map((m) => stat(m.name, n(m.count), `この道路を通って移動中の${m.title}`));
  const ends = zonesByCount(d.ends).map(([zone, count]) =>
    chip(zone, count, `${zoneName(zone)}へ行く`, ""),
  );
  return [
    head(lanes, now),
    hourBars(d),
    peak === null
      ? ""
      : `<div class="places">${stat("clock", String(peak), "車のいちばん多い時間帯", toneOfBusy(d.busy[peak] ?? 0), "時")}${stat("car", n(total), "直近 24 時間に通った車", "", "/24h")}</div>`,
    movers.length === 0 ? "" : `<div class="places">${movers.join("")}</div>`,
    ends.length === 0
      ? ""
      : `<button type="button" class="commute" data-inspect-fit title="行き先をすべて見る" aria-label="行き先をすべて見る"><span class="ends"><span class="chip-end road">${icon("road")}</span></span><span class="way"><i></i></span><span class="ends">${ends.join("")}</span></button>`,
  ].join("");
}
