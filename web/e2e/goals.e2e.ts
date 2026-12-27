import { CONNECTED } from "./cities.ts";
import { expect, test } from "./fixtures.ts";

test("街の目標を押すと、次の段の条件とごほうびが文で出る", async ({ page, game }) => {
  await game.open(CONNECTED, 1, 7200);
  await page.locator("#hud-toggle").click();
  const commute = page.locator('#overview-goals [data-goal="commute"]');
  // 小さい街では、値ではなく要る人口を出す
  await expect(commute.locator("[data-goal-figure]")).toHaveText(/^人口[\d,]+$/);
  const detail = page.locator("#goal-detail");
  await expect(detail).toBeHidden();
  await commute.click();
  await expect(detail).toContainText(/^通勤の目標 1 \/ 5：人口 [\d,]+ 人以上で/);
  await expect(detail).toContainText("祝い金");
  await commute.click();
  await expect(detail).toBeHidden();
});
