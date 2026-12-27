import { pickTool } from "../scripts/ui.ts";
import { ROAD } from "./cities.ts";
import type { Command } from "./city.ts";
import { expect, type Game, test } from "./fixtures.ts";

/** 道路の北側（敷地は x 21〜30、y 29〜31）の駅。線路は y = 30 を通る。 */
const STATION: Command = { type: "PlaceBuilding", kind: "Station", at: [30, 31], rotation: 2 };
const TRACK: Command = { type: "BuildRail", from: [30, 30], to: [40, 30] };

const numberOf = async (game: Game, name: string) =>
  Number((await game.map.getAttribute(name)) ?? "0");

test("駅は、置く前に置けることと出入口が分かり、押すと置かれる", async ({ page, game }) => {
  await game.open([ROAD], 16);
  await pickTool(page, "service-Station");
  await game.hoverTile(30, 31);
  await expect(game.map).toHaveAttribute("data-service-placeable", "true");
  // 徒歩圏の円は、中核が答える出入口から描く。出入口は道路（y = 32）の上にあり、世帯はまだいない
  await expect(game.map).toHaveAttribute("data-station-catchment", "0,0");
  await expect(game.map).toHaveAttribute("data-station-doors", /^\d+,32$/);
  await game.clickTile(30, 31);
  await expect(game.map).toHaveAttribute("data-rail-stations", "1");
});

test("駅の裏に道路があれば、反対側にも出入口が付く", async ({ page, game }) => {
  await game.open([ROAD, { type: "BuildRoad", from: [15, 28], to: [40, 28], kind: "Small" }], 16);
  await pickTool(page, "service-Station");
  await game.hoverTile(30, 31);
  await expect(game.map).toHaveAttribute("data-station-doors", /^\d+,(32 \d+,28|28 \d+,32)$/);
});

test("駅の線路の端から、見積もりを見て線路を引ける", async ({ page, game }) => {
  await game.open([ROAD, STATION], 16);
  await expect(game.map).toHaveAttribute("data-rail-stations", "1");
  await pickTool(page, "rail");
  await game.clickTile(30, 30);
  await game.hoverTile(40, 30);
  await expect(game.map).toHaveAttribute("data-rail-placeable", "true");
  // 中核の答えが届くまでは、引けるとして建設費 0 を出す
  await expect.poll(() => numberOf(game, "data-preview-cost")).toBeGreaterThan(0);
  const tracks = await numberOf(game, "data-rail-tracks");
  await game.clickTile(40, 30);
  await expect.poll(() => numberOf(game, "data-rail-tracks")).toBeGreaterThan(tracks);
});

test("道路に沿う線路は、引けないと示す", async ({ page, game }) => {
  // 道路の区間の途中を横切る線路は踏切になるが、沿う線路は引けない
  await game.open([ROAD], 16);
  await pickTool(page, "rail");
  await game.clickTile(42, 32);
  await game.hoverTile(48, 32);
  await expect(game.map).toHaveAttribute("data-rail-placeable", "false");
});

test("寄りの段で、線路は道床の色で描かれる", async ({ game }) => {
  await game.open([ROAD, STATION, TRACK], 16);
  await game.expectColor(35.5, 30.5, "#d8d3c7", 6);
});

test("取り壊しは、消える駅と線路を数え、離すと消す", async ({ page, game }) => {
  await game.open([ROAD, STATION, TRACK], 16);
  await expect(game.map).toHaveAttribute("data-rail-stations", "1");
  await pickTool(page, "bulldoze");
  await game.hoverTile(20, 28);
  await page.mouse.down();
  await game.hoverTile(36, 31);
  await expect.poll(() => numberOf(game, "data-bulldoze-stations")).toBeGreaterThan(0);
  await expect.poll(() => numberOf(game, "data-bulldoze-rail-tiles")).toBeGreaterThan(0);
  await page.mouse.up();
  await expect(game.map).toHaveAttribute("data-rail-stations", "0");
});
