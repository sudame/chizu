import { describe, expect, it } from "vitest";
import { moneyText, widestMoney } from "./line-money.ts";
import { setLineFareCommand } from "./map/line-tool.ts";
import type { LineStat } from "./map/transit.ts";

const stat = (over: Partial<LineStat>): LineStat => ({
  index: 0,
  generation: 0,
  loadPermille: 0,
  boarded: 0,
  waiting: 0,
  leftBehindStops: 0,
  aboard: 0,
  running: 0,
  trackPermille: [],
  fare: 5,
  ownFare: false,
  dayFares: 0,
  upkeep: 0,
  dayBoarded: 0,
  ...over,
});

describe("路線の収支", () => {
  it("どの路線の棒も、いちばん大きい収入か維持費と比べる", () => {
    expect(widestMoney([])).toBe(0);
    expect(widestMoney([stat({ dayFares: 40, upkeep: 90 }), stat({ dayFares: 300 })])).toBe(300);
  });

  it("棒の読み上げに、収入と維持費を入れる", () => {
    const text = moneyText(stat({ dayFares: 1200, upkeep: 610 }));
    expect(text).toContain("運賃 1,200");
    expect(text).toContain("維持費 610");
  });
});

it("路線の運賃は、自分の額か、街の運賃に従うかで送る", () => {
  const line = { index: 2, generation: 1 };
  const to = { kind: "SetLineFare", lineIndex: 2, lineGeneration: 1 };
  expect(setLineFareCommand(line, 0)).toEqual({ ...to, own: true, fare: 0 });
  expect(setLineFareCommand(line, null)).toEqual({ ...to, own: false, fare: 0 });
});
