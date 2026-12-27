import { describe, expect, it } from "vitest";
import { ghostBarPlace } from "./ghost-bar.ts";

const size = { width: 160, height: 48 };
const view = { width: 390, height: 844 };

describe("ghostBarPlace", () => {
  it("敷地の上に、真ん中をそろえて置く", () => {
    const site = { min: { x: 180, y: 400 }, max: { x: 220, y: 440 } };
    expect(ghostBarPlace(site, size, view)).toEqual({ x: 120, y: 340 });
  });

  it("画面の端と、上下の帯には重ねない", () => {
    const corner = { min: { x: 0, y: 100 }, max: { x: 20, y: 120 } };
    expect(ghostBarPlace(corner, size, view)).toEqual({ x: 12, y: 112 });
    const bottom = { min: { x: 370, y: 830 }, max: { x: 390, y: 844 } };
    expect(ghostBarPlace(bottom, size, view)).toEqual({ x: 218, y: 664 });
  });

  it("敷地が画面の外なら出さない", () => {
    const out = { min: { x: 400, y: 100 }, max: { x: 420, y: 120 } };
    expect(ghostBarPlace(out, size, view)).toBeNull();
  });
});
