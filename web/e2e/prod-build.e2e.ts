// 公開する本番のビルドに、開発用の UI が入っていないことを確かめる。
// ほかのテストは開発用の UI を残した e2e のモードの web/dist を使うので、本番の形はここで一時ディレクトリに作って見る。

import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";
import { build, preview } from "vite";

const NOTICE = "開発中のため、保存したデータは予告なく消えることがある";
const root = fileURLToPath(new URL("..", import.meta.url));

// 2 つのテストが同じビルドを使うので、1 つのワーカーで順に回す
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

test("本番のビルドを開くと、街が動き、開発中の断りが見え、開発用の部品がない", async ({ page }) => {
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
    await expect(page.locator("#dev-notice")).toBeVisible();
    await expect(page.locator("#dev-notice")).toHaveText(NOTICE);
    await expect(
      page.locator('#feedback-open, #feedback, [data-tool="dev-walks"], #dev-tools'),
    ).toHaveCount(0);
    expect(errors, "ページで例外が起きていない").toEqual([]);
  } finally {
    await server.close();
  }
});
