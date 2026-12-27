import { readFileSync } from "node:fs";
import { afterEach, describe, expect, it } from "vitest";
import {
  balanceNote,
  barShare,
  breakdown,
  compactMoney,
  debtNotices,
  deficitNote,
  EXPENSE_GROUPS,
  EXPENSE_ICONS,
  fareCommand,
  financeRows,
  formatFare,
  formatFee,
  formatMoney,
  formatRate,
  formatSigned,
  isDeficit,
  loanCommand,
  loanNote,
  PendingFee,
  PendingLoan,
  PendingRates,
  parkingFeeCommand,
  parseFinance,
  policyCommand,
  policyRow,
  setupFinance,
  steppedFee,
  steppedLoan,
  steppedRate,
  summaryText,
  TAX_ICONS,
  taxCommand,
} from "./finance.ts";
import { noticeLook } from "./notice-look.ts";
import { FINANCE_LENGTH, isWorkerToMain } from "./protocol/messages.ts";
import { POLICY_ICONS } from "./unlocks.ts";

// 税率の上限、税率 4 つ、税収 4 つ、道路、発電所、浄水場、駐車場の維持費、駐車場の料金、料金の上限、料金の収入、公共交通の維持費、
// 運賃、運賃の上限、運賃の収入、公園の維持費。続けて政策ごとに、入れているか、使えるようになる人口、費用。最後に医療、ゴミ処理、教育、消防、警察の維持費、学校で増えた住宅の税、荷の遅れで減った税、借りている額、借りられる上限、利子、街の外へ売った電気の収入
const SAMPLE = [
  300, 100, 120, 100, 0, 1_000, 400, 300, 0, 180, 1_200, 0, 96, 10, 50, 120, 24, 5, 20, 60, 150, 0,
  0, 40, 0, 0, 60, 0, 10_000, 60, 0, 2_500, 0, 0, 5_000, 30, 70, 20, 5, 3, 2, 250, 80, 40_000,
  100_000, 90, 35,
];
/** 切っている政策と、公共サービスの維持費。 */
const NO_POLICIES = Array.from({ length: 26 }, () => 0);
const DEFICIT = [
  300, 100, 100, 100, 100, 0, 0, 0, 0, 180, 1_200, 0, 96, 10, 50, 0, 0, 5, 20, 0, 0, 0, 0, 0, 0, 0,
  0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

describe("parseFinance", () => {
  it("長さの違う配列は読まない", () => {
    expect(parseFinance([])).toBeNull();
    expect(parseFinance(SAMPLE.slice(1))).toBeNull();
  });

  it("収入、支出、差し引きを足し上げる", () => {
    const f = parseFinance(SAMPLE);
    expect(f).toEqual({
      maxPermille: 300,
      permille: [100, 120, 100, 0],
      taxes: [1_000, 400, 300, 0],
      schooledTaxes: 250,
      lateLoss: 80,
      roadUpkeep: 180,
      powerUpkeep: 1_200,
      waterUpkeep: 0,
      parkingUpkeep: 96,
      railUpkeep: 24,
      parkUpkeep: 150,
      publicUpkeep: [70, 20, 5, 3, 2],
      parkingFee: 10,
      maxParkingFee: 50,
      parkingFees: 120,
      fare: 5,
      maxFare: 20,
      fares: 60,
      soldPower: 35,
      policies: [
        { on: false, needs: 0, cost: 40 },
        { on: false, needs: 0, cost: 60 },
        { on: false, needs: 10_000, cost: 60 },
        { on: false, needs: 2_500, cost: 0 },
        { on: false, needs: 5_000, cost: 30 },
      ],
      loan: 40_000,
      loanLimit: 100_000,
      loanInterest: 90,
      income: 1_915,
      // 切っている政策の費用は入れない
      expenses: 1_840,
      net: 75,
    });
  });

  it("入れた政策の費用だけを支出に足す", () => {
    const on = [...SAMPLE];
    on[21] = 1;
    expect(parseFinance(on)?.expenses).toBe(1_880);
    expect(parseFinance(on)?.net).toBe(35);
  });

  it("支出が収入を上回れば赤字", () => {
    const deficit = parseFinance(DEFICIT);
    expect(deficit?.net).toBe(-1_476);
    expect(deficit !== null && isDeficit(deficit)).toBe(true);
    const f = parseFinance(SAMPLE);
    expect(f !== null && isDeficit(f)).toBe(false);
  });
});

describe("借り入れ", () => {
  it("上限の 10 分の 1 ずつ動かし、上限が変わっても刻みの倍数にそろえる", () => {
    expect(steppedLoan(0, 1, 100_000)).toBe(10_000);
    expect(steppedLoan(0, -1, 100_000)).toBe(0);
    expect(steppedLoan(100_000, 1, 100_000)).toBe(100_000);
    expect(steppedLoan(50_000, 1, 120_000)).toBe(60_000);
    expect(steppedLoan(50_000, -1, 120_000)).toBe(48_000);
  });

  it("所持金が 1 刻みに足りなければ、ある分だけ返す", () => {
    const p = new PendingLoan();
    expect(p.press(-1, 200_000, 2_000_000, 150_000)).toBe(50_000);
    // 返事が届く前に続けて押しても、所持金を超えて返さない
    expect(p.press(-1, 200_000, 2_000_000, 150_000)).toBeNull();
    expect(new PendingLoan().press(-1, 200_000, 2_000_000, -10)).toBeNull();
  });

  it("押した先を覚え、断られたら中核の値に戻す", () => {
    const p = new PendingLoan();
    expect(p.press(1, 0, 100_000, 0)).toBe(10_000);
    expect(p.press(1, 0, 100_000, 0)).toBe(20_000);
    p.receive(10_000);
    expect(p.shown(10_000)).toBe(20_000);
    p.reject();
    expect(p.shown(10_000)).toBe(10_000);
    expect(p.press(-1, 0, 100_000, 0)).toBeNull();
  });

  it("借りていなければ利率の幅を、借りていればいまの利率を出す", () => {
    expect(loanNote({ loan: 0, loanLimit: 50_000, loanInterest: 0 })).toContain("3〜10%");
    const note = loanNote({ loan: 100_000, loanLimit: 200_000, loanInterest: 6_500 });
    expect(note).toBe("200,000 まで借りられる。いまの利子は 1 日 6.5%。");
  });

  it("借りる額をまるごと送る", () => {
    expect(loanCommand(30_000)).toEqual({ kind: "SetLoan", amount: 30_000 });
  });
});

describe("政策の行", () => {
  it("入れた政策は費用を、まだ使えない政策は要る人口を出す", () => {
    expect(policyRow({ on: true, needs: 0, cost: 1_240 })).toEqual({
      button: "入",
      enabled: true,
      note: "-1,240",
    });
    expect(policyRow({ on: false, needs: 0, cost: 60 }).button).toBe("切");
    expect(policyRow({ on: false, needs: 10_000, cost: 60 })).toEqual({
      button: "切",
      enabled: false,
      note: "人口 10,000 から",
    });
  });

  it("名前と、入れるか切るかを送る", () => {
    expect(policyCommand("QuietRoads", true)).toEqual({
      kind: "SetPolicy",
      policy: "QuietRoads",
      on: true,
    });
  });
});

describe("文言と数字の整形", () => {
  it("金額に桁区切りと符号をつける", () => {
    expect(formatMoney(1_234_567)).toBe("1,234,567");
    expect(formatSigned(1_380)).toBe("+1,380");
    expect(formatSigned(-1_380)).toBe("-1,380");
    expect(formatSigned(0)).toBe("0");
  });

  it("税率を % で出す", () => {
    expect(formatRate(100)).toBe("10%");
    expect(formatRate(0)).toBe("0%");
    expect(formatRate(300)).toBe("30%");
    expect(formatRate(125)).toBe("12.5%");
  });

  it("見出しと所持金の横の文は、赤字のときだけそれを示す", () => {
    expect(summaryText(null)).toBe("収支");
    const surplus = parseFinance(SAMPLE);
    expect(summaryText(surplus)).toBe("収支 +75 / 日");
    expect(deficitNote(surplus)).toBe("");
    expect(deficitNote(null)).toBe("");
    const deficit = parseFinance(DEFICIT);
    expect(summaryText(deficit)).toBe("収支 -1,476 / 日（赤字）");
    expect(deficitNote(deficit)).toBe("赤字 -1,476 / 日");
    // 上の帯には、黒字でも 1 日あたりの収支を出す
    expect(balanceNote(surplus)).toBe("+75 / 日");
    expect(balanceNote(deficit)).toBe("赤字 -1,476 / 日");
    expect(balanceNote(null)).toBe("");
  });

  it("税収と維持費の行を作る", () => {
    const f = parseFinance(SAMPLE);
    expect(f).not.toBeNull();
    if (f === null) {
      return;
    }
    const rows = financeRows(f);
    expect(rows.taxes).toEqual([
      { label: "住宅", value: "+1,000" },
      { label: "商業", value: "+400" },
      { label: "工業", value: "+300" },
      { label: "オフィス", value: "0" },
    ]);
    expect(rows.expenses).toEqual([
      { label: "道路の維持費", value: "-180" },
      { label: "発電所の維持費", value: "-1,200" },
      { label: "浄水場の維持費", value: "0" },
      { label: "駐車場の維持費", value: "-96" },
      { label: "公共交通の維持費", value: "-24" },
      { label: "公園と名所の維持費", value: "-150" },
      { label: "医療の維持費", value: "-70" },
      { label: "ゴミ処理の維持費", value: "-20" },
      { label: "教育の維持費", value: "-5" },
      { label: "消防の維持費", value: "-3" },
      { label: "警察の維持費", value: "-2" },
    ]);
    expect(rows.parkingFees).toEqual({ label: "駐車場の料金", value: "+120" });
    expect(rows.fares).toEqual({ label: "公共交通の運賃", value: "+60" });
  });
});

describe("税率の操作", () => {
  it("1% ずつ動かし、0 と上限で止める", () => {
    expect(steppedRate(100, 1, 300)).toBe(110);
    expect(steppedRate(100, -1, 300)).toBe(90);
    expect(steppedRate(0, -1, 300)).toBe(0);
    expect(steppedRate(300, 1, 300)).toBe(300);
    expect(steppedRate(295, 1, 300)).toBe(300);
    expect(steppedRate(5, -1, 300)).toBe(0);
  });

  it("駐車場の料金を 1 ずつ動かし、0 と上限で止める", () => {
    expect(steppedFee(10, 1, 50)).toBe(11);
    expect(steppedFee(10, -1, 50)).toBe(9);
    expect(steppedFee(0, -1, 50)).toBe(0);
    expect(steppedFee(50, 1, 50)).toBe(50);
    expect(formatFee(10)).toBe("10 / 台");
    expect(parkingFeeCommand(12)).toEqual({ kind: "SetParkingFee", fee: 12 });
  });

  it("運賃の文とコマンドを作る", () => {
    expect(formatFare(5)).toBe("5 / 回");
    expect(fareCommand(7)).toEqual({ kind: "SetFare", fare: 7 });
  });

  it("運賃の収入が入ると黒字になる", () => {
    const base = parseFinance([
      300,
      0,
      0,
      0,
      0,
      100,
      0,
      0,
      0,
      120,
      0,
      0,
      0,
      10,
      50,
      0,
      0,
      5,
      20,
      0,
      0,
      ...NO_POLICIES,
    ]);
    const withFares = parseFinance([
      300,
      0,
      0,
      0,
      0,
      100,
      0,
      0,
      0,
      120,
      0,
      0,
      0,
      10,
      50,
      0,
      0,
      5,
      20,
      40,
      0,
      ...NO_POLICIES,
    ]);
    expect(base !== null && isDeficit(base)).toBe(true);
    expect(withFares !== null && isDeficit(withFares)).toBe(false);
    expect(withFares?.net).toBe(20);
  });

  it("押した先の料金を、反映されるまで覚える", () => {
    const p = new PendingFee();
    expect(p.press(1, 10, 50)).toBe(11);
    p.receive(10);
    expect(p.shown(10)).toBe(11);
    expect(p.press(1, 10, 50)).toBe(12);
    p.receive(12);
    expect(p.shown(12)).toBe(12);
    expect(p.press(1, 50, 50)).toBeNull();
    expect(p.press(-1, 10, 50)).toBe(9);
    p.reject();
    expect(p.shown(10)).toBe(10);
  });

  it("SetTaxRate のコマンドを作る", () => {
    expect(taxCommand("Commercial", 130)).toEqual({
      kind: "SetTaxRate",
      zone: "Commercial",
      permille: 130,
    });
  });
});

describe("finance のメッセージ", () => {
  it("数の個数が合うときだけ受け取る", () => {
    expect(isWorkerToMain({ kind: "finance", values: SAMPLE })).toBe(true);
    expect(SAMPLE).toHaveLength(FINANCE_LENGTH);
    expect(isWorkerToMain({ kind: "finance", values: SAMPLE.slice(1) })).toBe(false);
    expect(isWorkerToMain({ kind: "finance", values: SAMPLE.map(String) })).toBe(false);
  });
});

describe("PendingRates", () => {
  const max = 300;

  it("押した先を表示し、続けて押すと 2 刻み先を求める", () => {
    const p = new PendingRates();
    expect(p.press("Residential", 1, 100, max)).toBe(110);
    // 反映前の finance が届いても、表示は押した先のまま
    p.receive([100, 100, 100, 100]);
    expect(p.shown("Residential", 100)).toBe(110);
    expect(p.press("Residential", 1, 100, max)).toBe(120);
    // 110 までを反映した finance では、まだ 120 を待つ
    p.receive([110, 100, 100, 100]);
    expect(p.shown("Residential", 110)).toBe(120);
    // 120 が反映されたら忘れる
    p.receive([120, 100, 100, 100]);
    expect(p.shown("Residential", 120)).toBe(120);
    expect(p.press("Residential", -1, 120, max)).toBe(110);
  });

  it("区画ごとに別々に覚える", () => {
    const p = new PendingRates();
    p.press("Commercial", -1, 100, max);
    expect(p.shown("Residential", 100)).toBe(100);
    expect(p.shown("Commercial", 100)).toBe(90);
    p.receive([100, 90, 100, 100]);
    expect(p.shown("Commercial", 90)).toBe(90);
  });

  it("端では動かさず、何も覚えない", () => {
    const p = new PendingRates();
    expect(p.press("Office", -1, 0, max)).toBeNull();
    expect(p.press("Office", 1, 300, max)).toBeNull();
    expect(p.shown("Office", 0)).toBe(0);
  });

  it("断られたら押した先を捨てて中核の値に戻す", () => {
    const p = new PendingRates();
    p.press("Industrial", 1, 100, max);
    p.press("Office", 1, 100, max);
    p.reject();
    expect(p.shown("Industrial", 100)).toBe(100);
    expect(p.shown("Office", 100)).toBe(100);
  });
});

describe("絵と棒", () => {
  const html = readFileSync(new URL("../index.html", import.meta.url), "utf8");

  it("棒は、いちばん大きい額をいっぱいにする", () => {
    expect(barShare(-600, 1_200)).toBe(0.5);
    expect(barShare(1_200, 1_200)).toBe(1);
    expect(barShare(0, 0)).toBe(0);
  });

  it("帯の内訳の合計は収入と支出に等しく、入れている政策だけを数える", () => {
    const values = [...SAMPLE];
    values.splice(24, 3, 1, 0, 60);
    for (const finance of [parseFinance(SAMPLE), parseFinance(values)]) {
      if (finance === null) {
        throw new Error("読めない");
      }
      const { income, expenses } = breakdown(finance);
      const sum = (parts: typeof income) => parts.reduce((total, p) => total + p.amount, 0);
      expect(sum(income)).toBe(finance.income);
      expect(sum(expenses)).toBe(finance.expenses);
    }
  });

  it("維持費のどの行も、まとまりのちょうど 1 つに入る", () => {
    const rows = EXPENSE_GROUPS.flatMap((g) => g.rows);
    expect([...rows].sort((a, b) => a - b)).toEqual(EXPENSE_ICONS.map((_, i) => i));
  });

  it("どの行にも絵があり、index.html に描いてある", () => {
    const finance = parseFinance(SAMPLE) as NonNullable<ReturnType<typeof parseFinance>>;
    expect(EXPENSE_ICONS).toHaveLength(financeRows(finance).expenses.length);
    const groups = EXPENSE_GROUPS.map((g) => g.icon);
    for (const id of [...TAX_ICONS, ...EXPENSE_ICONS, ...groups, ...Object.values(POLICY_ICONS)]) {
      expect(html).toContain(`<symbol id="${id}"`);
    }
  });
});

describe("政策のボタン", () => {
  /** 収支のパネルが使う分だけの要素。 */
  class FakeElement {
    textContent = "";
    className = "";
    type = "";
    title = "";
    disabled = false;
    dataset: Record<string, string> = {};
    attributes: Record<string, string> = {};
    children: FakeElement[] = [];
    classes = new Set<string>();
    classList = {
      toggle: (name: string, on: boolean) =>
        on ? this.classes.add(name) : this.classes.delete(name),
    };
    style = { setProperty: () => {} };
    press = () => {};
    previousElementSibling: FakeElement | null = null;
    append(...children: FakeElement[]) {
      this.children.push(...children);
    }
    replaceChildren() {}
    removeAttribute() {}
    setAttribute(name: string, value: string) {
      this.attributes[name] = value;
    }
    addEventListener(_: string, press: () => void) {
      this.press = press;
    }
    querySelector(): FakeElement | null {
      return null;
    }
    all(): FakeElement[] {
      return [this, ...this.children.flatMap((c) => c.all())];
    }
  }

  afterEach(() => {
    delete (globalThis as { document?: unknown }).document;
  });

  it("押すと送って返事まで押せなくなり、反映されるか断られると戻る", () => {
    (globalThis as { document?: unknown }).document = {
      createElement: () => new FakeElement(),
      createElementNS: () => new FakeElement(),
    };
    const root = new FakeElement();
    const body = new FakeElement();
    const parts: Record<string, FakeElement> = {
      "[data-finance-summary]": new FakeElement(),
      "[data-finance-body]": body,
    };
    root.querySelector = ((s: string) => parts[s] ?? null) as () => FakeElement | null;
    const sent: unknown[] = [];
    const panel = setupFinance(
      root as unknown as HTMLElement,
      (c) => sent.push(c),
      () => 0,
    );
    const row = body.all().find((e) => e.dataset.policy === "QuietRoads");
    const button = row?.children.at(-1);
    if (row === undefined || button === undefined) {
      throw new Error("政策の行がない");
    }
    const finance = (on: number, needs: number) => {
      const values = [...SAMPLE];
      values.splice(24, 3, on, needs, 60);
      return parseFinance(values) as NonNullable<ReturnType<typeof parseFinance>>;
    };
    panel.update(finance(0, 1_200));
    expect(button.disabled).toBe(true);

    panel.update(finance(0, 0));
    expect([button.disabled, button.textContent]).toEqual([false, "切"]);
    button.press();
    expect(sent).toEqual([{ kind: "SetPolicy", policy: "QuietRoads", on: true }]);
    expect(button.disabled).toBe(true);
    panel.rejected();
    expect([button.disabled, button.textContent]).toEqual([false, "切"]);

    button.press();
    panel.update(finance(1, 0));
    expect([button.disabled, button.textContent]).toEqual([false, "入"]);
    expect([button.attributes["aria-pressed"], row.classes.has("off")]).toEqual(["true", false]);
    button.press();
    expect(sent.at(-1)).toEqual({ kind: "SetPolicy", policy: "QuietRoads", on: false });
  });
});

it("狭い幅の額は、大きいときだけ万と億で縮め、多く見せない", () => {
  expect([0, 999_999, 1_239_999, 123_456_789, -1_239_999].map((v) => compactMoney(v))).toEqual([
    "0",
    "999,999",
    "123万",
    "1.2億",
    "-123万",
  ]);
  expect([9_999, 12_399, 123_456].map((v) => compactMoney(v, 1e4))).toEqual([
    "9,999",
    "1.2万",
    "12万",
  ]);
});

describe("debtNotices", () => {
  it("公共サービスがすべて動いていれば知らせない", () => {
    expect(debtNotices(100)).toEqual([]);
  });

  it("縮んだ割合と直し方を知らせ、割合が変わっても出し直さない", () => {
    const [mild, deep] = [debtNotices(80)[0], debtNotices(30)[0]];
    expect(mild?.details[0]).toContain("80%");
    expect(mild && noticeLook(mild)).toEqual({ level: "bad", icons: ["i-coin"], tools: [] });
    expect(deep?.key).toBe(mild?.key);
  });
});
