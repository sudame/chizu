import { pickTool } from "../scripts/ui.ts";
import { stageWeights } from "../src/map/stages.ts";
import { ROAD, T_JUNCTION } from "./cities.ts";
import type { Command } from "./city.ts";
import { GROUND, mixHex } from "./colors.ts";
import { expect, type Game, test } from "./fixtures.ts";

/** 外部接続の高速道路も数えるので、道路網が届けば 0 にはならない。 */
async function roadSegments(game: Game): Promise<number> {
  await expect(game.map).toHaveAttribute("data-road-segments", /^[1-9]/);
  return Number(await game.map.getAttribute("data-road-segments"));
}

/** 引きの段では、小の道路の色を地面の色に寄せて薄くする。区間の途中もノードも同じ色になる。 */
const roadColor = async (game: Game) =>
  mixHex(GROUND, "#ffffff", stageWeights((await game.camera()).zoom).minorRoad);

/** 縦に 1 マスずらした終点は横に寄せるので、(12, 32) から (52, 32) への小の道路になる。 */
async function drawRoad(game: Game) {
  await game.clickTile(12, 32);
  await game.hoverTile(52, 33);
  const cost = Number(await game.map.getAttribute("data-preview-cost"));
  const result = await game.outcomeOf(() => game.clickTile(52, 33));
  await game.page.keyboard.press("Escape");
  return { cost, result };
}

test("止めた街でも道路を引け、見積もりの分だけ所持金が減り、地図に描かれる", async ({
  page,
  game,
}) => {
  await game.open([], 1);
  await game.hideTheme();
  await game.expectColor(32.5, 32.5, GROUND, 4);
  const [segments, money, tick] = [await roadSegments(game), await game.money(), await game.tick()];
  await pickTool(page, "road-Small");
  const { cost, result } = await drawRoad(game);
  expect(result.outcome).toBe("Applied");
  expect(cost).toBe(40 * 250);
  await expect(game.map).toHaveAttribute("data-road-segments", String(segments + 1));
  await expect(page.locator("#hud")).toHaveAttribute("data-money", String(money - cost));
  expect(await game.tick()).toBe(tick);
  // 出したままの地図が描き直される。カーソルのある道路には印が重なるので、離してから読む
  await game.hoverTile(32, 5);
  await game.expectColor(32.5, 32.5, await roadColor(game), 3);
});

test("動いている街でも道路を引ける", async ({ page, game }) => {
  await game.open([], 1);
  const segments = await roadSegments(game);
  await game.resume();
  await pickTool(page, "road-Small");
  expect((await drawRoad(game)).result.outcome).toBe("Applied");
  await expect(game.map).toHaveAttribute("data-road-segments", String(segments + 1));
});

test("引いた道路が、引いたマスにだけ描かれる", async ({ game }) => {
  await game.open([ROAD], 1);
  await game.hideTheme();
  const road = await roadColor(game);
  for (const x of [12, 32, 52]) {
    await game.expectColor(x + 0.5, 32.5, road, 3);
  }
  for (const [x, y] of [
    [32, 31],
    [32, 33],
    [10, 32],
    [54, 32],
  ] as const) {
    await game.expectColor(x + 0.5, y + 0.5, GROUND, 4);
  }
});

test("同じ場所に引くと、理由つきで断られる", async ({ page, game }) => {
  await game.open([ROAD], 1);
  await pickTool(page, "road-Small");
  const { result } = await drawRoad(game);
  expect(result.outcome).toBe("Denied");
  expect(result.text).toContain("重なる");
});

test("既存の道路の 1 マス手前で離すと、つながる", async ({ page, game }) => {
  await game.open([ROAD], 1);
  const segments = await roadSegments(game);
  const info = page.locator("#tool-info");
  await pickTool(page, "road-Small");
  await game.clickTile(30, 20);
  await game.hoverTile(40, 20);
  await expect(info).toContainText("つながらない");
  await game.hoverTile(30, 31);
  await expect(info).toContainText("長さ 12 マス");
  await expect(info).not.toContainText("つながらない");
  const result = await game.outcomeOf(() => game.clickTile(30, 31));
  expect(result.outcome).toBe("Applied");
  // 新しい道路 1 本と、つながった既存の道路が分かれた 1 本で、区間が 2 本増える
  await expect(game.map).toHaveAttribute("data-road-segments", String(segments + 2));
});

test("交差点に信号を置くと、腕ごとの灯火が描かれる", async ({ page, game }) => {
  await game.open(T_JUNCTION, 1);
  await pickTool(page, "signal-on");
  const result = await game.outcomeOf(() => game.clickTile(30, 32));
  expect(result).toMatchObject({ command: "SetSignal", outcome: "Applied", text: "信号を置いた" });
  await expect(game.map).toHaveAttribute("data-signal-arms", "3");
});

test("信号を置ける交差点に印が付き、少し外して押しても置ける", async ({ page, game }) => {
  await game.open(T_JUNCTION, 1);
  await pickTool(page, "signal-on");
  await expect(game.map).toHaveAttribute("data-signal-targets", "1");
  const p = await game.screenOf(30.5, 32.5);
  const result = await game.outcomeOf(() => page.mouse.click(p.x + 8, p.y + 8));
  expect(result.outcome).toBe("Applied");
  await expect(game.map).toHaveAttribute("data-signal-targets", "0");
  const again = await game.outcomeOf(() => page.mouse.click(p.x + 8, p.y + 8));
  // もう信号のある交差点は、そのまま断る。となりの交差点へは移さない
  expect(again.outcome).toBe("Denied");
});

test("信号を外すと、灯火が描かれなくなる", async ({ page, game }) => {
  await game.open([...T_JUNCTION, { type: "SetSignal", at: [30, 32], on: true }], 1);
  await expect(game.map).toHaveAttribute("data-signal-arms", "3");
  await pickTool(page, "signal-off");
  const result = await game.outcomeOf(() => game.clickTile(30, 32));
  expect(result).toMatchObject({ outcome: "Applied", text: "信号を外した" });
  await expect(game.map).toHaveAttribute("data-signal-arms", "0");
});

test("交差点のないマスには、信号を置けない", async ({ page, game }) => {
  await game.open(T_JUNCTION, 1);
  await pickTool(page, "signal-on");
  const result = await game.outcomeOf(() => game.clickTile(40, 32));
  expect(result.outcome).toBe("Rejected");
  expect(result.text).toContain("交差点がない");
});

/** T 字路 (30, 32) の北の腕の、縞の真ん中（交差点のマスの中心から北へ約 0.38 マス）を押す。 */
async function clickNorthCrosswalk(game: Game): Promise<void> {
  const p = await game.screenOf(30.5, 32.5 - 0.38);
  await game.page.mouse.move(p.x, p.y, { steps: 2 });
  await game.page.mouse.click(p.x, p.y);
}

test("交差点の腕の横断歩道を外せる", async ({ page, game }) => {
  await game.open(T_JUNCTION, 1);
  await expect(game.map).toHaveAttribute("data-removed-crosswalks", "0");
  await pickTool(page, "crosswalk-off");
  const result = await game.outcomeOf(() => clickNorthCrosswalk(game));
  expect(result).toMatchObject({
    command: "SetCrosswalk",
    outcome: "Applied",
    text: "横断歩道を外した",
  });
  await expect(game.map).toHaveAttribute("data-removed-crosswalks", "1");
});

test("外した横断歩道を戻せる", async ({ page, game }) => {
  await game.open([...T_JUNCTION, { type: "SetCrosswalk", at: [30, 32], arm: "N", on: false }], 1);
  await expect(game.map).toHaveAttribute("data-removed-crosswalks", "1");
  await pickTool(page, "crosswalk-on");
  const result = await game.outcomeOf(() => clickNorthCrosswalk(game));
  expect(result).toMatchObject({ outcome: "Applied", text: "横断歩道を戻した" });
  await expect(game.map).toHaveAttribute("data-removed-crosswalks", "0");
});

/** T 字路 (30, 32) の東の腕の、右折レーンの所を押す。東から来る車は、北へ右折する。 */
async function clickEastTurnLane(game: Game): Promise<void> {
  const p = await game.screenOf(33, 32.7);
  await game.page.mouse.move(p.x, p.y, { steps: 2 });
  await game.page.mouse.click(p.x, p.y);
}

test("交差点の腕を押すと、費用を払って右折レーンが付き、地図に描かれる", async ({ page, game }) => {
  await game.open(T_JUNCTION, 1);
  const money = await game.money();
  await pickTool(page, "turn-lane-on");
  // 西の腕の右には道がなく、作れるのは東と北の腕だけである
  await expect(game.map).toHaveAttribute("data-turn-lane-targets", "2");
  const result = await game.outcomeOf(() => clickEastTurnLane(game));
  expect(result).toMatchObject({
    command: "SetTurnLane",
    outcome: "Applied",
    text: "右折レーンを足した",
  });
  await expect(game.map).toHaveAttribute("data-turn-lanes", "1");
  await expect(game.map).toHaveAttribute("data-turn-lane-targets", "1");
  await expect(page.locator("#hud")).toHaveAttribute("data-money", String(money - 1500));
});

test("右折レーンを外せる", async ({ page, game }) => {
  await game.open([...T_JUNCTION, { type: "SetTurnLane", at: [30, 32], arm: "E", on: true }], 1);
  await expect(game.map).toHaveAttribute("data-turn-lanes", "1");
  await pickTool(page, "turn-lane-off");
  const result = await game.outcomeOf(() => clickEastTurnLane(game));
  expect(result).toMatchObject({ outcome: "Applied", text: "右折レーンを外した" });
  await expect(game.map).toHaveAttribute("data-turn-lanes", "0");
});

test("取り壊しは、消える区間の全体を先に示し、消すと見積もりが新しい街のものに変わる", async ({
  page,
  game,
}) => {
  await game.open([ROAD], 1);
  await game.hideTheme();
  await pickTool(page, "bulldoze");
  const p = await game.screenOf(20.5, 32.5);
  await page.mouse.move(p.x, p.y);
  await page.mouse.down();
  await page.mouse.move(p.x + 1, p.y, { steps: 2 });
  await expect
    .poll(async () => Number(await game.map.getAttribute("data-bulldoze-road-tiles")))
    .toBeGreaterThan(1);
  await expect(game.map).not.toHaveAttribute("data-bulldoze-segments", "0");
  await expect(page.locator("#tool-info")).toHaveText(/^消える：道路/);
  // 引きずった 1 マスの外の、消える区間も赤く塗る
  await expect
    .poll(async () => {
      const [r, g, b] = await game.colorAt(25.5, 32.5);
      return r - Math.max(g, b);
    })
    .toBeGreaterThan(40);
  await game.outcomeOf(() => page.mouse.up());
  await expect(game.map).toHaveAttribute("data-bulldoze-road-tiles", "0");
});

test("取り壊しで囲んだ道路が消える", async ({ page, game }) => {
  await game.open([ROAD], 1);
  await game.hideTheme();
  await game.expectColor(32.5, 32.5, await roadColor(game), 3);
  const segments = await roadSegments(game);
  await pickTool(page, "bulldoze");
  const result = await game.outcomeOf(() => game.dragTiles([7, 27], [57, 37]));
  expect(result).toMatchObject({ command: "Bulldoze", outcome: "Applied" });
  await expect(game.map).toHaveAttribute("data-road-segments", String(segments - 1));
  await game.expectColor(32.5, 32.5, GROUND, 4);
});

test("断られた道路の終点からは続かず、もとの始点から引き直せる", async ({ page, game }) => {
  await game.open([], 1);
  const segments = await roadSegments(game);
  await game.panTo(52, 110);
  await pickTool(page, "road-Small");
  await game.clickTile(52, 100);
  // 買った土地は y = 127 まで
  await game.hoverTile(52, 134);
  await expect(game.map).toHaveAttribute("data-road-placeable", "false");
  await expect(page.locator("#tool-info")).toContainText("買っていない土地を通る");
  const refused = await game.outcomeOf(() => game.clickTile(52, 134));
  expect(refused.outcome).toBe("Denied");
  await game.hoverTile(60, 100);
  await expect(game.map).toHaveAttribute("data-road-placeable", "true");
  const redone = await game.outcomeOf(() => game.clickTile(60, 100));
  expect(redone.outcome).toBe("Applied");
  await expect(game.map).toHaveAttribute("data-preview-cost", "0");
  await expect(game.map).toHaveAttribute("data-road-segments", String(segments + 1));
});

test("引いた画面で高速道路の途中を押しても、つなげる端から道路が始まる", async ({ page, game }) => {
  await game.start();
  // 印は大きさのない点に描くので、見えるかではなく隠していないかを見る
  await expect(page.locator("#first-marker")).not.toHaveAttribute("hidden");
  await game.waitAllDrawn();
  await pickTool(page, "road-Medium");
  await game.clickTile(40, 133);
  await game.clickTile(40, 100);
  await expect(page.locator("#first-steps")).toHaveAttribute("data-step", "utilities");
});

test("種類を変える道具は、道路の途中を押すと、その区間の種類を変える", async ({ page, game }) => {
  await game.open(T_JUNCTION, 1);
  await pickTool(page, "upgrade-Medium");
  const money = await game.money();
  const result = await game.outcomeOf(() => game.clickTile(24, 32));
  expect(result).toMatchObject({ command: "UpgradeRoad", outcome: "Applied" });
  await expect.poll(() => game.money()).toBeLessThan(money);
  // もう変わっているので、同じ区間は断る
  expect((await game.outcomeOf(() => game.clickTile(24, 32))).outcome).toBe("Denied");
  // なぞると、続く区間も変わる。道路から少し外れた所を引いてもよい
  const from = await game.screenOf(24.5, 33.5);
  const to = await game.screenOf(40.5, 33.5);
  const dragged = await game.outcomeOf(async () => {
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 4 });
    await page.mouse.up();
  });
  expect(dragged.outcome).toBe("Applied");
});

test("細い道をバス通りに変え、続きもバス通りで引ける", async ({ page, game }) => {
  await game.open(T_JUNCTION, 1);
  await pickTool(page, "upgrade-Bus");
  const upgraded = await game.outcomeOf(() => game.clickTile(24, 32));
  expect(upgraded).toMatchObject({ command: "UpgradeRoad", outcome: "Applied" });
  await page.keyboard.press("Escape");
  await pickTool(page, "road-Bus");
  await expect(game.map).toHaveAttribute("data-tool", "road-Bus");
  await game.clickTile(24, 32);
  const built = await game.outcomeOf(() => game.clickTile(24, 44));
  expect(built).toMatchObject({ command: "BuildRoad", outcome: "Applied" });
});

/** 縦の道 3 本でつないだ、上下 2 本の通り。どの道も行き止まりにならない。 */
const LADDER: Command[] = [
  { type: "BuildRoad", from: [12, 28], to: [52, 28], kind: "Medium" },
  { type: "BuildRoad", from: [12, 38], to: [52, 38], kind: "Small" },
  ...[12, 32, 52].map((x) => ({ type: "BuildRoad", from: [x, 28], to: [x, 38], kind: "Small" })),
];

test("道路を押すと、欄の矢印で、区間か通りの端までを一方通行にし、取り消せる", async ({
  page,
  game,
}) => {
  await game.open(LADDER, 8);
  await game.panTo(20, 33);
  await game.clickTile(20, 28);
  const inspector = page.locator("#inspector");
  const way = (name: string) => inspector.locator(`[data-road-way="${name}"]`);
  const arrows = page.locator("#inspect-links .way-head");
  await expect(way("both")).toHaveAttribute("aria-pressed", "true");
  await expect(arrows).toHaveCount(0);
  // 押す前に、範囲の名前と、指している向きが地図の道路に出る
  const tag = page.locator("#inspect-links .range-tag");
  await expect(tag).toHaveText("この区間だけ");
  await way("along").hover();
  await expect(arrows).not.toHaveCount(0);
  await inspector.locator(".card-head").hover();
  await expect(arrows).toHaveCount(0);
  const money = await game.money();
  const result = await game.outcomeOf(() => way("along").click());
  expect(result).toMatchObject({ command: "SetOneWay", outcome: "Applied" });
  // 区間が作り直されても欄は開いたままで、向きの山形が出る
  await expect(way("along")).toHaveAttribute("aria-pressed", "true");
  await expect(arrows).not.toHaveCount(0);
  expect(await game.money()).toBe(money);
  const segment = await arrows.count();

  await inspector.locator('[data-road-scope="street"]').click();
  await expect(tag).toHaveText("通りの端まで");
  // 通りの残りは両方の向きのままなので、どれも押した形にならない
  await expect(inspector.locator('[data-road-way][aria-pressed="true"]')).toHaveCount(0);
  await game.outcomeOf(() => way("back").click());
  await expect(way("back")).toHaveAttribute("aria-pressed", "true");
  await expect.poll(() => arrows.count()).toBeGreaterThan(segment);

  await page.locator("#undo").click();
  await expect(way("back")).toHaveAttribute("aria-pressed", "false");
  await expect(inspector).toBeVisible();
});

test("行き止まりの道路では、一方通行の矢印を押せない", async ({ page, game }) => {
  await game.open(T_JUNCTION, 8);
  await game.panTo(30, 26);
  await game.clickTile(30, 25);
  const way = (name: string) => page.locator(`#inspector [data-road-way="${name}"]`);
  await expect(way("both")).toHaveAttribute("aria-pressed", "true");
  await expect(way("along")).toBeDisabled();
  await expect(way("back")).toBeDisabled();
});
