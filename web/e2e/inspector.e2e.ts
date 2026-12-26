import { UNTIL_HOMES, WITH_UTILITIES } from "./cities.ts";
import { expect, test } from "./fixtures.ts";

test("住宅を押すと様子の欄が出て、何もないところを押すと閉じる", async ({ page, game }) => {
  await game.open(WITH_UTILITIES, 1, UNTIL_HOMES);
  const { x, y } = await game.firstBuilding();
  await game.clickTile(x, y);
  const inspector = page.locator("#inspector");
  await expect(inspector).toHaveAttribute("data-title", /^住宅/);
  for (const name of ["世帯", "電気", "水道"]) {
    await expect(inspector.locator("dt").filter({ hasText: name })).not.toHaveCount(0);
  }
  await game.clickTile(60, 50);
  await expect(inspector).toBeHidden();
});

test("発電所を押すと様子の欄が出て、閉じるボタンで閉じる", async ({ page, game }) => {
  await game.open(WITH_UTILITIES, 1);
  await game.clickTile(54, 34);
  const inspector = page.locator("#inspector");
  await expect(inspector).toHaveAttribute("data-title", "発電所（段 1）");
  await expect(inspector).toBeVisible();
  await page.locator("[data-inspector-close]").click();
  await expect(inspector).toBeHidden();
});

test("検査の欄の右の透明な所では、地図を押せる", async ({ page, game }) => {
  // 帯と欄を積む入れ物は、いちばん広い欄の幅まで広がる。欄のない透明な所では、下の地図に届く
  await game.open(WITH_UTILITIES, 1);
  await game.clickTile(54, 34);
  await expect(page.locator("#inspector")).toBeVisible();
  const beside = await page.evaluate(() => {
    const panel = document.querySelector("#inspector")?.getBoundingClientRect();
    const stack = document.querySelector("#overlay")?.getBoundingClientRect();
    if (panel === undefined || stack === undefined) return null;
    const x = panel.right + 4;
    return {
      inside: x < stack.right,
      hit: document.elementFromPoint(x, panel.bottom - 20)?.id,
    };
  });
  expect(beside).toEqual({ inside: true, hit: "map" });
});
