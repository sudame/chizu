// 押した駅かバス停の、直近 24 時間の人の流れ。chizu-wasm の inspect_station の数を読み、欄の絵にする。
// 駅の数は種類が多く、絵だけでは何の数か分からないので、どの数にも短い言葉を添える。

import { facilityMark, icon, n, zoneIcon } from "./inspect-card.ts";
import { type InspectLink, LINK_LENGTH, parseLinks, type Rect } from "./inspect-detail.ts";
import { formatDuration, type StationView } from "./inspector.ts";
import { BUS_ID, lineColorCode, lineName } from "./map/lines.ts";
import type { Tile } from "./map/roads.ts";
import { TRAIN_CAPACITY } from "./map/station-crowd.ts";
import { METERS_PER_TILE } from "./scale-bar.ts";

/** 数の個数。chizu-wasm の inspect_station の HEADER、FLOW_HEADER、STOP と同じ。 */
export const STATION_HEADER = 4;
export const FLOW_HEADER = 16;
export const STOP_LENGTH = 6;
const ZONES = 6;
/** 欄に 1 つずつ並べる駅の数の上限。残りは 1 行にまとめる。 */
const MAX_STOP_ROWS = 4;

const STOP_KINDS = ["station", "bus", "gone"] as const;
/** 鉄道でつながる駅かバス停。消えた駅（gone）の位置は決まっていない。 */
export type StationStop = {
  min: Tile;
  max: Tile;
  kind: (typeof STOP_KINDS)[number];
  count: number;
};

/** 駅で乗った人か降りた人の流れ。 */
export type StationFlow = {
  people: number;
  /** そのうち、この駅か、歩いて行ける別の駅で乗り換えた人。建物とのあいだは歩かない。 */
  changed: number;
  /** 区画の番号ごとの人数。乗った人では出てきた建物、降りた人では行き先で、0 は消えた建物。 */
  zones: number[];
  /** 人数の多い順の建物と駅。多いときは、はじめのものだけが届く。 */
  places: InspectLink[];
  stops: StationStop[];
  stopTotal: number;
  bounds: Rect;
};

export type StationSide = "board" | "alight";
export type StationDetail = {
  area: Rect;
} & Record<StationSide, StationFlow>;

/** 数の並びを読む。空か、長さが合わなければ null。 */
export function parseStationDetail(data: ArrayLike<number>): StationDetail | null {
  const at = (i: number) => data[i] ?? 0;
  const rect = (i: number): Rect => ({
    minX: at(i),
    minY: at(i + 1),
    maxX: at(i + 2),
    maxY: at(i + 3),
  });
  let i = STATION_HEADER;
  const flow = (): StationFlow => {
    const [head, places, stops] = [i, at(i + 8), at(i + 10)];
    const placesAt = head + FLOW_HEADER;
    const stopsAt = placesAt + places * LINK_LENGTH;
    i = stopsAt + stops * STOP_LENGTH;
    return {
      people: at(head),
      changed: at(head + 1),
      zones: Array.from({ length: ZONES }, (_, z) => at(head + 2 + z)),
      places: parseLinks(data, placesAt, places),
      stops: Array.from({ length: stops }, (_, k) => {
        const s = stopsAt + k * STOP_LENGTH;
        return {
          min: { x: at(s), y: at(s + 1) },
          max: { x: at(s + 2), y: at(s + 3) },
          kind: STOP_KINDS[at(s + 4)] ?? "gone",
          count: at(s + 5),
        };
      }),
      stopTotal: at(head + 11),
      bounds: rect(head + 12),
    };
  };
  if (data.length < STATION_HEADER + 2 * FLOW_HEADER) {
    return null;
  }
  const detail = { area: rect(0), board: flow(), alight: flow() };
  return i === data.length ? detail : null;
}

/** 言葉と数の行。 */
const fact = (name: string, label: string, value: string, unit: string, cls = "") =>
  `<div class="fact ${cls}">${icon(name)}<span>${label}</span><b>${value}<small>${unit}</small></b></div>`;

/** 人数の多さを棒で比べる行。 */
const bar = (name: string, label: string, count: number, most: number, cls = "") =>
  `<div class="flow-row"><span class="flow-name ${cls}">${icon(name)}${label}</span>` +
  `<span class="flow-track"><i style="width: ${Math.max((count / most) * 100, 3).toFixed(1)}%"></i></span><b>${n(count)}</b></div>`;

const PLACE_NAMES: [string, number[]][] = [
  ["家", [1, 5]],
  ["店", [2]],
  ["工場", [3]],
  ["オフィス", [4]],
  ["今はない建物", [0]],
];

function placeRows(f: StationFlow): string {
  const places = PLACE_NAMES.map(([label, zones]) => ({
    label,
    icon: zones[0] === 0 ? "flag" : zoneIcon(zones[0] ?? 0),
    cls: `zone-${zones[0]}`,
    count: zones.reduce((sum, z) => sum + (f.zones[z] ?? 0), 0),
  }));
  return [...places, { label: "乗り換え", icon: "rotate", cls: "", count: f.changed }]
    .filter((r) => r.count > 0)
    .sort((a, b) => b.count - a.count)
    .map((r) => bar(r.icon, r.label, r.count, f.people, r.cls))
    .join("");
}

/** つながる駅かバス停の行。`way` は、押した駅から見たバス停の向き（度。右が 0 で時計回り）と距離（m）。 */
export type StopRow = {
  label: string;
  count: number;
  bus: boolean;
  way: { degrees: number; meters: number } | null;
};

/** 直線の距離を、10m ごとに丸める。 */
const WAY_STEP_M = 10;

/** 押した所 `area` から `to` を見た向きと距離。 */
function wayTo(area: Rect, to: Tile): StopRow["way"] {
  const dx = to.x + 0.5 - (area.minX + area.maxX) / 2;
  const dy = to.y + 0.5 - (area.minY + area.maxY) / 2;
  const meters = Math.round((Math.hypot(dx, dy) * METERS_PER_TILE) / WAY_STEP_M) * WAY_STEP_M;
  return { degrees: Math.round((Math.atan2(dy, dx) * 180) / Math.PI), meters };
}

/**
 * つながる駅とバス停を 1 つずつ並べる。バス停は、名前にする通りに何か所もあるので、押した所からの向きと距離を添える。
 */
export function stopRows(f: StationFlow, area: Rect, nameOf: (min: Tile) => string): StopRow[] {
  const sums = new Map<string, StopRow>();
  for (const s of f.stops) {
    const gone = s.kind === "gone";
    const key = gone ? s.kind : `${s.min.x},${s.min.y}`;
    const row = sums.get(key) ?? {
      label: gone ? "今はない所" : nameOf(s.min),
      count: 0,
      bus: s.kind === "bus",
      way: s.kind === "bus" ? wayTo(area, s.min) : null,
    };
    row.count += s.count;
    sums.set(key, row);
  }
  const rows = [...sums.values()].sort((a, b) => b.count - a.count);
  const shown = rows.slice(0, MAX_STOP_ROWS);
  const rest = f.people - shown.reduce((sum, r) => sum + r.count, 0);
  const bus = rows.slice(MAX_STOP_ROWS).every((r) => r.bus) && rows.some((r) => r.bus);
  return rest > 0 ? [...shown, { label: "ほかの所", count: rest, bus, way: null }] : shown;
}

const SIDES = {
  board: { icon: "board", name: "乗った人", places: "どこから来たか", stops: "どこで降りたか" },
  alight: { icon: "alight", name: "降りた人", places: "どこへ行ったか", stops: "どこで乗ったか" },
} as const;

const wayMark = ({ way }: StopRow) =>
  way === null
    ? ""
    : `<small class="flow-way"><i style="rotate: ${way.degrees}deg">${icon("start")}</i>${n(way.meters)}m</small>`;

function flowCard(d: StationDetail, side: StationSide, nameOf: (min: Tile) => string): string {
  const tabs = (["board", "alight"] as const).map(
    (s) =>
      `<button type="button" data-station-side="${s}" aria-pressed="${s === side}"><span>${icon(SIDES[s].icon)}${SIDES[s].name}</span><b>${n(d[s].people)}<small> 人</small></b></button>`,
  );
  const f = d[side];
  const places = `<h4>${SIDES[side].places}</h4>${placeRows(f)}`;
  const stops = `<h4>${SIDES[side].stops}</h4>${stopRows(f, d.area, nameOf)
    .map((r) => bar(r.bus ? "bus" : "rail", escapeText(r.label) + wayMark(r), r.count, f.people))
    .join("")}`;
  // 人の動く順に並べる。乗った人は 建物 → 駅、降りた人は 駅 → 建物
  const body =
    f.people === 0
      ? `<p class="flow-none">まだいない</p>`
      : `${side === "board" ? places + stops : stops + places}<button type="button" class="flow-fit" data-inspect-fit>${icon("view")}行き来を地図ですべて見る</button>`;
  return `<section><h3>直近 24 時間に使った人</h3><div class="flow-tabs">${tabs.join("")}</div><div class="flow-body">${body}</div></section>`;
}

/** 待つ所の絵に並べる人の形の数。全部で列車 1 本かバス 1 台の定員になる。 */
const FIGURES = 40;
/** バス 1 台の定員。chizu-core の BUS_CAPACITY と同じ。 */
export const BUS_CAPACITY = 80;

/** 待つ所の混み具合の絵。人の形で埋まるほど混んでいて、赤は直前の列車かバスに乗り損ねた人である。 */
export function crowdPicture(
  { waiting, missed }: Pick<StationView, "waiting" | "missed">,
  bus = false,
): string {
  const each = (bus ? BUS_CAPACITY : TRAIN_CAPACITY) / FIGURES;
  const shown = (count: number) => Math.min(Math.ceil(count / each), FIGURES);
  const [red, filled] = [shown(missed), shown(waiting)];
  const figures = Array.from({ length: FIGURES }, (_, k) => {
    const cls = k < red ? "missed" : k < filled ? "waiting" : "";
    return cls === "" ? "<i></i>" : `<i class="${cls}"></i>`;
  });
  const full = bus ? "バス 1 台" : "列車 1 本";
  const label = `待っている人 ${n(waiting)} 人、そのうち乗り損ねた人 ${n(missed)} 人。全部埋まると${full}の定員`;
  return `<div class="platform-crowd" role="img" title="${label}" aria-label="${label}">${figures.join("")}</div>`;
}

const escapeText = (s: string) =>
  s.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll('"', "&quot;");

/** バス停の標識。地図と同じ、路線の色の丸にする。 */
const busMark = (view: StationView) =>
  `<svg class="facility-mark" viewBox="-1.8 -1.8 3.6 3.6" aria-hidden="true"><circle r="1.6" fill="${lineColorCode(view.lines[0] ?? BUS_ID)}" /><circle r="0.7" fill="#fff" /></svg>`;

/** 押したものが、駅でなくバス停か。 */
export const isBusStop = (view: StationView) => view.target[1] >= BUS_ID;

/** 欄の絵。`nameOf` は、敷地の左上のマスから、駅の名前か、バス停のある通りの名前を引く。 */
export function stationCard(
  view: StationView,
  d: StationDetail,
  side: StationSide,
  nameOf: (min: Tile) => string,
): string {
  const bus = isBusStop(view);
  const place = nameOf({ x: d.area.minX, y: d.area.minY });
  const [name, kind, ride] = bus ? [`${place}のバス停`, "バス停", "バス"] : [place, "駅", "列車"];
  const lines = view.lines.map(
    (l) => `<span class="line-pill" style="background: ${lineColorCode(l)}">${lineName(l)}</span>`,
  );
  const around =
    view.households === null
      ? `<p class="bad flow-none">道路に面していないので、歩いて来られない</p>`
      : fact("home", "住んでいる世帯", n(view.households), " 世帯") +
        fact("briefcase", "近くで働く人", n(view.workers), " 人") +
        (view.walkSeconds === null
          ? ""
          : fact("walk", "歩いて来る時間（平均）", formatDuration(view.walkSeconds), ""));
  return [
    `<div class="card-head station-head">${bus ? busMark(view) : facilityMark(view)}<div><b>${escapeText(name)}</b><div class="stops">${lines.length === 0 ? "<small>止まる路線がない</small>" : lines.join("")}</div></div></div>`,
    crowdPicture(view, bus),
    fact("people", "いま待っている人", n(view.waiting), " 人"),
    view.missed > 0 ? fact("people", `${ride}に乗り損ねた人`, n(view.missed), " 人", "bad") : "",
    view.missedDay > 0
      ? fact("clock", "直近 24 時間に乗り損ねた人", n(view.missedDay), " 人", "bad")
      : "",
    bus
      ? `<button type="button" class="flow-fit" data-inspect-tool="bus">${icon("line-insert")}バス停を動かす・足す</button>`
      : "",
    flowCard(d, side, nameOf),
    `<section><h3>${kind}から歩ける範囲</h3>${around}</section>`,
  ].join("");
}
