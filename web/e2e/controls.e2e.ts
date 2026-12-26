// キーボードと 2 本の指での操作を確かめる。

import { expect, test } from "./fixtures.ts";

test("Space で止まり、数字のキーで選んだ速度で動きだす", async ({ page, game }) => {
  await game.open([], 1);
  const hud = page.locator("#hud");
  await page.keyboard.press("2");
  await expect(hud).toHaveAttribute("data-paused", "false");
  await expect(hud).toHaveAttribute("data-speed", "6");
  await page.keyboard.press("Space");
  await expect(hud).toHaveAttribute("data-paused", "true");
});

test("マウスで押したボタンは、次の Space で押し直されない", async ({ page, game }) => {
  await game.open([], 1);
  await page.locator('button[data-menu="road"]').click();
  await expect(page.locator("#menu-road")).toBeVisible();
  await page.keyboard.press("Space");
  await expect(page.locator("#hud")).toHaveAttribute("data-paused", "false");
  await expect(page.locator("#menu-road")).toBeVisible();
});

test("押しているあいだ地図が動き、離すと止まる", async ({ page, game }) => {
  await game.open([], 1);
  const before = await game.camera();
  await page.keyboard.down("d");
  await expect.poll(async () => (await game.camera()).x).toBeGreaterThan(before.x + 10);
  await page.keyboard.up("d");
  // 離す前の枠の分が描かれてから比べる
  await page.waitForTimeout(300);
  const stopped = await game.camera();
  await page.waitForTimeout(300);
  expect(await game.camera()).toEqual(stopped);
  expect(stopped.y).toBe(before.y);
});

test("2 本の指を広げると、道具を選んでいても地図が拡大し、何も置かれない", async ({
  page,
  game,
}) => {
  await game.open([], 1);
  const segments = await game.map.getAttribute("data-road-segments");
  await page.locator('button[data-menu="road"]').click();
  await page.locator('button[data-tool="road-Small"]').click();
  const before = await game.camera();
  const cdp = await page.context().newCDPSession(page);
  const touch = (type: "touchStart" | "touchMove" | "touchEnd", half: number) =>
    cdp.send("Input.dispatchTouchEvent", {
      type,
      touchPoints:
        type === "touchEnd"
          ? []
          : [
              { x: 640 - half, y: 300, id: 0 },
              { x: 640 + half, y: 300, id: 1 },
            ],
    });
  await touch("touchStart", 50);
  await touch("touchMove", 75);
  await touch("touchMove", 100);
  await touch("touchEnd", 0);
  await expect.poll(async () => (await game.camera()).zoom / before.zoom).toBeCloseTo(2, 1);
  await expect(page.locator("#tool-message")).toBeEmpty();
  expect(await game.map.getAttribute("data-road-segments")).toBe(segments);
});

test("キーで地図を動かすと、止めたポインターの下のマスに仮の表示が付いてくる", async ({
  page,
  game,
}) => {
  await game.open([], 1);
  await page.locator('button[data-menu="road"]').click();
  await page.locator('button[data-tool="road-Small"]').click();
  await game.clickTile(20, 20);
  await game.hoverTile(30, 20);
  await expect(game.map).toHaveAttribute("data-preview-cost", "2500");
  await page.keyboard.down("d");
  await expect
    .poll(async () => Number(await game.map.getAttribute("data-preview-cost")))
    .toBeGreaterThan(2500);
  await page.keyboard.up("d");
});
