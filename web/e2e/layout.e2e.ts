// どの幅でも、帯と地図の部品のボタンが覆われず、開いた欄どうしが重ならないことを確かめる。

import type { Page } from "@playwright/test";
import { chooseLayer, openLines } from "../scripts/ui.ts";
import { ROAD } from "./cities.ts";
import type { Command } from "./city.ts";
import { afterFrames, expect, test } from "./fixtures.ts";

const WIDTHS = [1280, 1201, 1041, 1000, 900, 860, 780, 640, 500, 390, 360];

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

/** 道具の見積もりと結果に、長い文を出す。 */
const longStatus = (page: Page) =>
  page.evaluate(() => {
    const info = document.querySelector("#tool-info");
    const message = document.querySelector("#tool-message");
    if (info === null || message === null) {
      throw new Error("道具の知らせの部品がない");
    }
    info.textContent =
      "置けない：ほかの建物か道路と重なる・徒歩圏 64 マス・費用 1,250,000・R で回す";
    message.textContent =
      "できなかった：ほかの建物か道路と重なる。空いた土地か、道路のない所を選ぶと置ける";
  });

/** バスの路線が 10 本ある街。路線のパネルが、中身を送れる高さまで伸びる。 */
const MANY_LINES: Command[] = [
  ROAD,
  ...Array.from(
    { length: 10 },
    (_, i): Command => ({ type: "CreateBusLine", from: [16, 32], to: [48 - i, 32] }),
  ),
];

const STATES: {
  name: string;
  /** 始まりの街。なければ新しい街。 */
  city?: Command[];
  open: ((page: Page) => Promise<void>)[];
  shown: string[];
}[] = [
  { name: "詳細", open: [details], shown: ["#hud-details"] },
  { name: "収支", open: [finance], shown: ["#finance"] },
  { name: "道路の 2 段目", open: [press('button[data-menu="road"]')], shown: ["#menu-road"] },
  { name: "区画の 2 段目", open: [press('button[data-menu="zone"]')], shown: ["#menu-zone"] },
  {
    name: "電気と水道の 2 段目",
    open: [press('button[data-menu="utility"]')],
    shown: ["#menu-utility"],
  },
  {
    name: "サービスの 2 段目",
    open: [press('button[data-menu="service"]')],
    shown: ["#menu-service"],
  },
  {
    name: "公園と名所の 2 段目",
    open: [press('button[data-menu="park"]')],
    shown: ["#menu-park"],
  },
  {
    name: "公共交通の 2 段目",
    open: [press('button[data-menu="rail"]')],
    shown: ["#menu-rail"],
  },
  { name: "信号の 2 段目", open: [press('button[data-menu="signal"]')], shown: ["#menu-signal"] },
  { name: "長い見積もりと凡例", open: [longStatus], shown: ["#tool-status", "#theme-legend"] },
  { name: "路線のパネル", city: MANY_LINES, open: [openLines], shown: ["#lines-panel"] },
  {
    name: "長い見積もりと路線のパネル",
    city: MANY_LINES,
    open: [longStatus, openLines],
    shown: ["#tool-status", "#lines-panel"],
  },
  {
    name: "検査の欄と路線のパネル",
    city: MANY_LINES,
    open: [inspector, openLines],
    shown: ["#lines-panel"],
  },
  { name: "レイヤー", open: [press("#layers-open")], shown: ["#layer-panel"] },
  { name: "通知センター", open: [notices], shown: ["#notice-panel"] },
  { name: "音楽", open: [press("#bgm-open")], shown: ["#bgm-panel"] },
  // 狭い幅では、一覧が検査の欄や詳細の欄を隠す
  { name: "検査の欄と通知センター", open: [inspector, notices], shown: ["#notice-panel"] },
  { name: "詳細と通知センター", open: [details, notices], shown: ["#notice-panel"] },
  { name: "検査の欄", open: [inspector], shown: ["#inspector"] },
  { name: "詳細と検査の欄", open: [details, inspector], shown: ["#hud-details", "#inspector"] },
  { name: "収支と検査の欄", open: [finance, inspector], shown: ["#finance", "#inspector"] },
];

/** 人口の節目の知らせと、通知が 3 つ並んだ一覧を出す。 */
function fillNotices(page: Page): Promise<void> {
  return page.evaluate(() => {
    const notice = document.querySelector<HTMLElement>("#milestone-notice");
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
        "<span class='notice-tiles' data-level='bad'><span class='tile'></span><span class='tile'></span></span><details><summary class='notice-more'><strong class='notice-head'>電気と水道の余りがなく、新築が止まった（住宅・商業・工業・オフィス）</strong></summary></details><button type='button' class='notice-close' aria-label='閉じる'></button><div class='notice-actions'><button type='button' class='notice-fix'></button><button type='button' class='notice-jump'></button></div>";
      list.append(li);
    }
  });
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
        "#hudbar button, #toolbar button, #map-controls .map-button, #notice-bell, #share-open, #bgm-open, #feedback-open, .tool-menu button, #layer-panel button",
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
      "#history",
      "#first-steps",
      "#hud-details",
      "#finance",
      "#inspector",
      "#layer-panel",
      "#lines-panel",
      "#theme-legend",
      "#notices",
      "#notice-panel",
      "#notice-bell",
      "#share-open",
      "#bgm-open",
      "#bgm-panel",
      "#feedback-open",
      "#tool-status",
      ".tool-menu:not([hidden])",
      "#toolbar",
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
        .map((b) => `${a.name} と ${b.name}`)
        // 取り消しのボタンは、広い幅では上の帯の中にある
        .filter((pair) => pair !== "#hudbar と #history"),
    );
    const find = (name: string) => parts.find((p) => p.name === name)?.box;
    return {
      covered,
      overlaps,
      right: find("#hudbar")?.right ?? Number.POSITIVE_INFINITY,
      bottom: find("#toolbar")?.bottom ?? Number.POSITIVE_INFINITY,
    };
  });
}

for (const { name, city, open, shown } of STATES) {
  test(`${name}を開いても、どの幅でも部品が重ならない`, async ({ page, game }) => {
    if (city === undefined) {
      await game.start();
    } else {
      await game.open(city, 16);
    }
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

/** 横向きのスマホで見る並び。2 つを同時に開くものは、この高さには収まらない。 */
const LANDSCAPE = ["道路の 2 段目", "サービスの 2 段目", "通知センター", "音楽", "レイヤー"];
/** 地図の左に開き、中を読む欄。 */
const READ = ["詳細", "収支", "検査の欄"];

for (const { name, open, shown } of STATES.filter((s) =>
  [...LANDSCAPE, ...READ].includes(s.name),
)) {
  test(`横向きのスマホで${name}を開いても、部品が重ならず、読める高さがある`, async ({
    page,
    game,
  }) => {
    await page.setViewportSize({ width: 844, height: 390 });
    await game.start();
    for (const step of open) {
      await step(page);
    }
    for (const part of shown) {
      await expect(page.locator(part)).toBeVisible();
    }
    await fillNotices(page);
    // 閉じるまで残る、長い警告
    await page.locator("#notices").evaluate((el) => {
      const alert = document.createElement("div");
      alert.className = "save-alert";
      alert.textContent = "別のタブで遊んでいるので、このタブでは自動で保存しない。".repeat(2);
      el.append(alert);
    });
    for (const [width, height] of [
      [844, 390],
      [667, 375],
    ] as const) {
      await page.setViewportSize({ width, height });
      await afterFrames(page);
      const { covered, overlaps } = await measure(page);
      expect.soft(covered, `幅 ${width} で覆われたボタン`).toEqual([]);
      expect.soft(overlaps, `幅 ${width} で重なる部品`).toEqual([]);
      if (READ.includes(name)) {
        // 検査の欄は、確かめ用の中身が短い
        const box = await page.locator(shown[0] ?? "").boundingBox();
        expect
          .soft(box?.height, `幅 ${width} での高さ`)
          .toBeGreaterThan(name === "検査の欄" ? 60 : 180);
      }
    }
  });
}

test("背の低い横向きのスマホでも、右上のボタンがレイヤーのボタンを覆わない", async ({
  page,
  game,
}) => {
  await game.start();
  // 本番のビルドでは、同じ所に GitHub へのリンクがいつも出る
  await page.locator("#feedback-open").evaluate((el) => {
    (el as HTMLElement).hidden = false;
  });
  for (const [width, height] of [
    [844, 340],
    [740, 360],
    [667, 335],
  ] as const) {
    await page.setViewportSize({ width, height });
    await afterFrames(page);
    const { covered } = await measure(page);
    expect.soft(covered, `${width}×${height} で覆われたボタン`).toEqual([]);
  }
});

// 知らせや警告が出ると凡例は譲るので、出ていないときの重なりを見る
test("スマホで項目の多い凡例を浮かべても、部品が重ならない", async ({ page, game }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await game.start();
  await chooseLayer(page, "water");
  const legend = page.locator("#theme-legend");
  for (const [width, height] of [
    [390, 844],
    [360, 640],
    [844, 390],
    [667, 375],
  ] as const) {
    await page.setViewportSize({ width, height });
    await expect(legend).toBeVisible();
    await afterFrames(page);
    const { covered, overlaps } = await measure(page);
    expect.soft(covered, `幅 ${width} で覆われたボタン`).toEqual([]);
    expect
      .soft(
        // 凡例は、レイヤーのボタンのまとまりの中に浮く
        overlaps.filter((pair) => pair !== "#theme-legend と #map-controls"),
        `幅 ${width} で重なる部品`,
      )
      .toEqual([]);
  }
  // 閉じるまで残る警告が出たら、文を隠さないよう譲る
  await page.locator("#notices").evaluate((el) => {
    const alert = document.createElement("div");
    alert.className = "save-alert";
    alert.textContent = "確かめ用の警告";
    el.append(alert);
  });
  await expect(legend).toBeHidden();
});

test("どの幅でも、道具の帯の名前が見えて、ボタンからはみ出さない", async ({ page, game }) => {
  await game.start();
  const names = page.locator("#toolbar .tool > span:not(.tool-picture)");
  for (const width of [360, 560, 561, 667, 740, 741, 1280]) {
    await page.setViewportSize({ width, height: 700 });
    const outside = await names.evaluateAll((all) =>
      all.flatMap((name) => {
        const range = document.createRange();
        range.selectNodeContents(name);
        const text = range.getBoundingClientRect();
        const button = name.closest("button")?.getBoundingClientRect();
        // 見えないように切り抜いた名前は、幅が 1px になる
        const hidden = name.getBoundingClientRect().width < 8;
        const fits = button !== undefined && text.left >= button.left && text.right <= button.right;
        return hidden || !fits ? [name.textContent] : [];
      }),
    );
    expect.soft(outside, `幅 ${width}`).toEqual([]);
    expect.soft(await names.count()).toBe(10);
  }
});
