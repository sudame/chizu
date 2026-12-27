// 指でのバスの路線の直し方。停留所と路線の途中をつまんで動かし、捨てる所へ落とす。

import { pickTool } from "../scripts/ui.ts";
import { ROAD } from "./cities.ts";
import { expect, type Game, test } from "./fixtures.ts";

test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });

type Point = { x: number; y: number };

/** 停留所が x = 20 と 44 にある街でバスの道具を持ち、指の動きを送る関数を返す。 */
async function holdBus(game: Game) {
  await game.open([ROAD, { type: "CreateBusLine", from: [20, 32], to: [44, 32] }], 8);
  await game.panTo(32, 34);
  await pickTool(game.page, "bus");
  const cdp = await game.page.context().newCDPSession(game.page);
  const touch = (type: "touchStart" | "touchMove" | "touchEnd", points: Point[]) =>
    cdp.send("Input.dispatchTouchEvent", {
      type,
      touchPoints: points.map((p, id) => ({ x: p.x, y: p.y, id })),
    });
  /** `from` から `to` へ指を動かして、まだ離さない。 */
  const drag = async (from: Point, to: Point) => {
    await touch("touchStart", [from]);
    await touch("touchMove", [{ x: (from.x + to.x) / 2, y: (from.y + to.y) / 2 }]);
    await touch("touchMove", [to]);
  };
  return { drag, touch };
}

test("指でバス停をつまむと、地図を動かさずにバス停が動く", async ({ game }) => {
  const { drag, touch } = await holdBus(game);
  const camera = await game.camera();
  await drag(await game.screenOf(20.5, 32.5), await game.screenOf(26.5, 32.5));
  await expect(game.map).toHaveAttribute("data-bus-at", "26,32");
  await touch("touchEnd", []);
  await expect(game.map).toHaveAttribute("data-bus-stops", "26,32 44,32");
  expect(await game.camera()).toEqual(camera);
});

test("路線の途中を指でつまむと停留所が増え、捨てる所へ落とすと抜ける", async ({ page, game }) => {
  const { drag, touch } = await holdBus(game);
  await drag(await game.screenOf(32.5, 32.5), await game.screenOf(38.5, 32.5));
  await expect(game.map).toHaveAttribute("data-bus-at", "38,32");
  await touch("touchEnd", []);
  await expect(game.map).toHaveAttribute("data-bus-lines", "3");
  const from = await game.screenOf(38.5, 32.5);
  await drag(from, { x: from.x, y: from.y + 60 });
  const trash = page.locator("#bus-trash");
  const box = await trash.boundingBox();
  if (box === null) {
    throw new Error("捨てる所がない");
  }
  await touch("touchMove", [{ x: box.x + box.width / 2, y: box.y + box.height / 2 }]);
  await expect(trash).toHaveAttribute("data-over", "");
  await touch("touchEnd", []);
  await expect(game.map).toHaveAttribute("data-bus-lines", "2");
  await expect(game.map).toHaveAttribute("data-bus-stops", "20,32 44,32");
});

test("つまむ途中で 2 本目の指を置くと、バス停を動かさない", async ({ page, game }) => {
  const { drag, touch } = await holdBus(game);
  const to = await game.screenOf(26.5, 32.5);
  await drag(await game.screenOf(20.5, 32.5), to);
  await expect(page.locator("body")).toHaveAttribute("data-bus-grip", "");
  await touch("touchStart", [to, { x: to.x + 80, y: to.y }]);
  await expect(page.locator("body")).not.toHaveAttribute("data-bus-grip", "");
  await touch("touchEnd", []);
  await expect(game.map).toHaveAttribute("data-bus-stops", "20,32 44,32");
});

test("バス停を指で押すと様子の欄が開き、そのまま動かす道具を持てる", async ({ page, game }) => {
  await game.open([ROAD, { type: "CreateBusLine", from: [20, 32], to: [44, 32] }], 8);
  await game.panTo(32, 34);
  const at = await game.screenOf(21.5, 32.5);
  await page.touchscreen.tap(at.x, at.y);
  const panel = page.locator("#inspector");
  await expect(panel).toHaveAttribute("data-title", "バス停");
  await expect(panel).toContainText("のバス停");
  await panel.locator('[data-inspect-tool="bus"]').tap();
  await expect(game.map).toHaveAttribute("data-tool", "bus");
});
