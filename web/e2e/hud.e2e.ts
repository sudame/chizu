import { chooseLayer } from "../scripts/ui.ts";
import { ROAD, WITHOUT_UTILITIES } from "./cities.ts";
import { expect, test } from "./fixtures.ts";

test("帯は見え、たためる欄と収支の欄は閉じて始まり、画面の 6% も覆わない", async ({
  page,
  game,
}) => {
  await game.start();
  for (const id of ["#hud", "#pause", "#hud-population"]) {
    await expect(page.locator(id)).toBeVisible();
  }
  await expect(page.locator("#hud-details")).toBeHidden();
  await expect(page.locator("#finance")).toBeHidden();
  // 最初の手順の案内は、閉じるか済ませれば出ない
  await page.locator("#first-steps-close").click();
  const box = await page.locator("#overlay").boundingBox();
  const covered = ((box?.width ?? 0) * (box?.height ?? 0)) / (1280 * 720);
  expect(covered).toBeGreaterThan(0);
  expect(covered).toBeLessThan(0.06);
});

test("帯の速度は 1、6、48 倍で、いまの速度が押した状態で出る", async ({ page, game }) => {
  await game.start();
  const speeds = page.locator("#speeds button[data-speed]");
  await expect(speeds).toHaveCount(3);
  // 速さは、三角の数で見分ける
  for (const [i, label] of ["1 倍", "6 倍", "48 倍"].entries()) {
    await expect(speeds.nth(i)).toHaveAttribute("aria-label", label);
    await expect(speeds.nth(i).locator("path")).toHaveCount(i + 1);
  }
  await expect(page.locator('#speeds button[data-speed="1"]')).toHaveAttribute(
    "aria-pressed",
    "true",
  );
});

for (const theme of ["water", "demand", "none", "traffic"]) {
  test(`主題図に ${theme} を選ぶと、読み直しても ${theme} のまま`, async ({ page, game }) => {
    await game.start();
    if (theme === "traffic") {
      // 初めから選ばれているので、覚えたことが分かるよう、ほかを覚えさせておく
      await chooseLayer(page, "water");
    }
    await chooseLayer(page, theme);
    await page.keyboard.press("Escape");
    await game.start();
    await expect(page.locator("#layers")).toHaveAttribute("data-active", theme);
    await expect(page.locator(`#layers button[data-layer="${theme}"]`)).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    await expect(page.locator("#theme-legend")).toBeVisible({ visible: theme !== "none" });
  });
}

test("「⋯」を押すと、街の数字、需要、ほかの速度と保存が出る", async ({ page, game }) => {
  await game.start();
  await page.locator("#hud-toggle").click();
  for (const part of [
    "#hud-details",
    "#city-numbers",
    "#demand",
    "#overview",
    '#controls button[data-speed="288"]',
    "#save-open",
  ]) {
    await expect(page.locator(part)).toBeVisible();
  }
});

test("詳細の欄の開閉は、読み直しても覚えている", async ({ page, game }) => {
  await game.start();
  const details = page.locator("#hud-details");
  await page.locator("#hud-toggle").click();
  await game.start();
  await expect(details).toBeVisible();
  await page.locator("#hud-toggle").click();
  await game.start();
  await expect(details).toBeHidden();
});

test("お金を押すと収支の欄が開き、鉄道がなくても公共交通の維持費の行がある", async ({
  page,
  game,
}) => {
  await game.start();
  await page.locator("#finance-toggle").click();
  await expect(page.locator("#finance")).toBeVisible();
  await expect(page.locator("#finance-toggle")).toHaveAttribute("aria-expanded", "true");
  await expect(page.locator("#finance .finance-net")).toBeVisible();
  await expect(page.locator('#finance [data-expense="transit"]')).toBeVisible();
});

test("収支の帯は、まとまりごとに切れて、額のないものは出ない。まとまりの行を押すと内訳が出る", async ({
  page,
  game,
}) => {
  // 道路の維持費だけがかかる街
  await game.open([ROAD], 1);
  await expect(page.locator("#hud-balance")).toBeVisible();
  await page.locator("#finance-toggle").click();
  const slice = (id: string) => page.locator(`#finance [data-slice="${id}"]`);
  await expect(slice("road")).toBeVisible();
  await expect(slice("utility")).toBeHidden();
  await expect(slice("Residential")).toBeHidden();
  const group = page.locator('#finance [data-expense="road"]');
  await expect(group.getByText("駐車場の維持費")).toBeHidden();
  await group.locator("summary").click();
  await expect(group.getByText("駐車場の維持費")).toBeVisible();
});

test("収支の欄は、お金をもう一度押すか、地図を押すか、Esc で閉じる", async ({ page, game }) => {
  await game.start();
  const finance = page.locator("#finance");
  const toggle = page.locator("#finance-toggle");
  for (const close of [
    () => toggle.click(),
    () => page.mouse.click(640, 360),
    () => page.keyboard.press("Escape"),
  ]) {
    await toggle.click();
    await expect(finance).toBeVisible();
    await close();
    await expect(finance).toBeHidden();
  }
});

// 幅 900 では、文字が伸びると帯が折り返す
for (const width of [1280, 900]) {
  test(`幅 ${width} で、お金や収支の文字が伸びても、帯のボタンは動かない`, async ({
    page,
    game,
  }) => {
    await page.setViewportSize({ width, height: 720 });
    const buttons = page.locator("#speeds button, #history button, #hud-toggle, #hud-demand");
    const places = () =>
      buttons.evaluateAll((all) =>
        all.map((b) => b.getBoundingClientRect()).map((r) => [r.x, r.y]),
      );
    const barSize = async () => {
      const box = await page.locator("#hudbar").boundingBox();
      return (box?.width ?? 0) + (box?.height ?? 0);
    };
    await game.start();
    const before = await places();
    expect(before).toHaveLength(8);
    const size = await barSize();
    // 赤字の額と「一時停止中」が出て、帯が伸びる
    await game.open(WITHOUT_UTILITIES, 1);
    await expect(page.locator("#hud-deficit")).toBeVisible();
    await expect(page.locator("#hud-speed")).toBeVisible();
    expect(await barSize()).toBeGreaterThan(size);
    for (const [i, [x = 0, y = 0]] of (await places()).entries()) {
      expect(Math.abs(x - (before[i]?.[0] ?? 0))).toBeLessThan(0.5);
      expect(Math.abs(y - (before[i]?.[1] ?? 0))).toBeLessThan(0.5);
    }
  });
}

test("上の帯に需要の棒と次の目標が出て、需要を押すと詳細が開く", async ({ page, game }) => {
  await game.open(WITHOUT_UTILITIES, 1);
  const demand = page.locator("#hud-demand");
  await expect(demand).toHaveAttribute("title", /^需要：住宅 -?[\d,]+、商業 /);
  // 始めの街は住宅が足りない
  await expect
    .poll(() =>
      demand
        .locator(".mini-bars > span")
        .first()
        .evaluate((el) => Number((el as HTMLElement).style.getPropertyValue("--v"))),
    )
    .toBeGreaterThan(0);
  await expect(page.locator("#hud-target")).toHaveText("250");
  await expect(demand).toHaveAttribute("aria-expanded", "false");
  await demand.click();
  await expect(page.locator("#hud-details")).toBeVisible();
  await expect(demand).toHaveAttribute("aria-expanded", "true");
});

test("狭い幅で一時停止しても、上の帯の行が増えない", async ({ page, game }) => {
  await game.start();
  const pause = page.locator("#pause");
  const height = async () => (await page.locator("#hudbar").boundingBox())?.height;
  for (const width of [360, 390, 460, 480]) {
    await page.setViewportSize({ width, height: 800 });
    await expect(pause).toHaveAttribute("aria-pressed", "false");
    const running = await height();
    await pause.click();
    await expect(pause).toHaveAttribute("aria-pressed", "true");
    await expect(page.locator("#hud-speed")).toHaveText("一時停止中");
    expect(await height(), `幅 ${width}`).toBe(running);
    await pause.click();
  }
});

test("タブレットの幅では、桁の多い街で一時停止しても、上の帯は 2 行のまま", async ({
  page,
  game,
}) => {
  await game.start();
  await page.locator("#pause").click();
  await expect(page.locator("#hud-speed")).toHaveText("一時停止中");
  for (const width of [720, 760, 820, 850]) {
    await page.setViewportSize({ width, height: 1100 });
    // 画面が数字を書き戻す前に、文字を入れてそのまま測る
    const [before, after] = await page.evaluate(() => {
      const box = () => document.querySelector("#hudbar")?.getBoundingClientRect();
      const before = box();
      const text: Record<string, string> = {
        "#hud-day": "365 日目",
        "#hud-money": "12,345,678",
        "#hud-deficit": "-123,456",
        "#hud-population": "123,456",
        "#hud-target": "200,000",
      };
      document.querySelector("#hud-balance")?.removeAttribute("hidden");
      for (const [selector, value] of Object.entries(text)) {
        const el = document.querySelector<HTMLElement>(selector);
        if (el === null) throw new Error(`${selector} がない`);
        el.textContent = value;
        el.hidden = false;
      }
      return [before, box()];
    });
    expect.soft(after?.height, `幅 ${width}`).toBe(before?.height);
    expect.soft(after?.width, `幅 ${width}`).toBeLessThanOrEqual(640);
  }
});

test("スマホの幅では、桁の多い街でも上の帯は 2 行で、中身がはみ出さない", async ({
  page,
  game,
}) => {
  await game.start();
  await page.locator("#pause").click();
  const heights = new Set<number>();
  for (const width of [320, 360, 375, 390, 480]) {
    await page.setViewportSize({ width, height: 800 });
    const size = await page.evaluate(() => {
      const text: Record<string, string> = {
        "#hud-day": "365日",
        "#hud-money": "999,999",
        "#hud-deficit": "1.2万",
        "#hud-population": "12,345",
      };
      document.querySelector("#hud-balance")?.removeAttribute("hidden");
      for (const [selector, value] of Object.entries(text)) {
        const el = document.querySelector<HTMLElement>(selector);
        if (el !== null) {
          el.textContent = value;
          el.hidden = false;
        }
      }
      const box = (selector: string) => document.querySelector(selector)?.getBoundingClientRect();
      return {
        height: box("#hudbar")?.height ?? 0,
        room:
          (box("#hudbar")?.right ?? 0) - (box("#hud-people")?.right ?? Number.POSITIVE_INFINITY),
      };
    });
    heights.add(size.height);
    expect.soft(size.room, `幅 ${width} での人口の右の空き`).toBeGreaterThanOrEqual(0);
  }
  expect([...heights]).toHaveLength(1);
});
