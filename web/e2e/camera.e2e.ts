import type { Page } from "@playwright/test";
import { colorDistance, GROUND } from "./colors.ts";
import { expect, type Game, test } from "./fixtures.ts";

const MIN_ZOOM = "1";
const MAX_ZOOM = "128";
const CENTER = { x: 640, y: 360 };

/** 倍率が端に着くまで、画面の真ん中でホイールを回す。 */
async function wheelToEnd(page: Page, game: Game, deltaY: number, zoom: string): Promise<void> {
  await page.mouse.move(CENTER.x, CENTER.y);
  for (let i = 0; i < 20; i++) {
    await page.mouse.wheel(0, deltaY);
  }
  await expect(game.map).toHaveAttribute("data-zoom", zoom);
}

test("縮小は下限で止まり、まわりのチャンクも描かれ、物差しは 1 km を示す", async ({
  page,
  game,
}) => {
  await game.open([], 1);
  await game.hideTheme();
  const drawn = await game.waitAllDrawn();
  await wheelToEnd(page, game, 400, MIN_ZOOM);
  await expect.poll(() => game.waitAllDrawn()).toBeGreaterThan(drawn);
  // 倍率 1 では 1 ピクセルが 8m なので、140px に収まる 1、2、5 の長さは 1 km になる
  const scale = page.locator("#scale");
  await expect(scale).toHaveAttribute("data-meters", "1000");
  await expect(scale).toHaveAttribute("data-px", "125");
  await expect(scale.locator("[data-scale-label]")).toHaveText("1 km");
  await expect(page.locator("#zoom-out")).toBeDisabled();
  await expect(page.locator("#zoom-in")).toBeEnabled();
  // 買っていない土地は、#e6e3db の地に #d9d5ca の斜線を引く。どちらも買った土地の色とは違う
  const unowned = await game.colorAt(332, 32);
  expect(
    Math.min(colorDistance(unowned, "#e6e3db"), colorDistance(unowned, "#d9d5ca")),
  ).toBeLessThanOrEqual(2);
  expect(colorDistance(unowned, GROUND)).toBeGreaterThan(2);
});

test("拡大は上限で止まり、物差しは 5 m を示す", async ({ page, game }) => {
  await game.open([], 1);
  await wheelToEnd(page, game, -400, MAX_ZOOM);
  const scale = page.locator("#scale");
  await expect(scale).toHaveAttribute("data-meters", "5");
  await expect(scale).toHaveAttribute("data-px", "80");
  await expect(page.locator("#zoom-in")).toBeDisabled();
  await expect(page.locator("#zoom-out")).toBeEnabled();
});

test("ホイールで拡大しても、カーソルの下の点は動かない", async ({ page, game }) => {
  await game.open([], 1);
  await wheelToEnd(page, game, 400, MIN_ZOOM);
  const anchor = { x: CENTER.x + 200, y: CENTER.y + 100 };
  const world = async () => {
    const c = await game.camera();
    return {
      x: c.x + (anchor.x - CENTER.x) / c.zoom,
      y: c.y + (anchor.y - CENTER.y) / c.zoom,
    };
  };
  const before = await world();
  await page.mouse.move(anchor.x, anchor.y);
  await page.mouse.wheel(0, -300);
  await expect(game.map).not.toHaveAttribute("data-zoom", MIN_ZOOM);
  const after = await world();
  expect(after.x).toBeCloseTo(before.x, 2);
  expect(after.y).toBeCloseTo(before.y, 2);
});

test("引きずった分だけ地図が動く", async ({ page, game }) => {
  await game.open([], 1);
  const before = await game.camera();
  await page.mouse.move(CENTER.x, CENTER.y);
  await page.mouse.down();
  await page.mouse.move(CENTER.x + 100, CENTER.y + 50, { steps: 5 });
  await page.mouse.up();
  await expect.poll(async () => (await game.camera()).x).toBeCloseTo(before.x - 100 / before.zoom);
  expect((await game.camera()).y).toBeCloseTo(before.y - 50 / before.zoom);
});

test("拡大縮小のボタンは、画面の真ん中を動かさずに 1.5 倍ずつ変え、物差しも追う", async ({
  page,
  game,
}) => {
  await game.open([], 1);
  await wheelToEnd(page, game, -400, MAX_ZOOM);
  const atMax = await game.camera();
  await page.locator("#zoom-out").click();
  await expect.poll(async () => (await game.camera()).zoom).toBeCloseTo(128 / 1.5);
  const smaller = await game.camera();
  expect(smaller.x).toBeCloseTo(atMax.x);
  expect(smaller.y).toBeCloseTo(atMax.y);
  const scale = page.locator("#scale");
  await expect(scale).toHaveAttribute("data-meters", "10");
  await expect(scale).toHaveAttribute("data-px", "107");
  await expect(scale.locator("[data-scale-label]")).toHaveText("10 m");
  await page.locator("#zoom-in").click();
  await expect(game.map).toHaveAttribute("data-zoom", MAX_ZOOM);
});
