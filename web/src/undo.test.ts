import { describe, expect, it } from "vitest";
import { clockAt, historyKey, movedText, stepLabel } from "./undo";

const press = (key: string, held: ("ctrl" | "meta" | "shift" | "alt")[]) => ({
  key,
  ctrlKey: held.includes("ctrl"),
  metaKey: held.includes("meta"),
  shiftKey: held.includes("shift"),
  altKey: held.includes("alt"),
});

describe("historyKey", () => {
  it("Ctrl か ⌘ と Z で取り消し、Shift を足すとやり直す", () => {
    expect(historyKey(press("z", ["ctrl"]))).toBe("undo");
    expect(historyKey(press("z", ["meta"]))).toBe("undo");
    expect(historyKey(press("Z", ["ctrl", "shift"]))).toBe("redo");
    expect(historyKey(press("Z", ["meta", "shift"]))).toBe("redo");
    expect(historyKey(press("y", ["ctrl"]))).toBe("redo");
  });

  it("ほかのキーには応えない", () => {
    expect(historyKey(press("z", []))).toBeNull();
    expect(historyKey(press("z", ["ctrl", "alt"]))).toBeNull();
    // ⌘+Y はブラウザの履歴を開く
    expect(historyKey(press("y", ["meta"]))).toBeNull();
  });
});

describe("移る先の時刻", () => {
  it("上の帯の時計と同じ書き方にする", () => {
    expect(clockAt(0)).toBe("1 日目 00:00");
    expect(clockAt(7_200 + 2_550)).toBe("2 日目 08:30");
  });

  it("1 時間より離れて移るときだけ添える", () => {
    const move = { action: "undo", command: "BuildRoad", from: 400, to: 200 } as const;
    expect(movedText(move, "道路を引いた")).toBe("取り消した：道路を引いた");
    expect(movedText({ ...move, from: 9_000 }, "道路を引いた")).toBe(
      "取り消した：道路を引いた（1 日目 00:40 に戻った）",
    );
    expect(movedText({ ...move, action: "redo", from: 0, to: 7_200 }, "道路を引いた")).toBe(
      "やり直した：道路を引いた（2 日目 00:00 へ進んだ）",
    );
  });

  it("ボタンの説明にも出す", () => {
    const step = { command: "BuildRoad", tick: 0 } as const;
    expect(stepLabel("undo", null, "", 0)).toBe("取り消す");
    expect(stepLabel("undo", step, "道路を引いた", 10)).toBe("取り消す：道路を引いた");
    expect(stepLabel("undo", step, "道路を引いた", 7_200)).toBe(
      "取り消す：道路を引いた（1 日目 00:00 に戻る）",
    );
    expect(stepLabel("redo", { ...step, tick: 7_200 }, "道路を引いた", 0)).toBe(
      "やり直す：道路を引いた（2 日目 00:00 へ進む）",
    );
  });
});
