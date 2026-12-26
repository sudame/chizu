import { describe, expect, it } from "vitest";
import { closeEscapePanels, closeWithEscape, escapeStep, handlesEscape } from "./escape";

describe("escapeStep", () => {
  it("引きかけの操作があれば先に取り消し、なければ 1 回で戻す", () => {
    expect(escapeStep(true)).toBe("cancel-drawing");
    expect(escapeStep(false)).toBe("reset");
  });
});

describe("closeEscapePanels", () => {
  it("開いている欄をすべて閉じ、閉じている欄には触らない", () => {
    const closed: string[] = [];
    const panel = (name: string, open: boolean) => ({
      isOpen: () => open,
      close: () => void closed.push(name),
    });
    closeWithEscape(panel("詳細", true));
    closeWithEscape(panel("検査", false));
    closeWithEscape(panel("収支", true));
    closeEscapePanels();
    expect(closed).toEqual(["詳細", "収支"]);
  });
});

describe("handlesEscape", () => {
  it("ダイアログが開いているあいだと、押し続けの繰り返しでは扱わない", () => {
    expect(handlesEscape({ repeat: false, dialogOpen: false })).toBe(true);
    expect(handlesEscape({ repeat: false, dialogOpen: true })).toBe(false);
    expect(handlesEscape({ repeat: true, dialogOpen: false })).toBe(false);
  });
});
