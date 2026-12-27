// 指で押したときの選び方。細い道路のそばを押しても、その道路を選ぶ。

import type { Page } from "@playwright/test";
import { openHudDetails, pickTool } from "../scripts/ui.ts";
import { ROAD, WITH_UTILITIES } from "./cities.ts";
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

test("取り壊す道具で触れたあと 2 本目の指を置くと、赤い表示を消し、何も取り壊さない", async ({
  page,
  game,
}) => {
  await game.open([ROAD], 1);
  await game.panTo(32, 30);
  await pickTool(page, "bulldoze");
  const segments = await game.map.getAttribute("data-road-segments");
  const road = await game.screenOf(32.5, 32.5);
  const first = { x: road.x, y: road.y, id: 0 };
  const second = { x: road.x + 80, y: road.y, id: 1 };
  const cdp = await page.context().newCDPSession(page);
  const touch = (type: "touchStart" | "touchMove" | "touchEnd", touchPoints: (typeof first)[]) =>
    cdp.send("Input.dispatchTouchEvent", { type, touchPoints });
  await touch("touchStart", [first]);
  await touch("touchMove", [{ ...first, x: first.x + 4 }]);
  await expect(page.locator("#cursor-tag")).toBeVisible();
  await touch("touchStart", [first, second]);
  await expect(page.locator("#cursor-tag")).toBeHidden();
  await touch("touchMove", [first, { ...second, x: second.x + 40 }]);
  await touch("touchEnd", [first]);
  await touch("touchMove", [{ ...first, x: first.x + 30 }]);
  await touch("touchEnd", []);
  await expect(page.locator("#cursor-tag")).toBeHidden();
  expect(await game.map.getAttribute("data-road-segments")).toBe(segments);
});

test("見る道具で道路のそばを押すと、道路の欄が開く", async ({ page, game }) => {
  await game.open([ROAD], 1);
  await game.panTo(32, 30);
  const road = await game.screenOf(32.5, 32.5);
  await page.touchscreen.tap(road.x, road.y - 14);
  await expect(page.locator("#inspector")).toBeVisible();
});

/** 36px に足りないボタン。 */
const smallButtons = (page: Page, area: string) =>
  page.locator(`${area} :is(button, summary):visible`).evaluateAll((all) =>
    all.flatMap((el) => {
      const { width, height } = el.getBoundingClientRect();
      return Math.min(width, height) < 36
        ? [`${el.ariaLabel ?? el.textContent} ${width}×${height}`]
        : [];
    }),
  );

test("指では、欄の中の閉じるボタンと上げ下げのボタンも、押しやすい大きさになる", async ({
  page,
  game,
}) => {
  await game.open(
    [...WITH_UTILITIES, { type: "PlaceBuilding", kind: "ParkingLot", at: [55, 31], rotation: 2 }],
    1,
  );
  await game.clickTile(55, 31);
  await expect(page.locator("[data-lot-fee-value]")).toBeVisible();
  expect(await smallButtons(page, "#inspector")).toEqual([]);
  await page.locator("#inspector-close").tap();
  await expect(page.locator("#inspector")).toBeHidden();
  await openHudDetails(page);
  await expect(page.locator("#hud-details #save-open")).toBeVisible();
  expect(await smallButtons(page, "#hud-details")).toEqual([]);
  await page.locator("#layers-open").tap();
  await expect(page.locator("#legend summary")).toBeVisible();
  expect(await smallButtons(page, "#layer-panel")).toEqual([]);
});
