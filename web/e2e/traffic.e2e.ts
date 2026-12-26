import { chooseLayer, pickSpeed } from "../scripts/ui.ts";
import { replayRecord, TICKS_PER_DAY } from "./city.ts";
import { expect, test } from "./fixtures.ts";

// 5 日目の 6 時。ここから 2 時間ほどは、混み具合の変わる区間が多い
const BUSY_MORNING = 4 * TICKS_PER_DAY + TICKS_PER_DAY / 4;
// Worker は交通の値を LAYER_CHECK_MS（500 ミリ秒）に 1 回より多くは送らない。間引かなければ、10 tick ごと
// （48 倍なら毎秒 24 回）に送る。届く時刻のずれを見込んで、間引いたときの倍まで許す
const MAX_VALUES_PER_SECOND = 4;

test("交通の値は 48 倍でも間引いて届き、混み具合が変わると線を作り直す", async ({ page, game }) => {
  test.setTimeout(180_000);
  // 混み具合が変わり続ける街でないと、作り直しが起きない。記録は chizu-wasm の
  // tests/fixtures/town.rec の、はじめの 26 件である
  await game.load(replayRecord("web/e2e/records/busy-town.rec", "0", BUSY_MORNING), 60_000);
  const count = async (name: string) => Number((await game.map.getAttribute(name)) ?? "0");
  const builds = () => count("data-traffic-builds");
  await chooseLayer(page, "traffic");
  await expect.poll(builds).toBeGreaterThan(0);
  const buildsBefore = await builds();
  await pickSpeed(page, 48);
  await expect(page.locator("#hud")).toHaveAttribute("data-speed", "48");
  await expect(page.locator("#hud")).toHaveAttribute("data-paused", "false");
  const valuesBefore = await count("data-traffic-values");
  const startedAt = Date.now();
  await page.waitForTimeout(4_000);
  const received = (await count("data-traffic-values")) - valuesBefore;
  const seconds = (Date.now() - startedAt) / 1000;
  expect(received).toBeGreaterThan(1);
  expect(received / seconds).toBeLessThanOrEqual(MAX_VALUES_PER_SECOND);
  await expect.poll(builds, { timeout: 60_000 }).toBeGreaterThanOrEqual(buildsBefore + 2);
});
