// どの幅でも、帯と地図の部品のボタンが覆われず、開いた欄どうしが重ならないことを確かめる。

import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures.ts";

const WIDTHS = [1280, 1000, 900, 860, 780, 640, 500, 390, 360];

const press = (selector: string) => (page: Page) => page.locator(selector).click();
const details = press("#hud-toggle");
const finance = press("#finance-toggle");
const notices = press("#notice-bell");

/** 検査の欄を、中身のある大きさで出す。 */
const inspector = (page: Page) =>
  page.locator("#inspector").evaluate((el) => {
    (el as HTMLElement).hidden = false;
    const title = el.querySelector("[data-inspector-title]");
    const rows = el.querySelector("[data-inspector-rows]");
    if (title === null || rows === null) {
      throw new Error("検査の欄の中身がない");
    }
    title.textContent = "確かめ用の建物";
    rows.innerHTML = "<dt>人口</dt><dd>4</dd><dt>電気</dt><dd>届いている</dd>";
  });

const STATES: { name: string; open: ((page: Page) => Promise<void>)[]; shown: string[] }[] = [
  { name: "詳細", open: [details], shown: ["#hud-details"] },
  { name: "収支", open: [finance], shown: ["#finance"] },
  { name: "道路の 2 段目", open: [press('button[data-menu="road"]')], shown: ["#menu-road"] },
  { name: "区画の 2 段目", open: [press('button[data-menu="zone"]')], shown: ["#menu-zone"] },
  // 横断歩道を外す、戻す道具も入るので、2 段目のうちでいちばん幅が広い
  { name: "信号の 2 段目", open: [press('button[data-menu="signal"]')], shown: ["#menu-signal"] },
  { name: "レイヤー", open: [press("#layers-open")], shown: ["#layer-panel"] },
  { name: "通知センター", open: [notices], shown: ["#notice-panel"] },
  // 狭い幅では、一覧が検査の欄や詳細の欄を隠す
  { name: "検査の欄と通知センター", open: [inspector, notices], shown: ["#notice-panel"] },
  { name: "詳細と通知センター", open: [details, notices], shown: ["#notice-panel"] },
  { name: "検査の欄", open: [inspector], shown: ["#inspector"] },
  { name: "詳細と検査の欄", open: [details, inspector], shown: ["#hud-details", "#inspector"] },
  { name: "収支と検査の欄", open: [finance, inspector], shown: ["#finance", "#inspector"] },
];

/** 保存の知らせと、通知が 3 つ並んだ一覧を出す。 */
function fillNotices(page: Page): Promise<void> {
  return page.evaluate(() => {
    const notice = document.querySelector<HTMLElement>("#save-notice");
    const list = document.querySelector<HTMLElement>("#notice-list");
    if (notice === null || list === null) {
      throw new Error("知らせの部品がない");
    }
    notice.textContent = "確かめ用の知らせ";
    notice.hidden = false;
    for (let i = 0; i < 3; i++) {
      const li = document.createElement("li");
      li.className = "notice-item";
      li.innerHTML =
        "<strong>電気の余裕がなく、新築が止まっている区画がある（住宅 4・商業 2 間口）</strong><div>発電所を置くか、発電所のある道路網につなぐ</div><div class='notice-actions'><button type='button' class='chip'>止まっている区画へ移る（押すたびに次の道路網）</button><button type='button' class='chip'>閉じる</button></div>";
      list.append(li);
    }
  });
}

/** ページが 2 枠描くまで待つ。1 枠目の前に並べ直しと ResizeObserver の知らせが済み、2 枠目でそれが描かれる。 */
function afterFrames(page: Page): Promise<void> {
  return page.evaluate(
    () =>
      new Promise<void>((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
      ),
  );
}

function measure(page: Page) {
  return page.evaluate(() => {
    const visibleBox = (el: Element | null) => {
      const r = el?.getBoundingClientRect();
      return el === null ||
        r === undefined ||
        r.width === 0 ||
        r.height === 0 ||
        getComputedStyle(el).visibility === "hidden"
        ? null
        : r;
    };
    const covered = [
      ...document.querySelectorAll<HTMLElement>(
        "#hudbar button, #toolbar button, #map-controls button, #notice-bell, #feedback-open, .tool-menu button, #layer-panel button",
      ),
    ]
      .filter((b) => {
        const r = visibleBox(b);
        // 隠した部品は、押せない代わりに覆いも起こさない
        if (r === null) {
          return false;
        }
        const hit = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
        return hit !== b && !b.contains(hit);
      })
      .map((b) => b.id || b.dataset.tool || b.dataset.menu || b.textContent);
    const parts = [
      "#hudbar",
      "#hud-details",
      "#finance",
      "#inspector",
      "#layer-panel",
      "#theme-legend",
      "#notices",
      "#notice-panel",
      "#notice-bell",
      "#feedback-open",
      "#toolstack",
      "#map-controls",
      "#map-meta",
    ].flatMap((name) => {
      const box = visibleBox(document.querySelector(name));
      return box === null ? [] : [{ name, box }];
    });
    const overlaps = parts.flatMap((a, i) =>
      parts
        .slice(i + 1)
        .filter(
          (b) =>
            a.box.left < b.box.right &&
            b.box.left < a.box.right &&
            a.box.top < b.box.bottom &&
            b.box.top < a.box.bottom,
        )
        .map((b) => `${a.name} と ${b.name}`),
    );
    const find = (name: string) => parts.find((p) => p.name === name)?.box;
    return {
      covered,
      overlaps,
      right: find("#hudbar")?.right ?? Number.POSITIVE_INFINITY,
      bottom: find("#toolstack")?.bottom ?? Number.POSITIVE_INFINITY,
    };
  });
}

for (const { name, open, shown } of STATES) {
  test(`${name}を開いても、どの幅でも部品が重ならない`, async ({ page, game }) => {
    await game.start();
    for (const step of open) {
      await step(page);
    }
    for (const part of shown) {
      await expect(page.locator(part)).toBeVisible();
    }
    await fillNotices(page);
    for (const width of WIDTHS) {
      await page.setViewportSize({ width, height: 800 });
      // 並びは CSS だけで決まるので、2 枠描けば並び終わっている
      await afterFrames(page);
      const { covered, overlaps, right, bottom } = await measure(page);
      expect.soft(covered, `幅 ${width} で覆われたボタン`).toEqual([]);
      expect.soft(overlaps, `幅 ${width} で重なる部品`).toEqual([]);
      expect.soft(right, `幅 ${width} での帯の右端`).toBeLessThanOrEqual(width);
      expect.soft(bottom, `幅 ${width} での道具の帯の下端`).toBeLessThanOrEqual(800);
    }
  });
}
