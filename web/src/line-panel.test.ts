import { describe, expect, it } from "vitest";
import { linesMark } from "./line-panel.ts";
import type { RailLineInfo } from "./map/lines.ts";

const line = (stopped: boolean, cap: number, trains: number) =>
  ({ stopped, cap, trains }) as RailLineInfo;

describe("路線のボタンの印", () => {
  it("どの路線も走っていれば付けない", () => {
    expect(linesMark([])).toBe("");
    expect(linesMark([line(false, 3, 1)])).toBe("");
  });
  it("まだ 1 本も走らせていない路線があれば next", () => {
    expect(linesMark([line(false, 3, 1), line(false, 3, 0)])).toBe("next");
  });
  it("走れない路線を先に知らせる", () => {
    expect(linesMark([line(false, 3, 0), line(true, 3, 1)])).toBe("bad");
    expect(linesMark([line(false, 0, 1)])).toBe("bad");
  });
});
