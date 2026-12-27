import type { Page } from "@playwright/test";
import { pickTool } from "../scripts/ui.ts";
import { ROAD_FOR_UTILITIES, UNTIL_HOMES, WITH_UTILITIES, WITHOUT_UTILITIES } from "./cities.ts";
import type { Command } from "./city.ts";
import { colorDistance, type Rgba } from "./colors.ts";
import { expect, type Game, test } from "./fixtures.ts";

const WITH_ROAD: Command[] = [...WITHOUT_UTILITIES, ROAD_FOR_UTILITIES];

/** 施設の道具でマスにカーソルを載せ、置けるかの答えが届くのを待つ。 */
async function hoverService(
  page: Page,
  game: Game,
  service: string,
  at: [number, number],
  placeable: boolean,
): Promise<void> {
  await pickTool(page, `service-${service}`);
  await game.hoverTile(...at);
  await expect(game.map).toHaveAttribute("data-service-placeable", String(placeable));
  await expect(page.locator("#tool-info")).toContainText("費用");
}

/** 建物の左上のマスに出る、電気の印（稲妻）のあたりの、黄色の画素の数。 */
async function yellowMarks(game: Game, at: { x: number; y: number }): Promise<number> {
  // 印の中心は、マスの (0.25, 0.3) にある（roads.ts の markCenter）
  const { zoom } = await game.camera();
  const points: [number, number][] = [];
  for (let dy = -2; dy <= 2; dy++) {
    for (let dx = -2; dx <= 2; dx++) {
      points.push([at.x + 0.25 + dx / zoom, at.y + 0.3 + dy / zoom]);
    }
  }
  const yellow = ([r, g, b]: Rgba) => r > 200 && g > 180 && b < 100;
  return (await game.colorsAt(points)).filter(yellow).length;
}

test("電気の届かない建物に、黄色の印が出る", async ({ game }) => {
  await game.open(WITHOUT_UTILITIES, 1, UNTIL_HOMES);
  await game.hideTheme();
  await expect(game.map).toHaveAttribute("data-unsupplied", /^[1-9]/);
  const building = await game.firstBuilding();
  await expect.poll(() => yellowMarks(game, building)).toBeGreaterThan(0);
});

test("発電所と浄水場を置くと、建物に供給が届いて印が消える", async ({ page, game }) => {
  await game.open(WITH_ROAD, 1, UNTIL_HOMES);
  await game.hideTheme();
  const building = await game.firstBuilding();
  await expect.poll(() => yellowMarks(game, building)).toBeGreaterThan(0);
  for (const [service, x] of [
    ["PowerPlant", 53],
    ["WaterPump", 57],
  ] as const) {
    await hoverService(page, game, service, [x, 33], true);
    // 道路に向く向きが自動で選ばれる
    await expect(game.map).toHaveAttribute("data-service-rotation", "0");
    expect((await game.outcomeOf(() => game.clickTile(x, 33))).outcome).toBe("Applied");
  }
  await expect(game.map).toHaveAttribute("data-unsupplied", "0");
  await pickTool(page, "none");
  await expect.poll(() => yellowMarks(game, building)).toBe(0);
});

test("施設の前の道路を消すと、供給が切れて印がまた出る", async ({ page, game }) => {
  await game.open(WITH_UTILITIES, 1, UNTIL_HOMES);
  await expect(game.map).toHaveAttribute("data-unsupplied", "0");
  await pickTool(page, "bulldoze");
  expect((await game.outcomeOf(() => game.clickTile(59, 32))).outcome).toBe("Applied");
  await expect(game.map).toHaveAttribute("data-unsupplied", /^[1-9]/);
});

test("発電所の敷地は淡い橙で、記号は橙の丸で描かれる", async ({ page, game }) => {
  await game.open(WITH_UTILITIES, 1);
  await game.hideTheme();
  await game.expectColor(54.5, 34.5, "#f8e3cf", 3);
  // 記号は敷地の中心 (55, 35) に、地図の上に重ねたラベルの canvas に描かれる。
  // 丸の左寄り（半径 8px の丸で、絵の稲妻より外）を読む
  const at = await game.screenOf(55, 35);
  const symbol = () =>
    page.evaluate(({ x, y }): [number, number, number, number] => {
      const canvas = document.querySelector<HTMLCanvasElement>("#labels");
      const dpr = window.devicePixelRatio;
      const d = canvas
        ?.getContext("2d")
        ?.getImageData(Math.round((x - 5) * dpr), Math.round(y * dpr), 1, 1).data;
      return [d?.[0] ?? 0, d?.[1] ?? 0, d?.[2] ?? 0, d?.[3] ?? 0];
    }, at);
  await expect.poll(async () => colorDistance(await symbol(), "#e8710a")).toBeLessThanOrEqual(4);
});

test("道路に面していない場所には、置けないと示す", async ({ page, game }) => {
  await game.open(WITH_ROAD, 1);
  await hoverService(page, game, "WaterPump", [45, 45], false);
  await expect(page.locator("#tool-info")).toContainText("置けない");
  // カーソルのそばに、道路の絵の禁止の印と値段が出る。地図から出ると消える
  const tag = page.locator("#cursor-tag");
  await expect(tag).toHaveAttribute("data-refused", "i-road");
  await expect(tag).toContainText("25,000");
  await page.locator("#undo").hover({ force: true });
  await expect(tag).toBeHidden();
});

test("押して断られた印は、別の所を指すと消える", async ({ page, game }) => {
  await game.open(WITH_ROAD, 1);
  await pickTool(page, "bulldoze");
  expect((await game.outcomeOf(() => game.clickTile(45, 45))).outcome).toBe("Denied");
  const tag = page.locator("#cursor-tag");
  await expect(tag).toHaveAttribute("data-refused", "i-close");
  await game.hoverTile(48, 48);
  await expect(tag).toBeHidden();
});

test("道路から離れた所を押しても、施設は道路沿いに寄って置かれる", async ({ page, game }) => {
  await game.open(WITH_ROAD, 1);
  await hoverService(page, game, "PowerPlant", [54, 35], true);
  await expect(game.map).toHaveAttribute("data-service-rotation", "0");
  // R で回すと、道路の反対側へ寄る
  await page.keyboard.press("r");
  await expect(game.map).toHaveAttribute("data-service-rotation", "2");
  await expect(game.map).toHaveAttribute("data-service-placeable", "true");
  expect((await game.outcomeOf(() => game.clickTile(54, 35))).outcome).toBe("Applied");
});

test("施設が道路に重なると、重なったものと当たったマスを示す", async ({ page, game }) => {
  await game.open(WITH_ROAD, 1);
  // Alt を押しているあいだは、道路沿いへ寄せない
  await page.keyboard.down("Alt");
  await hoverService(page, game, "WaterPump", [56, 32], false);
  await expect(page.locator("#tool-info")).toContainText("道路と重なる");
  await expect(game.map).toHaveAttribute("data-service-blocked", /^[1-9]/);
});

test("施設を建物の上に置く前に、消える棟の数を示す", async ({ page, game }) => {
  await game.open(WITH_ROAD, 1, UNTIL_HOMES);
  const { x } = await game.firstBuilding();
  await hoverService(page, game, "WaterPump", [x, 31], true);
  await expect(game.map).toHaveAttribute("data-service-demolishes", /^[1-9]/);
  const count = await game.map.getAttribute("data-service-demolishes");
  await expect(page.locator("#tool-info")).toContainText(`消える：建物 ${count} 棟`);
});

test("共同の駐車場を置く前に、届く範囲と、車を持てない世帯の数を示す", async ({ page, game }) => {
  await game.open(WITH_UTILITIES, 1, UNTIL_HOMES);
  await hoverService(page, game, "ParkingLot", [55, 31], true);
  // 自宅の枠が足りる街なので、車を持てない世帯は 0 である
  await expect(game.map).toHaveAttribute("data-parking-carless", "0");
  await expect(page.locator("#tool-info")).toContainText(
    "範囲 32 マスの中で車を持てない世帯 0・12 台",
  );
});

test("名所の札は、人口が足りないあいだ、費用の代わりに要る人口を出す", async ({ page, game }) => {
  await game.open(WITH_ROAD, 1);
  const garden = page.locator('[data-tool="service-BotanicalGarden"]');
  await expect(garden).toHaveAttribute("data-locked", "");
  await expect(garden.locator(".tool-price")).toHaveText("10,000");
  await hoverService(page, game, "BotanicalGarden", [54, 33], false);
  await expect(page.locator("#tool-info")).toContainText("人口がまだ少なく");
});

test("稼ぎを増やす名所の札には、何が何倍になるかの印が付く", async ({ page, game }) => {
  await game.open([], 8);
  await page.locator('button[data-menu="service"]').click();
  const mark = page.locator('[data-tool="service-University"] .tool-effect');
  await expect(mark).toHaveText("×3");
  await expect(mark.locator("use")).toHaveAttribute("href", "#i-office");
});
