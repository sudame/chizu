// 幸福度が下がっている理由。chizu-wasm の happiness_causes を読み、1 日前からの動きと合わせて行にする。
// 1 日前の値は画面だけの控えで、状態には入れない。

import { HAPPINESS_CAUSE } from "./protocol/city-stats.ts";
import { TICKS_PER_DAY } from "./utility-trend.ts";

export type HappinessCauseName = keyof typeof HAPPINESS_CAUSE;

/** 1 つの理由が街の幸福度の平均を動かしている点（負なら下げている）と、当てはまる住民の数。 */
export type CauseEffect = { effect: number; citizens: number };

export type HappinessCauses = {
  /** 家のある住民の数。 */
  housed: number;
  /** 通勤の長い住民の、通勤の時間の平均（時計の分）。いなければ null。 */
  commuteMinutes: number | null;
  causes: Record<HappinessCauseName, CauseEffect>;
};

export function parseHappinessCauses(values: readonly number[]): HappinessCauses {
  const minutes = values[1] ?? -1;
  const causes = Object.fromEntries(
    Object.entries(HAPPINESS_CAUSE).map(([name, i]) => [
      name,
      { effect: 0 - (values[2 + 2 * i] ?? 0), citizens: values[3 + 2 * i] ?? 0 },
    ]),
  ) as Record<HappinessCauseName, CauseEffect>;
  return {
    housed: values[0] ?? 0,
    commuteMinutes: minutes < 0 ? null : minutes,
    causes,
  };
}

/** 幸福度の 6 つの点の名前。overview の内訳と同じ順。 */
export type HappinessPartName =
  | "commute"
  | "services"
  | "parking"
  | "wealth"
  | "environment"
  | "public";

/** 点ごとの理由。 */
const CAUSES_OF: Record<HappinessPartName, readonly HappinessCauseName[]> = {
  commute: ["longCommute"],
  services: ["noPower", "noWater"],
  parking: ["carless", "farParking", "parkingFee"],
  wealth: ["jobless", "notWorkingAge", "lowSavings", "tax", "crampedHome", "highRent"],
  environment: ["littleGreen", "noise", "pollution"],
  public: ["littleHealthcare", "littleGarbage", "littleEducation", "littleFire", "littlePolice"],
};

function causeLabel(name: HappinessCauseName, c: HappinessCauses): string {
  switch (name) {
    case "longCommute":
      return c.commuteMinutes === null
        ? "通勤が長い"
        : `通勤が長い（平均 ${Math.round(c.commuteMinutes)} 分）`;
    case "noPower":
      return "電気が届かない";
    case "noWater":
      return "水道が届かない";
    case "carless":
      return "車を持てない";
    case "farParking":
      return "借りた駐車場が遠い";
    case "parkingFee":
      return "駐車場の料金が高い";
    case "jobless":
      return "職がない";
    case "notWorkingAge":
      return "子どもか高齢者";
    case "lowSavings":
      return "世帯の蓄えが少ない";
    case "tax":
      // 基準に戻した税率は、動いた行としてだけ出る
      return Math.abs(c.causes.tax.effect) < SHOWN
        ? "住宅の税率"
        : c.causes.tax.effect > 0
          ? "住宅の税率が低い"
          : "住宅の税率が高い";
    case "littleGreen":
      return "公園の緑が足りない";
    case "noise":
      return "騒音";
    case "pollution":
      return "汚染";
    case "littleHealthcare":
      return "医療が足りない";
    case "littleGarbage":
      return "ゴミ処理が足りない";
    case "littleEducation":
      return "教育が足りない";
    case "littleFire":
      return "消防が足りない";
    case "littlePolice":
      return "警察が足りない";
    case "crampedHome":
      return "子どものいる世帯に集合住宅は手狭";
    case "highRent":
      return "地価が高く、家賃が重い";
  }
}

/**
 * 理由を和らげる手立て。tool は持つ道具（data-tool の名前）、finance は料金と税率を変える収支の欄、
 * jobs は道具のない手立てで、職場の段階が上がること。connect は、道路から切れた施設（facility は種類の値で、発電所が 1、
 * 浄水場が 2）を道路でつなぐこと。すぐに打てる手のない理由は null。
 */
export type CauseFix =
  | { kind: "tool"; tool: string }
  | { kind: "finance" }
  | { kind: "jobs" }
  | { kind: "connect"; facility: number };

const UTILITY_OF: Partial<Record<HappinessCauseName, number>> = { noPower: 1, noWater: 2 };

const FIXES: Partial<Record<HappinessCauseName, CauseFix>> = {
  noPower: { kind: "tool", tool: "service-PowerPlant" },
  noWater: { kind: "tool", tool: "service-WaterPump" },
  carless: { kind: "tool", tool: "service-ParkingLot" },
  farParking: { kind: "tool", tool: "service-ParkingLot" },
  parkingFee: { kind: "finance" },
  lowSavings: { kind: "jobs" },
  tax: { kind: "finance" },
  crampedHome: { kind: "tool", tool: "zone-ResidentialLow" },
  // 1 つの敷地を分け合う集合住宅は、地価の高い所でも家賃が軽い
  highRent: { kind: "tool", tool: "zone-Residential" },
  littleGreen: { kind: "tool", tool: "service-SmallPark" },
  littleHealthcare: { kind: "tool", tool: "service-Clinic" },
  littleGarbage: { kind: "tool", tool: "service-Landfill" },
  littleEducation: { kind: "tool", tool: "service-SmallSchool" },
  littleFire: { kind: "tool", tool: "service-FireHouse" },
  littlePolice: { kind: "tool", tool: "service-PoliceBox" },
};

/**
 * 幸福度を下げている理由の手立て。上げている理由と、もう下げていない理由には出さない。
 * cut は道路から切れている施設の種類の値で、電気や水道はそれをつなぐほうを先に勧める。
 * feeTooHigh は、車を持てない世帯の多くが料金のせいで借りられないとき。駐車場を足しても同じ料金なので、収支へ移す。
 */
export function causeFix(
  name: HappinessCauseName,
  effect: number,
  feeTooHigh = false,
  cut: readonly number[] = [],
): CauseFix | null {
  if (effect > -SHOWN) {
    return null;
  }
  const facility = UTILITY_OF[name];
  if (facility !== undefined && cut.includes(facility)) {
    return { kind: "connect", facility };
  }
  return name === "carless" && feeTooHigh ? { kind: "finance" } : (FIXES[name] ?? null);
}

/** ある時点の理由の控え。 */
export type CauseSample = { tick: number; value: HappinessCauses };

/** 控えを足す間隔（tick）。Worker がゲーム内の 6 時間ごとに送るので、それより細かいものは足さない。 */
const SAMPLE_GAP_TICKS = TICKS_PER_DAY / 4;

/**
 * 控えを足す。同じ 6 時間の区切りの中では、最初の 1 つだけを残すので、1 日前の値は 24〜30 時間前のものになる。
 * 住民のいない街の値は、どれも 0 で比べる意味がないので、控えも捨てて数え直す。
 * 1 日前より古い控えは、1 日前以前でいちばん新しい 1 つだけ残して捨てる。
 * 取り消しで tick が戻ったときは、先の時点の控えだけを捨てる。
 */
export function pushCauseSample(
  samples: readonly CauseSample[],
  tick: number,
  value: HappinessCauses,
): CauseSample[] {
  if (value.housed === 0) {
    return [];
  }
  const series = samples.filter((s) => s.tick <= tick);
  const last = series[series.length - 1];
  if (last === undefined) {
    return [{ tick, value }];
  }
  const slot = (t: number) => Math.floor(t / SAMPLE_GAP_TICKS);
  const all = slot(tick) === slot(last.tick) ? [...series] : [...series, { tick, value }];
  const old = all.filter((s) => s.tick <= tick - TICKS_PER_DAY).length;
  return all.slice(Math.max(0, old - 1));
}

/** 1 日前以前でいちばん新しい控え。街を見始めてからまだ 1 日たっていなければ null。 */
export function causesADayAgo(
  series: readonly CauseSample[],
  tick: number,
): HappinessCauses | null {
  const old = series.filter((s) => s.tick <= tick - TICKS_PER_DAY);
  return old[old.length - 1]?.value ?? null;
}

/** 出しても 0.0 になる動きは、ないものとして扱う。 */
const SHOWN = 0.05;

/** 小数 1 桁の、符号を付けた点。0 になるものは符号を付けない。 */
export function signedPoints(v: number): string {
  const text = Math.abs(v).toFixed(1);
  return Math.abs(v) < SHOWN ? text : `${v < 0 ? "−" : "+"}${text}`;
}

/** 理由 1 つの行。change は 1 日前からの動きで、比べる値がないか、動いていなければ null。 */
export type CauseRow = CauseEffect & {
  name: HappinessCauseName;
  label: string;
  change: number | null;
};

function rowsOf(
  names: readonly HappinessCauseName[],
  now: HappinessCauses,
  before: HappinessCauses | null,
): CauseRow[] {
  return names
    .map((name) => {
      const { effect, citizens } = now.causes[name];
      const moved = before === null ? 0 : effect - before.causes[name].effect;
      const change = Math.abs(moved) < SHOWN ? null : moved;
      return { name, label: causeLabel(name, now), effect, citizens, change };
    })
    .filter((r) => Math.abs(r.effect) >= SHOWN || r.change !== null)
    .sort((a, b) => Math.abs(b.effect) - Math.abs(a.effect));
}

/** 1 つの点の理由を、効きの大きい順に並べる。なくなったばかりの理由も、動いたものとして入れる。 */
export function partCauses(
  part: HappinessPartName,
  now: HappinessCauses,
  before: HappinessCauses | null,
): CauseRow[] {
  return rowsOf(CAUSES_OF[part], now, before);
}

/** 1 つの点が幸福度を動かしている量と、1 日前からの動きの文。点の絵の説明に添える。 */
export function partSummary(
  part: HappinessPartName,
  now: HappinessCauses,
  before: HappinessCauses | null,
): string {
  const sum = (c: HappinessCauses) =>
    CAUSES_OF[part].reduce((s, name) => s + c.causes[name].effect, 0);
  const moved = before === null ? 0 : sum(now) - sum(before);
  const change = Math.abs(moved) < SHOWN ? "" : `（1 日前より ${signedPoints(moved)}）`;
  return `幸福度 ${signedPoints(sum(now))}${change}`;
}

/** 街全体で、幸福度をいちばん下げている理由を count 個まで。 */
export function worstCauses(
  now: HappinessCauses,
  before: HappinessCauses | null,
  count: number,
): CauseRow[] {
  return rowsOf(Object.values(CAUSES_OF).flat(), now, before)
    .filter((r) => r.effect <= -SHOWN)
    .slice(0, count);
}

/** 届いた理由を控え、いまと 1 日前を並べて返す。 */
export class HappinessCauseTracker {
  private series: CauseSample[] = [];
  private now: HappinessCauses | null = null;
  private before: HappinessCauses | null = null;

  observe(values: readonly number[], tick: number): void {
    this.now = parseHappinessCauses(values);
    this.series = pushCauseSample(this.series, tick, this.now);
    this.before = causesADayAgo(this.series, tick);
  }

  /** まだ届いていなければ null。 */
  summary(part: HappinessPartName): string | null {
    return this.now === null ? null : partSummary(part, this.now, this.before);
  }

  /** 点を選んでいればその理由を、いなければ街全体でいちばん下げている理由を返す。まだ届いていなければ空。 */
  rows(part: HappinessPartName | null, count: number): CauseRow[] {
    if (this.now === null) {
      return [];
    }
    return part === null
      ? worstCauses(this.now, this.before, count)
      : partCauses(part, this.now, this.before);
  }
}
