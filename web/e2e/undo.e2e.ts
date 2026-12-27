// 操作の取り消しとやり直しを、ボタンとキーから確かめる。街が元どおりに戻ることの細かい確かめは chizu-wasm の undo.rs にある。

import { pickSpeed, pickTool } from "../scripts/ui.ts";
import { COMMERCIAL, ROAD } from "./cities.ts";
import { colorDistance, GROUND } from "./colors.ts";
import { expect, type Game, test } from "./fixtures.ts";

const zoneAt = async (game: Game) => {
  await game.hoverTile(45, 48);
  const [color] = await game.colorsAt([[45.5, 34.5]]);
  return colorDistance(color ?? [0, 0, 0, 0], GROUND);
};

test("塗った区画を、ボタンで取り消してやり直す", async ({ page, game }) => {
  await game.open([ROAD], 1);
  await game.hideTheme();
  await expect(page.locator("#undo")).toBeDisabled();
  await expect(page.locator("#redo")).toBeDisabled();
  await pickTool(page, "zone-Commercial");
  await game.outcomeOf(() => game.dragTiles([40, 33], [50, 36]));
  await pickTool(page, "none");
  await expect.poll(() => zoneAt(game)).toBeGreaterThan(4);

  const undone = await game.outcomeOf(() => page.locator("#undo").click());
  expect(undone.text).toBe("取り消した：区画を塗った");
  await expect.poll(() => zoneAt(game)).toBeLessThanOrEqual(2);
  await expect(page.locator("#undo")).toBeDisabled();

  const redone = await game.outcomeOf(() => page.locator("#redo").click());
  expect(redone.text).toBe("やり直した：区画を塗った");
  await expect.poll(() => zoneAt(game)).toBeGreaterThan(4);
  await expect(page.locator("#redo")).toBeDisabled();
});

test("引いた道路を、キーで取り消してお金を戻し、やり直す", async ({ page, game }) => {
  await game.open([ROAD], 1);
  const segments = () => game.map.getAttribute("data-road-segments");
  const [before, money] = [await segments(), await game.money()];
  await pickTool(page, "road-Small");
  await game.clickTile(30, 40);
  await game.outcomeOf(() => game.clickTile(40, 40));
  await expect.poll(segments).not.toBe(before);
  // 所持金は、道路網とは別に次の描画で書き直される
  await expect.poll(() => game.money()).toBeLessThan(money);
  const [after, paid] = [await segments(), await game.money()];

  await game.outcomeOf(() => page.keyboard.press("Control+z"));
  await expect.poll(segments).toBe(before);
  await expect.poll(() => game.money()).toBe(money);

  await game.outcomeOf(() => page.keyboard.press("Control+Shift+z"));
  await expect.poll(segments).toBe(after);
  await expect.poll(() => game.money()).toBe(paid);
});

test("時間がたってから取り消すと、戻る時刻を見せてから戻る", async ({ page, game }) => {
  await game.open([ROAD, COMMERCIAL], 1);
  await pickTool(page, "zone-Clear");
  await game.outcomeOf(() => game.dragTiles([40, 33], [50, 36]));
  const at = await game.tick();
  // 止めているときに速度を選ぶと、その速度で動きはじめる
  await pickSpeed(page, 48);
  await expect.poll(() => game.tick()).toBeGreaterThan(at + 400);
  await game.pause();
  await page.locator("#undo").hover();
  await expect(page.locator("#undo")).toHaveAttribute(
    "title",
    /区画を塗った（1 日目 00:00 に戻る）/,
  );
  const undone = await game.outcomeOf(() => page.locator("#undo").click());
  expect(undone.text).toBe("取り消した：区画を塗った（1 日目 00:00 に戻った）");
  await expect.poll(() => game.tick()).toBe(at);
  // 速度と一時停止はそのまま
  await expect(page.locator("#hud")).toHaveAttribute("data-speed", "48");
  await expect(page.locator("#hud")).toHaveAttribute("data-paused", "true");
});
