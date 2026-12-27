// 街の目標の表示。左上のパネルに分野ごとの進み具合を並べ、押すと次の段の条件とごほうびを文で出す。

import type { MilestoneNotice } from "./overview.ts";

/** chizu-wasm の goals が分野 1 つに並べる数の個数。`crates/chizu-wasm/src/sim.rs` の `GOAL_LENGTH` と合わせる。 */
export const GOAL_LENGTH = 8;

/** 分野。並びは中核の `GoalField::ALL` と同じである。what は目標の値の呼び名、unit は値の単位。 */
const FIELDS = [
  { name: "commute", label: "通勤", icon: "car", what: "通勤の点の平均", unit: "" },
  { name: "environment", label: "環境", icon: "leaf", what: "環境の点の平均", unit: "" },
  { name: "public", label: "公共", icon: "health", what: "公共サービスの点の平均", unit: "" },
  {
    name: "transit",
    label: "乗客",
    icon: "train",
    what: "1 日に鉄道とバスに乗る回数",
    unit: " 回",
  },
] as const;

/** goals の並びの長さ。 */
export const GOALS_LENGTH = GOAL_LENGTH * FIELDS.length;

/** 目標の段の数。中核の `goals::GRADES` と合わせる。 */
export const GOAL_GRADES = 5;

/** 達成と認めるまでに値を保つ時間。中核の `goals::HOLD_HOURS` と合わせる。 */
const HOLD_HOURS = 24;

export type GoalNext = {
  grade: number;
  population: number;
  target: number;
  reward: number;
  /** 続けて満たしている時間。 */
  held: number;
};

export type Goal = (typeof FIELDS)[number] & {
  /** 達成した段。0 ならまだない。 */
  grade: number;
  value: number;
  /** 達成した段までに受け取った祝い金。 */
  received: number;
  /** 次に目指す段。すべて達成していれば null。 */
  next: GoalNext | null;
};

export function parseGoals(values: readonly number[]): Goal[] {
  return FIELDS.map((field, i) => {
    const at = (k: number) => values[i * GOAL_LENGTH + k] ?? 0;
    const grade = at(3);
    return {
      ...field,
      grade: at(0),
      value: at(1),
      received: at(2),
      next:
        grade === 0
          ? null
          : {
              grade,
              population: at(4),
              target: at(5),
              reward: at(6),
              held: at(7),
            },
    };
  });
}

const n = (v: number) => v.toLocaleString("ja-JP");

/** 目標のいまの様子の文。 */
export function goalText(g: Goal, population: number): string {
  if (g.next === null) {
    return `${g.label}の目標はすべて達成した。いまの${g.what}は ${n(g.value)}${g.unit}`;
  }
  const { population: need, target, reward, held } = g.next;
  const parts = [
    `${g.label}の目標 ${g.next.grade} / ${GOAL_GRADES}：人口 ${n(need)} 人以上で、${g.what}を ${n(target)}${g.unit === "" ? " " : g.unit}以上に 1 日保つ`,
    `いまは ${n(g.value)}${g.unit}`,
  ];
  if (population < need) {
    parts.push(`人口があと ${n(need - population)} 人要る`);
  } else if (held > 0) {
    parts.push(`あと ${n(HOLD_HOURS - held)} 時間保つと達成`);
  }
  parts.push(`達成すると、祝い金 ${n(reward)} を受け取る`);
  return parts.join("。");
}

/** 狭い欄に収める数。1 万からは、千の位までを万で書く。 */
const short = (v: number) => (v < 10_000 ? n(v) : `${Math.floor(v / 1000) / 10}万`);

/** 絵の下に出す短い数。人口が足りないうちは、値ではなく要る人口を出す。 */
export function goalFigure(g: Goal, population: number): string {
  if (g.next === null) {
    return "達成";
  }
  if (population < g.next.population) {
    return `人口${short(g.next.population)}`;
  }
  return g.next.held > 0
    ? `あと${HOLD_HOURS - g.next.held}時間`
    : `${short(g.value)}/${short(g.next.target)}`;
}

/** 次の段までの進み具合（0〜1）。人口が足りないうちは人口で、満たしていれば続けた時間で見る。 */
export function goalProgress(g: Goal, population: number): number {
  if (g.next === null) {
    return 1;
  }
  if (population < g.next.population) {
    return population / g.next.population;
  }
  return g.next.held > 0 ? g.next.held / HOLD_HOURS : Math.min(1, g.value / g.next.target);
}

/** 達成した段の移り変わりから、達成を見分ける。最初に見た値は基準にするだけで知らせない。 */
export class GoalTracker {
  private seen: Goal[] | null = null;

  /** 次に見た値を基準にし直す。 */
  reset(): void {
    this.seen = null;
  }

  observe(goals: Goal[]): MilestoneNotice[] {
    const prev = this.seen;
    this.seen = goals;
    return goals.flatMap((g, i) => {
      const before = prev?.[i];
      if (before === undefined || g.grade <= before.grade) {
        return [];
      }
      const reward = g.received - before.received;
      return [
        {
          headline: `街の目標「${g.label}」の ${g.grade} 段目を達成した`,
          detail: `祝い金 ${n(reward)} を受け取った`,
          goal: null,
          reward,
          slots: 0,
          gifts: [
            {
              icons: [`i-${g.icon}`],
              note: `${g.label} ${g.grade}/${GOAL_GRADES}`,
              text: `街の目標「${g.label}」`,
            },
          ],
        },
      ];
    });
  }
}

/** 文を出している分野。null なら出さない。 */
let openField: Goal["name"] | null = null;
let shown: { goals: Goal[]; population: number } | null = null;

function render(): void {
  if (shown === null) {
    return;
  }
  const { goals, population } = shown;
  for (const g of goals) {
    const button = document.querySelector<HTMLElement>(`#overview-goals [data-goal="${g.name}"]`);
    if (button === null) {
      continue;
    }
    button.dataset.grade = String(g.grade);
    button.style.setProperty("--v", goalProgress(g, population).toFixed(3));
    button.title = goalText(g, population);
    button.setAttribute("aria-label", button.title);
    button.setAttribute("aria-expanded", String(g.name === openField));
    const figure = button.querySelector("[data-goal-figure]");
    if (figure !== null) {
      figure.textContent = goalFigure(g, population);
    }
  }
  const open = goals.find((g) => g.name === openField);
  const detail = document.querySelector<HTMLElement>("#goal-detail");
  if (detail !== null) {
    detail.hidden = open === undefined;
    detail.textContent = open === undefined ? "" : goalText(open, population);
  }
}

/** 分野を押すと、次の段の条件とごほうびを文で出す。もう一度押すと隠す。 */
export function setupGoals(): void {
  for (const button of document.querySelectorAll<HTMLElement>("#overview-goals button")) {
    button.addEventListener("click", () => {
      const name = button.dataset.goal as Goal["name"];
      openField = openField === name ? null : name;
      render();
    });
  }
}

const tracker = new GoalTracker();

/** 取り消しとやり直しで街が差し替わったら、次に見た段を基準にする。 */
export function forgetGoals(): void {
  tracker.reset();
}

/** Worker から届いた目標の様子を出し、達成したばかりの目標の知らせを返す。 */
export function renderGoals(values: readonly number[], population: number): MilestoneNotice[] {
  const goals = parseGoals(values);
  shown = { goals, population };
  render();
  return tracker.observe(goals);
}
