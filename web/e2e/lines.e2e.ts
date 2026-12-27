import { chooseLayer, openLines, pickTool } from "../scripts/ui.ts";
import { BUS_ID } from "../src/map/lines.ts";
import { ROAD } from "./cities.ts";
import type { Command } from "./city.ts";
import { afterFrames, expect, test } from "./fixtures.ts";
import { TWO_STATIONS } from "./rail-cities.ts";

const BUS_LINE: Command = { type: "CreateBusLine", from: [16, 32], to: [48, 32] };
const OTHER_LINE: Command = { type: "CreateBusLine", from: [16, 32], to: [32, 32] };

test("路線のボタンは、路線ができるまで出さない", async ({ page, game }) => {
  await game.open([ROAD], 16);
  await expect(page.locator("#lines-open")).toBeHidden();
  await pickTool(page, "bus");
  await game.hoverTile(16, 32);
  await game.clickTile(16, 32);
  await game.hoverTile(48, 32);
  await game.clickTile(48, 32);
  await expect(page.locator("#lines-open")).toBeVisible();
  // バスの路線ははじめから走るので、続けて延ばす邪魔をしない
  await expect(page.locator("#lines-panel")).toBeHidden();
});

test("一覧は 1 本 1 行で、押した路線だけ詳細を開く", async ({ page, game }) => {
  await game.open([ROAD, BUS_LINE, OTHER_LINE], 16);
  await openLines(page);
  const heads = page.locator("#line-list .line-head");
  const bodies = page.locator("#line-list .line-body");
  await expect(heads).toHaveCount(2);
  await expect(bodies.filter({ visible: true })).toHaveCount(0);
  await heads.nth(0).click();
  await expect(bodies.nth(0)).toBeVisible();
  await heads.nth(1).click();
  await expect(bodies.nth(0)).toBeHidden();
  await expect(bodies.nth(1)).toBeVisible();
  await heads.nth(1).click();
  await expect(bodies.filter({ visible: true })).toHaveCount(0);
});

test("路線のパネルは、地図を押しても開いたままで、閉じると主題図が戻る", async ({ page, game }) => {
  await game.open([ROAD, BUS_LINE], 16);
  await chooseLayer(page, "land");
  await openLines(page);
  const layers = page.locator("#layers");
  await expect(layers).toHaveAttribute("data-active", "transit");
  await game.clickTile(24, 26);
  await expect(page.locator("#lines-panel")).toBeVisible();
  await page.locator("#lines-close").click();
  await expect(page.locator("#lines-panel")).toBeHidden();
  await expect(layers).toHaveAttribute("data-active", "land");
});

test("詳細の「延ばす」で、その路線を延ばす道具を持つ", async ({ page, game }) => {
  await game.open([ROAD, OTHER_LINE], 16);
  await openLines(page);
  await page.getByRole("button", { name: /を延ばす$/ }).click();
  await expect(game.map).toHaveAttribute("data-tool", "bus");
  await expect(page.locator("#lines-panel")).toBeVisible();
  // パネルの下にならない所を押す
  await game.hoverTile(42, 32);
  await game.clickTile(42, 32);
  await expect(game.map).toHaveAttribute("data-bus-lines", "3");
});

test("狭い画面では、「延ばす」を押すとパネルを閉じて地図を見せる", async ({ page, game }) => {
  await page.setViewportSize({ width: 390, height: 800 });
  await game.open([ROAD, OTHER_LINE], 16);
  await openLines(page);
  await page.getByRole("button", { name: /を延ばす$/ }).click();
  await expect(page.locator("#lines-panel")).toBeHidden();
  await expect(game.map).toHaveAttribute("data-tool", "bus");
});

test("走らせていない路線があると、路線のボタンに印を付ける", async ({ page, game }) => {
  await game.open(
    [
      ...TWO_STATIONS,
      { type: "CreateLine", from: { index: 0, generation: 0 }, to: { index: 1, generation: 0 } },
    ],
    16,
  );
  await expect(page.locator("#lines-open")).toHaveAttribute("data-mark", "next");
});

test("道具を持って選んだ主題図は、ほかのパネルを開いても変わらない", async ({ page, game }) => {
  await game.open([ROAD, BUS_LINE], 16);
  await pickTool(page, "bus");
  await chooseLayer(page, "land");
  await page.locator("#finance-toggle").click();
  await expect(page.locator("#finance")).toBeVisible();
  await expect(page.locator("#layers")).toHaveAttribute("data-active", "land");
});

test("詳細を開いた路線を消すと、残った 1 本の詳細が次から開く", async ({ page, game }) => {
  await game.open([ROAD, BUS_LINE, OTHER_LINE], 16);
  await openLines(page);
  await page.locator("#line-list .line-head").nth(0).click();
  await page.getByRole("button", { name: /を消す$/ }).click();
  await expect(page.locator("#line-list .line-head")).toHaveCount(1);
  await page.locator("#lines-close").click();
  await openLines(page);
  await expect(page.locator("#line-list .line-body")).toBeVisible();
});

test("横向きのスマートフォンでも、路線のボタンを押せる", async ({ page, game }) => {
  await game.open([ROAD, BUS_LINE], 16);
  await page.setViewportSize({ width: 812, height: 331 });
  await openLines(page);
  await expect(page.locator("#lines-panel")).toBeVisible();
});

test("止まる所が多い路線と環状の路線でも、行の中の部品が重ならない", async ({ page, game }) => {
  // バスの路線の番号は、鉄道の路線と分けて始まる
  const first = { index: BUS_ID, generation: 0 };
  const second = { index: BUS_ID + 1, generation: 0 };
  // 街を囲む道路に沿って、止まる所を 16 か所並べる
  const steps = [14, 26, 38, 50];
  const back = [...steps].reverse();
  const around: [number, number][] = [
    ...steps.map((x): [number, number] => [x, 6]),
    ...steps.map((y): [number, number] => [58, y]),
    ...back.map((x): [number, number] => [x, 58]),
    ...back.map((y): [number, number] => [6, y]),
  ];
  const corners: [number, number][] = [
    [6, 6],
    [58, 6],
    [58, 58],
    [6, 58],
    [6, 6],
  ];
  await game.open(
    [
      ROAD,
      ...corners
        .slice(1)
        .map(
          (to, i): Command => ({ type: "BuildRoad", from: corners[i] ?? to, to, kind: "Small" }),
        ),
      { type: "CreateBusLine", from: [14, 6], to: [26, 6] },
      ...around.slice(2).map((at): Command => ({ type: "ExtendBusLine", line: first, at })),
      { type: "CreateBusLine", from: [16, 32], to: [32, 32] },
      { type: "ExtendBusLine", line: second, at: [48, 32] },
      { type: "ExtendBusLine", line: second, at: [16, 32] },
      // 色が 1 周して、名前がいちばん長くなるまで足す
      ...Array.from({ length: 10 }, () => OTHER_LINE),
    ],
    16,
  );
  await openLines(page);
  const shapes = page.locator("#line-list .line-shape");
  await expect(shapes).toHaveText(["16停", "3停", ...Array(10).fill("2停")]);
  await expect(shapes.nth(1)).toHaveAttribute("data-looped");
  for (const width of [1280, 360]) {
    await page.setViewportSize({ width, height: 800 });
    await afterFrames(page);
    const broken = await page.locator("#line-list .line-head").evaluateAll((heads) =>
      heads.flatMap((head) => {
        const name = head.querySelector(".line-name");
        // 部品の中身がはみ出しても気づけるよう、子孫までの右端を見る
        const boxes = [...head.children].map((part) => {
          const all = [part, ...part.querySelectorAll("*")].map((e) => e.getBoundingClientRect());
          return {
            left: Math.min(...all.map((r) => r.left)),
            right: Math.max(...all.map((r) => r.right)),
          };
        });
        const overlap = boxes.some((b, i) => i > 0 && b.left < (boxes[i - 1]?.right ?? 0));
        const cut = name !== null && name.scrollWidth > name.clientWidth;
        return overlap || cut ? [`${head.textContent}${overlap ? " 重なる" : " 切れる"}`] : [];
      }),
    );
    expect.soft(broken, `幅 ${width}`).toEqual([]);
  }
});
