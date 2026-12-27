// 記録を保存データとして読み込み、Worker が種から再生した街が chizu-cli の街と一致するかと、住民の動きが描かれるかを確かめる。

import { zoomInTo } from "../scripts/ui.ts";
import { moverColorAt } from "../src/map/mover-colors.ts";
import { replayRecord, TICKS_PER_DAY } from "./city.ts";
import { expect, type Game, test } from "./fixtures.ts";

const GOLDEN = "crates/chizu-core/tests/golden";
const SEED = "42";
// 2 日目の 7 時 12 分。工場で働く人が家を出る時刻の山（people.rs の Shift::of）なので、歩く人も車もいる
const MORNING = TICKS_PER_DAY + (TICKS_PER_DAY / 24) * 7 + 60;
// 2 日目の正午。買い物に出た人がいる
const NOON = TICKS_PER_DAY + TICKS_PER_DAY / 2;

type MoverKey = "firstWalker" | "firstCar";

const moverAt = (game: Game, key: MoverKey) =>
  game.map.evaluate((el, k) => (el as HTMLElement).dataset[k] ?? "", key);

/** keys のどれかの移動体が届いているところで止め、届いているものを 1 つずつ画面の中へ寄せて、描かれた色を確かめる。 */
async function expectMoverDrawn(game: Game, keys: MoverKey[]): Promise<void> {
  const present = async () => {
    const all = await Promise.all(keys.map(async (key) => ({ key, at: await moverAt(game, key) })));
    return all.filter(({ at }) => at !== "");
  };
  let found: Awaited<ReturnType<typeof present>> = [];
  // 止めるまでに範囲から出ることがあるので、いるときに止まるまでやり直す
  for (let i = 0; i < 20 && found.length === 0; i++) {
    if (i > 0) {
      await game.resume();
    }
    await expect.poll(async () => (await present()).length).toBeGreaterThan(0);
    await game.pause();
    await game.page.waitForTimeout(300);
    found = await present();
  }
  expect(found, "移動体がいるときに止まる").not.toEqual([]);
  for (const { key, at } of found) {
    // 地図を動かすと Worker に頼む範囲が変わり、最初の移動体が入れ替わることがあるので、読み直しながら寄せる。
    // 範囲の外に出て届かないあいだは、止めた直後の位置へ寄せる
    await expect(async () => {
      const target = (await moverAt(game, key)) || at;
      const [x = 0, y = 0] = target.split(",").map(Number);
      const p = await game.screenOf(x, y);
      if (p.x < 10 || p.y < 10 || p.x > 1270 || p.y > 710) {
        await game.panTo(x, y);
      }
      expect(await moverAt(game, key)).toBe(target);
      expect(moverColorAt([...(await game.colorAt(x, y))])).toBe(true);
    }).toPass({ timeout: 30_000 });
  }
}

test("6 日の記録を Worker で再生すると、chizu-cli と同じ状態ハッシュになる", async ({ game }) => {
  // 通勤、日をまたぐ処理、建物の段階の上がり、家のない世帯が出ていく処理、電気と水道、取り壊しが入る
  test.setTimeout(180_000);
  const save = replayRecord(`${GOLDEN}/long_run.rec`, SEED, 6 * TICKS_PER_DAY);
  await game.start();
  await game.putSave("manual-1", save);
  await game.page.reload();
  // 再生が終わると消えるので、押す前から待つ
  const explained = game.page.waitForFunction(() =>
    document
      .querySelector("#loading-reason")
      ?.textContent?.includes("セーブデータを調整しています"),
  );
  await game.page.locator('#save-start button[data-load="manual-1"]').click();
  await explained;
  await expect(game.saveOpen).toHaveAttribute("data-loaded-hash", save.meta.stateHash, {
    timeout: 120_000,
  });
  await expect(game.saveOpen).toHaveAttribute("data-from-state", "false");
  await expect(game.saveOpen).toHaveAttribute("data-rules-changed", "false");
  // 再生するあいだ、進み具合が届いている
  const reports = await game.saveOpen.getAttribute("data-restore-reports");
  expect(Number(reports)).toBeGreaterThanOrEqual(2);
});

for (const [key, label] of [
  ["firstWalker", "歩く人"],
  ["firstCar", "車"],
] as const) {
  test(`朝の通勤で、${label}が描かれる`, async ({ page, game }) => {
    test.setTimeout(120_000);
    await game.load(replayRecord(`${GOLDEN}/commute.rec`, SEED, MORNING));
    await expect(game.saveOpen).toHaveAttribute("data-rules-changed", "false");
    await zoomInTo(page, 16);
    await expectMoverDrawn(game, [key]);
  });
}

test("昼の買い物で、いる歩く人と車が描かれる", async ({ page, game }) => {
  test.setTimeout(120_000);
  await game.load(replayRecord(`${GOLDEN}/errand.rec`, SEED, NOON));
  await expect(game.saveOpen).toHaveAttribute("data-rules-changed", "false");
  await zoomInTo(page, 16);
  await expectMoverDrawn(game, ["firstWalker", "firstCar"]);
});

test.describe("間引かない描画", () => {
  test.use({ everyFrame: true });

  test("朝の通勤で、道筋のある車の 9 割以上が、道筋に沿って補間される", async ({ page, game }) => {
    await game.load(replayRecord(`${GOLDEN}/commute.rec`, SEED, MORNING));
    await zoomInTo(page, 16);
    await expect(game.map).toHaveAttribute("data-first-car", /./);
    // 割合を測るため、しばらく走らせる
    await page.waitForTimeout(10_000);
    const d = await game.map.evaluate((el) => ({ ...(el as HTMLElement).dataset }));
    // 網を変えていなくても、車を描く道筋が画面に届いている
    expect(Number(d.moverPaths)).toBeGreaterThan(0);
    expect(Number(d.moversRouted)).toBeGreaterThan(0);
    expect(Number(d.moversAlongPath) / Number(d.moversRouted)).toBeGreaterThanOrEqual(0.9);
  });
});
