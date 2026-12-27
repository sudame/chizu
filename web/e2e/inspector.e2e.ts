import { pickTool } from "../scripts/ui.ts";
import { CONNECTED, UNTIL_HOMES, WITH_UTILITIES } from "./cities.ts";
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

test("駐車場を押すと、その駐車場だけの料金を変え、街の料金に戻せる", async ({ page, game }) => {
  await game.open(
    [...WITH_UTILITIES, { type: "PlaceBuilding", kind: "ParkingLot", at: [55, 31], rotation: 2 }],
    1,
  );
  await game.clickTile(55, 31);
  const fee = page.locator("[data-lot-fee-value]");
  await expect(fee).toHaveText("10 / 台（街の料金）");
  // 答えを待たずに続けて押しても、押した回数だけ動く
  const raise = page.locator('[data-lot-fee="1"]');
  await raise.click();
  await raise.click();
  const reset = page.locator("[data-lot-fee-reset]");
  await expect(reset).toBeEnabled();
  await expect(fee).toHaveText("12 / 台");
  await reset.click();
  await expect(fee).toHaveText("10 / 台（街の料金）");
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

test("住民のいる家を押すと、住民と、職場への線が出て、閉じると消える", async ({ page, game }) => {
  await game.open(CONNECTED, 8, 3 * 7200);
  const { x, y } = await game.firstBuilding();
  await game.panTo(x + 20, y);
  await game.clickTile(x, y);
  const inspector = page.locator("#inspector");
  await expect(inspector.locator(".person")).not.toHaveCount(0);
  const links = page.locator("#inspect-links");
  await expect(links).toHaveAttribute("data-links", /^[1-9]/);
  await expect(links.locator("path.flow")).not.toHaveCount(0);
  await inspector.locator("[data-inspector-close]").click();
  await expect(links.locator("path")).toHaveCount(0);
});

test("通勤の帯を押すと、行き先がすべて画面に入るまで地図を引く", async ({ page, game }) => {
  // 職場が隣でも画面からはみ出すほど寄って始める
  await game.open(CONNECTED, 96, 3 * 7200);
  const { x, y } = await game.firstBuilding();
  await game.panTo(x, y);
  const before = (await game.camera()).zoom;
  await game.clickTile(x, y);
  await page.locator("[data-inspect-fit]").click();
  await expect.poll(async () => (await game.camera()).zoom).toBeLessThan(before);
});

test("時間が進んで数が変わっても、通勤の帯のボタンは同じ要素のまま残る", async ({ page, game }) => {
  await game.open(CONNECTED, 16, 3 * 7200 + 2000);
  const { x, y } = await game.firstBuilding();
  await game.panTo(x, y);
  await game.clickTile(x, y);
  const card = page.locator("[data-inspector-card]");
  const fit = await card.locator("[data-inspect-fit]").elementHandle();
  const before = await card.innerHTML();
  // 速さを選ぶと、止めていた時計も動き出す
  await page.locator("#speeds button[data-speed]").last().click();
  await expect(page.locator("#hud")).toHaveAttribute("data-paused", "false");
  await expect.poll(() => card.innerHTML()).not.toBe(before);
  expect(await fit?.evaluate((el) => el.isConnected)).toBe(true);
});

test("道路を押すと、時間帯ごとの車の数と、通る人の行き先が出る", async ({ page, game }) => {
  await game.open(CONNECTED, 8, 3 * 7200 + 2400);
  await game.panTo(-44, 25);
  await game.clickTile(-44, 25);
  const inspector = page.locator("#inspector");
  await expect(inspector.locator(".hour")).toHaveCount(24);
  await expect(inspector.locator(".hour.now")).toHaveCount(1);
  // 走り始めか行き先がこの道路の車しか通らない街でも、通った車に数える
  await expect(inspector.locator(".cap b")).toHaveText(/^[1-9]/);
  await expect(page.locator("#inspect-links path.own")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(page.locator("#inspect-links path")).toHaveCount(0);
});

test("「見る」では、押せるものの上だけ指のカーソルになり、道具を持つと道具のカーソルのまま", async ({
  page,
  game,
}) => {
  await game.open(WITH_UTILITIES, 1);
  const cursor = () => game.map.evaluate((el) => getComputedStyle(el).cursor);
  await game.hoverTile(54, 34);
  await expect.poll(cursor).toBe("pointer");
  await game.hoverTile(20, 50);
  await expect.poll(cursor).toBe("grab");
  // 地図を動かしているあいだは、つかむ形になる
  await page.mouse.down();
  await page.mouse.move(700, 500, { steps: 4 });
  await expect.poll(cursor).toBe("grabbing");
  await page.mouse.up();
  await expect.poll(cursor).toBe("grab");
  await pickTool(page, "bulldoze");
  await game.hoverTile(54, 34);
  await expect.poll(cursor).toBe("crosshair");
  // 地図から出たあとに地図が動いても、押せる印は戻らない
  await page.keyboard.press("Escape");
  await game.hoverTile(54, 34);
  await expect(game.map).toHaveAttribute("data-pressable");
  await page.locator("#zoom-out").click();
  await expect(game.map).not.toHaveAttribute("data-pressable");
});

test("ボタンは、どれも指のカーソルになり、乗せると地の色が変わる", async ({ page, game }) => {
  await game.start();
  await page.locator("#hud-toggle").click();
  const wrong = await page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>("button, summary, a[href], label:has(input)")]
      .filter((el) => {
        const { cursor } = getComputedStyle(el);
        const off = el instanceof HTMLButtonElement && el.disabled;
        return cursor !== (off ? "not-allowed" : "pointer");
      })
      .map((el) => el.id || el.className || el.textContent),
  );
  expect(wrong).toEqual([]);
  for (const id of ["#pause", "#hud-toggle", "#layers-open", "#zoom-in"]) {
    await page.locator(id).hover();
    await expect(page.locator(id)).toHaveCSS("background-image", /gradient/);
  }
});

test("狭い画面で家を押すと、欄に隠れない所まで地図が滑る", async ({ page, game }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await game.open(WITH_UTILITIES, 1, UNTIL_HOMES);
  const { x, y } = await game.firstBuilding();
  // 欄が開く左上に家が来るまで動かしてから押す
  await game.panTo(x + 5, y + 20);
  await game.clickTile(x, y);
  const inspector = page.locator("#inspector");
  await expect(inspector).toBeVisible();
  const hidden = async () => {
    const box = await inspector.boundingBox();
    const at = await game.screenOf(x + 0.5, y + 0.5);
    return box === null || at.y < box.y + box.height;
  };
  await expect.poll(hidden).toBe(false);
  const bar = await page.locator("#toolbar").boundingBox();
  expect((await game.screenOf(x + 0.5, y + 0.5)).y).toBeLessThan(bar?.y ?? 0);
});
