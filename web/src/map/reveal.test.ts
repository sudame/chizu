import { describe, expect, it } from "vitest";
import { centerShift, Glide, revealShift } from "./reveal.ts";

describe("centerShift", () => {
  const free = { left: 0, top: 100, right: 400, bottom: 500 };
  it("見えていれば動かさず、隠れていれば空いた所の真ん中へ出す", () => {
    expect(centerShift({ x: 200, y: 450 }, free)).toBeNull();
    expect(centerShift({ x: 200, y: 600 }, free)).toEqual({ dx: 0, dy: -300 });
    expect(centerShift({ x: -50, y: 300 }, free)).toEqual({ dx: 250, dy: 0 });
  });
});

describe("revealShift", () => {
  const phone = { left: 12, top: 92, right: 276, bottom: 560 };
  it("狭い画面では、欄と下の部品のあいだへ下げる", () => {
    expect(revealShift({ x: 195, y: 420 }, phone, { right: 390, bottom: 730 })).toEqual({
      dx: 0,
      dy: 225,
    });
  });
  it("欄が下まで伸びていても、下の部品には重ねない", () => {
    const tall = { ...phone, bottom: 725 };
    expect(revealShift({ x: 195, y: 420 }, tall, { right: 390, bottom: 730 })?.dy).toBe(294);
  });
  it("左下の部品にも隠れるなら、その右へよける", () => {
    const corner = { left: 12, top: 638, right: 176, bottom: 726 };
    const free = { right: 390, bottom: 730 };
    expect(revealShift({ x: 100, y: 420 }, phone, free, corner)).toEqual({ dx: 108, dy: 225 });
    expect(revealShift({ x: 230, y: 420 }, phone, free, corner)?.dx).toBe(0);
  });
  it("広い画面では、欄の右へ出す", () => {
    expect(revealShift({ x: 100, y: 300 }, phone, { right: 1290, bottom: 640 })).toEqual({
      dx: 256,
      dy: 0,
    });
  });
  it("見えているものは動かさない", () => {
    expect(revealShift({ x: 330, y: 300 }, phone, { right: 390, bottom: 730 })).toBeNull();
    expect(revealShift({ x: 195, y: 600 }, phone, { right: 390, bottom: 730 })).toBeNull();
  });
});

describe("Glide", () => {
  it("分けて動かした量の合計が、決めた量になる", () => {
    const glide = new Glide();
    glide.start({ dx: 0, dy: 100 }, 0);
    let sum = 0;
    for (const now of [16, 90, 200, 400]) {
      sum += glide.step(now)?.dy ?? 0;
    }
    expect(sum).toBeCloseTo(100);
    expect(glide.step(500)).toBeNull();
  });
  it("動きを控える設定では、1 回で動かす", () => {
    const glide = new Glide();
    glide.start({ dx: 50, dy: 0 }, 0);
    expect(glide.step(1, true)).toEqual({ dx: 50, dy: 0 });
  });
});
