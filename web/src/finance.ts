// 収支のパネル。1 日あたりの差し引きと、収入と支出の内訳を色で分けた 2 本の帯を上に出す。その下に、区画の種類ごとの税収、
// 共同の駐車場の料金の収入、公共交通の運賃の収入、道具の帯と同じまとまりごとの維持費を並べ、税率と駐車場の料金と運賃と、街が借りる額を上げ下げし、街の政策を入れるか切ることができる。
// DOM に触るのは setupFinance だけで、数の読み方と文言は Vitest で確かめられる。

import type { Notice } from "./notice-center.ts";
import { FINANCE_LENGTH, type PolicyName, type ZoneName } from "./protocol/messages.ts";
import { PUBLIC_ICONS, PUBLIC_SERVICES } from "./public-services.ts";
import { POLICIES, POLICY_ICONS } from "./unlocks.ts";

/** 税率は区画の種類ごとに決め、密度では分けない。 */
export type TaxZone = Exclude<ZoneName, "Clear" | "ResidentialLow">;

/** 税率をかける区画の種類。chizu-wasm の finance の並びと同じ。 */
export const TAX_ZONES: { zone: TaxZone; label: string }[] = [
  { zone: "Residential", label: "住宅" },
  { zone: "Commercial", label: "商業" },
  { zone: "Industrial", label: "工業" },
  { zone: "Office", label: "オフィス" },
];

/** ボタン 1 回で動かす税率（‰）。1% である。 */
export const RATE_STEP_PERMILLE = 10;

/** ボタン 1 回で動かす駐車場の料金。 */
export const FEE_STEP = 1;

/** 政策の数が始まる位置。政策ごとに 3 つずつ並ぶ。 */
const POLICIES_AT = 21;

/** 公共サービスの施設の維持費が始まる位置。政策の数のあとにある。 */
const PUBLIC_AT = POLICIES_AT + 3 * POLICIES.length;

/** 住宅の税収のうち、学校で増えた分の位置。公共サービスの維持費のあとにある。 */
const SCHOOLED_AT = PUBLIC_AT + PUBLIC_SERVICES.length;

/** 荷の遅れで減った税収の位置。 */
const LATE_AT = SCHOOLED_AT + 1;

/** 借りている額の位置。借りられる上限と、1 日の利子が続く。 */
const LOAN_AT = LATE_AT + 1;

/** 街の外へ売った電気の収入の位置。 */
const SOLD_AT = LOAN_AT + 3;

/** 借りる額のボタン 1 回で動かす額は、借りられる上限のこの分の 1 である。 */
const LOAN_STEPS = 10;

/** 街の政策 1 つの状態。 */
export type PolicyState = {
  on: boolean;
  /** 入れられるようになる人口。もう入れられるなら 0。 */
  needs: number;
  /** 入れたときの、いまの街での 1 日の費用。 */
  cost: number;
};

/** chizu-wasm の finance を読んだもの。金額はどれも 1 日あたり。 */
export type Finance = {
  /** 税率の上限（‰）。 */
  maxPermille: number;
  /** 住宅・商業・工業・オフィスの順の税率（‰）。 */
  permille: number[];
  /** 同じ順の税収。 */
  taxes: number[];
  /** 住宅の税収のうち、学校で増えた分。taxes に含まれている。 */
  schooledTaxes: number;
  /** 荷の遅れで、店と工場の税収が減った額。taxes は、減ったあとの額である。 */
  lateLoss: number;
  roadUpkeep: number;
  powerUpkeep: number;
  waterUpkeep: number;
  /** 共同の駐車場の維持費。 */
  parkingUpkeep: number;
  /** 鉄道の維持費。駅と、駅の外の線路の分である。 */
  railUpkeep: number;
  /** 公園と名所の維持費。 */
  parkUpkeep: number;
  /** 公共サービスの施設の維持費。並びは PUBLIC_SERVICES と同じ。 */
  publicUpkeep: number[];
  /** 共同の駐車場の料金（借りた枠 1 つあたりの 1 日の額）。 */
  parkingFee: number;
  /** 料金の上限。 */
  maxParkingFee: number;
  /** 料金の収入。 */
  parkingFees: number;
  /** 鉄道の運賃（1 回の乗車の額）。 */
  fare: number;
  /** 運賃の上限。 */
  maxFare: number;
  /** 直近 24 時間の運賃の収入。 */
  fares: number;
  /** 余った電気を街の外へ売った収入。 */
  soldPower: number;
  /** 街の政策。並びは POLICIES と同じ。 */
  policies: PolicyState[];
  /** 街が借りている額。 */
  loan: number;
  /** 借りられる額の上限。 */
  loanLimit: number;
  /** 借りている額の利子。 */
  loanInterest: number;
  income: number;
  expenses: number;
  /** 収入から支出を引いた額。負なら赤字。 */
  net: number;
};

export function parseFinance(values: ArrayLike<number>): Finance | null {
  if (values.length !== FINANCE_LENGTH) {
    return null;
  }
  const at = (i: number) => values[i] ?? 0;
  const taxes = [at(5), at(6), at(7), at(8)];
  const income = taxes.reduce((a, b) => a + b, 0) + at(15) + at(19) + at(SOLD_AT);
  const policies = POLICIES.map((_, i) => {
    const from = POLICIES_AT + 3 * i;
    return { on: at(from) === 1, needs: at(from + 1), cost: at(from + 2) };
  });
  const policyCosts = policies.reduce((sum, p) => sum + (p.on ? p.cost : 0), 0);
  const publicUpkeep = PUBLIC_SERVICES.map((_, i) => at(PUBLIC_AT + i));
  const publicCosts = publicUpkeep.reduce((a, b) => a + b, 0);
  const expenses =
    at(9) +
    at(10) +
    at(11) +
    at(12) +
    at(16) +
    at(20) +
    publicCosts +
    policyCosts +
    at(LOAN_AT + 2);
  return {
    maxPermille: at(0),
    permille: [at(1), at(2), at(3), at(4)],
    taxes,
    schooledTaxes: at(SCHOOLED_AT),
    lateLoss: at(LATE_AT),
    roadUpkeep: at(9),
    powerUpkeep: at(10),
    waterUpkeep: at(11),
    parkingUpkeep: at(12),
    railUpkeep: at(16),
    parkUpkeep: at(20),
    publicUpkeep,
    parkingFee: at(13),
    maxParkingFee: at(14),
    parkingFees: at(15),
    fare: at(17),
    maxFare: at(18),
    fares: at(19),
    soldPower: at(SOLD_AT),
    policies,
    loan: at(LOAN_AT),
    loanLimit: at(LOAN_AT + 1),
    loanInterest: at(LOAN_AT + 2),
    income,
    expenses,
    net: income - expenses,
  };
}

export const isDeficit = (finance: Finance): boolean => finance.net < 0;

/** 桁区切りの金額。 */
export function formatMoney(value: number): string {
  return value.toLocaleString("ja-JP");
}

/**
 * 幅の狭い上の帯に出す額。from 以上の額は「万」か「億」に縮める。
 * 持っているより多く見せないよう、端数は 0 の側へ切り捨てる。
 */
export function compactMoney(value: number, from = 1e6): string {
  const size = Math.abs(value);
  if (size < from) {
    return value.toLocaleString("ja-JP");
  }
  if (size < 1e5) {
    return `${(Math.trunc(value / 1e3) / 10).toLocaleString("ja-JP")}万`;
  }
  return size < 1e8
    ? `${Math.trunc(value / 1e4).toLocaleString("ja-JP")}万`
    : `${(Math.trunc(value / 1e7) / 10).toLocaleString("ja-JP")}億`;
}

/** 符号つきの金額。0 は符号をつけない。 */
export function formatSigned(value: number): string {
  if (value === 0) {
    return "0";
  }
  return value > 0 ? `+${formatMoney(value)}` : formatMoney(value);
}

/** 税率（‰）を % で。1% 刻みなら整数、そうでなければ小数 1 桁。 */
export function formatRate(permille: number): string {
  return permille % 10 === 0 ? `${permille / 10}%` : `${(permille / 10).toFixed(1)}%`;
}

/** 開け閉めの見出しに出す 1 行。赤字のときはそれが分かる文を添える。 */
export function summaryText(finance: Finance | null): string {
  if (finance === null) {
    return "収支";
  }
  const text = `収支 ${formatSigned(finance.net)} / 日`;
  return isDeficit(finance) ? `${text}（赤字）` : text;
}

/**
 * 借金で公共サービスが縮んでいることの知らせ。funding は施設が動く割合（%）。
 * 割合は 1 時間ごとに揺れるので、閉じた知らせは割合が変わっても出し直さない。
 */
export function debtNotices(funding: number): Notice[] {
  if (funding >= 100) {
    return [];
  }
  return [
    {
      id: "debt",
      key: "debt",
      headline: "借金で公共サービスが縮んでいる",
      details: [
        `所持金が足りず、医療や学校などが ${funding}% しか動いていない`,
        "税を上げるか、維持費のかかる施設を減らすか、収支の欄でお金を借りて、所持金を 0 以上に戻す",
      ],
      jump: null,
    },
  ];
}

/** 所持金の横に添える文。赤字でなければ空。 */
export function deficitNote(finance: Finance | null): string {
  return finance !== null && isDeficit(finance) ? `赤字 ${formatSigned(finance.net)} / 日` : "";
}

/** 上の帯の所持金の横に出す、1 日あたりの収支。赤字のときは赤字と分かる文にする。 */
export function balanceNote(finance: Finance | null): string {
  if (finance === null) {
    return "";
  }
  return isDeficit(finance) ? deficitNote(finance) : `${formatSigned(finance.net)} / 日`;
}

/** 税率を 1 刻み動かした値。0 と上限のあいだに収める。 */
export function steppedRate(current: number, direction: 1 | -1, max: number): number {
  return Math.max(0, Math.min(max, current + direction * RATE_STEP_PERMILLE));
}

/** 駐車場の料金を 1 刻み動かした値。0 と上限のあいだに収める。 */
export function steppedFee(current: number, direction: 1 | -1, max: number): number {
  return Math.max(0, Math.min(max, current + direction * FEE_STEP));
}

/** 料金を出す文。 */
export function formatFee(fee: number): string {
  return `${fee} / 台`;
}

export function parkingFeeCommand(fee: number): { kind: "SetParkingFee"; fee: number } {
  return { kind: "SetParkingFee", fee };
}

/** 運賃を出す文。 */
export function formatFare(fare: number): string {
  return `${fare} / 回`;
}

export function fareCommand(fare: number): { kind: "SetFare"; fare: number } {
  return { kind: "SetFare", fare };
}

/**
 * 借りる額を 1 刻み動かした値。0 と上限のあいだに収める。
 * 上限が増えて刻みが変わっても、刻みの倍数にそろえる。least は返せるだけ返したときの額で、それより下げない。
 */
export function steppedLoan(current: number, direction: 1 | -1, limit: number, least = 0): number {
  const step = Math.max(1, Math.round(limit / LOAN_STEPS));
  if (direction === 1) {
    return Math.max(current, Math.min(limit, (Math.floor(current / step) + 1) * step));
  }
  const next = Math.max(0, least, (Math.ceil(current / step) - 1) * step);
  return Math.min(current, next);
}

/** 借り入れの行の下に出す文。借りていれば利率も出す。 */
export function loanNote(finance: Pick<Finance, "loan" | "loanLimit" | "loanInterest">): string {
  const limit = `${formatMoney(finance.loanLimit)} まで借りられる`;
  if (finance.loan === 0) {
    return `${limit}。利子は借りた額の 1 日 3〜10% で、多く借りるほど高い。`;
  }
  const rate = ((finance.loanInterest / finance.loan) * 100).toFixed(1);
  return `${limit}。いまの利子は 1 日 ${rate}%。`;
}

export function loanCommand(amount: number): { kind: "SetLoan"; amount: number } {
  return { kind: "SetLoan", amount };
}

export function taxCommand(
  zone: TaxZone,
  permille: number,
): { kind: "SetTaxRate"; zone: TaxZone; permille: number } {
  return { kind: "SetTaxRate", zone, permille };
}

export function policyCommand(
  policy: PolicyName,
  on: boolean,
): { kind: "SetPolicy"; policy: PolicyName; on: boolean } {
  return { kind: "SetPolicy", policy, on };
}

/** 政策のボタンの文字、押せるか、右に出す費用。まだ使えない政策は、使えるようになる人口を出す。 */
export function policyRow(state: PolicyState): { button: string; enabled: boolean; note: string } {
  if (!state.on && state.needs > 0) {
    return { button: "切", enabled: false, note: `人口 ${formatMoney(state.needs)} から` };
  }
  return { button: state.on ? "入" : "切", enabled: true, note: formatSigned(-state.cost) };
}

/** 足りない電気を街の外から買う政策を、いま入れれば効くか。買える電気がなければ、費用は 0 になる。 */
export function canBuyPower(finance: Finance | null): boolean {
  const state = finance?.policies[POLICIES.findIndex((p) => p.policy === "BuyPower")];
  return state !== undefined && !state.on && state.needs === 0 && state.cost > 0;
}

export type FinanceRow = { label: string; value: string };

/** 税収、駐車場の料金の収入、運賃の収入、維持費の行。税率と料金と運賃の欄は含めない。 */
export function financeRows(finance: Finance): {
  taxes: FinanceRow[];
  parkingFees: FinanceRow;
  fares: FinanceRow;
  expenses: FinanceRow[];
} {
  return {
    taxes: TAX_ZONES.map(({ label }, i) => ({
      label,
      value: formatSigned(finance.taxes[i] ?? 0),
    })),
    parkingFees: { label: "駐車場の料金", value: formatSigned(finance.parkingFees) },
    fares: { label: "公共交通の運賃", value: formatSigned(finance.fares) },
    expenses: [
      { label: "道路の維持費", value: formatSigned(-finance.roadUpkeep) },
      { label: "発電所の維持費", value: formatSigned(-finance.powerUpkeep) },
      { label: "浄水場の維持費", value: formatSigned(-finance.waterUpkeep) },
      { label: "駐車場の維持費", value: formatSigned(-finance.parkingUpkeep) },
      { label: "公共交通の維持費", value: formatSigned(-finance.railUpkeep) },
      { label: "公園と名所の維持費", value: formatSigned(-finance.parkUpkeep) },
      ...PUBLIC_SERVICES.map(({ upkeepLabel }, i) => ({
        label: upkeepLabel,
        value: formatSigned(-(finance.publicUpkeep[i] ?? 0)),
      })),
    ],
  };
}

/**
 * 押した先の税率を、中核が反映するまで覚えておく。
 * 反映前の finance が遅れて届いても表示を戻さず、続けて押したときも古い値から数え直さない。
 */
export class PendingRates {
  private readonly wanted = new Map<TaxZone, number>();

  /** 表示する税率。押した先があればそれ、なければ中核の値。 */
  shown(zone: TaxZone, received: number): number {
    return this.wanted.get(zone) ?? received;
  }

  /** 1 刻み動かした先を覚えて返す。動かせない（端）ときは null。 */
  press(zone: TaxZone, direction: 1 | -1, received: number, max: number): number | null {
    const current = this.shown(zone, received);
    const next = steppedRate(current, direction, max);
    if (next === current) {
      return null;
    }
    this.wanted.set(zone, next);
    return next;
  }

  /** finance が届いた。押した先と一致した区画だけ、反映済みとして忘れる。 */
  receive(permille: readonly number[]): void {
    TAX_ZONES.forEach(({ zone }, i) => {
      if (this.wanted.get(zone) === permille[i]) {
        this.wanted.delete(zone);
      }
    });
  }

  /** 断られたので、押した先をすべて忘れて中核の値に戻す。 */
  reject(): void {
    this.wanted.clear();
  }
}

/** 押した先の駐車場の料金か運賃を、中核が反映するまで覚えておく。考え方は PendingRates と同じ。 */
export class PendingFee {
  private wanted: number | null = null;

  shown(received: number): number {
    return this.wanted ?? received;
  }

  /** 1 刻み動かした先を覚えて返す。動かせない（端）ときは null。 */
  press(direction: 1 | -1, received: number, max: number): number | null {
    const current = this.shown(received);
    const next = steppedFee(current, direction, max);
    if (next === current) {
      return null;
    }
    this.wanted = next;
    return next;
  }

  receive(fee: number): void {
    if (this.wanted === fee) {
      this.wanted = null;
    }
  }

  reject(): void {
    this.wanted = null;
  }
}

/** 押した先の借りる額を、中核が反映するまで覚えておく。考え方は PendingRates と同じ。 */
export class PendingLoan {
  private wanted: number | null = null;

  shown(received: number): number {
    return this.wanted ?? received;
  }

  /** 1 刻み動かした先を覚えて返す。動かせない（端）ときは null。 */
  press(direction: 1 | -1, received: number, limit: number, money: number): number | null {
    const current = this.shown(received);
    const next = steppedLoan(current, direction, limit, received - Math.max(0, money));
    if (next === current) {
      return null;
    }
    this.wanted = next;
    return next;
  }

  receive(loan: number): void {
    if (this.wanted === loan) {
      this.wanted = null;
    }
  }

  reject(): void {
    this.wanted = null;
  }
}

export type FinanceCommand =
  | ReturnType<typeof loanCommand>
  | ReturnType<typeof taxCommand>
  | ReturnType<typeof parkingFeeCommand>
  | ReturnType<typeof fareCommand>
  | ReturnType<typeof policyCommand>;

export type FinancePanel = {
  update(finance: Finance): void;
  /** SetTaxRate、SetParkingFee、SetFare、SetPolicy、SetLoan が断られたときに呼ぶ。 */
  rejected(): void;
};

function make<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  text = "",
  className = "",
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  el.textContent = text;
  if (className !== "") {
    el.className = className;
  }
  return el;
}

const SVG = "http://www.w3.org/2000/svg";
/** 行の頭に置く絵（index.html の symbol の id）。 */
function icon(id: string): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("class", "icon finance-icon");
  svg.setAttribute("aria-hidden", "true");
  const use = document.createElementNS(SVG, "use");
  use.setAttribute("href", `#${id}`);
  svg.append(use);
  return svg;
}

export const TAX_ICONS = ["i-home", "i-shop", "i-factory", "i-office"] as const;
/** 維持費の行の絵。並びは `financeRows` の expenses と同じ。 */
export const EXPENSE_ICONS = [
  "i-road",
  "i-bolt",
  "i-drop",
  "i-parking",
  "i-rail",
  "i-leaf",
  ...PUBLIC_SERVICES.map(({ id }) => PUBLIC_ICONS[id]),
];

/** 帯と行の色。左右に並ぶ色どうしが、色の見え方の違う人にも見分けられる組にしてある。同じものは収入でも支出でも同じ色にする。 */
const COLORS = {
  Residential: "#4f8a2c",
  Commercial: "#3f66b8",
  Industrial: "#a87a00",
  Office: "#0e9fb5",
  road: "#8f3f2f",
  utility: "#d07a00",
  transit: "#7a4fd0",
  park: "#1f9d57",
  service: "#b0306a",
  policy: "#2f8fd8",
  loan: "#5c6670",
} as const;

/** 維持費のまとまり。道具の帯の分け方と絵にそろえる。rows は `financeRows` の expenses の番号。 */
export const EXPENSE_GROUPS: readonly {
  id: "road" | "utility" | "transit" | "park" | "service";
  label: string;
  icon: string;
  rows: readonly number[];
}[] = [
  { id: "road", label: "道路・駐車場", icon: "i-road", rows: [0, 3] },
  { id: "utility", label: "電気・水道", icon: "i-utility", rows: [1, 2] },
  { id: "transit", label: "公共交通", icon: "i-rail", rows: [4] },
  { id: "park", label: "公園・名所", icon: "i-tree", rows: [5] },
  {
    id: "service",
    label: "サービス",
    icon: "i-care",
    rows: PUBLIC_SERVICES.map((_, i) => 6 + i),
  },
];

/** 帯の 1 切れ。amount は 0 以上である。 */
export type Slice = { id: string; label: string; icon: string; color: string; amount: number };

/** 維持費の額。並びは `financeRows` の expenses と同じ。 */
function upkeeps(finance: Finance): number[] {
  return [
    finance.roadUpkeep,
    finance.powerUpkeep,
    finance.waterUpkeep,
    finance.parkingUpkeep,
    finance.railUpkeep,
    finance.parkUpkeep,
    ...finance.publicUpkeep,
  ];
}

/** 収入と支出の内訳。それぞれの合計は finance の income と expenses に等しい。 */
export function breakdown(finance: Finance): { income: Slice[]; expenses: Slice[] } {
  const spending = upkeeps(finance);
  const policies = finance.policies.reduce((sum, p) => sum + (p.on ? p.cost : 0), 0);
  return {
    income: [
      ...TAX_ZONES.map(({ zone, label }, i) => ({
        id: zone,
        label,
        icon: TAX_ICONS[i] ?? "i-coin",
        color: COLORS[zone],
        amount: finance.taxes[i] ?? 0,
      })),
      {
        id: "parking",
        label: "駐車場",
        icon: "i-parking",
        color: COLORS.road,
        amount: finance.parkingFees,
      },
      { id: "fare", label: "運賃", icon: "i-rail", color: COLORS.transit, amount: finance.fares },
      {
        id: "sold-power",
        label: "売った電気",
        icon: "i-bolt",
        color: COLORS.utility,
        amount: finance.soldPower,
      },
    ],
    expenses: [
      ...EXPENSE_GROUPS.map(({ id, label, icon, rows }) => ({
        id,
        label,
        icon,
        color: COLORS[id],
        amount: rows.reduce((sum, i) => sum + (spending[i] ?? 0), 0),
      })),
      { id: "policy", label: "政策", icon: "i-flag", color: COLORS.policy, amount: policies },
      {
        id: "loan",
        label: "利子",
        icon: "i-coin",
        color: COLORS.loan,
        amount: finance.loanInterest,
      },
    ],
  };
}

/** 帯の切れに絵を入れる、いちばん狭い割合。これより狭いと絵がはみ出す。 */
const ICON_SHARE = 0.08;
/** となりとの境の白い線を引く、いちばん狭い割合。これより狭いと、線で色が隠れる。 */
const LINE_SHARE = 0.015;

/** 棒の長さ（0〜1）。いちばん大きい額をいっぱいにする。 */
export function barShare(amount: number, most: number): number {
  return most <= 0 ? 0 : Math.min(1, Math.abs(amount) / most);
}

/** 金額を書き、行の下の棒をその大きさにする。0 の行は薄くする。 */
function showAmount(el: HTMLElement, text: string, amount: number, most: number): void {
  el.textContent = text;
  el.parentElement?.style.setProperty("--v", barShare(amount, most).toFixed(3));
  el.parentElement?.classList.toggle("finance-zero", amount === 0);
}

/**
 * 開け閉めするパネルを組む。税率のボタンは SetTaxRate を、駐車場の料金のボタンは SetParkingFee を、運賃のボタンは
 * SetFare を send に渡す。money は所持金を返す。
 * 返事が届くまでに続けて押しても 1 つ飛ばさないよう、押した先の値を覚えておき、次の finance が届いたら捨てる。
 */
export function setupFinance(
  root: HTMLElement,
  send: (command: FinanceCommand) => void,
  money: () => number,
): FinancePanel {
  const summary = root.querySelector<HTMLElement>("[data-finance-summary]");
  const body = root.querySelector<HTMLElement>("[data-finance-body]");
  if (summary === null || body === null) {
    throw new Error("収支のパネルの要素が足りない");
  }
  let latest: Finance | null = null;
  const pending = new PendingRates();
  const pendingFee = new PendingFee();
  const pendingFare = new PendingFee();

  const taxList = make("div", "", "finance-list");
  const expenseList = make("div", "", "finance-list");
  const rateLabels: HTMLElement[] = [];
  const amounts: HTMLElement[] = [];
  const expenseValues: HTMLElement[] = [];
  const groupValues: HTMLElement[] = [];

  // 学校で増えた分は住宅の税収に入っているので、そのすぐ下に内訳として出す
  const schooled = make("div", "", "finance-row finance-part");
  schooled.style.setProperty("--c", COLORS.Residential);
  schooled.dataset.schooled = "";
  schooled.title =
    "住宅の税収のうち、学校で増えた分。教育が満足に届く家の人は、まったく届かない家の人の 1.5 倍を稼ぐ。";
  const schooledAmount = make("span", "", "finance-amount");
  schooled.append(
    icon("i-school"),
    make("span", "うち学校で増えた分", "finance-name"),
    schooledAmount,
  );
  // 荷の遅れは店と工場の両方の税収を減らすので、どちらの色も付けず、税収の行の最後に出す
  const late = make("div", "", "finance-row finance-part");
  late.dataset.late = "";
  late.title =
    "荷を運ぶトラックが遅れて、商業と工業の税収が減った分。上の税収は、減ったあとの額。荷が 1 時間で着くうちは減らない。道の渋滞を減らすか、店と工場を高速道路の近くに置くと戻る。";
  const lateAmount = make("span", "", "finance-amount");
  late.append(icon("i-truck"), make("span", "荷の遅れの損", "finance-name"), lateAmount);
  TAX_ZONES.forEach(({ zone, label }, i) => {
    const row = make("div", "", "finance-row");
    row.dataset.zone = zone;
    row.style.setProperty("--c", COLORS[zone]);
    const name = make("span", label, "finance-name");
    const minus = make("button", "−");
    const plus = make("button", "＋");
    minus.type = "button";
    plus.type = "button";
    minus.setAttribute("aria-label", `${label}の税率を下げる`);
    plus.setAttribute("aria-label", `${label}の税率を上げる`);
    const rate = make("span", "", "finance-rate");
    const amount = make("span", "", "finance-amount");
    const change = (direction: 1 | -1) => {
      if (latest === null) {
        return;
      }
      const next = pending.press(zone, direction, latest.permille[i] ?? 0, latest.maxPermille);
      if (next === null) {
        return;
      }
      rate.textContent = formatRate(next);
      send(taxCommand(zone, next));
    };
    minus.addEventListener("click", () => change(-1));
    plus.addEventListener("click", () => change(1));
    row.append(icon(TAX_ICONS[i] ?? "i-coin"), name, minus, rate, plus, amount);
    taxList.append(row);
    if (zone === "Residential") {
      taxList.append(schooled);
    }
    if (zone === "Office") {
      taxList.append(late);
    }
    rateLabels.push(rate);
    amounts.push(amount);
  });
  // 欄の高さを抑えるため、料金は税率と同じ並びの最後の行に置く
  const feeRow = make("div", "", "finance-row");
  feeRow.dataset.parkingFee = "";
  feeRow.style.setProperty("--c", COLORS.road);
  feeRow.title =
    "共同の駐車場の、借りた枠 1 台あたりの 1 日の街の料金。駐車場を押して出る欄で自分の料金を決めた駐車場には効かない。世帯は蓄えに応じて 10〜50 まで払い、超えると借りない。借りている世帯も 1 日 1 回の見直しで返す。料金が高いほど、借りている世帯の幸福度が下がる（0 なら下がらない）。";
  const feeMinus = make("button", "−");
  const feePlus = make("button", "＋");
  feeMinus.type = "button";
  feePlus.type = "button";
  feeMinus.setAttribute("aria-label", "駐車場の料金を下げる");
  feePlus.setAttribute("aria-label", "駐車場の料金を上げる");
  const feeLabel = make("span", "", "finance-rate");
  const feeAmount = make("span", "", "finance-amount");
  const changeFee = (direction: 1 | -1) => {
    if (latest === null) {
      return;
    }
    const next = pendingFee.press(direction, latest.parkingFee, latest.maxParkingFee);
    if (next === null) {
      return;
    }
    feeLabel.textContent = formatFee(next);
    send(parkingFeeCommand(next));
  };
  feeMinus.addEventListener("click", () => changeFee(-1));
  feePlus.addEventListener("click", () => changeFee(1));
  feeRow.append(
    icon("i-parking"),
    make("span", "駐車場", "finance-name"),
    feeMinus,
    feeLabel,
    feePlus,
    feeAmount,
  );
  taxList.append(feeRow);
  // 運賃も駐車場の料金と同じ形の行にする
  const fareRow = make("div", "", "finance-row");
  fareRow.dataset.fare = "";
  fareRow.style.setProperty("--c", COLORS.transit);
  fareRow.title =
    "鉄道とバスの 1 回の乗車の街の運賃。路線の一覧で自分の運賃を決めた路線には効かない。乗ったときに所持金に入る。住民は運賃 1 を 6〜24 秒の遠回り（蓄えの少ない世帯ほど重い）と同じに見て、歩きや車と比べて鉄道やバスを選ぶので、高いほど乗る人が減る。";
  const fareMinus = make("button", "−");
  const farePlus = make("button", "＋");
  fareMinus.type = "button";
  farePlus.type = "button";
  fareMinus.setAttribute("aria-label", "運賃を下げる");
  farePlus.setAttribute("aria-label", "運賃を上げる");
  const fareLabel = make("span", "", "finance-rate");
  const fareAmount = make("span", "", "finance-amount");
  const changeFare = (direction: 1 | -1) => {
    if (latest === null) {
      return;
    }
    const next = pendingFare.press(direction, latest.fare, latest.maxFare);
    if (next === null) {
      return;
    }
    fareLabel.textContent = formatFare(next);
    send(fareCommand(next));
  };
  fareMinus.addEventListener("click", () => changeFare(-1));
  farePlus.addEventListener("click", () => changeFare(1));
  fareRow.append(
    icon("i-rail"),
    make("span", "運賃", "finance-name"),
    fareMinus,
    fareLabel,
    farePlus,
    fareAmount,
  );
  taxList.append(fareRow);
  // 余りがない街では何も売れないので、行を出さない
  const soldRow = make("div", "", "finance-row");
  soldRow.dataset.soldPower = "";
  soldRow.style.setProperty("--c", COLORS.utility);
  soldRow.title =
    "発電所の余った電気を、街の外へ 1 あたり 1 日 0.5 で売った収入。街の外につながった道路網の余りだけが、街で使う量と同じ量まで売れる。";
  const soldAmount = make("span", "", "finance-amount");
  soldRow.append(icon("i-bolt"), make("span", "売った電気", "finance-name"), soldAmount);
  taxList.append(soldRow);

  const expenseRow = (tag: "div" | "summary", id: string, label: string, className: string) => {
    const row = make(tag, "", className);
    const value = make("span", "", "finance-amount");
    row.append(icon(id), make("span", label, "finance-name"), value);
    return { row, value };
  };
  for (const { id, label, icon: picture, rows } of EXPENSE_GROUPS) {
    const single = rows.length === 1;
    const head = expenseRow(single ? "div" : "summary", picture, label, "finance-row");
    groupValues.push(head.value);
    const group = single ? head.row : make("details");
    group.dataset.expense = id;
    group.style.setProperty("--c", COLORS[id]);
    if (!single) {
      // 施設の種類ごとの額は、まとまりの行を押すと出る
      group.append(head.row);
      for (const i of rows) {
        const part = expenseRow(
          "div",
          EXPENSE_ICONS[i] ?? "i-coin",
          "",
          "finance-row finance-part",
        );
        expenseValues[i] = part.value;
        group.append(part.row);
      }
    }
    expenseList.append(group);
  }
  const pendingLoan = new PendingLoan();
  const loanList = make("div", "", "finance-list");
  const loanRow = make("div", "", "finance-row");
  loanRow.dataset.loan = "";
  loanRow.style.setProperty("--c", COLORS.loan);
  loanRow.title =
    "街が借りているお金と、1 日の利子。借りるとすぐ所持金が増え、返すと減る。上限は、街の人口が節目に届くと増える。";
  const loanMinus = make("button", "−");
  const loanPlus = make("button", "＋");
  loanMinus.type = "button";
  loanPlus.type = "button";
  loanMinus.setAttribute("aria-label", "お金を返す");
  loanPlus.setAttribute("aria-label", "お金を借りる");
  const loanLabel = make("span", "", "finance-rate");
  const loanAmount = make("span", "", "finance-amount");
  const loanText = make("p", "", "finance-note finance-effect");
  const changeLoan = (direction: 1 | -1) => {
    if (latest === null) {
      return;
    }
    const next = pendingLoan.press(direction, latest.loan, latest.loanLimit, money());
    if (next === null) {
      return;
    }
    loanLabel.textContent = formatMoney(next);
    send(loanCommand(next));
  };
  loanMinus.addEventListener("click", () => changeLoan(-1));
  loanPlus.addEventListener("click", () => changeLoan(1));
  loanRow.append(
    icon("i-coin"),
    make("span", "借金", "finance-name"),
    loanMinus,
    loanLabel,
    loanPlus,
    loanAmount,
  );
  loanList.append(loanRow, loanText);
  const policyList = make("div", "", "finance-list");
  const policyRows = POLICIES.map(({ policy, label, effect }, i) => {
    const row = make("div", "", "finance-row finance-policy");
    row.dataset.policy = policy;
    row.style.setProperty("--c", COLORS.policy);
    row.title =
      policy === "BuyPower"
        ? "費用は、買った電気の量に応じて増える"
        : "費用は、住民の数に応じて増える";
    const button = make("button");
    button.type = "button";
    button.setAttribute("aria-label", `政策「${label}」`);
    const note = make("span", "", "finance-amount");
    button.addEventListener("click", () => {
      const state = latest?.policies[i];
      if (state === undefined) {
        return;
      }
      // 返事が届くまで押せないようにし、続けて押して元に戻ることを防ぐ
      button.disabled = true;
      send(policyCommand(policy, !state.on));
    });
    row.append(icon(POLICY_ICONS[policy]), make("span", label, "finance-name"), note, button);
    policyList.append(row, make("p", `${effect}。`, "finance-note finance-effect"));
    return { row, button, note };
  });
  // 収入と支出を、同じ物差しの 2 本の帯で見比べる。短いほうの帯の余りが、黒字か赤字の大きさになる
  const balance = make("div", "", "finance-balance");
  const side = (sign: "plus" | "minus", name: string) => {
    const row = make("div", "", "finance-side");
    const value = make("span", "", "finance-total");
    const bar = make("div", "", "finance-bar");
    row.append(make("span", name, "finance-sign"), value, bar);
    balance.append(row);
    const slices = new Map<string, HTMLElement>();
    return (total: number, longest: number, parts: Slice[]) => {
      value.textContent = formatSigned(sign === "plus" ? total : -total);
      for (const { id, label, icon: picture, color, amount } of parts) {
        let slice = slices.get(id);
        if (slice === undefined) {
          slice = make("span", "", "finance-slice");
          slice.dataset.slice = id;
          slice.style.setProperty("--c", color);
          slice.append(icon(picture));
          slices.set(id, slice);
          bar.append(slice);
        }
        const share = barShare(amount, longest);
        slice.hidden = amount <= 0;
        slice.title = `${label} ${formatSigned(sign === "plus" ? amount : -amount)}`;
        slice.style.setProperty("--v", share.toFixed(4));
        slice.classList.toggle("narrow", share < ICON_SHARE);
        slice.classList.toggle("thin", share < LINE_SHARE);
      }
    };
  };
  const showIncome = side("plus", "収入");
  const showExpenses = side("minus", "支出");
  body.append(
    balance,
    make("h3", "収入"),
    taxList,
    make("h3", "維持費"),
    expenseList,
    make("h3", "借り入れ"),
    loanList,
    make("h3", "政策"),
    policyList,
    make("p", "1 日あたりの見込み。運賃は直近 24 時間の分。", "finance-note"),
  );

  const render = (finance: Finance) => {
    const rows = financeRows(finance);
    summary.textContent = summaryText(finance);
    const longest = Math.max(finance.income, finance.expenses);
    const parts = breakdown(finance);
    showIncome(finance.income, longest, parts.income);
    showExpenses(finance.expenses, longest, parts.expenses);
    const spending = upkeeps(finance);
    const policies = finance.policies.map((p) => (p.on ? p.cost : 0));
    // 収入の行と支出の行の棒も、同じ物差しで比べられるようにする
    const most = Math.max(...[...parts.income, ...parts.expenses].map((p) => p.amount));
    root.classList.toggle("deficit", isDeficit(finance));
    // test:wasm が読む
    root.dataset.net = String(finance.net);
    root.dataset.income = String(finance.income);
    root.dataset.deficit = String(isDeficit(finance));
    schooled.hidden = finance.schooledTaxes === 0;
    showAmount(schooledAmount, formatSigned(finance.schooledTaxes), finance.schooledTaxes, most);
    late.hidden = finance.lateLoss === 0;
    showAmount(lateAmount, formatSigned(-finance.lateLoss), finance.lateLoss, most);
    TAX_ZONES.forEach(({ zone }, i) => {
      const rate = rateLabels[i];
      if (rate !== undefined) {
        rate.textContent = formatRate(pending.shown(zone, finance.permille[i] ?? 0));
      }
      const amount = amounts[i];
      if (amount !== undefined) {
        showAmount(amount, rows.taxes[i]?.value ?? "", finance.taxes[i] ?? 0, most);
      }
      const row = taxList.querySelector<HTMLElement>(`[data-zone="${zone}"]`);
      if (row !== null) {
        row.dataset.permille = String(finance.permille[i] ?? 0);
        row.dataset.tax = String(finance.taxes[i] ?? 0);
      }
    });
    feeLabel.textContent = formatFee(pendingFee.shown(finance.parkingFee));
    showAmount(feeAmount, rows.parkingFees.value, finance.parkingFees, most);
    feeRow.dataset.parkingFee = String(finance.parkingFee);
    feeRow.dataset.income = String(finance.parkingFees);
    fareLabel.textContent = formatFare(pendingFare.shown(finance.fare));
    showAmount(fareAmount, rows.fares.value, finance.fares, most);
    fareRow.dataset.fare = String(finance.fare);
    fareRow.dataset.income = String(finance.fares);
    soldRow.hidden = finance.soldPower === 0;
    showAmount(soldAmount, formatSigned(finance.soldPower), finance.soldPower, most);
    groupValues.forEach((value, i) => {
      const amount = -(parts.expenses[i]?.amount ?? 0);
      showAmount(value, formatSigned(amount), amount, most);
    });
    rows.expenses.forEach((r, i) => {
      const value = expenseValues[i];
      const label = value?.previousElementSibling;
      if (value !== undefined && label) {
        label.textContent = r.label;
        showAmount(value, r.value, -(spending[i] ?? 0), most);
      }
    });
    loanLabel.textContent = formatMoney(pendingLoan.shown(finance.loan));
    loanText.textContent = loanNote(finance);
    showAmount(loanAmount, formatSigned(-finance.loanInterest), finance.loanInterest, most);
    loanRow.dataset.loan = String(finance.loan);
    policyRows.forEach(({ row, button, note }, i) => {
      const state = finance.policies[i];
      if (state === undefined) {
        return;
      }
      const shown = policyRow(state);
      button.textContent = shown.button;
      button.disabled = !shown.enabled;
      button.setAttribute("aria-pressed", String(state.on));
      if (shown.enabled) {
        showAmount(note, shown.note, -(policies[i] ?? 0), most);
        note.removeAttribute("role");
        note.removeAttribute("aria-label");
      } else {
        // まだ使えない政策は、使えるようになる人口を旗で示す
        note.replaceChildren(icon("i-flag"), icon("i-people"), formatMoney(state.needs));
        note.setAttribute("role", "img");
        note.setAttribute("aria-label", shown.note);
      }
      // 切っているあいだの費用は、差し引きに入っていないので薄くする
      row.classList.toggle("off", !state.on);
    });
  };

  return {
    update(finance) {
      latest = finance;
      pending.receive(finance.permille);
      pendingFee.receive(finance.parkingFee);
      pendingFare.receive(finance.fare);
      pendingLoan.receive(finance.loan);
      render(finance);
    },
    rejected() {
      pending.reject();
      pendingFee.reject();
      pendingFare.reject();
      pendingLoan.reject();
      if (latest !== null) {
        render(latest);
      }
    },
  };
}
