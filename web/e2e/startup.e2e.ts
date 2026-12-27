import { chooseLayer, pickSpeed } from "../scripts/ui.ts";
import { GROUND } from "./colors.ts";
import { expect, type Game, test } from "./fixtures.ts";

// chizu-core の clock.rs と world.rs の値
const TICKS_PER_DAY = 7_200;
const GAME_SECONDS_PER_TICK = 12;
const INITIAL_MONEY = 500_000;

test("スレッドつきの WASM が Worker で動き、正しい和を返す", async ({ page, game }) => {
  await game.start();
  expect(await page.evaluate(() => self.crossOriginIsolated)).toBe(true);
  const status = page.locator("#status");
  await expect(status).toHaveAttribute("data-worker-isolated", "true");
  expect(Number(await status.getAttribute("data-threads"))).toBeGreaterThanOrEqual(2);
  const n = BigInt((await status.getAttribute("data-n")) ?? "0");
  expect(n).toBeGreaterThan(0n);
  await expect(status).toHaveAttribute("data-sum", String((n * (n + 1n)) / 2n));
});

test("起動すると、見えているチャンクと外部接続の高速道路が描かれる", async ({ game }) => {
  await game.start();
  await game.waitAllDrawn();
  await expect(game.map).toHaveAttribute("data-road-segments", /^[1-9]/);
  await game.hideTheme();
  // 高速道路の端のすぐ内側は、買ってある土地で、水辺はない
  await game.expectColor(32, 110, GROUND, 6);
});

test("主題図は初めに「交通」を選び、「なし」にすると凡例が消える", async ({ page, game }) => {
  await game.start();
  const legend = page.locator("#theme-legend");
  await expect(page.locator("#layers")).toHaveAttribute("data-active", "traffic");
  await expect(legend).toBeVisible();
  await expect(legend).toHaveAttribute("data-theme", "traffic");
  await chooseLayer(page, "none");
  await page.keyboard.press("Escape");
  await expect(legend).toBeHidden();
});

test("凡例に区画、建物、印、施設が並ぶ", async ({ page, game }) => {
  await game.start();
  expect(await page.locator("#legend-body li").count()).toBeGreaterThanOrEqual(10);
});

/** 実時間の 1 秒あたりに進む tick の数を、2 秒ほど測る。 */
async function ticksPerSecond(game: Game): Promise<number> {
  const read = () =>
    game.page.evaluate(() => ({
      at: performance.now(),
      tick: Number(document.querySelector<HTMLElement>("#hud")?.dataset.tick),
    }));
  const before = await read();
  await game.page.waitForTimeout(2_000);
  const after = await read();
  return ((after.tick - before.tick) * 1000) / (after.at - before.at);
}

test("時計は実時間に合わせて進み、速度のボタンに従う", async ({ page, game }) => {
  await game.start();
  const hud = page.locator("#hud");
  const normal = await ticksPerSecond(game);
  expect(normal).toBeGreaterThanOrEqual(2.5);
  expect(normal).toBeLessThanOrEqual(10);
  await pickSpeed(page, 6);
  await expect(hud).toHaveAttribute("data-speed", "6");
  const six = await ticksPerSecond(game);
  expect(six).toBeGreaterThanOrEqual(normal * 3);
  expect(six).toBeLessThanOrEqual(normal * 9);
  await pickSpeed(page, 288);
  await expect(hud).toHaveAttribute("data-speed", "288");
  expect(await ticksPerSecond(game)).toBeGreaterThanOrEqual(normal * 10);
});

test("一時停止すると時計が止まり、再開するとまた進む", async ({ page, game }) => {
  await game.start();
  await pickSpeed(page, 288);
  await game.pause();
  const paused = await game.tick();
  expect(await ticksPerSecond(game)).toBe(0);
  await game.resume();
  await expect.poll(() => game.tick()).toBeGreaterThan(paused);
});

test("帯の日、時刻、お金、速度が、時計と始まりの値に合う", async ({ page, game }) => {
  await game.start();
  await pickSpeed(page, 288);
  await expect.poll(() => game.tick()).toBeGreaterThan(TICKS_PER_DAY);
  await game.pause();
  // 一時停止のあいだは枠が変わらないので、1 枠の値をまとめて読める
  const shown = await page.locator("#hud").evaluate((el) => ({ ...(el as HTMLElement).dataset }));
  const tick = Number(shown.tick);
  expect(Number(shown.day)).toBe(Math.floor(tick / TICKS_PER_DAY));
  expect(Number(shown.secondOfDay)).toBe((tick % TICKS_PER_DAY) * GAME_SECONDS_PER_TICK);
  expect(Number(shown.money)).toBe(INITIAL_MONEY);
  expect(shown.speed).toBe("288");
});
