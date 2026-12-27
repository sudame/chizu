import { chooseLayer, pickSpeed, pickTool } from "../scripts/ui.ts";
import { ROAD } from "./cities.ts";
import { expect, test } from "./fixtures.ts";
import {
  TRAIN_RUNNING,
  TRAIN_UNDER_PASSAGE,
  TWO_STATIONS,
  TWO_STATIONS_WITH_GAP,
} from "./rail-cities.ts";

/** 1 本目の路線の色（src/map/lines.ts）。 */
const LINE_COLOR = "#0079c2";

test("駅のない街で路線の道具を押すと、先に置く駅の道具を持つ", async ({ page, game }) => {
  await game.open([ROAD], 16);
  await page.locator('button[data-menu="rail"]').click();
  await expect(page.locator('[data-tool="line"] .tool-needs')).toBeVisible();
  await page.locator('[data-tool="line"]').click();
  await expect(game.map).toHaveAttribute("data-tool", "service-Station");
});

test("駅を 2 つ押すと、本数 0 の路線ができる", async ({ page, game }) => {
  await game.open(TWO_STATIONS, 16);
  await pickTool(page, "line");
  await game.clickTile(25, 30);
  await game.hoverTile(45, 30);
  await game.clickTile(45, 30);
  await expect(game.map).toHaveAttribute("data-rail-lines", "1");
  await expect(page.locator("#line-list li")).toHaveAttribute("data-trains", "0");
  await expect(game.map).toHaveAttribute("data-drawn-train-cars", "0");
});

test("線路が途切れていて路線を引けないと、途切れた所を地図に示し、つなぐと消える", async ({
  page,
  game,
}) => {
  await game.open(TWO_STATIONS_WITH_GAP, 16);
  await pickTool(page, "line");
  await game.clickTile(25, 30);
  await game.hoverTile(45, 30);
  await game.clickTile(45, 30);
  const breaks = page.locator("#rail-breaks");
  await expect(breaks).toHaveAttribute("data-gaps", "34,30,41,30");
  await expect(game.map).toHaveAttribute("data-rail-lines", "0");
  // つなぎに行くあいだも残り、つなぐと消える
  await pickTool(page, "rail");
  await expect(breaks).toHaveAttribute("data-gaps", "34,30,41,30");
  await game.clickTile(34, 30);
  await game.hoverTile(41, 30);
  await game.clickTile(41, 30);
  await expect(breaks).toHaveAttribute("data-gaps", "");
  await pickTool(page, "line");
  await game.clickTile(25, 30);
  await game.hoverTile(45, 30);
  await game.clickTile(45, 30);
  await expect(game.map).toHaveAttribute("data-rail-lines", "1");
});

test("＋を押すと本数が増え、4 両の列車が走る", async ({ page, game }) => {
  await game.open(TWO_STATIONS, 16);
  await pickTool(page, "line");
  await game.clickTile(25, 30);
  await game.hoverTile(45, 30);
  await game.clickTile(45, 30);
  // 作ったばかりの路線は 1 本も走らないので、路線のパネルが詳細つきで開き、次に押す＋を青く塗る
  await expect(page.locator("#lines-panel")).toBeVisible();
  const add = page.getByRole("button", { name: /の本数を増やす$/ });
  await expect(add).toHaveAttribute("data-next");
  await add.click();
  await expect(page.locator("#line-list li")).toHaveAttribute("data-trains", "1");
  await expect(add).not.toHaveAttribute("data-next");
  await game.resume();
  await pickSpeed(page, 6);
  await expect(game.map).toHaveAttribute("data-drawn-train-cars", "4");
  const first = (await game.map.getAttribute("data-first-train-car")) ?? "";
  await expect(game.map).not.toHaveAttribute("data-first-train-car", first);
});

for (const layer of ["traffic", "transit"]) {
  test(`駅に停まる列車は、線路をまたぐ通路の下に描かれる（${layer}）`, async ({ page, game }) => {
    // 隣の駅から戻った列車が、折り返しを待って停まっているあいだに止める
    await game.open(TRAIN_UNDER_PASSAGE, 48, 100);
    await expect(game.map).toHaveAttribute("data-first-train-car", /^22\.25,30\.7/);
    await chooseLayer(page, layer);
    // 列車は手前の線路（y = 30.7）に、駅の端から端まで停まっている。通路（x 30.2〜30.8）の脇には車体の縁が見える
    await game.expectColor(29.1, 30.83, LINE_COLOR, 6);
    await game.expectColor(30.4, 30.83, layer === "transit" ? "#c1cbd5" : "#8ea3bd", 6);
  });
}

test("公共交通の主題図に、凡例と駅ごとの数が出る", async ({ page, game }) => {
  await game.open(TRAIN_RUNNING, 16);
  await chooseLayer(page, "transit");
  await expect(page.locator("#layers")).toHaveAttribute("data-active", "transit");
  // 徒歩圏、乗り換えの点、混み具合の 4 段、駅の丸、乗りきれない駅
  await expect(page.locator("#theme-legend li")).toHaveCount(8);
  await expect(game.map).toHaveAttribute("data-rail-stats", /^[^,]+,[^,]+$/);
});

test("駅を押すと、検査の欄に駅の様子が出る", async ({ page, game }) => {
  await game.open(TRAIN_RUNNING, 16);
  await game.clickTile(25, 30);
  await expect(page.locator("#inspector")).toHaveAttribute("data-title", "駅");
  const names = page.locator("#inspector dt");
  for (const name of ["待っている人", "徒歩圏の世帯", "止まる路線"]) {
    await expect(names.filter({ hasText: name })).not.toHaveCount(0);
  }
  // 乗った人と降りた人を切り替えると、問い合わせ直しても選んだ側のまま残る
  const alight = page.locator('[data-station-side="alight"]');
  await expect(alight).toHaveAttribute("aria-pressed", "false");
  await alight.click();
  await expect(alight).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator('[data-station-side="board"]')).toHaveAttribute(
    "aria-pressed",
    "false",
  );
});

test("3 日乗る人のいない駅を、通知センターが知らせる", async ({ page, game }) => {
  // 3 日は 288 倍でも 15 秒かかり、遅いマシンではさらに延びる
  test.setTimeout(180_000);
  await game.open(TRAIN_RUNNING, 16);
  await game.resume();
  await pickSpeed(page, 288);
  await expect(page.locator('#notice-list li[data-notice="rail-unused"]')).toBeAttached({
    timeout: 120_000,
  });
});
