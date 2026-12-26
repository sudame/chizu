import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { TICKS_PER_SECOND } from "./map/mover-interpolation.ts";
import {
  advanceWithin,
  BAR_SPEEDS,
  describeSpeed,
  EXTRA_SPEEDS,
  FINE_MAX_TICKS_PER_SECOND,
  isCoarseSpeed,
  nearestSpeed,
  stepBudget,
  tickRate,
} from "./speed.ts";

const FRAME_MS = 1000 / 60;
const TICKS_PER_DAY = 7_200;

// 1 秒ぶんのフレームを回して、進んだ tick 数と 1 フレームごとの tick 数を返す
function runOneSecond(rate: number): { total: number; perFrame: number[] } {
  let budget = 0;
  const perFrame: number[] = [];
  for (let i = 0; i < 60; i++) {
    const step = stepBudget(budget, FRAME_MS, rate, false, 0.25);
    budget = step.budget;
    perFrame.push(step.ticks);
  }
  return { total: perFrame.reduce((a, b) => a + b, 0), perFrame };
}

const source = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

describe("Rust との写し", () => {
  it("等速の tick 数は chizu-core の TICKS_PER_SECOND_AT_NORMAL_SPEED と同じ", () => {
    const rust = source("../../crates/chizu-core/src/clock.rs").match(
      /pub const TICKS_PER_SECOND_AT_NORMAL_SPEED: u32 = (\d+);/,
    );
    expect(Number(rust?.[1])).toBe(TICKS_PER_SECOND);
  });

  it("いちばん速い段は chizu-core の SimSpeed::MAX と同じ", () => {
    const rust = source("../../crates/chizu-core/src/command.rs").match(
      /pub const MAX: SimSpeed = SimSpeed\((\d+)\);/,
    );
    expect(Math.max(...BAR_SPEEDS, ...EXTRA_SPEEDS)).toBe(Number(rust?.[1]));
  });

  it("移動を 1 人ずつ動かさない速さの境目は chizu-core と同じで、いまの段では 48 倍と最高速である", () => {
    const rust = source("../../crates/chizu-core/src/command.rs").match(
      /pub const FINE_MAX_TICKS_PER_SECOND: u32 = (\d+);/,
    );
    expect(FINE_MAX_TICKS_PER_SECOND).toBe(Number(rust?.[1]));
    expect([...BAR_SPEEDS, ...EXTRA_SPEEDS].filter(isCoarseSpeed)).toEqual([48, 288]);
  });

  it("index.html のボタンは段の並びと同じ", () => {
    const html = source("../index.html");
    const speedsIn = (id: string) => {
      const start = html.indexOf(`id="${id}"`);
      const end = html.indexOf("</div>", start);
      return [...html.slice(start, end).matchAll(/data-speed="([\d.]+)"([^>]*)>([^<]*)</g)].map(
        // 帯のボタンは絵なので、読み上げの名前を見る
        (m) => [Number(m[1]), /aria-label="([^"]*)"/.exec(m[2] ?? "")?.[1] ?? m[3]],
      );
    };
    expect(speedsIn("speeds")).toEqual(BAR_SPEEDS.map((s) => [s, `${s} 倍`]));
    expect(speedsIn("controls")).toEqual(EXTRA_SPEEDS.map((s) => [s, `${s} 倍`]));
  });
});

describe("速さの段", () => {
  it("1 日を 24 分、4 分、30 秒、5 秒で回す", () => {
    const daySeconds = [...BAR_SPEEDS, ...EXTRA_SPEEDS].map(
      (s) => TICKS_PER_DAY / tickRate(TICKS_PER_SECOND, s),
    );
    expect(daySeconds).toEqual([24 * 60, 4 * 60, 30, 5]);
  });
});

describe("nearestSpeed", () => {
  it("段にある速さはそのまま返す", () => {
    for (const s of [...BAR_SPEEDS, ...EXTRA_SPEEDS]) {
      expect(nearestSpeed(s)).toBe(s);
    }
  });

  it("前の帯の 4 倍と 16 倍は、tick/秒の比が近い 6 倍にそろえる", () => {
    // 4 倍は 20 tick/秒で 6 倍（30）との比が 1.5、16 倍は 80 tick/秒で 6 倍との比が 2.7、48 倍（240）との比が 3
    expect(nearestSpeed(4)).toBe(6);
    expect(nearestSpeed(16)).toBe(6);
  });

  it("あいだの速さは、比の近いほうにそろえる", () => {
    expect(nearestSpeed(2)).toBe(1);
    expect(nearestSpeed(3)).toBe(6);
    expect(nearestSpeed(17)).toBe(48);
    expect(nearestSpeed(117)).toBe(48);
    expect(nearestSpeed(118)).toBe(288);
  });
});

describe("stepBudget", () => {
  it("1 倍では 1 秒に 5 tick、12 フレームに 1 回だけ進む", () => {
    const { total, perFrame } = runOneSecond(tickRate(TICKS_PER_SECOND, 1));
    expect(total).toBe(5);
    expect(Math.max(...perFrame)).toBe(1);
    expect(perFrame.slice(0, 24).filter((t) => t > 0)).toHaveLength(2);
  });

  it("288 倍では 1 秒に 1440 tick 進む", () => {
    expect(runOneSecond(tickRate(TICKS_PER_SECOND, 288)).total).toBe(1440);
  });

  it("止めているあいだは進まず、端数も捨てる", () => {
    const step = stepBudget(0.9, 1000, TICKS_PER_SECOND, true, 0.25);
    expect(step).toEqual({ ticks: 0, budget: 0 });
  });

  it("遅れが上限を超えたぶんは捨てる", () => {
    const step = stepBudget(0, 10_000, tickRate(TICKS_PER_SECOND, 6), false, 0.25);
    expect(step.ticks).toBe(7);
  });
});

describe("advanceWithin", () => {
  // 1 tick に `ms` かかる街を進める
  function advance(ticks: number, limitMs: number, ms: number) {
    let clock = 0;
    let advanced = 0;
    const done = advanceWithin(
      ticks,
      limitMs,
      () => clock,
      (n) => {
        advanced += n;
        clock += n * ms;
      },
    );
    expect(done).toBe(advanced);
    return { done, clock };
  }

  it("時間の中に収まれば、すべて進める", () => {
    expect(advance(24, 100, 1).done).toBe(24);
    expect(advance(3, 100, 1).done).toBe(3);
    expect(advance(0, 100, 1).done).toBe(0);
  });

  it("時間を過ぎたら、残りを次に回す", () => {
    const { done, clock } = advance(360, 100, 1);
    expect(done).toBeLessThan(360);
    expect(clock).toBeGreaterThanOrEqual(100);
    expect(clock).toBeLessThan(110);
  });

  it("1 tick がどれだけ重くても、少しは進む", () => {
    expect(advance(360, 100, 1_000).done).toBe(2);
  });

  it("残りを次に回しても、遅れは上限より溜まらず、止めたり遅くしたりすれば捨てる", () => {
    const rate = tickRate(TICKS_PER_SECOND, 288);
    let budget = 0;
    for (let i = 0; i < 20; i++) {
      const step = stepBudget(budget, 100, rate, false, 0.25);
      expect(step.ticks).toBeLessThanOrEqual(rate * 0.25);
      budget = step.budget + step.ticks - advance(step.ticks, 100, 5).done;
    }
    expect(budget).toBeGreaterThan(100);
    expect(stepBudget(budget, 0, rate, true, 0.25).ticks).toBe(0);
    expect(stepBudget(budget, 0, TICKS_PER_SECOND, false, 0.25).ticks).toBe(1);
  });
});

describe("HUD の速度", () => {
  it("倍率をそのまま出す", () => {
    expect(describeSpeed(1)).toBe("速度 1 倍");
    expect(describeSpeed(288)).toBe("速度 288 倍");
  });
});
