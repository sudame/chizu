// test:wasm、test:save、test:commute が共有する、画面の部品を操作する小さな関数。
// 道具の 2 段目、レイヤーのパネル、詳細の欄は、押して開くまで見えないので、開いてから押す。

import { accessSync, constants } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";

const MENUS: Record<string, string> = {
  road: "road",
  upgrade: "road",
  zone: "zone",
  service: "service",
  rail: "rail",
  line: "rail",
  signal: "signal",
  crosswalk: "signal",
};

/** 2 段目の中にある道具の名前から、それを開く帯のボタンの名前を引く。帯に直接ある道具は null。 */
function menuOf(tool: string): string | null {
  return MENUS[tool.split("-")[0] ?? ""] ?? null;
}

/**
 * これから開くページの描画を、毎秒 10 回までに間引く。
 * GPU のないマシンでは、毎秒 60 回の描画だけで CPU を使い切り、画面の操作と Worker が何倍も遅くなる。
 * 続きの枠を見比べる確かめでは使わない。
 */
export async function drawSlowly(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const draw = window.requestAnimationFrame.bind(window);
    window.requestAnimationFrame = (callback) => window.setTimeout(() => draw(callback), 90);
    window.cancelAnimationFrame = (id) => window.clearTimeout(id);
  });
}

/** 道具を選ぶ。2 段目の中にあるものは、閉じていれば帯のボタンで開いてから押す。 */
export async function pickTool(page: Page, tool: string): Promise<void> {
  const button = page.locator(`button[data-tool="${tool}"]`);
  const menu = menuOf(tool);
  if (menu !== null && !(await button.isVisible())) {
    await page.locator(`button[data-menu="${menu}"]`).click();
  }
  await button.click();
}

/** 上の帯の「⋯」で開く詳細の欄を、閉じていれば開く。 */
export async function openHudDetails(page: Page): Promise<void> {
  if (!(await page.locator("#hud-details").isVisible())) {
    await page.locator("#hud-toggle").click();
  }
}

/** 帯にない速度（288 倍）は詳細の欄の中にあるので、開いてから押す。 */
export async function pickSpeed(page: Page, speed: number | string): Promise<void> {
  const button = page.locator(`button[data-speed="${speed}"]`);
  if (!(await button.isVisible())) {
    await openHudDetails(page);
  }
  await button.click();
}

/** 主題図を選ぶ。パネルが閉じていれば開いてから押す。layer は主題図の名前（"none"、"traffic" など）。 */
export async function chooseLayer(page: Page, layer: string): Promise<void> {
  if (!(await page.locator("#layer-panel").isVisible())) {
    await page.locator("#layers-open").click();
  }
  await page.locator(`#layers button[data-layer="${layer}"]`).click();
}

/**
 * 画面の真ん中を中心に、拡大のボタンで倍率が min 以上になるまで拡大し、拡大したあとの倍率を返す。
 * 車と人は、寄りの段（倍率 12 から、16 で濃さがそろう）まで寄らないと描かれない。
 */
export async function zoomInTo(page: Page, min: number): Promise<number> {
  const zoom = async () => Number(await page.locator("#map").getAttribute("data-zoom"));
  for (let i = 0; i < 20 && (await zoom()) < min; i++) {
    const before = await zoom();
    await page.locator("#zoom-in").click();
    await page.waitForFunction(
      (z) => Number(document.querySelector<HTMLElement>("#map")?.dataset.zoom) > z,
      before,
    );
  }
  return zoom();
}

/** PATH から実行ファイルを探す。Chrome は mise の tools で入れたものを使う。 */
export function findOnPath(name: string): string {
  for (const dir of (process.env.PATH ?? "").split(":")) {
    const candidate = join(dir, name);
    try {
      accessSync(candidate, constants.X_OK);
      return candidate;
    } catch {}
  }
  throw new Error(`${name} が PATH にない。mise install で入れる`);
}
