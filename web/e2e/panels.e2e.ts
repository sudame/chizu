import { ROAD } from "./cities.ts";
import { expect, test } from "./fixtures.ts";

test("収支の欄は閉じて始まり、赤字かどうかが欄と所持金の横に出る", async ({ page, game }) => {
  // 道路の維持費だけがかかるので、赤字になる
  await game.open([ROAD], 1);
  const finance = page.locator("#finance");
  await expect(finance).toHaveAttribute("data-net", /^-\d+$/);
  await expect(finance).toBeHidden();
  await expect(finance).toHaveAttribute("data-deficit", "true");
  await expect(page.locator("#hud")).toHaveAttribute("data-deficit", "true");
});

test("税率を 1% ずつ上げ下げできる", async ({ page, game }) => {
  await game.open([], 1);
  await page.locator("#finance-toggle").click();
  const row = page.locator('#finance [data-zone="Residential"]');
  await expect(row).toHaveAttribute("data-permille", "100");
  await row.getByLabel("住宅の税率を上げる").click();
  await row.getByLabel("住宅の税率を上げる").click();
  await expect(row).toHaveAttribute("data-permille", "120");
  await expect(row.locator(".finance-rate")).toHaveText("12%");
  const message = page.locator("#tool-message");
  await expect(message).toHaveAttribute("data-command", "SetTaxRate");
  await expect(message).toHaveAttribute("data-outcome", "Applied");
  await row.getByLabel("住宅の税率を下げる").click();
  await expect(row).toHaveAttribute("data-permille", "110");
});

test("道具の帯に、8 つのボタンが並ぶ", async ({ page, game }) => {
  await game.start();
  await expect(page.locator("#toolbar .tool")).toHaveText([
    "見る",
    "道路",
    "区画",
    "施設",
    "鉄道",
    "信号",
    "土地",
    "取り壊す",
  ]);
});

test("道路の種類は 2 段目で選び、選ぶと帯の「道路」が押した状態になる", async ({ page, game }) => {
  await game.start();
  const menu = page.locator("#menu-road");
  const road = page.locator('button[data-menu="road"]');
  const view = page.locator('button[data-tool="none"]');
  await expect(menu).toBeHidden();
  await road.click();
  await expect(menu).toBeVisible();
  await expect(road).toHaveAttribute("aria-expanded", "true");
  await expect(menu.locator('button[data-tool^="road-"]')).toHaveCount(3);
  await expect(menu.locator('button[data-tool^="upgrade-"]')).toHaveCount(3);
  await page.locator('button[data-tool="upgrade-Large"]').click();
  await expect(game.map).toHaveAttribute("data-tool", "upgrade-Large");
  await expect(road).toHaveAttribute("aria-pressed", "true");
  await expect(view).toHaveAttribute("aria-pressed", "false");
  await page.keyboard.press("Escape");
  await expect(menu).toBeHidden();
  await view.click();
  await expect(road).toHaveAttribute("aria-pressed", "false");
});

test("キーボードで 2 段目を開くとフォーカスが中へ動き、Esc で入口へ戻る", async ({
  page,
  game,
}) => {
  await game.start();
  const zone = page.locator('button[data-menu="zone"]');
  await zone.focus();
  await page.keyboard.press("Enter");
  await expect(page.locator("#menu-zone :focus")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(zone).toBeFocused();
});

test("レイヤーのパネルに 10 の主題図と凡例があり、外を押すと閉じる", async ({ page, game }) => {
  await game.start();
  const panel = page.locator("#layer-panel");
  await page.locator("#layers-open").click();
  await expect(panel).toBeVisible();
  await expect(page.locator("#layers button")).toHaveCount(10);
  await expect(panel.locator("#legend")).toHaveCount(1);
  await page.mouse.click(640, 360);
  await expect(panel).toBeHidden();
});
