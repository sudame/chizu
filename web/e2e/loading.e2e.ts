import { expect, test } from "./fixtures.ts";

test("WASM が届くまで読み込み画面が全体を覆い、地図が描けたら消える", async ({
  page,
  game,
  previewUrl,
}) => {
  let release = () => {};
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route("**/*.wasm", async (route) => {
    await held;
    await route.continue();
  });
  await page.goto(previewUrl);
  const loading = page.locator("#loading");
  await expect(loading).toHaveAttribute("data-state", "loading");
  await expect(page.locator("#loading-badge")).toBeVisible();
  // 押しても、まだ動かない道具に届かない
  const covered = await page.locator("#toolbar").evaluate((el) => {
    const r = el.getBoundingClientRect();
    const top = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
    return top?.closest("#loading") !== null;
  });
  expect(covered).toBe(true);

  release();
  await expect(loading).toHaveCount(0);
  await game.waitAllDrawn();
});

test("WASM を取れないと失敗の印を出し、ボタンで読み直せる", async ({ page, game, previewUrl }) => {
  await page.route("**/*.wasm", (route) => route.abort());
  await page.goto(previewUrl);
  const loading = page.locator("#loading");
  await expect(loading).toHaveAttribute("data-state", "error");
  await expect(page.locator("#loading-error-detail")).toContainText("WASM を動かせなかった");

  await page.unroute("**/*.wasm");
  await page.locator("#loading-retry").click();
  await expect(loading).toHaveCount(0);
  await game.waitAllDrawn();
});

test("画面のスクリプトを取れなくても、失敗の印を出す", async ({ page, previewUrl }) => {
  await page.route("**/assets/index-*.js", (route) => route.abort());
  await page.goto(previewUrl);
  await expect(page.locator("#loading")).toHaveAttribute("data-state", "error");
  await expect(page.locator("#loading-retry")).toBeVisible();
});

test("街を選んでいるあいだは、回る輪を出さない", async ({ page, game }) => {
  await game.start();
  await game.putSave("manual-1", {
    meta: {
      formatVersion: 0,
      seed: "0",
      tick: 1,
      commandCount: 0,
      day: 0,
      secondOfDay: 0,
      money: "0",
      stateHash: "0000000000000000",
    },
    commands: [],
  });
  await page.reload();
  await expect(page.locator("#save-start")).toBeVisible();
  await expect(page.locator("#loading-badge")).toBeHidden();
  await page.locator("#save-new").click();
  await expect(page.locator("#loading")).toHaveCount(0);
});

test("WebGL2 を使えないと、無地の地図を見せずに失敗の印を出す", async ({ page, previewUrl }) => {
  await page.addInitScript(() => {
    const getContext = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = function (
      this: HTMLCanvasElement,
      ...args: unknown[]
    ) {
      return args[0] === "webgl2" ? null : Reflect.apply(getContext, this, args);
    } as typeof getContext;
  });
  await page.goto(previewUrl);
  await expect(page.locator("#loading")).toHaveAttribute("data-state", "error");
  await expect(page.locator("#loading-error-detail")).toContainText("地図を描けない");
});
