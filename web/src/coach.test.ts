import { describe, expect, test } from "vitest";
import { type CoachStep, type CoachTown, coachPhase, coachTarget, demoOf } from "./coach.ts";
import type { Point } from "./map/camera.ts";
import { HIGHWAY_CODE } from "./map/lanes.ts";
import { SEGMENT_STRIDE } from "./protocol/messages.ts";

const step = (part: Partial<CoachStep>): CoachStep => ({
  id: "road",
  service: null,
  homes: false,
  button: null,
  ...part,
});
const segments = (...rows: number[][]) =>
  rows.flatMap((r) => [...r, ...Array<number>(SEGMENT_STRIDE - r.length).fill(0)]);
const HIGHWAY = [40, 127, 40, 400, HIGHWAY_CODE];
const END = { x: 40, y: 127 };

describe("coachTarget", () => {
  const closed = () => false;
  const open = () => true;

  test("帯のボタン、2 段目の札、地図の順に指す", () => {
    const road = step({ id: "road" });
    expect(coachTarget(road, "none", closed)).toBe('button[data-menu="road"]');
    expect(coachTarget(road, "none", open)).toBe('button[data-tool="road-Medium"]');
    expect(coachTarget(road, "road-Small", open)).toBe("map");
    // 種類を変える道具では、道路を引けない
    expect(coachTarget(road, "upgrade-Small", closed)).toBe('button[data-menu="road"]');
  });

  test("施設と区画は、まだ足りないものを勧める", () => {
    const water = step({ id: "utilities", service: "WaterPump" });
    expect(coachTarget(water, "none", closed)).toBe('button[data-menu="utility"]');
    expect(coachTarget(water, "service-PowerPlant", open)).toBe(
      'button[data-tool="service-WaterPump"]',
    );
    expect(coachTarget(water, "service-WaterPump", closed)).toBe("map");
    // 指で仮に置いたあとは、決めるボタンを指す
    expect(coachTarget(water, "service-WaterPump", closed, true)).toBe("#ghost-place");
    const jobs = step({ id: "zones", homes: true });
    expect(coachTarget(jobs, "zone-Residential", open)).toBe('button[data-tool="zone-Commercial"]');
    expect(coachTarget(jobs, "zone-Office", open)).toBe("map");
  });

  test("待つ手順では、押すボタンを指す", () => {
    expect(coachTarget(step({ id: "wait", button: "#pause" }), "none", closed)).toBe("#pause");
    expect(coachTarget(step({ id: "done" }), "none", closed)).toBeNull();
  });
});

describe("demoOf", () => {
  const sizes = { PowerPlant: { width: 4, depth: 4 }, WaterPump: { width: 2, depth: 2 } };
  const town = (net: number[], isFree: CoachTown["isFree"] = () => true): CoachTown => ({
    end: END,
    segments: net,
    isFree,
    siteOf: (service) => sizes[service as keyof typeof sizes],
  });
  const tilesOf = (corners: Point[]) => {
    const [xs, ys] = [corners.map((p) => p.x), corners.map((p) => p.y)];
    return { x0: Math.min(...xs), x1: Math.max(...xs), y0: Math.min(...ys), y1: Math.max(...ys) };
  };
  const steps = [
    step({ id: "utilities", service: "PowerPlant" }),
    step({ id: "utilities", service: "WaterPump" }),
    step({ id: "zones" }),
    step({ id: "zones", homes: true }),
  ];

  test("道路の手本は、高速道路の端から街の側へ延びる", () => {
    const demo = demoOf(step({ id: "road" }), town(segments(HIGHWAY)));
    expect(demo?.from).toEqual({ x: 40.5, y: 127.5 });
    expect(demo?.to.x).toBeCloseTo(40.5);
    expect(demo?.to.y).toBeLessThan(120);
  });

  test("施設と区画の手本は、どの向きに引いた道路でも、道路の脇にちょうど接する", () => {
    for (const road of [
      [40, 127, 40, 90, 2],
      [40, 90, 40, 127, 2],
    ]) {
      for (const s of steps) {
        const box = tilesOf(demoOf(s, town(segments(HIGHWAY, road)))?.shape(1) ?? []);
        expect(box.x1 === 40 || box.x0 === 41).toBe(true);
        expect(box.y0).toBeGreaterThanOrEqual(90);
        expect(box.y1).toBeLessThanOrEqual(128);
      }
    }
  });

  test("空いていない側と場所を避け、空きがなければ出さない", () => {
    const net = segments(HIGHWAY, [40, 127, 40, 90, 2]);
    // 東側は使えず、西側は y が 100 以上だけ空いている
    const isFree = (x: number, y: number) => x < 40 && y >= 100;
    for (const s of steps) {
      const box = tilesOf(demoOf(s, town(net, isFree))?.shape(1) ?? []);
      expect(box.x1).toBe(40);
      expect(box.y0).toBe(100);
      expect(
        demoOf(
          s,
          town(net, () => false),
        ),
      ).toBeNull();
    }
  });

  test("斜めの道路と高速道路の脇では、施設と区画の手本を出さない", () => {
    const net = segments(HIGHWAY, [40, 127, 20, 107, 2]);
    for (const s of steps) {
      expect(demoOf(s, town(net))).toBeNull();
    }
  });
});

test("手は、押してから動き、終わりで消える", () => {
  expect(coachPhase(0).move).toBe(0);
  expect(coachPhase(2000).move).toBe(1);
  expect(coachPhase(2599).alpha).toBeLessThan(0.1);
});

test("マウスでの道路の手本は、始点と終点で押し、動かすあいだは離す", () => {
  const press = (t: number) => coachPhase(2600 * t, true).press;
  expect(press(0.075)).toBeCloseTo(1);
  expect(press(0.4)).toBe(0);
  expect(press(0.725)).toBeCloseTo(1);
  expect(coachPhase(2600 * 0.4).press).toBe(1);
});
