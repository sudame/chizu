import { chooseLayer, openLines, pickTool } from "../scripts/ui.ts";
import { ROAD } from "./cities.ts";
import type { Command } from "./city.ts";
import { expect, test } from "./fixtures.ts";
import { TWO_STATIONS } from "./rail-cities.ts";

const BUS_LINE: Command = { type: "CreateBusLine", from: [16, 32], to: [48, 32] };
const OTHER_LINE: Command = { type: "CreateBusLine", from: [16, 32], to: [32, 32] };

test("路線のボタンは、路線ができるまで出さない", async ({ page, game }) => {
  await game.open([ROAD], 16);
  await expect(page.locator("#lines-open")).toBeHidden();
  await pickTool(page, "bus");
  await game.hoverTile(16, 32);
  await game.clickTile(16, 32);
  await game.hoverTile(48, 32);
  await game.clickTile(48, 32);
  await expect(page.locator("#lines-open")).toBeVisible();
  // バスの路線ははじめから走るので、続けて延ばす邪魔をしない
  await expect(page.locator("#lines-panel")).toBeHidden();
});

test("一覧は 1 本 1 行で、押した路線だけ詳細を開く", async ({ page, game }) => {
  await game.open([ROAD, BUS_LINE, OTHER_LINE], 16);
  await openLines(page);
  const heads = page.locator("#line-list .line-head");
  const bodies = page.locator("#line-list .line-body");
  await expect(heads).toHaveCount(2);
  await expect(bodies.filter({ visible: true })).toHaveCount(0);
  await heads.nth(0).click();
  await expect(bodies.nth(0)).toBeVisible();
  await heads.nth(1).click();
  await expect(bodies.nth(0)).toBeHidden();
  await expect(bodies.nth(1)).toBeVisible();
  await heads.nth(1).click();
  await expect(bodies.filter({ visible: true })).toHaveCount(0);
});

test("路線のパネルは、地図を押しても開いたままで、閉じると主題図が戻る", async ({ page, game }) => {
  await game.open([ROAD, BUS_LINE], 16);
  await chooseLayer(page, "land");
  await openLines(page);
  const layers = page.locator("#layers");
  await expect(layers).toHaveAttribute("data-active", "transit");
  await game.clickTile(24, 26);
  await expect(page.locator("#lines-panel")).toBeVisible();
  await page.locator("#lines-close").click();
  await expect(page.locator("#lines-panel")).toBeHidden();
  await expect(layers).toHaveAttribute("data-active", "land");
});

test("詳細の「延ばす」で、その路線を延ばす道具を持つ", async ({ page, game }) => {
  await game.open([ROAD, OTHER_LINE], 16);
  await openLines(page);
  await page.getByRole("button", { name: /を延ばす$/ }).click();
  await expect(game.map).toHaveAttribute("data-tool", "bus");
  await expect(page.locator("#lines-panel")).toBeVisible();
  await game.hoverTile(48, 32);
  await game.clickTile(48, 32);
  await expect(game.map).toHaveAttribute("data-bus-lines", "3");
});

test("狭い画面では、「延ばす」を押すとパネルを閉じて地図を見せる", async ({ page, game }) => {
  await page.setViewportSize({ width: 390, height: 800 });
  await game.open([ROAD, OTHER_LINE], 16);
  await openLines(page);
  await page.getByRole("button", { name: /を延ばす$/ }).click();
  await expect(page.locator("#lines-panel")).toBeHidden();
  await expect(game.map).toHaveAttribute("data-tool", "bus");
});

test("走らせていない路線があると、路線のボタンに印を付ける", async ({ page, game }) => {
  await game.open(
    [
      ...TWO_STATIONS,
      { type: "CreateLine", from: { index: 0, generation: 0 }, to: { index: 1, generation: 0 } },
    ],
    16,
  );
  await expect(page.locator("#lines-open")).toHaveAttribute("data-mark", "next");
});
