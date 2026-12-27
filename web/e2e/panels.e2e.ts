import { chooseLayer, openHudDetails, pickTool } from "../scripts/ui.ts";
import { ROAD } from "./cities.ts";
import { expect, test } from "./fixtures.ts";

test("収支の欄は閉じて始まり、赤字かどうかが欄と所持金の横に出る", async ({ page, game }) => {
  // 道路の維持費だけがかかるので、赤字になる
  await game.open([ROAD], 1);
  const finance = page.locator("#finance");
  await expect(finance).toHaveAttribute("data-net", /^-\d+$/);
  await expect(finance).toBeHidden();
  await expect(finance).toHaveAttribute("data-deficit", "true");
  await expect(page.locator("#hud")).toHaveAttribute("data-deficit", "true");
});

test("税率を 1% ずつ上げ下げできる", async ({ page, game }) => {
  await game.open([], 1);
  await page.locator("#finance-toggle").click();
  // 学校のない街では、学校で増えた分の行を出さない
  await expect(page.locator("#finance [data-schooled]")).toBeHidden();
  const row = page.locator('#finance [data-zone="Residential"]');
  await expect(row).toHaveAttribute("data-permille", "100");
  await row.getByLabel("住宅の税率を上げる").click();
  await row.getByLabel("住宅の税率を上げる").click();
  await expect(row).toHaveAttribute("data-permille", "120");
  await expect(row.locator(".finance-rate")).toHaveText("12%");
  const message = page.locator("#tool-message");
  await expect(message).toHaveAttribute("data-command", "SetTaxRate");
  await expect(message).toHaveAttribute("data-outcome", "Applied");
  await row.getByLabel("住宅の税率を下げる").click();
  await expect(row).toHaveAttribute("data-permille", "110");
});

test("収支の欄でお金を借りて返せる", async ({ page, game }) => {
  await game.open([], 1);
  await page.locator("#finance-toggle").click();
  const row = page.locator("#finance [data-loan]");
  await expect(row).toHaveAttribute("data-loan", "0");
  await row.getByLabel("お金を借りる").click();
  await row.getByLabel("お金を借りる").click();
  await expect(row).toHaveAttribute("data-loan", "8000");
  await expect(row.locator(".finance-rate")).toHaveText("8,000");
  await expect(page.locator("#finance")).toHaveAttribute("data-net", /^-\d+$/);
  const message = page.locator("#tool-message");
  await expect(message).toHaveAttribute("data-command", "SetLoan");
  await expect(message).toHaveAttribute("data-outcome", "Applied");
  await row.getByLabel("お金を返す").click();
  await row.getByLabel("お金を返す").click();
  await expect(row).toHaveAttribute("data-loan", "0");
});

test("道具の帯に、10 個のボタンが並ぶ", async ({ page, game }) => {
  await game.start();
  await expect(page.locator("#toolbar .tool")).toHaveText([
    "見る",
    "道路",
    "区画",
    "電気・水道",
    "サービス",
    "公園・名所",
    "公共交通",
    "交差点",
    "土地",
    "取り壊す",
  ]);
});

test("道路の種類は 2 段目で選び、選ぶと帯の「道路」が押した状態になる", async ({ page, game }) => {
  await game.start();
  const menu = page.locator("#menu-road");
  const road = page.locator('button[data-menu="road"]');
  const view = page.locator('button[data-tool="none"]');
  await expect(menu).toBeHidden();
  await road.click();
  await expect(menu).toBeVisible();
  await expect(road).toHaveAttribute("aria-expanded", "true");
  await expect(menu.locator('button[data-tool^="road-"]')).toHaveCount(4);
  await expect(menu.locator('button[data-tool^="upgrade-"]')).toHaveCount(4);
  await expect(menu.locator(".row-name")).toHaveText(["引く", "変える"]);
  await page.locator('button[data-tool="upgrade-Large"]').click();
  await expect(game.map).toHaveAttribute("data-tool", "upgrade-Large");
  await expect(road).toHaveAttribute("aria-pressed", "true");
  await expect(view).toHaveAttribute("aria-pressed", "false");
  await page.keyboard.press("Escape");
  await expect(menu).toBeHidden();
  await view.click();
  await expect(road).toHaveAttribute("aria-pressed", "false");
});

test("施設を選ぶと 2 段目が閉じて街が見え、帯のボタンの絵が選んだ施設になる", async ({
  page,
  game,
}) => {
  await game.start();
  const service = page.locator('button[data-menu="utility"]');
  await service.click();
  await page.locator('button[data-tool="service-PowerPlant"]').click();
  await expect(page.locator("#menu-utility")).toBeHidden();
  await expect(game.map).toHaveAttribute("data-tool", "service-PowerPlant");
  await expect(service.locator(".tool-picture")).toBeVisible();
  await service.click();
  await expect(page.locator("#menu-utility")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(service.locator(".tool-picture")).toHaveCount(0);
});

test("駅は公共交通、駐車場は道路の 2 段目にあり、選ぶとその 2 段目が閉じる", async ({
  page,
  game,
}) => {
  await game.start();
  for (const [menu, tool] of [
    ["rail", "service-Station"],
    ["road", "service-ParkingLot"],
  ]) {
    const toggle = page.locator(`button[data-menu="${menu}"]`);
    await toggle.click();
    await page.locator(`#menu-${menu} button[data-tool="${tool}"]`).click();
    await expect(page.locator(`#menu-${menu}`)).toBeHidden();
    await expect(game.map).toHaveAttribute("data-tool", tool ?? "");
    await expect(toggle).toHaveAttribute("aria-pressed", "true");
  }
});

test("Esc を 1 回押すと、詳細の欄も 2 段目も閉じて「見る」に戻る", async ({ page, game }) => {
  await game.start();
  await page.locator("#hud-toggle").click();
  await page.locator('button[data-menu="road"]').click();
  await page.locator('button[data-tool="road-Small"]').click();
  await expect(page.locator("#hud-details")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.locator("#hud-details")).toBeHidden();
  await expect(page.locator("#hud-toggle")).toHaveAttribute("aria-expanded", "false");
  await expect(page.locator("#menu-road")).toBeHidden();
  await expect(game.map).toHaveAttribute("data-tool", "none");
});

test("道路を引きかけて Esc を押すと、始点だけを取り消し、もう一度押すと「見る」に戻る", async ({
  page,
  game,
}) => {
  await game.open([], 1);
  await pickTool(page, "road-Small");
  await game.clickTile(20, 45);
  await page.keyboard.press("Escape");
  await expect(game.map).toHaveAttribute("data-tool", "road-Small");
  await page.keyboard.press("Escape");
  await expect(game.map).toHaveAttribute("data-tool", "none");
});

test("キーボードで 2 段目を開くとフォーカスが中へ動き、Esc で入口へ戻る", async ({
  page,
  game,
}) => {
  await game.start();
  const zone = page.locator('button[data-menu="zone"]');
  await zone.focus();
  await page.keyboard.press("Enter");
  await expect(page.locator("#menu-zone :focus")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(zone).toBeFocused();
});

test("レイヤーのパネルに 17 の主題図と凡例があり、外を押すと閉じる", async ({ page, game }) => {
  await game.start();
  const panel = page.locator("#layer-panel");
  await page.locator("#layers-open").click();
  await expect(panel).toBeVisible();
  await expect(page.locator("#layers button")).toHaveCount(17);
  await expect(panel.locator("#legend")).toHaveCount(1);
  await page.mouse.click(640, 360);
  await expect(panel).toBeHidden();
});

for (const [name, width, height, closes] of [
  ["縦向きのスマホ", 390, 844, true],
  ["横向きのスマホ", 844, 390, true],
  ["広い画面", 1280, 720, false],
] as const) {
  test(`${name}でレイヤーを選ぶと、パネルは${closes ? "閉じて、地図と凡例が見える" : "開いたまま"}`, async ({
    page,
    game,
  }) => {
    await page.setViewportSize({ width, height });
    await game.start();
    await chooseLayer(page, "water");
    await expect(page.locator("#theme-legend")).toHaveAttribute("data-theme", "water");
    await expect(page.locator("#layer-panel")).toBeVisible({ visible: !closes });
    await expect(page.locator("#theme-legend")).toBeVisible({ visible: closes });
    if (closes) {
      // 欄を開いているあいだは、重なるので譲る
      await openHudDetails(page);
      await expect(page.locator("#theme-legend")).toBeHidden();
      await page.keyboard.press("Escape");
      await expect(page.locator("#theme-legend")).toBeVisible();
      // 道具を持つと、説明の行が出て左下の部品が上がるので譲る
      await pickTool(page, "bulldoze");
      await expect(page.locator("#theme-legend")).toBeHidden();
    }
  });
}

test("道具を選ぶと使い方が出て、別の道具に替えると前の結果の文が消える", async ({ page, game }) => {
  await game.open([], 1);
  const info = page.locator("#tool-info");
  const message = page.locator("#tool-message");
  await expect(info).toBeEmpty();
  await pickTool(page, "bulldoze");
  await expect(info).toHaveText("壊すものを押すか、引きずって囲む");
  // 何もない所は壊せないので、断った理由が出る
  expect((await game.outcomeOf(() => game.clickTile(10, 10))).text).not.toBe("");
  await pickTool(page, "zone-Commercial");
  await expect(message).toBeEmpty();
  await expect(info).toHaveText("道路沿いを引きずって塗る");
  // 前に通ったマスの見積もりではなく、使い方から始まる
  await pickTool(page, "service-PowerPlant");
  await expect(info).toHaveText("道路の近くを押すと、道路沿いに置く");
  await page.mouse.move(640, 300);
  await expect(info).toContainText("費用");
});

test("結果の文は、読み終えたころに消える", async ({ page, game }) => {
  await game.open([], 1);
  await pickTool(page, "bulldoze");
  expect((await game.outcomeOf(() => game.clickTile(10, 10))).text).not.toBe("");
  await expect(page.locator("#tool-message")).toBeEmpty({ timeout: 15_000 });
});
