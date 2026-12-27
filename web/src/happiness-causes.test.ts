import { describe, expect, test } from "vitest";
import {
  causeFix,
  causesADayAgo,
  HappinessCauseTracker,
  parseHappinessCauses,
  partCauses,
  partSummary,
  pushCauseSample,
  signedPoints,
  worstCauses,
} from "./happiness-causes.ts";
import { HAPPINESS_CAUSE, HAPPINESS_CAUSES_LENGTH } from "./protocol/city-stats.ts";
import { isWorkerToMain } from "./protocol/messages.ts";
import { TICKS_PER_DAY } from "./utility-trend.ts";

type Given = Partial<Record<keyof typeof HAPPINESS_CAUSE, [number, number]>>;

/** 理由ごとの [下げている点, 人数] から、chizu-wasm と同じ並びを作る。 */
function values(given: Given, minutes = -1, housed = 1000): number[] {
  const out = Array<number>(HAPPINESS_CAUSES_LENGTH).fill(0);
  out[0] = housed;
  out[1] = minutes;
  for (const [name, [points, citizens]] of Object.entries(given)) {
    const at = 2 + 2 * HAPPINESS_CAUSE[name as keyof typeof HAPPINESS_CAUSE];
    out[at] = points;
    out[at + 1] = citizens;
  }
  return out;
}
const causes = (given: Given, minutes = -1) => parseHappinessCauses(values(given, minutes));

describe("幸福度が下がる理由", () => {
  test("並びを読み、下げている点を負にする", () => {
    const c = causes({ longCommute: [9.5, 1234], tax: [-2, 50] }, 74);
    expect(c.commuteMinutes).toBe(74);
    expect(c.causes.longCommute).toEqual({ effect: -9.5, citizens: 1234 });
    expect(c.causes.tax).toEqual({ effect: 2, citizens: 50 });
    expect(c.causes.noise).toEqual({ effect: 0, citizens: 0 });
    expect(causes({}).commuteMinutes).toBeNull();
  });

  test("点を 1 桁で、符号を付けて出す", () => {
    expect([-9.46, 2, 0.04, -0.04].map(signedPoints)).toEqual(["−9.5", "+2.0", "0.0", "0.0"]);
  });

  test("効きの大きい順に並べ、効いていない理由は出さない", () => {
    const now = causes({ jobless: [1.2, 30], lowSavings: [8, 900], tax: [-3, 900] });
    expect(partCauses("wealth", now, null)).toEqual([
      { name: "lowSavings", label: "世帯の蓄えが少ない", effect: -8, citizens: 900, change: null },
      { name: "tax", label: "住宅の税率が低い", effect: 3, citizens: 900, change: null },
      { name: "jobless", label: "職がない", effect: -1.2, citizens: 30, change: null },
    ]);
    expect(partCauses("services", now, null)).toEqual([]);
  });

  test("手狭な家は暮らし向きの理由に出し、低密度の住宅の道具で直す", () => {
    const now = causes({ crampedHome: [2, 400] });
    expect(partCauses("wealth", now, null).map((r) => r.name)).toEqual(["crampedHome"]);
    expect(causeFix("crampedHome", -2)).toEqual({ kind: "tool", tool: "zone-ResidentialLow" });
    expect(causeFix("highRent", -2)).toEqual({ kind: "tool", tool: "zone-Residential" });
  });

  test("街全体では、下げている理由だけを点をまたいで大きい順に出す", () => {
    const now = causes({ jobless: [1, 30], tax: [-9, 900], noise: [4, 80], noWater: [6, 50] });
    expect(worstCauses(now, null, 2).map((r) => r.name)).toEqual(["noWater", "noise"]);
    expect(worstCauses(now, null, 9)).toHaveLength(3);
  });

  test("1 日前からの動きを添え、なくなった理由も動いたものとして出す", () => {
    const before = causes({ longCommute: [2.5, 300], noise: [1, 40] }, 61);
    const now = causes({ longCommute: [9.5, 1234] }, 74.4);
    expect(partCauses("commute", now, before)).toEqual([
      {
        name: "longCommute",
        label: "通勤が長い（平均 74 分）",
        effect: -9.5,
        citizens: 1234,
        change: -7,
      },
    ]);
    expect(partCauses("environment", now, before)).toMatchObject([{ name: "noise", change: 1 }]);
    expect(partSummary("commute", now, before)).toBe("幸福度 −9.5（1 日前より −7.0）");
    expect(partSummary("services", now, before)).toBe("幸福度 0.0");
    // なくなった理由は、街全体の下げている理由には入れない
    expect(worstCauses(now, before, 3).map((r) => r.name)).toEqual(["longCommute"]);
  });

  test("控えは 6 時間ごとに 1 つで、1 日前より古いものは 1 つだけ残す", () => {
    const c = causes({});
    let series = pushCauseSample([], 100, c);
    for (let tick = 200; tick <= 100 + 2 * TICKS_PER_DAY; tick += 100) {
      series = pushCauseSample(series, tick, c);
    }
    expect(series.map((s) => s.tick)).toEqual([7200, 9000, 10_800, 12_600, 14_400]);
    // 取り消しで tick が戻ったら、先の控えだけを捨てる
    expect(pushCauseSample(series, 11_000, c).map((s) => s.tick)).toEqual([7200, 9000, 10_800]);
    expect(pushCauseSample(series, 50, c).map((s) => s.tick)).toEqual([50]);
  });

  test("1 日たつまでは、1 日前の値がない", () => {
    const old = causes({ noise: [1, 1] });
    const series = pushCauseSample([], 100, old);
    expect(causesADayAgo(series, 100 + TICKS_PER_DAY - 1)).toBeNull();
    expect(causesADayAgo(series, 100 + TICKS_PER_DAY)).toBe(old);
  });

  test("届いた値を控えて、1 日前と比べる", () => {
    const tracker = new HappinessCauseTracker();
    expect(tracker.rows("parking", 3)).toEqual([]);
    tracker.observe(values({ carless: [1, 10] }), 0);
    expect(tracker.rows("parking", 3)).toMatchObject([{ effect: -1, change: null }]);
    tracker.observe(values({ carless: [3, 30] }), TICKS_PER_DAY);
    expect(tracker.rows("parking", 3)).toMatchObject([{ effect: -3, change: -2 }]);
    expect(tracker.rows(null, 3)).toMatchObject([{ name: "carless" }]);
  });

  test("住民のいなかったころとは比べない", () => {
    const tracker = new HappinessCauseTracker();
    tracker.observe(values({}, -1, 0), 0);
    tracker.observe(values({ lowSavings: [10, 50] }), TICKS_PER_DAY);
    expect(tracker.rows("wealth", 3)).toMatchObject([{ effect: -10, change: null }]);
  });

  test("税率を基準に戻した動きは、高いとも低いとも書かない", () => {
    const before = causes({ tax: [-5, 900] });
    expect(partCauses("wealth", causes({}), before)).toMatchObject([
      { label: "住宅の税率", change: -5 },
    ]);
  });

  test("個数の合わないメッセージは断る", () => {
    const message = { kind: "happiness-causes", causes: values({}), tick: 1 };
    expect(isWorkerToMain(message)).toBe(true);
    expect(isWorkerToMain({ ...message, causes: [1, 2] })).toBe(false);
    expect(isWorkerToMain({ ...message, tick: undefined })).toBe(false);
  });
});

test("手立ては、幸福度を下げている理由にだけ出す", () => {
  expect(causeFix("littleHealthcare", -3)).toEqual({ kind: "tool", tool: "service-Clinic" });
  expect(causeFix("tax", -3)).toEqual({ kind: "finance" });
  expect(causeFix("tax", 3)).toBeNull();
  // 切れている施設があれば、建てる前につなぐ
  expect(causeFix("noPower", -3, false, [1])).toEqual({ kind: "connect", facility: 1 });
  expect(causeFix("noWater", -3, false, [1])).toEqual({ kind: "tool", tool: "service-WaterPump" });
  expect(causeFix("carless", -3)).toEqual({ kind: "tool", tool: "service-ParkingLot" });
  expect(causeFix("carless", -3, true)).toEqual({ kind: "finance" });
  expect(causeFix("notWorkingAge", -3)).toBeNull();
});
