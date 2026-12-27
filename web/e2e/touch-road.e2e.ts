// 指での道路の引き方。引きずって引き、2 本目の指でやめる。

import { pickTool } from "../scripts/ui.ts";
import { ROAD } from "./cities.ts";
import { expect, type Game, test } from "./fixtures.ts";

test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });

type Point = { x: number; y: number };

/** 小の道路の道具を持ち、道路の上から上へ 10 マス指を動かして、まだ離さない。 */
async function dragUp(game: Game) {
  await game.open([ROAD], 1);
  await game.panTo(32, 30);
  await pickTool(game.page, "road-Small");
  const cdp = await game.page.context().newCDPSession(game.page);
  const touch = (type: "touchStart" | "touchMove" | "touchEnd", points: Point[]) =>
    cdp.send("Input.dispatchTouchEvent", {
      type,
      touchPoints: points.map((p, id) => ({ x: p.x, y: p.y, id })),
    });
  const camera = await game.camera();
  const from = await game.screenOf(32.5, 32.5);
  const to = await game.screenOf(32.5, 22.5);
  await touch("touchStart", [from]);
  await touch("touchMove", [{ x: from.x, y: (from.y + to.y) / 2 }]);
  await touch("touchMove", [to]);
  return { touch, to, camera };
}

test("指で引きずると、地図を動かさずに値段を見せ、離すと道路が引ける", async ({ page, game }) => {
  const { touch, to, camera } = await dragUp(game);
  await expect(game.map).toHaveAttribute("data-preview-cost", /^[1-9]/);
  // 札は指の上に出る
  const tag = await page.locator("#cursor-tag").boundingBox();
  expect((tag?.y ?? 0) + (tag?.height ?? 0)).toBeLessThan(to.y);
  const result = await game.outcomeOf(() => touch("touchEnd", []).then(() => {}));
  expect(result).toMatchObject({ command: "BuildRoad", outcome: "Applied" });
  expect(await game.camera()).toEqual(camera);
});

test("引きずる途中で 2 本目の指を置くと、道路を引かない", async ({ page, game }) => {
  const { touch, to } = await dragUp(game);
  const segments = await game.map.getAttribute("data-road-segments");
  const second = { x: to.x + 80, y: to.y };
  await touch("touchStart", [to, second]);
  await touch("touchMove", [to, { x: second.x + 40, y: second.y }]);
  await touch("touchEnd", []);
  await expect(page.locator("#cursor-tag")).toBeHidden();
  await expect(page.locator("#tool-message")).toBeEmpty();
  expect(await game.map.getAttribute("data-road-segments")).toBe(segments);
});
