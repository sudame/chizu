// 新しく始めた街で、高速道路の端が見え、最初の手順の案内が街の様子に合わせて進むことを確かめる。

import { pickTool } from "../scripts/ui.ts";
import { expect, type Game, test } from "./fixtures.ts";

const card = (game: Game) => game.page.locator("#first-steps");

/** 始まりの印の点の、画面での位置。 */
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
  // 手本の手は、帯のボタン、2 段目の札、地図の順に、次にする所を指す
  const coach = page.locator("#coach");
  await expect(coach).toHaveAttribute("data-target", 'button[data-menu="road"]');
  await page.locator('button[data-menu="road"]').click();
  await expect(coach).toHaveAttribute("data-target", 'button[data-tool="road-Medium"]');
  await pickTool(page, "road-Medium");
  await expect(coach).toHaveAttribute("data-target", "map");
  await page.mouse.click(from.x, from.y);
  await page.mouse.click(from.x, from.y - 120);
  await expect(card(game)).toHaveAttribute("data-step", "utilities");
  await expect(page.locator("#first-marker")).toBeHidden();
});

test("案内を閉じると、次に新しく始めたときも出ない", async ({ page, game }) => {
  await game.start();
  await card(game).getByRole("button", { name: "案内を閉じる" }).click();
  await expect(card(game)).toBeHidden();
  await expect(page.locator("#first-marker")).toBeHidden();
  await expect(page.locator("#coach")).toBeHidden();
  await expect(page.locator("[data-next-step]")).toHaveCount(0);
  await game.start();
  await expect(card(game)).toBeHidden();
});

for (const [name, width, height] of [
  ["タブレット", 1024, 768],
  ["横向きのスマホ", 844, 390],
] as const) {
  test(`${name}の大きさでも、道路の道具を選んだあと、高速道路の端を押せる`, async ({
    page,
    game,
  }) => {
    await page.setViewportSize({ width, height });
    await game.start();
    await game.waitAllDrawn();
    await pickTool(page, "road-Medium");
    const from = await markerAt(game);
    const hit = () =>
      page.evaluate(({ x, y }) => document.elementFromPoint(x, y)?.id, { x: from.x, y: from.y });
    await expect.poll(hit).toBe("map");
  });
}
