import { chooseLayer, openHudDetails, pickSpeed, pickTool } from "../scripts/ui.ts";
import { stageWeights } from "../src/map/stages.ts";
import { COMMERCIAL, ROAD, UNTIL_HOMES, WITHOUT_UTILITIES } from "./cities.ts";
import { colorDistance, GROUND, mixHex, rgb } from "./colors.ts";
import { expect, type Game, test } from "./fixtures.ts";

// 引きと標準のあいだの倍率では、区画の地面に街区の面を、建物の上に建物のまとまりを薄く重ねる
const emptyZone = (ground: string, block: string, zoom: number) =>
  mixHex(ground, block, stageWeights(zoom).blocks);
const buildingColor = (ground: string, block: string, cluster: string, zoom: number) =>
  mixHex(emptyZone(ground, block, zoom), cluster, stageWeights(zoom).clusters);
const highHome = (zoom: number) => buildingColor("#eef4e6", "#cde0b9", "#d3e3c0", zoom);
const lowHome = (zoom: number) => buildingColor("#f0f5d6", "#d6e59c", "#dce8ad", zoom);
const commercialGround = (zoom: number) => emptyZone("#eaf0f8", "#dde6f3", zoom);

/** カーソルの下の仮の表示が、色を読むマスにかからないよう離す。 */
const moveAway = (game: Game) => game.hoverTile(45, 48);

test("区画の道具を選ぶと、塗れるマスが青みがかる", async ({ page, game }) => {
  await game.open([ROAD], 1);
  await game.hideTheme();
  await pickTool(page, "zone-Commercial");
  await moveAway(game);
  // 塗れるのは道路から 6 マス以内で、地面に青（#1a73e8）を 10% 重ねる
  await game.expectColor(45.5, 37.5, mixHex(GROUND, "#1a73e8", 0.1), 3);
  await game.expectColor(45.5, 45.5, GROUND, 2);
});

for (const [name, zone, hex] of [
  ["商業", "Commercial", commercialGround],
  ["低密度の住宅", "ResidentialLow", (z: number) => emptyZone("#f0f5d6", "#e7efc3", z)],
] as const) {
  test(`${name}の区画を塗ると、その種類の地面の色で描かれる`, async ({ page, game }) => {
    await game.open([ROAD], 1);
    await game.hideTheme();
    await pickTool(page, `zone-${zone}`);
    const result = await game.outcomeOf(() => game.dragTiles([40, 33], [50, 36]));
    expect(result).toMatchObject({ command: "PaintZone", outcome: "Applied" });
    await moveAway(game);
    await game.expectColor(45.5, 34.5, hex((await game.camera()).zoom), 4);
  });
}

test("区画を消す道具で、塗った区画が消える", async ({ page, game }) => {
  await game.open([ROAD, COMMERCIAL], 1);
  await game.hideTheme();
  await pickTool(page, "zone-Clear");
  const result = await game.outcomeOf(() => game.dragTiles([40, 33], [50, 36]));
  expect(result).toMatchObject({ command: "PaintZone", outcome: "Applied" });
  await pickTool(page, "none");
  await game.expectColor(45.5, 34.5, GROUND, 2);
});

test("道路から少し離して引きずっても、道路の際まで塗る", async ({ page, game }) => {
  await game.open([ROAD], 1);
  await game.hideTheme();
  await pickTool(page, "zone-Commercial");
  // Alt を押しているあいだは、引きずった範囲のまま送る
  await page.keyboard.down("Alt");
  expect((await game.outcomeOf(() => game.dragTiles([40, 35], [50, 37]))).outcome).toBe("Denied");
  await page.keyboard.up("Alt");
  const result = await game.outcomeOf(() => game.dragTiles([40, 35], [50, 37]));
  expect(result).toMatchObject({ command: "PaintZone", outcome: "Applied" });
  await moveAway(game);
  await game.expectColor(45.5, 33.5, commercialGround((await game.camera()).zoom), 4);
});

test("道路から離れた場所は、理由つきで断られる", async ({ page, game }) => {
  await game.open([ROAD], 1);
  await pickTool(page, "zone-Commercial");
  const result = await game.outcomeOf(() => game.dragTiles([45, 45], [47, 47]));
  expect(result.outcome).toBe("Denied");
  expect(result.text).toContain("塗れるマスがない");
});

test("住宅の区画に、時間を進めると建物が建ち、数と人口と需要が出る", async ({ page, game }) => {
  await game.open([ROAD], 1);
  await pickTool(page, "zone-Residential");
  await game.outcomeOf(() => game.dragTiles([14, 26], [30, 31]));
  const numbers = page.locator("#city-numbers");
  await expect(numbers).toHaveAttribute("data-buildings", "0");
  await game.resume();
  await pickSpeed(page, 288);
  await expect(numbers).toHaveAttribute("data-buildings", /^[1-9]/);
  await expect(page.locator("#overview")).toHaveAttribute("data-population", /^\d+$/);
  await expect(page.locator("#overview-happiness")).toHaveAttribute("title", /^幸福度/);
  await expect(page.locator("#demand .bar").first()).toHaveAttribute("data-demand", /^-?\d+$/);
});

test("高密度の住宅の建物が、緑で描かれる", async ({ game }) => {
  await game.open(WITHOUT_UTILITIES, 1, UNTIL_HOMES);
  await game.hideTheme();
  const { x, y } = await game.firstBuilding();
  // 印と重ならない、左上のマスの下寄りを読む
  await game.expectColor(x + 0.5, y + 0.8, highHome((await game.camera()).zoom), 4);
});

test("低密度の住宅の建物が、高密度と違う黄緑で描かれる", async ({ game }) => {
  const low = {
    type: "PaintZone",
    area: [
      [14, 29],
      [18, 31],
    ],
    zone: "ResidentialLow",
  };
  await game.open([ROAD, low], 1, UNTIL_HOMES);
  await game.hideTheme();
  await game.firstBuilding();
  const { zoom } = await game.camera();
  expect(colorDistance([...rgb(lowHome(zoom)), 255], highHome(zoom))).toBeGreaterThan(4);
  // 敷地には私道や駐車場の淡い面もかかるので、区画の中から建物の本体の色の点を探す
  const points: [number, number][] = [];
  for (let x = 14; x <= 18; x++) {
    for (let y = 29; y <= 31; y++) {
      points.push([x + 0.6, y + 0.8]);
    }
  }
  await expect
    .poll(async () =>
      Math.min(...(await game.colorsAt(points)).map((c) => colorDistance(c, lowHome(zoom)))),
    )
    .toBeLessThanOrEqual(4);
});

test("需要の絵を押すと内訳と塗るボタンが出て、塗るを押すとその区画の道具になる", async ({
  page,
  game,
}) => {
  await game.open([ROAD], 1);
  await openHudDetails(page);
  const factory = page.locator("#demand button").nth(2);
  const factors = page.locator("#demand-factors");
  await expect(factors).toBeHidden();
  await factory.click();
  await expect(factors).toBeVisible();
  await expect(factory).toHaveAttribute("aria-expanded", "true");
  await page.locator("#demand-paint").click();
  await expect(game.map).toHaveAttribute("data-tool", "zone-Industrial");
  await expect(page.locator("#demand-paint-more")).toBeHidden();
  await factory.click();
  await expect(factors).toBeHidden();
});

test("住宅の需要は、低密度と高密度に分けて出し、どちらの道具も持てる", async ({ page, game }) => {
  await game.open([ROAD], 1);
  await openHudDetails(page);
  await page.locator("#demand button").first().click();
  const factors = page.locator("#demand-factors");
  for (const [name, tool] of [
    ["低密度の住宅", "zone-ResidentialLow"],
    ["高密度の住宅", "zone-Residential"],
  ] as const) {
    await factors.getByRole("button", { name }).click();
    await expect(game.map).toHaveAttribute("data-tool", tool);
  }
});

test("需要の主題図では、建物のない区画を需要の高さの濃さで塗る", async ({ page, game }) => {
  await game.open([ROAD, COMMERCIAL], 1);
  await chooseLayer(page, "demand");
  await page.keyboard.press("Escape");
  const demand = page.locator("#demand .bar").nth(1);
  await expect(demand).toHaveAttribute("data-demand", /./);
  const level = Math.min(Math.max(Number(await demand.getAttribute("data-demand")) / 100, 0), 1);
  const painted = mixHex("#ffffff", "#91a9d4", 0.15 + 0.85 * level);
  await game.expectColor(45.5, 34.5, painted, 3);
  // 塗る前の区画の地面とは見分けられる
  const ground = commercialGround((await game.camera()).zoom);
  expect(colorDistance([...rgb(painted), 255], ground)).toBeGreaterThan(4);
  await expect(page.locator("#theme-legend")).toHaveAttribute("data-theme", "demand");
  await expect(page.locator("#theme-legend li")).toHaveCount(4);
});

test("上限まで寄ると、住宅に屋根の線を描き足す", async ({ game }) => {
  await game.open(WITHOUT_UTILITIES, 1, UNTIL_HOMES);
  await game.hideTheme();
  await game.firstBuilding();
  // 細部の段（倍率 32 から上）に入るまでは、細部の頂点を作らない
  await game.zoomTo(20);
  await expect(game.map).not.toHaveAttribute("data-detail-builds");
  const roof = (await game.map.getAttribute("data-first-roof")) ?? "";
  const [, , right = 0, bottom = 0] = roof.split(",").map(Number);
  await game.panTo(right, bottom);
  await game.zoomTo(128);
  await expect(game.map).toHaveAttribute("data-detail-roofs", /^[1-9]/);
  // 屋根の右下の角から 45 度に隅棟が延びる。角から 0.15 マス先の、隅棟の上と脇を比べる
  const ridge: [number, number][] = [];
  for (const dx of [-1, 0, 1]) {
    for (const dy of [-1, 0, 1]) {
      ridge.push([right - 0.15 + dx / 128, bottom - 0.15 + dy / 128]);
    }
  }
  await expect
    .poll(async () =>
      Math.min(...(await game.colorsAt(ridge)).map((c) => colorDistance(c, "#a7c18e"))),
    )
    .toBeLessThanOrEqual(8);
  await game.expectColor(right - 0.18, bottom - 0.04, "#d3e3c0", 8);
});

test("引きずっているあいだ、塗れないマスを除いた数だけを区画の色で見せる", async ({
  page,
  game,
}) => {
  await game.open([ROAD], 1);
  await pickTool(page, "zone-Commercial");
  const from = await game.screenOf(40.5, 33.5);
  const to = await game.screenOf(49.5, 42.5);
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(to.x, to.y, { steps: 4 });
  // 道路から 6 マスまでの 10 列
  await expect(game.map).toHaveAttribute("data-preview-zone-tiles", "60");
  const result = await game.outcomeOf(() => page.mouse.up());
  expect(result).toMatchObject({ command: "PaintZone", outcome: "AppliedPartly" });
  await expect(page.locator("#tool-message")).toHaveText("区画を塗った");
});
