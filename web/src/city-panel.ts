// 街の数字の表示。建物の数、世帯と職場の上限、区画の種類ごとの需要（手本のゲームの RCI のような棒）を出す。

import { effectRow } from "./effect-row.ts";
import type { Notice } from "./notice-center.ts";
import {
  CITY_STATS_LENGTH,
  FACTOR_KIND,
  validCityStats,
  ZONE_COUNT,
} from "./protocol/city-stats.ts";
import {
  type DemandSample,
  demandTrend,
  formatTimeUntilOut,
  type HeadroomTrend,
  pushDemandSample,
} from "./utility-trend.ts";

/** chizu-wasm の city_stats を読んだもの。 */
export type CityStats = {
  buildings: number;
  households: number;
  workplaces: number;
  /** 住宅・商業・工業・オフィスの順。正なら建物が建つ。 */
  demand: [number, number, number, number];
  /** 道路網につながった発電所と浄水場の供給量の合計。 */
  power: number;
  water: number;
  /** 建物の電気と水道の需要の合計。電気と水道で同じ値である。 */
  utilityDemand: number;
  /** 供給量が需要に足りない道路網の数。施設のない網も数える。 */
  powerShort: number;
  waterShort: number;
  /** 建物があるのに施設のない道路網の数（需要のある網で供給量が 0）。 */
  powerIsolated: number;
  waterIsolated: number;
  /** 施設のある網で、需要が供給量を上回った分の合計。 */
  powerGap: number;
  waterGap: number;
  /** 主の網（需要がいちばん大きい網）の供給量と需要。余りは網をまたいで足さず、この網で見る。 */
  mainPower: number;
  mainWater: number;
  mainDemand: number;
  /** 主の網以外で、施設か建物のある道路網の数。 */
  powerOthers: number;
  waterOthers: number;
  /** 主の網の余りが住民の何人分か（電気、水道）。足りないときは負。peopleKnown が偽のとき（人口か需要が 0）は使わない。 */
  powerPeople: number;
  waterPeople: number;
  peopleKnown: boolean;
  /** 発電所 1 基と浄水場 1 基で増える住民の数。peopleKnown が偽のときは使わない。 */
  powerFacilityPeople: number;
  waterFacilityPeople: number;
  /** 主の網を見分ける印。主の網が別の網に替わったかを見る。主の網がなければ 0。 */
  mainNetwork: number;
  /** 主の網以外で、余りが 1 割を切って成長が鈍っている道路網の数。 */
  powerTightOthers: number;
  waterTightOthers: number;
  /** 住宅の需要を、低密度と高密度に分けたもの。 */
  homeDemand: { low: number; high: number };
  /** 住宅・商業・工業・オフィスの順の、需要の内訳。寄与の合計がその区画の需要である。 */
  demandFactors: DemandFactor[][];
};

/** 需要への寄与 1 つ。kind は chizu-core の DemandFactorKind の値、value は需要に足される量。 */
export type DemandFactor = { kind: number; value: number };

/**
 * 区画の種類ごとに、要因の数と `[kind, value]` の対が続く並びを読む。
 * 形が合わない並び（内訳のない古い形を含む）は、内訳を空にする。
 */
function parseDemandFactors(stats: number[]): DemandFactor[][] {
  const none = (): DemandFactor[][] => Array.from({ length: ZONE_COUNT }, () => []);
  if (!validCityStats(stats)) {
    return none();
  }
  let at = CITY_STATS_LENGTH;
  return none().map(() => {
    const count = stats[at] ?? 0;
    const factors: DemandFactor[] = [];
    for (let i = 0; i < count; i++) {
      factors.push({ kind: stats[at + 1 + 2 * i] ?? 0, value: stats[at + 2 + 2 * i] ?? 0 });
    }
    at += 1 + 2 * count;
    return factors;
  });
}

export function parseCityStats(stats: number[]): CityStats {
  const at = (i: number) => stats[i] ?? 0;
  return {
    demandFactors: parseDemandFactors(stats),
    buildings: at(0),
    households: at(1),
    workplaces: at(2),
    demand: [at(3), at(4), at(5), at(6)],
    power: at(7),
    water: at(8),
    utilityDemand: at(9),
    powerShort: at(10),
    waterShort: at(11),
    powerIsolated: at(12),
    waterIsolated: at(13),
    powerGap: at(14),
    waterGap: at(15),
    mainPower: at(16),
    mainWater: at(17),
    mainDemand: at(18),
    powerOthers: at(19),
    waterOthers: at(20),
    powerPeople: at(21),
    waterPeople: at(22),
    peopleKnown: at(23) === 1,
    powerFacilityPeople: at(24),
    waterFacilityPeople: at(25),
    mainNetwork: at(26),
    powerTightOthers: at(27),
    waterTightOthers: at(28),
    homeDemand: { low: at(29), high: at(30) },
  };
}

/** 需要を棒の長さ（-1〜1）に直す。この値で棒が端まで届く。 */
export const DEMAND_FULL_SCALE = 100;

export function demandBar(value: number): number {
  return Math.max(-1, Math.min(1, value / DEMAND_FULL_SCALE));
}

/** 棒が絵の上か下へ伸びる、いちばん長い長さと、絵の高さ（ピクセル）。index.html の #demand とそろえる。 */
export const BAR_MAX_PX = 36;
export const TILE_PX = 28;
/** 棒と絵のすき間（ピクセル）。 */
export const BAR_GAP_PX = 2;

/**
 * 余りを見る網ごとの供給量と需要。建物がある街では主の網の値で、ほかの網の分は足さない。
 * 建物がまだないうちは主の網がないので、施設の供給量の合計を出す。
 */
function mainView(stats: CityStats) {
  const hasMain = stats.mainDemand > 0;
  return {
    power: hasMain ? stats.mainPower : stats.power,
    water: hasMain ? stats.mainWater : stats.water,
    demand: hasMain ? stats.mainDemand : stats.utilityDemand,
    powerOthers: hasMain ? stats.powerOthers : 0,
    waterOthers: hasMain ? stats.waterOthers : 0,
  };
}

/** 余りが住民の何人分かの言い方。余りは 10 人の位に切り捨て、足りない人数は 10 人の位に切り上げて「約」を付ける。 */
export function formatPeople(people: number): string {
  const n = (v: number) => v.toLocaleString("ja-JP");
  if (people < 0) {
    // 足りない人数は多めに数える（中核と同じ向き）ので、10 人の位で切り上げる
    const short = -people;
    return `約 ${n(short >= 100 ? Math.ceil(short / 10) * 10 : short)} 人分足りない`;
  }
  return `あと 約 ${n(people >= 100 ? Math.floor(people / 10) * 10 : people)} 人分`;
}

/** 電気と水道の、需要の伸びから見積もった、余りが尽きるまで。 */
export type UtilityTrends = { power: HeadroomTrend | null; water: HeadroomTrend | null };

/** メーターの状態。none は、施設も建物もまだない街である。 */
export type UtilityLevel = "ok" | "low" | "bad" | "none";

/** 主の網とつながっていない道路網のうち、足りないか余りが少ないものの数。 */
export type OtherNetworks = { count: number; level: "low" | "bad" };

/** 電気か水道のメーター 1 つ。level と used は主の網のものである。text は、絵と数字だけで出しているものを文にした説明である。 */
export type UtilityMeter = {
  level: UtilityLevel;
  /** 供給量のうち使っている割合（0〜1）。 */
  used: number;
  /** 人の絵に添える、余りか不足の人数。住民がいなくて決まらないときは「–」。 */
  people: string;
  /** 時計の絵に添える、足りなくなるまでの時間。減っていなければ null。 */
  until: string | null;
  /** 道路の絵に添える、困っているほかの道路網。なければ null。 */
  others: OtherNetworks | null;
  text: string;
};

/** 余りの人数を、符号を付けた数だけで出す。丸め方は formatPeople と同じ。 */
export function signedPeople(people: number): string {
  const size = Math.abs(people);
  const round = people < 0 ? Math.ceil : Math.floor;
  const shown = size >= 100 ? round(size / 10) * 10 : size;
  return `${people < 0 ? "−" : "+"}${shown.toLocaleString("ja-JP")}`;
}

/** 尽きるまでの時間を、時計の絵に添える短い形にする。 */
function shortUntil(text: string): string {
  return text.startsWith("1 時間も") ? "<1 時間" : text.replace(/^約 |で$/g, "");
}

/** 電気と水道のメーター。主の網の供給量と需要で見て、ほかの道路網の困りごとは数で添える。 */
export function utilityMeters(
  stats: CityStats,
  trends: UtilityTrends,
  unsupplied: number,
): { power: UtilityMeter; water: UtilityMeter } {
  const m = mainView(stats);
  const n = (v: number) => v.toLocaleString("ja-JP");
  const meter = (
    name: string,
    facility: string,
    supply: number,
    people: number,
    onePeople: number,
    trend: HeadroomTrend | null,
    shortNetworks: number,
    tightOthers: number,
    otherNetworks: number,
  ): UtilityMeter => {
    if (supply <= 0 && m.demand <= 0) {
      return {
        level: "none",
        used: 0,
        people: "–",
        until: null,
        others: null,
        text: `${facility}がまだない`,
      };
    }
    const mainShort = m.demand > supply;
    // 建った直後の、届き方が決まる前の建物を不足に数えない（utilityShortage と同じ）
    const othersShort = unsupplied > 0 ? shortNetworks - (mainShort ? 1 : 0) : 0;
    const low = (supply - m.demand) * 100 < supply * LOW_HEADROOM_PERCENT;
    const parts = [`${name}：供給 ${n(supply)}、需要 ${n(m.demand)}`];
    if (stats.peopleKnown) {
      parts.push(formatPeople(people));
    }
    let until: string | null = null;
    if (stats.peopleKnown && onePeople > 0 && trend?.kind === "shrinking") {
      until = formatTimeUntilOut(trend.ticksUntilOut);
      const each = n(onePeople >= 100 ? Math.floor(onePeople / 10) * 10 : onePeople);
      parts.push(`このペースだと ${until}足りなくなる`, `${facility} 1 基で 約 ${each} 人分`);
    }
    let others: OtherNetworks | null = null;
    if (othersShort > 0) {
      others = { count: othersShort, level: "bad" };
      parts.push(`ほかの道路網 ${n(othersShort)} つで足りない`);
    } else if (tightOthers > 0) {
      others = { count: tightOthers, level: "low" };
      parts.push(`ほかの道路網 ${n(tightOthers)} つで余りが少ない`);
    } else if (otherNetworks > 0) {
      parts.push(`つながっていない道路網がほかに ${n(otherNetworks)} つ`);
    }
    return {
      level: mainShort ? "bad" : low ? "low" : "ok",
      used: supply <= 0 ? 1 : Math.min(1, m.demand / supply),
      people: stats.peopleKnown ? signedPeople(people) : "–",
      until: until === null ? null : shortUntil(until),
      others,
      text: parts.join("。"),
    };
  };
  return {
    power: meter(
      "電気",
      "発電所",
      m.power,
      stats.powerPeople,
      stats.powerFacilityPeople,
      trends.power,
      stats.powerShort,
      stats.powerTightOthers,
      m.powerOthers,
    ),
    water: meter(
      "水道",
      "浄水場",
      m.water,
      stats.waterPeople,
      stats.waterFacilityPeople,
      trends.water,
      stats.waterShort,
      stats.waterTightOthers,
      m.waterOthers,
    ),
  };
}

/** 主の網の需要の控え。renderCityStats が足していく。電気と水道で同じ値である。 */
let demandSeries: DemandSample[] = [];

/** 控えを捨てる。 */
export function resetUtilityTrends(): void {
  demandSeries = [];
}

/**
 * 控えに足して、いまの減り方を返す。1 日前の同じ時刻からの需要の伸びで見積もるので、
 * 街が 1 日たつまでと、読み込みなどで控えを捨てた直後の 1 日は null である。
 * tick は Worker の tick である。
 */
export function trackUtilityTrends(stats: CityStats, tick: number): UtilityTrends {
  const m = mainView(stats);
  demandSeries = pushDemandSample(demandSeries, tick, m.demand, stats.mainNetwork);
  return {
    power: demandTrend(demandSeries, tick, m.demand, m.power - m.demand, stats.mainNetwork),
    water: demandTrend(demandSeries, tick, m.demand, m.water - m.demand, stats.mainNetwork),
  };
}

/** 足りないときの手の言い方。改良がまだ使えない街では、施設を足すことだけを勧める。 */
const fixVerb = (canUpgrade: boolean) => (canUpgrade ? "を足すか、改良する" : "を足す");

/**
 * 電気か水道が届いていない建物の数と、その理由。足りているときは null。
 * 建物が建った直後は、届き方が決まる前の建物が数に入る。理由がないうちは知らせない。
 */
export type UtilityShortage = { headline: string; reasons: string[] };

export function utilityShortage(
  stats: CityStats,
  unsupplied: number,
  canUpgrade = false,
): UtilityShortage | null {
  const verb = fixVerb(canUpgrade);
  if (unsupplied <= 0) {
    return null;
  }
  const n = (v: number) => v.toLocaleString("ja-JP");
  const reasons: string[] = [];
  const add = (name: string, facility: string, gap: number, isolated: number) => {
    if (gap > 0) {
      reasons.push(`${name}が ${n(gap)} 足りない。${facility}${verb}`);
    }
    if (isolated > 0) {
      reasons.push(
        `${facility}につながっていない道路網が ${n(isolated)} つある。${facility}を置くか、道路でつなぐ`,
      );
    }
  };
  add("電気", "発電所", stats.powerGap, stats.powerIsolated);
  add("水道", "浄水場", stats.waterGap, stats.waterIsolated);
  if (reasons.length === 0) {
    return null;
  }
  return {
    headline: `電気か水道が届いていない建物が ${n(unsupplied)} 棟ある`,
    reasons,
  };
}

/** 余りがこの割合（%）を切ったら、足りなくなる前に知らせる。 */
export const LOW_HEADROOM_PERCENT = 10;

/**
 * 届いていない建物がまだないが、電気か水道の余りが少なくなっているときの知らせ。余裕があるときは null。
 * 余りは主の網の供給量と需要で見る。ほかの網にある施設の分は足さない。
 */
export function utilityLowHeadroom(stats: CityStats, canUpgrade = false): UtilityShortage | null {
  const verb = fixVerb(canUpgrade);
  const reasons: string[] = [];
  const m = mainView(stats);
  // 成長は電気と水道の少ないほうで決まるので、片方が尽きていれば、もう片方の行では「鈍っている」と言わない
  const stopped = m.demand > 0 && Math.min(m.power, m.water) <= m.demand;
  const slow = stopped ? "になった" : "になり、街の成長が鈍っている";
  const add = (
    name: string,
    facility: string,
    supply: number,
    people: number,
    tightOthers: number,
  ) => {
    if (tightOthers > 0) {
      reasons.push(
        `主な道路網とつながっていない道路網のうち ${tightOthers.toLocaleString("ja-JP")} つで、${name}の余りが少ないか尽きている。その道路網に${facility}を足す`,
      );
    }
    if (supply <= 0 || m.demand > supply) {
      return;
    }
    const left = Math.floor(((supply - m.demand) * 100) / supply);
    if (left < LOW_HEADROOM_PERCENT) {
      const rest = stats.peopleKnown ? `（${formatPeople(people)}）` : "";
      // 中核は、余りが 1 割を切ると新築と段階の上昇を間引き、尽きると止める
      reasons.push(
        m.demand >= supply
          ? `${name}の余りがなくなり、街の成長が止まっている。${facility}${verb}`
          : `${name}の余りが ${left}% ${slow}${rest}。${facility}${verb}用意をする`,
      );
    }
  };
  add("電気", "発電所", m.power, stats.powerPeople, stats.powerTightOthers);
  add("水道", "浄水場", m.water, stats.waterPeople, stats.waterTightOthers);
  if (reasons.length === 0) {
    return null;
  }
  return { headline: "電気か水道の余りが少なくなっている", reasons };
}

/** 主な道路網で、施設の種類（発電所が 1、浄水場が 2）の資源が、足りないか余りが少ないか。 */
export function mainRunsLow(stats: CityStats, kind: number): boolean {
  const m = mainView(stats);
  const supply = kind === 1 ? m.power : m.water;
  return m.demand > 0 && (supply - m.demand) * 100 < supply * LOW_HEADROOM_PERCENT;
}

/** 足りない知らせと、足りていないほうの余りの知らせを並べる。どちらもなければ null。 */
export function utilityNotice(
  stats: CityStats,
  shortage: UtilityShortage | null,
  canUpgrade = false,
): UtilityShortage | null {
  const low = utilityLowHeadroom(stats, canUpgrade);
  if (shortage !== null && low !== null) {
    return { headline: shortage.headline, reasons: [...shortage.reasons, ...low.reasons] };
  }
  return shortage ?? low;
}

export type BarLayout = { value: number; top: number; height: number };

/** 住宅・商業・工業・オフィスの順の棒の位置。正の需要は絵の上へ、負の需要は絵の下へ伸ばす。 */
export function demandBars(stats: CityStats): BarLayout[] {
  return stats.demand.map((value) => {
    const v = demandBar(value);
    const height = Math.abs(v) * BAR_MAX_PX;
    return {
      value,
      top: v >= 0 ? BAR_MAX_PX - height : BAR_MAX_PX + TILE_PX + 2 * BAR_GAP_PX,
      height,
    };
  });
}

/** 上の帯の需要のボタンの、読み上げと指したときの説明の文。 */
export function demandSummary(stats: CityStats): string {
  const zones = ZONE_NAMES.map(
    (name, i) => `${name} ${(stats.demand[i] ?? 0).toLocaleString("ja-JP")}`,
  );
  return `需要：${zones.join("、")}（正なら足りない）`;
}

/** 住宅・商業・工業・オフィスの順の、区画の名前。 */
export const ZONE_NAMES = ["住宅", "商業", "工業", "オフィス"] as const;

/** chizu-core の DemandFactorKind の値。Rust から書き出した city-stats-layout.json の表である。 */
const KIND = FACTOR_KIND;

/**
 * 要因の言い方。寄与の符号で意味が変わる要因（幸福度、税）は言い方を変え、
 * それ以外は符号に関係のない言い方にする（正のときも負のときも同じ文で読める）。
 * 区画の種類（0 住宅、1 商業、2 工業、3 オフィス）によって、同じ要因でも指すものが違う。
 */
export function factorLabel(zone: number, kind: number, value: number): string {
  const positive = value > 0;
  switch (kind) {
    case KIND.base:
      return "基本の需要";
    case KIND.vacantJobs:
      return "空いている職場が多い";
    case KIND.happiness:
      return positive ? "幸福度が高い" : "幸福度が低い";
    case KIND.tax:
      if (zone === 0) {
        return positive ? "税が低い" : "税が高い";
      }
      return positive ? "税が低く、職場を増やしやすい" : "税が高く、職場を増やしにくい";
    case KIND.vacantHomes:
      return "空き家が多い";
    case KIND.jobless:
      return "職のない住民が多い";
    case KIND.shoppers:
      return "住民の買い物に職場が要る";
    case KIND.workers:
      return "働く年齢の住民に職場が要る";
    case KIND.existing:
      return `いまの${ZONE_NAMES[zone] ?? ""}の職場`;
    case KIND.schooling:
      return "学校が足りず、オフィスの働き手が少ない";
    default:
      return "そのほか";
  }
}

export type FactorLine = { label: string; value: number };

/** 寄与が 0 の要因を除き、寄与の絶対値の大きい順に並べる。同じ大きさなら正を先にする。 */
export function demandFactorLines(stats: CityStats, zone: number): FactorLine[] {
  return (stats.demandFactors[zone] ?? [])
    .filter((f) => f.value !== 0)
    .map((f) => ({ label: factorLabel(zone, f.kind, f.value), value: f.value }))
    .sort((a, b) => Math.abs(b.value) - Math.abs(a.value) || b.value - a.value);
}

/** 区画の種類ごとの、塗る道具の名前と絵。 */
const ZONE_TOOLS = [
  { tool: "zone-Residential", icon: "#i-home", color: "#a7c18e" },
  { tool: "zone-Commercial", icon: "#i-shop", color: "#91a9d4" },
  { tool: "zone-Industrial", icon: "#i-factory", color: "#c0a462" },
  { tool: "zone-Office", icon: "#i-office", color: "#84bbc1" },
] as const;

/** 内訳の欄に出す、塗るボタン。`value` があれば、その区画だけの需要を添える。`wanted` なら勧める印を付ける。 */
export type PaintButton = {
  tool: string;
  name: string;
  text: string;
  value: number | null;
  wanted: boolean;
  /** 区画の絵と違う絵にするとき。 */
  icon?: string;
};

/**
 * 区画の種類ごとの、塗るボタン。住宅は低密度と高密度を選べるようにし、需要の大きいほうに印を付ける。
 * 押すあいだに入れ替わらないよう、並びは需要で変えない。
 */
export function paintButtons(stats: CityStats, zone: number): PaintButton[] {
  const tool = ZONE_TOOLS[zone]?.tool;
  if (tool === undefined) {
    return [];
  }
  if (zone !== 0) {
    return [
      { tool, name: `${ZONE_NAMES[zone]}の区画を塗る`, text: "塗る", value: null, wanted: false },
    ];
  }
  const { low, high } = stats.homeDemand;
  const button = (tool: string, text: string, value: number, other: number) => ({
    tool,
    name: `${text}の住宅の区画を塗る（需要 ${formatSigned(value)}）`,
    text,
    value,
    wanted: value > 0 && value > other,
  });
  return [
    button("zone-ResidentialLow", "低密度", low, high),
    { ...button("zone-Residential", "高密度", high, low), icon: "#i-office" },
  ];
}

let latestStats: CityStats | null = null;
/** 内訳を出している区画。出していなければ null。 */
let openZone: number | null = null;

function formatSigned(value: number): string {
  return value > 0 ? `+${value.toLocaleString("ja-JP")}` : value.toLocaleString("ja-JP");
}

const demandButtons = () => document.querySelectorAll<HTMLElement>("#demand button");

const paintElements = () =>
  document.querySelectorAll<HTMLElement>("#demand-paint, #demand-paint-more");

/** 内訳の欄を、いま出す区画に合わせて作り直す。出す区画がなければ隠す。 */
function renderFactors(): void {
  const panel = document.querySelector<HTMLElement>("#demand-factors");
  const list = panel?.querySelector("ul");
  if (panel === null || list === null || list === undefined) {
    return;
  }
  demandButtons().forEach((button, i) => {
    button.setAttribute("aria-expanded", String(openZone === i));
  });
  panel.hidden = openZone === null || latestStats === null;
  if (openZone === null || latestStats === null) {
    return;
  }
  panel.dataset.zone = String(openZone);
  const lines = demandFactorLines(latestStats, openZone);
  const widest = Math.max(1, ...lines.map((l) => Math.abs(l.value)));
  list.replaceChildren(
    ...lines.map((l) => effectRow(l.label, l.value / widest, formatSigned(l.value))),
  );
  // 塗るボタンは、押しているあいだに作り直すと押したことにならないので、中身だけを替える
  const zone = ZONE_TOOLS[openZone];
  const buttons = paintButtons(latestStats, openZone);
  paintElements().forEach((el, i) => {
    const button = buttons[i];
    el.hidden = button === undefined;
    if (button === undefined || zone === undefined) {
      return;
    }
    el.dataset.paint = button.tool;
    el.dataset.wanted = String(button.wanted);
    el.setAttribute("aria-label", button.name);
    el.style.setProperty("--c", zone.color);
    el.querySelector("use")?.setAttribute("href", button.icon ?? zone.icon);
    const text = el.querySelector("[data-paint-text]");
    if (text !== null) {
      text.textContent =
        button.value === null ? button.text : `${button.text} ${formatSigned(button.value)}`;
    }
  });
}

/** 需要の棒を押すと、その区画の内訳と塗るボタンが出るようにする。もう一度押すと隠れる。 */
export function setupDemandFactors(): void {
  demandButtons().forEach((button, i) => {
    button.addEventListener("click", () => {
      openZone = openZone === i ? null : i;
      renderFactors();
    });
  });
  for (const el of paintElements()) {
    el.addEventListener("click", () => {
      document.querySelector<HTMLElement>(`button[data-tool="${el.dataset.paint}"]`)?.click();
    });
  }
}

/** 知らせの状態。どの理由が出ているか（電気か水道か、足りないか、孤立した網か、余りが少ないか）で決め、数は入れない。 */
export function utilityKey(reasons: string[], short: boolean): string {
  return `${short ? "short" : "low"}:${reasons.map((r) => r.replace(/[\d,]+/g, "#")).join("|")}`;
}

/** 電気を街の外から買う政策を勧める文。知らせの絵のボタン（notice-look.ts）も、この文で決める。 */
export const BUY_POWER_REASON = "電気は、政策を入れれば街の外からすぐに買える";

/**
 * 電気と水道の知らせ。通知センターに渡す。件数は揺れるので、key は足りないか余りが少ないかだけで決める。
 * `canBuyPower` は、足りない電気を街の外から買う政策を、いま入れれば効くか。
 */
export function utilityNotices(
  stats: CityStats,
  unsupplied: number,
  canUpgrade: boolean,
  canBuyPower: boolean,
): Notice[] {
  const shortage = utilityShortage(stats, unsupplied, canUpgrade);
  const shown = utilityNotice(stats, shortage, canUpgrade);
  if (shown === null) {
    return [];
  }
  const buys = canBuyPower && shortage !== null && stats.powerGap > 0;
  const reasons = [...shown.reasons, ...(buys ? [BUY_POWER_REASON] : [])];
  return [
    {
      // 買えるかは収支の値が届いてから分かるので、key に入れると、同じ不足で知らせが 2 度出る
      id: "utility",
      key: utilityKey(shown.reasons, shortage !== null),
      headline: shown.headline,
      details: reasons,
      jump: null,
    },
  ];
}

function renderUtility(selector: string, meter: UtilityMeter): void {
  const root = document.querySelector<HTMLElement>(selector);
  const people = root?.querySelector("[data-people]");
  const until = root?.querySelector<HTMLElement>("[data-until]");
  const others = root?.querySelector<HTMLElement>("[data-others]");
  if (!root || !people || !until || !others) {
    return;
  }
  root.dataset.level = meter.level;
  root.style.setProperty("--v", meter.used.toFixed(3));
  root.title = meter.text;
  root.setAttribute("aria-label", meter.text);
  people.textContent = meter.people;
  until.hidden = meter.until === null;
  const time = until.querySelector("span");
  if (time !== null) {
    time.textContent = meter.until;
  }
  others.hidden = meter.others === null;
  others.dataset.level = meter.others?.level;
  const count = others.querySelector("span");
  if (count !== null) {
    count.textContent = String(meter.others?.count ?? 0);
  }
}

export function renderCityStats(stats: CityStats, unsupplied = 0, tick = 0): void {
  latestStats = stats;
  renderFactors();
  const numbers = document.querySelector<HTMLElement>("#city-numbers");
  if (numbers !== null) {
    for (const key of ["buildings", "households", "workplaces"] as const) {
      const el = numbers.querySelector(`[data-number="${key}"]`);
      if (el !== null) {
        el.textContent = stats[key].toLocaleString("ja-JP");
      }
    }
    const n = (v: number) => v.toLocaleString("ja-JP");
    numbers.setAttribute(
      "aria-label",
      `建物 ${n(stats.buildings)} 棟、住める世帯 ${n(stats.households)}、職場の枠 ${n(stats.workplaces)}`,
    );
    // test:wasm が読む
    numbers.dataset.buildings = String(stats.buildings);
  }
  const meters = utilityMeters(stats, trackUtilityTrends(stats, tick), unsupplied);
  renderUtility("#utility-power", meters.power);
  renderUtility("#utility-water", meters.water);
  const mini = document.querySelector<HTMLElement>("#hud-demand");
  if (mini !== null) {
    const summary = demandSummary(stats);
    mini.title = summary;
    mini.setAttribute("aria-label", summary);
    mini.querySelectorAll<HTMLElement>(".mini-bars > span").forEach((bar, i) => {
      bar.style.setProperty("--v", demandBar(stats.demand[i] ?? 0).toFixed(3));
    });
  }
  const layouts = demandBars(stats);
  demandButtons().forEach((button, i) => {
    const layout = layouts[i];
    const bar = button.querySelector<HTMLElement>(".bar");
    if (layout === undefined || bar === null) {
      return;
    }
    bar.style.height = `${layout.height}px`;
    bar.style.top = `${layout.top}px`;
    bar.dataset.sign = layout.value < 0 ? "minus" : "plus";
    bar.dataset.demand = String(layout.value);
    const state = layout.value > 0 ? "足りない" : layout.value < 0 ? "余っている" : "足りている";
    const text = `${ZONE_NAMES[i]}：${state}（需要 ${formatSigned(layout.value)}）`;
    button.title = text;
    button.setAttribute("aria-label", text);
  });
}
