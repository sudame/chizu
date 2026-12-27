import { CONNECTED } from "./cities.ts";
import { expect, test } from "./fixtures.ts";

test("時間を止めていても、詳細の欄を開くと、幸福度を下げている理由が出る", async ({
  page,
  game,
}) => {
  await game.open(CONNECTED, 1, 7200);
  await expect(page.locator("#overview")).toHaveAttribute("data-population", /^[1-9]/);
  await page.locator("#hud-toggle").click();
  const causes = page.locator("#overview-causes li");
  await expect(causes.first()).toBeVisible();
  // 点の絵を押すと、その点の理由だけになる
  const wealth = page.locator('#overview-parts [data-part="wealth"]');
  await wealth.click();
  await expect(wealth).toHaveAttribute("aria-pressed", "true");
  await expect(causes.filter({ hasText: "世帯の蓄えが少ない" })).toHaveText(
    /[\d,]+.*−\d+\.\d▲職場の段階$/,
  );
  await expect(causes.filter({ hasText: "騒音" })).toHaveCount(0);
  await expect(causes.locator('button[data-fix="lowSavings"]')).toHaveCount(0);
  // 手立ての絵を押すと、その道具を持つ
  await page.locator('#overview-parts [data-part="environment"]').click();
  await page.locator('#overview-causes [data-fix="littleGreen"]').click();
  await expect(game.map).toHaveAttribute("data-tool", "service-SmallPark");
});

test("人口の下に、子ども、働く年齢、高齢の人の割合が出る", async ({ page, game }) => {
  await game.open(CONNECTED, 1, 7200);
  const ages = page.locator("#overview-ages");
  await expect(ages).toHaveAttribute("aria-label", /子ども.*働く年齢.*高齢/);
  await expect(ages.locator(".figure").first()).toHaveText(/^子ども \d+%$/);
});
