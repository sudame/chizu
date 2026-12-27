import { describe, expect, it } from "vitest";
import { layout } from "../protocol/snapshot.ts";
import { KIND_MISSED, KIND_WALK, STILL_BIT } from "./movers.ts";
import { PARKED_CAR_WORDS, type ParkedCars } from "./parked.ts";
import {
  MAX_DRAWN_BACK,
  MAX_DRAWN_FRONT,
  PlatformCrowd,
  type PlatformRecord,
  parsePlatforms,
  standingAt,
} from "./platform-crowd.ts";
import type { RailStation } from "./station.ts";

// 道路が下にある駅。線路の中心線は y = 21.5 である
const STATION: RailStation = {
  min: { x: 10, y: 20 },
  max: { x: 19, y: 22 },
  toward: { x: 0, y: 1 },
  doors: [],
};
const VIEW = { minX: 0, minY: 0, maxX: 40, maxY: 40 };
/** 道路の側のホームに面した線路に、列車が止まっている。 */
const TRAIN = () => [11.25, 13.75, 16.25, 18.75].map((x) => ({ x, y: 21.7 }));
const record = (over: Partial<PlatformRecord> = {}): PlatformRecord => ({
  x: 10,
  y: 20,
  front: true,
  waiting: 0,
  missed: 0,
  ...over,
});

/** 1 倍速で時刻 `now`（ミリ秒）の枠。 */
const at = (now: number, paused = false) => ({
  tick: Math.floor(now / 200),
  speed: 1,
  paused,
  now,
});

function people(p: ParkedCars | null) {
  if (p === null) {
    throw new Error("並びがない");
  }
  const floats = new Float32Array(p.words.buffer);
  return Array.from({ length: p.count }, (_, i) => {
    const w = i * PARKED_CAR_WORDS;
    const kind = (p.words[w + 2] ?? 0) >>> 16;
    return {
      x: p.origin.x + (floats[w] ?? 0),
      y: p.origin.y + (floats[w + 1] ?? 0),
      kind: kind & ~STILL_BIT,
      still: (kind & STILL_BIT) !== 0,
    };
  });
}

function crowd(): PlatformCrowd {
  const c = new PlatformCrowd();
  c.setStations([STATION]);
  return c;
}

describe("standingAt", () => {
  const spots = (count: number, front: boolean) =>
    Array.from({ length: count }, (_, k) => standingAt(k, front));

  it("線路と駅舎にかからず、上限の人数まで別々の所に立つ", () => {
    for (const front of [true, false]) {
      const all = spots(front ? MAX_DRAWN_FRONT : MAX_DRAWN_BACK, front);
      for (const { s, d } of all) {
        expect(Math.abs(s)).toBeLessThan(5);
        expect(Math.abs(d)).toBeGreaterThan(0.58);
        expect(Math.abs(d)).toBeLessThan(front ? 0.95 : 1.5);
        expect(d > 0).toBe(front);
      }
      expect(new Set(all.map(({ s, d }) => `${s},${d}`)).size).toBe(all.length);
    }
  });

  it("少ないうちは線路の近くに集まり、増えるとホームの奥まで埋まる", () => {
    const mean = (count: number) =>
      spots(count, false).reduce((sum, { d }) => sum + Math.abs(d), 0) / count;
    expect(mean(30)).toBeLessThan(mean(300));
    expect(mean(300)).toBeLessThan(mean(MAX_DRAWN_BACK));
    // 端から端まで、どこかの扉の前に人がいる
    for (let k = -5; k < 5; k += 2) {
      expect(spots(40, false).some(({ s }) => s >= k && s < k + 2)).toBe(true);
    }
  });
});

describe("PlatformCrowd", () => {
  it("待っている人を 1 人ずつ立たせ、先に並んだ乗り損ねた人を赤にする", () => {
    const got = people(
      crowd().update([record({ waiting: 30, missed: 8 })], at(0), 20, VIEW, TRAIN),
    );
    expect(got).toHaveLength(30);
    expect(got.map((p) => p.kind === KIND_MISSED)).toEqual(got.map((_, i) => i < 8));
    expect(got.every((p) => p.still && p.y > 21.5 && p.y < 23)).toBe(true);
    const back = people(
      crowd().update([record({ waiting: 3, front: false })], at(0), 20, VIEW, TRAIN),
    );
    expect(back.every((p) => p.kind === KIND_WALK && p.y > 20 && p.y < 21.5)).toBe(true);
  });

  it("人が減ると、列車の扉へ歩いてから消える。止めているあいだは動かない", () => {
    const c = crowd();
    c.update([record({ waiting: 30 })], at(0), 20, VIEW, TRAIN);
    expect(people(c.update([], at(100), 20, VIEW, TRAIN))).toHaveLength(30);
    let now = 100;
    const run = (ms: number, paused = false) => {
      let last: ParkedCars | null = null;
      for (const end = now + ms; now < end; ) {
        now += 100;
        last = c.update([], at(now, paused), 20, VIEW, TRAIN) ?? last;
      }
      return people(last);
    };
    const midway = run(1500);
    expect(midway.some((p) => !p.still && Math.abs(p.y - 21.5) < 0.6)).toBe(true);
    expect(run(1000, true)).toEqual(midway);
    expect(run(4000)).toHaveLength(0);
    const builds = c.builds;
    c.update([], at(now + 100), 20, VIEW, TRAIN);
    expect(c.builds).toBe(builds);
  });

  it("列車がいないのに減った人は、線路へ降りずにホームの外へ出る", () => {
    for (const cars of [[], [{ x: 15, y: 21.3 }], [{ x: 25, y: 21.7 }]]) {
      const c = crowd();
      c.update([record({ waiting: 10 })], at(0), 20, VIEW, () => cars);
      const walking: number[] = [];
      for (let now = 100; now < 1500; now += 100) {
        const p = c.update([record({ waiting: 4 })], at(now), 20, VIEW, () => cars);
        walking.push(...people(p).map((q) => q.y));
      }
      expect(Math.min(...walking)).toBeGreaterThan(22);
      expect(Math.max(...walking)).toBeGreaterThan(22.6);
    }
  });

  it("どの速さでも、歩いて来た人は立つ所で立ち止まる", () => {
    for (const speed of [1, 6, 48, 288]) {
      const c = crowd();
      const step = (now: number, waiting: number) =>
        c.update(
          [record({ waiting })],
          { tick: Math.floor((now * speed) / 200), speed, paused: false, now },
          20,
          VIEW,
          TRAIN,
        );
      step(0, 10);
      let last = step(16, 12);
      for (let now = 32; now < 2000; now += 16) {
        last = step(now, 12) ?? last;
      }
      const got = people(last);
      expect(got.every((p) => p.still)).toBe(true);
      const spots = got.map((_, k) => 21.5 + standingAt(k, true).d);
      got.forEach((p, k) => {
        expect(p.y).toBeCloseTo(spots[k] ?? 0, 4);
      });
    }
  });

  it("空のホームに最初に来た人も、歩いて来る", () => {
    const c = crowd();
    c.update([], at(0), 20, VIEW, TRAIN);
    const got = people(c.update([record({ waiting: 1 })], at(100), 20, VIEW, TRAIN));
    expect(got.map((p) => p.still)).toEqual([false]);
  });

  it("乗る途中で列車が動き出したら、車両のない線路へは歩かない", () => {
    const c = crowd();
    c.update([record({ waiting: 60 })], at(0), 20, VIEW, TRAIN);
    c.update([], at(100), 20, VIEW, TRAIN);
    const gone = () => [{ x: 11.25, y: 21.7 }];
    const left = people(c.update([], at(200), 20, VIEW, gone));
    expect(left.length).toBeGreaterThan(0);
    expect(left.length).toBeLessThan(60);
    expect(left.every((p) => p.x < 13.5)).toBe(true);
    expect(c.update([], at(300), 20, VIEW, () => [])?.count).toBe(0);
  });

  it("引いているあいだに人がいなくなった駅へ、寄り直しても前の人を残さない", () => {
    const c = crowd();
    expect(c.update([record({ waiting: 10 })], at(0), 20, VIEW, TRAIN)?.count).toBe(10);
    expect(c.update([], at(100), 8, VIEW, TRAIN)).toBeNull();
    expect(c.update([], at(200), 20, VIEW, TRAIN)?.count).toBe(0);
    expect(c.update([], at(300), 20, VIEW, TRAIN)).toBeNull();
  });

  it("あとから来た人は、前からいる人を動かさずに加わる", () => {
    const c = crowd();
    const before = people(c.update([record({ waiting: 10 })], at(0), 20, VIEW, TRAIN));
    const after = people(c.update([record({ waiting: 12 })], at(100), 20, VIEW, TRAIN));
    expect(after.slice(0, 10)).toEqual(before);
    expect(after.slice(10).every((p) => !p.still)).toBe(true);
  });

  it("引いているあいだと、画面の外の駅では描かず、人数には上限を付ける", () => {
    const c = crowd();
    const full = [record({ waiting: 5000, missed: 5000 })];
    expect(c.update(full, at(0), 8, VIEW, TRAIN)).toBeNull();
    expect(c.update(full, at(0), 20, { ...VIEW, maxX: 5 }, TRAIN)?.count).toBe(0);
    expect(c.update(full, at(0), 20, VIEW, TRAIN)?.count).toBe(MAX_DRAWN_FRONT);
    // 画面から出たら、並びを空にする
    expect(c.update(full, at(100), 20, { ...VIEW, maxX: 5 }, TRAIN)?.count).toBe(0);
  });
});

describe("parsePlatforms", () => {
  it("枠の語を読む", () => {
    const words = new Int32Array(layout.platformWords);
    const w = layout.platform;
    words[w.x] = -5;
    words[w.y] = 8;
    words[w.front] = 1;
    words[w.waiting] = 42;
    words[w.missed] = 3;
    expect(parsePlatforms(words)).toEqual([{ x: -5, y: 8, front: true, waiting: 42, missed: 3 }]);
  });
});
