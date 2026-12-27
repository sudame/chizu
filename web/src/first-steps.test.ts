import { describe, expect, test } from "vitest";
import {
  currentStep,
  highwayEnd,
  isHighwayJoined,
  NO_PROGRESS,
  STEP_COUNT,
  startView,
  zonedKinds,
} from "./first-steps.ts";
import { HIGHWAY_CODE } from "./map/lanes.ts";
import { NODE_STRIDE, SEGMENT_STRIDE, TILE_ZONE_SHIFT } from "./protocol/messages.ts";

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

test("時間が止まっていたら、待つ手順で一時停止を解いてもらう", () => {
  const zoned = { ...NO_PROGRESS, road: true, power: true, water: true, homes: true, jobs: true };
  expect(currentStep({ ...zoned, paused: true }).step.target).toBe("#pause");
  expect(currentStep({ ...zoned, paused: true, population: 1 }).step.id).toBe("done");
});

test("区画は、買った土地のマスのバイトから数える", () => {
  const chunk = (owned: boolean, ...zones: number[]) => ({
    owned,
    tiles: Uint8Array.from(zones, (z) => (z << TILE_ZONE_SHIFT) | 1),
  });
  expect(zonedKinds([chunk(true, 0, 0)])).toEqual({ homes: false, jobs: false });
  expect(zonedKinds([chunk(true, 0, 5)])).toEqual({ homes: true, jobs: false });
  expect(zonedKinds([chunk(true, 3), chunk(false, 1)])).toEqual({ homes: false, jobs: true });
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
      { width: 1024, height: 768 },
      { width: 844, height: 390 },
    ]) {
      const at = startView({ x: 40, y: 127 }, inside, viewport, 8);
      const endY = viewport.height / 2 + (127.5 - at.y) * 8;
      expect(endY).toBeGreaterThan(viewport.height * 0.4);
      expect(endY).toBeLessThanOrEqual(viewport.height * 0.75);
      // 開いた道具の 2 段目に隠れない
      if (viewport.height > 480) {
        expect(endY).toBeLessThan(viewport.height - (viewport.width <= 1200 ? 325 : 250));
      }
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
