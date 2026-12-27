import { describe, expect, test } from "vitest";
import {
  BAR_GAP_PX,
  BAR_MAX_PX,
  BUY_POWER_REASON,
  type CityStats,
  DEMAND_FULL_SCALE,
  demandBar,
  demandBars,
  demandFactorLines,
  factorLabel,
  formatPeople,
  paintButtons,
  parseCityStats,
  resetUtilityTrends,
  signedPeople,
  TILE_PX,
  trackUtilityTrends,
  utilityKey,
  utilityLowHeadroom,
  utilityMeters,
  utilityNotice,
  utilityNotices,
  utilityShortage,
} from "./city-panel.ts";
import { CITY_STATS_LENGTH, FACTOR_KIND, validCityStats } from "./protocol/city-stats.ts";
import { isWorkerToMain } from "./protocol/messages.ts";

describe("街の数字", () => {
  test("city_stats の並びを読む", () => {
    expect(
      parseCityStats([3, 40, 12, 20, -5, 0, 7, 400, 300, 25, 1, 0, 2, 0, 9, 0, 200, 150, 25, 1, 0]),
    ).toEqual({
      buildings: 3,
      households: 40,
      workplaces: 12,
      demand: [20, -5, 0, 7],
      power: 400,
      water: 300,
      utilityDemand: 25,
      powerShort: 1,
      waterShort: 0,
      powerIsolated: 2,
      waterIsolated: 0,
      powerGap: 9,
      waterGap: 0,
      mainPower: 200,
      mainWater: 150,
      mainDemand: 25,
      powerOthers: 1,
      waterOthers: 0,
      powerPeople: 0,
      waterPeople: 0,
      peopleKnown: false,
      powerFacilityPeople: 0,
      waterFacilityPeople: 0,
      mainNetwork: 0,
      powerTightOthers: 0,
      waterTightOthers: 0,
      homeDemand: { low: 0, high: 0 },
      demandFactors: [[], [], [], []],
    });
  });

  const still = { power: null, water: null };

  test("何もない街のメーターは、足りないとも足りているとも言わない", () => {
    expect(utilityMeters(parseCityStats([]), still, 0).power).toEqual({
      level: "none",
      used: 0,
      people: "–",
      until: null,
      others: null,
      text: "発電所がまだない",
    });
  });

  test("使っている割合と状態を、電気と水道で別に出す", () => {
    // 電気は 1,800 / 3,600 で足り、水道は施設がなくて足りない
    const stats = parseCityStats([5, 0, 0, 0, 0, 0, 0, 3600, 0, 1800, 0, 1]);
    const { power, water } = utilityMeters(stats, still, 0);
    expect(power).toMatchObject({ level: "ok", used: 0.5, people: "–" });
    expect(water).toMatchObject({ level: "bad", used: 1 });
  });

  test("余りが 1 割を切ると少ない、需要が超えると足りない", () => {
    const level = (demand: number) =>
      utilityMeters(parseCityStats([5, 0, 0, 0, 0, 0, 0, 1000, 9000, demand]), still, 0).power
        .level;
    expect([900, 901, 1000, 1001].map(level)).toEqual(["ok", "low", "low", "bad"]);
  });

  test("ほかの道路網で足りないか余りが少なければ、主の網の状態とは別に数で出す", () => {
    const at = (short: number, tight: number) => {
      const v = new Array(CITY_STATS_LENGTH).fill(0);
      v.splice(7, 4, 3600, 5000, 1000, short);
      v.splice(16, 3, 3600, 5000, 1000);
      v[27] = tight;
      return parseCityStats(v);
    };
    expect(utilityMeters(at(1, 0), still, 3).power).toMatchObject({
      level: "ok",
      others: { count: 1, level: "bad" },
    });
    expect(utilityMeters(at(1, 0), still, 3).power.text).toContain("ほかの道路網 1 つで足りない");
    // 届いていない建物がまだなければ、建った直後の揺れなので知らせない
    expect(utilityMeters(at(1, 0), still, 0).power.others).toBeNull();
    expect(utilityMeters(at(0, 2), still, 0).power.others).toEqual({ count: 2, level: "low" });
  });

  test("余りは主の網で見て、ほかの網にある施設の分は足さない", () => {
    // 合計の電気は 7,200 だが、主の網は 3,600 で需要 3,500 しかない。つながっていない発電所が 1 基ある。
    const stats = parseCityStats([
      5, 0, 0, 0, 0, 0, 0, 7200, 3000, 3500, 1, 0, 0, 0, 0, 0, 3600, 3000, 3500, 1, 0,
    ]);
    expect(utilityMeters(stats, still, 0).power.text).toBe(
      "電気：供給 3,600、需要 3,500。つながっていない道路網がほかに 1 つ",
    );
    expect(utilityLowHeadroom(stats)?.reasons).toEqual([
      "電気の余りが 2% になった。発電所を足す用意をする",
    ]);
  });

  test("余りが住民の何人分かを、電気と水道のメーターと余りの知らせに添える", () => {
    // 主の網は電気 3,600 に需要 3,500。余りは電気が約 40 人分、水道が 1,234 人分、人数が決まっている。
    const known = parseCityStats([
      5, 0, 0, 0, 0, 0, 0, 3600, 5000, 3500, 0, 0, 0, 0, 0, 0, 3600, 5000, 3500, 0, 0, 40, 1234, 1,
    ]);
    const meters = utilityMeters(known, still, 0);
    expect([meters.power.people, meters.water.people]).toEqual(["+40", "+1,230"]);
    expect(meters.power.text).toBe("電気：供給 3,600、需要 3,500。あと 約 40 人分");
    expect(utilityLowHeadroom(known)?.reasons).toEqual([
      "電気の余りが 2% になり、街の成長が鈍っている（あと 約 40 人分）。発電所を足す用意をする",
    ]);
    // 人口が 0 などで人数が決まらないときは、人数を出さない
    const unknown = parseCityStats([
      5, 0, 0, 0, 0, 0, 0, 3600, 5000, 3500, 0, 0, 0, 0, 0, 0, 3600, 5000, 3500, 0, 0, 0, 0, 0,
    ]);
    expect(utilityMeters(unknown, still, 0).power.people).toBe("–");
  });

  test("需要が伸びているときだけ、施設 1 基で増える人数と足りなくなるまでの時間を出す", () => {
    // 主の網の需要が 1 日で 2,500 から 3,000 へ伸びた。電気の余りは 600、水道の余りは 2,000。
    const at = (demand: number, power = 3600) => {
      const v = new Array(CITY_STATS_LENGTH).fill(0);
      v.splice(7, 3, power, 5000, demand); // 供給量と需要（合計）
      v.splice(16, 3, power, 5000, demand); // 主の網
      v.splice(21, 5, 0, 0, 1, 1507, 1180); // 余りの人数（ここでは使わない）、決まるか、1 基の人数
      return parseCityStats(v);
    };
    const untilAt = (stats: ReturnType<typeof at>, tick: number) => {
      const { power, water } = utilityMeters(stats, trackUtilityTrends(stats, tick), 0);
      return [power.until, water.until];
    };
    resetUtilityTrends();
    untilAt(at(2500), 0);
    // 電気は 600 ÷ 500 日 = 28.8 時間、水道は 2,000 ÷ 500 日 = 4 日
    expect(untilAt(at(3000), 7200)).toEqual(["28 時間", "4 日"]);
    // 朝に短い間隔で見ても、1 日前の同じ時刻との差で決まるので、直前の控えとの差には引きずられない
    resetUtilityTrends();
    untilAt(at(2500), 0);
    untilAt(at(2900), 6900);
    expect(untilAt(at(3000), 7200)).toEqual(["28 時間", "4 日"]);
    // 施設を足すと余りは増えるが、需要の伸びは変わらないので、見積もれて、尽きるまでが延びるだけ
    resetUtilityTrends();
    untilAt(at(2500), 0);
    untilAt(at(2500, 7200), 3600);
    expect(untilAt(at(3000, 7200), 7200)[0]).toBe("8 日");
    // 1 時間を切ったら、1 時間台とは別の形にする
    resetUtilityTrends();
    untilAt(at(2500), 0);
    expect(untilAt(at(3590), 7200)[0]).toBe("<1 時間");
    // 文の説明には、施設 1 基で増える人数も入れる
    resetUtilityTrends();
    untilAt(at(2500), 0);
    const { power } = utilityMeters(at(3000), trackUtilityTrends(at(3000), 7200), 0);
    expect(power.text).toContain("約 28 時間で足りなくなる。発電所 1 基で 約 1,500 人分");
  });

  test("伸びていない、足りない、1 日前の控えがないときは足りなくなるまでを出さない", () => {
    const at = (demand: number, power = 3600, known = 1) => {
      const v = new Array(CITY_STATS_LENGTH).fill(0);
      v.splice(7, 3, power, 5000, demand);
      v.splice(16, 3, power, 5000, demand);
      v.splice(21, 5, 0, 0, known, 1507, 1180);
      return parseCityStats(v);
    };
    const untilAt = (stats: ReturnType<typeof at>, tick: number) => {
      const { power, water } = utilityMeters(stats, trackUtilityTrends(stats, tick), 0);
      return [power.until, water.until];
    };
    // 需要が伸びていない
    resetUtilityTrends();
    untilAt(at(3000), 0);
    expect(untilAt(at(3000), 7200)).toEqual([null, null]);
    // 電気がすでに足りない（水道はまだ余りがあるので、水道だけ出る）
    resetUtilityTrends();
    untilAt(at(2500), 0);
    expect(untilAt(at(3700), 7200).map((u) => u !== null)).toEqual([false, true]);
    // まだ 1 日たっていない
    resetUtilityTrends();
    untilAt(at(2500), 0);
    expect(untilAt(at(3000), 7199)).toEqual([null, null]);
    // 1 日前をはさむ控えがない（控えを捨てた直後。前の控えは 1 時間前だけ）
    resetUtilityTrends();
    untilAt(at(2900), 3600);
    expect(untilAt(at(3000), 7200)).toEqual([null, null]);
    // 人数が決まらないときは出さない
    resetUtilityTrends();
    untilAt(at(2500, 3600, 0), 0);
    expect(untilAt(at(3000, 3600, 0), 7200)).toEqual([null, null]);
  });

  test("足りないときは、足りない人数で言う", () => {
    expect(formatPeople(-1234)).toBe("約 1,240 人分足りない");
    expect(formatPeople(0)).toBe("あと 約 0 人分");
    expect(formatPeople(42)).toBe("あと 約 42 人分");
    expect([-1234, 0, 42, 1239].map(signedPeople)).toEqual(["−1,240", "+0", "+42", "+1,230"]);
  });

  test("届いていない建物がなければ知らせない", () => {
    expect(utilityShortage(parseCityStats([]), 0)).toBeNull();
  });

  test("施設が足りないときは足りない量と足すものを、網につながっていないときはその数を出す", () => {
    const stats = parseCityStats([5, 0, 0, 0, 0, 0, 0, 0, 0, 3000, 1, 1, 0, 1, 1200, 0]);
    expect(utilityShortage(stats, 1234)).toEqual({
      headline: "電気か水道が届いていない建物が 1,234 棟ある",
      reasons: [
        "電気が 1,200 足りない。発電所を足す",
        "浄水場につながっていない道路網が 1 つある。浄水場を置くか、道路でつなぐ",
      ],
    });
  });

  test("改良が使える街では、足すほかに改良も勧める", () => {
    const short = parseCityStats([5, 0, 0, 0, 0, 0, 0, 0, 0, 3000, 1, 0, 0, 0, 1200, 0]);
    expect(utilityShortage(short, 1, true)?.reasons).toEqual([
      "電気が 1,200 足りない。発電所を足すか、改良する",
    ]);
    const tight = parseCityStats([5, 0, 0, 0, 0, 0, 0, 3600, 3000, 3000]);
    expect(utilityLowHeadroom(tight, true)?.reasons).toEqual([
      "水道の余りがなくなり、街の成長が止まっている。浄水場を足すか、改良する",
    ]);
  });

  test("電気が足りず、街の外から買えるときだけ、買う政策を勧める", () => {
    const short = parseCityStats([5, 0, 0, 0, 0, 0, 0, 0, 0, 3000, 1, 0, 0, 0, 1200, 0]);
    const details = (stats: CityStats, buys: boolean) =>
      utilityNotices(stats, 1, true, buys).flatMap((n) => n.details);
    expect(details(short, true)).toContain(BUY_POWER_REASON);
    expect(details(short, false)).not.toContain(BUY_POWER_REASON);
    const key = (buys: boolean) => utilityNotices(short, 1, true, buys)[0]?.key;
    expect(key(true)).toBe(key(false));
    const tight = parseCityStats([5, 0, 0, 0, 0, 0, 0, 3600, 3000, 3000]);
    expect(details(tight, true)).not.toContain(BUY_POWER_REASON);
  });

  test("理由がないうちは、数が正でも知らせない", () => {
    expect(utilityShortage(parseCityStats([]), 3)).toBeNull();
  });

  test("余りが 10% を切ったら、足りなくなる前に知らせる", () => {
    const stats = (power: number, water: number, demand: number) =>
      parseCityStats([5, 0, 0, 0, 0, 0, 0, power, water, demand]);
    expect(utilityLowHeadroom(stats(3600, 3000, 2000))).toBeNull();
    expect(utilityLowHeadroom(stats(3600, 3000, 0))).toBeNull();
    expect(utilityLowHeadroom(stats(0, 0, 100))).toBeNull();
    expect(utilityLowHeadroom(stats(3600, 3000, 3000))).toEqual({
      headline: "電気か水道の余りが少なくなっている",
      reasons: ["水道の余りがなくなり、街の成長が止まっている。浄水場を足す"],
    });
    expect(utilityLowHeadroom(stats(3600, 3600, 3300))?.reasons).toHaveLength(2);
    // 需要が供給量を超えたら、これは出さずに足りない知らせに任せる。
    expect(utilityLowHeadroom(stats(3600, 3000, 3100))).toBeNull();
  });

  test("主の網でない網の余りが少ないときも知らせる", () => {
    const values = [5, 0, 0, 0, 0, 0, 0, 7200, 6000, 3000, 0, 0, 0, 0, 0, 0, 3600, 6000, 2000];
    const stats = parseCityStats([...values, 1, 1, 0, 0, 0, 0, 0, 1, 1, 0]);
    expect(utilityLowHeadroom(stats)?.reasons).toEqual([
      "主な道路網とつながっていない道路網のうち 1 つで、電気の余りが少ないか尽きている。その道路網に発電所を足す",
    ]);
  });

  test("電気が足りなくても、水道の余りが少ない知らせは隠れない", () => {
    // 電気は 3,000 に対して需要 3,100 で足りず、水道は 3,300 に対して余り 6% である。
    const stats = parseCityStats([5, 0, 0, 0, 0, 0, 0, 3000, 3300, 3100, 1, 0, 0, 0, 100, 0]);
    const shortage = utilityShortage(stats, 4);
    expect(shortage).not.toBeNull();
    expect(utilityNotice(stats, shortage)?.reasons).toEqual([
      ...(shortage?.reasons ?? []),
      "水道の余りが 6% になった。浄水場を足す用意をする",
    ]);
  });

  test("棒は住宅・商業・工業・オフィスの順に並び、正は上、負は下へ伸びる", () => {
    const stats = parseCityStats([0, 0, 0, DEMAND_FULL_SCALE / 2, -DEMAND_FULL_SCALE, 0, 999]);
    const below = BAR_MAX_PX + TILE_PX + 2 * BAR_GAP_PX;
    expect(demandBars(stats)).toEqual([
      { value: DEMAND_FULL_SCALE / 2, top: BAR_MAX_PX / 2, height: BAR_MAX_PX / 2 },
      { value: -DEMAND_FULL_SCALE, top: below, height: BAR_MAX_PX },
      { value: 0, top: BAR_MAX_PX, height: 0 },
      { value: 999, top: 0, height: BAR_MAX_PX },
    ]);
  });

  test("需要の棒は -1 から 1 に収める", () => {
    expect(demandBar(DEMAND_FULL_SCALE / 2)).toBe(0.5);
    expect(demandBar(-DEMAND_FULL_SCALE / 4)).toBe(-0.25);
    expect(demandBar(DEMAND_FULL_SCALE * 10)).toBe(1);
    expect(demandBar(-DEMAND_FULL_SCALE * 10)).toBe(-1);
  });
});

describe("需要の内訳", () => {
  // 住宅 2 件、商業 0 件、工業 0 件、オフィス 3 件の内訳。件数のあとに [kind, value] が続く。
  const tail = [2, 0, 20, 4, -30, 0, 0, 3, 7, 140, 3, -9, 8, -200];
  const stats = parseCityStats([...new Array(CITY_STATS_LENGTH).fill(0), ...tail]);

  test("city_stats の末尾から区画の種類ごとの内訳を読む", () => {
    expect(stats.demandFactors).toEqual([
      [
        { kind: 0, value: 20 },
        { kind: 4, value: -30 },
      ],
      [],
      [],
      [
        { kind: 7, value: 140 },
        { kind: 3, value: -9 },
        { kind: 8, value: -200 },
      ],
    ]);
    // 内訳が付いていない並びでも読める。
    expect(parseCityStats(new Array(CITY_STATS_LENGTH).fill(0)).demandFactors).toEqual([
      [],
      [],
      [],
      [],
    ]);
  });

  test("寄与の大きい順に並べ、正と負が分かる言葉で出す", () => {
    expect(demandFactorLines(stats, 3)).toEqual([
      { label: "いまのオフィスの職場", value: -200 },
      { label: "働く年齢の住民に職場が要る", value: 140 },
      { label: "税が高く、職場を増やしにくい", value: -9 },
    ]);
    expect(demandFactorLines(stats, 0).map((l) => l.label)).toEqual(["空き家が多い", "基本の需要"]);
  });

  test("寄与が 0 の要因は出さず、同じ大きさなら正が先に来る", () => {
    const s = parseCityStats([...new Array(CITY_STATS_LENGTH).fill(0), 2, 1, 0, 3, 0, 0, 0, 0]);
    expect(demandFactorLines(s, 0)).toEqual([]);
    const tie = parseCityStats([...new Array(CITY_STATS_LENGTH).fill(0), 2, 3, -5, 1, 5, 0, 0, 0]);
    expect(demandFactorLines(tie, 0).map((l) => l.value)).toEqual([5, -5]);
  });

  test("幸福度と税は、符号で言い方が変わる", () => {
    const s = parseCityStats([...new Array(CITY_STATS_LENGTH).fill(0), 2, 2, 10, 3, 12, 0, 0, 0]);
    expect(demandFactorLines(s, 0).map((l) => l.label)).toEqual(["税が低い", "幸福度が高い"]);
    const bad = parseCityStats([
      ...new Array(CITY_STATS_LENGTH).fill(0),
      2,
      2,
      -10,
      3,
      -12,
      0,
      0,
      0,
    ]);
    expect(demandFactorLines(bad, 0).map((l) => l.label)).toEqual(["税が高い", "幸福度が低い"]);
  });

  test("職場の区画の税は、寄与の符号で言い方を変える", () => {
    expect(factorLabel(2, FACTOR_KIND.tax, 5)).toBe("税が低く、職場を増やしやすい");
    expect(factorLabel(2, FACTOR_KIND.tax, -5)).toBe("税が高く、職場を増やしにくい");
  });

  test("符号に関係のない要因の言い方は、寄与が正でも負でも同じである", () => {
    for (const zone of [1, 2, 3]) {
      for (const kind of [FACTOR_KIND.existing, FACTOR_KIND.workers, FACTOR_KIND.shoppers]) {
        expect(factorLabel(zone, kind, 5)).toBe(factorLabel(zone, kind, -5));
      }
    }
    expect(factorLabel(1, FACTOR_KIND.existing, 3)).toBe("いまの商業の職場");
  });

  test("要因の番号の表は Rust から書き出した JSON と同じで、言い方がすべての番号にある", () => {
    expect(Object.values(FACTOR_KIND).sort()).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
    for (const kind of Object.values(FACTOR_KIND)) {
      expect(factorLabel(0, kind, 1)).not.toBe("そのほか");
    }
  });
});

describe("city_stats の並びの形", () => {
  const fixed = new Array(CITY_STATS_LENGTH).fill(0);

  test("固定の並びのあとに、件数と対がちょうど続けば正しい", () => {
    expect(validCityStats([...fixed, 0, 0, 0, 0])).toBe(true);
    expect(validCityStats([...fixed, 1, 0, 5, 0, 0, 2, 3, 1, 4, 5])).toBe(true);
  });

  test("長さが合わない、件数が整数でない、数でない並びは捨てる", () => {
    expect(validCityStats(fixed)).toBe(false);
    expect(validCityStats([...fixed, 0, 0, 0])).toBe(false);
    expect(validCityStats([...fixed, 0, 0, 0, 0, 0])).toBe(false);
    expect(validCityStats([...fixed, 1, 0, 5, 0, 0])).toBe(false);
    expect(validCityStats([...fixed, 0.5, 0, 0, 0])).toBe(false);
    expect(validCityStats([...fixed, -1, 0, 0, 0])).toBe(false);
    expect(validCityStats([...fixed, Number.NaN, 0, 0, 0])).toBe(false);
    expect(validCityStats(fixed.slice(1))).toBe(false);
  });

  test("Worker から来る cityStats は、形が合うものだけ受け取る", () => {
    expect(isWorkerToMain({ kind: "cityStats", stats: [...fixed, 0, 0, 0, 0], tick: 0 })).toBe(
      true,
    );
    expect(isWorkerToMain({ kind: "cityStats", stats: [...fixed, 2, 0, 5], tick: 0 })).toBe(false);
    expect(isWorkerToMain({ kind: "cityStats", stats: fixed, tick: 0 })).toBe(false);
  });

  test("形の合わない並びでも、内訳は空になるだけで読める", () => {
    expect(parseCityStats([...fixed, 2, 0, 5]).demandFactors).toEqual([[], [], [], []]);
  });
});

describe("utilityKey", () => {
  test("理由が増えたら変わり、数だけ変わっても変わらない", () => {
    const power = "電気が 3 足りない。発電所を足す";
    const water = "水道が 5 足りない。浄水場を足す";
    expect(utilityKey([power], true)).toBe(utilityKey([power.replace("3", "40")], true));
    expect(utilityKey([power], true)).not.toBe(utilityKey([power, water], true));
    expect(utilityKey([power], true)).not.toBe(utilityKey([power], false));
  });
});

describe("塗るボタン", () => {
  const stats = (low: number, high: number) => {
    const v = new Array(CITY_STATS_LENGTH).fill(0);
    v.splice(CITY_STATS_LENGTH - 2, 2, low, high);
    // 固定の並びのすぐあとに、住宅の内訳が続く
    return parseCityStats([...v, 1, FACTOR_KIND.base, 7, 0, 0, 0]);
  };

  test("住宅は低密度と高密度に分け、需要の大きいほうに印を付ける", () => {
    const buttons = (low: number, high: number) =>
      paintButtons(stats(low, high), 0).map((b) => [b.tool, b.value, b.wanted]);
    const [house, flat] = ["zone-ResidentialLow", "zone-Residential"];
    expect(buttons(130, 60)).toEqual([
      [house, 130, true],
      [flat, 60, false],
    ]);
    expect(buttons(-20, 60)).toEqual([
      [house, -20, false],
      [flat, 60, true],
    ]);
    expect(buttons(-20, -30).some((b) => b[2])).toBe(false);
  });

  test("密度ごとの需要を足しても、内訳は同じように読める", () => {
    expect(stats(1, 2).demandFactors[0]).toEqual([{ kind: FACTOR_KIND.base, value: 7 }]);
  });

  test("ほかの区画は 1 つだけ出す", () => {
    expect(paintButtons(stats(1, 2), 2)).toEqual([
      {
        tool: "zone-Industrial",
        name: "工業の区画を塗る",
        text: "塗る",
        value: null,
        wanted: false,
      },
    ]);
  });
});
