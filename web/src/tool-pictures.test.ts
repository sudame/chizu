import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import type { ServiceInfo } from "./map/tools.ts";
import { SERVICE_NAMES, type ServiceName } from "./protocol/messages.ts";
import { toolPicture } from "./tool-pictures.ts";

const services = Object.fromEntries(
  SERVICE_NAMES.map((name, i) => [
    name,
    { cost: 1, width: i + 1, depth: 1, spaces: 0, people: 0, reach: 0 },
  ]),
) as Record<ServiceName, ServiceInfo>;

describe("toolPicture", () => {
  test("2 段目の札には、どれも違う絵がある", () => {
    const html = readFileSync(new URL("../index.html", import.meta.url), "utf8");
    const tools = [...html.matchAll(/class="tool-card" data-tool="([\w-]+)"/g)].map((m) => m[1]);
    expect(tools.length).toBeGreaterThan(SERVICE_NAMES.length);
    const pictures = tools.map((tool) => toolPicture(tool ?? "", services));
    expect(pictures.every((p) => p !== "")).toBe(true);
    expect(new Set(pictures).size).toBe(tools.length);
  });

  test("すべての施設に札がある", () => {
    const html = readFileSync(new URL("../index.html", import.meta.url), "utf8");
    for (const name of SERVICE_NAMES) {
      expect(html, name).toContain(`class="tool-card" data-tool="service-${name}"`);
    }
  });

  test("知らない道具には絵を出さない", () => {
    expect(toolPicture("none", services)).toBe("");
    expect(toolPicture("road-Unknown", services)).toBe("");
  });
});
