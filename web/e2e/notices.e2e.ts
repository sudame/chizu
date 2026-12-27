import type { Page } from "@playwright/test";
import { pickTool } from "../scripts/ui.ts";
import { ROAD_FOR_UTILITIES, UNTIL_HOMES, WITH_UTILITIES, WITHOUT_UTILITIES } from "./cities.ts";
import { buildCity, type Command } from "./city.ts";
import { expect, test } from "./fixtures.ts";

const notice = (page: Page, id: string) => page.locator(`#notice-list li[data-notice="${id}"]`);

test("供給の届かない建物と、建たない区画の理由が、通知センターに並ぶ", async ({ page, game }) => {
  await game.open(WITHOUT_UTILITIES, 1, UNTIL_HOMES);
  await expect(notice(page, "utility")).toContainText(/足りない|つながっていない/);
  await expect(notice(page, "stall")).toContainText(/余裕がなく.*新築が止まっている/);
  const bell = page.locator("#notice-bell");
  await expect(bell).toHaveAttribute("data-count", /^([2-9]|\d\d+)$/);
  await expect(bell).toHaveAttribute("aria-label", /知らせ/);
  const count = Number(await bell.getAttribute("data-count"));
  await expect(page.locator("#notice-count")).toHaveText(count > 9 ? "9+" : String(count));
  // 新しい知らせは小さな札で知らせ、一覧は押すまで開かない
  await expect(page.locator("#notice-toast")).toHaveAttribute("data-count", /^[1-9]/);
  await expect(page.locator("#notice-panel")).toBeHidden();
});

test("タブレットの幅でも、新しい知らせの札は地図を横切らない", async ({ page, game }) => {
  await page.setViewportSize({ width: 820, height: 1100 });
  await game.open(WITHOUT_UTILITIES, 1, UNTIL_HOMES);
  const toast = page.locator("#notice-toast");
  await expect(toast).toBeVisible();
  expect((await toast.boundingBox())?.width).toBeLessThanOrEqual(340);
});

test("知らせを押すと、止まっている区画へカメラが動く", async ({ page, game }) => {
  await game.open(WITHOUT_UTILITIES, 1, UNTIL_HOMES);
  await game.panTo(400, 300);
  await page.locator("#notice-bell").click();
  const button = notice(page, "stall").getByRole("button", { name: /へ移る/ });
  await expect(button).toBeVisible();
  await button.focus();
  await page.keyboard.press("Enter");
  // 止まっている区画は、道路（x 12〜52、y 32）に面したところにある
  const inside = async () => {
    const { x, y } = await game.camera();
    return x >= 12 && x <= 53 && y >= 31 && y <= 45;
  };
  await expect.poll(inside).toBe(true);
});

test("知らせの道具の絵を押すと、困っている所へ移り、直す道具を持つ", async ({ page, game }) => {
  await game.open(WITHOUT_UTILITIES, 1, UNTIL_HOMES);
  await game.panTo(400, 300);
  await page.locator("#notice-bell").click();
  await notice(page, "stall").getByRole("button", { name: "発電所の道具を持つ" }).click();
  await expect(game.map).toHaveAttribute("data-tool", "service-PowerPlant");
  await expect.poll(async () => (await game.camera()).x).toBeLessThan(60);
  await expect(page.locator("#notice-panel")).toBeHidden();
});

test("閉じた知らせは一覧と数の印から消えて戻らず、フォーカスは一覧か鐘に残る", async ({
  page,
  game,
}) => {
  await game.open(WITHOUT_UTILITIES, 1, UNTIL_HOMES);
  const bell = page.locator("#notice-bell");
  await expect(notice(page, "stall")).toBeAttached();
  await game.resume();
  await bell.click();
  const count = Number(await bell.getAttribute("data-count"));
  await notice(page, "utility").getByRole("button", { name: "閉じる" }).focus();
  await page.keyboard.press("Enter");
  await expect(notice(page, "utility")).toHaveCount(0);
  await expect(bell).toHaveAttribute("data-count", String(count - 1));
  const focused = page.locator("#notice-list :focus, #notice-bell:focus");
  await expect(focused).toHaveCount(1);
  // 知らせのもとになる数は 500 ミリ秒ごとに届く。数回届くまで（等速で 10 tick は 2 秒）進めても変わらない
  const tick = await game.tick();
  await expect.poll(() => game.tick()).toBeGreaterThan(tick + 10);
  await expect(notice(page, "utility")).toHaveCount(0);
  await expect(bell).toHaveAttribute("data-count", String(count - 1));
  await expect(focused).toHaveCount(1);
});

test("施設を置いて余裕が戻ると、建たない理由の知らせが消える", async ({ page, game }) => {
  await game.open([...WITHOUT_UTILITIES, ROAD_FOR_UTILITIES], 1, UNTIL_HOMES);
  await expect(notice(page, "stall")).toBeAttached();
  await game.resume();
  for (const [service, x] of [
    ["PowerPlant", 53],
    ["WaterPump", 57],
  ] as const) {
    await pickTool(page, `service-${service}`);
    await game.hoverTile(x, 33);
    await expect(game.map).toHaveAttribute("data-service-placeable", "true");
    await game.outcomeOf(() => game.clickTile(x, 33));
  }
  await expect(notice(page, "stall")).toHaveCount(0);
});

test("道路を失って孤立した浄水場を知らせ、押すとそこへ移る", async ({ page, game }) => {
  const cutOff: Command[] = [
    { type: "BuildRoad", from: [52, 12], to: [60, 12], kind: "Small" },
    { type: "PlaceBuilding", kind: "WaterPump", at: [53, 13], rotation: 0 },
  ];
  await game.open([...WITH_UTILITIES, ...cutOff], 1, UNTIL_HOMES);
  await pickTool(page, "bulldoze");
  const result = await game.outcomeOf(() => game.dragTiles([52, 12], [60, 12]));
  expect(result.outcome).toBe("Applied");
  await expect(notice(page, "cut")).toContainText(
    "施設はあるが、街の道路網につながっていない（浄水場 1）",
  );
  await game.panTo(200, 100);
  await page.locator("#notice-bell").click();
  await notice(page, "cut")
    .getByRole("button", { name: /へ移る/ })
    .focus();
  await page.keyboard.press("Enter");
  await expect
    .poll(async () => {
      const { x, y } = await game.camera();
      return Math.max(Math.abs(x - 53.5), Math.abs(y - 13.5));
    })
    .toBeLessThan(8);
});

test("発電所と浄水場が道路から切れているときは、つなぐ手を先に勧める", async ({ page, game }) => {
  const cutOff: Command[] = [
    { type: "BuildRoad", from: [52, 12], to: [62, 12], kind: "Small" },
    { type: "PlaceBuilding", kind: "WaterPump", at: [53, 13], rotation: 0 },
    { type: "PlaceBuilding", kind: "PowerPlant", at: [57, 13], rotation: 0 },
  ];
  await game.open([...WITHOUT_UTILITIES, ...cutOff], 1, UNTIL_HOMES);
  await expect(page.locator("#notice-list li").first()).toHaveAttribute("data-notice", "cut");
  await page.locator("#notice-bell").click();
  // 届いていない建物の知らせからも、建てる前に、切れた施設へ移って道路でつなげる
  await notice(page, "utility").locator(".notice-actions button").first().click();
  await expect(game.map).toHaveAttribute("data-tool", "road-Small");
  await expect.poll(async () => (await game.camera()).y).toBeLessThan(20);
});

test("人口の節目に届くと、もらえるものが絵で出て、土地の枠を押すと土地の道具を持つ", async ({
  page,
  game,
}) => {
  // 街を育てるのを待たずに済むよう、画面に届く街の数字の、届いた段階と土地の枠だけを後から書き換える
  await page.addInitScript(() => {
    const w = window as unknown as { reached: boolean };
    w.reached = false;
    const listen = Worker.prototype.addEventListener;
    Worker.prototype.addEventListener = function (
      this: Worker,
      type: string,
      listener: EventListenerOrEventListenerObject,
    ) {
      listen.call(this, type, (event: Event) => {
        const values = (event as MessageEvent).data?.overview;
        if (w.reached && Array.isArray(values) && values[5] === 0) {
          values[5] = 2;
          values[7] += 7;
          values[26] += 30_000;
        }
        if (typeof listener === "function") {
          listener.call(this, event);
        } else {
          listener.handleEvent(event);
        }
      });
    };
  });
  await game.load(buildCity([], 1));
  await expect(page.locator("#hud")).toHaveAttribute("data-tick", /./);
  const notice = page.locator("#milestone-notice");
  await expect(notice).toBeHidden();
  await page.evaluate(() => {
    (window as unknown as { reached: boolean }).reached = true;
  });
  await expect(notice).toBeVisible();
  await expect(notice.locator(".gift use")).toHaveCount(6);
  await notice.locator(".gift-land").click();
  await expect(page.locator('#toolbar [data-tool="buy"]')).toHaveAttribute("aria-pressed", "true");
  await expect(notice).toBeHidden();
});
