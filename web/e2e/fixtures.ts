// e2e のテストが共有する土台。テストは `game.open(コマンドの列)` で、それぞれ自分の街から始める。

import { fileURLToPath } from "node:url";
import { test as base, expect, type Locator, type Page } from "@playwright/test";
import { preview } from "vite";
import { zoomInTo } from "../scripts/ui.ts";
import { buildCity, type Command } from "./city.ts";

export { expect };

/** 開いているページの街。マスの座標での操作と、画面が `data-*` に出す値の読み取りをまとめる。 */
export class Game {
  readonly map: Locator;
  readonly page: Page;
  private readonly url: string;

  constructor(page: Page, url: string) {
    this.page = page;
    this.url = url;
    this.map = page.locator("#map");
  }

  /** コマンドの列から作った街を、時間を止め、指した倍率まで寄った状態で開く。 */
  async open(commands: Command[], zoom: number): Promise<void> {
    const { page } = this;
    const save = buildCity(commands);
    // 一度開いて保存先を作らせてから書く
    await page.goto(this.url);
    await expect(page.locator("#status")).toHaveAttribute("data-state", "running");
    await page.evaluate(
      ({ meta, commands }) =>
        new Promise<void>((resolve, reject) => {
          const open = indexedDB.open("chizu");
          open.onerror = () => reject(open.error);
          open.onsuccess = () => {
            const tx = open.result.transaction("saves", "readwrite");
            tx.objectStore("saves").put({
              slot: "manual-1",
              savedAt: Date.now(),
              meta,
              commands: new Uint8Array(commands).buffer,
            });
            tx.oncomplete = () => resolve();
            tx.onerror = () => reject(tx.error);
          };
        }),
      save,
    );
    await page.reload();
    await page.locator('#save-start button[data-load="manual-1"]').click();
    await expect(page.locator("#save-open")).toHaveAttribute(
      "data-loaded-hash",
      save.meta.stateHash,
    );
    await this.pause();
    await zoomInTo(page, zoom);
  }

  async pause(): Promise<void> {
    await this.page.locator("#pause").click();
    await expect(this.page.locator("#hud")).toHaveAttribute("data-paused", "true");
  }

  async resume(): Promise<void> {
    await this.page.locator("#pause").click();
    await expect(this.page.locator("#hud")).toHaveAttribute("data-paused", "false");
  }

  /** 画面の真ん中を動かさず、倍率が target のいちばん近くになるまで拡大か縮小のボタンを押す。1 回で 1.5 倍変わる。 */
  async zoomTo(target: number): Promise<void> {
    const zoom = async () => Number(await this.map.getAttribute("data-zoom"));
    for (let i = 0; i < 20; i++) {
      const now = await zoom();
      if (Math.abs(Math.log(target / now)) <= Math.log(1.5) / 2) {
        return;
      }
      await this.page.locator(now > target ? "#zoom-out" : "#zoom-in").click();
      await expect.poll(zoom).not.toBe(now);
    }
  }

  /** マスの座標（小数でもよい）の、画面での位置。整数はマスの左上の角である。 */
  async screenOf(x: number, y: number): Promise<{ x: number; y: number; zoom: number }> {
    const d = await this.map.evaluate((el) => ({ ...(el as HTMLElement).dataset }));
    const size = this.page.viewportSize() ?? { width: 1280, height: 720 };
    const zoom = Number(d.zoom);
    return {
      x: size.width / 2 + (x - Number(d.cameraX)) * zoom,
      y: size.height / 2 + (y - Number(d.cameraY)) * zoom,
      zoom,
    };
  }

  async clickTile(x: number, y: number): Promise<void> {
    const p = await this.screenOf(x + 0.5, y + 0.5);
    await this.page.mouse.click(p.x, p.y);
  }

  async hoverTile(x: number, y: number): Promise<void> {
    const p = await this.screenOf(x + 0.5, y + 0.5);
    await this.page.mouse.move(p.x, p.y, { steps: 3 });
  }

  /** 点を中心にした正方形（1 辺は半径 r の 2 倍、CSS ピクセル）のうち、色 rgb に近い画素の数と、同じ瞬間の data-* を返す。 */
  countPixels(center: { x: number; y: number }, r: number, rgb: [number, number, number]) {
    return this.map.evaluate(
      (el, q) => {
        const canvas = el as HTMLCanvasElement;
        const gl = canvas.getContext("webgl2");
        const dpr = window.devicePixelRatio;
        const w = Math.ceil(q.r * 2 * dpr);
        const x = Math.floor((q.x - q.r) * dpr);
        const y = canvas.height - Math.floor((q.y + q.r) * dpr) - 1;
        const out = new Uint8Array(w * w * 4);
        gl?.readPixels(x, y, w, w, gl.RGBA, gl.UNSIGNED_BYTE, out);
        let n = 0;
        for (let i = 0; i < out.length; i += 4) {
          if (q.rgb.every((v, k) => Math.abs((out[i + k] ?? 0) - v) <= 24)) {
            n++;
          }
        }
        return { count: n, data: { ...canvas.dataset } };
      },
      { ...center, r, rgb },
    );
  }
}

export const test = base.extend<{ game: Game }, { previewUrl: string }>({
  previewUrl: [
    // biome-ignore lint/correctness/noEmptyPattern: Playwright は、使う fixture を分割代入の形から読む
    async ({}, use) => {
      const server = await preview({
        root: fileURLToPath(new URL("..", import.meta.url)),
        logLevel: "warn",
        preview: { host: "127.0.0.1", port: 0 },
      });
      const url = server.resolvedUrls?.local[0];
      if (url === undefined) {
        throw new Error("preview の URL が分からない");
      }
      await use(url);
      await server.close();
    },
    { scope: "worker" },
  ],
  game: async ({ page, previewUrl }, use) => {
    if (process.env.CHIZU_E2E_THROTTLE !== undefined) {
      await page.addInitScript(() => {
        const raf = window.requestAnimationFrame.bind(window);
        let last = 0;
        window.requestAnimationFrame = (cb) => {
          const wait = (): number =>
            raf((t) => {
              if (t - last < 95) {
                wait();
                return;
              }
              setTimeout(() => {
                last = t;
              }, 0);
              cb(t);
            });
          return wait();
        };
      });
    }
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(error.message));
    await use(new Game(page, previewUrl));
    expect(errors, "ページで例外が起きていない").toEqual([]);
  },
});
