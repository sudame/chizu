import { describe, expect, test } from "vitest";
import { loadingProgress } from "./loading-progress.ts";

describe("loadingProgress", () => {
  test("ダウンロードから地図が見えるまで、戻らずに端まで伸びる", () => {
    const p = loadingProgress();
    const seen = [p.value];
    for (const step of [
      () => p.download(0.3),
      () => p.download(1),
      () => p.started(),
      () => p.city(),
      () => p.finish(),
    ]) {
      step();
      seen.push(p.value);
    }
    expect(seen).toEqual([...new Set(seen)].sort((a, b) => a - b));
    expect(seen.at(-1)).toBe(1);
  });

  test("見込みより多く届いても、ダウンロードの分を超えない", () => {
    const p = loadingProgress();
    p.download(1);
    const full = p.value;
    p.download(1.5);
    expect(p.value).toBe(full);
  });

  test("街を選んだあとは始めから伸ばし、再生の割合に合わせる", () => {
    const p = loadingProgress();
    p.download(1);
    p.started();
    const before = p.value;
    p.restart();
    const start = p.value;
    expect(start).toBeLessThan(before);
    p.restore(0);
    expect(p.value).toBe(start);
    p.restore(0.5);
    const half = p.value;
    p.restore(1);
    expect(half - start).toBeCloseTo(p.value - half);
  });

  test("選ばずに街を開くときは、ダウンロードの続きから伸ばす", () => {
    const p = loadingProgress();
    p.started();
    const start = p.value;
    p.restore(0);
    expect(p.value).toBe(start);
    p.restore(1);
    expect(p.value).toBeGreaterThan(start);
  });
});
