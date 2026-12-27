// 描画の重さを測る。合否はなく、CHIZU_DRAW_COST を立てたときだけ回す。
// ほかのテストと並ぶと値が揺れるので、`--workers 1` を付けて、このファイルだけを回す。

import { chooseLayer } from "../scripts/ui.ts";
import { test } from "./fixtures.ts";
import {
  TRAIN_RUNNING,
  TRAIN_WITH_CROSSING,
  TWO_STATIONS,
  VIADUCT_OVER_ROADS,
} from "./rail-cities.ts";

test.skip(process.env.CHIZU_DRAW_COST === undefined, "CHIZU_DRAW_COST を立てたときだけ測る");

for (const [label, commands, layer] of [
  ["路線なし", TWO_STATIONS, "traffic"],
  ["列車 1 本", TRAIN_RUNNING, "traffic"],
  ["公共交通の主題図", TRAIN_RUNNING, "transit"],
  ["踏切", TRAIN_WITH_CROSSING, "traffic"],
  ["高架", VIADUCT_OVER_ROADS, "traffic"],
] as const) {
  test(`描画の重さ（${label}）`, async ({ page, game }) => {
    await game.open(commands, 1);
    await chooseLayer(page, layer);
    await page.keyboard.press("Escape");
    // docs/map-style.md の決まりどおり、引き、標準、寄り、細部の上限の 4 つの段を測る
    for (const target of [2, 6, 16, 128]) {
      await game.zoomTo(target);
      // 均した値が落ち着くまで待つ
      await page.waitForTimeout(2_500);
      const d = await game.map.evaluate((el) => ({ ...(el as HTMLElement).dataset }));
      console.log(
        `描画の重さ ${label} 倍率 ${Number(d.zoom).toFixed(1)}：地図 ${d.mapDrawMs} ms、列車 ${d.trainDrawMs} ms（${d.drawnTrainCars} 両）`,
      );
    }
  });
}
