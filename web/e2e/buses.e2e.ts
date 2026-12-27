import { openLines, pickSpeed, pickTool } from "../scripts/ui.ts";
import { ROAD } from "./cities.ts";
import type { Command } from "./city.ts";
import { expect, test } from "./fixtures.ts";
import { TWO_STATIONS } from "./rail-cities.ts";

const BUS_LINE: Command[] = [{ type: "CreateBusLine", from: [16, 32], to: [48, 32] }];
const BUS_RUNNING: Command[] = [ROAD, ...BUS_LINE];
// ROAD と並ぶ、バスの通らない道
const OTHER_ROAD: Command = { type: "BuildRoad", from: [16, 24], to: [48, 24], kind: "Small" };

const id = (index: number) => ({ index, generation: 0 });

test("道路を 2 か所押すとバスの路線ができ、続けて押すと延びる", async ({ page, game }) => {
  await game.open([ROAD], 16);
  await pickTool(page, "bus");
  // 停まる所は、押す前に中核が答える
  await game.hoverTile(16, 32);
  await expect(game.map).toHaveAttribute("data-bus-at", /^\d+,\d+$/);
  await game.clickTile(16, 32);
  await game.hoverTile(32, 32);
  await game.clickTile(32, 32);
  await expect(game.map).toHaveAttribute("data-bus-lines", "2");
  await expect(page.locator("#line-list li")).toHaveAttribute("data-trains", "2");
  await game.hoverTile(48, 32);
  await game.clickTile(48, 32);
  await expect(game.map).toHaveAttribute("data-bus-lines", "3");
});

test("道路から少し外れて押しても、そばの道路にバス停ができる", async ({ page, game }) => {
  await game.open([ROAD], 16);
  await pickTool(page, "bus");
  // 道路は y = 32 を通る。答えを待つためにカーソルを乗せてから押す
  await game.hoverTile(16, 33);
  await expect(game.map).toHaveAttribute("data-bus-at", "16,32");
  await game.clickTile(16, 33);
  await game.hoverTile(32, 31);
  await expect(game.map).toHaveAttribute("data-bus-at", "32,32");
  await game.clickTile(32, 31);
  await expect(game.map).toHaveAttribute("data-bus-lines", "2");
});

test("道路でない所は、停まれないと示す", async ({ page, game }) => {
  await game.open([ROAD], 16);
  await pickTool(page, "bus");
  await game.hoverTile(16, 32);
  await expect(game.map).toHaveAttribute("data-bus-at", /^\d+,\d+$/);
  await game.hoverTile(30, 20);
  await expect(game.map).toHaveAttribute("data-bus-at", "");
});

test("路線のバスが走り、＋で増える", async ({ page, game }) => {
  await game.open(BUS_RUNNING, 16);
  await game.resume();
  await pickSpeed(page, 6);
  await expect(game.map).toHaveAttribute("data-bus-running", "2");
  await openLines(page);
  await page.getByRole("button", { name: /の本数を増やす$/ }).click();
  await expect(game.map).toHaveAttribute("data-bus-running", "3");
});

test("路線ごとに運賃を変え、街の運賃に戻せる", async ({ page, game }) => {
  await game.open([ROAD, ...BUS_LINE], 16);
  await openLines(page);
  const row = page.locator("#line-list .line-money");
  await expect(row).toHaveAttribute("data-fare", "5");
  await expect(row).toHaveAttribute("data-own", "false");
  // 走らせた分の維持費だけがかかっている
  await expect(page.locator("#line-list .line-net")).toHaveAttribute("data-net", "minus");
  const raise = page.getByRole("button", { name: "の運賃を上げる" });
  await raise.click();
  await raise.click();
  await expect(row).toHaveAttribute("data-fare", "7");
  await expect(row).toHaveAttribute("data-own", "true");
  await page.getByRole("button", { name: "街の運賃に戻す" }).click();
  await expect(row).toHaveAttribute("data-fare", "5");
  await expect(row).toHaveAttribute("data-own", "false");
});

test("運賃を押してすぐ取り消すと、元の運賃から数え直す", async ({ page, game }) => {
  await game.open([ROAD, ...BUS_LINE], 16);
  await openLines(page);
  const row = page.locator("#line-list .line-money");
  await expect(row).toHaveAttribute("data-fare", "5");
  const raise = page.getByRole("button", { name: "の運賃を上げる" });
  await raise.click();
  await expect(page.locator("#undo")).toBeEnabled();
  await page.keyboard.press("Control+z");
  await expect(row.locator(".line-count")).toHaveText("5");
  await expect(row).toHaveAttribute("data-own", "false");
  await raise.click();
  await expect(row).toHaveAttribute("data-fare", "6");
});

test("バス通りの道具を持つと、バスの通る道が地図に出て、効かない道は札で示す", async ({
  page,
  game,
}) => {
  await game.open([ROAD, OTHER_ROAD, ...BUS_LINE], 16);
  await pickTool(page, "upgrade-Bus");
  // 車のいない街なので、バスの通る道はあっても、長く待たされる道はない
  await expect(game.map).toHaveAttribute("data-bus-streets", "0/1");
  await game.hoverTile(30, 32);
  const tag = page.locator("#cursor-tag");
  await expect(tag.locator('.tag-item[data-tone="soft"] use')).toHaveAttribute("href", "#i-clock");
  await game.hoverTile(30, 24);
  await expect(tag.locator('.tag-item[data-tone="bad"] use')).toHaveAttribute("href", "#i-bus");
});

test("別の路線の停留所を近くに置くと、歩いて乗り換えられる所としてつながる", async ({
  page,
  game,
}) => {
  const cross: Command = { type: "BuildRoad", from: [32, 16], to: [32, 48], kind: "Small" };
  await game.open([ROAD, cross, ...BUS_LINE], 16);
  await expect(game.map).toHaveAttribute("data-change-walks", "0");
  await pickTool(page, "bus");
  for (const y of [20, 38]) {
    await game.hoverTile(32, y);
    await expect(game.map).toHaveAttribute("data-bus-at", `32,${y}`);
    await game.clickTile(32, y);
  }
  // どの停留所どうしも 200m 以内に入るが、同じ 2 本の路線をつなぐので、いちばん近い組だけを出す
  await expect(game.map).toHaveAttribute("data-change-walks", "1");
});

test("離れた駅のあいだに道をつなぐと、歩いて乗り換えられる所としてつながる", async ({
  page,
  game,
}) => {
  // 上の街の路線と、16 マス南に写した路線。2 つの駅前の道路はつながっていない
  const south = (at: [number, number]): [number, number] => [at[0], at[1] + 16];
  await game.open(
    [
      ...TWO_STATIONS,
      { type: "BuildRoad", from: south([8, 32]), to: south([56, 32]), kind: "Small" },
      { type: "PlaceBuilding", kind: "Station", at: south([30, 31]), rotation: 2 },
      { type: "PlaceBuilding", kind: "Station", at: south([50, 31]), rotation: 2 },
      { type: "BuildRail", from: south([30, 30]), to: south([41, 30]) },
      { type: "CreateLine", from: id(0), to: id(1) },
      { type: "CreateLine", from: id(2), to: id(3) },
      { type: "SetLineTrains", line: id(0), trains: 1 },
      { type: "SetLineTrains", line: id(1), trains: 1 },
    ],
    10,
  );
  await expect(game.map).toHaveAttribute("data-change-walks", "0");
  await pickTool(page, "road-Small");
  await game.clickTile(20, 32);
  await game.clickTile(20, 48);
  await expect(game.map).not.toHaveAttribute("data-change-walks", "0");
});

test("バス停をつまんで動かすと、路線がそのまま付いてくる", async ({ page, game }) => {
  await game.open(BUS_RUNNING, 16);
  await pickTool(page, "bus");
  await expect(page.locator("#bus-trash")).toBeHidden();
  await game.hoverTile(16, 32);
  await page.mouse.down();
  await game.hoverTile(24, 32);
  await expect(page.locator("#bus-trash")).toBeVisible();
  await expect(game.map).toHaveAttribute("data-bus-at", "24,32");
  await page.mouse.up();
  await expect(page.locator("#bus-trash")).toBeHidden();
  await expect(game.map).toHaveAttribute("data-bus-stops", "24,32 48,32");
  await expect(game.map).toHaveAttribute("data-bus-lines", "2");
});
