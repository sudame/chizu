// 押した道路の、時間帯ごとの交通量と、いま通る人と車の手段、行き先、道筋。chizu-wasm の inspect_road の数を読み、欄の絵にする。

import { chip, head, icon, n, zoneName } from "./inspect-card.ts";
import {
  type InspectLink,
  LINK_LENGTH,
  parseLinks,
  type Rect,
  zonesByCount,
} from "./inspect-detail.ts";
import type { RoadView } from "./inspector.ts";
import type { CommandMessage } from "./protocol/messages.ts";

/** 見出しの数の個数と、道筋の区間 1 つの数の個数。chizu-wasm の inspect_road::HEADER と PATH と同じ。 */
export const ROAD_HEADER = 78;
const PATH_LENGTH = 6;
const HOURS = 24;

/** 手段。chizu-core の RoadMover の番号の順。 */
const MOVERS = [
  ["walk", "歩く人", "人"],
  ["rail", "駅の利用客", "人"],
  ["car", "車", "台"],
  ["truck", "トラック", "台"],
  ["van", "宅配の車", "台"],
  ["bus", "路線バス", "台"],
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
  /** 押した区間だけと、そこを含むまっすぐな通りの端までの、車の通る向き。 */
  flows: Record<RoadScope, RoadFlow>;
};

/** 向きを変える範囲。押した区間だけか、通りの端までか。 */
export type RoadScope = "segment" | "street";
/** 車の通る向き。`along` は線の a から b への一方通行、`back` はその逆である。 */
export type FlowWay = "both" | "along" | "back";
export type RoadFlow = {
  line: Line;
  /** いまの向き。通りの区間ごとに違えば null。 */
  now: FlowWay | null;
  /** 変えられる向き。いまの向きと、車が出られない所ができるものは入らない。 */
  can: FlowWay[];
};

const WAY_OF: Record<number, FlowWay | undefined> = { 0: "both", 1: "along", [-1]: "back" };
/** 変えられる向きのビット。chizu-wasm の inspect_road::choices と同じ。 */
const WAY_BITS = [
  ["along", 1],
  ["back", 2],
  ["both", 4],
] as const;

/** 向きを変えるコマンド。`line` はマスの中心の座標なので、マスに直す。 */
export function flowCommand({ line }: RoadFlow, way: FlowWay): CommandMessage {
  const a = { x: Math.floor(line.ax), y: Math.floor(line.ay) };
  const b = { x: Math.floor(line.bx), y: Math.floor(line.by) };
  const [from, to] = way === "back" ? [b, a] : [a, b];
  return {
    kind: "SetOneWay",
    fromX: from.x,
    fromY: from.y,
    toX: to.x,
    toY: to.y,
    on: way !== "both",
  };
}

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
  const flow = (own: Line, i: number): RoadFlow => ({
    line: own,
    now: WAY_OF[at(i)] ?? null,
    can: WAY_BITS.filter(([, bit]) => (at(i + 1) & bit) !== 0).map(([way]) => way),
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
    flows: { segment: flow(line(4), 74), street: flow(line(70), 76) },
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

/** 絵の上に添える、何の絵かを示す短い言葉と、その値。 */
const caption = (name: string, value = "", note = "") =>
  `<p class="cap"><span>${name}</span>${value}${note === "" ? "" : `<small>${note}</small>`}</p>`;

/** 0 時から 23 時までの棒。高さが台数、色が混み具合で、いまの時間帯に印を付ける。 */
function hourBars(d: RoadDetail): string {
  const most = Math.max(...d.cars, 1);
  const bars = d.cars.map((cars, h) => {
    const tone = toneOfBusy(d.busy[h] ?? 0);
    const label = `${h} 時台：${n(cars)} 台、${BUSY_NAMES[tone]}`;
    const height = cars === 0 ? 0 : Math.max((cars / most) * 100, 4);
    return `<span class="hour ${tone}${h === d.hour ? " now" : ""}" title="${label}"><i style="height: ${height.toFixed(1)}%"></i></span>`;
  });
  const ticks = [0, 6, 12, 18].map((h) => `<small>${h}時</small>`);
  const peak = peakHour(d.cars);
  const heavy = d.busy.flatMap((b, h) => (toneOfBusy(b) === "free" ? [] : [`${h} 時台`]));
  const label =
    peak === null
      ? "直近 24 時間に車は通っていない"
      : `直近 24 時間の車の数。いちばん多いのは ${peak} 時台の ${n(d.cars[peak] ?? 0)} 台。${heavy.length === 0 ? "混む時間帯はない" : `混むのは ${heavy.join("、")}`}`;
  const total = d.cars.reduce((a, b) => a + b, 0);
  const summary =
    peak === null
      ? caption("1 日に通る車", "なし")
      : caption("1 日に通る車", `<b>${n(total)}</b> 台`, `${peak} 時台が最多`);
  return `${summary}<div class="hours" role="img" aria-label="${label}"><div class="bars">${bars.join("")}</div><div class="ticks">${ticks.join("")}</div></div>`;
}

const CONGESTION = [
  ["good", "空いている"],
  ["good", "やや混雑"],
  ["mid", "混雑"],
  ["bad", "渋滞"],
] as const;

const SCOPES = [
  ["segment", "この区間だけ"],
  ["street", "通りの端まで"],
] as const;
/** 範囲の名前。欄のボタンと、地図の線の上の札に同じ言葉を出す。 */
export const SCOPE_NAMES: Record<RoadScope, string> = Object.fromEntries(SCOPES) as Record<
  RoadScope,
  string
>;

const sameLine = (a: Line, b: Line) =>
  a.ax === b.ax && a.ay === b.ay && a.bx === b.bx && a.by === b.by;
/** 変える範囲を選べるか。通りがその区間だけなら選ぶものがない。 */
export const hasScopes = ({ flows }: RoadDetail) =>
  !sameLine(flows.segment.line, flows.street.line);

/** 画面の向きの名前。地図の y は下へ増える。 */
const COMPASS = ["東", "南東", "南", "南西", "西", "北西", "北", "北東"];

/**
 * 車の通る向きを選ぶボタン。地図の道路と同じ傾きの矢印で、いまの向きを押した形にし、選べない向きは薄くする。
 * まっすぐ続く通りの一部なら、変える範囲を選ぶボタンを上に置き、範囲、向きの順に選ばせる。
 */
function flowPicker(d: RoadDetail, scope: RoadScope): string {
  const { line, now, can } = d.flows[scope];
  const angle = Math.round((Math.atan2(line.by - line.ay, line.bx - line.ax) * 180) / Math.PI);
  const toward = (deg: number) => `${COMPASS[(((deg / 45) % 8) + 8) % 8] ?? ""}への一方通行`;
  const turned = (name: string, deg: number) =>
    `<svg class="icon" style="rotate: ${deg}deg" aria-hidden="true"><use href="#i-${name}" /></svg>`;
  // 左向き（縦の道路なら上向き）の矢印を左に置く
  const left = Math.abs(angle) > 90 || angle === -90 ? "along" : "back";
  const right = left === "along" ? "back" : "along";
  const button = (way: FlowWay) => {
    const deg = way === "back" ? angle + 180 : angle;
    const name = way === "both" ? "両方の向き" : toward(deg);
    const open = way === now || can.includes(way);
    const title = open ? name : `${name}（車が出られない所ができる）`;
    return `<button type="button" data-road-way="${way}" title="${title}" aria-label="${title}" aria-pressed="${way === now}"${open ? "" : " disabled"}>${turned(way === "both" ? "two-way" : "one-way", deg)}<small>${way === "both" ? "両方向" : "一方通行"}</small></button>`;
  };
  const ways = `<div class="ways" role="group" aria-label="車の通る向き">${[left, "both", right].map((w) => button(w as FlowWay)).join("")}</div>`;
  const closed = (["along", "back"] as const).some((way) => way !== now && !can.includes(way));
  const scopes = SCOPES.map(
    ([name, title]) =>
      `<button type="button" data-road-scope="${name}" title="${title}" aria-pressed="${name === scope}">${turned(`road-${name}`, angle)}<small>${title}</small></button>`,
  );
  return `<div class="flow-picker">${hasScopes(d) ? `<div class="scopes" role="group" aria-label="変える範囲">${scopes.join("")}</div>` : ""}${ways}${closed ? caption("車が出入りできなくなる向きは選べない") : ""}</div>`;
}

export function roadCard(view: RoadView, d: RoadDetail, scope: RoadScope = "segment"): string {
  const [tone, state] = CONGESTION[view.congestion] ?? CONGESTION[0];
  const lanes = `<span class="mark road" title="${view.name}" role="img" aria-label="${view.name}">${icon("road")}</span>`;
  const now = `<span class="congestion ${tone}">${icon("car")}<small>いま</small>${state}</span>`;
  const movers = MOVERS.map(([name, title, unit], i) => ({
    name,
    title,
    unit,
    count: d.movers[i] ?? 0,
  }))
    .filter((m) => m.count > 0)
    .map(
      (m) =>
        `<span class="stat" title="この道路を通って移動中の${m.title}">${icon(m.name)}${m.title}<b>${n(m.count)}<small>${m.unit}</small></b></span>`,
    );
  const ends = zonesByCount(d.ends).map(([zone, count]) =>
    chip(zone, count, `${zoneName(zone)}へ行く`, ""),
  );
  return [
    head(lanes, now),
    view.highway ? "" : flowPicker(d, scope),
    hourBars(d),
    movers.length === 0
      ? ""
      : `${caption("いま通っている")}<div class="places movers">${movers.join("")}</div>`,
    ends.length === 0
      ? ""
      : `${caption("行き先")}<button type="button" class="commute" data-inspect-fit title="行き先をすべて見る" aria-label="行き先をすべて見る"><span class="ends"><span class="chip-end road">${icon("road")}</span></span><span class="way"><i></i></span><span class="ends">${ends.join("")}</span></button>`,
  ].join("");
}
