// 指で押したときの選び方。細い道路のそばを押しても、その道路を選ぶ。

import { pickTool } from "../scripts/ui.ts";
import { ROAD } from "./cities.ts";
import { expect, test } from "./fixtures.ts";

test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });

test("取り壊す道具で道路のそばに触れると、消える所を先に見せ、離すと取り壊す", async ({
  page,
  game,
}) => {
  await game.open([ROAD], 1);
  await game.panTo(32, 30);
  await pickTool(page, "bulldoze");
  const road = await game.screenOf(32.5, 32.5);
  const beside = { x: road.x, y: road.y - 14 };
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [beside] });
  await expect(game.map).toHaveAttribute("data-bulldoze-road-tiles", /^[1-9]/);
  const result = await game.outcomeOf(() =>
    cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }).then(() => {}),
  );
  expect(result).toMatchObject({ command: "Bulldoze", outcome: "Applied" });
});

test("見る道具で道路のそばを押すと、道路の欄が開く", async ({ page, game }) => {
  await game.open([ROAD], 1);
  await game.panTo(32, 30);
  const road = await game.screenOf(32.5, 32.5);
  await page.touchscreen.tap(road.x, road.y - 14);
  await expect(page.locator("#inspector")).toBeVisible();
});
