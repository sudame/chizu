import type { Command } from "./city.ts";
import { expect, test } from "./fixtures.ts";

/** 種 42 の高速道路の端 (-64, 25) から道路を引き、沿いに住宅と工業を塗った、人の越してくる街。 */
const CONNECTED: Command[] = [
  { type: "BuildRoad", from: [-64, 25], to: [-24, 25], kind: "Medium" },
  {
    type: "PaintZone",
    area: [
      [-63, 26],
      [-24, 31],
    ],
    zone: "Residential",
  },
  {
    type: "PaintZone",
    area: [
      [-63, 19],
      [-24, 24],
    ],
    zone: "Industrial",
  },
  { type: "PlaceBuilding", kind: "PowerPlant", at: [-54, 24], rotation: 2 },
  { type: "PlaceBuilding", kind: "WaterPump", at: [-48, 24], rotation: 2 },
];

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
