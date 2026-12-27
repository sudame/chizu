import { describe, expect, test } from "vitest";
import {
  GOAL_LENGTH,
  GOALS_LENGTH,
  GoalTracker,
  goalFigure,
  goalProgress,
  goalText,
  parseGoals,
} from "./goals.ts";

// 達成した段、いまの値、受け取った祝い金、次の段、要る人口、要る値、祝い金、続けた時間
const goals = (...first: number[]) =>
  parseGoals([...first, ...Array<number>(GOALS_LENGTH - GOAL_LENGTH).fill(0)]);
const commute = (...first: number[]) => {
  const g = goals(...first)[0];
  if (g === undefined) {
    throw new Error("分野がない");
  }
  return g;
};

describe("街の目標", () => {
  test("人口が足りないうちは、要る人口を出す", () => {
    const g = commute(0, 95, 0, 1, 3000, 90, 20_000, 0);
    expect(goalFigure(g, 1500)).toBe("人口3,000");
    expect(goalProgress(g, 1500)).toBe(0.5);
    expect(goalText(g, 1500)).toBe(
      "通勤の目標 1 / 5：人口 3,000 人以上で、通勤の点の平均を 90 以上に 1 日保つ。いまは 95。人口があと 1,500 人要る。達成すると、祝い金 20,000 を受け取る",
    );
  });

  test("人口が足りたら値を、満たしたら残りの時間を出す", () => {
    const low = commute(0, 45, 0, 1, 3000, 90, 20_000, 0);
    expect(goalFigure(low, 4000)).toBe("45/90");
    expect(goalProgress(low, 4000)).toBe(0.5);
    const held = commute(0, 92, 0, 1, 3000, 90, 20_000, 6);
    expect(goalFigure(held, 4000)).toBe("あと18時間");
    expect(goalProgress(held, 4000)).toBe(0.25);
    expect(goalText(held, 4000)).toContain("あと 18 時間保つと達成");
  });

  test("1 万からの数は、欄に収まるよう万で書く", () => {
    const g = commute(3, 12_345, 0, 4, 30_000, 30_000, 160_000, 0);
    expect(goalFigure(g, 29_000)).toBe("人口3万");
    expect(goalFigure(g, 31_000)).toBe("1.2万/3万");
  });

  test("すべて達成した分野には、次の段がない", () => {
    const g = commute(5, 92, 600_000, 0, 0, 0, 0, 0);
    expect(g.next).toBeNull();
    expect(goalFigure(g, 70_000)).toBe("達成");
    expect(goalProgress(g, 70_000)).toBe(1);
  });

  test("達成した段が上がったときだけ、受け取ったものを知らせる", () => {
    const t = new GoalTracker();
    const before = goals(1, 85, 20_000, 2, 7500, 84, 40_000, 23);
    const after = goals(2, 85, 60_000, 3, 15_000, 80, 80_000, 0);
    // 読み込んだときに達成ずみの段は知らせない
    expect(t.observe(before)).toEqual([]);
    expect(t.observe(after)).toMatchObject([
      { headline: "街の目標「通勤」の 2 段目を達成した", reward: 40_000, slots: 0 },
    ]);
    expect(t.observe(after)).toEqual([]);
    // 取り消してやり直しても、もう一度は知らせない
    t.reset();
    expect(t.observe(before)).toEqual([]);
    t.reset();
    expect(t.observe(after)).toEqual([]);
  });
});
