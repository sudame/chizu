// ビルドしたページを vite preview で配信し、ヘッドレスの Chrome で、交通の主題図の値と線の作り直しが間引かれているかを確かめる。
// 車の混み具合が変わり続ける街でないと、作り直しが起きず何も確かめられない。そこで、住民の多い街の記録
// （fixtures/busy-town.rec。chizu-wasm の tests/fixtures/town.rec の、はじめの 26 件）を、車の多い朝までの
// 保存データとして IndexedDB に書いて読み込む。
// Chrome は mise の tools で入れた chrome-headless-shell を PATH から探す。

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "@playwright/test";
import { preview } from "vite";
import { chizuCli } from "./cli.ts";
import { chooseLayer, findOnPath, pickSpeed } from "./ui.ts";

const TIMEOUT_MS = 60_000;
// chizu-core の clock.rs の値
const TICKS_PER_DAY = 7_200;
const GAME_SECONDS_PER_TICK = 12;
const SEED = "0";
// 5 日目の 6 時。ここから 2 時間ほどは、混み具合の変わる区間が多い
const TICK = 4 * TICKS_PER_DAY + TICKS_PER_DAY / 4;
const SPEED = 48;
const WINDOW_MS = 4_000;
// Worker は交通の値を LAYER_CHECK_MS（500 ミリ秒）に 1 回より多くは送らない。間引かなければ、10 tick ごと
// （48 倍なら毎秒 24 回）に送る。届く時刻のずれを見込んで、間引いたときの倍まで許す
const MAX_VALUES_PER_SECOND = 4;

const repo = fileURLToPath(new URL("../..", import.meta.url));
const recPath = join(repo, "web/scripts/fixtures/busy-town.rec");
const rec = readFileSync(recPath);
// 状態ハッシュが食い違う保存データは止まったまま開くので、正しい値を添える
const stateHash = chizuCli([recPath, SEED, String(TICK)]).trim();

const failures: string[] = [];
function check(ok: boolean, label: string): void {
  console.log(`${ok ? "ok" : "NG"}: ${label}`);
  if (!ok) {
    failures.push(label);
  }
}

const server = await preview({
  root: fileURLToPath(new URL("..", import.meta.url)),
  logLevel: "warn",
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
  const running = () =>
    page
      .locator("#status")
      .and(page.locator(":is([data-state=running], [data-state=error])"))
      .waitFor({ timeout: TIMEOUT_MS });

  // 一度開いて保存先を作らせてから、記録を保存 1 に書く
  await page.goto(url);
  await running();
  await page.evaluate(
    ({ meta, bytes }) =>
      new Promise<void>((resolve, reject) => {
        const open = indexedDB.open("chizu");
        open.onsuccess = () => {
          const tx = open.result.transaction("saves", "readwrite");
          const commands = new Uint8Array(bytes).buffer;
          tx.objectStore("saves").put({ slot: "manual-1", savedAt: Date.now(), meta, commands });
          tx.oncomplete = () => resolve();
          tx.onerror = () => reject(tx.error);
        };
        open.onerror = () => reject(open.error);
      }),
    {
      meta: {
        // 記録の先頭は b"CHIZUREC"、版 u32、件数 u64 である（crates/chizu-core/src/record.rs）
        formatVersion: rec.readUInt32LE(8),
        seed: SEED,
        tick: TICK,
        commandCount: Number(rec.readBigUInt64LE(12)),
        day: Math.floor(TICK / TICKS_PER_DAY),
        secondOfDay: (TICK % TICKS_PER_DAY) * GAME_SECONDS_PER_TICK,
        money: "0",
        stateHash,
      },
      bytes: [...rec],
    },
  );
  await page.reload();
  const start = page.locator("#save-start");
  await start.and(page.locator("[open]")).waitFor({ timeout: TIMEOUT_MS });
  await start.locator('button[data-load="manual-1"]').click();
  await page.waitForFunction(
    () => document.querySelector<HTMLElement>("#save-open")?.dataset.loadedHash !== undefined,
    undefined,
    { timeout: TIMEOUT_MS },
  );

  const count = (key: "trafficBuilds" | "trafficValues") =>
    page.locator("#map").evaluate((el, k) => Number((el as HTMLElement).dataset[k] ?? "0"), key);
  await chooseLayer(page, "traffic");
  await page.waitForFunction(
    () => Number(document.querySelector<HTMLElement>("#map")?.dataset.trafficBuilds ?? "0") > 0,
    undefined,
    { timeout: TIMEOUT_MS },
  );
  const buildsBefore = await count("trafficBuilds");
  await pickSpeed(page, SPEED);
  await page
    .locator("#hud")
    .and(page.locator(`[data-paused=false][data-speed="${SPEED}"]`))
    .waitFor({ timeout: TIMEOUT_MS });
  const valuesBefore = await count("trafficValues");
  const startedAt = await page.evaluate(() => performance.now());
  await page.waitForTimeout(WINDOW_MS);
  const received = (await count("trafficValues")) - valuesBefore;
  const elapsed = (await page.evaluate(() => performance.now())) - startedAt;
  const perSecond = (received * 1000) / elapsed;
  check(
    received > 1 && perSecond <= MAX_VALUES_PER_SECOND,
    `48 倍で進めても、交通の値は間引いて届く（${received} 回、${perSecond.toFixed(1)} 回/秒）`,
  );
  // 届いた値が前と違えば線を作り直す。混み具合が変わり続けているあいだに 2 回は起きる
  const rebuilt = await page
    .waitForFunction(
      (n) => Number(document.querySelector<HTMLElement>("#map")?.dataset.trafficBuilds ?? "0") >= n,
      buildsBefore + 2,
      { timeout: TIMEOUT_MS },
    )
    .then(
      () => true,
      () => false,
    );
  check(rebuilt, "混み具合が変わると、交通の線を作り直す");
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`test-traffic は ${failures.length} 件失敗した`);
  process.exit(1);
}
