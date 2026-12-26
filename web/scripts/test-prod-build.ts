// 公開する本番のビルドを一時ディレクトリに作り、開発用の UI が入っていないことを確かめる。
// test:wasm のほかの確かめは、開発用の UI を残した e2e のモードのビルドを使うので、本番の形はここで見る。
// ファイルの中身で、フィードバックと歩く人を出す道具のコードと部品が落ち、noindex と開発中の断りがあるかを見る。
// そのうえで vite preview で配り、ヘッドレスの Chrome で開いて、断りが見え、開発用の部品がないことを見る。
// WASM は build:web-test の前に build:wasm-test が web/wasm に作ったものを使う。

import { accessSync, constants, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";
import { build, preview } from "vite";

const TIMEOUT_MS = 30_000;
const NOTICE = "開発中のため、保存したデータは予告なく消えることがある";

function findOnPath(name: string): string {
  for (const dir of (process.env.PATH ?? "").split(":")) {
    const candidate = join(dir, name);
    try {
      accessSync(candidate, constants.X_OK);
      return candidate;
    } catch {}
  }
  throw new Error(`${name} が PATH にない。mise install で入れる`);
}

const failures: string[] = [];
function check(ok: boolean, label: string): void {
  console.log(`${ok ? "ok" : "NG"}: ${label}`);
  if (!ok) {
    failures.push(label);
  }
}

const root = fileURLToPath(new URL("..", import.meta.url));
const outDir = mkdtempSync(join(tmpdir(), "chizu-prod-"));
try {
  await build({
    root,
    mode: "production",
    logLevel: "warn",
    build: { outDir, emptyOutDir: true },
  });

  const html = readFileSync(join(outDir, "index.html"), "utf8");
  check(html.includes('<meta name="robots" content="noindex" />'), "index.html に noindex がある");
  check(html.includes(NOTICE), "index.html に開発中の断りがある");
  check(
    !/id="feedback-open"|id="feedback"|data-tool="dev-walks"|id="dev-tools"|dev-only|prod-only/.test(
      html,
    ),
    "index.html に開発用の部品と目印が残っていない",
  );

  const assets = join(outDir, "assets");
  const scripts = readdirSync(assets)
    .filter((f) => f.endsWith(".js"))
    .map((f) => readFileSync(join(assets, f), "utf8"))
    .join("\n");
  check(scripts.length > 0, "JavaScript のバンドルができている");
  for (const word of [
    "__feedback",
    "#feedback-open",
    "dev-spawn-walks",
    "歩く人を出す",
    "dev-info",
  ]) {
    check(!scripts.includes(word), `バンドルに開発用のコード（${word}）が残っていない`);
  }

  const server = await preview({
    root,
    logLevel: "warn",
    build: { outDir },
    preview: { host: "127.0.0.1", port: 0 },
  });
  const url = server.resolvedUrls?.local[0];
  if (url === undefined) {
    throw new Error("preview の URL が分からない");
  }
  const browser = await chromium.launch({ executablePath: findOnPath("chrome-headless-shell") });
  try {
    const page = await browser.newPage();
    page.on("pageerror", (error) => console.log(`[pageerror] ${error.message}`));
    await page.goto(url);
    await page.locator("#status[data-state=running]").waitFor({ timeout: TIMEOUT_MS });
    check(
      (await page.locator("#dev-notice").isVisible()) &&
        (await page.locator("#dev-notice").textContent()) === NOTICE,
      "本番のビルドでは、開発中の断りが見える",
    );
    check(
      (await page
        .locator('#feedback-open, #feedback, [data-tool="dev-walks"], #dev-tools')
        .count()) === 0,
      "本番のビルドには、フィードバックと歩く人を出す道具の部品がない",
    );
  } finally {
    await browser.close();
    await server.close();
  }
} finally {
  rmSync(outDir, { recursive: true, force: true });
}

if (failures.length > 0) {
  console.error(`本番のビルドの確かめは ${failures.length} 件失敗した`);
  process.exit(1);
}
