import { chooseLayer, pickSpeed } from "../scripts/ui.ts";
import { ROAD } from "./cities.ts";
import { expect, test } from "./fixtures.ts";

test("歩く人の主題図を選ぶと、地図が薄まって人数の凡例が出て、48 倍以上では数えないことを断る", async ({
  page,
  game,
}) => {
  await game.open([ROAD], 1);
  await chooseLayer(page, "walkers");
  await page.keyboard.press("Escape");
  const legend = page.locator("#theme-legend");
  await expect(legend).toHaveAttribute("data-theme", "walkers");
  await expect(legend.locator("li")).toHaveCount(4);
  // 道路の白のほかは、値の届いたチャンクが白の 50% で薄まる
  await expect
    .poll(async () => {
      const [r, g, b] = await game.colorAt(45.5, 45.5);
      return r >= 245 && g >= 245 && b >= 240;
    })
    .toBe(true);
  await pickSpeed(page, 288);
  await expect(legend.locator('li[data-kind="note"]')).toHaveText("48 倍以上では数えない");
});
