import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { devToolsEnabled, E2E_MODE, selectHtml } from "./dev-tools.ts";

const indexHtml = readFileSync(new URL("./index.html", import.meta.url), "utf8");

describe("devToolsEnabled", () => {
  it("開発サーバーでは出す", () => {
    expect(devToolsEnabled("serve", "development")).toBe(true);
  });

  it("本番のビルドでは出さず、e2e のモードのビルドでは出す", () => {
    expect(devToolsEnabled("build", "production")).toBe(false);
    expect(devToolsEnabled("build", E2E_MODE)).toBe(true);
  });
});

describe("selectHtml", () => {
  it("本番では開発用の部品を外し、開発中の断りを残す", () => {
    const html = selectHtml(indexHtml, false);
    expect(html).not.toMatch(
      /id="feedback-open"|<dialog id="feedback"|data-tool="dev-walks"|id="dev-tools"/,
    );
    expect(html).toContain('<p id="dev-notice">');
    expect(html).not.toMatch(/(dev|prod)-only -->/);
  });

  it("開発用の UI を出すときは開発用の部品を残し、開発中の断りを外す", () => {
    const html = selectHtml(indexHtml, true);
    expect(html).toContain('id="feedback-open"');
    expect(html).toContain('<dialog id="feedback">');
    expect(html).toContain('data-tool="dev-walks"');
    expect(html).not.toContain('id="dev-notice"');
    expect(html).not.toMatch(/(dev|prod)-only -->/);
  });

  it("どちらでも noindex は残す", () => {
    for (const devTools of [false, true]) {
      expect(selectHtml(indexHtml, devTools)).toContain('<meta name="robots" content="noindex" />');
    }
  });
});
