import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import {
  costChip,
  crossingChips,
  lossChips,
  reasonIcon,
  tagPlace,
  visiblePart,
} from "./cursor-tag.ts";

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

describe("visiblePart", () => {
  const cost = [costChip(25_000, 50_000)];

  test("札が値段を見せているあいだは、断った理由だけを文で見せる", () => {
    const text = "置けない：道路に面していない・徒歩圏 64 マス・費用 25,000";
    expect(visiblePart(text, { refused: "道路に面していない", chips: cost })).toBe(
      "置けない：道路に面していない",
    );
    expect(visiblePart("費用 25,000・R で回す", { refused: null, chips: cost })).toBe("");
  });

  test("文にない理由で断るときは、理由を見せる", () => {
    expect(visiblePart("費用 25,000", { refused: "所持金が足りない", chips: cost })).toBe(
      "所持金が足りない",
    );
  });

  test("札に何も出ていなければ、使い方の文をすべて見せる", () => {
    expect(visiblePart("交差点を押す", { refused: null, chips: [] })).toBe("交差点を押す");
  });
});

describe("crossingChips", () => {
  test("できる踏切の数と、下がる本数の上限を並べる", () => {
    expect(crossingChips(null)).toEqual([]);
    expect(crossingChips({ crossings: 0, lowered: [] })).toEqual([]);
    expect(crossingChips({ crossings: 1, lowered: [] })).toEqual([
      { icon: "i-rail", label: "踏切", text: "+1" },
    ]);
    const lowered = [
      { index: 0, generation: 0, before: 4, after: 3 },
      { index: 1, generation: 0, before: 5, after: 3 },
    ];
    expect(crossingChips({ crossings: 2, lowered })).toEqual([
      { icon: "i-rail", label: "踏切", text: "+2" },
      { icon: "i-train", label: "本数の上限", text: "−3", tone: "bad" },
    ]);
  });
});
