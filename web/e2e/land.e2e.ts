import type { Page } from "@playwright/test";
import { pickTool } from "../scripts/ui.ts";
import { ROAD } from "./cities.ts";
import type { Command } from "./city.ts";
import { colorDistance, GROUND } from "./colors.ts";
import { expect, type Game, test } from "./fixtures.ts";

const buyChunk = (x: number, y: number): Command => ({ type: "BuyChunk", chunk: [x, y] });

/** チャンク (x, y) の真ん中のマスを、土地を買う道具で押す。 */
async function buy(page: Page, game: Game, x: number, y: number) {
  await pickTool(page, "buy");
  return game.outcomeOf(() => game.clickTile(x * 64 + 32, y * 64 + 32));
}

test("土地を買う道具を選んだままでも、引きずると地図が動く", async ({ page, game }) => {
  await game.open([], 1);
  await pickTool(page, "buy");
  const before = await game.camera();
  await page.mouse.move(840, 360);
  await page.mouse.down();
  await page.mouse.move(440, 360, { steps: 5 });
  await page.mouse.up();
  await expect.poll(async () => (await game.camera()).x).toBeCloseTo(before.x + 400 / before.zoom);
});

test("土地を買う道具を持つと、買える土地に値札が付き、置くと消える", async ({ page, game }) => {
  await game.open([], 1);
  await pickTool(page, "buy");
  const marks = page.locator("#land-marks");
  await expect(marks).toHaveAttribute("data-marks", /^ok,[1-9]/);
  await expect(marks.locator(".land-mark .full").first()).toHaveText("50,000");
  await page.keyboard.press("Escape");
  await expect(marks.locator(".land-mark")).toHaveCount(0);
});

test("隣のチャンクを買うと、値段の分だけ所持金が減り、買った土地の色になる", async ({
  page,
  game,
}) => {
  await game.open([], 1);
  await game.hideTheme();
  await game.waitAllDrawn();
  // 水辺のマスは買っても色が変わらないので、チャンクの真ん中のまわりの点のうち、地面の色の点を数える。
  // 買う道具のカーソルが載っていれば、買える土地の仮の表示（青の 10%）が重なって #dee5ec になる
  const points: [number, number][] = [];
  for (let i = -3; i <= 3; i++) {
    for (let j = -3; j <= 3; j++) {
      points.push([160.5 + i * 6.4, 32.5 + j * 6.4]);
    }
  }
  const owned = async () =>
    (await game.colorsAt(points)).filter(
      (c) => colorDistance(c, GROUND) <= 2 || colorDistance(c, "#dee5ec") <= 2,
    ).length;
  expect(await owned()).toBe(0);
  const money = await game.money();
  expect(await buy(page, game, 2, 0)).toMatchObject({ command: "BuyChunk", outcome: "Applied" });
  await expect(page.locator("#hud")).toHaveAttribute("data-money", String(money - 50_000));
  await expect(page.locator("#tool-info")).toHaveText("もう買ってある土地");
  await expect.poll(owned).toBeGreaterThan(0);
});

test("買った土地に接していないチャンクは、理由つきで断られる", async ({ page, game }) => {
  await game.open([buyChunk(2, 0)], 1);
  await game.panTo(200, 64);
  const result = await buy(page, game, 3, 1);
  expect(result.outcome).toBe("Denied");
  expect(result.text).toContain("接していない");
  await expect(page.locator("#tool-info")).toHaveText("買えない：買った土地に接していない");
});

test("所持金が足りないチャンクは、理由つきで断られる", async ({ page, game }) => {
  // 50,000、75,000、100,000、125,000 と買い進めると、残りは次の 150,000 に届かない
  await game.open([ROAD, buyChunk(2, 0), buyChunk(3, 0), buyChunk(2, 1), buyChunk(3, 1)], 1);
  await game.panTo(200, 32);
  const result = await buy(page, game, 4, 0);
  expect(result.outcome).toBe("Denied");
  expect(result.text).toContain("所持金");
  await expect(page.locator("#tool-info")).toHaveText(
    "買えない：所持金が足りない・値段 150,000・買える土地の残り 2",
  );
});

test("止めたまま購入を取り消すと、カーソルを動かさなくても、値段と買えるかが書き直される", async ({
  page,
  game,
}) => {
  await game.open([ROAD, buyChunk(2, 0), buyChunk(3, 0), buyChunk(2, 1)], 1);
  await game.panTo(200, 32);
  expect((await buy(page, game, 3, 1)).outcome).toBe("Applied");
  expect((await buy(page, game, 4, 0)).outcome).toBe("Denied");
  const info = page.locator("#tool-info");
  await expect(info).toContainText("所持金が足りない・値段 150,000");
  await page.keyboard.press("Control+z");
  await expect(info).toHaveText("押すと買う：値段 125,000・買える土地の残り 3");
});
