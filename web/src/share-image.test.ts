import { describe, expect, test } from "vitest";
import { Camera, MIN_ZOOM } from "./map/camera.ts";
import { HIGHWAY_CODE } from "./map/lanes.ts";
import { cityBox, cityShot, viewFrame, viewShot } from "./share-image.ts";

describe("街を囲む範囲", () => {
  test("建物、施設、道路をすべて含む", () => {
    const buildings = [3, 4, 5, 6, 1, 1, 0];
    const facilities = [-10, 0, -8, 2, 1];
    const segments = [0, 20, 0, 0, 1];
    const tracks = [2, 5, 9, 5, 0];
    expect(cityBox(buildings, facilities, segments, tracks)).toEqual({
      minX: -10,
      minY: 0,
      maxX: 10,
      maxY: 21,
    });
  });

  test("高速道路だけの街には、範囲がない", () => {
    expect(cityBox([], [], [0, 0, 500, 0, HIGHWAY_CODE], [])).toBeNull();
  });
});

describe("街全体の写し方", () => {
  test.each([
    ["小さな街", { minX: 0, minY: 0, maxX: 4, maxY: 4 }],
    ["横に長い街", { minX: -200, minY: 10, maxX: 300, maxY: 40 }],
    ["縦に長い街", { minX: 0, minY: -300, maxX: 20, maxY: 200 }],
    ["倍率の下限でも画面に収まらない街", { minX: -2000, minY: -900, maxX: 1500, maxY: 900 }],
  ])("%s が画像に収まり、画像の大きさは変わらない", (_, box) => {
    const { camera, viewport, dpr } = cityShot(box);
    const min = camera.worldToScreen(box.minX, box.minY, viewport);
    const max = camera.worldToScreen(box.maxX, box.maxY, viewport);
    expect(min.x).toBeGreaterThan(0);
    expect(min.y).toBeGreaterThan(0);
    expect(max.x).toBeLessThan(viewport.width);
    expect(max.y).toBeLessThan(viewport.height);
    expect(camera.zoom).toBeGreaterThanOrEqual(MIN_ZOOM);
    expect(Math.round(viewport.width * dpr)).toBe(1600);
    expect(Math.round(viewport.height * dpr)).toBe(840);
  });
});

test("見えている画面は、画面の比のまま、長い辺を抑えて写す", () => {
  const camera = new Camera(10, 20, 8);
  const { viewport, dpr } = viewShot(camera, { width: 390, height: 844 });
  expect(viewport).toEqual({ width: 390, height: 844 });
  expect(844 * dpr).toBeLessThanOrEqual(2400);
  // 写しなので、あとで画面を動かしても変わらない
  const shot = viewShot(camera, { width: 1280, height: 720 });
  camera.x = 99;
  expect(shot.camera.x).toBe(10);
});

test("見えている画面の位置を、街全体の画像の中の割合で求める", () => {
  const city = { camera: new Camera(0, 0, 2), viewport: { width: 800, height: 400 }, dpr: 2 };
  const view = { camera: new Camera(50, 0, 8), viewport: { width: 400, height: 400 }, dpr: 1 };
  expect(viewFrame(city, view)).toEqual({ left: 0.5625, top: 0.375, width: 0.125, height: 0.25 });
});
