// 街の画像をシェアする画面と、リンクを貼ったときのカード。

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { SHARE_URL } from "../src/share.ts";
import { WITHOUT_UTILITIES } from "./cities.ts";
import { buildCity } from "./city.ts";
import { afterFrames, expect, test } from "./fixtures.ts";

const openShare = async (page: Page) => {
  await page.locator("#share-open").click();
  await expect(page.locator("#share")).toHaveAttribute("data-state", "ready");
};

/** 札に出した画像の大きさと、住宅の区画の淡い緑の画素の数。 */
const shotOf = (page: Page, scope: "city" | "view") =>
  page.locator(`[data-shot="${scope}"] canvas`).evaluate((el) => {
    const canvas = el as HTMLCanvasElement;
    const { width, height } = canvas;
    const data = canvas.getContext("2d")?.getImageData(0, 0, width, height).data ?? [];
    let homes = 0;
    for (let i = 0; i < data.length; i += 4) {
      const [r = 0, g = 0, b = 0] = [data[i], data[i + 1], data[i + 2]];
      if (r > 190 && g - r >= 5 && g - b >= 12) homes++;
    }
    return { width, height, homes };
  });

/** 開くページの前に、画像を受け取る先（端末の共有の画面、クリップボード、新しいタブ）を控えに差し替える。 */
const spyTargets = (page: Page, options: { files: boolean }) =>
  page.addInitScript(({ files }) => {
    const calls: Record<string, unknown>[] = [];
    Object.assign(window, { shareCalls: calls });
    Object.defineProperty(navigator, "canShare", { value: () => files });
    Object.defineProperty(navigator, "share", {
      value: async (data: ShareData) => {
        const file = data.files?.[0];
        calls.push({ to: "native", text: data.text, type: file?.type, size: file?.size });
      },
    });
    Object.defineProperty(navigator, "clipboard", {
      value: {
        write: async (items: ClipboardItem[]) => {
          calls.push({ to: "clipboard", types: items[0]?.types });
        },
      },
    });
    window.open = (url) => {
      calls.push({ to: "tab", url: String(url) });
      return window;
    };
  }, options);
const calls = (page: Page) =>
  page.evaluate(() => (window as unknown as { shareCalls: Record<string, unknown>[] }).shareCalls);

test("街から離れた所を見ていても、街全体と見えている画面の 2 枚を描く", async ({ page, game }) => {
  await game.open(WITHOUT_UTILITIES, 8);
  await game.panTo(400, 300);
  const before = await game.camera();
  await openShare(page);
  const city = await shotOf(page, "city");
  const view = await shotOf(page, "view");
  expect([city.width, city.height]).toEqual([1600, 840]);
  expect(view.width / view.height).toBeCloseTo(1280 / 720, 2);
  // 街のない所の画面には、住宅の区画が写らない
  expect(city.homes).toBeGreaterThan(10_000);
  expect(view.homes).toBeLessThan(100);
  // 撮ったあとも、画面の地図は動いていない
  await page.keyboard.press("Escape");
  expect(await game.camera()).toEqual(before);
  await afterFrames(page);
  await game.waitAllDrawn();
});

test("見たことのない所の施設の名前も、街全体の画像に入る", async ({ page, game }) => {
  // 小さな窓で開くと、隣のチャンクにある発電所は、画像のために初めて届く
  await page.setViewportSize({ width: 240, height: 240 });
  await game.load(
    buildCity(
      [
        { type: "BuildRoad", from: [12, 32], to: [100, 32], kind: "Small" },
        { type: "PlaceBuilding", kind: "PowerPlant", at: [90, 33], rotation: 0 },
      ],
      1,
    ),
  );
  expect(await game.waitAllDrawn()).toBe(1);
  // 窓が小さく、ほかの部品がボタンに重なるので、キーで押す
  const openByKey = async () => {
    await page.locator("#share-open").press("Enter");
    await expect(page.locator("#share")).toHaveAttribute("data-state", "ready");
  };
  const labelPixels = () =>
    page.locator('[data-shot="city"] canvas').evaluate((el) => {
      const canvas = el as HTMLCanvasElement;
      const data = canvas.getContext("2d")?.getImageData(0, 0, canvas.width, canvas.height).data;
      // 発電所の名前の濃い橙
      let n = 0;
      for (let i = 0; i < (data?.length ?? 0); i += 4) {
        const [r = 0, g = 0, b = 0] = data?.subarray(i, i + 3) ?? [];
        if (Math.abs(r - 176) < 12 && Math.abs(g - 77) < 12 && b < 20) n++;
      }
      return n;
    });
  await openByKey();
  const first = await labelPixels();
  await page.keyboard.press("Escape");
  // 2 回目は、どのチャンクも手元にある
  await openByKey();
  expect(await labelPixels()).toBe(first);
  expect(first).toBeGreaterThan(100);
});

test("窓の中の余白を押しても閉じず、外を押すと閉じる", async ({ page, game }) => {
  await game.start();
  await openShare(page);
  const box = await page.locator("#share").boundingBox();
  if (box === null) {
    throw new Error("シェアの画面がない");
  }
  await page.mouse.click(box.x + 5, box.y + box.height / 2);
  await expect(page.locator("#share")).toBeVisible();
  await page.mouse.click(box.x - 20, box.y + box.height / 2);
  await expect(page.locator("#share")).toBeHidden();
});

test("閉じてすぐ開き直しても、画像ができ、閉じれば街が動き出す", async ({ page, game }) => {
  await game.start();
  await openShare(page);
  // close の知らせが届く前に開き直す
  await page.evaluate(() => {
    document.querySelector<HTMLDialogElement>("#share")?.close();
    document.querySelector<HTMLElement>("#share-open")?.click();
  });
  await expect(page.locator("#share")).toHaveAttribute("data-state", "ready");
  await expect(page.locator('[data-share="save"]')).toBeEnabled();
  await page.locator("#share-close").click();
  await expect(page.locator("#hud")).toHaveAttribute("data-paused", "false");
});

test("画像ができる前に閉じると、取り消して、また開ける", async ({ page, game }) => {
  await game.start();
  await page.locator("#share-open").click();
  await page.keyboard.press("Escape");
  await expect(page.locator("#share")).toBeHidden();
  await openShare(page);
  expect((await shotOf(page, "view")).width).toBeGreaterThan(0);
});

test("開いているあいだは街が止まり、閉じると動き出す", async ({ page, game }) => {
  await game.start();
  await openShare(page);
  await expect(page.locator("#hud")).toHaveAttribute("data-paused", "true");
  await page.locator("#share-close").click();
  await expect(page.locator("#share")).toBeHidden();
  await expect(page.locator("#hud")).toHaveAttribute("data-paused", "false");
});

test("札を選ぶと、その画像を保存する", async ({ page, game }) => {
  await game.start();
  await openShare(page);
  await page.locator(".share-card", { has: page.locator('[value="view"]') }).click();
  await expect(page.locator('input[name="share-scope"][value="view"]')).toBeChecked();
  const shown = await shotOf(page, "view");
  const download = page.waitForEvent("download");
  await page.locator('[data-share="save"]').click();
  const file = await download;
  expect(file.suggestedFilename()).toBe("chizu.png");
  // PNG の幅は、先頭から 16 バイト目にある
  expect(readFileSync(await file.path()).readUInt32BE(16)).toBe(shown.width);
});

test("X を押すと、画像をコピーしてから、文とリンクの入った投稿の画面を開く", async ({
  page,
  game,
}) => {
  await spyTargets(page, { files: false });
  await game.start();
  await openShare(page);
  await expect(page.locator('[data-share="native"]')).toBeHidden();
  await page.locator('[data-share="x"]').click();
  await expect(page.locator('[data-share="x"]')).toHaveAttribute("data-done", "true");
  const [copied, tab] = await calls(page);
  expect(copied).toEqual({ to: "clipboard", types: ["image/png"] });
  expect(new URL(String(tab?.url)).searchParams.get("url")).toBe(SHARE_URL);
});

test("投稿の画面を開けないと、失敗の印を出す", async ({ page, game }) => {
  await spyTargets(page, { files: false });
  await page.addInitScript(() => {
    window.open = () => null;
  });
  await game.start();
  await openShare(page);
  await page.locator('[data-share="x"]').click();
  await expect(page.locator('[data-share="x"]')).toHaveAttribute("data-failed", "true");
  await expect(page.locator("#share-paste")).not.toHaveAttribute("data-now");
});

test.describe("指で触る端末", () => {
  test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });

  test("端末の共有の画面に、画像とリンクを渡す", async ({ page, game }) => {
    await spyTargets(page, { files: true });
    await game.start();
    await openShare(page);
    await expect(page.locator("#share-web")).toBeHidden();
    await page.locator('[data-share="native"]').click();
    await expect.poll(() => calls(page)).toHaveLength(1);
    const [call] = await calls(page);
    expect(call).toMatchObject({ to: "native", type: "image/png" });
    expect(String(call?.text)).toContain(SHARE_URL);
    expect(Number(call?.size)).toBeGreaterThan(0);
  });
});

test("リンクを貼ったときのカードの画像が、書いてある大きさで配られている", async ({
  page,
  game,
}) => {
  await game.start();
  const meta = (name: string) =>
    page.locator(`meta[property="og:${name}"]`).getAttribute("content");
  expect(await meta("url")).toBe(SHARE_URL);
  const image = new URL((await meta("image")) ?? "");
  expect(image.origin).toBe(new URL(SHARE_URL).origin);
  const png = readFileSync(fileURLToPath(new URL(`../dist${image.pathname}`, import.meta.url)));
  expect(String(png.readUInt32BE(16))).toBe(await meta("image:width"));
  expect(String(png.readUInt32BE(20))).toBe(await meta("image:height"));
});

test("タブとホーム画面のアイコンが、書いてある大きさで配られている", async ({ page, game }) => {
  await game.start();
  const get = async (path: string, type: RegExp) => {
    const response = await page.request.get(new URL(path, page.url()).href);
    expect(response.headers()["content-type"]).toMatch(type);
    return response.body();
  };
  const href = async (rel: string) =>
    (await page.locator(`link[rel="${rel}"]`).last().getAttribute("href")) ?? "";
  await get(await href("icon"), /svg/);
  await get("/favicon.ico", /icon/);
  expect((await get(await href("apple-touch-icon"), /png/)).readUInt32BE(16)).toBe(180);
  const manifest = JSON.parse((await get(await href("manifest"), /manifest|json/)).toString());
  for (const { src, sizes, type } of manifest.icons) {
    const png = await get(src, new RegExp(type));
    expect(`${png.readUInt32BE(16)}x${png.readUInt32BE(20)}`).toBe(sizes);
  }
});
