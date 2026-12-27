// 公開する本番のビルドに、開発用の UI が入っていないことを確かめる。
// ほかのテストは開発用の UI を残した e2e のモードの web/dist を使うので、本番の形はここで一時ディレクトリに作って見る。

import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, type Page, test } from "@playwright/test";
import { build, preview } from "vite";
import { afterFrames } from "./fixtures.ts";

const NOTICE = "開発中のため、保存したデータは予告なく消えることがある";
const root = fileURLToPath(new URL("..", import.meta.url));

// どのテストも同じビルドを使うので、1 つのワーカーで順に回す
test.describe.configure({ mode: "default" });

let outDir: string;

test.beforeAll(async () => {
  outDir = mkdtempSync(join(tmpdir(), "chizu-prod-"));
  await build({
    root,
    mode: "production",
    logLevel: "warn",
    build: { outDir, emptyOutDir: true },
  });
});

test.afterAll(() => {
  rmSync(outDir, { recursive: true, force: true });
});

test("本番のビルドのファイルに、開発用の部品とコードが残っていない", () => {
  const html = readFileSync(join(outDir, "index.html"), "utf8");
  expect(html).toContain(NOTICE);
  expect(html).not.toMatch(
    /id="feedback-open"|id="feedback"|data-tool="dev-walks"|id="dev-tools"|dev-only|prod-only/,
  );

  const assets = join(outDir, "assets");
  const scripts = readdirSync(assets)
    .filter((file) => file.endsWith(".js"))
    .map((file) => readFileSync(join(assets, file), "utf8"))
    .join("\n");
  expect(scripts.length).toBeGreaterThan(0);
  const devWords = ["__feedback", "#feedback-open", "dev-spawn-walks", "歩く人を出す", "dev-info"];
  expect(devWords.filter((word) => scripts.includes(word))).toEqual([]);
});

/** 本番のビルドを配って開き、街が動きはじめてから act を回す。 */
async function openProd(page: Page, act: () => Promise<void>): Promise<void> {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const server = await preview({
    root,
    logLevel: "warn",
    build: { outDir },
    preview: { host: "127.0.0.1", port: 0 },
  });
  try {
    const url = server.resolvedUrls?.local[0];
    if (url === undefined) {
      throw new Error("preview の URL が分からない");
    }
    await page.goto(url);
    await expect(page.locator("#status")).toHaveAttribute("data-state", "running");
    await expect(page.locator("#hud")).toHaveAttribute("data-tick", /^[1-9]/);
    await act();
    expect(errors, "ページで例外が起きていない").toEqual([]);
  } finally {
    await server.close();
  }
}

test("本番のビルドを開くと、街が動き、開発中の断りが見え、開発用の部品がない", async ({ page }) => {
  await openProd(page, async () => {
    await expect(page.locator("#dev-notice")).toBeVisible();
    await expect(page.locator("#dev-notice")).toHaveText(NOTICE);
    // 文そのものは build:wasm が書き出すので、ここではリンクだけを見る
    await expect(page.locator("#licenses-link")).toBeVisible();
    await expect(page.locator("#licenses-link")).toHaveAttribute("href", "/licenses.txt");
    // 動いているあいだは、スレッドの本数のような作る人向けの文を出さない
    await expect(page.locator("#status")).toBeHidden();
    await expect(
      page.locator('#feedback-open, #feedback, [data-tool="dev-walks"], #dev-tools'),
    ).toHaveCount(0);
  });
});

test("開発中の断りとライセンスのリンクが、道具の 2 段目と地図のボタンに重ならない", async ({
  page,
}) => {
  await openProd(page, async () => {
    // 2 段目はそれぞれ幅が違うので、すべて開いて見る
    const menus = await page
      .locator("button[data-menu]")
      .evaluateAll((buttons) => buttons.map((b) => (b as HTMLElement).dataset.menu ?? ""));
    expect(menus).toContain("zone");
    // 動いている街は描画に手間がかかり、1 つの操作が何倍も遅くなる
    await page.locator("#pause").click();
    for (const menu of [null, ...menus]) {
      const button = page.locator(`button[data-menu="${menu}"]`);
      if (menu !== null) {
        await button.click();
      }
      for (const width of [1280, 1201, 1041, 1024, 901, 900, 390, 320]) {
        await page.setViewportSize({ width, height: 720 });
        if (menu !== null) {
          await expect(page.locator(`#menu-${menu}`)).toBeVisible();
        }
        await afterFrames(page);
        expect(await overlapped(page), `幅 ${width}、2 段目 ${menu ?? "なし"}`).toEqual([]);
      }
      if (menu !== null) {
        await button.click();
      }
    }
  });
});

test("GitHub の issue を書くページへのリンクが見え、知らせが多くても一覧がリンクと道具の帯に重ならない", async ({
  page,
}) => {
  await openProd(page, async () => {
    const link = page.getByRole("link", { name: "感想や不具合を GitHub で送る" });
    await expect(link).toHaveAttribute("href", "https://github.com/sudame/chizu/issues/new/choose");
    // 遊んでいる街を閉じないよう、別のタブで開く
    await expect(link).toHaveAttribute("target", "_blank");
    await page.locator("#pause").click();
    await page.locator("#notice-bell").click();
    await expect(page.locator("#notice-panel")).toBeVisible();
    // 一覧が高さの上限に届くまで、知らせを詰める
    await page.locator("#notice-list").evaluate((list) => {
      for (let i = 0; i < 40; i++) {
        list.append(Object.assign(document.createElement("li"), { textContent: `知らせ ${i}` }));
      }
    });
    for (const width of [1280, 901, 900, 390, 320]) {
      await page.setViewportSize({ width, height: 720 });
      await afterFrames(page);
      // trial は、ほかの部品に覆われていれば失敗する
      await link.click({ trial: true });
      for (const [a, b] of [
        ["#issue-open", "#hudbar"],
        ["#issue-open", "#share-open"],
        ["#share-open", "#notice-bell"],
        ["#share-open", "#hudbar"],
        ["#share-open", "#notice-panel"],
        ["#issue-open", "#notice-panel"],
        ["#notice-panel", "#toolbar"],
      ] as const) {
        expect(await apart(page, a, b), `幅 ${width}、${a} と ${b}`).toBe(true);
      }
    }
  });
});

/** 2 つの部品がどちらも見えていて、重なっていないか。 */
async function apart(page: Page, a: string, b: string): Promise<boolean> {
  const p = await page.locator(a).boundingBox();
  const q = await page.locator(b).boundingBox();
  return (
    p !== null &&
    q !== null &&
    (p.x + p.width <= q.x || q.x + q.width <= p.x || p.y + p.height <= q.y || q.y + q.height <= p.y)
  );
}

/** 開発中の断りに重なっている部品。隠れているものは数えない。 */
function overlapped(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const visibleBox = (selector: string) => {
      const el = document.querySelector(selector);
      const r = el?.getBoundingClientRect();
      return el === null ||
        r === undefined ||
        r.width === 0 ||
        getComputedStyle(el).visibility === "hidden"
        ? null
        : r;
    };
    const notes = [visibleBox("#dev-notice"), visibleBox("#licenses-link")];
    return ["#toolstack", "#map-controls", "#hudbar"].filter((selector) => {
      const box = visibleBox(selector);
      return notes.some(
        (note) =>
          note !== null &&
          box !== null &&
          note.left < box.right &&
          box.left < note.right &&
          note.top < box.bottom &&
          box.top < note.bottom,
      );
    });
  });
}
