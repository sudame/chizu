// e2e のテストが共有する土台。テストは `game.open(コマンドの列)` で、それぞれ自分の街から始める。

import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { test as base, expect, type Locator, type Page } from "@playwright/test";
import { preview } from "vite";
import { chooseLayer, drawSlowly, pickTool, zoomInTo } from "../scripts/ui.ts";
import { buildCity, type CitySave, type Command } from "./city.ts";
import { colorDistance, type Rgba } from "./colors.ts";

export { expect };

/** 開いているページの街。マスの座標での操作と、画面が `data-*` に出す値の読み取りをまとめる。 */
export class Game {
  readonly map: Locator;
  readonly page: Page;
  /** 保存と読み込みの結果を `data-*` に出すボタン。 */
  readonly saveOpen: Locator;
  private readonly url: string;

  constructor(page: Page, url: string) {
    this.page = page;
    this.url = url;
    this.map = page.locator("#map");
    this.saveOpen = page.locator("#save-open");
  }

  /** 新しい街を開く。時間は動いている。 */
  async start(): Promise<void> {
    await this.page.goto(this.url);
    await expect(this.page.locator("#status")).toHaveAttribute("data-state", "running");
    await expect(this.page.locator("#hud")).toHaveAttribute("data-tick", /./);
    // 覆われているあいだは、座標で押す操作が地図に届かない
    await expect(this.page.locator("#loading")).toHaveCount(0);
  }

  /** コマンドの列から作って ticks だけ進めた街を、時間を止め、指した倍率まで寄った状態で開く。 */
  async open(commands: Command[], zoom: number, ticks = 1): Promise<void> {
    await this.load(buildCity(commands, ticks));
    await this.pause();
    await zoomInTo(this.page, zoom);
  }

  /** 保存データを保存 1 に書き、続きから開く。時間は動いている。記録が長いときは、再生を待つ timeout を延ばす。 */
  async load(save: CitySave, timeout = 30_000): Promise<void> {
    // 一度開いて保存先を作らせてから書く
    await this.start();
    await this.putSave("manual-1", save);
    await this.openSlot("manual-1");
    await expect(this.saveOpen).toHaveAttribute("data-loaded-hash", save.meta.stateHash, {
      timeout,
    });
    // 覆われているあいだは、キーも受け付けない
    await expect(this.page.locator("#loading")).toHaveCount(0);
  }

  /**
   * 保存の枠に、街の状態のない保存データを書く。view は開いたときに見せる所で、始まりのチャンクの真ん中にする。
   * null なら、見ていた所を覚えていない保存データになる。
   */
  async putSave(
    slot: string,
    save: CitySave,
    view: { x: number; y: number; zoom: number } | null = { x: 32, y: 32, zoom: 4 },
  ): Promise<void> {
    await this.page.evaluate(
      ({ slot, meta, commands, view }) =>
        new Promise<void>((resolve, reject) => {
          const open = indexedDB.open("chizu");
          open.onerror = () => reject(open.error);
          open.onsuccess = () => {
            const tx = open.result.transaction("saves", "readwrite");
            tx.objectStore("saves").put({
              slot,
              savedAt: Date.now(),
              meta,
              commands: new Uint8Array(commands).buffer,
              ...(view === null ? {} : { view }),
            });
            tx.oncomplete = () => resolve();
            tx.onerror = () => reject(tx.error);
          };
        }),
      { slot, view, ...save },
    );
  }

  /** ページを読み直し、始めの画面で枠を選ぶ。街が開くのは待たない。 */
  async openSlot(slot: string): Promise<void> {
    await this.page.reload();
    await this.page.locator(`#save-start button[data-load="${slot}"]`).click();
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

  /** マスの長方形を、左上から右下へ引きずる。 */
  async dragTiles(from: [number, number], to: [number, number]): Promise<void> {
    await this.hoverTile(...from);
    await this.page.mouse.down();
    await this.hoverTile(...to);
    await this.page.mouse.up();
  }

  /** 「見る」の道具で地図を引きずり、カメラをマスの座標 (x, y) へ動かす。 */
  async panTo(x: number, y: number): Promise<void> {
    await pickTool(this.page, "none");
    const size = this.page.viewportSize() ?? { width: 1280, height: 720 };
    const center = { x: size.width / 2, y: size.height / 2 };
    const limit = { x: center.x - 20, y: center.y - 20 };
    for (let i = 0; i < 40; i++) {
      const target = await this.screenOf(x, y);
      const dx = Math.max(-limit.x, Math.min(limit.x, center.x - target.x));
      const dy = Math.max(-limit.y, Math.min(limit.y, center.y - target.y));
      // これより短い動きは、引きずりではなく押したとみなされ、地図が動かない（main.ts の CLICK_SLOP_PX）
      if (Math.hypot(dx, dy) <= 4) {
        return;
      }
      const from = await this.camera();
      await this.page.mouse.move(center.x, center.y);
      await this.page.mouse.down();
      await this.page.mouse.move(center.x + dx, center.y + dy, { steps: 4 });
      await this.page.mouse.up();
      // 引きずる途中の枠を着いたとみなすと、次の動きの量を誤るので、着くはずの位置まで待つ
      await expect
        .poll(async () => {
          const to = await this.camera();
          return Math.hypot((to.x - from.x) * from.zoom + dx, (to.y - from.y) * from.zoom + dy);
        })
        .toBeLessThan(0.5);
    }
    throw new Error(`カメラを (${x}, ${y}) へ動かせない`);
  }

  async camera(): Promise<{ x: number; y: number; zoom: number }> {
    const d = await this.map.evaluate((el) => ({ ...(el as HTMLElement).dataset }));
    return { x: Number(d.cameraX), y: Number(d.cameraY), zoom: Number(d.zoom) };
  }

  /** 見えているチャンクがすべて届いて描かれるまで待ち、その枚数を返す。 */
  async waitAllDrawn(): Promise<number> {
    const chunks = () =>
      this.map.evaluate((el) => {
        const { drawnChunks, visibleChunks } = (el as HTMLElement).dataset;
        return drawnChunks === visibleChunks ? Number(drawnChunks ?? 0) : 0;
      });
    await expect.poll(chunks).toBeGreaterThan(0);
    return chunks();
  }

  /** 地図の色を、主題図を重ねずに見られるようにする。 */
  async hideTheme(): Promise<void> {
    await chooseLayer(this.page, "none");
    await this.page.keyboard.press("Escape");
  }

  /** act で送ったコマンドの結果が画面に出るのを待って返す。 */
  async outcomeOf(
    act: () => Promise<void>,
  ): Promise<{ command: string | null; outcome: string | null; text: string }> {
    const message = this.page.locator("#tool-message");
    const count = async () => Number((await message.getAttribute("data-count")) ?? 0);
    const before = await count();
    await act();
    await expect.poll(count).toBeGreaterThan(before);
    return {
      command: await message.getAttribute("data-command"),
      outcome: await message.getAttribute("data-outcome"),
      text: (await message.textContent()) ?? "",
    };
  }

  async tick(): Promise<number> {
    return Number(await this.page.locator("#hud").getAttribute("data-tick"));
  }

  async money(): Promise<number> {
    return Number(await this.page.locator("#hud").getAttribute("data-money"));
  }

  /** マスの座標（小数でもよい）の点の色を、同じ 1 枠からまとめて読む。 */
  async colorsAt(points: [number, number][]): Promise<Rgba[]> {
    return this.map.evaluate((el, at) => {
      const canvas = el as HTMLCanvasElement;
      const gl = canvas.getContext("webgl2");
      const dpr = window.devicePixelRatio;
      const { width, height } = canvas.getBoundingClientRect();
      const { cameraX, cameraY, zoom } = canvas.dataset;
      return at.map(([wx, wy]): [number, number, number, number] => {
        const x = width / 2 + (wx - Number(cameraX)) * Number(zoom);
        const y = height / 2 + (wy - Number(cameraY)) * Number(zoom);
        const out = new Uint8Array(4);
        gl?.readPixels(
          Math.floor(x * dpr),
          canvas.height - 1 - Math.floor(y * dpr),
          1,
          1,
          gl.RGBA,
          gl.UNSIGNED_BYTE,
          out,
        );
        return [out[0] ?? 0, out[1] ?? 0, out[2] ?? 0, out[3] ?? 0];
      });
    }, points);
  }

  async colorAt(x: number, y: number): Promise<Rgba> {
    const [color = [0, 0, 0, 0]] = await this.colorsAt([[x, y]]);
    return color as Rgba;
  }

  /** マスの座標の点が、色の表の値（`#rrggbb`）に近い色になるまで待つ。 */
  async expectColor(x: number, y: number, hex: string, tolerance: number): Promise<void> {
    await expect
      .poll(async () => colorDistance(await this.colorAt(x, y), hex), {
        message: `(${x}, ${y}) が ${hex} で描かれる（値は色の差の最大）`,
      })
      .toBeLessThanOrEqual(tolerance);
  }

  /** いちばん初めに建った建物の、左上のマス。 */
  async firstBuilding(): Promise<{ x: number; y: number }> {
    await expect(this.map).toHaveAttribute("data-first-building", /^-?\d+,-?\d+,/);
    const [x = 0, y = 0] = ((await this.map.getAttribute("data-first-building")) ?? "")
      .split(",")
      .map(Number);
    return { x, y };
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

export const test = base.extend<
  { game: Game; everyFrame: boolean },
  { previewUrl: string; feedbackDir: string }
>({
  feedbackDir: [
    // biome-ignore lint/correctness/noEmptyPattern: Playwright は、使う fixture を分割代入の形から読む
    async ({}, use) => {
      const dir = mkdtempSync(join(tmpdir(), "chizu-feedback-"));
      await use(dir);
      rmSync(dir, { recursive: true, force: true });
    },
    { scope: "worker" },
  ],
  previewUrl: [
    async ({ feedbackDir }, use) => {
      // preview はこの値を読んでから立ち上がる
      process.env.CHIZU_FEEDBACK_DIR = feedbackDir;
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
  // 続きの枠を見比べるテストは、test.use({ everyFrame: true }) で描画を間引かない
  everyFrame: [false, { option: true }],
  game: async ({ page, previewUrl, everyFrame }, use) => {
    // 描画の重さを測るときは、間引くと値が変わる
    if (process.env.CHIZU_DRAW_COST === undefined && !everyFrame) {
      await drawSlowly(page);
    }
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(error.message));
    await use(new Game(page, previewUrl));
    expect(errors, "ページで例外が起きていない").toEqual([]);
  },
});

/** ページが 2 枠描くまで待つ。1 枠目の前に並べ直しと ResizeObserver の知らせが済み、2 枠目でそれが描かれる。 */
export function afterFrames(page: Page): Promise<void> {
  return page.evaluate(
    () =>
      new Promise<void>((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
      ),
  );
}
