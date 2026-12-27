import type { Page } from "@playwright/test";
import { chooseLayer, pickTool } from "../scripts/ui.ts";
import {
  CONNECTED,
  ROAD,
  ROAD_FOR_UTILITIES,
  UNTIL_HOMES,
  WITH_UTILITIES,
  WITHOUT_UTILITIES,
} from "./cities.ts";
import { TICKS_PER_DAY } from "./city.ts";
import { colorDistance, GROUND, mixHex, type Rgba } from "./colors.ts";
import { expect, type Game, test } from "./fixtures.ts";

async function showTheme(page: Page, theme: string): Promise<void> {
  await chooseLayer(page, theme);
  await page.keyboard.press("Escape");
}

/** 供給の届いていない建物の色（#f28b82 に #d93025 の斜線）になるまで待つ。 */
async function expectUnsupplied(game: Game, x: number, y: number): Promise<void> {
  await expect
    .poll(async () => {
      const c = await game.colorAt(x, y);
      return Math.min(colorDistance(c, "#f28b82"), colorDistance(c, "#d93025"));
    })
    .toBeLessThanOrEqual(12);
}

test("電気の主題図では、届いていない建物が赤で塗られる", async ({ page, game }) => {
  await game.open(WITHOUT_UTILITIES, 1, UNTIL_HOMES);
  await showTheme(page, "power");
  await expect(page.locator("#layers")).toHaveAttribute("data-active", "power");
  const { x, y } = await game.firstBuilding();
  await expectUnsupplied(game, x + 0.5, y + 0.8);
});

test("電気の主題図を出したまま発電所を置くと、赤い建物が緑に変わる", async ({ page, game }) => {
  await game.open([...WITHOUT_UTILITIES, ROAD_FOR_UTILITIES], 1, UNTIL_HOMES);
  await showTheme(page, "power");
  const { x, y } = await game.firstBuilding();
  await expectUnsupplied(game, x + 0.5, y + 0.8);
  await pickTool(page, "service-PowerPlant");
  await game.hoverTile(53, 33);
  await expect(game.map).toHaveAttribute("data-service-placeable", "true");
  expect((await game.outcomeOf(() => game.clickTile(53, 33))).outcome).toBe("Applied");
  await game.expectColor(x + 0.5, y + 0.8, "#81c995", 12);
});

test("電気の主題図では、届いている建物が緑で、発電所のほかの地図は薄まる", async ({
  page,
  game,
}) => {
  await game.open(WITH_UTILITIES, 1, UNTIL_HOMES);
  await showTheme(page, "power");
  const { x, y } = await game.firstBuilding();
  await game.expectColor(x + 0.5, y + 0.8, "#81c995", 12);
  await game.expectColor(54.5, 34.5, "#f8e3cf", 3);
  await expect
    .poll(async () => {
      const [r, g, b] = await game.colorAt(45.5, 45.5);
      return r >= 245 && g >= 245 && b >= 240;
    })
    .toBe(true);
  // 建物の届き方と、道路の網の釣り合い
  await expect(page.locator("#theme-legend")).toHaveAttribute("data-theme", "power");
  await expect(page.locator("#theme-legend li")).toHaveCount(5);
});

test("診療所を選ぶと医療の届かない家が赤く浮かび、置くと緑に変わり、道具を離すと元の主題図に戻る", async ({
  page,
  game,
}) => {
  await game.open(CONNECTED, 1, TICKS_PER_DAY);
  const layers = page.locator("#layers");
  await expect(layers).toHaveAttribute("data-active", "traffic");
  await pickTool(page, "service-Clinic");
  await expect(layers).toHaveAttribute("data-active", "health");
  const homes = await game.screenOf(-44, 28);
  const red = async () => (await game.countPixels(homes, 24, [0xf2, 0x8b, 0x82])).count;
  const green = async () => (await game.countPixels(homes, 24, [0x34, 0xa8, 0x53])).count;
  await expect.poll(red).toBeGreaterThan(0);
  expect(await green()).toBe(0);
  await game.hoverTile(-34, 24);
  await expect(game.map).toHaveAttribute("data-service-placeable", "true");
  await expect(page.locator("#tool-info")).toContainText("1,500 人を受け持つ");
  expect((await game.outcomeOf(() => game.clickTile(-34, 24))).outcome).toBe("Applied");
  await expect.poll(green).toBeGreaterThan(0);
  expect(await red()).toBe(0);
  await pickTool(page, "none");
  await expect(layers).toHaveAttribute("data-active", "traffic");
});

test("施設を持ったまま選んだ主題図は、その施設の主題図より優先し、道具を離しても残る", async ({
  page,
  game,
}) => {
  await game.open(CONNECTED, 1);
  const layers = page.locator("#layers");
  await pickTool(page, "service-Clinic");
  await expect(layers).toHaveAttribute("data-active", "health");
  await showTheme(page, "noise");
  await expect(layers).toHaveAttribute("data-active", "noise");
  await pickTool(page, "none");
  await expect(layers).toHaveAttribute("data-active", "noise");
});

test("水道を選ぶと電気は外れ、発電所も薄まる", async ({ page, game }) => {
  await game.open(WITH_UTILITIES, 1);
  await showTheme(page, "power");
  await game.expectColor(54.5, 34.5, "#f8e3cf", 3);
  await showTheme(page, "water");
  await game.expectColor(54.5, 34.5, mixHex("#f8e3cf", "#ffffff", 0.5), 3);
  await expect(page.locator("#layers")).toHaveAttribute("data-active", "water");
  await expect(page.locator("#theme-legend")).toHaveAttribute("data-theme", "water");
  await expect(page.locator('#layers button[data-layer="power"]')).toHaveAttribute(
    "aria-pressed",
    "false",
  );
});

/** 道路 (12, 32)〜(52, 32) の途中の、中心線から across マス離れた点の色。 */
const roadAt = (game: Game, across: number) => game.colorAt(32.5, 32.5 + across);
/** 電気の主題図の青い道路と見分けるため、青が弱い緑だけを数える。 */
const isGreen = ([r, g, b]: Rgba) => g > 150 && g > r + 100 && g > b + 60;

test("交通の主題図は、標準の段で、空いている道路の中に緑の線を重ねる", async ({ page, game }) => {
  await game.open([ROAD], 1);
  await game.zoomTo(9);
  await expect(page.locator("#layers")).toHaveAttribute("data-active", "traffic");
  await expect.poll(async () => isGreen(await roadAt(game, 0))).toBe(true);
  // マスいっぱいには塗らないので、線の外寄りは道路の色のままである
  expect(isGreen(await roadAt(game, 0.3))).toBe(false);
  await showTheme(page, "none");
  await expect.poll(async () => isGreen(await roadAt(game, 0))).toBe(false);
});

test("交通の主題図は、引きの段で、空いている道路を描かず、凡例にも出さない", async ({
  page,
  game,
}) => {
  await game.open([ROAD], 1);
  const free = page.locator("#theme-legend li").filter({ hasText: "空いている" });
  await game.zoomTo(9);
  await expect(free).toHaveCount(1);
  await expect.poll(async () => isGreen(await roadAt(game, 0))).toBe(true);
  await game.zoomTo(1.8);
  await expect(free).toHaveCount(0);
  await expect.poll(async () => isGreen(await roadAt(game, 0))).toBe(false);
});

test("交通の主題図は、寄りの段で、車道の両端に緑の帯を引く", async ({ page, game }) => {
  await game.open([ROAD], 1);
  await game.zoomTo(20);
  const isBand = ([r, g, b]: Rgba) => g > r + 50 && g > b + 50;
  // 小の道路の車道の半分の幅は 0.22 マスで、帯の真ん中はその 0.03 マス内側
  for (const across of [-0.19, 0.19]) {
    await expect.poll(async () => isBand(await roadAt(game, across))).toBe(true);
  }
  await expect.poll(async () => isGreen(await roadAt(game, 0))).toBe(false);
  await expect(page.locator("#theme-legend")).toHaveAttribute("data-theme", "traffic");
});

test("地価の主題図では、何もない土地にも、いちばん安い色が付く", async ({ page, game }) => {
  await game.open([ROAD], 1);
  await showTheme(page, "land");
  // 白で薄めた地面に、「安い」の色を 62% の濃さで重ねる。
  await game.expectColor(30.5, 50.5, mixHex(mixHex(GROUND, "#ffffff", 0.5), "#fde7a9", 0.62), 6);
});
