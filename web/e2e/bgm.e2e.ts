// 音楽を選ぶ欄。曲のつなぎ方は src/bgm/ の Vitest で確かめ、ここでは本物のブラウザで曲を読んで流せるかを見る。

import { afterFrames, expect, test } from "./fixtures.ts";

test("はじめは流さず、曲も読み込まない。選ぶとその曲だけを読んで流し、開き直しても覚えている", async ({
  page,
  game,
}) => {
  const requested: string[] = [];
  page.on("request", (request) => {
    const { pathname } = new URL(request.url());
    if (pathname.startsWith("/bgm/")) {
      requested.push(pathname);
    }
  });
  const button = page.locator("#bgm-open");
  await game.start();
  await page.locator("#pause").click();
  await expect(button).toHaveAttribute("data-state", "off");
  expect(requested).toEqual([]);

  await button.click();
  await page.locator('[data-bgm="after-last-train"]').click();
  await expect(button).toHaveAttribute("data-state", "playing");
  await expect(page.locator("[data-playing]")).toHaveAttribute("data-bgm", "after-last-train");
  expect(requested).toEqual(["/bgm/after-last-train.mp3"]);

  // 開き直すと、画面を操作したときに流れ始める
  requested.length = 0;
  await game.start();
  await expect(button).toHaveAttribute("data-state", "waiting");
  expect(requested).toEqual([]);
  await page.locator("#pause").click();
  await expect(button).toHaveAttribute("data-state", "playing");

  await button.click();
  await page.locator('[data-bgm="off"]').click();
  await expect(button).toHaveAttribute("data-state", "off");
  await game.start();
  await page.locator("#pause").click();
  await afterFrames(page);
  await expect(button).toHaveAttribute("data-state", "off");
});

test("Mixを選ぶと、最初の曲から流す", async ({ page, game }) => {
  await game.start();
  await page.locator("#bgm-open").click();
  await page.locator('[data-bgm="mix"]').click();
  await expect(page.locator("[data-playing]")).toHaveAttribute("data-bgm", "empty-land");
  await expect(page.locator('[data-bgm="mix"]')).toHaveAttribute("aria-pressed", "true");
});

test("曲を読めないと、失敗を見せる", async ({ page, game }) => {
  await page.route("**/bgm/*.mp3", (route) => route.abort());
  await game.start();
  await page.locator("#bgm-open").click();
  await page.locator('[data-bgm="first-road"]').click();
  await expect(page.locator("#bgm-open")).toHaveAttribute("data-state", "error");
  await expect(page.locator("#bgm-error")).toBeVisible();
});
