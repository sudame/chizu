import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { chizuCli } from "../scripts/cli.ts";
import { pickSpeed, pickTool } from "../scripts/ui.ts";
import { WITH_UTILITIES } from "./cities.ts";
import { expect, test } from "./fixtures.ts";

test("フィードバックを送ると記録が保存され、chizu-cli で再生すると同じ状態ハッシュになる", async ({
  page,
  game,
  feedbackDir,
}) => {
  await game.open(WITH_UTILITIES, 1);
  await game.resume();
  // 画面から送ったコマンドも、時間を進めた分も、記録に入る
  await pickTool(page, "road-Small");
  await game.clickTile(20, 45);
  await game.hoverTile(40, 45);
  expect((await game.outcomeOf(() => game.clickTile(40, 45))).outcome).toBe("Applied");
  await page.keyboard.press("Escape");
  await page.locator("#finance-toggle").click();
  await game.outcomeOf(() => page.getByLabel("住宅の税率を上げる").click());
  await page.keyboard.press("Escape");
  await pickSpeed(page, 288);
  await expect.poll(() => game.tick()).toBeGreaterThan(1_000);
  await pickSpeed(page, 1);

  const hud = page.locator("#hud");
  await page.locator("#feedback-open").click();
  await expect(hud).toHaveAttribute("data-paused", "true");
  await page.locator("#feedback-note").fill("道路の色が見分けにくい");
  await page.locator("#feedback-send").click();
  const result = page.locator("#feedback-result");
  await expect(result).toHaveAttribute("data-saved", /./);
  const saved = (await result.getAttribute("data-saved")) ?? "";
  expect(saved.startsWith(feedbackDir)).toBe(true);
  for (const file of ["note.md", "screenshot.png", "state.json", "commands.rec"]) {
    expect(existsSync(join(saved, file)), file).toBe(true);
  }
  expect(readFileSync(join(saved, "note.md"), "utf8")).toContain("道路の色が見分けにくい");
  const png = readFileSync(join(saved, "screenshot.png"));
  expect(png.subarray(1, 4).toString()).toBe("PNG");
  expect(png.length).toBeGreaterThan(1000);
  const state: { seed: string; tick: number; stateHash: string; camera?: { zoom?: unknown } } =
    JSON.parse(readFileSync(join(saved, "state.json"), "utf8"));
  expect(typeof state.camera?.zoom).toBe("number");
  const replayed = chizuCli([join(saved, "commands.rec"), state.seed, String(state.tick)]).trim();
  expect(replayed).toBe(state.stateHash);

  // 開く前は動いていたので、閉じると再開する
  await page.locator('#feedback button[value="close"]').click();
  await expect(hud).toHaveAttribute("data-paused", "false");
  await expect.poll(() => game.tick()).toBeGreaterThan(state.tick);
});
