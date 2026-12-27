import { pickSpeed, pickTool } from "../scripts/ui.ts";
import { ROAD } from "./cities.ts";
import type { Command } from "./city.ts";
import { expect, test } from "./fixtures.ts";

const BUS_LINE: Command[] = [{ type: "CreateBusLine", from: [16, 32], to: [48, 32] }];
const BUS_RUNNING: Command[] = [ROAD, ...BUS_LINE];
// ROAD と並ぶ、バスの通らない道
const OTHER_ROAD: Command = { type: "BuildRoad", from: [16, 24], to: [48, 24], kind: "Small" };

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
  await pickTool(page, "bus");
  await page.getByRole("button", { name: /の本数を増やす$/ }).click();
  await expect(game.map).toHaveAttribute("data-bus-running", "3");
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
  // 端の 2 つと、新しい 2 つの停留所が、どれも 200m 以内に入る
  await expect(game.map).toHaveAttribute("data-change-walks", "4");
});
