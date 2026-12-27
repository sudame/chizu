import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import { costChip, lossChips, reasonIcon, tagPlace } from "./cursor-tag.ts";

const source = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

describe("reasonIcon", () => {
  test("中核が断る理由には、すべて絵があり、index.html に描いてある", () => {
    const sim = source("../../crates/chizu-wasm/src/sim.rs");
    const start = sim.indexOf("fn deny_text(");
    const body = sim.slice(start, sim.indexOf("\n}", start));
    const reasons = [...body.matchAll(/"([^"]+)"/g)].map((m) => m[1] ?? "");
    expect(reasons.length).toBeGreaterThan(30);
    // もう何も変わらないことの断りは、× で足りる
    const plain = ["範囲に取り壊せるものがない"];
    const html = source("../index.html");
    for (const reason of reasons) {
      const icon = reasonIcon(reason);
      expect(html, reason).toContain(`<symbol id="${icon}"`);
      expect(icon === "i-close", reason).toBe(plain.includes(reason));
    }
  });

  test("よく出る理由は、足りないものの絵にする", () => {
    expect(reasonIcon("所持金が足りない")).toBe("i-coin");
    expect(reasonIcon("買っていない土地を通る")).toBe("i-land");
    expect(reasonIcon("水辺を通る")).toBe("i-wave");
    expect(reasonIcon("道路に面していない")).toBe("i-road");
    expect(reasonIcon("ほかの道路と重なる")).toBe("i-overlap");
    expect(reasonIcon("人口がまだ少なく、使えない")).toBe("i-people");
  });
});

describe("札に並べるもの", () => {
  test("値段は、所持金が足りないときだけ赤い", () => {
    expect(costChip(60_000, 60_000)).toEqual({ icon: "i-coin", text: "60,000" });
    expect(costChip(60_001, 60_000).tone).toBe("bad");
  });

  test("消えるものは、あるものだけを並べる", () => {
    expect(
      lossChips([
        ["i-road", 0],
        ["i-people", 1200],
      ]),
    ).toEqual([{ icon: "i-people", text: "−1,200", tone: "bad" }]);
  });
});

describe("tagPlace", () => {
  const size = { width: 100, height: 30 };
  const view = { width: 400, height: 300 };
  test("ふだんは右下、はみ出す側は反対へ回し、画面の外へは出さない", () => {
    expect(tagPlace({ x: 100, y: 100 }, size, view)).toEqual({ x: 118, y: 118 });
    expect(tagPlace({ x: 350, y: 290 }, size, view)).toEqual({ x: 232, y: 242 });
    expect(tagPlace({ x: 50, y: 10 }, size, { width: 120, height: 40 })).toEqual({ x: 0, y: 0 });
  });
  test("指で触っているときは、指に隠れない真上に置き、入らなければ下に置く", () => {
    expect(tagPlace({ x: 200, y: 200 }, size, view, true)).toEqual({ x: 150, y: 126 });
    expect(tagPlace({ x: 390, y: 20 }, size, view, true)).toEqual({ x: 300, y: 64 });
  });
});
