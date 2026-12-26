// 新しく始めた街で、高速道路の端が見え、最初の手順の案内が街の様子に合わせて進むことを確かめる。

import { pickTool } from "../scripts/ui.ts";
import { expect, type Game, test } from "./fixtures.ts";

const card = (game: Game) => game.page.locator("#first-steps");

/** 「ここから」の印の点の、画面での位置。 */
async function markerAt(game: Game): Promise<{ x: number; y: number }> {
  const marker = game.page.locator("#first-marker");
  await expect(marker).toHaveAttribute("style", /translate/);
  return marker.evaluate((el) => {
    const { x, y } = el.getBoundingClientRect();
    return { x, y };
  });
}

test("新しく始めると、高速道路の端に印が付き、そこから道路を引くと次の手順へ進む", async ({
  page,
  game,
}) => {
  await game.start();
  await expect(card(game)).toHaveAttribute("data-step", "road");
  await expect(page.locator('button[data-menu="road"]')).toHaveAttribute("data-next-step", "");
  await game.waitAllDrawn();
  const from = await markerAt(game);
  // 上の帯と下の道具の帯のあいだに見えている
  expect(from.y).toBeGreaterThan(200);
  expect(from.y).toBeLessThan(600);
  await pickTool(page, "road-Medium");
  await page.mouse.click(from.x, from.y);
  await page.mouse.click(from.x, from.y - 120);
  await expect(card(game)).toHaveAttribute("data-step", "utilities");
  await expect(page.locator("#first-marker span")).toBeHidden();
});

test("案内を閉じると、次に新しく始めたときも出ない", async ({ page, game }) => {
  await game.start();
  await card(game).getByRole("button", { name: "案内を閉じる" }).click();
  await expect(card(game)).toBeHidden();
  await expect(page.locator("#first-marker span")).toBeHidden();
  await expect(page.locator("[data-next-step]")).toHaveCount(0);
  await game.start();
  await expect(card(game)).toBeHidden();
});
