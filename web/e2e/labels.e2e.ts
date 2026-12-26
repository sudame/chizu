import { expect, test } from "./fixtures.ts";

test("引きの段で、高速道路の名前が緑の盾で描かれる", async ({ page, game }) => {
  await game.start();
  const labels = page.locator("#labels");
  // 引きの段は倍率 4 未満で、戻る側は 3.5 未満
  await game.zoomTo(2.5);
  await expect(labels).toHaveAttribute("data-label-stage", "0");
  // 高速道路は開始地点から下へ延び、画面の下の道具の帯に隠れるので、地図を上へ引きずって画面の真ん中に出す
  await page.mouse.move(640, 560);
  await page.mouse.down({ button: "middle" });
  await page.mouse.move(640, 160, { steps: 8 });
  await page.mouse.up({ button: "middle" });
  await expect(labels).toHaveAttribute("data-labels", /自動車道/);
  // 盾の緑（#1e7b4a）の画素を数える
  const shield = () =>
    labels.evaluate((el) => {
      const canvas = el as HTMLCanvasElement;
      const data = canvas.getContext("2d")?.getImageData(0, 0, canvas.width, canvas.height).data;
      if (data === undefined) {
        return 0;
      }
      const near = (i: number, v: number) => Math.abs((data[i] ?? 0) - v) <= 6;
      let n = 0;
      for (let i = 0; i < data.length; i += 4) {
        if (data[i + 3] === 255 && near(i, 0x1e) && near(i + 1, 0x7b) && near(i + 2, 0x4a)) {
          n++;
        }
      }
      return n;
    });
  await expect.poll(shield).toBeGreaterThan(20);
});
