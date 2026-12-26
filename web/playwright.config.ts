import { accessSync, constants } from "node:fs";
import { join } from "node:path";
import { defineConfig } from "@playwright/test";

// Chrome は mise の tools で入れた chrome-headless-shell を PATH から探す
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

const ci = process.env.CI !== undefined;

export default defineConfig({
  testDir: "e2e",
  // vitest は *.test.ts と *.spec.ts を拾うので、重ならない名前にする
  testMatch: "*.e2e.ts",
  outputDir: "test-results",
  // 街を共有しないので、同じファイルのテストも並べてよい
  fullyParallel: true,
  // ページは Worker と rayon のスレッドで動き、GPU のないマシンでは描画も CPU で行う。
  // CI の 4 コアでは、4 つ並べると 1 本ずつが遅くなり、全体もかえって遅い
  workers: 2,
  forbidOnly: ci,
  timeout: 60_000,
  expect: { timeout: 30_000 },
  reporter: [["list"]],
  use: {
    viewport: { width: 1280, height: 720 },
    screenshot: "only-on-failure",
    launchOptions: { executablePath: findOnPath("chrome-headless-shell") },
  },
});
