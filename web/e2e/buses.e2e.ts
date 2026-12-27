import { pickSpeed, pickTool } from "../scripts/ui.ts";
import { ROAD } from "./cities.ts";
import type { Command } from "./city.ts";
import { expect, test } from "./fixtures.ts";

const BUS_RUNNING: Command[] = [ROAD, { type: "CreateBusLine", from: [16, 32], to: [48, 32] }];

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
