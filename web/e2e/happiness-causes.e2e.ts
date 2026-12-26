import { CONNECTED } from "./cities.ts";
import { expect, test } from "./fixtures.ts";

test("時間を止めていても、内訳の欄を開くと、幸福度が下がっている理由が出る", async ({
  page,
  game,
}) => {
  await game.open(CONNECTED, 1, 7200);
  await expect(page.locator("#overview")).toHaveAttribute("data-population", /^[1-9]/);
  await page.locator("#hud-toggle").click();
  await page.locator("#overview summary").click();
  const wealth = page.locator('#overview-parts [data-part="wealth"]');
  await expect(wealth).toContainText("幸福度 −");
  await expect(wealth.locator("li", { hasText: "世帯の蓄えが少ない" })).toHaveText(
    /−\d+\.\d（[\d,]+ 人）$/,
  );
});
