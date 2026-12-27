// 収支のパネル。区画の種類ごとの税収、共同の駐車場の料金の収入、鉄道の運賃の収入、道路と施設と鉄道の維持費、
// 1 日あたりの差し引きを出し、税率と駐車場の料金と運賃を上げ下げし、街の政策を入れるか切ることができる。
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

/** 維持費の行の数。道路、発電所、浄水場、駐車場、鉄道、公園と、公共サービスごとの施設。 */
const EXPENSE_ROWS = 6 + PUBLIC_SERVICES.length;

/** 政策の数が始まる位置。政策ごとに 3 つずつ並ぶ。 */
const POLICIES_AT = 21;

/** 公共サービスの施設の維持費が始まる位置。政策の数のあとにある。 */
const PUBLIC_AT = POLICIES_AT + 3 * POLICIES.length;

/** 住宅の税収のうち、学校で増えた分の位置。公共サービスの維持費のあとにある。 */
const SCHOOLED_AT = PUBLIC_AT + PUBLIC_SERVICES.length;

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
  /** 街の政策。並びは POLICIES と同じ。 */
  policies: PolicyState[];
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
  const income = taxes.reduce((a, b) => a + b, 0) + at(15) + at(19);
  const policies = POLICIES.map((_, i) => {
    const from = POLICIES_AT + 3 * i;
    return { on: at(from) === 1, needs: at(from + 1), cost: at(from + 2) };
  });
  const policyCosts = policies.reduce((sum, p) => sum + (p.on ? p.cost : 0), 0);
  const publicUpkeep = PUBLIC_SERVICES.map((_, i) => at(PUBLIC_AT + i));
  const publicCosts = publicUpkeep.reduce((a, b) => a + b, 0);
  const expenses = at(9) + at(10) + at(11) + at(12) + at(16) + at(20) + publicCosts + policyCosts;
  return {
    maxPermille: at(0),
    permille: [at(1), at(2), at(3), at(4)],
    taxes,
    schooledTaxes: at(SCHOOLED_AT),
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
    policies,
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
        "税を上げるか、維持費のかかる施設を減らして、所持金を 0 以上に戻す",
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

/** 税収、駐車場の料金の収入、運賃の収入、維持費、差し引きの行。税率と料金と運賃の欄は含めない。 */
export function financeRows(finance: Finance): {
  taxes: FinanceRow[];
  parkingFees: FinanceRow;
  fares: FinanceRow;
  expenses: FinanceRow[];
  net: FinanceRow;
} {
  return {
    taxes: TAX_ZONES.map(({ label }, i) => ({
      label,
      value: formatSigned(finance.taxes[i] ?? 0),
    })),
    parkingFees: { label: "駐車場の料金", value: formatSigned(finance.parkingFees) },
    fares: { label: "公共交通の運賃", value: formatSigned(finance.fares) },
    expenses: [
      { label: "道路", value: formatSigned(-finance.roadUpkeep) },
      { label: "発電所", value: formatSigned(-finance.powerUpkeep) },
      { label: "浄水場", value: formatSigned(-finance.waterUpkeep) },
      { label: "駐車場", value: formatSigned(-finance.parkingUpkeep) },
      { label: "公共交通", value: formatSigned(-finance.railUpkeep) },
      { label: "公園と名所", value: formatSigned(-finance.parkUpkeep) },
      ...PUBLIC_SERVICES.map(({ label }, i) => ({
        label,
        value: formatSigned(-(finance.publicUpkeep[i] ?? 0)),
      })),
    ],
    net: { label: "差し引き", value: formatSigned(finance.net) },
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

export type FinanceCommand =
  | ReturnType<typeof taxCommand>
  | ReturnType<typeof parkingFeeCommand>
  | ReturnType<typeof fareCommand>
  | ReturnType<typeof policyCommand>;

export type FinancePanel = {
  update(finance: Finance): void;
  /** SetTaxRate、SetParkingFee、SetFare、SetPolicy が断られたときに呼ぶ。 */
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

/** 棒の長さ（0〜1）。いちばん大きい額をいっぱいにする。 */
export function barShare(amount: number, most: number): number {
  return most <= 0 ? 0 : Math.min(1, Math.abs(amount) / most);
}

/** 金額と、その大きさの棒を書く。0 の行は薄くする。 */
function showAmount(el: HTMLElement, text: string, amount: number, most: number): void {
  el.textContent = text;
  el.style.setProperty("--v", barShare(amount, most).toFixed(3));
  el.dataset.sign = amount < 0 ? "minus" : amount > 0 ? "plus" : "zero";
  el.parentElement?.classList.toggle("finance-zero", amount === 0);
}

/**
 * 開け閉めするパネルを組む。税率のボタンは SetTaxRate を、駐車場の料金のボタンは SetParkingFee を、運賃のボタンは
 * SetFare を send に渡す。
 * 返事が届くまでに続けて押しても 1 つ飛ばさないよう、押した先の値を覚えておき、次の finance が届いたら捨てる。
 */
export function setupFinance(
  root: HTMLElement,
  send: (command: FinanceCommand) => void,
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
  const netRow = make("div", "", "finance-row finance-net");
  const netLabel = make("span");
  const netValue = make("span");
  netRow.append(netLabel, netValue);
  const rateLabels: HTMLElement[] = [];
  const amounts: HTMLElement[] = [];
  const expenseValues: HTMLElement[] = [];

  // 学校で増えた分は住宅の税収に入っているので、そのすぐ下に内訳として出す
  const schooled = make("div", "", "finance-row");
  schooled.dataset.schooled = "";
  schooled.title =
    "住宅の税収のうち、学校で増えた分。教育が満足に届く家の人は、まったく届かない家の人の 1.5 倍を稼ぐ。";
  const schooledAmount = make("span", "", "finance-amount");
  schooled.append(
    icon("i-school"),
    make("span", "うち学校で増えた分", "finance-name"),
    schooledAmount,
  );
  TAX_ZONES.forEach(({ zone, label }, i) => {
    const row = make("div", "", "finance-row");
    row.dataset.zone = zone;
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
    rateLabels.push(rate);
    amounts.push(amount);
  });
  // 欄の高さを抑えるため、料金は税率と同じ並びの最後の行に置く
  const feeRow = make("div", "", "finance-row");
  feeRow.dataset.parkingFee = "";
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
  fareRow.title =
    "鉄道とバスの 1 回の乗車の運賃。乗ったときに所持金に入る。住民は運賃 1 を 6〜24 秒の遠回り（蓄えの少ない世帯ほど重い）と同じに見て、歩きや車と比べて鉄道やバスを選ぶので、高いほど乗る人が減る。";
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

  for (let i = 0; i < EXPENSE_ROWS; i++) {
    const row = make("div", "", "finance-row");
    const label = make("span", "", "finance-name");
    const value = make("span", "", "finance-amount");
    row.append(icon(EXPENSE_ICONS[i] ?? "i-coin"), label, value);
    expenseList.append(row);
    expenseValues.push(value);
  }
  const policyList = make("div", "", "finance-list");
  const policyRows = POLICIES.map(({ policy, label, effect }, i) => {
    const row = make("div", "", "finance-row finance-policy");
    row.dataset.policy = policy;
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
  // 収入と支出を、同じ物差しの 2 本の棒で見比べる
  const balance = make("div", "", "finance-balance");
  const side = (sign: "plus" | "minus", name: string) => {
    const row = make("div", "", "finance-side");
    row.dataset.sign = sign;
    row.title = name;
    const value = make("span");
    row.append(make("span", name, "finance-sign"), make("span", "", "finance-bar"), value);
    balance.append(row);
    return { row, value };
  };
  const incomeSide = side("plus", "収入");
  const expenseSide = side("minus", "支出");
  const expenseTitle = make("h3", "維持費");
  body.append(
    balance,
    make("h3", "収入"),
    taxList,
    expenseTitle,
    expenseList,
    make("h3", "政策"),
    policyList,
    netRow,
    make(
      "p",
      "1 日あたりの見込み。運賃は直近 24 時間の分。政策の費用は住民の数に、電気の買い足しは買った量に応じて増える。",
      "finance-note",
    ),
  );

  const render = (finance: Finance) => {
    const rows = financeRows(finance);
    summary.textContent = summaryText(finance);
    const total = Math.max(finance.income, finance.expenses);
    incomeSide.value.textContent = formatSigned(finance.income);
    incomeSide.row.style.setProperty("--v", barShare(finance.income, total).toFixed(3));
    expenseSide.value.textContent = formatSigned(-finance.expenses);
    expenseSide.row.style.setProperty("--v", barShare(finance.expenses, total).toFixed(3));
    const spending = [
      finance.roadUpkeep,
      finance.powerUpkeep,
      finance.waterUpkeep,
      finance.parkingUpkeep,
      finance.railUpkeep,
      finance.parkUpkeep,
      ...finance.publicUpkeep,
    ];
    // 収入の行と支出の行の棒も、同じ物差しで比べられるようにする
    const policies = finance.policies.map((p) => (p.on ? p.cost : 0));
    const most = Math.max(
      ...finance.taxes,
      finance.parkingFees,
      finance.fares,
      ...spending,
      ...policies,
    );
    root.classList.toggle("deficit", isDeficit(finance));
    // test:wasm が読む
    root.dataset.net = String(finance.net);
    root.dataset.income = String(finance.income);
    root.dataset.deficit = String(isDeficit(finance));
    schooled.hidden = finance.schooledTaxes === 0;
    showAmount(schooledAmount, formatSigned(finance.schooledTaxes), finance.schooledTaxes, most);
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
    rows.expenses.forEach((r, i) => {
      const value = expenseValues[i];
      const label = value?.previousElementSibling;
      if (value !== undefined && label) {
        label.textContent = r.label;
        showAmount(value, r.value, -(spending[i] ?? 0), most);
        // まだ持っていない施設の行は、読む行を減らすために出さない
        if (value.parentElement !== null) {
          value.parentElement.hidden = (spending[i] ?? 0) === 0;
        }
      }
    });
    expenseTitle.hidden = spending.every((amount) => amount === 0);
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
    netLabel.textContent = rows.net.label;
    netValue.textContent = rows.net.value;
  };

  return {
    update(finance) {
      latest = finance;
      pending.receive(finance.permille);
      pendingFee.receive(finance.parkingFee);
      pendingFare.receive(finance.fare);
      render(finance);
    },
    rejected() {
      pending.reject();
      pendingFee.reject();
      pendingFare.reject();
      if (latest !== null) {
        render(latest);
      }
    },
  };
}
