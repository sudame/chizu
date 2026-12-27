// 指での施設の置き方。押すと仮に置き、ボタンで回し、決めてから建てる。

import { pickTool } from "../scripts/ui.ts";
import { ROAD } from "./cities.ts";
import { expect, type Game, test } from "./fixtures.ts";

test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });

/** 道路のある街を開き、道路から離れた空き地が真ん中に来るよう動かして、浄水場の道具を持つ。 */
async function holdPump(game: Game): Promise<void> {
  await game.open([ROAD], 1);
  await game.panTo(32, 30);
  await pickTool(game.page, "service-WaterPump");
}

async function tapTile(game: Game, x: number, y: number): Promise<void> {
  const p = await game.screenOf(x + 0.5, y + 0.5);
  await game.page.touchscreen.tap(p.x, p.y);
}

test("指で押すと仮に置くだけで、決めるボタンで建つ", async ({ page, game }) => {
  await holdPump(game);
  const bar = page.locator("#ghost-bar");
  await expect(bar).toBeHidden();
  const money = await game.money();
  await tapTile(game, 32, 34);
  await expect(bar).toBeVisible();
  await expect(game.map).toHaveAttribute("data-service-placeable", "true");
  await expect(page.locator("#cursor-tag")).not.toContainText("R");
  await expect(page.locator("#tool-message")).toBeEmpty();
  expect(await game.money()).toBe(money);

  const result = await game.outcomeOf(() => page.locator("#ghost-place").tap());
  expect(result).toMatchObject({ command: "PlaceBuilding", outcome: "Applied" });
  await expect(bar).toBeHidden();
});

test("仮に置いた施設は、ボタンで回り、地図を引きずっても動かず、× で消える", async ({
  page,
  game,
}) => {
  await holdPump(game);
  await tapTile(game, 32, 22);
  const bar = page.locator("#ghost-bar");
  await expect(bar).toBeVisible();
  const rotation = () => game.map.getAttribute("data-service-rotation");
  const first = Number(await rotation());
  await page.locator("#ghost-rotate").tap();
  await expect.poll(rotation).toBe(String((first + 1) % 4));

  const at = await bar.boundingBox();
  const cdp = await page.context().newCDPSession(page);
  const touch = (type: "touchStart" | "touchMove" | "touchEnd", y?: number) =>
    cdp.send("Input.dispatchTouchEvent", {
      type,
      touchPoints: y === undefined ? [] : [{ x: 60, y, id: 0 }],
    });
  await touch("touchStart", 500);
  await touch("touchMove", 530);
  await touch("touchMove", 560);
  await touch("touchEnd");
  await expect
    .poll(async () => ((await bar.boundingBox())?.y ?? 0) - (at?.y ?? 0))
    .toBeCloseTo(60, 0);

  await page.locator("#ghost-cancel").tap();
  await expect(bar).toBeHidden();
  await expect(game.map).toHaveAttribute("data-tool", "service-WaterPump");
});
