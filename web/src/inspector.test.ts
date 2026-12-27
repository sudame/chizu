import { describe, expect, it, vi } from "vitest";
import {
  applyInspectReply,
  describeInspect,
  formatDuration,
  INSPECT_LENGTH,
  lotFeeCommand,
  lotFeeText,
  parseInspect,
  sameQuery,
  setupInspector,
  UPGRADE_REST_MS,
  upgradeOffer,
} from "./inspector.ts";
import type { InspectQuery, InspectTarget } from "./protocol/messages.ts";

const pad = (head: number[]) => [...head, ...Array(INSPECT_LENGTH - head.length).fill(-1)];

describe("parseInspect", () => {
  it("空の配列や長さの違う配列は何もないものとして扱う", () => {
    expect(parseInspect([])).toBeNull();
    expect(parseInspect([1, 1, 1])).toBeNull();
  });

  it("住宅を読む", () => {
    expect(
      parseInspect([
        1, 1, 2, 1, 0, 8, 3, 9, 62, 80, 50, 55, 3960, 4, 1, 0, 2, 44, 3, 1, 2, 0, 43, 50, 0, 1, 90,
        70, 60, 50, 40, 64, 62, 132, 12, -1, -1, 5, 2,
      ]),
    ).toEqual({
      kind: "building",
      target: [1, 5, 2],
      zone: "Residential",
      level: 2,
      power: true,
      water: false,
      capacity: 8,
      occupied: 3,
      residents: {
        count: 9,
        happiness: 62,
        commute: 80,
        services: 50,
        parking: 44,
        wealth: 55,
        commuteSeconds: 3960,
      },
      carPlaces: { homeSpaces: 4, home: 1, shared: 0, none: 2 },
      environment: { score: 43, noise: 50, pollution: 0, green: 1 },
      publicQuality: [90, 70, 60, 50, 40],
      nextLevelHappiness: 64,
      land: { value: 62, earnings: 132 },
      rent: 12,
      haul: null,
      lot: { surface: 3, indoor: 1, surfaceParked: 2, indoorParked: 0 },
    });
  });

  it("住民のいない住宅は住民の様子が null になり、職のない住民の通勤は null になる", () => {
    const empty = parseInspect(pad([1, 1, 1, 1, 1, 2, 0, 0]));
    expect(empty).toMatchObject({ kind: "building", residents: null });
    const jobless = parseInspect([
      1, 1, 1, 1, 1, 2, 1, 2, 40, 100, 100, 0, -1, -1, -1, -1, -1, 100, -1, -1, -1, -1, -1, -1, -1,
      -1, 0, 0, 0, 0, 0, 52, 25, 95, 0, -1, -1, 6, 1,
    ]);
    expect(jobless).toMatchObject({ residents: { commuteSeconds: null } });
  });

  it("職場と施設を読む", () => {
    expect(parseInspect(pad([1, 3, 4, 1, 1, 12, 5, -1]))).toMatchObject({
      zone: "Industrial",
      capacity: 12,
      occupied: 5,
      residents: null,
    });
    expect(parseInspect(pad([2, 2, 1000, 600]))).toEqual({
      kind: "facility",
      target: [2, -1, -1],
      service: "WaterPump",
      capacity: 1000,
      upkeepPerDay: 600,
      parking: null,
      upgrade: null,
      public: null,
    });
  });

  it("発電所は段を題に出し、次の段の値と費用を添えて改良のボタンを出す", () => {
    const facility = [2, 1, 10_800, 3600, -1, -1, -1, -1, 2, 220_000, 25_200, 7200, 40, 0];
    const view = parseInspect([
      ...facility,
      ...Array<number>(INSPECT_LENGTH - facility.length - 2).fill(-1),
      16,
      -8,
    ]);
    expect(describeInspect(view as NonNullable<typeof view>).title).toBe("発電所（段 2）");
    expect(upgradeOffer(view)).toEqual({
      service: "PowerPlant",
      level: 3,
      capacity: [10_800, 25_200],
      upkeepPerDay: [3600, 7200],
      cleaner: 60,
      cost: 220_000,
      population: 0,
      note: "段 3：供給量 25,200、維持費 7,200 / 日。騒音と汚染が 60% 減る",
      button: "220,000 で段 3 に改良する",
      command: { kind: "UpgradeFacility", x: 16, y: -8, level: 3 },
    });
  });

  it("人口が足りないあいだは改良のボタンを押せず、上げきった施設と公園には出さない", () => {
    const locked = parseInspect(
      pad([2, 2, 3000, 600, -1, -1, -1, -1, 1, 50_000, 9000, 1800, 100, 600]),
    );
    expect(upgradeOffer(locked)).toMatchObject({
      cleaner: 0,
      population: 600,
      note: "段 2：供給量 9,000、維持費 1,800 / 日",
      button: "人口 600 人で改良できる",
      command: null,
    });
    expect(upgradeOffer(parseInspect(pad([2, 2, 21_000, 3600, -1, -1, -1, -1, 3])))).toBeNull();
    expect(upgradeOffer(parseInspect(pad([2, 6, 0, 150])))).toBeNull();
    expect(upgradeOffer(null)).toBeNull();
  });

  it("知らない区画や施設は読まない", () => {
    expect(parseInspect(pad([1, 9, 1, 1, 1, 1, 1]))).toBeNull();
    expect(parseInspect(pad([2, 99, 1, 1]))).toBeNull();
    expect(parseInspect(pad([7]))).toBeNull();
  });
});

describe("describeInspect", () => {
  it("工場と店に荷が着くまでの時間と、遅れて減る売り上げを出す", () => {
    const rows = (seconds: number, loss: number) => {
      const shop = [1, 2, 3, 1, 1, 10, 8];
      const rest = Array<number>(INSPECT_LENGTH - shop.length - 4).fill(-1);
      const view = parseInspect([...shop, ...rest, seconds, loss, 5, 2]);
      const text = describeInspect(view as NonNullable<typeof view>);
      return text.rows.filter((r) => r.label === "荷が着くまで").map((r) => r.value);
    };
    expect(rows(7980, 24)).toEqual(["約 133 分（売り上げ −24%）"]);
    expect(rows(3000, 0)).toEqual(["約 50 分"]);
    expect(rows(-1, -1)).toEqual([]);
  });

  it("住宅の世帯、住民、幸福度とその要素、電気と水道、通勤を出す", () => {
    const view = parseInspect([
      1, 1, 2, 1, 0, 8, 5, 9, 62, 80, 50, 55, 3960, 4, 1, 0, 2, 44, 3, 1, 2, 0, 43, 50, 0, 1, 90,
      70, 60, 50, 40, 64, 62, 132, 12, -1, -1, 5, 2,
    ]);
    expect(view).not.toBeNull();
    const text = describeInspect(view as NonNullable<typeof view>);
    expect(text.title).toBe("住宅（高密度、段階 2）");
    expect(text.rows).toEqual([
      { label: "世帯", value: "5 / 8" },
      { label: "住民", value: "9 人" },
      { label: "幸福度", value: "62 / 100" },
      { label: "　通勤", value: "80" },
      { label: "　生活サービス", value: "50" },
      { label: "　駐車場", value: "44" },
      { label: "　暮らし向き", value: "55" },
      { label: "段階 3 に育つ幸福度", value: "64 以上" },
      { label: "電気", value: "届いている" },
      { label: "水道", value: "届いていない" },
      { label: "医療の届き方", value: "90 / 100" },
      { label: "ゴミ処理の届き方", value: "70 / 100" },
      { label: "教育の届き方", value: "60 / 100" },
      { label: "消防の届き方", value: "50 / 100" },
      { label: "警察の届き方", value: "40 / 100" },
      { label: "通勤の所要時間", value: "約 66 分" },
      { label: "環境", value: "43 / 100" },
      { label: "　騒音・汚染・緑", value: "50・0・1" },
      { label: "地価", value: "62 / 100（稼ぎ 132%）" },
      { label: "　家賃", value: "暮らし向き −12" },
      { label: "駐車場（住民だけ）", value: "2 / 4 台" },
      { label: "　平面", value: "2 / 3 台" },
      { label: "　建物の中", value: "0 / 1 台" },
      { label: "　自宅の枠の世帯", value: "1 世帯" },
      { label: "　借りている世帯", value: "0 世帯" },
      { label: "　車を持てない世帯", value: "2 世帯" },
      { label: "　車を持たない世帯", value: "2 世帯" },
    ]);
  });

  it("診療所は、受け持つ住民と届く範囲を出す", () => {
    const facility = [2, 8, 0, 1800, ...Array<number>(10).fill(-1), -1, -1, -1, 1200, 1500, 64];
    const view = parseInspect(pad(facility));
    expect(describeInspect(view as NonNullable<typeof view>)).toEqual({
      title: "診療所",
      rows: [
        { label: "受け持つ住民", value: "1,200 / 1,500 人" },
        { label: "届く範囲", value: "道のり 64 マス" },
        { label: "維持費", value: "1,800 / 日" },
      ],
    });
  });

  it("駐車場の料金は、街の料金に従うときだけそう添え、コマンドは押した駐車場を指す", () => {
    expect(lotFeeText(10, false)).toBe("10 / 台（街の料金）");
    expect(lotFeeText(10, true)).toBe("10 / 台");
    const target: InspectTarget = [2, 16, -8];
    const at = { kind: "SetLotFee", x: 16, y: -8 };
    expect(lotFeeCommand(target, 0)).toEqual({ ...at, own: true, fee: 0 });
    expect(lotFeeCommand(target, null)).toEqual({ ...at, own: false, fee: 0 });
  });

  it("共同の駐車場は、供給量でなく、台数と貸した枠、停まっている台数、外来の車を出す", () => {
    const none = Array<number>(6).fill(-1);
    const view = parseInspect(pad([2, 3, 0, 96, 12, 5, 4, 2, ...none, 15, 1, 50]));
    expect(view).toMatchObject({
      kind: "facility",
      service: "ParkingLot",
      capacity: 0,
      parking: {
        spaces: 12,
        rented: 5,
        parked: 4,
        visitors: 2,
        fee: 15,
        ownFee: true,
        maxFee: 50,
      },
    });
    expect(describeInspect(view as NonNullable<typeof view>)).toEqual({
      title: "平面の駐車場",
      rows: [
        { label: "台数", value: "12 台" },
        { label: "貸した枠", value: "5 / 12" },
        { label: "停まっている", value: "4 台" },
        { label: "外来の車", value: "2 台" },
        { label: "維持費", value: "96 / 日" },
      ],
    });
    const garage = parseInspect(pad([2, 4, 0, 2400, 240, 0, 0, 0]));
    expect(describeInspect(garage as NonNullable<typeof garage>).title).toBe("駐車場ビル");
    // 供給量の行は、発電所と浄水場だけに出す
    const labels = describeInspect(garage as NonNullable<typeof garage>).rows.map((r) => r.label);
    expect(labels).not.toContain("供給量");
  });

  it("低密度の住宅（区画の番号 5）は高密度と分けて読み、住宅の欄を出す", () => {
    const view = parseInspect([
      1, 5, 2, 1, 1, 3, 1, 3, 62, 80, 50, 55, 3960, 3, 1, 0, 0, 100, 3, 0, 1, 0, 60, 0, 0, 0, 100,
      100, 100, 100, 100, -1, 25, 95, 0, -1, -1, 5, 2,
    ]);
    expect(view).toMatchObject({ kind: "building", zone: "ResidentialLow" });
    const text = describeInspect(view as NonNullable<typeof view>);
    expect(text.title).toBe("住宅（低密度、段階 2）");
    expect(text.rows.map((r) => r.label)).toContain("幸福度");
    // 地価が安く、家賃の効かない所では、家賃の行を出さない
    expect(text.rows.map((r) => r.label)).not.toContain("　家賃");
    // 片方しかなければ、分けずに 1 行で出す
    expect(text.rows).toContainEqual({ label: "駐車場（住民だけ）", value: "1 / 3 台（平面）" });
    expect(text.rows[0]).toEqual({ label: "世帯", value: "1 / 3" });
  });

  it("住民のいない住宅は幸福度と通勤を出さない", () => {
    const view = parseInspect(pad([1, 1, 1, 0, 0, 2, 0, 0]));
    const text = describeInspect(view as NonNullable<typeof view>);
    expect(text.rows.map((r) => r.label)).toEqual([
      "世帯",
      "住民",
      "電気",
      "水道",
      "環境",
      "　騒音・汚染・緑",
      "地価",
    ]);
    expect(text.rows[1]?.value).toBe("0 人");
  });

  it("職場は種類と段階、働く人の数と上限、電気と水道を出す", () => {
    const view = parseInspect(pad([1, 2, 3, 1, 1, 1200, 1100]));
    const text = describeInspect(view as NonNullable<typeof view>);
    expect(text.title).toBe("商業の職場（段階 3）");
    expect(text.rows).toEqual([
      { label: "働く人", value: "1,100 / 1,200 人" },
      { label: "電気", value: "届いている" },
      { label: "水道", value: "届いている" },
      { label: "駐車場", value: "なし" },
    ]);
  });

  it("施設は種類、供給量、維持費を出す", () => {
    const view = parseInspect(pad([2, 1, 1200, 1200]));
    const text = describeInspect(view as NonNullable<typeof view>);
    expect(text).toEqual({
      title: "発電所",
      rows: [
        { label: "供給量", value: "1,200" },
        { label: "維持費", value: "1,200 / 日" },
      ],
    });
  });

  it("公園は供給量の代わりに緑の届く範囲を出す", () => {
    const view = parseInspect(pad([2, 7, 0, 2000]));
    expect(describeInspect(view as NonNullable<typeof view>)).toEqual({
      title: "大きな公園",
      rows: [
        { label: "緑の届く範囲", value: "32 マス" },
        { label: "維持費", value: "2,000 / 日" },
      ],
    });
  });
});

describe("formatDuration", () => {
  it("1 分に満たなければ秒、それ以上は分で丸める", () => {
    expect(formatDuration(0)).toBe("0 秒");
    expect(formatDuration(59)).toBe("59 秒");
    expect(formatDuration(60)).toBe("約 1 分");
    expect(formatDuration(89)).toBe("約 1 分");
    expect(formatDuration(90)).toBe("約 2 分");
  });
});

describe("applyInspectReply", () => {
  const tile: InspectQuery = { kind: "tile", x: 3, y: 4 };
  const facility = [2, 1, 1200, 1200, ...Array(INSPECT_LENGTH - 6).fill(-1), 8, 9];

  it("マスで押した最初の答えが届いたら、以後は識別子で引く", () => {
    const result = applyInspectReply(tile, tile, facility);
    expect(result).toMatchObject({
      stale: false,
      query: { kind: "target", target: [2, 8, 9] },
      view: { kind: "facility" },
    });
  });

  it("押し直したあとに届いた前の問い合わせの答えは捨てる", () => {
    const other: InspectQuery = { kind: "tile", x: 5, y: 4 };
    expect(applyInspectReply(other, tile, facility)).toEqual({ stale: true });
    const target: InspectQuery = { kind: "target", target: [2, 8, 9] };
    // 識別子で引いている最中に押し直した（マスで待っている）ときも、識別子の答えは捨てる
    expect(applyInspectReply(tile, target, facility)).toEqual({ stale: true });
    expect(applyInspectReply(null, tile, facility)).toEqual({ stale: true });
  });

  it("識別子で引いて空の答えが返ったら（押したものが消えたら）閉じる", () => {
    const target: InspectQuery = { kind: "target", target: [1, 5, 2] };
    expect(applyInspectReply(target, target, [])).toEqual({
      stale: false,
      query: null,
      view: null,
    });
  });

  it("同じ識別子の答えは次も識別子で引く", () => {
    const target: InspectQuery = { kind: "target", target: [2, 8, 9] };
    expect(applyInspectReply(target, target, facility)).toMatchObject({
      stale: false,
      query: target,
    });
  });
});

describe("sameQuery", () => {
  it("種類と値がそろったときだけ同じ", () => {
    expect(sameQuery({ kind: "tile", x: 1, y: 2 }, { kind: "tile", x: 1, y: 2 })).toBe(true);
    expect(sameQuery({ kind: "tile", x: 1, y: 2 }, { kind: "tile", x: 1, y: 3 })).toBe(false);
    expect(
      sameQuery({ kind: "target", target: [1, 2, 3] }, { kind: "target", target: [1, 2, 4] }),
    ).toBe(false);
    expect(sameQuery({ kind: "tile", x: 1, y: 2 }, { kind: "target", target: [1, 2, 3] })).toBe(
      false,
    );
    expect(
      sameQuery({ kind: "road", ends: [1, 2, 3, 2] }, { kind: "road", ends: [1, 2, 3, 2] }),
    ).toBe(true);
    expect(
      sameQuery({ kind: "road", ends: [1, 2, 3, 2] }, { kind: "road", ends: [1, 2, 4, 2] }),
    ).toBe(false);
  });
});

describe("setupInspector", () => {
  const panel = () => {
    const el = {
      hidden: true,
      dataset: {} as Record<string, string>,
      querySelector: (selector: string) => parts[selector] ?? null,
    };
    return el;
  };
  type FakeEl = {
    textContent: string;
    writes: number;
    children: FakeEl[];
    addEventListener?: () => void;
    replaceChildren?: (...c: FakeEl[]) => void;
  };
  const parts: Record<string, FakeEl> = {};

  it("値が変わった行だけ書き換え、変わらなければ要素にも文にも触れない", () => {
    const made: FakeEl[] = [];
    const make = (): FakeEl => {
      let text = "";
      const el: FakeEl = {
        get textContent() {
          return text;
        },
        set textContent(v: string) {
          text = v;
          el.writes++;
        },
        writes: 0,
        children: [],
      };
      made.push(el);
      return el;
    };
    const title = make();
    const list = make();
    list.replaceChildren = (...c) => {
      list.children = c;
    };
    const close = make();
    close.addEventListener = () => {};
    parts["[data-inspector-title]"] = title;
    parts["[data-inspector-rows]"] = list;
    parts["[data-inspector-close]"] = close;
    const note = make();
    let press = () => {};
    const button = Object.assign(make(), {
      disabled: false,
      setAttribute: () => {},
      addEventListener: (_: string, f: () => void) => {
        press = f;
      },
    });
    const upgrade = Object.assign(make(), {
      hidden: true,
      querySelector: (s: string) => (s === "p" ? note : button),
    });
    parts["[data-inspector-upgrade]"] = upgrade;
    // 料金の − と ＋、街の料金に戻すボタン
    const pressFee: Record<string, () => void> = {};
    const feeButton = (step: string) =>
      Object.assign(make(), {
        dataset: { lotFee: step },
        disabled: false,
        addEventListener: (_: string, f: () => void) => {
          pressFee[step] = f;
        },
      });
    const feeBox = Object.assign(make(), {
      hidden: true,
      querySelectorAll: () => [feeButton("-1"), feeButton("1")],
    });
    const feeValue = make();
    const feeReset = feeButton("reset");
    parts["[data-inspector-fee]"] = feeBox;
    parts["[data-lot-fee-value]"] = feeValue;
    parts["[data-lot-fee-reset]"] = feeReset;
    (globalThis as { document?: unknown }).document = { createElement: make };
    const sent: unknown[] = [];
    const inspector = setupInspector(
      panel() as unknown as HTMLElement,
      () => {},
      (c) => sent.push(c),
      ({ note, button }) => ({ note, button }),
    );
    const at = (n: number) =>
      parseInspect([
        1,
        3,
        1,
        1,
        1,
        10,
        n,
        ...Array(INSPECT_LENGTH - 9).fill(-1),
        1,
        1,
      ]) as NonNullable<ReturnType<typeof parseInspect>>;
    inspector.show(at(1));
    const rows = [...list.children];
    const writes = made.map((m) => m.writes);
    inspector.show(at(1));
    expect(made.map((m) => m.writes)).toEqual(writes);
    expect(list.children.every((c, i) => c === rows[i])).toBe(true);
    inspector.show(at(2));
    expect(list.children.every((c, i) => c === rows[i])).toBe(true);
    expect(rows[1]?.textContent).toBe("2 / 10 人");
    expect(upgrade.hidden).toBe(true);
    // 改良できる発電所を見ているあいだだけボタンが出て、押すとコマンドを送る
    const plant = (population: number) =>
      parseInspect(
        pad([2, 1, 3600, 1200, -1, -1, -1, -1, 1, 120_000, 10_800, 3600, 100, population]),
      ) as NonNullable<ReturnType<typeof parseInspect>>;
    inspector.show(plant(600));
    expect([upgrade.hidden, button.disabled]).toEqual([false, true]);
    press();
    expect(sent).toEqual([]);
    inspector.show(plant(0));
    expect(button.disabled).toBe(false);
    vi.useFakeTimers();
    press();
    // 続けて押しても、欄が次の段に替わっても、休ませているあいだは送らない
    inspector.show(plant(0));
    expect(button.disabled).toBe(true);
    press();
    expect(sent).toEqual([{ kind: "UpgradeFacility", x: -1, y: -1, level: 2 }]);
    vi.advanceTimersByTime(UPGRADE_REST_MS);
    inspector.show(plant(0));
    expect(button.disabled).toBe(false);
    press();
    expect(sent).toHaveLength(2);
    vi.useRealTimers();
    inspector.show(null);
    expect(upgrade.hidden).toBe(true);

    // 駐車場を見ているあいだだけ料金が出る。答えが届く前に続けて押しても、押した先から数える
    expect(feeBox.hidden).toBe(true);
    sent.length = 0;
    const lot = (fee: number, own: 0 | 1, x = 5) => {
      const numbers = [2, 3, 0, 96, 12, 0, 0, 0, ...Array(6).fill(-1), fee, own, 50];
      const rest = Array(INSPECT_LENGTH - numbers.length - 2).fill(-1);
      return parseInspect([...numbers, ...rest, x, 7]);
    };
    inspector.show(lot(10, 0));
    expect([feeBox.hidden, feeReset.disabled]).toEqual([false, true]);
    pressFee["1"]?.();
    pressFee["1"]?.();
    inspector.show(lot(11, 1));
    expect(feeValue.textContent).toBe("12 / 台");
    const at57 = { kind: "SetLotFee", x: 5, y: 7 };
    expect(sent).toEqual([
      { ...at57, own: true, fee: 11 },
      { ...at57, own: true, fee: 12 },
    ]);
    inspector.show(lot(12, 1));
    pressFee.reset?.();
    expect(sent.at(-1)).toEqual({ ...at57, own: false, fee: 0 });
    // 反映を待っているうちに別の駐車場を開いたら、そちらの料金を出す
    inspector.show(lot(12, 1));
    pressFee["1"]?.();
    inspector.show(lot(30, 1, 40));
    expect(feeValue.textContent).toBe("30 / 台");
  });
});

describe("駅", () => {
  // [3, 待っている人, 乗った, 降りた, 徒歩圏の世帯, 車を持てない世帯, 乗り損ねた人, 路線の数, 路線の添え字 × 10,
  //  歩いて着いた人, 駅まで歩いた時間の平均（時計の秒）, 見積もりとのずれ（時計の秒）, 職場の住民,
  //  直近 24 時間に乗り損ねた人, a, b]
  const info = (over: Record<number, number> = {}) => {
    const base = [
      3, 12, 340, 310, 480, 60, 0, 2, 0, 1, -1, -1, -1, -1, -1, -1, -1, -1, 120, 1440, 180, 25, 70,
      -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, 4, 0,
    ];
    return base.map((v, i) => over[i] ?? v);
  };

  it("駅を読む", () => {
    expect(parseInspect(info())).toEqual({
      kind: "station",
      target: [3, 4, 0],
      waiting: 12,
      boarded: 340,
      alighted: 310,
      households: 480,
      carless: 60,
      workers: 25,
      missed: 0,
      missedDay: 70,
      lines: [0, 1],
      walkedIn: 120,
      walkSeconds: 1440,
      walkGapSeconds: 180,
    });
    // 出入口がない駅は徒歩圏の世帯が -1 で届く
    expect(parseInspect(info({ 4: -1, 5: -1 }))).toMatchObject({
      households: null,
      carless: 0,
      workers: 25,
    });
    // 歩いて着いた人がいなければ、歩いた時間とずれは null
    expect(parseInspect(info({ 18: 0, 19: -1, 20: 0 }))).toMatchObject({
      walkedIn: 0,
      walkSeconds: null,
      walkGapSeconds: null,
    });
  });

  it("待っている人、乗り降り、徒歩圏の世帯、止まる路線を出す", () => {
    const view = parseInspect(info());
    expect(view).not.toBeNull();
    if (view === null) {
      return;
    }
    const text = describeInspect(view);
    expect(text.title).toBe("駅");
    expect(text.rows).toEqual([
      { label: "待っている人", value: "12 人" },
      { label: "徒歩圏の世帯", value: "480 世帯（車を持てない 60）" },
      { label: "徒歩圏の職場の住民", value: "25 人" },
      { label: "駅まで歩いた時間", value: "約 24 分（見積もりより約 3 分長い）" },
      { label: "止まる路線", value: "青線、緑線" },
    ]);
  });

  it("駅まで歩いた時間を、見積もりとのずれの向きとともに出す", () => {
    const walk = (over: Record<number, number>) => {
      const view = parseInspect(info(over));
      if (view === null) {
        throw new Error("駅を読めない");
      }
      return describeInspect(view).rows.find((r) => r.label === "駅まで歩いた時間")?.value;
    };
    expect(walk({ 20: -120 })).toBe("約 24 分（見積もりより約 2 分短い）");
    expect(walk({ 20: 20 })).toBe("約 24 分（見積もりとほぼ同じ）");
    expect(walk({ 18: 0, 19: -1, 20: 0 })).toBe("まだ歩いて来た人がいない");
  });

  it("乗り損ねた人がいるときは行を足し、道路に面していない駅はそう書く", () => {
    const view = parseInspect(info({ 6: 1, 4: -1, 5: -1, 7: 0 }));
    if (view === null) {
      throw new Error("駅を読めない");
    }
    const rows = describeInspect(view).rows;
    expect(rows.map((r) => r.label)).toContain("乗り損ねた人");
    expect(rows.find((r) => r.label === "徒歩圏の世帯")?.value).toContain("道路に面していない");
    expect(rows.find((r) => r.label === "止まる路線")?.value).toBe("なし");
  });
});
