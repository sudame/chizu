// ビルドしたページをヘッドレスの Chrome で開き、段ごとに 1 フレームの描画の時間を測る（docs/map-style.md の「描画の重さの目安」）。
// 比べたいビルドの dist を引数に並べると、ビルドを交互に測る。マシンの負荷が途中で変わっても、どのビルドにも同じように効く。
//
//   node scripts/bench-draw.ts [--rounds 4] [--frames 40] [名前=dist のパス ...]
//
// 引数がなければ web/dist だけを測る。街は chizu-core の tests/gridlock/city.rec（人口 5,000 人ほど）の朝で、
// どのビルドも記録を再生して作り、止めてから測る。
//
// 測るのはページの描画のコールバック 1 回と、描き終わるまでの時間である。GPU の待ちを含めるため、コールバックのあとに
// 1 画素を読み戻す。ページの requestAnimationFrame を差し替え、測るとき以外は描かせないので、ほかのページの負荷は混ざらない。

import { readFileSync } from "node:fs";
import { loadavg } from "node:os";
import { basename, dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { chromium, type Page } from "@playwright/test";
import { type PreviewServer, preview } from "vite";
import { findOnPath } from "./ui.ts";

const TIMEOUT_MS = 300_000;
const VIEWPORT = { width: 1280, height: 720 };
const REC = fileURLToPath(
  new URL("../../crates/chizu-core/tests/gridlock/city.rec", import.meta.url),
);
const TICKS_PER_DAY = 7_200;
// 73 日目の 7 時 40 分。記録の最後のコマンドより後で、通勤の車と人が多い
const DAY = 72;
const TICK_OF_DAY = 2_300;
// 住宅地の交差点の近く。どの倍率でも、建物、道路、交差点が画面に入る
const CENTER = { x: 72, y: 66 };
// 引き、標準、寄り、寄りの溶け込みの終わり、細部の溶け込みの始まり、細部の上限
const ZOOMS = [3, 8, 16, 24, 33, 128];

type Bench = {
  /** 差し替えた requestAnimationFrame を、測るとき以外は止める。 */
  hold: boolean;
  /** 止めているあいだに頼まれたコールバック。 */
  held: FrameRequestCallback[];
  /** 頂点の数を数えるあいだだけ使う。 */
  vertices: number;
};
declare global {
  interface Window {
    __bench: Bench;
  }
}

/** ページのコードより先に動かす。描画のコールバックを横取りし、頂点の数を数えられるようにする。 */
function install(): void {
  const native = window.requestAnimationFrame.bind(window);
  const bench: Bench = { hold: false, held: [], vertices: 0 };
  window.__bench = bench;
  window.requestAnimationFrame = (callback) =>
    native((now) => {
      if (bench.hold) {
        bench.held.push(callback);
      } else {
        callback(now);
      }
    });
  const proto = WebGL2RenderingContext.prototype;
  const drawArrays = proto.drawArrays;
  proto.drawArrays = function (mode, first, count) {
    bench.vertices += count;
    drawArrays.call(this, mode, first, count);
  };
}

async function openCity(url: string, page: Page): Promise<void> {
  const rec = readFileSync(REC);
  await page.addInitScript(install);
  await page.goto(url);
  await page
    .locator("#status[data-state=running]")
    .waitFor({ state: "attached", timeout: TIMEOUT_MS });
  await page.evaluate(
    ({ meta, bytes }) =>
      new Promise<void>((done, reject) => {
        const open = indexedDB.open("chizu");
        open.onerror = () => reject(open.error);
        open.onsuccess = () => {
          const tx = open.result.transaction("saves", "readwrite");
          const commands = new Uint8Array(bytes).buffer;
          tx.objectStore("saves").put({ slot: "manual-1", savedAt: Date.now(), meta, commands });
          tx.oncomplete = () => done();
          tx.onerror = () => reject(tx.error);
        };
      }),
    {
      // 記録の先頭は b"CHIZUREC"、版 u32、件数 u64 である（crates/chizu-core/src/record.rs）。
      // 状態ハッシュはビルドごとに違うので合わせない。食い違っても、再生した街はそのまま開く
      meta: {
        formatVersion: rec.readUInt32LE(8),
        seed: "0",
        tick: DAY * TICKS_PER_DAY + TICK_OF_DAY,
        commandCount: Number(rec.readBigUInt64LE(12)),
        day: DAY,
        secondOfDay: (TICK_OF_DAY * 86_400) / TICKS_PER_DAY,
        money: "0",
        stateHash: "0000000000000000",
      },
      bytes: [...rec],
    },
  );
  await page.reload();
  await page.locator('#save-start[open] button[data-load="manual-1"]').click();
  await page.waitForFunction(
    () => document.querySelector<HTMLElement>("#save-open")?.dataset.loadedHash !== undefined,
    undefined,
    { timeout: TIMEOUT_MS, polling: 500 },
  );
  await page.locator("#pause").click();
  await page.locator("#hud[data-paused=true]").waitFor({ timeout: TIMEOUT_MS });
}

const cameraOf = (page: Page) =>
  page.locator("#map").evaluate((el) => {
    const { cameraX, cameraY, zoom } = (el as HTMLElement).dataset;
    return { x: Number(cameraX), y: Number(cameraY), zoom: Number(zoom) };
  });

/** 画面の真ん中を動かさずに、倍率を target にする。ビルドの上限を超えるときは上限になる。 */
async function zoomTo(page: Page, target: number): Promise<void> {
  // ホイール 1 ピクセルの倍率は、ビルドの値を知らなくて済むよう、少し回して測る
  for (let i = 0, rate = 0.001; i < 8; i++) {
    const before = (await cameraOf(page)).zoom;
    const want = Math.log(target / before);
    if (Math.abs(want) < 1e-6) {
      return;
    }
    await page.locator("#map").evaluate((el, deltaY) => {
      const r = el.getBoundingClientRect();
      const at = { clientX: r.left + r.width / 2, clientY: r.top + r.height / 2 };
      el.dispatchEvent(new WheelEvent("wheel", { ...at, deltaY, cancelable: true }));
    }, -want / rate);
    await page.waitForTimeout(100);
    const moved = Math.log((await cameraOf(page)).zoom / before);
    if (moved === 0) {
      return;
    }
    rate *= moved / want;
  }
}

/** 中のボタンで引きずって、画面の真ん中を CENTER に合わせる。 */
async function moveToCenter(page: Page): Promise<void> {
  const [cx, cy] = [VIEWPORT.width / 2, VIEWPORT.height / 2];
  for (let i = 0; i < 10; i++) {
    const c = await cameraOf(page);
    const dx = Math.round((c.x - CENTER.x) * c.zoom);
    const dy = Math.round((c.y - CENTER.y) * c.zoom);
    if (dx === 0 && dy === 0) {
      return;
    }
    const clamp = (v: number, limit: number) => Math.max(-limit, Math.min(limit, v));
    await page.mouse.move(cx, cy);
    await page.mouse.down({ button: "middle" });
    await page.mouse.move(cx + clamp(dx, cx - 40), cy + clamp(dy, cy - 80), { steps: 3 });
    await page.mouse.up({ button: "middle" });
    await page.waitForTimeout(100);
  }
}

type Sample = { times: number[]; vertices: number };

/** 描画のコールバックを frames 回続けて呼び、1 回ずつの時間（ミリ秒）と、1 フレームの頂点の数を返す。 */
function measure(page: Page, frames: number): Promise<Sample> {
  return page.evaluate((count) => {
    const bench = window.__bench;
    const frame = bench.held[0];
    const gl = document.querySelector<HTMLCanvasElement>("#map")?.getContext("webgl2");
    if (!gl || frame === undefined) {
      throw new Error("地図の WebGL2 か描画のコールバックがない");
    }
    const pixel = new Uint8Array(4);
    // コールバックは次の描画を頼むが、ここでは続けて呼ぶので、頼まれた分は捨てる
    const request = window.requestAnimationFrame;
    window.requestAnimationFrame = () => 0;
    const run = () => {
      const start = performance.now();
      frame(start);
      gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
      return performance.now() - start;
    };
    try {
      // 頂点の作り直しとシェーダーの用意が混ざらないよう、初めの数回は捨てる
      for (let i = 0; i < 5; i++) {
        run();
      }
      bench.vertices = 0;
      run();
      const vertices = bench.vertices;
      return { times: Array.from({ length: count }, run), vertices };
    } finally {
      window.requestAnimationFrame = request;
    }
  }, frames);
}

/** ページの描画を止めるか、また動かす。止めるときは、描画のコールバックが手元に来るまで待つ。 */
async function setHold(page: Page, hold: boolean): Promise<void> {
  await page.evaluate((h) => {
    const bench = window.__bench;
    bench.hold = h;
    if (!h) {
      for (const callback of bench.held.splice(0)) {
        window.requestAnimationFrame(callback);
      }
    }
  }, hold);
  if (hold) {
    await page.waitForFunction(() => window.__bench.held.length > 0, undefined, { polling: 50 });
  }
}

const median = (values: number[]) => {
  const s = [...values].sort((a, b) => a - b);
  const mid = s.length >> 1;
  return s.length % 2 === 1 ? (s[mid] ?? 0) : ((s[mid - 1] ?? 0) + (s[mid] ?? 0)) / 2;
};

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    rounds: { type: "string", default: "4" },
    frames: { type: "string", default: "40" },
    shots: { type: "string" },
  },
});
const rounds = Number(values.rounds);
const frames = Number(values.frames);
const targets = (
  positionals.length > 0
    ? positionals
    : [`dist=${fileURLToPath(new URL("../dist", import.meta.url))}`]
).map((arg) => {
  const at = arg.indexOf("=");
  const path = resolve(arg.slice(at + 1));
  return { name: at < 0 ? arg : arg.slice(0, at), path };
});

const browser = await chromium.launch({ executablePath: findOnPath("chrome-headless-shell") });
const servers: PreviewServer[] = [];
try {
  // 街の再生は長いので、ビルドごとに同時に進める。測るのは、すべての再生が終わってからである
  const pages = await Promise.all(
    targets.map(async ({ name, path }) => {
      const server = await preview({
        configFile: false,
        root: dirname(path),
        build: { outDir: basename(path) },
        logLevel: "warn",
        preview: {
          host: "127.0.0.1",
          port: 0,
          headers: {
            "Cross-Origin-Opener-Policy": "same-origin",
            "Cross-Origin-Embedder-Policy": "require-corp",
          },
        },
      });
      servers.push(server);
      const url = server.resolvedUrls?.local[0];
      if (url === undefined) {
        throw new Error("preview の URL が分からない");
      }
      const context = await browser.newContext({ viewport: VIEWPORT });
      const page = await context.newPage();
      page.on("pageerror", (error) => console.error(`[${name}] ${error.message}`));
      await openCity(url, page);
      await zoomTo(page, 8);
      await moveToCenter(page);
      await setHold(page, true);
      return { name, page };
    }),
  );
  console.log(`負荷（load average） ${loadavg()[0]?.toFixed(1)}`);
  console.log(`| 倍率 | ${pages.map((p) => `${p.name}（ms） | 頂点`).join(" | ")} |`);
  console.log(`|---|${pages.map(() => "---|---|").join("")}`);
  for (const zoom of ZOOMS) {
    const medians = pages.map(() => [] as number[]);
    const vertices: number[] = [];
    for (const { name, page } of pages) {
      // 倍率を変えると、チャンクと移動体が Worker から届くので、描かせて待つ
      await setHold(page, false);
      await zoomTo(page, zoom);
      await page.waitForTimeout(700);
      if (values.shots !== undefined) {
        await page.screenshot({ path: resolve(values.shots, `${name}-z${zoom}.png`) });
      }
      await setHold(page, true);
    }
    for (let r = 0; r < rounds; r++) {
      // 先に測るほうが有利にならないよう、回ごとに順番を逆にする
      const order = pages.map((_, i) => (r % 2 === 0 ? i : pages.length - 1 - i));
      for (const i of order) {
        const target = pages[i];
        if (target !== undefined) {
          const sample = await measure(target.page, frames);
          medians[i]?.push(median(sample.times));
          vertices[i] = sample.vertices;
        }
      }
    }
    const cells = medians.map((m, i) => {
      const spread = `${Math.min(...m).toFixed(2)}〜${Math.max(...m).toFixed(2)}`;
      return `${median(m).toFixed(2)}（${spread}） | ${vertices[i]}`;
    });
    console.log(`| ${zoom} | ${cells.join(" | ")} |`);
  }
} finally {
  await browser.close();
  await Promise.all(servers.map((s) => s.close()));
}
