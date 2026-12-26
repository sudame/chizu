import { describe, expect, test } from "vitest";
import { type CoachStep, coachPhase, coachTarget, demoOf } from "./coach.ts";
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
    expect(coachTarget(water, "service-PowerPlant", open)).toBe(
      'button[data-tool="service-WaterPump"]',
    );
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
  test("道路の手本は、高速道路の端から街の側へ延びる", () => {
    const demo = demoOf(step({ id: "road" }), END, segments(HIGHWAY));
    expect(demo?.from).toEqual({ x: 40.5, y: 127.5 });
    expect(demo?.to.x).toBeCloseTo(40.5);
    expect(demo?.to.y).toBeLessThan(120);
  });

  test("施設と区画の手本は、引いた道路に接し、道路に重ならない", () => {
    const net = segments(HIGHWAY, [40, 127, 40, 90, 2]);
    for (const s of [
      step({ id: "utilities", service: "PowerPlant" }),
      step({ id: "utilities", service: "WaterPump" }),
      step({ id: "zones" }),
      step({ id: "zones", homes: true }),
    ]) {
      const corners = demoOf(s, END, net)?.shape(1) ?? [];
      const away = corners.map((p) => Math.abs(p.x - 40.5));
      expect(Math.min(...away)).toBeCloseTo(0.5);
      expect(Math.max(...away)).toBeGreaterThan(3);
      for (const p of corners) {
        expect(p.y).toBeGreaterThanOrEqual(90);
        expect(p.y).toBeLessThanOrEqual(128);
      }
    }
  });

  test("道路がなければ、施設の手本は出さない", () => {
    expect(
      demoOf(step({ id: "utilities", service: "PowerPlant" }), END, segments(HIGHWAY)),
    ).toBeNull();
  });
});

test("手は、押してから動き、終わりで消える", () => {
  expect(coachPhase(0).move).toBe(0);
  expect(coachPhase(2000).move).toBe(1);
  expect(coachPhase(2599).alpha).toBeLessThan(0.1);
});
