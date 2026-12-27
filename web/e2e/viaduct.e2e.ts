import { chooseLayer, pickTool } from "../scripts/ui.ts";
import { ROAD } from "./cities.ts";
import { expect, type Game, test } from "./fixtures.ts";
import { VIADUCT_OVER_ROADS, VIADUCT_OVER_TRAIN } from "./rail-cities.ts";

const DECK = "#eceae5";
const numberOf = async (game: Game, name: string) =>
  Number((await game.map.getAttribute(name)) ?? "0");

test("高架は、下の道路を途切れさせて描き、踏切を作らない", async ({ game }) => {
  await game.open(VIADUCT_OVER_ROADS, 16);
  await expect(game.map).toHaveAttribute("data-rail-high-tracks", /^[1-9]/);
  await expect(game.map).toHaveAttribute("data-rail-crossings", "0");
  // 線路の脇は床版の色で、道路のマスの上でも変わらない
  await game.expectColor(45.5, 30.87, DECK, 6);
  await game.expectColor(48.5, 30.87, DECK, 6);
});

test("高架の道具は、坂の長さと費用を引く前に示し、駅の線路の端から引ける", async ({
  page,
  game,
}) => {
  await game.open(
    [
      ROAD,
      { type: "BuildRoad", from: [44, 20], to: [44, 31], kind: "Small" },
      { type: "PlaceBuilding", kind: "Station", at: [30, 31], rotation: 2 },
    ],
    16,
  );
  await pickTool(page, "rail-high");
  await game.clickTile(30, 30);
  // 坂の長さが足りない
  await game.hoverTile(35, 30);
  await expect(game.map).toHaveAttribute("data-rail-placeable", "false");
  await expect(game.map).toHaveAttribute("data-rail-ramps", "9,0");
  // 道路の上を越える
  await game.hoverTile(50, 30);
  await expect(game.map).toHaveAttribute("data-rail-placeable", "true");
  await expect.poll(() => numberOf(game, "data-preview-cost")).toBe(20 * 1500);
  await game.clickTile(50, 30);
  await expect.poll(() => numberOf(game, "data-rail-high-tracks")).toBeGreaterThan(0);
  await expect(game.map).toHaveAttribute("data-rail-crossings", "0");
});

test("取り壊しの範囲は、高架の上に見える", async ({ page, game }) => {
  await game.open(VIADUCT_OVER_ROADS, 16);
  await pickTool(page, "bulldoze");
  await game.hoverTile(45, 29);
  await page.mouse.down();
  await game.hoverTile(46, 31);
  await expect.poll(() => numberOf(game, "data-bulldoze-rail-tiles")).toBeGreaterThan(0);
  await page.mouse.up();
  await expect.poll(() => numberOf(game, "data-rail-high-tracks")).toBeLessThan(3);
});

for (const [layer, color] of [
  ["traffic", DECK],
  // 主題図は、床版の色を地面の色へ半分寄せる
  ["transit", "#f0eee9"],
] as const) {
  test(`地上の列車は、高架の下に隠れる（${layer}）`, async ({ page, game }) => {
    await game.open(VIADUCT_OVER_TRAIN, 24, 189);
    await chooseLayer(page, layer);
    await page.keyboard.press("Escape");
    // 先頭の車両が、もう高架（x 44）の先にいる
    await expect.poll(() => numberOfFirst(game)).toBeGreaterThan(45);
    await game.expectColor(44.87, 27, color, 4);
    await game.expectColor(44.87, 30.3, color, 4);
  });
}

const numberOfFirst = async (game: Game) =>
  Number.parseFloat((await game.map.getAttribute("data-first-train-car")) ?? "0");
