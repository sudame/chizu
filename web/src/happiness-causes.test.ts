import { describe, expect, test } from "vitest";
import {
  causesADayAgo,
  explainPart,
  HappinessCauseTracker,
  parseHappinessCauses,
  pushCauseSample,
  signedPoints,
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
    expect(explainPart("wealth", now, null)).toEqual({
      summary: "幸福度 −6.2",
      lines: [
        "世帯の蓄えが少ない −8.0（900 人）",
        "住宅の税率が低い +3.0（900 人）",
        "職がない −1.2（30 人）",
      ],
    });
    expect(explainPart("services", now, null)).toEqual({ summary: "幸福度 0.0", lines: [] });
  });

  test("1 日前からの動きを添え、なくなった理由も動いたものとして出す", () => {
    const before = causes({ longCommute: [2.2, 300], noise: [1, 40] }, 61);
    const now = causes({ longCommute: [9.5, 1234] }, 74.4);
    expect(explainPart("commute", now, before)).toEqual({
      summary: "幸福度 −9.5（1 日前より −7.3）",
      lines: ["通勤が 60 分より長い（平均 74 分） −9.5（1,234 人、1 日前より −7.3）"],
    });
    expect(explainPart("environment", now, before).lines).toEqual([
      "騒音 0.0（0 人、1 日前より +1.0）",
    ]);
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
    expect(tracker.explain("parking")).toBeNull();
    tracker.observe(values({ carless: [1, 10] }), 0);
    expect(tracker.explain("parking")?.summary).toBe("幸福度 −1.0");
    tracker.observe(values({ carless: [3, 30] }), TICKS_PER_DAY);
    expect(tracker.explain("parking")?.summary).toBe("幸福度 −3.0（1 日前より −2.0）");
  });

  test("住民のいなかったころとは比べない", () => {
    const tracker = new HappinessCauseTracker();
    tracker.observe(values({}, -1, 0), 0);
    tracker.observe(values({ lowSavings: [10, 50] }), TICKS_PER_DAY);
    expect(tracker.explain("wealth")?.summary).toBe("幸福度 −10.0");
  });

  test("税率を基準に戻した動きは、高いとも低いとも書かない", () => {
    const before = causes({ tax: [-5, 900] });
    expect(explainPart("wealth", causes({}), before).lines).toEqual([
      "住宅の税率 0.0（0 人、1 日前より −5.0）",
    ]);
  });

  test("個数の合わないメッセージは断る", () => {
    const message = { kind: "happiness-causes", causes: values({}), tick: 1 };
    expect(isWorkerToMain(message)).toBe(true);
    expect(isWorkerToMain({ ...message, causes: [1, 2] })).toBe(false);
    expect(isWorkerToMain({ ...message, tick: undefined })).toBe(false);
  });
});
