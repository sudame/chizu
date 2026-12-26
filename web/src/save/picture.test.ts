import { expect, test } from "vitest";
import { PICTURE, pictureFrame } from "./picture.ts";

test("街の範囲が、余白を残して絵の真ん中に収まる", () => {
  for (const box of [
    { minX: 0, minY: 0, maxX: 400, maxY: 20 },
    { minX: -50, minY: 10, maxX: -20, maxY: 500 },
    { minX: 30, minY: 30, maxX: 31, maxY: 31 },
  ]) {
    const { scale, x, y } = pictureFrame(box);
    expect(scale).toBeLessThanOrEqual(5);
    const left = (box.minX - x) * scale;
    const top = (box.minY - y) * scale;
    expect(left).toBeGreaterThanOrEqual(12 - 1e-9);
    expect(top).toBeGreaterThanOrEqual(12 - 1e-9);
    expect(left).toBeCloseTo(PICTURE.width - (box.maxX - x) * scale);
    expect(top).toBeCloseTo(PICTURE.height - (box.maxY - y) * scale);
  }
});
