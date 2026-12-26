// ビルドしたページを vite preview で配信し、ヘッドレスの Chrome で、上の帯と欄の並び、開発用の道具、鉄道の道具、ラベルを確かめる。
// preview を使うのは、本番と同じくビルドしたものを COOP/COEP のヘッダーつきで配信して確かめるためである。
// Chrome は mise の tools で入れた chrome-headless-shell を PATH から探す。

import { accessSync, constants } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium, type Page } from "@playwright/test";
import { preview } from "vite";
import { chooseLayer, pickSpeed, pickTool, zoomInTo } from "./ui.ts";

const TIMEOUT_MS = 30_000;
const FAST_SPEED = 288;

function findOnPath(name: string): string {
  for (const dir of (process.env.PATH ?? "").split(":")) {
    const candidate = join(dir, name);
    try {
      accessSync(candidate, constants.X_OK);
      return candidate;
    } catch {}
  }
  throw new Error(`${name} が PATH にない。mise install で入れる`);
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

const failures: string[] = [];
function check(ok: boolean, label: string): void {
  console.log(`${ok ? "ok" : "NG"}: ${label}`);
  if (!ok) {
    failures.push(label);
  }
}

// 引数で URL を渡すと、preview を立てずにその URL を開く。開発サーバーを確かめるときに使う
const givenUrl = process.argv[2];
const server =
  givenUrl === undefined
    ? await preview({
        root: fileURLToPath(new URL("..", import.meta.url)),
        logLevel: "warn",
        preview: { host: "127.0.0.1", port: 0 },
      })
    : undefined;
const url = givenUrl ?? server?.resolvedUrls?.local[0];
if (url === undefined) {
  throw new Error("preview の URL が分からない");
}
// 上の帯：日時、お金と収支、人口、速度はたたんでも見え、たためる欄は閉じて始まり、開閉が覚えられる。
// 収支の欄はお金を押して開く。幅 1280 と 500 で、帯と欄が地図の広い範囲を覆わないことも見る
async function checkHudPanel(page: Page, at: string): Promise<void> {
  await page.goto(at);
  await page.locator("#status[data-state=running]").waitFor({ timeout: TIMEOUT_MS });
  const hud = page.locator("#hud");
  await hud.and(page.locator("[data-tick]")).waitFor({ timeout: TIMEOUT_MS });
  // 選んだ主題図はブラウザに覚えさせ、読み直しても同じ主題図になる
  const activeTheme = () => page.locator("#layers").getAttribute("data-active");
  check((await activeTheme()) === "traffic", "初めて開いたときは、主題図に交通を選んでいる");
  for (const theme of ["water", "demand", "none", "traffic"]) {
    await chooseLayer(page, theme);
    await page.keyboard.press("Escape");
    await page.reload();
    await page.locator("#status[data-state=running]").waitFor({ timeout: TIMEOUT_MS });
    check(
      (await activeTheme()) === theme &&
        (await page
          .locator(`#layers button[data-layer="${theme}"]`)
          .getAttribute("aria-pressed")) === "true" &&
        (await page.locator("#theme-legend").isVisible()) === (theme !== "none"),
      `主題図に ${theme} を選ぶと覚えられ、読み直しても ${theme} のまま（${await activeTheme()}）`,
    );
  }
  const details = page.locator("#hud-details");
  const toggle = page.locator("#hud-toggle");
  const finance = page.locator("#finance");
  const financeToggle = page.locator("#finance-toggle");
  check(
    (await hud.isVisible()) &&
      (await page.locator("#pause").isVisible()) &&
      (await page.locator("#hud-population").isVisible()) &&
      !(await details.isVisible()) &&
      !(await finance.isVisible()),
    "日時、お金、人口、速度の帯は見え、たためる欄と収支の欄は閉じて始まる",
  );
  const speedLabels = await page.locator("#speeds button[data-speed]").allTextContents();
  check(
    speedLabels.join(",") === "1 倍,6 倍,48 倍" &&
      (await page.locator('#speeds button[data-speed="1"]').getAttribute("aria-pressed")) ===
        "true",
    `帯の速度は 1、6、48 倍で、いまの速度が押した状態で出る（${speedLabels.join(",")}）`,
  );
  const covered = async () =>
    page.evaluate(() => {
      const r = document.querySelector("#overlay")?.getBoundingClientRect();
      return r === undefined ? 0 : r.width * r.height;
    });
  const closedArea = await covered();
  await toggle.click();
  check(
    (await details.isVisible()) &&
      (await page.locator("#city-numbers").isVisible()) &&
      (await page.locator("#demand").isVisible()) &&
      (await page.locator("#overview").isVisible()) &&
      (await page.locator('#controls button[data-speed="288"]').isVisible()) &&
      (await page.locator("#save-open").isVisible()),
    "「⋯」を押すと、建物、電気と水道、需要、人口と幸福度、ほかの速度と保存が出る",
  );
  await page.reload();
  await page.locator("#status[data-state=running]").waitFor({ timeout: TIMEOUT_MS });
  check(await details.isVisible(), "開いたことが覚えられ、読み直しても開いている");
  await toggle.click();
  await page.reload();
  await page.locator("#status[data-state=running]").waitFor({ timeout: TIMEOUT_MS });
  check(!(await details.isVisible()), "閉じたことが覚えられ、読み直しても閉じている");
  const size = page.viewportSize() ?? { width: 1280, height: 720 };
  const share = closedArea / (size.width * size.height);
  check(share < 0.06, `たたんだ帯が覆う広さは画面の 6% に満たない（${(share * 100).toFixed(1)}%）`);

  // お金を押すと収支の欄が開き、もう一度押すか、欄の外を押すか、Esc で閉じる
  await financeToggle.click();
  check(
    (await finance.isVisible()) &&
      (await financeToggle.getAttribute("aria-expanded")) === "true" &&
      (await page.locator("#finance .finance-net").isVisible()),
    "お金を押すと収支の欄が開く",
  );
  check(
    await page.getByText("鉄道の維持費").isVisible(),
    "鉄道がなくても、収支の欄に鉄道の維持費の行が出ている（欄の縦の余裕は、重なりの確かめが見る）",
  );
  await financeToggle.click();
  check(!(await finance.isVisible()), "お金をもう一度押すと収支の欄が閉じる");
  await financeToggle.click();
  await page.mouse.click(size.width / 2, size.height / 2);
  check(!(await finance.isVisible()), "欄の外（地図）を押すと収支の欄が閉じる");
  await financeToggle.click();
  await page.keyboard.press("Escape");
  check(!(await finance.isVisible()), "Esc で収支の欄が閉じる");

  // どの幅でも、帯と地図の部品のボタンは覆われず、帯と欄、知らせ、右上と四隅の部品が重ならない。
  // 欄は、詳細を開いたときと、収支を開いたときに分けて見る
  const showInspector = (visible: boolean) =>
    page.evaluate((on) => {
      const el = document.querySelector<HTMLElement>("#inspector");
      if (el === null) {
        return;
      }
      el.hidden = !on;
      const title = el.querySelector("[data-inspector-title]");
      const rows = el.querySelector("[data-inspector-rows]");
      if (on && title !== null && rows !== null) {
        title.textContent = "確かめ用の建物";
        rows.innerHTML = "<dt>人口</dt><dd>4</dd><dt>電気</dt><dd>届いている</dd>";
      }
    }, visible);
  const roadToggle = page.locator('button[data-menu="road"]');
  const zoneToggle = page.locator('button[data-menu="zone"]');
  const layerToggle = page.locator("#layers-open");
  const states: { open: () => Promise<void>; close: () => Promise<void> }[] = [
    { open: () => toggle.click(), close: () => toggle.click() },
    { open: () => financeToggle.click(), close: () => financeToggle.click() },
    // 道具の 2 段目とレイヤーのパネルは、開いているあいだ隅の部品と重ならない
    { open: () => roadToggle.click(), close: () => page.keyboard.press("Escape") },
    { open: () => zoneToggle.click(), close: () => page.keyboard.press("Escape") },
    // 信号の 2 段目には、横断歩道を外す、戻す道具も入るので、いちばん幅が広い
    {
      open: () => page.locator('button[data-menu="signal"]').click(),
      close: () => page.keyboard.press("Escape"),
    },
    { open: () => layerToggle.click(), close: () => page.keyboard.press("Escape") },
    // 通知センターの一覧は、開いているあいだ帯や隅の部品と重ならない
    {
      open: () => page.locator("#notice-bell").click(),
      close: () => page.keyboard.press("Escape"),
    },
    // 一覧は、検査の欄や詳細の欄を開いたままでも、それらと重ならない（狭い幅では隠す）
    {
      open: async () => {
        await showInspector(true);
        await page.locator("#notice-bell").click();
      },
      close: async () => {
        await page.keyboard.press("Escape");
        await showInspector(false);
      },
    },
    {
      open: async () => {
        await toggle.click();
        await page.locator("#notice-bell").click();
      },
      close: async () => {
        await page.keyboard.press("Escape");
        await toggle.click();
      },
    },
    // 建物の情報は、詳細や収支を開いたときも含めて、ほかの欄と重ならない
    { open: () => showInspector(true), close: () => showInspector(false) },
    {
      open: async () => {
        await toggle.click();
        await showInspector(true);
      },
      close: async () => {
        await showInspector(false);
        await toggle.click();
      },
    },
    {
      open: async () => {
        await financeToggle.click();
        await showInspector(true);
      },
      close: async () => {
        await showInspector(false);
        await financeToggle.click();
      },
    },
  ];
  for (const [index, { open, close }] of states.entries()) {
    await open();
    for (const width of [1280, 1000, 900, 860, 780, 640, 500, 390, 360]) {
      await page.setViewportSize({ width, height: 800 });
      // 帯と欄の並びは CSS だけで決まる。ResizeObserver の知らせも含めて、2 枠描くまで待てば並び終わっている
      await afterFrames(page);
      const layout = await page.evaluate(() => {
        const notice = document.querySelector<HTMLElement>("#save-notice");
        if (notice !== null) {
          notice.textContent = "確かめ用の知らせ";
          notice.hidden = false;
        }
        // 通知センターの一覧は、知らせが 3 つ並んだ大きさで見る
        const noticeList = document.querySelector<HTMLElement>("#notice-list");
        if (noticeList !== null && noticeList.children.length === 0) {
          for (let i = 0; i < 3; i++) {
            const li = document.createElement("li");
            li.className = "notice-item";
            li.innerHTML =
              "<strong>電気の余裕がなく、新築が止まっている区画がある（住宅 4・商業 2 間口）</strong><div>発電所を置くか、発電所のある道路網につなぐ</div><div class='notice-actions'><button type='button' class='chip'>止まっている区画へ移る（押すたびに次の道路網）</button><button type='button' class='chip'>閉じる</button></div>";
            noticeList.append(li);
          }
        }
        const box = (sel: string) => {
          const el = document.querySelector(sel);
          const r = el?.getBoundingClientRect();
          // hidden の部品は大きさが 0 なので、重なりの確かめから外す
          return r === undefined ||
            r.width === 0 ||
            r.height === 0 ||
            (el !== null && getComputedStyle(el).visibility === "hidden")
            ? null
            : r;
        };
        const covered = [
          ...document.querySelectorAll<HTMLElement>(
            "#hudbar button, #toolbar button, #map-controls button, #notice-bell, #feedback-open, .tool-menu button, #layer-panel button",
          ),
        ]
          .filter((b) => {
            const r = b.getBoundingClientRect();
            // 隠した部品は、押せない代わりに覆いも起こさない
            if (r.width === 0 || getComputedStyle(b).visibility === "hidden") {
              return false;
            }
            const hit = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
            return hit !== b && !b.contains(hit);
          })
          .map((b) => b.id || b.dataset.tool || b.dataset.menu || b.textContent);
        const overlaps = (a: DOMRect, b: DOMRect) =>
          a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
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
        ];
        const pairs: string[] = [];
        for (const [i, x] of parts.entries()) {
          for (const y of parts.slice(i + 1)) {
            const rx = box(x);
            const ry = box(y);
            if (rx !== null && ry !== null && overlaps(rx, ry)) {
              pairs.push(`${x}と${y}`);
            }
          }
        }
        const bar = box("#hudbar");
        return { covered, pairs, right: bar?.right ?? 0, bottom: box("#toolstack")?.bottom ?? 0 };
      });
      check(
        layout.covered.length === 0 && layout.pairs.length === 0,
        `幅 ${width}（状態 ${index}）で、帯と部品のボタンは覆われず、部品どうしが重ならない（覆われた ${layout.covered.join(",")}、重なり ${layout.pairs.join(",")}）`,
      );
      check(layout.right <= width, `幅 ${width} で帯は画面に収まる（右 ${layout.right}）`);
      check(layout.bottom <= 800, `幅 ${width} で道具の帯は画面に収まる（下 ${layout.bottom}）`);
    }
    await page.setViewportSize({ width: 1280, height: 720 });
    await close();
  }
  await page.close();
}

// 地図のラベル。起動した直後の画面には高速道路が入らないので、引きの段（倍率 4 未満で、戻る側は 3.5 未満）
// まで引いてから、高速道路の名前が、地図の上に重ねたラベルの canvas に緑の盾で出ることを確かめる
async function checkLabels(page: Page, at: string): Promise<void> {
  await page.goto(at);
  await page.locator("#status[data-state=running]").waitFor({ timeout: TIMEOUT_MS });
  const labels = page.locator("#labels");
  const zoom = async () => Number(await page.locator("#map").getAttribute("data-zoom"));
  for (let i = 0; i < 10 && (await zoom()) >= 3; i++) {
    const before = await zoom();
    await page.locator("#zoom-out").click();
    await page.waitForFunction(
      (z) => Number(document.querySelector<HTMLElement>("#map")?.dataset.zoom) < z,
      before,
    );
  }
  await labels.and(page.locator("[data-label-stage='0']")).waitFor({
    state: "attached",
    timeout: TIMEOUT_MS,
  });
  check(true, `引きの段まで引く（倍率 ${(await zoom()).toFixed(2)}）`);
  // 高速道路は開始地点から下へ延び、画面の下の道具の帯に隠れるので、地図を上へ引きずって画面の真ん中に出す
  await page.mouse.move(640, 560);
  await page.mouse.down({ button: "middle" });
  await page.mouse.move(640, 160, { steps: 8 });
  await page.mouse.up({ button: "middle" });
  await page.waitForFunction(
    () =>
      (document.querySelector<HTMLElement>("#labels")?.dataset.labels ?? "").includes("自動車道"),
    undefined,
    { timeout: TIMEOUT_MS },
  );
  // ラベルは 200ms かけて現れる
  await page.waitForTimeout(400);
  // 盾の緑（#1e7b4a）の画素を数える
  const shield = await page.evaluate(() => {
    const canvas = document.querySelector<HTMLCanvasElement>("#labels");
    const ctx = canvas?.getContext("2d");
    if (canvas === null || canvas === undefined || ctx === null || ctx === undefined) return 0;
    const data = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
    const near = (i: number, v: number) => Math.abs((data[i] ?? 0) - v) <= 6;
    let n = 0;
    for (let i = 0; i < data.length; i += 4) {
      if (data[i + 3] === 255 && near(i, 0x1e) && near(i + 1, 0x7b) && near(i + 2, 0x4a)) n++;
    }
    return n;
  });
  check(
    shield > 20,
    `高速道路の名前が緑の盾で描かれる（${await labels.getAttribute("data-labels")}、緑の画素 ${shield}）`,
  );
  await page.close();
}

// 駅と線路を道具で置き、線路が道床の色で描かれること、引く前の見積もり、取り壊しで赤く塗られるものの数を確かめる。
// 起動したばかりのページで、開始地点の真ん中の行に道路を引き、その北側に駅を置いて、駅の線路から東へ線路を引く
async function checkRail(page: Page, at: string): Promise<void> {
  await page.goto(at);
  const map = page.locator("#map");
  await page.locator("#status[data-state=running]").waitFor({ timeout: TIMEOUT_MS });
  await page.locator("#hud").and(page.locator("[data-tick]")).waitFor({ timeout: TIMEOUT_MS });
  const waitMap = (key: string, expected: string, op: "eq" | "gt") =>
    page.waitForFunction(
      ([k, v, o]) => {
        const d = document.querySelector<HTMLElement>("#map")?.dataset[k] ?? "";
        return o === "eq" ? d === v : Number(d) > Number(v);
      },
      [key, expected, op] as const,
      { timeout: TIMEOUT_MS },
    );
  await waitMap("roadSegments", "0", "gt");
  await page.locator("#pause").click();
  await zoomInTo(page, 16);
  const size = page.viewportSize() ?? { width: 1280, height: 720 };
  const d0 = await map.evaluate((el) => ({ ...(el as HTMLElement).dataset }));
  const zoom = Number(d0.zoom);
  const tileCenter = (x: number, y: number) => ({
    x: size.width / 2 + (x + 0.5 - Number(d0.cameraX)) * zoom,
    y: size.height / 2 + (y + 0.5 - Number(d0.cameraY)) * zoom,
  });
  const pixel = (p: { x: number; y: number }) =>
    map.evaluate((el, q) => {
      const canvas = el as HTMLCanvasElement;
      const gl = canvas.getContext("webgl2");
      const out = new Uint8Array(4);
      const dpr = window.devicePixelRatio;
      const [x, y] = [Math.floor(q.x * dpr), canvas.height - 1 - Math.floor(q.y * dpr)];
      gl?.readPixels(x, y, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, out);
      return [...out];
    }, p);
  const clickTile = async (x: number, y: number) => {
    const p = tileCenter(x, y);
    await page.mouse.click(p.x, p.y);
  };
  const moveTile = async (x: number, y: number) => {
    const p = tileCenter(x, y);
    await page.mouse.move(p.x, p.y, { steps: 3 });
  };
  const roads = d0.roadSegments ?? "0";
  await pickTool(page, "road-Small");
  await clickTile(12, 32);
  await clickTile(52, 32);
  await page.keyboard.press("Escape");
  await waitMap("roadSegments", roads, "gt");

  // 駅。道路の北側（敷地は x 21〜30、y 29〜31）に置けるという答えが届いてから押す
  await pickTool(page, "service-Station");
  await moveTile(30, 31);
  await waitMap("servicePlaceable", "true", "eq");
  check(true, "駅の仮の表示は、道路に面した所で置けると示す");
  // 駅まで歩く範囲の円は、中核が答える出入口から描く。出入口は道路（y = 32）の上にある
  await page.waitForFunction(
    () => (document.querySelector<HTMLElement>("#map")?.dataset.stationCatchment ?? "") !== "",
    undefined,
    { timeout: TIMEOUT_MS },
  );
  const door = (await map.getAttribute("data-station-catchment"))?.split(",").map(Number) ?? [];
  check(
    door.length === 4 && door[1] === 32 && door[2] === 0 && door[3] === 0,
    `駅の仮の表示に、出入口と徒歩圏の世帯の数が届く（${door.join(",")}）`,
  );
  await clickTile(30, 31);
  await waitMap("railStations", "0", "gt");
  check((await map.getAttribute("data-rail-stations")) === "1", "駅を置くと、駅が 1 つ描画に届く");
  await page.keyboard.press("Escape");

  // 線路。駅の線路の東の端（30, 30）から東へ 10 マス引く。道路と同じく、始点を押して終点まで動かすと見積もりが出る
  await pickTool(page, "rail");
  await clickTile(30, 30);
  await moveTile(40, 30);
  await waitMap("railPlaceable", "true", "eq");
  const cost = Number(await map.getAttribute("data-preview-cost"));
  check(cost > 0, `線路を引く前に建設費の見積もりが出る（${cost}）`);
  const tracks = Number((await map.getAttribute("data-rail-tracks")) ?? "0");
  await clickTile(40, 30);
  await waitMap("railTracks", String(tracks), "gt");
  await page.keyboard.press("Escape");

  // 道路に沿う線路は、引けないものとして示す（道路の区間の途中を横切る線路は踏切になる）
  await clickTile(42, 32);
  await moveTile(48, 32);
  await waitMap("railPlaceable", "false", "eq");
  check(true, "道路に沿う線路は、引けないものとして示す");
  await page.keyboard.press("Escape");

  // 線路のマスの真ん中（上りと下りの線路の中心線）は、寄りの段では道床の色（#d8d3c7）で描かれる
  await pickTool(page, "none");
  await page.waitForTimeout(300);
  const bed = await pixel(tileCenter(35, 30));
  const near = (a: number[], b: number[]) => b.every((v, i) => Math.abs((a[i] ?? 0) - v) <= 6);
  check(near(bed, [0xd8, 0xd3, 0xc7]), `寄りの段で線路は道床の色で描かれる（${bed.join(", ")}）`);

  // 取り壊しは、消える線路と駅を数える
  await pickTool(page, "bulldoze");
  const [a, b] = [tileCenter(20, 28), tileCenter(36, 31)];
  await page.mouse.move(a.x, a.y);
  await page.mouse.down();
  await page.mouse.move(b.x, b.y, { steps: 4 });
  await waitMap("bulldozeStations", "0", "gt");
  const railTiles = Number(await map.getAttribute("data-bulldoze-rail-tiles"));
  check(railTiles > 0, `取り壊しの見積もりに、消える線路のマスが入る（${railTiles} マス）`);
  await page.mouse.up();
  await waitMap("railStations", "0", "eq");
  check(true, "取り壊すと、駅が描画から消える");
  await page.close();
}

// 開発用の道具で歩く人を出し、描かれること、時間を進めると動くこと、着くと消えることを確かめる。
// 起動したばかりのページで、開始地点の真ん中の行に道路を引き、その左寄りと右寄りのマスのあいだに出す
async function checkDevWalks(page: Page, at: string): Promise<void> {
  await page.goto(at);
  const map = page.locator("#map");
  const hud = page.locator("#hud");
  await page.locator("#status[data-state=running]").waitFor({ timeout: TIMEOUT_MS });
  await hud.and(page.locator("[data-tick]")).waitFor({ timeout: TIMEOUT_MS });
  const waitMap = (key: string, expected: string, op: "eq" | "gt" | "ne") =>
    page.waitForFunction(
      ([k, v, o]) => {
        const d = document.querySelector<HTMLElement>("#map")?.dataset[k] ?? "";
        return o === "eq" ? d === v : o === "gt" ? Number(d) > Number(v) : d !== v;
      },
      [key, expected, op] as const,
      { timeout: TIMEOUT_MS },
    );
  const setSpeed = async (speed: number) => {
    await pickSpeed(page, speed);
    await hud.and(page.locator(`[data-speed="${speed}"]`)).waitFor({ timeout: TIMEOUT_MS });
  };
  const pause = async (paused: boolean) => {
    await page.locator("#pause").click();
    await hud.and(page.locator(`[data-paused=${paused}]`)).waitFor({ timeout: TIMEOUT_MS });
  };
  // 外部接続の高速道路が届いてから、引く前の区間の数を読む
  await waitMap("roadSegments", "0", "gt");
  // 歩く人は寄りの段でだけ描くので、濃さがそろう倍率まで寄ってから引く
  await zoomInTo(page, 16);
  const size = page.viewportSize() ?? { width: 1280, height: 720 };
  const d0 = await map.evaluate((el) => ({ ...(el as HTMLElement).dataset }));
  const zoom = Number(d0.zoom);
  const tileCenter = (x: number, y: number) => ({
    x: size.width / 2 + (x + 0.5 - Number(d0.cameraX)) * zoom,
    y: size.height / 2 + (y + 0.5 - Number(d0.cameraY)) * zoom,
  });
  const pixel = (p: { x: number; y: number }) =>
    map.evaluate((el, q) => {
      const canvas = el as HTMLCanvasElement;
      const gl = canvas.getContext("webgl2");
      const out = new Uint8Array(4);
      const dpr = window.devicePixelRatio;
      const [x, y] = [Math.floor(q.x * dpr), canvas.height - 1 - Math.floor(q.y * dpr)];
      gl?.readPixels(x, y, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, out);
      return [...out];
    }, p);

  await setSpeed(1);
  await pause(true);
  const segments = d0.roadSegments ?? "0";
  await pickTool(page, "road-Small");
  const [from, to] = [tileCenter(12, 32), tileCenter(52, 32)];
  await page.mouse.click(from.x, from.y);
  await page.mouse.click(to.x, to.y);
  await page.keyboard.press("Escape");
  await waitMap("roadSegments", segments, "gt");
  await page.waitForTimeout(100);
  const walkFrom = tileCenter(14, 32);
  const walkTo = tileCenter(50, 32);
  // 歩く人は歩道の上にいる。小さい道路の歩道は中心線から 0.26 マス、東へ歩く人の右（画面の下）にある
  const sidewalk = { x: walkFrom.x, y: walkFrom.y + 0.26 * zoom };
  const roadColor = await pixel(sidewalk);
  await page.locator('button[data-tool="dev-walks"]').click();
  await page.mouse.click(walkFrom.x, walkFrom.y);
  await page.mouse.click(walkTo.x, walkTo.y);
  await waitMap("devWalks", "0", "gt");
  await waitMap("drawnMovers", "0", "gt");
  const spawned = await map.evaluate((el) => ({ ...(el as HTMLElement).dataset }));
  const walkerColor = await pixel(sidewalk);
  // 歩く人は明るい歩道の上で赤紫の丸に描くので、明るさではなく色の違いで見る
  const difference = walkerColor.reduce((sum, v, i) => sum + Math.abs(v - (roadColor[i] ?? 0)), 0);
  check(
    difference > 150,
    `歩く人を出すと移動体の点が描かれる（${spawned.drawnMovers} 人、${roadColor.join(", ")} → ${walkerColor.join(", ")}）`,
  );
  await pause(false);
  await waitMap("firstMover", spawned.firstMover ?? "", "ne");
  const moved = await map.getAttribute("data-first-mover");
  check(true, `時間を進めると移動体の位置が変わる（${spawned.firstMover} → ${moved}）`);
  // 補間そのものは Vitest（mover-interpolation.test.ts）で確かめる。ここでは、画面に補間が効いていることだけを見る。
  // tick が変わらない続きの 2 枠のあいだで位置が変わっていれば、tick に頼らず補間で動いている。
  // 枠の回数や間隔には頼らず、見つかるまで待つ。寄りの段は描画が重く、CI では 1 枠のあいだに tick が
  // 進みきって同じ tick の枠が続かないことがあるので、等速（1 tick が 200ms）で見る
  await setSpeed(1);
  const interpolated = await page.evaluate(
    (timeoutMs) =>
      new Promise<boolean>((resolve) => {
        const end = performance.now() + timeoutMs;
        let last: { tick: string; position: string } | null = null;
        const step = () => {
          const tick = document.querySelector<HTMLElement>("#hud")?.dataset.tick ?? "";
          const position = document.querySelector<HTMLElement>("#map")?.dataset.firstMover ?? "";
          if (last !== null && last.tick === tick && last.position !== position) {
            resolve(true);
            return;
          }
          last = { tick, position };
          if (performance.now() < end) {
            requestAnimationFrame(step);
          } else {
            resolve(false);
          }
        };
        requestAnimationFrame(step);
      }),
    TIMEOUT_MS,
  );
  check(
    interpolated,
    "移動体は 1 tick のあいだにも少しずつ動く（tick が同じ枠の間で位置が変わる）",
  );
  check(
    await page.locator("#dev-flag").isVisible(),
    "開発用の道具を使うと、再現できないことの印が出る",
  );
  // 最高速で着くまで進めたあと、等速に戻しても描かれないことで、送られなくなったのではなく着いて消えたと分かる
  await setSpeed(FAST_SPEED);
  await waitMap("drawnMovers", "0", "eq");
  await setSpeed(1);
  const tickAtNormal = Number(await hud.getAttribute("data-tick"));
  await page.waitForFunction(
    (t) => Number(document.querySelector<HTMLElement>("#hud")?.dataset.tick) > t + 10,
    tickAtNormal,
    { timeout: TIMEOUT_MS },
  );
  check(
    (await map.getAttribute("data-drawn-movers")) === "0",
    "行き先に着いた移動体は消え、等速に戻しても描かれない",
  );
}

const browser = await chromium.launch({ executablePath: findOnPath("chrome-headless-shell") });

try {
  await checkHudPanel(await browser.newPage(), url);
  await checkDevWalks(await browser.newPage(), url);
  await checkRail(await browser.newPage(), url);
  await checkLabels(await browser.newPage(), url);
} finally {
  await browser.close();
  await server?.close();
}

if (failures.length > 0) {
  console.error(`test:wasm は ${failures.length} 件失敗した`);
  process.exit(1);
}
