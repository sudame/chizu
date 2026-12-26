import { describe, expect, test } from "vitest";
import {
  currentStep,
  highwayEnd,
  isHighwayJoined,
  NO_PROGRESS,
  STEP_COUNT,
  startView,
} from "./first-steps.ts";
import { HIGHWAY_CODE } from "./map/lanes.ts";
import { NODE_STRIDE, SEGMENT_STRIDE } from "./protocol/messages.ts";

const SMALL = 1;
const segments = (...rows: number[][]) =>
  new Float64Array(
    rows.flatMap((r) => [...r, ...Array<number>(SEGMENT_STRIDE - r.length).fill(0)]),
  );
const nodes = (...rows: number[][]) =>
  new Float64Array(rows.flatMap((r) => [...r, ...Array<number>(NODE_STRIDE - r.length).fill(0)]));

const HIGHWAY = [40, 127, 40, 400, HIGHWAY_CODE];
const NODES = nodes([40, 127, 0, 0], [40, 400, 0, 1]);

describe("手順の進み方", () => {
  const road = { ...NO_PROGRESS, road: true };
  const utilities = { ...road, power: true, water: true };
  const zones = { ...utilities, homes: true, jobs: true };

  test("道路、施設、区画、待つ、の順に進む", () => {
    const ids = [NO_PROGRESS, road, utilities, zones, { ...zones, population: 1 }].map(
      (p) => currentStep(p).step.id,
    );
    expect(ids).toEqual(["road", "utilities", "zones", "wait", "done"]);
    expect(currentStep({ ...zones, population: 1 }).index).toBeGreaterThan(STEP_COUNT);
  });

  test("先に置いたものは、残りの案内から外す", () => {
    expect(currentStep({ ...road, power: true }).step.title).toBe("浄水場を置く");
    expect(currentStep({ ...utilities, homes: true }).step.title).toBe("働く所の区画を塗る");
    expect(currentStep({ ...utilities, jobs: true }).step.title).toBe("住む所の区画を塗る");
  });
});

describe("高速道路の端", () => {
  test("外の世界につながる端でないほうを返す", () => {
    expect(highwayEnd(segments(HIGHWAY), NODES)).toEqual({ x: 40, y: 127 });
  });

  test("高速道路が 2 つの区間に分かれていても、継ぎ目を端と取り違えない", () => {
    const split = segments([40, 200, 40, 400, HIGHWAY_CODE], [40, 127, 40, 200, HIGHWAY_CODE]);
    expect(highwayEnd(split, nodes([40, 200, 0, 0], [40, 127, 0, 0], [40, 400, 0, 1]))).toEqual({
      x: 40,
      y: 127,
    });
  });

  test("端に道路がつながったときだけ、つながったとみなす", () => {
    const end = { x: 40, y: 127 };
    const away = [38, 127, 38, 96, SMALL];
    const joined = [40, 127, 40, 96, SMALL];
    expect(isHighwayJoined(segments(HIGHWAY), NODES, end)).toBe(false);
    expect(isHighwayJoined(segments(HIGHWAY, away), NODES, end)).toBe(false);
    expect(isHighwayJoined(segments(HIGHWAY, joined), NODES, end)).toBe(true);
  });
});

describe("見始める位置", () => {
  const inside = { x: 32, y: 32 };

  test("端を画面の中に入れ、街をつくる側を広く取る", () => {
    for (const viewport of [
      { width: 1280, height: 720 },
      { width: 390, height: 664 },
    ]) {
      const at = startView({ x: 40, y: 127 }, inside, viewport, 4);
      const endY = viewport.height / 2 + (127.5 - at.y) * 4;
      expect(endY).toBeGreaterThan(viewport.height / 2);
      expect(endY).toBeLessThan(viewport.height * 0.75);
    }
  });

  test("真ん中が端と同じなら、端を見る", () => {
    expect(
      startView({ x: 32, y: 32 }, { x: 32.5, y: 32.5 }, { width: 800, height: 600 }, 4),
    ).toEqual({
      x: 32.5,
      y: 32.5,
    });
  });
});
