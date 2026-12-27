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
  const bar = page.locator("#loading-bar");
  await expect(bar).toBeVisible();
  // WASM が 1 バイトも届いていないので、スクリプトが動いた分だけ伸びている
  await expect(bar).toHaveAttribute("aria-valuenow", "8");
  await expect(page.locator("#loading-reason")).toHaveText(
    "ゲームのデータをダウンロードしています",
  );
  // 押しても、まだ動かない道具に届かない
  const covered = await page.locator("#toolbar").evaluate((el) => {
    const r = el.getBoundingClientRect();
    const top = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
    return top?.closest("#loading") !== null;
  });
  expect(covered).toBe(true);
  await page.keyboard.press("Space");

  release();
  await expect(loading).toHaveCount(0);
  await game.waitAllDrawn();
  // 覆われているあいだに押したキーでは、街が止まらない
  await expect(page.locator("#hud")).not.toHaveAttribute("data-paused", "true");
});

test("WASM を取れないと失敗の印を出し、ボタンで読み直せる", async ({ page, game, previewUrl }) => {
  await page.route("**/*.wasm", (route) => route.abort());
  await page.goto(previewUrl);
  const loading = page.locator("#loading");
  await expect(loading).toHaveAttribute("data-state", "error");
  await expect(page.locator("#loading-error-detail")).toContainText("WASM を動かせなかった");
  await expect(page.locator("#loading-bar")).toBeHidden();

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

test("街を選んでいるあいだは、回る輪とバーを出さない", async ({ page, game }) => {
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
  await expect(page.locator("#loading-bar")).toBeHidden();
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

/** ページを開いた直後の WebGL のコンテキストを失わせる。restoreAfterMs を渡すと、そのあとで戻す。 */
function loseContextAtStart(options: { restoreAfterMs: number | null }): void {
  const getContext = HTMLCanvasElement.prototype.getContext;
  let taken = false;
  HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, ...args: unknown[]) {
    const context = Reflect.apply(getContext, this, args);
    if (args[0] === "webgl2" && !taken) {
      taken = true;
      const extension = (context as WebGL2RenderingContext).getExtension("WEBGL_lose_context");
      extension?.loseContext();
      if (options.restoreAfterMs !== null) {
        setTimeout(() => extension?.restoreContext(), options.restoreAfterMs);
      }
    }
    return context;
  } as typeof getContext;
}

test("開いた直後にコンテキストが失われていても、戻れば地図を描く", async ({
  page,
  game,
  previewUrl,
}) => {
  let loads = 0;
  page.on("load", () => loads++);
  await page.addInitScript(loseContextAtStart, { restoreAfterMs: 1_500 });
  await page.goto(previewUrl);
  await expect(page.locator("#loading")).toHaveCount(0);
  await game.waitAllDrawn();
  expect(loads).toBe(1);
});

test("失われたと分かる前に描き手を作れなくても、戻れば地図を描く", async ({
  page,
  game,
  previewUrl,
}) => {
  await page.addInitScript(loseContextAtStart, { restoreAfterMs: 1_500 });
  await page.addInitScript(() => {
    // 覆いは消えるので、失敗の印が一度でも出たことを残しておく
    new MutationObserver(() => {
      if (document.querySelector('#loading[data-state="error"]') !== null) {
        document.documentElement.dataset.failed = "true";
      }
    }).observe(document, { subtree: true, childList: true, attributeFilter: ["data-state"] });
    // 知らせが届くまで、失われていないと答える
    let told = false;
    addEventListener(
      "webglcontextlost",
      () => {
        told = true;
      },
      true,
    );
    const isContextLost = WebGL2RenderingContext.prototype.isContextLost;
    WebGL2RenderingContext.prototype.isContextLost = function () {
      return told && Reflect.apply(isContextLost, this, []);
    };
  });
  const loading = page.locator("#loading");
  await page.goto(previewUrl);
  await expect(loading).toHaveCount(0);
  await game.waitAllDrawn();
  expect(await page.evaluate(() => document.documentElement.dataset.failed)).toBeUndefined();
});

test("コンテキストが戻らなければ 1 度だけ読み直し、それでも戻らなければ理由と機種を出す", async ({
  page,
  previewUrl,
}) => {
  test.slow();
  let loads = 0;
  page.on("load", () => loads++);
  await page.addInitScript(loseContextAtStart, { restoreAfterMs: null });
  await page.goto(previewUrl);
  await expect(page.locator("#loading")).toHaveAttribute("data-state", "error", {
    timeout: 45_000,
  });
  expect(loads).toBe(2);
  const detail = page.locator("#loading-error-detail");
  await expect(detail).toContainText("コンテキストが失われたまま戻らない");
  await expect(detail).toContainText("Chrome/");
});
