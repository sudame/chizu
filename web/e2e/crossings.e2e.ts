import { pickSpeed, pickTool } from "../scripts/ui.ts";
import { expect, type Game, test } from "./fixtures.ts";
import {
  CROSSING_WITHOUT_TRAIN,
  TRAIN_WITH_CROSSING,
  TRAIN_WITH_ROOM_FOR_CROSSING,
} from "./rail-cities.ts";

/** 踏切 (36, 30) の、遮断機の棒と警報灯の赤（#ea4335）の画素を数える。 */
async function redPixels(game: Game): Promise<number> {
  const p = await game.screenOf(36.5, 30.5);
  return game.countPixels(p, Math.max(8, 0.35 * p.zoom), [0xea, 0x43, 0x35]);
}

test("線路を横切る道路は、踏切ができると見積もり、引くと踏切ができる", async ({ page, game }) => {
  await game.open(TRAIN_WITH_ROOM_FOR_CROSSING, 16);
  await expect(game.map).toHaveAttribute("data-rail-crossings", "0");
  await pickTool(page, "road-Small");
  await game.clickTile(36, 26);
  await game.hoverTile(36, 36);
  await expect(game.map).toHaveAttribute("data-road-crossings", "1");
  await game.clickTile(36, 36);
  await expect(game.map).toHaveAttribute("data-rail-crossings", "1");
});

for (const [stage, zoom] of [
  ["寄り", 16],
  ["細部", 64],
] as const) {
  test(`開いている踏切に、遮断機と警報灯の赤はない（${stage}）`, async ({ game }) => {
    await game.open(CROSSING_WITHOUT_TRAIN, zoom);
    await expect(game.map).toHaveAttribute("data-rail-crossings", "1");
    await expect(game.map).toHaveAttribute("data-closed-crossings", "0");
    expect(await redPixels(game)).toBe(0);
  });
}

test("列車が近づくと踏切が閉じ、赤が描かれ、通り過ぎると開いて消える", async ({ page, game }) => {
  await game.open(TRAIN_WITH_CROSSING, 16);
  await game.resume();
  await pickSpeed(page, 6);
  await expect(game.map).toHaveAttribute("data-closed-crossings", "1");
  await expect.poll(() => redPixels(game), { intervals: [50] }).toBeGreaterThan(0);
  await expect(game.map).toHaveAttribute("data-closed-crossings", "0");
  await expect.poll(() => redPixels(game), { intervals: [50] }).toBe(0);
});
