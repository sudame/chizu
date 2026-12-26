// 開発用の道具で出した歩く人が、描かれ、動き、着くと消えることを確かめる。

import type { Page } from "@playwright/test";
import { pickSpeed } from "../scripts/ui.ts";
import { ROAD } from "./cities.ts";
import { expect, type Game, test } from "./fixtures.ts";

/** 歩く人が出る所の歩道。中心線から 0.26 マス、東へ歩く人の右（画面の下）にある。 */
const SIDEWALK: [number, number] = [14.5, 32.5 + 0.26];

async function spawnWalkers(page: Page, game: Game): Promise<void> {
  await page.locator('button[data-tool="dev-walks"]').click();
  await game.clickTile(14, 32);
  await game.clickTile(50, 32);
  await expect(game.map).toHaveAttribute("data-dev-walks", /^[1-9]/);
  await expect(game.map).toHaveAttribute("data-drawn-movers", /^[1-9]/);
}

test("歩く人を出すと、歩道に描かれ、再現できないことの印が出る", async ({ page, game }) => {
  await game.open([ROAD], 16);
  await game.waitAllDrawn();
  const empty = await game.colorAt(...SIDEWALK);
  await expect(page.locator("#dev-flag")).toBeHidden();
  await spawnWalkers(page, game);
  // 歩く人は明るい歩道の上で赤紫の丸に描くので、明るさではなく色の違いで見る
  await expect
    .poll(async () => {
      const color = await game.colorAt(...SIDEWALK);
      return color.reduce((sum, v, i) => sum + Math.abs(v - (empty[i] ?? 0)), 0);
    })
    .toBeGreaterThan(150);
  await expect(page.locator("#dev-flag")).toBeVisible();
});

test("行き先に着いた人は消え、等速に戻しても描かれない", async ({ page, game }) => {
  await game.open([ROAD], 16);
  await spawnWalkers(page, game);
  await game.resume();
  await pickSpeed(page, 288);
  await expect(game.map).toHaveAttribute("data-drawn-movers", "0");
  // 最高速では送られないだけかもしれないので、等速でもいないことを見る
  await pickSpeed(page, 1);
  await expect(page.locator("#hud")).toHaveAttribute("data-speed", "1");
  const tick = await game.tick();
  await expect.poll(() => game.tick()).toBeGreaterThan(tick + 10);
  // 待つと、まだ歩いている人がそのあいだに着いても通るので、いまの値を見る
  expect(await game.map.getAttribute("data-drawn-movers")).toBe("0");
});

test.describe("間引かない描画", () => {
  test.use({ everyFrame: true });

  test("歩く人は、1 tick のあいだにも少しずつ動く", async ({ page, game }) => {
    await game.open([ROAD], 16);
    await spawnWalkers(page, game);
    const first = (await game.map.getAttribute("data-first-mover")) ?? "";
    await game.resume();
    await expect(game.map).not.toHaveAttribute("data-first-mover", first);
    // 補間そのものは Vitest（mover-interpolation.test.ts）で確かめる。ここでは、画面に効いていることだけを見る。
    // tick が変わらない続きの 2 枠で位置が変われば、tick に頼らず動いている。描画が重いと同じ tick の枠が
    // 続かないことがあるので、等速（1 tick が 200ms）で、見つかるまで待つ
    const interpolated = await page.evaluate(
      () =>
        new Promise<boolean>((resolve) => {
          const end = performance.now() + 30_000;
          let last: { tick: string; position: string } | null = null;
          const step = () => {
            const tick = document.querySelector<HTMLElement>("#hud")?.dataset.tick ?? "";
            const position = document.querySelector<HTMLElement>("#map")?.dataset.firstMover ?? "";
            if (last !== null && last.tick === tick && last.position !== position) {
              resolve(true);
              return;
            }
            last = { tick, position };
            if (performance.now() < end) {
              requestAnimationFrame(step);
            } else {
              resolve(false);
            }
          };
          requestAnimationFrame(step);
        }),
    );
    expect(interpolated).toBe(true);
  });
});
