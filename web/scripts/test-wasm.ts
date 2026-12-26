// ビルドしたページを vite preview で配信し、ヘッドレスの Chrome で開く。
// preview を使うのは、本番と同じくビルドしたものを COOP/COEP のヘッダーつきで配信して確かめるためである。
// スレッドつきの WASM が Worker で動き、正しい和を返すかを確かめる。
// 三重バッファから読んだ時計が実時間に合わせて進み、速度と一時停止のボタンに従うかも確かめる。
// チャンクが Worker から届いて描かれること、ドラッグとホイールでカメラが動くことも確かめる。
// 道路の道具で道路を引くと描かれて所持金が減ること、断られると理由が出ること、ブルドーザで消せることも確かめる。
// 電気のデータレイヤーで、届いていない建物と届いている建物が色分けされることも確かめる。
// フィードバックを送ると、保存した記録を chizu-cli で再生して同じ状態ハッシュになることも確かめる。
// Chrome は mise の tools で入れた chrome-headless-shell を PATH から探す。

import { accessSync, constants, existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium, type Page } from "playwright-core";
import { preview } from "vite";
import { stageWeights } from "../src/map/stages.ts";
import { chizuCli } from "./cli.ts";
import { chooseLayer, pickSpeed, pickTool, zoomInTo } from "./ui.ts";

const TIMEOUT_MS = 30_000;
const MIN_THREADS = 2;
const TICKS_PER_SECOND = 5;
const FAST_SPEED = 288;
// chizu-core の clock.rs と world.rs の値
const TICKS_PER_DAY = 7_200;
const GAME_SECONDS_PER_TICK = 12;
const INITIAL_MONEY = 500_000;
// web/src/map/camera.ts の値
// 買った土地の地面の色（docs/map-style.md の色の表）
const GROUND_HEX = "#f4f2ec";

/** 色の表の 2 つの値（`#rrggbb`）を、b を t の割合で重ねた色にする。 */
function mixHex(a: string, b: string, t: number): string {
  const ch = (code: string, at: number) => Number.parseInt(code.slice(at, at + 2), 16);
  return `#${[1, 3, 5]
    .map((at) =>
      Math.round(ch(a, at) * (1 - t) + ch(b, at) * t)
        .toString(16)
        .padStart(2, "0"),
    )
    .join("")}`;
}
// 地面に買える土地の仮の表示（#1a73e8 の 10%）が重なった色
const GROUND_ON_HINT_HEX = "#dee5ec";
const MIN_ZOOM = 1;
const MAX_ZOOM = 128;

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

// 引数でグループの名前を渡すと、そのグループだけを確かめる。渡さなければすべて確かめる。
// グループは互いに別のページで動くので、別々のプロセスで回せる
const GROUPS = ["city", "screen", "trains"] as const;
type Group = (typeof GROUPS)[number];
const isGroup = (arg: string): arg is Group => GROUPS.some((g) => g === arg);
// 引数で URL を渡すと、preview を立てずにその URL を開く。開発サーバーを確かめるときに使う
const isUrl = (arg: string) => /^https?:/.test(arg);
const args = process.argv.slice(2);
const unknown = args.filter((arg) => !isGroup(arg) && !isUrl(arg));
if (unknown.length > 0) {
  throw new Error(`知らない引数：${unknown.join(" ")}（グループは ${GROUPS.join("、")}）`);
}
const givenUrl = args.find(isUrl);
const groups = args.filter(isGroup);
const runs = (group: Group) => groups.length === 0 || groups.includes(group);
// フィードバックは一時ディレクトリに書かせる。preview はこの値を読んでから立ち上がる
const feedbackDir = mkdtempSync(join(tmpdir(), "chizu-feedback-"));
process.env.CHIZU_FEEDBACK_DIR = feedbackDir;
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

// 駅 2 つを線路で結び、路線の道具で路線を引いて本数を決め、列車が描かれて走ることを確かめる。
// CHIZU_SHOT_DIR を指すと、引き、標準、寄りの画像と、路線の道具の画像をそこへ書く。
async function checkTrains(page: Page, at: string): Promise<void> {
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
  const clickTile = async (x: number, y: number) => {
    const p = tileCenter(x, y);
    await page.mouse.click(p.x, p.y);
  };
  const moveTile = async (x: number, y: number) => {
    const p = tileCenter(x, y);
    await page.mouse.move(p.x, p.y, { steps: 3 });
  };
  const shot = async (name: string) => {
    const dir = process.env.CHIZU_SHOT_DIR;
    if (dir !== undefined) {
      await page.screenshot({ path: `${dir}/${name}.png` });
    }
  };
  const roads = d0.roadSegments ?? "0";
  await pickTool(page, "road-Small");
  await clickTile(8, 32);
  await clickTile(56, 32);
  await page.keyboard.press("Escape");
  await waitMap("roadSegments", roads, "gt");
  // 駅 2 つ（敷地は x 21〜30 と x 41〜50、駅の線路は y = 30）と、そのあいだの線路
  for (const x of [30, 50]) {
    await pickTool(page, "service-Station");
    await moveTile(x, 31);
    await waitMap("servicePlaceable", "true", "eq");
    const before = Number((await map.getAttribute("data-rail-stations")) ?? "0");
    await clickTile(x, 31);
    await waitMap("railStations", String(before), "gt");
    await page.keyboard.press("Escape");
  }
  await pickTool(page, "rail");
  await clickTile(30, 30);
  await moveTile(41, 30);
  await waitMap("railPlaceable", "true", "eq");
  const tracks = Number((await map.getAttribute("data-rail-tracks")) ?? "0");
  await clickTile(41, 30);
  await waitMap("railTracks", String(tracks), "gt");
  await page.keyboard.press("Escape");

  // 描画の重さ。倍率ごとに、地図全体と列車を描く JS の時間（ms、均した値）を読む。CHIZU_DRAW_COST を立てたときだけ出す
  const measureCost = async (label: string) => {
    if (process.env.CHIZU_DRAW_COST === undefined) return;
    // map-style.md の決まりどおり、引き、標準、寄り、細部の上限（128）の 4 つの段を測る
    // 最後は 16 に戻り、あとの確かめが使う倍率に近いところで終える
    for (const target of [MAX_ZOOM, 2, 6, 16]) {
      if (target === MAX_ZOOM) {
        await zoomInTo(page, MAX_ZOOM);
      } else {
        while (Math.abs(Number(await map.getAttribute("data-zoom")) - target) > target * 0.3) {
          const now = Number(await map.getAttribute("data-zoom"));
          await page.locator(now > target ? "#zoom-out" : "#zoom-in").click();
          await page.waitForTimeout(150);
        }
      }
      await page.waitForTimeout(2500);
      const d = await map.evaluate((el) => ({ ...(el as HTMLElement).dataset }));
      console.log(
        `描画の重さ ${label} 倍率 ${Number(d.zoom).toFixed(1)}：地図 ${d.mapDrawMs} ms、列車 ${d.trainDrawMs} ms（${d.drawnTrainCars} 両）`,
      );
    }
    await zoomInTo(page, 16);
  };

  await measureCost("路線なし");
  await zoomInTo(page, 16);
  // 路線の道具。駅を 2 つ押すと路線ができ、一覧に出る。まだ本数は 0 なので列車はいない
  await pickTool(page, "line");
  await clickTile(25, 30);
  await moveTile(45, 30);
  await shot("line-tool");
  await clickTile(45, 30);
  await waitMap("railLines", "0", "gt");
  check((await map.getAttribute("data-rail-lines")) === "1", "駅を 2 つ押すと路線が 1 本できる");
  check((await map.getAttribute("data-drawn-train-cars")) === "0", "本数が 0 の路線に列車はいない");
  const row = page.locator("#line-list li");
  await row.first().waitFor({ timeout: TIMEOUT_MS });
  check(
    (await row.first().getAttribute("data-trains")) === "0",
    "一覧に、できた路線と本数 0 が出る",
  );
  await page.keyboard.press("Escape");

  await measureCost("列車なし");
  await zoomInTo(page, 16);
  // 本数を 1 つ上げ、時間を進めると、4 両の列車が描かれて動く
  await page.locator('#line-list button[aria-label$="の本数を増やす"]').first().click();
  await page.waitForFunction(
    () => document.querySelector("#line-list li")?.getAttribute("data-trains") === "1",
    undefined,
    { timeout: TIMEOUT_MS },
  );
  check(true, "＋を押すと本数が 1 になる");
  await page.locator("#pause").click();
  await pickSpeed(page, 6);
  await waitMap("drawnTrainCars", "0", "gt");
  check((await map.getAttribute("data-drawn-train-cars")) === "4", "列車は 4 両で描かれる");
  const first = await map.getAttribute("data-first-train-car");
  await page.waitForFunction(
    (p) => document.querySelector<HTMLElement>("#map")?.dataset.firstTrainCar !== p,
    first,
    { timeout: TIMEOUT_MS },
  );
  check(true, "列車の位置が時間とともに変わる");
  await measureCost("列車 1 本");
  await zoomInTo(page, 16);
  await page.locator("#pause").click();
  await page.keyboard.press("Escape");
  await shot("train-close");

  // 主題図「公共交通」。下の地図を薄め、駅の徒歩圏の円と路線と駅を重ねる。駅ごとの数は Worker から届く
  await chooseLayer(page, "transit");
  await page.keyboard.press("Escape");
  check(
    (await page.locator("#layers").getAttribute("data-active")) === "transit",
    "主題図に公共交通を選べる",
  );
  check((await page.locator("#theme-legend li").count()) === 4, "公共交通の凡例に 4 項目が出る");
  await page.waitForFunction(
    () => (document.querySelector<HTMLElement>("#map")?.dataset.railStats ?? "") !== "",
    undefined,
    { timeout: TIMEOUT_MS },
  );
  const stats = (await map.getAttribute("data-rail-stats"))?.split(",") ?? [];
  check(stats.length === 2, `駅ごとの数が 2 駅ぶん届く（${stats.join(" ")}）`);
  await page.waitForTimeout(500);
  await shot("transit-close");
  await measureCost("公共交通の主題図");
  await zoomInTo(page, 16);
  // 駅を「見る」の道具で押すと、検査の欄に駅の様子が出る
  await pickTool(page, "none");
  await clickTile(25, 30);
  await page.locator("#inspector[data-title]").waitFor({ timeout: TIMEOUT_MS });
  check(
    (await page.locator("#inspector").getAttribute("data-title")) === "駅",
    "駅を押すと、検査の欄に駅の様子が出る",
  );
  const rows = (await page.locator("#inspector dt").allTextContents()).join("|");
  check(
    rows.includes("待っている人") && rows.includes("徒歩圏の世帯") && rows.includes("止まる路線"),
    `駅の検査の欄に、待っている人、徒歩圏の世帯、止まる路線が並ぶ（${rows}）`,
  );
  await shot("station-inspector");
  await page.keyboard.press("Escape");

  // 道路の道具は、線路を横切る道路の見積もりに、踏切ができることを足す（y = 30 の線路と y = 32 の道路を横切る）
  await pickTool(page, "road-Small");
  await clickTile(35, 24);
  await moveTile(35, 40);
  await waitMap("roadCrossings", "0", "gt");
  check(
    (await map.getAttribute("data-road-crossings")) === "1",
    "線路を横切る道路の見積もりに、踏切が 1 つできると出る",
  );
  // 直前の結果の札が見積もりに重ならないよう、消えるのを待つ
  await page.waitForTimeout(6000);
  await shot("road-crossing-estimate");
  await page.keyboard.press("Escape");
  await pickTool(page, "none");

  // 家のない街なので、乗る人は 0 のまま。3 日たつと、乗る人のいない駅を通知センターが知らせる
  await page.locator("#pause").click();
  await pickSpeed(page, 288);
  await page.waitForFunction(
    () => document.querySelector('#notice-list li[data-notice="rail-unused"]') !== null,
    undefined,
    { timeout: 120_000 },
  );
  check(true, "3 日乗る人のいない駅を、通知センターが知らせる");
  await page.locator("#notice-bell").click();
  await page.waitForTimeout(300);
  await shot("rail-unused-notice");
  await page.keyboard.press("Escape");
  await page.locator("#pause").click();
  await chooseLayer(page, "traffic");
  await page.keyboard.press("Escape");
  for (const [name, target] of [
    ["train-standard", 6],
    ["train-far", 2],
  ] as const) {
    while (Number(await map.getAttribute("data-zoom")) > target) {
      const before = Number(await map.getAttribute("data-zoom"));
      await page.locator("#zoom-out").click();
      await page.waitForFunction(
        (z) => Number(document.querySelector<HTMLElement>("#map")?.dataset.zoom) < z,
        before,
      );
    }
    await shot(name);
  }
  await page.close();
}

// 線路を道路が横切って踏切ができ、列車が近づくと閉じて、遮断機の棒と警報灯の赤が描かれ、通り過ぎると開いて赤が消えることを確かめる。
// 閉じている踏切は列車と同じ三重バッファの枠で届くので、描かれる赤は列車の位置と同じ tick のものである。
// CHIZU_SHOT_DIR を指すと、開いているときと閉じているときの、寄りと細部の画像をそこへ書く。
async function checkCrossings(page: Page, at: string): Promise<void> {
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
  const tileCenter = (x: number, y: number) => ({
    x: size.width / 2 + (x + 0.5 - Number(d0.cameraX)) * Number(d0.zoom),
    y: size.height / 2 + (y + 0.5 - Number(d0.cameraY)) * Number(d0.zoom),
  });
  const clickTile = async (x: number, y: number) => {
    const p = tileCenter(x, y);
    await page.mouse.click(p.x, p.y);
  };
  const moveTile = async (x: number, y: number) => {
    const p = tileCenter(x, y);
    await page.mouse.move(p.x, p.y, { steps: 3 });
  };
  const shot = async (name: string) => {
    const dir = process.env.CHIZU_SHOT_DIR;
    if (dir !== undefined) {
      await page.screenshot({ path: `${dir}/${name}.png` });
    }
  };
  // 駅 2 つ（敷地は x 21〜30 と x 41〜50、駅の線路は y = 30）の道路は、x 31〜39 を空けて 2 本に分ける
  const roads = d0.roadSegments ?? "0";
  for (const [x0, x1] of [
    [8, 31],
    [40, 56],
  ] as const) {
    await pickTool(page, "road-Small");
    await clickTile(x0, 32);
    await clickTile(x1, 32);
    await page.keyboard.press("Escape");
  }
  await waitMap("roadSegments", roads, "gt");
  for (const x of [30, 50]) {
    await pickTool(page, "service-Station");
    await moveTile(x, 31);
    await waitMap("servicePlaceable", "true", "eq");
    const before = Number((await map.getAttribute("data-rail-stations")) ?? "0");
    await clickTile(x, 31);
    await waitMap("railStations", String(before), "gt");
    await page.keyboard.press("Escape");
  }
  await pickTool(page, "rail");
  await clickTile(30, 30);
  await moveTile(41, 30);
  await waitMap("railPlaceable", "true", "eq");
  const tracks = Number((await map.getAttribute("data-rail-tracks")) ?? "0");
  await clickTile(41, 30);
  await waitMap("railTracks", String(tracks), "gt");
  await page.keyboard.press("Escape");
  // 路線を引いて列車を 1 本走らせる
  await pickTool(page, "line");
  await clickTile(25, 30);
  await moveTile(45, 30);
  await clickTile(45, 30);
  await waitMap("railLines", "0", "gt");
  await page.keyboard.press("Escape");
  await page.locator('#line-list button[aria-label$="の本数を増やす"]').first().click();
  await page.waitForFunction(
    () => document.querySelector("#line-list li")?.getAttribute("data-trains") === "1",
    undefined,
    { timeout: TIMEOUT_MS },
  );
  // 縦の道路で線路を横切る。踏切は、道路のノードから 2 マス以上離す
  const before = Number((await map.getAttribute("data-rail-crossings")) ?? "0");
  check(before === 0, "踏切はまだない");
  await pickTool(page, "road-Small");
  await clickTile(36, 26);
  await clickTile(36, 36);
  await page.keyboard.press("Escape");
  await waitMap("railCrossings", "0", "gt");
  check(
    (await map.getAttribute("data-rail-crossings")) === "1",
    "道路で線路を横切ると、踏切が 1 つ描画に届く",
  );
  await pickTool(page, "none");

  // 描画の重さ。倍率ごとに、地図全体を描く JS の時間（ms、均した値）を読む。CHIZU_DRAW_COST を立てたときだけ出す。
  // map-style.md の決まりどおり、引き、標準、寄り、細部の上限（128）の 4 つの段を測る
  if (process.env.CHIZU_DRAW_COST !== undefined) {
    for (const target of [MAX_ZOOM, 2, 6, 20]) {
      if (target === MAX_ZOOM) {
        await zoomInTo(page, MAX_ZOOM);
      } else {
        while (Math.abs(Number(await map.getAttribute("data-zoom")) - target) > target * 0.3) {
          const now = Number(await map.getAttribute("data-zoom"));
          await page.locator(now > target ? "#zoom-out" : "#zoom-in").click();
          await page.waitForTimeout(150);
        }
      }
      await page.waitForTimeout(2500);
      const d = await map.evaluate((el) => ({ ...(el as HTMLElement).dataset }));
      console.log(`描画の重さ 踏切 倍率 ${Number(d.zoom).toFixed(1)}：地図 ${d.mapDrawMs} ms`);
    }
    await zoomInTo(page, 16);
  }

  // 踏切の遮断機の棒の真ん中あたり（小の道路: 縦の道路の西側の車線）。棒と警報灯の赤（#ea4335）の画素を数える
  const redAround = (cx: number, cy: number, zoom: number) =>
    map.evaluate(
      (el, q) => {
        const canvas = el as HTMLCanvasElement;
        const gl = canvas.getContext("webgl2");
        const dpr = window.devicePixelRatio;
        const w = Math.ceil(q.r * 2 * dpr);
        const [x, y] = [
          Math.floor((q.cx - q.r) * dpr),
          canvas.height - Math.floor((q.cy + q.r) * dpr) - 1,
        ];
        const out = new Uint8Array(w * w * 4);
        gl?.readPixels(x, y, w, w, gl.RGBA, gl.UNSIGNED_BYTE, out);
        let n = 0;
        for (let i = 0; i < out.length; i += 4) {
          if (
            Math.abs((out[i] ?? 0) - 0xea) <= 24 &&
            Math.abs((out[i + 1] ?? 0) - 0x43) <= 24 &&
            Math.abs((out[i + 2] ?? 0) - 0x35) <= 24
          ) {
            n++;
          }
        }
        return n;
      },
      { cx, cy, r: Math.max(8, 0.35 * zoom) },
    );
  // 踏切のマス (36, 30) の中心から、道路に沿って 1 マスの半分、直角に 1 マスの 3 割ほどのあたり
  const around = async () => {
    const d = await map.evaluate((el) => ({ ...(el as HTMLElement).dataset }));
    const z = Number(d.zoom);
    return {
      z,
      x: size.width / 2 + (36.5 - Number(d.cameraX)) * z,
      y: size.height / 2 + (30.5 - Number(d.cameraY)) * z,
    };
  };

  // 開いているあいだは赤がない。列車は止まっているので、閉じる前の画像を撮る
  check(
    (await map.getAttribute("data-closed-crossings")) === "0",
    "列車が来ていないあいだ、踏切は開いている",
  );
  let p = await around();
  check(
    (await redAround(p.x, p.y, p.z)) === 0,
    "開いている踏切に、遮断機と警報灯の赤はない（寄り）",
  );
  await shot("crossing-open-standard-near");
  await zoomInTo(page, 26);
  await shot("crossing-open-close");
  await zoomInTo(page, 64);
  p = await around();
  check(
    (await redAround(p.x, p.y, p.z)) === 0,
    "開いている踏切に、遮断機と警報灯の赤はない（細部）",
  );
  await shot("crossing-open-fine");
  await zoomInTo(page, 16);
  while (Number(await map.getAttribute("data-zoom")) > 20) {
    await page.locator("#zoom-out").click();
    await page.waitForTimeout(150);
  }
  p = await around();

  // 時間を進めると、列車が近づく前に踏切が閉じ、赤が描かれる。閉じたらすぐ止めて画像を撮る
  await page.locator("#pause").click();
  await pickSpeed(page, 6);
  await page.waitForFunction(
    ([x, y, r]) => {
      const el = document.querySelector<HTMLCanvasElement>("#map");
      if (el === null || el.dataset.closedCrossings !== "1") return false;
      const gl = el.getContext("webgl2");
      const dpr = window.devicePixelRatio;
      const w = Math.ceil(r * 2 * dpr);
      const out = new Uint8Array(w * w * 4);
      gl?.readPixels(
        Math.floor((x - r) * dpr),
        el.height - Math.floor((y + r) * dpr) - 1,
        w,
        w,
        gl.RGBA,
        gl.UNSIGNED_BYTE,
        out,
      );
      for (let i = 0; i < out.length; i += 4) {
        if (Math.abs((out[i] ?? 0) - 0xea) <= 24 && (out[i + 1] ?? 0) < 0x70) return true;
      }
      return false;
    },
    [p.x, p.y, Math.max(8, 0.35 * p.z)] as const,
    { timeout: TIMEOUT_MS },
  );
  await page.locator("#pause").click();
  check(true, "列車が近づくと踏切が閉じ、遮断機の棒と警報灯の赤が描かれる");
  await shot("crossing-closed-standard-near");
  await zoomInTo(page, 26);
  await shot("crossing-closed-close");
  await zoomInTo(page, 64);
  await page.waitForTimeout(300);
  await shot("crossing-closed-fine");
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

/** 道路を引くところから街を育てるところまでを 1 つのページで続けて確かめ、最後にその記録を chizu-cli で再生する。 */
async function checkCity(page: Page, pageUrl: string): Promise<void> {
  page.on("console", (message) => console.log(`[console.${message.type()}] ${message.text()}`));
  page.on("pageerror", (error) => console.log(`[pageerror] ${error.message}`));

  await page.goto(pageUrl);
  const status = page.locator("#status");
  await status.and(page.locator(":is([data-state=running], [data-state=error])")).waitFor({
    timeout: TIMEOUT_MS,
  });

  const state = await status.getAttribute("data-state");
  check(state === "running", `Worker が動き出した（${await status.textContent()}）`);

  check(
    await page.evaluate(() => self.crossOriginIsolated),
    "ページの crossOriginIsolated が true",
  );
  check(
    (await status.getAttribute("data-worker-isolated")) === "true",
    "Worker の crossOriginIsolated が true",
  );

  const threads = Number(await status.getAttribute("data-threads"));
  check(threads >= MIN_THREADS, `rayon のスレッドが ${MIN_THREADS} 本以上ある（${threads} 本）`);

  const n = BigInt((await status.getAttribute("data-n")) ?? "0");
  const sum = await status.getAttribute("data-sum");
  const expected = (n * (n + 1n)) / 2n;
  check(n > 0n && sum === String(expected), `1 から ${n} までの和が ${expected}（${sum}）`);

  const hud = page.locator("#hud");
  await hud.and(page.locator("[data-tick]")).waitFor({ timeout: TIMEOUT_MS });
  check(
    (await page.locator("#layers").getAttribute("data-active")) === "traffic" &&
      (await page.locator("#theme-legend").isVisible()) &&
      (await page.locator("#theme-legend").getAttribute("data-theme")) === "traffic",
    "主題図は初めに「交通」を選び、レイヤーのボタンの左に交通の凡例が出る",
  );
  // 地図の色の確かめは主題図を重ねずに行う。交通の主題図はあとで確かめる
  await chooseLayer(page, "none");
  await page.keyboard.press("Escape");
  check(
    !(await page.locator("#theme-legend").isVisible()),
    "「なし」を選ぶと、主題図の凡例は消える",
  );
  const tick = async () => Number(await hud.getAttribute("data-tick"));
  const ticksIn = async (ms: number) => {
    const before = await tick();
    await page.waitForTimeout(ms);
    return (await tick()) - before;
  };

  const normal = await ticksIn(2_000);
  check(
    normal >= TICKS_PER_SECOND && normal <= TICKS_PER_SECOND * 4,
    `等速で 2 秒待つと時計が 10 tick ほど進む（${normal} tick）`,
  );

  await pickSpeed(page, 6);
  await hud.and(page.locator('[data-speed="6"]')).waitFor({ timeout: TIMEOUT_MS });
  const six = await ticksIn(2_000);
  check(
    six >= normal * 3 && six <= normal * 9,
    `6 倍にすると等速の 6 倍ほど進む（${six} tick、等速は ${normal} tick）`,
  );

  await pickSpeed(page, FAST_SPEED);
  await hud.and(page.locator(`[data-speed="${FAST_SPEED}"]`)).waitFor({ timeout: TIMEOUT_MS });
  const fast = await ticksIn(2_000);
  check(fast >= normal * 10, `${FAST_SPEED} 倍にすると等速より速く進む（${fast} tick）`);

  await page.locator("#pause").click();
  await hud.and(page.locator("[data-paused=true]")).waitFor({ timeout: TIMEOUT_MS });
  const paused = await ticksIn(1_000);
  check(paused === 0, `一時停止すると時計が止まる（${paused} tick）`);

  // 一時停止のあいだは枠が変わらないので、1 枠の値をまとめて読める
  const shown = await hud.evaluate((el) => ({ ...(el as HTMLElement).dataset }));
  const shownTick = Number(shown.tick);
  const expectedClock = {
    day: Math.floor(shownTick / TICKS_PER_DAY),
    secondOfDay: (shownTick % TICKS_PER_DAY) * GAME_SECONDS_PER_TICK,
  };
  check(
    Number(shown.day) === expectedClock.day &&
      Number(shown.secondOfDay) === expectedClock.secondOfDay,
    `時計の日と時刻が tick ${shownTick} と合う（${shown.day} 日、${shown.secondOfDay} 秒）`,
  );
  check(Number(shown.money) === INITIAL_MONEY, `お金が初期値と合う（${shown.money}）`);
  check(Number(shown.speed) === FAST_SPEED, `速度が ${FAST_SPEED} 倍と読める（${shown.speed}）`);

  await page.locator("#pause").click();
  await hud.and(page.locator("[data-paused=false]")).waitFor({ timeout: TIMEOUT_MS });
  const resumed = await ticksIn(500);
  check(resumed > 0, `再開すると時計がまた進む（${resumed} tick）`);
  // 以降は、時間を進めて待つところでだけ速くする。288 倍のままだと Worker が CPU を使い続けて CI の画面の操作が遅れ、
  // 最後に chizu-cli で再生する tick も増える
  const setSpeed = async (speed: number) => {
    await pickSpeed(page, speed);
    await hud.and(page.locator(`[data-speed="${speed}"]`)).waitFor({ timeout: TIMEOUT_MS });
  };
  await setSpeed(1);

  const map = page.locator("#map");
  const mapState = async () => {
    const d = await map.evaluate((el) => ({ ...(el as HTMLElement).dataset }));
    return {
      drawn: Number(d.drawnChunks),
      visible: Number(d.visibleChunks),
      x: Number(d.cameraX),
      y: Number(d.cameraY),
      zoom: Number(d.zoom),
    };
  };
  // 見えているチャンクがすべて届いて描かれるまで待つ
  const waitAllDrawn = () =>
    page.waitForFunction(
      () => {
        const d = document.querySelector<HTMLElement>("#map")?.dataset;
        return d !== undefined && Number(d.drawnChunks) > 0 && d.drawnChunks === d.visibleChunks;
      },
      undefined,
      { timeout: TIMEOUT_MS },
    );
  // 画面の点 (x, y)（CSS ピクセル）の色。描画の結果は preserveDrawingBuffer で残してある
  const pixel = (x: number, y: number) =>
    map.evaluate(
      (el, at) => {
        const canvas = el as HTMLCanvasElement;
        const gl = canvas.getContext("webgl2");
        const out = new Uint8Array(4);
        const dpr = window.devicePixelRatio;
        gl?.readPixels(
          Math.floor(at.x * dpr),
          canvas.height - 1 - Math.floor(at.y * dpr),
          1,
          1,
          gl.RGBA,
          gl.UNSIGNED_BYTE,
          out,
        );
        return [...out];
      },
      { x, y },
    );
  // 画面の点の色をまとめて読む。点ごとに読むとページとの往復が点の数だけ要り、CI では 1 往復が重い
  const pixels = (points: { x: number; y: number }[]) =>
    map.evaluate((el, at) => {
      const canvas = el as HTMLCanvasElement;
      const gl = canvas.getContext("webgl2");
      const dpr = window.devicePixelRatio;
      return at.map((p) => {
        const out = new Uint8Array(4);
        gl?.readPixels(
          Math.floor(p.x * dpr),
          canvas.height - 1 - Math.floor(p.y * dpr),
          1,
          1,
          gl.RGBA,
          gl.UNSIGNED_BYTE,
          out,
        );
        return [...out];
      });
    }, points);
  // 画素の色（0〜255）が、色の表の値（`#rrggbb`）に近いか。キャンバスのアルファが 1 を切ると、
  // ページの背景と混ざって白く飛ぶので、アルファが 255 のままであることも確かめる
  const near = (c: number[], code: string, tolerance = 6) =>
    c[3] === 255 &&
    [1, 3, 5].every(
      (at, i) => Math.abs((c[i] ?? 0) - Number.parseInt(code.slice(at, at + 2), 16)) <= tolerance,
    );

  await waitAllDrawn();
  const first = await mapState();
  check(first.drawn > 0, `起動するとチャンクが届いて描かれる（${first.drawn} 枚）`);
  const size = page.viewportSize() ?? { width: 1280, height: 720 };
  const cx = size.width / 2;
  const cy = size.height / 2;
  // 画面の中心は開始地点の買ってある土地で、水辺はない
  const owned = await pixel(cx, cy);
  check(
    near(owned, GROUND_HEX),
    `画面の中心に買ってある陸が淡い地面の色で描かれる（${owned.join(", ")}）`,
  );

  const initialSegments = Number(await map.getAttribute("data-road-segments"));
  check(
    initialSegments > 0,
    `起動すると、外部接続の高速道路のある道路網が届く（${initialSegments} 本）`,
  );
  // 道路を引く道具で、画面の中心の行に横の道路を引く
  const message = page.locator("#tool-message");
  const outcomeCount = async () => Number((await message.getAttribute("data-count")) ?? 0);
  const nextOutcome = async (before: number) => {
    await page.waitForFunction(
      (n) => Number(document.querySelector<HTMLElement>("#tool-message")?.dataset.count ?? 0) > n,
      before,
      { timeout: TIMEOUT_MS },
    );
    return {
      command: await message.getAttribute("data-command"),
      outcome: await message.getAttribute("data-outcome"),
      text: await message.textContent(),
    };
  };
  const roadSegments = async () => Number((await map.getAttribute("data-road-segments")) ?? 0);
  const moneyNow = async () => Number(await hud.getAttribute("data-money"));
  const drawRoad = async () => {
    await page.mouse.click(cx - 80, cy);
    await page.mouse.move(cx + 80, cy + 6, { steps: 4 });
    const cost = Number(await map.getAttribute("data-preview-cost"));
    const before = await outcomeCount();
    await page.mouse.click(cx + 80, cy + 6);
    await page.keyboard.press("Escape");
    return { cost, result: await nextOutcome(before) };
  };

  // ゲーム内の 1 時間（300 tick）ごとに収支を精算する。この時点の収支は 40 マスの小さい道路 1 本の維持費
  // （建設費 10,000 の 1%/日）だけなので、`since` からの精算 1 回ごとに、1 日 100 の 1/24 を切り上げた額まで減ってよい
  const upkeepPerHour = Math.ceil((40 * 250) / 100 / 24);
  const waitMoney = (expected: number, since: number) =>
    page.waitForFunction(
      ({ expected, since, upkeepPerHour }) => {
        const hud = document.querySelector<HTMLElement>("#hud");
        const money = Number(hud?.dataset.money);
        const settled = Math.ceil(Number(hud?.dataset.tick) / 300) - Math.ceil(since / 300);
        return money <= expected && money >= expected - settled * upkeepPerHour;
      },
      { expected, since, upkeepPerHour },
      { timeout: TIMEOUT_MS },
    );
  await pickTool(page, "road-Small");
  const tickBefore = await tick();
  const moneyBefore = await moneyNow();
  const built = await drawRoad();
  check(
    built.result.outcome === "Applied",
    `道路を引くと受け付けられる（${built.result.outcome}：${built.result.text}）`,
  );
  // 縦に 1.5 マスずらした終点は横に寄せるので、40 マスの小さい道路になる
  check(built.cost === 40 * 250, `引く前に費用が見積もられる（${built.cost}）`);
  const waitSegments = (n: number) =>
    page.waitForFunction(
      (expected) =>
        Number(document.querySelector<HTMLElement>("#map")?.dataset.roadSegments) === expected,
      n,
      { timeout: TIMEOUT_MS },
    );
  await waitSegments(initialSegments + 1);
  check(
    (await roadSegments()) === initialSegments + 1,
    `引いた道路の区間が届く（${await roadSegments()} 本）`,
  );
  await waitMoney(moneyBefore - built.cost, tickBefore);
  check(true, `所持金が見積もりの分だけ減る（${moneyBefore} → ${await moneyNow()}）`);
  // 道路はマス (12, 32) から (52, 32) へ、マスの中心を通る。カメラは (32, 32) を画面の中心に、
  // 1 マスを 4 ピクセルで描くので、マス (x, y) の中心は画面の (cx + (x - 31.5) × 4, cy + (y - 31.5) × 4) にある
  await page.waitForTimeout(100);
  const zoom = first.zoom;
  const tileCenter = (x: number, y: number) => ({
    x: cx + (x + 0.5 - first.x) * zoom,
    y: cy + (y + 0.5 - first.y) * zoom,
  });
  // カーソルのある道路には始点の印が重なるので、道路から離れたところへ動かしてから色を読む
  await page.mouse.move(cx, cy - 120, { steps: 2 });
  await page.waitForTimeout(100);
  // 小さい道路は白の塗り、地面は淡い地面の色（#f4f2ec）で、白とは青の強さで見分けられる。
  // 引きの段では、小さい道路の色を地面の色に寄せて薄くする（stages.ts）。区間の途中もノードも同じ色になる
  const minorRoadHex = mixHex(GROUND_HEX, "#ffffff", stageWeights(zoom).minorRoad);
  const isRoad = (c: number[]) => near(c, minorRoadHex, 3);
  const isGround = (c: number[]) => near(c, GROUND_HEX, 4);
  const roadTiles = [
    [32, 32, true, "道路の途中のマスの中心"],
    [12, 32, true, "始点のマスの中心"],
    [52, 32, true, "終点のマスの中心"],
    [32, 31, false, "1 つ上のマスの中心"],
    [32, 33, false, "1 つ下のマスの中心"],
    [10, 32, false, "始点の 2 つ左のマスの中心"],
    [54, 32, false, "終点の 2 つ右のマスの中心"],
  ] as const;
  const roadTileColors = await pixels(roadTiles.map(([x, y]) => tileCenter(x, y)));
  for (const [i, [x, y, road, label]] of roadTiles.entries()) {
    const c = roadTileColors[i] ?? [];
    check(
      road ? isRoad(c) : isGround(c),
      `${label} (${x}, ${y}) が${road ? "道路" : "地面"}の色で描かれる（${c.join(", ")}）`,
    );
  }

  // 道路の吸い付き。既存の道路（行 32）の 1 マス手前（行 31）で離すと、行 32 まで延びてつながる
  const toolInfo = page.locator("#tool-info");
  const snapSegments = await roadSegments();
  const [snapFrom, snapNear, snapFar] = [
    tileCenter(30, 20),
    tileCenter(30, 31),
    tileCenter(40, 20),
  ];
  await page.mouse.click(snapFrom.x, snapFrom.y);
  await page.mouse.move(snapFar.x, snapFar.y, { steps: 3 });
  const lonely = (await toolInfo.textContent()) ?? "";
  check(
    lonely.includes("つながらない"),
    `どの道路ともつながらない道路は、プレビューで知らせる（${lonely}）`,
  );
  await page.mouse.move(snapNear.x, snapNear.y, { steps: 3 });
  const joined = (await toolInfo.textContent()) ?? "";
  check(
    !joined.includes("つながらない") && joined.includes("長さ 12 マス"),
    `道路の 1 マス手前までなら、つながる道路として長さ 12 マスと見積もる（${joined}）`,
  );
  const snapBeforeOutcome = await outcomeCount();
  await page.mouse.click(snapNear.x, snapNear.y);
  await page.keyboard.press("Escape");
  const snapped = await nextOutcome(snapBeforeOutcome);
  check(snapped.outcome === "Applied", `吸い付けた道路は受け付けられる（${snapped.text}）`);
  // 新しい道路 1 本と、つながった既存の道路が分かれた 1 本で、区間が 2 本増える
  await waitSegments(snapSegments + 2);
  check(
    (await roadSegments()) === snapSegments + 2,
    `1 マス手前で離した道路は既存の道路につながる（${snapSegments} → ${await roadSegments()} 本）`,
  );

  // 信号の道具。吸い付けた道路でできた T 字路 (30, 32) に置いて、腕 3 本の灯火が届くかを見る
  const waitSignalArms = (n: number) =>
    page.waitForFunction(
      (expected) =>
        Number(document.querySelector<HTMLElement>("#map")?.dataset.signalArms ?? 0) === expected,
      n,
      { timeout: TIMEOUT_MS },
    );
  const junction = tileCenter(30, 32);
  await pickTool(page, "signal-on");
  const beforeSignal = await outcomeCount();
  await page.mouse.click(junction.x, junction.y);
  const signalled = await nextOutcome(beforeSignal);
  check(
    signalled.command === "SetSignal" && signalled.outcome === "Applied",
    `交差点に信号を置ける（${signalled.text}）`,
  );
  await waitSignalArms(3);
  check(true, "置いた信号の、腕 3 本の灯火が届く");
  const beforeMidway = await outcomeCount();
  const midway = tileCenter(40, 32);
  await page.mouse.click(midway.x, midway.y);
  const refused = await nextOutcome(beforeMidway);
  check(
    refused.outcome === "Rejected" && (refused.text ?? "").includes("交差点がない"),
    `交差点のないマスには置けない（${refused.text}）`,
  );
  await pickTool(page, "signal-off");
  const beforeOff = await outcomeCount();
  await page.mouse.click(junction.x, junction.y);
  const removed = await nextOutcome(beforeOff);
  check(removed.outcome === "Applied", `信号を外せる（${removed.text}）`);
  await waitSignalArms(0);
  check(true, "外した信号は描かれなくなる");

  // 横断歩道の道具。T 字路 (30, 32) の北の腕の縞の上を押して外し、外した腕が道路網に載って縞が描かれなくなるのを見る。
  // 縞の真ん中は、交差点のマスの中心から北へ約 0.38 マス（小さい道路の半分の幅と縞の長さの半分）にある
  const waitRemovedCrosswalks = (n: number) =>
    page.waitForFunction(
      (expected) =>
        Number(document.querySelector<HTMLElement>("#map")?.dataset.removedCrosswalks ?? -1) ===
        expected,
      n,
      { timeout: TIMEOUT_MS },
    );
  const above = tileCenter(30, 31);
  const zebraAt = {
    x: junction.x + (above.x - junction.x) * 0.38,
    y: junction.y + (above.y - junction.y) * 0.38,
  };
  await pickTool(page, "crosswalk-off");
  await page.mouse.move(zebraAt.x, zebraAt.y, { steps: 2 });
  const beforeCrosswalk = await outcomeCount();
  await page.mouse.click(zebraAt.x, zebraAt.y);
  const crosswalkOff = await nextOutcome(beforeCrosswalk);
  check(
    crosswalkOff.command === "SetCrosswalk" && crosswalkOff.outcome === "Applied",
    `交差点の腕の横断歩道を外せる（${crosswalkOff.text}）`,
  );
  await waitRemovedCrosswalks(1);
  check(true, "外した腕は道路網に載り、縞が描かれなくなる");
  await pickTool(page, "crosswalk-on");
  const beforeBack = await outcomeCount();
  await page.mouse.click(zebraAt.x, zebraAt.y);
  const crosswalkOn = await nextOutcome(beforeBack);
  check(crosswalkOn.outcome === "Applied", `外した横断歩道を戻せる（${crosswalkOn.text}）`);
  await waitRemovedCrosswalks(0);
  check(true, "戻した腕には縞がまた描かれる");
  await pickTool(page, "road-Small");

  const again = await drawRoad();
  check(
    again.result.outcome === "Denied" && (again.result.text ?? "").includes("重なる"),
    `同じ場所に引くと理由つきで断られる（${again.result.text}）`,
  );

  // 取り壊しの道具は、1 マスのドラッグでも、実際に消える区間の全体と数を、取り壊す前に示す
  await page.locator('button[data-tool="bulldoze"]').click();
  const oneTile = tileCenter(20, 32);
  // 止めた街でも、取り壊した直後に見積もりが新しい街のものに変わることを、このあと見る
  await page.locator("#pause").click();
  await hud.and(page.locator("[data-paused=true]")).waitFor({ timeout: TIMEOUT_MS });
  await page.mouse.move(oneTile.x, oneTile.y);
  await page.mouse.down();
  await page.mouse.move(oneTile.x + 1, oneTile.y, { steps: 2 });
  await page.waitForFunction(
    () => Number(document.querySelector<HTMLElement>("#map")?.dataset.bulldozeRoadTiles ?? 0) > 1,
    undefined,
    { timeout: TIMEOUT_MS },
  );
  const previewed = await map.evaluate((el) => ({
    roadTiles: Number(el.dataset.bulldozeRoadTiles),
    segments: Number(el.dataset.bulldozeSegments),
    info: document.querySelector("#tool-info")?.textContent ?? "",
  }));
  check(
    previewed.segments >= 1 && previewed.roadTiles > 1,
    `1 マスのドラッグでも、区間全体の道路が消えると示される（${previewed.roadTiles} マス、${previewed.segments} 区間）`,
  );
  check(
    previewed.info.startsWith("消える：道路"),
    `消える数が道具の説明の欄に出る（${previewed.info}）`,
  );
  const [red = 0, green = 0, blue = 0] = await pixel(oneTile.x + 20, oneTile.y);
  const redInside = [red, green, blue];
  check(
    red > green + 40 && red > blue + 40,
    `ドラッグした 1 マスの外の、消える区間も赤く塗られる（${redInside.join(", ")}）`,
  );
  const beforeOneTile = await outcomeCount();
  await page.mouse.up();
  await nextOutcome(beforeOneTile);
  await page.waitForFunction(
    () => document.querySelector<HTMLElement>("#map")?.dataset.bulldozeRoadTiles === "0",
    undefined,
    { timeout: TIMEOUT_MS },
  );
  check(true, "止めた街で取り壊した直後に、見積もりが新しい街のものに変わる");
  await page.locator("#pause").click();
  await hud.and(page.locator("[data-paused=false]")).waitFor({ timeout: TIMEOUT_MS });
  await page.keyboard.press("Escape");
  await page.locator('button[data-tool="bulldoze"]').click();
  const beforeBulldoze = await outcomeCount();
  await page.mouse.move(cx - 100, cy - 20);
  await page.mouse.down();
  await page.mouse.move(cx + 100, cy + 20, { steps: 4 });
  await page.mouse.up();
  const bulldozed = await nextOutcome(beforeBulldoze);
  check(
    bulldozed.command === "Bulldoze" && bulldozed.outcome === "Applied",
    `ブルドーザで長方形の中の道路を消せる（${bulldozed.text}）`,
  );
  await waitSegments(initialSegments);
  check((await roadSegments()) === initialSegments, "消した道路は描かれなくなる");

  // CS2 と同じく、一時停止したままでも建てられる
  await page.locator("#pause").click();
  await hud.and(page.locator("[data-paused=true]")).waitFor({ timeout: TIMEOUT_MS });
  await pickTool(page, "road-Small");
  const pausedAt = await tick();
  const pausedBuild = await drawRoad();
  await waitSegments(initialSegments + 1);
  check(
    pausedBuild.result.outcome === "Applied" && (await tick()) === pausedAt,
    `一時停止したままでも道路を引ける（${pausedBuild.result.text}、tick ${pausedAt}）`,
  );
  await page.locator("#pause").click();
  await hud.and(page.locator("[data-paused=false]")).waitFor({ timeout: TIMEOUT_MS });

  // 土地を買う道具。地図を左へ 400 ピクセル引きずり、右隣のチャンクが見えるようにする
  await page.locator('button[data-tool="buy"]').click();
  await page.mouse.move(cx + 200, cy);
  await page.mouse.down();
  await page.mouse.move(cx - 200, cy, { steps: 5 });
  await page.mouse.up();
  const view = await mapState();
  // 見る道具で地図を引きずり、カメラをワールドの (wx, wy) だけ動かす
  const panCameraBy = async (wx: number, wy: number) => {
    await page.locator('button[data-tool="none"]').click();
    const limitX = size.width / 2 - 20;
    const limitY = size.height / 2 - 20;
    for (let i = 0; i < 40 && (Math.abs(wx) > 0.05 || Math.abs(wy) > 0.05); i++) {
      const zoom = (await mapState()).zoom;
      const dx = Math.max(-limitX, Math.min(limitX, -wx * zoom));
      const dy = Math.max(-limitY, Math.min(limitY, -wy * zoom));
      await page.mouse.move(cx, cy);
      await page.mouse.down();
      await page.mouse.move(cx + dx, cy + dy, { steps: 4 });
      await page.mouse.up();
      wx += dx / zoom;
      wy += dy / zoom;
    }
    await page.waitForTimeout(150);
  };
  // チャンク (ccx, ccy) の真ん中のマスの、画面の位置
  const chunkPoint = (ccx: number, ccy: number) => ({
    x: cx + (ccx * 64 + 32.5 - view.x) * view.zoom,
    y: cy + (ccy * 64 + 32.5 - view.y) * view.zoom,
  });
  const buy = async (ccx: number, ccy: number) => {
    const p = chunkPoint(ccx, ccy);
    const before = await outcomeCount();
    await page.mouse.click(p.x, p.y);
    return nextOutcome(before);
  };
  const east = chunkPoint(2, 0);
  // 水辺のマスは買っても色が変わらないので、チャンクの真ん中のまわりの 7×7 点のうち、
  // 買った土地の地面の色（#f4f2ec）の点を数える。買っていない土地は #e6e3db と斜線の #d9d5ca で塗る。
  // 買う道具のカーソルが載っていれば、買える土地の仮の表示（青の 10%）が重なって #dee5ec になる
  const ownedPixels = async () => {
    const points: { x: number; y: number }[] = [];
    for (let i = -3; i <= 3; i++) {
      for (let j = -3; j <= 3; j++) {
        points.push({ x: east.x + i * 0.1 * 64 * view.zoom, y: east.y + j * 0.1 * 64 * view.zoom });
      }
    }
    return (await pixels(points)).filter(
      (c) => near(c, GROUND_HEX, 2) || near(c, GROUND_ON_HINT_HEX, 2),
    ).length;
  };
  const eastBefore = await ownedPixels();
  const tickBeforeBuy = await tick();
  const moneyBeforeBuy = await moneyNow();
  const bought = await buy(2, 0);
  check(
    bought.command === "BuyChunk" && bought.outcome === "Applied",
    `隣のチャンクを買える（${bought.text}）`,
  );
  await waitMoney(moneyBeforeBuy - 50_000, tickBeforeBuy);
  check(true, `所持金が値段の分だけ減る（${moneyBeforeBuy} → ${await moneyNow()}）`);
  const untilOwned = Date.now() + TIMEOUT_MS;
  let eastAfter = await ownedPixels();
  while (eastAfter === 0 && Date.now() < untilOwned) {
    await page.waitForTimeout(100);
    eastAfter = await ownedPixels();
  }
  check(
    eastBefore === 0 && eastAfter > 0,
    `買ったチャンクが買った土地の色に描き直される（地面の色の点 ${eastBefore} → ${eastAfter}）`,
  );
  const far = await buy(3, 1);
  check(
    far.outcome === "Denied" && (far.text ?? "").includes("接していない"),
    `買った土地に接していないチャンクは理由つきで断られる（${far.text}）`,
  );
  // 75,000、100,000、125,000 で買い進めると、残りは次の 150,000 に届かない
  for (const [ccx, ccy] of [
    [3, 0],
    [2, 1],
    [3, 1],
  ] as const) {
    await buy(ccx, ccy);
  }
  const poor = await buy(4, 0);
  check(
    poor.outcome === "Denied" && (poor.text ?? "").includes("所持金"),
    `所持金が足りないと理由つきで断られる（${poor.text}、所持金 ${await moneyNow()}）`,
  );

  // 区画の道具。(12, 32) から (52, 32) の道路の下側に商業の区画を塗る
  await pickTool(page, "zone-Commercial");
  const tilePoint = (x: number, y: number) => ({
    x: cx + (x + 0.5 - view.x) * view.zoom,
    y: cy + (y + 0.5 - view.y) * view.zoom,
  });
  const colorOfTile = (x: number, y: number) => {
    const p = tilePoint(x, y);
    return pixel(p.x, p.y);
  };
  await page.waitForTimeout(100);
  const zonable = await colorOfTile(45, 37);
  const tooFar = await colorOfTile(45, 45);
  // 塗れるマスは、地面に青（#1a73e8）を 10% 重ねる。赤が下がり、青の強さが赤を上回る
  check(
    near(tooFar, GROUND_HEX, 2) &&
      (tooFar[0] ?? 0) - (zonable[0] ?? 0) > 12 &&
      (zonable[2] ?? 0) > (zonable[0] ?? 0) + 8,
    `区画の道具を選ぶと、道路から 6 マス以内のマスが青みがかって示される（${zonable.join(", ")} と ${tooFar.join(", ")}）`,
  );
  const beforeZone = await outcomeCount();
  const z0 = tilePoint(40, 33);
  const z1 = tilePoint(50, 36);
  await page.mouse.move(z0.x, z0.y);
  await page.mouse.down();
  await page.mouse.move(z1.x, z1.y, { steps: 4 });
  await page.mouse.up();
  const zoned = await nextOutcome(beforeZone);
  check(
    zoned.command === "PaintZone" && zoned.outcome === "Applied",
    `区画を塗れる（${zoned.text}）`,
  );
  await page.waitForFunction(
    (at) => {
      const canvas = document.querySelector<HTMLCanvasElement>("#map");
      const gl = canvas?.getContext("webgl2");
      if (canvas === null || canvas === undefined || gl === null || gl === undefined) {
        return false;
      }
      const out = new Uint8Array(4);
      gl.readPixels(
        Math.floor(at.x * window.devicePixelRatio),
        canvas.height - 1 - Math.floor(at.y * window.devicePixelRatio),
        1,
        1,
        gl.RGBA,
        gl.UNSIGNED_BYTE,
        out,
      );
      // 商業の区画の地面（#eaf0f8）は、買った土地の地面（#f4f2ec）と違って青が赤を上回る
      return (out[2] ?? 0) > (out[0] ?? 0) + 8;
    },
    tilePoint(45, 34),
    { timeout: TIMEOUT_MS },
  );
  const commercial = await colorOfTile(45, 34);
  // 引きと標準のあいだでは、区画の地面に街区の面（空き）を重ねる
  const blocks = stageWeights(view.zoom).blocks;
  check(
    near(commercial, mixHex("#eaf0f8", "#dde6f3", blocks), 4),
    `塗ったマスが商業の淡い青の地面で描かれる（${commercial.join(", ")}）`,
  );
  // 低密度の住宅は、区画の番号 5 で送られ、高密度の住宅と違う黄緑の地面と建物の色で描かれる。
  // 高密度の住宅を塗る前に確かめ、建った家は取り壊して区画も消す。確かめたら消す
  {
    await pickTool(page, "zone-ResidentialLow");
    const beforeLow = await outcomeCount();
    const l0 = tilePoint(14, 29);
    const l1 = tilePoint(18, 31);
    await page.mouse.move(l0.x, l0.y);
    await page.mouse.down();
    await page.mouse.move(l1.x, l1.y, { steps: 4 });
    await page.mouse.up();
    const lowZoned = await nextOutcome(beforeLow);
    // カーソルの下の仮の表示が地面にかからないよう、離しておく
    const awayLow = tilePoint(45, 45);
    await page.mouse.move(awayLow.x, awayLow.y);
    const wantLow = mixHex("#f0f5d6", "#e7efc3", blocks);
    // 塗った区画（14〜18, 29〜31）は、時間が進むと家が建ち、その敷地の駐車場や私道の淡い面が
    // 空きのマスの上にかかる。1 マスだけを読むと、そこに面がかかった回に地面の色と読めない。
    // どの空きのマスにも面がかかるとは限らないので、区画の中の読めるマスを順に探す
    let low = await colorOfTile(16, 30);
    for (let i = 0; i < 50 && !near(low, wantLow, 4); i++) {
      for (let y = 29; y <= 31 && !near(low, wantLow, 4); y++) {
        for (let x = 14; x <= 18 && !near(low, wantLow, 4); x++) {
          low = await colorOfTile(x, y);
        }
      }
      if (!near(low, wantLow, 4)) {
        await page.waitForTimeout(100);
      }
    }
    check(
      lowZoned.command === "PaintZone" && lowZoned.outcome === "Applied" && near(low, wantLow, 4),
      `低密度の住宅を塗ると、黄緑の地面（#f0f5d6）で描かれる（${low.join(", ")}、${lowZoned.text}）`,
    );
    // 建物は、建物のまとまりを薄く重ねた色で描かれる。高密度の住宅の色とは別である
    const lowBuildingHex = mixHex(
      mixHex("#f0f5d6", "#d6e59c", blocks),
      "#dce8ad",
      stageWeights(view.zoom).clusters,
    );
    const highBuildingHex = mixHex(
      mixHex("#eef4e6", "#cde0b9", blocks),
      "#d3e3c0",
      stageWeights(view.zoom).clusters,
    );
    const lowBuilding = async () => {
      for (let x = 14; x <= 18; x++) {
        for (let y = 29; y <= 31; y++) {
          const c = await pixel(
            cx + (x + 0.6 - view.x) * view.zoom,
            cy + (y + 0.8 - view.y) * view.zoom,
          );
          if (near(c, lowBuildingHex, 4)) {
            return { x, y, c };
          }
        }
      }
      return null;
    };
    await setSpeed(FAST_SPEED);
    let found = await lowBuilding();
    for (let i = 0; i < 100 && found === null; i++) {
      await page.waitForTimeout(200);
      found = await lowBuilding();
    }
    await setSpeed(1);
    check(
      found !== null && !near(found.c, highBuildingHex, 4),
      `低密度の住宅の建物が、高密度と違う黄緑の色で描かれる（${found === null ? "見つからない" : `マス (${found.x}, ${found.y})、${found.c.join(", ")}`}、期待 ${lowBuildingHex}）`,
    );
    // 建った家を取り壊し、区画も消して、あとの確かめを前と同じ街から始める
    await page.locator('button[data-tool="bulldoze"]').click();
    const beforeBulldozeLow = await outcomeCount();
    await page.mouse.move(l0.x, l0.y);
    await page.mouse.down();
    await page.mouse.move(l1.x, l1.y, { steps: 4 });
    await page.mouse.up();
    await nextOutcome(beforeBulldozeLow);
    await pickTool(page, "zone-Clear");
    const beforeClear = await outcomeCount();
    await page.mouse.move(l0.x, l0.y);
    await page.mouse.down();
    await page.mouse.move(l1.x, l1.y, { steps: 4 });
    await page.mouse.up();
    await nextOutcome(beforeClear);
    await pickTool(page, "zone-Commercial");
  }
  // 需要の主題図では、建物のない区画を、その種類の需要の高さで、白から区画の縁の色へ寄せて濃く塗る
  {
    const away = tilePoint(45, 45);
    await page.mouse.move(away.x, away.y);
    await chooseLayer(page, "demand");
    // 区画の道具を選んだままにするので、Esc ではなくボタンでパネルを閉じる
    await page.locator("#layers-open").click();
    const expected = async () => {
      const raw = Number(await page.locator("#demand .bar").nth(1).getAttribute("data-demand"));
      const level = Math.min(Math.max(raw / 100, 0), 1);
      return mixHex("#ffffff", "#91a9d4", 0.15 + 0.85 * level);
    };
    let painted = await colorOfTile(45, 34);
    let want = await expected();
    for (let i = 0; i < 50 && !near(painted, want, 3); i++) {
      await page.waitForTimeout(100);
      painted = await colorOfTile(45, 34);
      want = await expected();
    }
    // 塗る前の区画の地面とは見分けられる
    const differs = Math.abs((painted[0] ?? 0) - (commercial[0] ?? 0)) > 4;
    check(
      near(painted, want, 3) &&
        differs &&
        (await page.locator("#theme-legend").getAttribute("data-theme")) === "demand" &&
        (await page.locator("#theme-legend li").count()) === 4,
      `需要の主題図では、建物のない商業の区画を需要の高さの濃さで塗り、凡例に 4 種類の棒が並ぶ（${painted.join(", ")}、期待 ${want}、塗る前 ${commercial.join(", ")}）`,
    );
    await chooseLayer(page, "none");
    await page.locator("#layers-open").click();
  }
  const farZone = await (async () => {
    const before = await outcomeCount();
    const a = tilePoint(45, 45);
    await page.mouse.move(a.x, a.y);
    await page.mouse.down();
    await page.mouse.move(a.x + 8, a.y + 8, { steps: 2 });
    await page.mouse.up();
    return nextOutcome(before);
  })();
  check(
    farZone.outcome === "Denied" && (farZone.text ?? "").includes("塗れるマスがない"),
    `道路から離れた場所は理由つきで断られる（${farZone.text}）`,
  );

  // 道路の上側に住宅の区画を塗り、時間を進めて建物が建つのを待つ
  await pickTool(page, "zone-Residential");
  const r0 = tilePoint(14, 26);
  const r1 = tilePoint(30, 31);
  await page.mouse.move(r0.x, r0.y);
  await page.mouse.down();
  await page.mouse.move(r1.x, r1.y, { steps: 4 });
  await page.mouse.up();
  const cityNumbers = page.locator("#city-numbers");
  await setSpeed(FAST_SPEED);
  await page.waitForFunction(
    () => Number(document.querySelector<HTMLElement>("#city-numbers")?.dataset.buildings ?? 0) > 0,
    undefined,
    { timeout: TIMEOUT_MS },
  );
  await setSpeed(1);
  const firstBuilding = ((await map.getAttribute("data-first-building")) ?? "")
    .split(",")
    .map(Number);
  const [bx = 0, by = 0] = firstBuilding;
  check(
    Number(await cityNumbers.getAttribute("data-buildings")) > 0,
    `時間を進めると住宅が建ち、数が出る（${await cityNumbers.textContent()}）`,
  );
  await page.waitForFunction(
    () => document.querySelector<HTMLElement>("#overview")?.dataset.population !== undefined,
    undefined,
    { timeout: TIMEOUT_MS },
  );
  check(
    ((await page.locator("#overview-happiness").textContent()) ?? "").startsWith("幸福度"),
    "人口と幸福度が出る",
  );
  await page.waitForTimeout(100);
  // 印と重ならない、左上のマスの下寄りを読む
  const house = await pixel(
    cx + (bx + 0.5 - view.x) * view.zoom,
    cy + (by + 0.8 - view.y) * view.zoom,
  );
  // 引きと標準のあいだでは、街区の面（建物）の上に、建物のまとまりを薄く重ねる
  const houseHex = mixHex(
    mixHex("#eef4e6", "#cde0b9", stageWeights(view.zoom).blocks),
    "#d3e3c0",
    stageWeights(view.zoom).clusters,
  );
  check(
    near(house, houseHex, 4),
    `建物が住宅の緑の色で描かれる（マス (${bx}, ${by})、${house.join(", ")}）`,
  );
  const residentialDemand = await page.locator("#demand .bar").first().getAttribute("data-demand");
  check(residentialDemand !== null, `住宅の需要の棒が出る（${residentialDemand}）`);

  // 電気と水道。施設がないので、建物には届いていない印が出る
  const unsupplied = async () => Number((await map.getAttribute("data-unsupplied")) ?? 0);
  const waitUnsupplied = (test: "zero" | "some") =>
    page.waitForFunction(
      (t) => {
        const n = Number(document.querySelector<HTMLElement>("#map")?.dataset.unsupplied ?? 0);
        return t === "zero" ? n === 0 : n > 0;
      },
      test,
      { timeout: TIMEOUT_MS },
    );
  // 電気の印（稲妻）は建物の左上のマスの (0.25, 0.3) を中心に置く（roads.ts の markCenter）。
  // 縮小すると印は数ピクセルになるので、中心のまわりの 5×5 ピクセルを一度に読む
  const markPixels = () =>
    map.evaluate(
      (el, at) => {
        const canvas = el as HTMLCanvasElement;
        const gl = canvas.getContext("webgl2");
        const dpr = window.devicePixelRatio;
        const out: number[][] = [];
        for (let dy = -2; dy <= 2; dy++) {
          for (let dx = -2; dx <= 2; dx++) {
            const px = new Uint8Array(4);
            gl?.readPixels(
              Math.floor(at.x * dpr) + dx,
              canvas.height - 1 - Math.floor(at.y * dpr) - dy,
              1,
              1,
              gl.RGBA,
              gl.UNSIGNED_BYTE,
              px,
            );
            out.push([...px]);
          }
        }
        return out;
      },
      {
        x: cx + (bx + 0.25 - view.x) * view.zoom,
        y: cy + (by + 0.3 - view.y) * view.zoom,
      },
    );
  const isYellow = (c: number[]) => (c[0] ?? 0) > 200 && (c[1] ?? 0) > 180 && (c[2] ?? 0) < 100;
  const anyYellow = (cs: number[][]) => cs.some(isYellow);
  const markBefore = await markPixels();
  check(
    (await unsupplied()) > 0 && anyYellow(markBefore),
    `電気の届かない建物に黄色の印が出る（${await unsupplied()} 棟、${markBefore.map((c) => c.join(",")).join(" ")}）`,
  );
  // 警告の知らせは通知センターにまとまる。鐘の数の印に数え、押すと一覧が開く
  const bell = page.locator("#notice-bell");
  const noticePanel = page.locator("#notice-panel");
  const noticeItem = (id: string) => page.locator(`#notice-list li[data-notice="${id}"]`);
  const openNotices = async () => {
    if (!(await noticePanel.isVisible())) {
      await bell.click();
    }
  };
  const closeNotices = async () => {
    if (await noticePanel.isVisible()) {
      await page.keyboard.press("Escape");
    }
  };
  const shortage = noticeItem("utility");
  check(
    (await shortage.count()) === 1 &&
      /足りない|つながっていない/.test((await shortage.textContent()) ?? ""),
    `届いていない建物の数と理由が一覧に出る（${await shortage.textContent()}）`,
  );
  // 施設のない網に塗った区画が建たない理由は、500 ミリ秒ごとの overview で届く
  const growth = noticeItem("stall");
  await page
    .waitForFunction(
      () =>
        /余裕がなく.*新築が止まっている/.test(
          document.querySelector<HTMLElement>('#notice-list [data-notice="stall"]')?.textContent ??
            "",
        ),
      undefined,
      {
        timeout: TIMEOUT_MS,
      },
    )
    .catch(() => undefined);
  check(
    (await growth.count()) === 1 &&
      /余裕がなく.*新築が止まっている/.test((await growth.textContent()) ?? ""),
    `施設のない網の区画が建たない理由が一覧に出る（${await growth.textContent()}）`,
  );
  const bellCount = Number(await bell.getAttribute("data-count"));
  check(
    bellCount >= 2 &&
      (await page.locator("#notice-count").textContent()) ===
        String(Math.min(bellCount, 9)) + (bellCount > 9 ? "+" : ""),
    `鐘の数の印が知らせの数を示す（${bellCount} 件）`,
  );
  check(
    Number(await page.locator("#notice-toast").getAttribute("data-count")) >= 1,
    "新しい知らせは、小さな札で知らせる",
  );
  check(
    (await page.locator("#notice-panel").isHidden()) &&
      /知らせ/.test((await bell.getAttribute("aria-label")) ?? ""),
    "一覧は閉じたままで、画面の上に枠は出ない",
  );
  // 区画が画面の外にあっても、知らせを押せばそこが映る。キーボードで押す
  await openNotices();
  const stallButton = growth.getByRole("button", { name: /へ移る/ });
  check(
    (await stallButton.count()) === 1 && (await stallButton.isVisible()),
    "知らせに、止まっている区画へ移るボタンが出る",
  );
  await closeNotices();
  const homeCamera = await mapState();
  await panCameraBy(400, 300);
  const awayCamera = await mapState();
  check(
    Math.abs(awayCamera.x - 32) > 200 && Math.abs(awayCamera.y - 32) > 100,
    `区画から遠く離れた（カメラ ${awayCamera.x.toFixed(1)}, ${awayCamera.y.toFixed(1)}）`,
  );
  await openNotices();
  await stallButton.focus();
  await page.keyboard.press("Enter");
  await closeNotices();
  await page.waitForFunction(
    () => {
      const d = document.querySelector<HTMLElement>("#map")?.dataset;
      return Math.abs(Number(d?.cameraX) - 32) < 25 && Math.abs(Number(d?.cameraY) - 36) < 12;
    },
    undefined,
    { timeout: TIMEOUT_MS },
  );
  const jumped = await mapState();
  check(
    jumped.x >= 12 && jumped.x <= 53 && jumped.y >= 31 && jumped.y <= 45,
    `知らせを押すと、施設のない網の区画へカメラが動く（カメラ ${jumped.x.toFixed(1)}, ${jumped.y.toFixed(1)}）`,
  );
  // 以降の検査は最初の位置で見る。カメラを元へ戻す
  await panCameraBy(homeCamera.x - jumped.x, homeCamera.y - jumped.y);
  const restored = await mapState();
  check(
    Math.abs(restored.x - homeCamera.x) < 0.2 && Math.abs(restored.y - homeCamera.y) < 0.2,
    `カメラを元の位置へ戻した（${restored.x.toFixed(2)}, ${restored.y.toFixed(2)}）`,
  );
  // 閉じた知らせは、状態が変わるまで一覧にも数の印にも戻らない
  await openNotices();
  const countBeforeClose = Number(await bell.getAttribute("data-count"));
  await shortage.getByRole("button", { name: "閉じる" }).focus();
  await page.keyboard.press("Enter");
  await page.waitForTimeout(1500);
  // 項目が消えても、フォーカスは一覧の中の次の項目か鐘に残る
  check(
    await page.evaluate(
      () =>
        (document.activeElement?.closest("#notice-list") ?? null) !== null ||
        document.activeElement?.id === "notice-bell",
    ),
    "閉じて項目が消えても、フォーカスが一覧の中か鐘に残る",
  );
  check(
    (await shortage.count()) === 0 &&
      Number(await bell.getAttribute("data-count")) === countBeforeClose - 1,
    `閉じた知らせは一覧から消え、数の印も 1 つ減って戻らない（${countBeforeClose} 件から）`,
  );
  await closeNotices();
  check((await page.locator("#legend-body li").count()) >= 10, "凡例に区画・建物・印・施設が並ぶ");
  // 電気のデータレイヤーに切り替えると、建物が届いているかどうかの色で塗られる
  const layerPixel = () =>
    pixel(cx + (bx + 0.5 - view.x) * view.zoom, cy + (by + 0.8 - view.y) * view.zoom);
  // 主題図の色（docs/map-style.md の色の表）。値のあるマスは不透明に塗るので、色はほぼそのまま出る。
  // 届いていない建物は #f28b82 に #d93025 の斜線
  const isRed = (c: number[]) => near(c, "#f28b82", 12) || near(c, "#d93025", 12);
  const isGreen = (c: number[]) => near(c, "#81c995", 12);
  const waitColor = async (test: (c: number[]) => boolean) => {
    const until = Date.now() + TIMEOUT_MS;
    let c = await layerPixel();
    while (!test(c) && Date.now() < until) {
      await page.waitForTimeout(100);
      c = await layerPixel();
    }
    return c;
  };
  await chooseLayer(page, "power");
  const layerOff = await waitColor(isRed);
  check(
    isRed(layerOff) && (await page.locator("#layers").getAttribute("data-active")) === "power",
    `電気のレイヤーでは、届いていない建物が赤で塗られる（${layerOff.join(", ")}）`,
  );
  // 道路を (52, 32) から (60, 32) へ延ばし、その下に発電所と浄水場を置く
  await pickTool(page, "road-Small");
  for (const [x, y] of [
    [52, 32],
    [60, 32],
  ] as const) {
    const p = tilePoint(x, y);
    await page.mouse.click(p.x, p.y);
  }
  await page.keyboard.press("Escape");
  // カーソルのマスで中核に置けるかを問い合わせ、答えが届くまで待つ
  const hoverService = async (service: string, x: number, y: number) => {
    await pickTool(page, `service-${service}`);
    const p = tilePoint(x, y);
    await page.mouse.move(p.x - 8, p.y);
    await page.mouse.move(p.x, p.y);
    await page.waitForFunction(
      () => document.querySelector<HTMLElement>("#tool-info")?.textContent?.includes("費用"),
      undefined,
      { timeout: TIMEOUT_MS },
    );
    await page.waitForTimeout(200);
    return {
      placeable: await map.getAttribute("data-service-placeable"),
      rotation: await map.getAttribute("data-service-rotation"),
      info: await page.locator("#tool-info").textContent(),
    };
  };
  const away = await hoverService("WaterPump", 45, 45);
  check(
    away.placeable === "false" && (away.info ?? "").includes("置けない"),
    `道路に面していない場所では、置けないと示す（${away.info}）`,
  );
  // 道路に重ねると、重なったものの名前と、置けないマスが出る
  const onRoad = await hoverService("WaterPump", 56, 32);
  const blocked = Number(await map.getAttribute("data-service-blocked"));
  check(
    onRoad.placeable === "false" && blocked > 0 && (onRoad.info ?? "").includes("道路と重なる"),
    `施設が道路に重なると、何と重なるかと、当たったマスを示す（${blocked} マス、${onRoad.info}）`,
  );
  // 建物の上では、置く前に消える棟の数が出る
  const onHome = await hoverService("WaterPump", bx, 31);
  const demolishes = Number(await map.getAttribute("data-service-demolishes"));
  check(
    onHome.placeable === "true" &&
      demolishes > 0 &&
      (onHome.info ?? "").includes(`消える：建物 ${demolishes} 棟`),
    `施設を建物の上に置く前に、消える棟の数を示す（${onHome.info}）`,
  );
  const place = async (service: string, x: number, y: number) => {
    const hovered = await hoverService(service, x, y);
    check(
      hovered.placeable === "true" && hovered.rotation === "0",
      `${service} は道路に向く向きが自動で選ばれる（向き ${hovered.rotation}）`,
    );
    const p = tilePoint(x, y);
    const before = await outcomeCount();
    await page.mouse.click(p.x, p.y);
    return nextOutcome(before);
  };
  const plant = await place("PowerPlant", 53, 33);
  const pump = await place("WaterPump", 57, 33);
  check(
    plant.outcome === "Applied" && pump.outcome === "Applied",
    `発電所と浄水場を置ける（${plant.text}、${pump.text}）`,
  );
  await waitUnsupplied("zero");
  // 共同の駐車場を置く道具は、置く前に届く範囲（32 マス）と、範囲の中の車を持てない世帯の数を示す。
  // 自宅の枠が足りる街なので、車を持てない世帯は 0 である
  await hoverService("ParkingLot", 55, 33);
  await page
    .waitForFunction(
      () => document.querySelector<HTMLElement>("#map")?.dataset.parkingCarless === "0",
      undefined,
      { timeout: TIMEOUT_MS },
    )
    .catch(() => undefined);
  const parkingInfo = (await page.locator("#tool-info").textContent()) ?? "";
  check(
    parkingInfo.includes("範囲 32 マスの中で車を持てない世帯 0・12 台") &&
      (await map.getAttribute("data-parking-carless")) === "0",
    `共同の駐車場を置く前に、範囲と、範囲の中の車を持てない世帯の数を示す（${parkingInfo}）`,
  );
  await pickTool(page, "none");
  // 施設を置いて余裕が戻ると、建たない理由の知らせは消える。空き区画がない知らせは、別の理由なので残ってよい
  await page
    .waitForFunction(
      () => {
        return document.querySelector('#notice-list [data-notice="stall"]') === null;
      },
      undefined,
      {
        timeout: TIMEOUT_MS,
      },
    )
    .catch(() => undefined);
  check(
    (await growth.count()) === 0,
    `施設を置いて余裕が戻ると、建たない理由の知らせが一覧から消える（${await growth.count()} 件）`,
  );
  // 道路を消して入口を失った浄水場は、孤立した施設として知らせが出る。押すとそこへ移る。
  // 区画が止まっているかは街の育ち方しだいなので、時計を止めてから確かめる
  await pickTool(page, "road-Small");
  for (const [x, y] of [
    [52, 12],
    [60, 12],
  ] as const) {
    const p = tilePoint(x, y);
    await page.mouse.click(p.x, p.y);
  }
  await page.keyboard.press("Escape");
  // 所持金が残り少ないので、安いほうの浄水場を置く
  const cutOff = await place("WaterPump", 53, 13);
  check(cutOff.outcome === "Applied", `つながっていない道路に浄水場を置ける（${cutOff.text}）`);
  await page.locator("#pause").click();
  await hud.and(page.locator("[data-paused=true]")).waitFor({ timeout: TIMEOUT_MS });
  await page.locator('button[data-tool="bulldoze"]').click();
  const beforeRoadCut = await outcomeCount();
  const roadCutFrom = tilePoint(52, 12);
  const roadCutTo = tilePoint(60, 12);
  await page.mouse.move(roadCutFrom.x, roadCutFrom.y);
  await page.mouse.down();
  await page.mouse.move(roadCutTo.x, roadCutTo.y, { steps: 4 });
  await page.mouse.up();
  const roadCut = await nextOutcome(beforeRoadCut);
  check(roadCut.outcome === "Applied", `浄水場の前の道路を消せる（${roadCut.text}）`);
  await page.keyboard.press("Escape");
  await page
    .waitForFunction(
      () =>
        document
          .querySelector<HTMLElement>('#notice-list [data-notice="cut"]')
          ?.textContent?.includes("つながっていない"),
      undefined,
      { timeout: TIMEOUT_MS },
    )
    .catch(() => undefined);
  const cutNotice = noticeItem("cut");
  check(
    (await cutNotice.count()) === 1 &&
      /施設はあるが、街の道路網につながっていない（浄水場 1）/.test(
        (await cutNotice.textContent()) ?? "",
      ),
    `つながっていない浄水場の知らせが一覧に出る（${await cutNotice.textContent()}）`,
  );
  // 孤立した施設の知らせには、その施設へ移るボタンがある
  const beforeCutOff = await mapState();
  await openNotices();
  const cutButton = cutNotice.getByRole("button", { name: /へ移る/ });
  await cutButton.focus();
  let atCutOff = beforeCutOff;
  for (let i = 0; i < 8; i++) {
    await page.keyboard.press("Enter");
    await page.waitForTimeout(300);
    atCutOff = await mapState();
    if (Math.abs(atCutOff.x - 53.5) < 8 && Math.abs(atCutOff.y - 13.5) < 8) {
      break;
    }
  }
  await closeNotices();
  check(
    Math.abs(atCutOff.x - 53.5) < 8 && Math.abs(atCutOff.y - 13.5) < 8,
    `知らせを押すと、つながっていない浄水場へカメラが動く（カメラ ${atCutOff.x.toFixed(1)}, ${atCutOff.y.toFixed(1)}）`,
  );
  await panCameraBy(beforeCutOff.x - atCutOff.x, beforeCutOff.y - atCutOff.y);
  await page.locator("#pause").click();
  await hud.and(page.locator("[data-paused=false]")).waitFor({ timeout: TIMEOUT_MS });
  const layerOn = await waitColor(isGreen);
  check(isGreen(layerOn), `発電所を置くと、届いている緑に変わる（${layerOn.join(", ")}）`);
  // 電気の主題図では地図を白で薄めるが、発電所の敷地は薄めずにそのまま（淡い橙）出す。
  // 水道を選ぶと電気は外れ（一度に 1 つだけ）、発電所は白で薄まる
  const plantPixel = () => {
    const p = tilePoint(54, 34);
    return pixel(p.x, p.y);
  };
  // 発電所の敷地の面は淡い橙（#f8e3cf）で、白の 50% で薄めると #fcf1e7 になる。青の強さが違う
  const isPlainPlant = (c: number[]) => near(c, "#f8e3cf", 3);
  const isWashedPlant = (c: number[]) => near(c, mixHex("#f8e3cf", "#ffffff", 0.5), 3);
  let plantElectric = await plantPixel();
  for (let i = 0; i < 100 && !isPlainPlant(plantElectric); i++) {
    await page.waitForTimeout(100);
    plantElectric = await plantPixel();
  }
  check(
    isPlainPlant(plantElectric),
    `電気の主題図では、発電所の敷地を薄めずにそのまま出す（${plantElectric.join(", ")}）`,
  );
  // 主題図と関係のない地面は白の 50% で薄める
  const groundPoint = tilePoint(45, 45);
  const washedGround = await pixel(groundPoint.x, groundPoint.y);
  check(
    (washedGround[0] ?? 0) >= 245 && (washedGround[1] ?? 0) >= 245 && (washedGround[2] ?? 0) >= 240,
    `電気の主題図では、下の地図を白で薄める（${washedGround.join(", ")}）`,
  );
  check(
    (await page.locator("#theme-legend").getAttribute("data-theme")) === "power" &&
      (await page.locator("#theme-legend li").count()) === 5,
    "電気の主題図の凡例に、建物の届き方と道路の網の釣り合いの 5 つが並ぶ",
  );
  await chooseLayer(page, "water");
  let plantWater = await plantPixel();
  for (let i = 0; i < 100 && !isWashedPlant(plantWater); i++) {
    await page.waitForTimeout(100);
    plantWater = await plantPixel();
  }
  check(
    isWashedPlant(plantWater) &&
      (await page.locator("#layers").getAttribute("data-active")) === "water" &&
      (await page.locator("#theme-legend").getAttribute("data-theme")) === "water" &&
      (await page.locator('#layers button[data-layer="power"]').getAttribute("aria-pressed")) ===
        "false",
    `水道を選ぶと電気は外れ、一度に 1 つだけ出る。発電所は白で薄まる（発電所 ${plantWater.join(", ")}）`,
  );
  // 交通の主題図。(52, 32)〜(60, 32) の小の道路を画面の真ん中に寄せ、段ごとの見せ方を確かめる。
  // 画面の真ん中を中心に拡大縮小するので、カメラの位置は動かない
  await chooseLayer(page, "none");
  const roadX = 56.5;
  const roadY = 32.5;
  const panned = { x: roadX - view.x, y: roadY - view.y };
  await panCameraBy(panned.x, panned.y);
  const roadAt = async (across: number) => {
    const s = await mapState();
    return pixel(cx + (roadX - s.x) * s.zoom, cy + (roadY + across - s.y) * s.zoom);
  };
  // 電気のレイヤーの青い道路と見分けるため、青が弱い緑だけを数える
  const isTrafficGreen = (c: number[]) =>
    (c[1] ?? 0) > 150 && (c[1] ?? 0) > (c[0] ?? 0) + 100 && (c[1] ?? 0) > (c[2] ?? 0) + 60;
  const clickZoom = async (button: string, times: number) => {
    for (let i = 0; i < times; i++) {
      const before = Number(await map.getAttribute("data-zoom"));
      await page.locator(button).click();
      await page.waitForFunction(
        (z) => Number(document.querySelector<HTMLElement>("#map")?.dataset.zoom) !== z,
        before,
      );
    }
    await page.waitForTimeout(600);
    return Number(await map.getAttribute("data-zoom"));
  };
  // 標準の段（倍率 6 から「空いている」の緑が濃さをそろえる）。空いている道路も緑の線で、道路の中に重ねる
  const hyojunZoom = await clickZoom("#zoom-in", 2);
  await chooseLayer(page, "traffic");
  await page.keyboard.press("Escape");
  const untilRoad = Date.now() + TIMEOUT_MS;
  let roadColor = await roadAt(0);
  while (!isTrafficGreen(roadColor) && Date.now() < untilRoad) {
    await page.waitForTimeout(100);
    roadColor = await roadAt(0);
  }
  // 道路の線の外寄り（中心から 0.3 マス）は、マスいっぱいに塗らないので道路の色のまま
  const besideLine = await roadAt(0.3);
  check(
    hyojunZoom >= 6 &&
      hyojunZoom < 10 &&
      isTrafficGreen(roadColor) &&
      !isTrafficGreen(besideLine) &&
      (await page.locator("#layers").getAttribute("data-active")) === "traffic",
    `交通の主題図では、標準の段（倍率 ${hyojunZoom.toFixed(2)}）で空いている道路の中に緑の線を重ねる（中心 ${roadColor.join(", ")}、線の外 ${besideLine.join(", ")}）`,
  );
  // 線は、交通の値が変わったときだけ作り直し、毎フレームは作らない。
  // 等速では交通の版がめったに変わらず、間引きが壊れていても通るので、測るあいだだけ最高速で進める
  const builds = async () => Number(await map.getAttribute("data-traffic-builds"));
  await setSpeed(FAST_SPEED);
  const buildsBefore = await builds();
  const startedAt = await page.evaluate(() => performance.now());
  await page.waitForTimeout(2_000);
  const buildsAfter = await builds();
  const elapsed = (await page.evaluate(() => performance.now())) - startedAt;
  await setSpeed(1);
  const perSecond = ((buildsAfter - buildsBefore) * 1000) / elapsed;
  check(
    buildsAfter > 0 && perSecond <= 4,
    `交通の線は毎フレームではなく、値が変わったときだけ作り直す（${perSecond.toFixed(1)} 回/秒、これまでに ${buildsAfter} 回）`,
  );
  // 引きの段では「空いている」を描かない。凡例からも外す
  const hikiZoom = await clickZoom("#zoom-out", 4);
  const hiki = await roadAt(0);
  const hikiLegend = await page.locator("#theme-legend li").allTextContents();
  check(
    hikiZoom < 4 && !isTrafficGreen(hiki) && !hikiLegend.join().includes("空いている"),
    `引きの段（倍率 ${hikiZoom.toFixed(2)}）では、空いている道路に緑の線を描かず、凡例にも出さない（${hiki.join(", ")}、凡例 ${hikiLegend.join("・")}）`,
  );
  // 寄りの段では、道路の中の線をやめ、車道の両端の縁石の内側に帯を引く
  const yoriZoom = await clickZoom("#zoom-in", 6);
  await page.waitForTimeout(500);
  // 小の道路の車道の半分の幅は 0.22 マスで、帯の真ん中はその 0.03 マス内側
  const bandPixels = [await roadAt(-0.19), await roadAt(0.19)];
  const isBandGreen = (c: number[]) =>
    (c[1] ?? 0) > (c[0] ?? 0) + 50 && (c[1] ?? 0) > (c[2] ?? 0) + 50;
  const yori = await roadAt(0);
  check(
    yoriZoom >= 14 && bandPixels.every(isBandGreen) && !isTrafficGreen(yori),
    `寄りの段（倍率 ${yoriZoom.toFixed(2)}）では、車道の両端に緑の帯を引き、道路の中の線は描かない（帯 ${bandPixels.map((c) => c.join(",")).join(" ")}、中心 ${yori.join(", ")}）`,
  );
  const restoredZoom = await clickZoom("#zoom-out", 4);
  await panCameraBy(-panned.x, -panned.y);
  const back = await mapState();
  check(
    Math.abs(restoredZoom - view.zoom) < 1e-6 &&
      Math.abs(back.x - view.x) < 0.2 &&
      Math.abs(back.y - view.y) < 0.2,
    `倍率とカメラを元に戻した（倍率 ${restoredZoom}、カメラ ${back.x.toFixed(2)}, ${back.y.toFixed(2)}）`,
  );
  // 交通から離すと、線は消える
  await chooseLayer(page, "none");
  await page.keyboard.press("Escape");
  await page.waitForTimeout(100);
  const offRoad = await (async () => {
    const p = tilePoint(56, 32);
    return pixel(p.x, p.y);
  })();
  check(
    !isTrafficGreen(offRoad),
    `主題図を「なし」に戻すと、交通の線は消える（${offRoad.join(", ")}）`,
  );
  const markAfter = await markPixels();
  // 発電所の敷地は、どの段でも淡い橙の面（#f8e3cf）で描かれる
  const plantColor = await colorOfTile(54, 34);
  check(
    !anyYellow(markAfter) && near(plantColor, "#f8e3cf", 3),
    `施設の敷地が淡い橙で描かれ、建物に供給が届いて印が消える（敷地 ${plantColor.join(", ")}、印の場所 ${markAfter.map((c) => c.join(",")).join(" ")}）`,
  );
  // 発電所の記号は、敷地の中心に、地図の上に重ねたラベルの canvas に橙の丸（#e8710a）で描かれる。
  // 丸の左寄り（半径 8px の丸で、絵の稲妻より外）を読む。ラベルの置き場所が決まったあとに描かれるので、橙になるまで待つ
  const symbolAt = {
    x: cx + (55 - view.x) * view.zoom - 5,
    y: cy + (35 - view.y) * view.zoom,
  };
  const symbolPixel = () =>
    page.evaluate((at) => {
      const canvas = document.querySelector<HTMLCanvasElement>("#labels");
      const dpr = window.devicePixelRatio;
      const d = canvas
        ?.getContext("2d")
        ?.getImageData(Math.round(at.x * dpr), Math.round(at.y * dpr), 1, 1).data;
      return [d?.[0] ?? 0, d?.[1] ?? 0, d?.[2] ?? 0, d?.[3] ?? 0];
    }, symbolAt);
  const untilSymbol = Date.now() + TIMEOUT_MS;
  let symbolColor = await symbolPixel();
  while (!near(symbolColor, "#e8710a", 4) && Date.now() < untilSymbol) {
    await page.waitForTimeout(100);
    symbolColor = await symbolPixel();
  }
  check(
    near(symbolColor, "#e8710a", 4),
    `発電所の記号が橙の丸で描かれる（${symbolColor.join(", ")}）`,
  );
  // 「見る」で建物を押すと様子のパネルが出て、何もないところを押すと閉じる
  await page.locator('button[data-tool="none"]').click();
  const inspector = page.locator("#inspector");
  const building = tilePoint(bx, by);
  await page.mouse.click(building.x, building.y);
  await page.waitForFunction(
    () => document.querySelector<HTMLElement>("#inspector")?.dataset.title?.startsWith("住宅"),
    undefined,
    { timeout: TIMEOUT_MS },
  );
  const homeRows = (await inspector.locator("dt").allTextContents()).join(",");
  check(
    homeRows.includes("世帯") && homeRows.includes("電気") && homeRows.includes("水道"),
    `住宅を押すと、世帯と電気と水道が出る（${homeRows}）`,
  );
  // 住宅の欄は行が多く、地図の左側に重なって次に押すマスを隠すので、先に閉じる
  await page.locator("[data-inspector-close]").click();
  await inspector.waitFor({ state: "hidden", timeout: TIMEOUT_MS });
  await page.waitForTimeout(800);
  const plantTile = tilePoint(54, 34);
  await page.mouse.click(plantTile.x, plantTile.y);
  await page.waitForFunction(
    () => document.querySelector<HTMLElement>("#inspector")?.dataset.title === "発電所",
    undefined,
    { timeout: TIMEOUT_MS },
  );
  await page.locator("[data-inspector-close]").click();
  check(await inspector.isHidden(), "閉じるボタンでパネルが閉じる");
  await page.mouse.click(building.x, building.y);
  await inspector.waitFor({ state: "visible", timeout: TIMEOUT_MS });
  // 帯と欄を積む入れ物は、いちばん広い欄の幅まで広がる。欄のない透明な所では、下の地図に届く
  const beside = await page.evaluate(() => {
    const panel = document.querySelector("#inspector")?.getBoundingClientRect();
    const stack = document.querySelector("#overlay")?.getBoundingClientRect();
    if (panel === undefined || stack === undefined) return null;
    const x = panel.right + 4;
    return {
      inside: x < stack.right,
      hit: document.elementFromPoint(x, panel.bottom - 20)?.id ?? "",
    };
  });
  check(
    beside?.inside === true && beside.hit === "map",
    `検査の欄の右の透明な所では、地図を押せる（${JSON.stringify(beside)}）`,
  );
  const empty = tilePoint(60, 50);
  await page.mouse.click(empty.x, empty.y);
  await inspector.waitFor({ state: "hidden", timeout: TIMEOUT_MS });
  check(true, "何もないところを押すとパネルが閉じる");
  // 施設の前の道路を消すと、つながりが切れて印がまた出る
  await page.locator('button[data-tool="bulldoze"]').click();
  const cut = tilePoint(59, 32);
  const beforeCut = await outcomeCount();
  await page.mouse.click(cut.x, cut.y);
  const cutResult = await nextOutcome(beforeCut);
  await waitUnsupplied("some");
  check(
    cutResult.outcome === "Applied" && (await unsupplied()) > 0,
    `施設の前の道路を消すと印がまた出る（${await unsupplied()} 棟）`,
  );
  await page.locator('button[data-tool="none"]').click();

  // 細部の段（倍率 32 から上）に入るまでは、細部の頂点を作らない。上限の 128 まで寄ると、住宅に寄棟の屋根の線を描き足す
  check(
    (await map.getAttribute("data-detail-builds")) === null,
    "細部の段より引いているあいだは、細部の頂点を作らない",
  );
  // 屋根を置く本体（駐車場に切り欠いた所を除いたいちばん広い長方形）の右下の角から 45 度に隅棟が延びる。
  // 角から 0.15 マス先の、隅棟の上と脇を比べる。左上のマスには電気と水道の印が重なることがあるので、右下の角に寄って見る
  const [, , rx1 = bx, ry1 = by] = ((await map.getAttribute("data-first-roof")) ?? "")
    .split(",")
    .map(Number);
  const corner = tilePoint(Math.floor(rx1 - 0.01), Math.floor(ry1 - 0.01));
  await page.mouse.move(corner.x, corner.y);
  for (let i = 0; i < 20; i++) {
    await page.mouse.wheel(0, -400);
  }
  await page.waitForFunction(
    (max) => Number(document.querySelector<HTMLElement>("#map")?.dataset.zoom) === max,
    MAX_ZOOM,
    { timeout: TIMEOUT_MS },
  );
  await page.waitForTimeout(300);
  const fine = await mapState();
  const at = (wx: number, wy: number) => ({
    x: cx + (wx - fine.x) * fine.zoom,
    y: cy + (wy - fine.y) * fine.zoom,
  });
  const ridgeAt = at(rx1 - 0.15, ry1 - 0.15);
  const ridgeArea = await pixels(
    [-1, 0, 1].flatMap((dx) => [-1, 0, 1].map((dy) => ({ x: ridgeAt.x + dx, y: ridgeAt.y + dy }))),
  );
  const besideRidge = at(rx1 - 0.18, ry1 - 0.04);
  const roofSide = await pixel(besideRidge.x, besideRidge.y);
  check(
    Number(await map.getAttribute("data-detail-roofs")) > 0 &&
      ridgeArea.some((c) => near(c, "#a7c18e", 8)) &&
      near(roofSide, "#d3e3c0", 8),
    `上限の倍率 ${fine.zoom} まで寄れ、住宅に屋根の線を描き足す（線 ${ridgeArea.map((c) => c.join(",")).join(" ")}、脇 ${roofSide.join(", ")}）`,
  );

  await page.mouse.move(cx, cy);
  for (let i = 0; i < 20; i++) {
    await page.mouse.wheel(0, 400);
  }
  await page.waitForFunction(
    (min) => Number(document.querySelector<HTMLElement>("#map")?.dataset.zoom) === min,
    MIN_ZOOM,
    { timeout: TIMEOUT_MS },
  );
  await waitAllDrawn();
  const out = await mapState();
  check(out.zoom === MIN_ZOOM, `縮小は下限 ${MIN_ZOOM} で止まる（${out.zoom}）`);
  // 倍率 1 では 1 ピクセルが 8m なので、140px に収まる 1、2、5 の長さは 1 km になる
  const scale = page.locator("#scale");
  check(
    (await scale.getAttribute("data-meters")) === "1000" &&
      (await scale.getAttribute("data-px")) === "125" &&
      ((await scale.locator("[data-scale-label]").textContent()) ?? "") === "1 km" &&
      (await page.locator("#zoom-out").isDisabled()) &&
      !(await page.locator("#zoom-in").isDisabled()),
    "下限では、縮尺の物差しが 1 km（125px）を示し、縮小のボタンだけが押せない",
  );
  check(
    out.drawn > first.drawn,
    `縮小すると、まわりのチャンクも届いて描かれる（${first.drawn} 枚から ${out.drawn} 枚）`,
  );
  // 中心から 300 マス右は、買っていない土地
  const unowned = await pixel(cx + 300, cy);
  // 買っていない土地は、#e6e3db の地に #d9d5ca の斜線を引く。斜線の上でも地の上でも、買った土地の色とは違う
  check(
    (near(unowned, "#e6e3db", 2) || near(unowned, "#d9d5ca", 2)) && !near(unowned, GROUND_HEX, 2),
    `買っていない土地は斜線のある別の色で描かれる（${unowned.join(", ")}）`,
  );

  const anchor = { x: cx + 200, y: cy + 100 };
  const worldAt = (s: Awaited<ReturnType<typeof mapState>>) => ({
    x: s.x + (anchor.x - cx) / s.zoom,
    y: s.y + (anchor.y - cy) / s.zoom,
  });
  await page.mouse.move(anchor.x, anchor.y);
  await page.mouse.wheel(0, -300);
  await page.waitForFunction(
    (min) => Number(document.querySelector<HTMLElement>("#map")?.dataset.zoom) > min,
    MIN_ZOOM,
    { timeout: TIMEOUT_MS },
  );
  const zoomed = await mapState();
  const before = worldAt(out);
  const after = worldAt(zoomed);
  check(
    Math.abs(before.x - after.x) < 0.01 && Math.abs(before.y - after.y) < 0.01,
    `拡大してもカーソルの下の点は動かない（${before.x.toFixed(2)}, ${before.y.toFixed(2)} → ${after.x.toFixed(2)}, ${after.y.toFixed(2)}）`,
  );

  await page.mouse.move(cx, cy);
  await page.mouse.down();
  await page.mouse.move(cx + 100, cy + 50, { steps: 5 });
  await page.mouse.up();
  await page.waitForFunction(
    (x) => Number(document.querySelector<HTMLElement>("#map")?.dataset.cameraX) !== x,
    zoomed.x,
    { timeout: TIMEOUT_MS },
  );
  const dragged = await mapState();
  check(
    Math.abs(zoomed.x - dragged.x - 100 / zoomed.zoom) < 0.01 &&
      Math.abs(zoomed.y - dragged.y - 50 / zoomed.zoom) < 0.01,
    `ドラッグした分だけ地図が動く（${(zoomed.x - dragged.x).toFixed(2)}, ${(zoomed.y - dragged.y).toFixed(2)} マス）`,
  );

  for (let i = 0; i < 20; i++) {
    await page.mouse.wheel(0, -400);
  }
  await page.waitForFunction(
    (max) => Number(document.querySelector<HTMLElement>("#map")?.dataset.zoom) === max,
    MAX_ZOOM,
    { timeout: TIMEOUT_MS },
  );
  check((await mapState()).zoom === MAX_ZOOM, `拡大は上限 ${MAX_ZOOM} で止まる`);
  // 拡大縮小のボタンは、画面の真ん中を動かさずに 1.5 倍ずつ変え、物差しも追う
  await page.waitForFunction(
    () => document.querySelector<HTMLElement>("#scale")?.dataset.meters === "5",
    undefined,
    { timeout: TIMEOUT_MS },
  );
  const atMax = await mapState();
  check(
    (await page.locator("#zoom-in").isDisabled()) &&
      !(await page.locator("#zoom-out").isDisabled()) &&
      (await scale.getAttribute("data-px")) === "80",
    "上限では、拡大のボタンだけが押せず、物差しは 5 m（80px）を示す",
  );
  await page.locator("#zoom-out").click();
  await page.waitForFunction(
    (max) => Number(document.querySelector<HTMLElement>("#map")?.dataset.zoom) < max,
    MAX_ZOOM,
    { timeout: TIMEOUT_MS },
  );
  const smaller = await mapState();
  check(
    Math.abs(smaller.zoom - MAX_ZOOM / 1.5) < 0.01 &&
      Math.abs(smaller.x - atMax.x) < 0.01 &&
      Math.abs(smaller.y - atMax.y) < 0.01,
    `縮小のボタンで画面の真ん中を動かさずに 1.5 分の 1 になる（${smaller.zoom.toFixed(2)}）`,
  );
  await page.waitForFunction(
    () => document.querySelector<HTMLElement>("#scale")?.dataset.meters === "10",
    undefined,
    { timeout: TIMEOUT_MS },
  );
  check(
    (await scale.getAttribute("data-px")) === "107" &&
      ((await scale.locator("[data-scale-label]").textContent()) ?? "") === "10 m",
    "倍率が下がると、物差しは 10 m（107px）に変わる",
  );
  await page.locator("#zoom-in").click();
  await page.waitForFunction(
    (max) => Number(document.querySelector<HTMLElement>("#map")?.dataset.zoom) === max,
    MAX_ZOOM,
    { timeout: TIMEOUT_MS },
  );
  check(true, "拡大のボタンで上限まで戻る");

  // 収支のパネルは閉じていて、開くと税率を変えられる。変えた税率は記録に入り、下の再生でも同じ状態になる
  const finance = page.locator("#finance");
  await finance.and(page.locator("[data-net]")).waitFor({ state: "attached", timeout: TIMEOUT_MS });
  check(!(await finance.isVisible()), "収支のパネルは閉じて始まる");
  await page.locator("#finance-toggle").click();
  const resRow = finance.locator('[data-zone="Residential"]');
  check((await resRow.getAttribute("data-permille")) === "100", "住宅の税率は 10% で始まる");
  const netBefore = Number(await finance.getAttribute("data-net"));
  check(
    (await finance.getAttribute("data-deficit")) === String(netBefore < 0) &&
      (await hud.getAttribute("data-deficit")) === String(netBefore < 0),
    `赤字かどうかがパネルと所持金の横に出る（差し引き ${netBefore}）`,
  );
  await resRow.getByLabel("住宅の税率を上げる").click();
  await resRow.getByLabel("住宅の税率を上げる").click();
  await page.waitForFunction(
    () =>
      document.querySelector<HTMLElement>('#finance [data-zone="Residential"]')?.dataset
        .permille === "120",
    undefined,
    { timeout: TIMEOUT_MS },
  );
  check(
    (await resRow.locator(".finance-rate").textContent()) === "12%" &&
      (await page.locator("#tool-message").getAttribute("data-command")) === "SetTaxRate" &&
      (await page.locator("#tool-message").getAttribute("data-outcome")) === "Applied",
    "税率を 1% ずつ上げると中核が受け付け、パネルの税率が変わる",
  );
  await resRow.getByLabel("住宅の税率を下げる").click();
  await page.waitForFunction(
    () =>
      document.querySelector<HTMLElement>('#finance [data-zone="Residential"]')?.dataset
        .permille === "110",
    undefined,
    { timeout: TIMEOUT_MS },
  );
  check(true, "税率を下げると 11% に戻る");

  // 道具の帯は 8 つのボタンで、道路などの種類は押すと開く 2 段目で選ぶ
  const toolLabels = await page.locator("#toolbar .tool").allTextContents();
  check(
    toolLabels.join(",") === "見る,道路,区画,施設,鉄道,信号,土地,取り壊す",
    `道具の帯は 8 つのボタンが並ぶ（${toolLabels.join(",")}）`,
  );
  const roadMenu = page.locator("#menu-road");
  check(!(await roadMenu.isVisible()), "道路の 2 段目は閉じて始まる");
  await page.locator('button[data-menu="road"]').click();
  check(
    (await roadMenu.isVisible()) &&
      (await page.locator('button[data-menu="road"]').getAttribute("aria-expanded")) === "true" &&
      (await page.locator('#menu-road button[data-tool^="road-"]').count()) === 3 &&
      (await page.locator('#menu-road button[data-tool^="upgrade-"]').count()) === 3,
    "「道路」を押すと、道路の種類と、種類を変える道具の 2 段目が開く",
  );
  await page.locator('button[data-tool="upgrade-Large"]').click();
  check(
    (await map.getAttribute("data-tool")) === "upgrade-Large" &&
      (await page.locator('button[data-menu="road"]').getAttribute("aria-pressed")) === "true" &&
      (await page.locator('button[data-tool="none"]').getAttribute("aria-pressed")) === "false",
    "2 段目で選ぶと、帯の「道路」が押した状態になる",
  );
  await page.keyboard.press("Escape");
  check(!(await roadMenu.isVisible()), "Esc で 2 段目が閉じる");
  await page.locator('button[data-tool="none"]').click();
  check(
    (await page.locator('button[data-menu="road"]').getAttribute("aria-pressed")) === "false",
    "「見る」に戻すと、帯の「道路」の押した状態が外れる",
  );
  // キーボードで開くと、フォーカスが 2 段目の中へ動き、Esc で入口のボタンへ戻る
  await page.locator('button[data-menu="zone"]').focus();
  await page.keyboard.press("Enter");
  check(
    await page.evaluate(() => document.activeElement?.closest("#menu-zone") !== null),
    "キーボードで 2 段目を開くと、フォーカスが中のボタンへ動く",
  );
  await page.keyboard.press("Escape");
  check(
    (await page.evaluate(() => document.activeElement?.getAttribute("data-menu"))) === "zone",
    "Esc で閉じると、フォーカスが入口のボタンへ戻る",
  );
  // レイヤーのパネルも、ボタンで開いて Esc か外を押して閉じる
  await page.locator("#layers-open").click();
  check(
    (await page.locator("#layer-panel").isVisible()) &&
      (await page.locator("#layers button").count()) === 10 &&
      (await page.locator("#layer-panel #legend").count()) === 1,
    "レイヤーのボタンで、なし、交通、電気、水道、駐車場、公共交通、騒音、汚染、公園、需要を選ぶパネルが開き、凡例も中にある",
  );
  await page.mouse.click(cx, cy);
  check(!(await page.locator("#layer-panel").isVisible()), "パネルの外（地図）を押すと閉じる");

  // フィードバックを送り、保存した記録を chizu-cli で再生する
  await page.locator("#feedback-open").click();
  await hud.and(page.locator("[data-paused=true]")).waitFor({ timeout: TIMEOUT_MS });
  await page.locator("#feedback-note").fill("道路の色が見分けにくい");
  await page.locator("#feedback-send").click();
  const result = page.locator("#feedback-result");
  await result.and(page.locator("[data-saved]")).waitFor({ timeout: TIMEOUT_MS });
  const saved = (await result.getAttribute("data-saved")) ?? "";
  const files = ["note.md", "screenshot.png", "state.json", "commands.rec"];
  check(
    saved.startsWith(feedbackDir) && files.every((f) => existsSync(join(saved, f))),
    `フィードバックが 4 つのファイルとして保存される（${saved}）`,
  );
  const fb: {
    seed: string;
    tick: number;
    stateHash: string;
    camera?: { zoom?: unknown };
  } = JSON.parse(readFileSync(join(saved, "state.json"), "utf8"));
  const png = readFileSync(join(saved, "screenshot.png"));
  check(
    png.subarray(1, 4).toString() === "PNG" && png.length > 1000,
    `スクリーンショットが PNG で保存される（${png.length} バイト）`,
  );
  check(
    readFileSync(join(saved, "note.md"), "utf8").includes("道路の色が見分けにくい") &&
      typeof fb.camera?.zoom === "number",
    "書いた文とカメラの位置が保存される",
  );
  const replayed = chizuCli([join(saved, "commands.rec"), fb.seed, String(fb.tick)]).trim();
  check(
    replayed === fb.stateHash,
    `保存した記録を chizu-cli で再生すると同じ状態ハッシュになる（${replayed} と ${fb.stateHash}、tick ${fb.tick}）`,
  );
  // 開く前は動いていたので、閉じると再開する
  await page.locator('#feedback button[value="close"]').click();
  await hud.and(page.locator("[data-paused=false]")).waitFor({ timeout: TIMEOUT_MS });
  const afterClose = await ticksIn(500);
  check(afterClose > 0, `フィードバックの欄を閉じると再開する（${afterClose} tick）`);

  await page.close();
}

const browser = await chromium.launch({ executablePath: findOnPath("chrome-headless-shell") });

try {
  if (runs("city")) {
    await checkCity(await browser.newPage(), url);
  }
  if (runs("screen")) {
    await checkHudPanel(await browser.newPage(), url);
    // 歩く人を出す道具は記録に入らず、checkCity の再生の確かめと食い違うので、別のページで確かめる
    await checkDevWalks(await browser.newPage(), url);
    await checkRail(await browser.newPage(), url);
    await checkLabels(await browser.newPage(), url);
  }
  if (runs("trains")) {
    await checkTrains(await browser.newPage(), url);
    await checkCrossings(await browser.newPage(), url);
  }
} finally {
  await browser.close();
  await server?.close();
  rmSync(feedbackDir, { recursive: true, force: true });
}

if (failures.length > 0) {
  console.error(`test:wasm は ${failures.length} 件失敗した`);
  process.exit(1);
}
