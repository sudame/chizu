// 検査の欄の絵。押したものの暮らしぶりを、顔、人の形、棒、絵と数で見せる。絵だけでは何の数か決まらないので、
// 短い言葉を横に添える。長い説明は title と aria-label に置く。
// 中身は数と、このファイルの決まった文だけから作るので、HTML の文字列で組み立てる。

import { BURN_MINUTES, BURNING_MINUTE_TICKS, type Burning, savedLikely } from "./fires.ts";
import type { Happiness, InspectDetail, InspectLink, LifeStage } from "./inspect-detail.ts";
import type { FlowWay, RoadScope } from "./inspect-road.ts";
import {
  type BuildingView,
  type FacilityView,
  formatDuration,
  type InspectView,
  type StationView,
  type UpgradeOffer,
} from "./inspector.ts";
import { GLYPH_PATHS } from "./map/facility-symbols.ts";
import { facilityStyle } from "./map/palette.ts";
import { patchMarkup } from "./patch-dom.ts";
import { isPark, SERVICE_NAMES } from "./protocol/messages.ts";

export const n = (v: number) => v.toLocaleString("ja-JP");
const percent = (v: number, max: number) =>
  max <= 0 ? 0 : Math.round(Math.min(Math.max(v / max, 0), 1) * 100);

export const icon = (name: string) =>
  `<svg class="icon" aria-hidden="true"><use href="#i-${name}" /></svg>`;

export type Tone = "good" | "mid" | "bad";

/** 0〜100 の点の良し悪し。 */
export const toneOf = (score: number): Tone => (score >= 65 ? "good" : score >= 40 ? "mid" : "bad");

/** 区画の番号ごとの絵と名前。 */
const ZONES: Record<number, { icon: string; name: string }> = {
  0: { icon: "gate", name: "街の外" },
  255: { icon: "flag", name: "道端" },
  1: { icon: "home", name: "住宅" },
  2: { icon: "shop", name: "店" },
  3: { icon: "factory", name: "工場" },
  4: { icon: "office", name: "オフィス" },
  5: { icon: "home", name: "住宅" },
};
export const zoneName = (zone: number) => ZONES[zone]?.name ?? "";
export const zoneIcon = (zone: number) => ZONES[zone]?.icon ?? "home";

const ZONE_CODES: Record<BuildingView["zone"], number> = {
  Residential: 1,
  Commercial: 2,
  Industrial: 3,
  Office: 4,
  ResidentialLow: 5,
};

const STAGE_NAMES: Record<LifeStage, string> = {
  child: "子ども",
  adult: "大人",
  elder: "高齢者",
};

/** 絵の横に添える短い言葉。 */
const wordOf = (word: string) => (word === "" ? "" : `<span class="word">${word}</span>`);

/** 絵と数の小さな組。`word` は絵の横に出す短い言葉。 */
export const stat = (
  name: string,
  value: string,
  title: string,
  extra = "",
  unit = "",
  word = "",
) =>
  `<span class="stat ${extra}" title="${title}" role="img" aria-label="${title} ${value}${unit}">${icon(name)}${wordOf(word)}<b>${value}${unit === "" ? "" : `<small>${unit}</small>`}</b></span>`;

/** 枠つきの棒。`word` は絵の横に出す短い言葉。 */
const gauge = (name: string, value: number, max: number, title: string, word: string, tone = "") =>
  `<div class="gauge ${tone}" title="${title}" role="img" aria-label="${title} ${n(value)} / ${n(max)}">${icon(name)}${wordOf(word)}` +
  `<span class="track"><i style="width: ${percent(value, max)}%"></i></span><b>${n(value)}<small>/${n(max)}</small></b></div>`;

export const head = (mark: string, face: string) => `<div class="card-head">${mark}${face}</div>`;

const zoneMark = (code: number, level: number) =>
  `<span class="mark zone-${code}">${icon(zoneIcon(code))}</span>` +
  `<span class="pips" title="段階 ${level}" role="img" aria-label="段階 ${level}">${"<i></i>".repeat(level)}</span>`;

function faceMark(h: Happiness | null): string {
  if (h === null) {
    return "";
  }
  const tone = toneOf(h.total);
  return `<span class="face ${tone}" title="幸福度" role="img" aria-label="幸福度 ${h.total}">${icon(`face-${tone}`)}${wordOf("幸福度")}<b>${h.total}</b></span>`;
}

/** 幸福度の点を、絵を下に置いた縦の棒で並べる。低い点ほど短く、赤くなる。 */
function partBars(h: Happiness): string {
  const parts: [icon: string, title: string, word: string, score: number][] = [
    ["car", "通勤", "通勤", h.commute],
    ["plug", "電気と水道", "電気・水", h.services],
    ["parking", "駐車場", "駐車場", h.parking],
    ["coin", "暮らし向き", "暮らし", h.wealth],
    ["leaf", "環境", "環境", h.environment],
    ["health", "公共サービス", "公共", h.public],
  ];
  const bars = parts.map(
    ([name, title, word, v]) =>
      `<span class="part ${toneOf(v)}" title="${title} ${v}" role="img" aria-label="${title} ${v}"><span class="slot"><i style="height: ${Math.max(v, 4)}%"></i></span>${icon(name)}${wordOf(word)}</span>`,
  );
  return `<div class="parts">${bars.join("")}</div>`;
}

/** 世帯ごとの囲みに、住民を 1 人ずつ人の形で並べる。色はその人の幸福度である。 */
function householdGroups(view: BuildingView, d: InspectDetail): string {
  const groups = d.households.map((members) => {
    const people = members.map(
      (p) =>
        `<svg class="person ${toneOf(p.happiness)}" role="img" aria-label="${STAGE_NAMES[p.stage]}、幸福度 ${p.happiness}"><title>${STAGE_NAMES[p.stage]}、幸福度 ${p.happiness}</title><use href="#i-${p.stage}" /></svg>`,
    );
    return `<span class="household">${people.join("")}</span>`;
  });
  const rest = view.occupied - d.households.length;
  if (rest > 0) {
    groups.push(`<span class="household more">+${n(rest)}</span>`);
  }
  // 空いている部屋は、数が少ないあいだだけ破線の囲みで並べる
  const empty = Math.min(Math.max(view.capacity - view.occupied, 0), 6);
  groups.push(..."x".repeat(empty).split("").map(emptyRoom));
  return `<div class="households" title="${n(view.occupied)} 世帯、${n(d.people)} 人（${n(view.capacity)} 世帯まで住める）">${groups.join("")}</div>`;
}
const emptyRoom = () => `<span class="household empty"></span>`;

/** いま居る場所。だれもいない場所は薄くする。 */
function placesRow(d: InspectDetail, order: readonly ("home" | "work" | "out")[]): string {
  const p = d.places;
  const names = {
    home: ["home", "家にいる", "在宅"],
    work: ["briefcase", "職場にいる", "仕事"],
    out: ["bag", "出かけ先にいる", "外出先"],
  } as const;
  const still = order.map((k) =>
    stat(names[k][0], n(p[k]), names[k][1], p[k] === 0 ? "none" : "", "", names[k][2]),
  );
  const moving = (
    [
      ["walk", p.walking, "歩いている", "徒歩"],
      ["car", p.driving, "車に乗っている", "車"],
      ["rail", p.riding, "鉄道に乗っている", "鉄道"],
    ] as const
  )
    .filter(([, v]) => v > 0)
    .map(([name, v, title, word]) => stat(name, n(v), title, "moving", "", word));
  return `<div class="places">${[...still, ...moving].join("")}</div>`;
}

const sumBy = (links: readonly InspectLink[]) => links.reduce((s, l) => s + l.count, 0);

/** 通勤する人と、ほかの用で出かけている人の数。 */
const travellers = (d: InspectDetail) =>
  (["commute", "errand"] as const).map((role) => sumBy(d.links.filter((l) => l.role === role))) as [
    number,
    number,
  ];

/** 家と職場を結ぶ帯。左が家、右が行き先で、真ん中に通勤の時間を置く。押すと、つながる建物がすべて入るまで地図を引く。 */
function commuteBand(d: InspectDetail, left: string, right: string): string {
  if (d.links.length === 0) {
    return "";
  }
  const time = d.commuteSeconds;
  const tone = d.happiness === null ? "" : toneOf(d.happiness.commute);
  const label = time === null ? "" : formatDuration(time);
  const purpose = d.links.some((l) => l.role === "commute") ? "通勤" : "用事";
  return (
    `<button type="button" class="commute ${tone}" data-inspect-fit title="行き先をすべて見る" aria-label="行き先をすべて見る">` +
    `<span class="ends">${left}</span><span class="way">${wordOf(purpose)}${time === null ? "" : `<b>${label}</b>`}<i></i></span><span class="ends">${right}</span></button>`
  );
}

export const chip = (zone: number, count: number, title: string, unit = " 人") =>
  `<span class="chip-end zone-${zone}" title="${title}" role="img" aria-label="${title} ${n(count)}${unit}">${icon(zoneIcon(zone))}<b>${n(count)}</b></span>`;

/** 行き先の建物を、区画の種類ごとにまとめた札。 */
function endChips(links: readonly InspectLink[], role: "commute" | "errand", verb: string): string {
  return [1, 5, 2, 3, 4]
    .map((zone) => [zone, sumBy(links.filter((l) => l.role === role && l.zone === zone))])
    .filter(([, count]) => (count ?? 0) > 0)
    .map(([zone = 2, count = 0]) => chip(zone, count, `${ZONES[zone]?.name ?? ""}に${verb}`))
    .join("");
}

function supplyRow(view: BuildingView): string {
  const one = (name: string, ok: boolean, title: string) =>
    `<span class="supply ${ok ? "ok" : "missing"}" title="${title}が${ok ? "届いている" : "届いていない"}" role="img" aria-label="${title}が${ok ? "届いている" : "届いていない"}">${icon(name)}${wordOf(title)}</span>`;
  const { lot } = view;
  const spaces = lot.surface + lot.indoor;
  const parked = lot.surfaceParked + lot.indoorParked;
  return (
    `<div class="supplies">${one("bolt", view.power, "電気")}${one("drop", view.water, "水道")}` +
    `${spaces === 0 ? "" : gauge("parking", parked, spaces, "停まっている車", "駐車")}</div>`
  );
}

function homeCard(view: BuildingView, d: InspectDetail): string {
  const code = ZONE_CODES[view.zone];
  const [commuters, visitors] = travellers(d);
  const works = endChips(d.links, "commute", "通う") || endChips(d.links, "errand", "出かける");
  return [
    head(zoneMark(code, view.level), faceMark(d.happiness)),
    householdGroups(view, d),
    works === ""
      ? ""
      : commuteBand(
          d,
          chip(code, commuters || visitors, commuters > 0 ? "働きに出る" : "出かける"),
          works,
        ),
    d.jobless > 0
      ? `<div class="places">${stat("jobless", n(d.jobless), "職がない", "bad", "", "職がない")}</div>`
      : "",
    d.people > 0 ? placesRow(d, ["home", "work", "out"]) : "",
    d.happiness === null ? "" : partBars(d.happiness),
    supplyRow(view),
  ].join("");
}

function workCard(view: BuildingView, d: InspectDetail): string {
  const code = ZONE_CODES[view.zone];
  const [commuters, visitors] = travellers(d);
  return [
    head(zoneMark(code, view.level), faceMark(d.happiness)),
    gauge("people", view.occupied, view.capacity, "働く人", "働く人"),
    commuteBand(
      d,
      chip(1, commuters || visitors, commuters > 0 ? "働きに来る" : "用で来る"),
      `<span class="chip-end zone-${code}">${icon(zoneIcon(code))}</span>`,
    ),
    `<div class="places">${stat("briefcase", n(d.places.work), "いま働いている", "", "", "仕事中")}${
      view.zone === "Commercial"
        ? stat("bag", n(d.customers), "いま店にいる客", "", "", "客")
        : d.customers > 0
          ? stat("bag", n(d.customers), "いま用で来ている人", "", "", "来客")
          : ""
    }</div>`,
    supplyRow(view),
  ].join("");
}

export function facilityMark(view: FacilityView | StationView): string {
  const service = view.kind === "station" ? "Station" : view.service;
  const style = facilityStyle(SERVICE_NAMES.indexOf(service) + 1);
  return `<svg class="facility-mark" viewBox="-1.8 -1.8 3.6 3.6" aria-hidden="true"><circle r="1.8" fill="${style.circle}" /><path d="${GLYPH_PATHS[style.glyph]}" fill="#fff" /></svg>`;
}

/** 改良の説明とボタン。いまの値から改良したあとの値へ、矢印でつなぐ。 */
export function upgradeMarkup(offer: UpgradeOffer): { note: string; button: string } {
  const change = (
    name: string,
    word: string,
    before: string,
    after: string,
    tone: string,
    unit = "",
  ) =>
    `<span class="change ${tone}" role="img" aria-label="${word} ${before} から ${after}${unit} へ">${icon(name)}${wordOf(word)}<span>${before}</span>${icon("next")}<b>${after}${unit === "" ? "" : `<small>${unit}</small>`}</b></span>`;
  const [capacity, nextCapacity] = offer.capacity;
  const [upkeep, nextUpkeep] = offer.upkeepPerDay;
  const note = [
    change(
      offer.service === "PowerPlant" ? "bolt" : "drop",
      "供給量",
      n(capacity),
      n(nextCapacity),
      "good",
    ),
    change("coin", "維持費", `−${n(upkeep)}`, `−${n(nextUpkeep)}`, "", "/日"),
    ...(offer.cleaner > 0
      ? [
          `<span class="change good" role="img" aria-label="騒音と汚染が ${offer.cleaner}% 減る">${icon("smoke")}${wordOf("騒音・汚染")}<b>−${offer.cleaner}%</b></span>`,
        ]
      : []),
  ].join("");
  const button =
    offer.population > 0
      ? `${wordOf("改良")}<span class="price">${icon("flag")}${icon("people")}${n(offer.population)}</span>`
      : `${wordOf(`段 ${offer.level} に改良`)}<span class="price">${icon("coin")}${n(offer.cost)}</span>`;
  return { note, button };
}

/** 埋まり具合の良し悪し。空きが少ないほど悪い。 */
const loadTone = (value: number, max: number): Tone =>
  value >= max ? "bad" : value * 10 >= max * 8 ? "mid" : "good";

function facilityCard(view: FacilityView, d: InspectDetail | null): string {
  const level = view.upgrade?.level;
  const pips =
    level === undefined
      ? ""
      : `<span class="pips" title="段 ${level}" role="img" aria-label="段 ${level}">${"<i></i>".repeat(level)}</span>`;
  const upkeep = stat("coin", `−${n(view.upkeepPerDay)}`, "1 日の維持費", "", "/日", "維持費");
  const body: string[] = [];
  if (view.public !== null) {
    const { served, capacity } = view.public;
    body.push(
      gauge("people", served, capacity, "受け持つ住民", "受け持ち", loadTone(served, capacity)),
    );
  }
  if (view.parking !== null) {
    const { parked, rented, spaces } = view.parking;
    body.push(gauge("car", parked, spaces, "停まっている車", "駐車", loadTone(parked, spaces)));
    body.push(gauge("key", rented, spaces, "世帯に貸した枠", "貸した枠"));
  }
  if (view.service === "PowerPlant" || view.service === "WaterPump") {
    const [name, title] = view.service === "PowerPlant" ? ["bolt", "電気"] : ["drop", "水道"];
    body.push(
      `<div class="places">${stat(name as string, n(view.capacity), `${title}の供給量`, "", "", "供給量")}</div>`,
    );
  }
  if (d !== null && isPark(view.service)) {
    body.push(
      `<div class="places">${stat("walk", n(d.customers), "いま遊びに来ている人", "", "", "来ている人")}</div>`,
    );
  }
  if (d !== null && d.links.length > 0) {
    body.push(
      `<button type="button" class="commute" data-inspect-fit title="つながる家をすべて見る" aria-label="つながる家をすべて見る"><span class="ends"><span class="chip-end zone-1" title="つながる家">${icon("home")}<b>${n(d.linkTotal)}<small> 棟</small></b></span></span><span class="way"><i></i></span><span class="ends">${facilityMark(view)}</span></button>`,
    );
  }
  return head(facilityMark(view) + pips, upkeep) + body.join("");
}

/** 欄の絵の HTML。 */
export function inspectCard(view: InspectView, detail: InspectDetail | null): string {
  if (view.kind === "road" || view.kind === "station") {
    // 道路の絵は inspect-road.ts の roadCard が、駅の絵は inspect-station.ts の stationCard が作る
    return "";
  }
  if (view.kind === "facility") {
    return facilityCard(view, detail);
  }
  if (detail === null) {
    return "";
  }
  return view.zone === "Residential" || view.zone === "ResidentialLow"
    ? homeCard(view, detail)
    : workCard(view, detail);
}

/**
 * 燃えている建物の、残り時間と消し止める割合。ほかの絵の上に置く。
 * 間に合いそうになければ、消防分署の道具を持つボタンも出す。`picture` は、その道具の絵である。
 */
export function burningCard({ ticksLeft, cover }: Burning, picture: string): string {
  const tone = savedLikely(cover) ? "good" : "bad";
  const left = Math.max(0, ticksLeft);
  const fix = savedLikely(cover)
    ? ""
    : `<button type="button" class="burning-fix" data-inspect-tool="service-FireHouse" title="消防分署の道具を持つ" aria-label="消防分署の道具を持つ">＋${picture}消防分署</button>`;
  return (
    `<div class="burning ${tone}">` +
    gauge(
      "fire",
      Math.ceil(left / BURNING_MINUTE_TICKS),
      BURN_MINUTES,
      "燃え終わるまでの分",
      "残り分",
    ) +
    `<span class="stat ${tone}" title="消し止める割合" role="img" aria-label="消し止める割合 ${cover}%">${icon("fire-truck")}${wordOf("消せる")}<b>${cover}<small>%</small></b></span>${fix}</div>`
  );
}

/**
 * 絵を欄に入れる。中身が変わったときだけ、変わった所を書き換える。`onSide` は、駅の乗った人と降りた人を切り替えたとき、
 * `onTool` は、直す道具のボタンを押したとき、`onRoad` は、道路の向きか範囲を押したときと、向きのボタンをカーソルで指したとき。
 */
export function setupInspectCard(
  box: HTMLElement,
  onFit: () => void,
  onSide: (side: "board" | "alight") => void,
  onTool: (name: string) => void,
  onRoad: (pick: { way: FlowWay } | { scope: RoadScope } | { preview: FlowWay | null }) => void,
) {
  let shown = "";
  let pointed: FlowWay | null = null;
  const point = (way: FlowWay | null) => {
    if (way !== pointed) {
      pointed = way;
      onRoad({ preview: way });
    }
  };
  // 指で触ると、押したあともカーソルが乗ったままの扱いになるので、マウスとペンだけにする
  box.addEventListener("pointerover", (event) => {
    if (event.pointerType !== "touch" && event.target instanceof Element) {
      const way =
        event.target.closest<HTMLButtonElement>("[data-road-way]:enabled")?.dataset.roadWay;
      point(way === "both" || way === "along" || way === "back" ? way : null);
    }
  });
  box.addEventListener("pointerleave", () => point(null));
  box.addEventListener("click", (event) => {
    if (!(event.target instanceof Element)) {
      return;
    }
    if (event.target.closest("[data-inspect-fit]") !== null) {
      onFit();
    }
    const side = event.target.closest<HTMLElement>("[data-station-side]")?.dataset.stationSide;
    if (side === "board" || side === "alight") {
      onSide(side);
    }
    const tool = event.target.closest<HTMLElement>("[data-inspect-tool]")?.dataset.inspectTool;
    if (tool !== undefined) {
      onTool(tool);
    }
    const road = event.target.closest<HTMLElement>("[data-road-way], [data-road-scope]")?.dataset;
    const { roadWay: way, roadScope: scope } = road ?? {};
    if (way === "both" || way === "along" || way === "back") {
      onRoad({ way });
    }
    if (scope === "segment" || scope === "street") {
      onRoad({ scope });
    }
  });
  return (html: string) => {
    if (html !== shown) {
      shown = html;
      patchMarkup(box, html);
    }
  };
}
