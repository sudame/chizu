// 人口、幸福度、人口のマイルストーンの表示。左上のパネルに出し、届いたときは数秒で消える知らせを出す。

import { effectRow, smallIcon } from "./effect-row.ts";
import {
  type CauseFix,
  type CauseRow,
  causeFix,
  HappinessCauseTracker,
  type HappinessPartName,
  signedPoints,
} from "./happiness-causes.ts";
import { CONNECT_TOOL } from "./notice-look.ts";
import { toolName, toolPictureOf } from "./tool-pictures.ts";
import { type Gift, unlockGifts, unlocksBetween } from "./unlocks.ts";

/** chizu-wasm の overview を読んだもの。 */
export type Overview = {
  /** 家のある住民の数。 */
  population: number;
  /** 家のある住民の幸福度の平均（0〜100）。 */
  happiness: number;
  /** 幸福度の 6 つの要素の平均（0〜100）。 */
  commute: number;
  services: number;
  parking: number;
  wealth: number;
  environment: number;
  public: number;
  /** 届いた段階。0 ならまだどこにも届いていない。 */
  milestone: number;
  /** 次の段階に届く人口。 */
  nextPopulation: number;
  /** いまの段階までで買える土地の枠の数と、次の段階で買える枠の数。 */
  slots: number;
  nextSlots: number;
  /** いまの段階までに受け取った祝い金の合計と、次の段階までの祝い金の合計。 */
  rewards: number;
  nextRewards: number;
  /** 公共サービスの施設が動く割合（%）。借金がかさむと 100 より下がる。 */
  publicFunding: number;
  /** 次に買うチャンクの値段と、いままでに買ったチャンクの数。 */
  chunkPrice: number;
  bought: number;
  /** 子ども、働く年齢、それより上の住民の数。 */
  ages: [number, number, number];
};

export function parseOverview(values: number[]): Overview {
  const at = (i: number) => values[i] ?? 0;
  return {
    population: at(0),
    happiness: at(1),
    commute: at(2),
    services: at(3),
    wealth: at(4),
    // 駐車場と環境と公共サービスはあとから足した要素で、区画ごとの数のあとにある
    parking: at(21),
    environment: at(22),
    public: at(25),
    milestone: at(5),
    nextPopulation: at(6),
    slots: at(7),
    nextSlots: at(8),
    rewards: at(26),
    nextRewards: at(27),
    publicFunding: at(28),
    chunkPrice: at(23),
    bought: at(24),
    ages: [at(29), at(30), at(31)],
  };
}

/** 幸福度の満点。 */
export const HAPPINESS_FULL = 100;

const n = (v: number) => v.toLocaleString("ja-JP");

export function formatPopulation(o: Overview): string {
  return `人口 ${n(o.population)}`;
}

/** 年齢の区分ごとの割合と、その説明。割合は整数の % で、住民がいなければ空にする。 */
export function agesText(ages: Overview["ages"]): { percent: string; text: string }[] {
  const total = ages[0] + ages[1] + ages[2];
  if (total === 0) {
    return [];
  }
  return ["子ども", "働く年齢の人", "高齢の人"].map((name, i) => {
    const count = ages[i] ?? 0;
    const percent = `${Math.round((count * 100) / total)}%`;
    return { percent, text: `${name} ${n(count)} 人（${percent}）` };
  });
}

export function formatHappiness(o: Overview): string {
  return `幸福度 ${n(o.happiness)} / ${HAPPINESS_FULL}`;
}

/** 次の段階までの残り。 */
export function formatRemaining(o: Overview): string {
  return `次の段階まであと ${n(Math.max(0, o.nextPopulation - o.population))} 人`;
}

/** 次の段階に届く人口と、そこで受け取る祝い金と、増える土地の枠と、使えるようになるもの。 */
export function formatNextMilestone(o: Overview): string {
  const gain = Math.max(0, o.nextSlots - o.slots);
  const reward = Math.max(0, o.nextRewards - o.rewards);
  const unlocks = unlocksBetween(o.milestone, o.milestone + 1);
  return [
    `${n(o.nextPopulation)} 人に届くと、祝い金 ${n(reward)} を受け取り、買える土地の枠が ${n(gain)} 増える`,
    ...unlocks.map((u) => `${u}ようになる`),
  ].join("。");
}

/** 幸福度の内訳の行。 */
export function happinessParts(
  o: Overview,
): { name: HappinessPartName; label: string; value: number; text: string }[] {
  const rows: { name: HappinessPartName; label: string; value: number }[] = [
    { name: "commute", label: "通勤", value: o.commute },
    { name: "services", label: "生活サービス", value: o.services },
    { name: "parking", label: "駐車場", value: o.parking },
    { name: "wealth", label: "暮らし向き", value: o.wealth },
    { name: "environment", label: "環境", value: o.environment },
    { name: "public", label: "公共サービス", value: o.public },
  ];
  return rows.map((p) => ({ ...p, text: `${p.label} ${n(p.value)} / ${HAPPINESS_FULL}` }));
}

/** 幸福度とその内訳の点数の段。顔の絵と色を決める。 */
export type ScoreLevel = "good" | "low" | "bad";

export function scoreLevel(score: number): ScoreLevel {
  return score >= 70 ? "good" : score >= 40 ? "low" : "bad";
}

const FACES: Record<ScoreLevel, string> = {
  good: "#i-face-good",
  low: "#i-face-mid",
  bad: "#i-face-bad",
};

/**
 * 段階に届いたときの知らせ。goal は届いた人口（一度に何段階も進み、分からなければ null）、reward は受け取った祝い金、slots は増えた土地の枠、gifts は使えるようになったもの。
 * headline と detail は、読み上げと title に使う文である。
 */
export type MilestoneNotice = {
  headline: string;
  detail: string;
  goal: number | null;
  reward: number;
  slots: number;
  gifts: Gift[];
};

/** 段階が決まると決まる数。 */
type Reached = Pick<Overview, "milestone" | "slots" | "rewards">;

export function milestoneNoticeText(
  before: Reached,
  now: Reached,
  goal: number | null,
): MilestoneNotice {
  const gain = Math.max(0, now.slots - before.slots);
  const reward = Math.max(0, now.rewards - before.rewards);
  return {
    headline: `人口が段階 ${n(now.milestone)} に届いた`,
    detail: [
      `祝い金 ${n(reward)} を受け取った`,
      `買える土地の枠が ${n(gain)} 増えて ${n(now.slots)} になった`,
      ...unlocksBetween(before.milestone, now.milestone).map((u) => `${u}ようになった`),
    ].join("。"),
    goal,
    reward,
    slots: gain,
    gifts: unlockGifts(before.milestone, now.milestone),
  };
}

/**
 * マイルストーンに届いたかを、届いた段階の移り変わりから見分ける。
 * 最初に見た値は基準にするだけで知らせない。保存を読み込み直したときに、すでに届いている段階を
 * 「届いた」と言わないためである。一時停止中は街が進まないので段階も変わらず、知らせは出ない。
 */
export class MilestoneTracker {
  private seen: (Reached & { goal: number }) | null = null;

  /** 次に見た値を基準にし直す。 */
  reset(): void {
    this.seen = null;
  }

  observe(o: Overview): MilestoneNotice | null {
    const prev = this.seen;
    this.seen = {
      milestone: o.milestone,
      slots: o.slots,
      rewards: o.rewards,
      goal: o.nextPopulation,
    };
    if (prev === null || o.milestone <= prev.milestone) {
      return null;
    }
    const goal = o.milestone === prev.milestone + 1 ? prev.goal : null;
    return milestoneNoticeText(prev, o, goal);
  }
}

/** 知らせを出しておく時間（ミリ秒）。 */
export const NOTICE_MS = 6000;

const tracker = new MilestoneTracker();
let noticeTimer: ReturnType<typeof setTimeout> | undefined;

/** 出すのを待っている知らせ。続けて届いても、1 つずつ順に出す。 */
const waiting: MilestoneNotice[] = [];

/** 節目に届いた知らせを出す。ほかの知らせが出ていれば、消えてから出す。 */
export function announce(notices: readonly MilestoneNotice[]): void {
  waiting.push(...notices);
  const el = document.querySelector<HTMLElement>("#milestone-notice");
  if (el?.hidden) {
    showNext(el);
  }
}

function showNext(el: HTMLElement): void {
  const notice = waiting.shift();
  if (notice === undefined) {
    el.hidden = true;
    return;
  }
  el.replaceChildren();
  const words = document.createElement("span");
  words.className = "icon-label";
  words.textContent = `${notice.headline}。${notice.detail}`;
  const goal = document.createElement("strong");
  goal.className = "gift";
  goal.ariaHidden = "true";
  goal.append(smallIcon("flag"), notice.goal === null ? "" : n(notice.goal));
  el.append(words, goal);
  if (notice.reward > 0) {
    const reward = document.createElement("span");
    reward.className = "gift";
    reward.title = `祝い金 ${n(notice.reward)}`;
    reward.ariaHidden = "true";
    reward.append(smallIcon("coin"), `+${n(notice.reward)}`);
    el.append(reward);
  }
  if (notice.slots > 0) {
    // 増えた枠はすぐ使えるので、押すと土地を買う道具を持つ
    const land = document.createElement("button");
    land.type = "button";
    land.className = "gift gift-land";
    land.title = `買える土地の枠が ${n(notice.slots)} 増えた。押すと土地を買う道具を持つ`;
    land.ariaLabel = land.title;
    land.append(smallIcon("land"), `+${n(notice.slots)}`);
    land.addEventListener("click", () => {
      const buy = document.querySelector<HTMLButtonElement>('#toolbar [data-tool="buy"]');
      buy?.click();
      // 押したボタンは消えるので、フォーカスを道具のボタンへ移す
      buy?.focus();
      showNext(el);
    });
    el.append(land);
  }
  for (const gift of notice.gifts) {
    const item = document.createElement("span");
    item.className = "gift";
    item.title = gift.text;
    item.ariaHidden = "true";
    item.append(...gift.icons.map((id) => smallIcon(id.slice(2))), gift.note);
    el.append(item);
  }
  el.hidden = false;
  el.dataset.count = String(Number(el.dataset.count ?? 0) + 1);
  const fade = () => {
    // フォーカスがあるあいだは消さない。消すとフォーカスが外れる
    if (el.contains(document.activeElement)) {
      noticeTimer = setTimeout(fade, NOTICE_MS);
    } else {
      showNext(el);
    }
  };
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(fade, NOTICE_MS);
}

/** 取り消しとやり直しで街が差し替わったら、出ている知らせと待っている知らせを捨て、次に見た段階を基準にする。 */
export function forgetMilestones(): void {
  waiting.length = 0;
  clearTimeout(noticeTimer);
  const el = document.querySelector<HTMLElement>("#milestone-notice");
  if (el !== null) {
    el.hidden = true;
  }
  tracker.reset();
}

const causeTracker = new HappinessCauseTracker();

/** 理由を出している点。null なら、街全体でいちばん下げている理由を出す。 */
let openPart: HappinessPartName | null = null;

/** 点を選んでいないときに出す理由の数。 */
const WORST_COUNT = 3;

function causeRow(c: CauseRow, widest: number): HTMLLIElement {
  const people = document.createElement("span");
  people.className = "figure";
  people.append(smallIcon("people"), n(c.citizens));
  const row = effectRow(c.label, c.effect / widest, signedPoints(c.effect), [people]);
  if (c.name === "longCommute") {
    row.title = "通勤が 60 分より長い住民";
  }
  if (c.change !== null) {
    const moved = `1 日前より ${signedPoints(c.change)}`;
    row.title = [row.title, moved].filter((t) => t !== "").join("。");
    const change = document.createElement("span");
    change.textContent = c.change > 0 ? "▲" : "▼";
    change.style.color = c.change > 0 ? "var(--good)" : "var(--bad)";
    change.setAttribute("aria-label", moved);
    change.setAttribute("role", "img");
    row.querySelector(".effect-label")?.append(" ", change);
  }
  row.append(fixButton(c));
  return row;
}

/** 理由の手立てを押したときにすること。 */
let applyFix: (fix: CauseFix) => void = () => {};

let feeTooHigh = false;
/** 車を持てない理由が料金かどうかを受け取る。手立ての絵が変わる。 */
export function setCarlessByFee(byFee: boolean): void {
  feeTooHigh = byFee;
}

let cutKinds: readonly number[] = [];
/** 道路から切れていて、つなげば不足が減る施設の種類の値を受け取る。電気と水道の手立ての絵が変わる。 */
export function setCutFacilities(kinds: readonly number[]): void {
  cutKinds = [...new Set(kinds)].sort();
}

/** 手立てのボタンの幅に収まらない道具の、短い名前。 */
const SHORT_NAMES: Readonly<Record<string, string>> = {
  "zone-ResidentialLow": "低密度",
  "service-ParkingLot": "駐車場",
};

/** 手立ての絵の下に添える短い言葉。 */
function fixWord(text: string): HTMLElement {
  const el = document.createElement("span");
  el.className = "fix-word";
  el.textContent = text;
  return el;
}

/** 行の終わりに置く手立ての絵。道具と収支は押せるボタンにし、手立てがなければ空けておく。 */
function fixButton(c: CauseRow): HTMLElement {
  const fix = causeFix(c.name, c.effect, feeTooHigh, cutKinds);
  if (fix === null || fix.kind === "jobs") {
    const mark = document.createElement("span");
    mark.className = "cause-fix";
    if (fix !== null) {
      mark.title = "職場の段階が上がると蓄えが増える。住宅の税率が 10% を超えると減る";
      mark.role = "img";
      mark.ariaLabel = mark.title;
      const up = document.createElement("span");
      up.append(smallIcon("briefcase"), "▲");
      mark.append(up, fixWord("職場の段階"));
    }
    return mark;
  }
  const button = document.createElement("button");
  button.type = "button";
  button.className = "cause-fix";
  button.dataset.fix = c.name;
  button.title =
    fix.kind === "finance"
      ? "収支を開く"
      : fix.kind === "connect"
        ? "道路から切れた施設へ移り、つなぐ道路の道具を持つ"
        : `${toolName(fix.tool)}の道具を持つ`;
  button.ariaLabel = button.title;
  button.append(
    fix.kind === "finance"
      ? smallIcon("coin")
      : toolPictureOf(fix.kind === "connect" ? CONNECT_TOOL : fix.tool),
    fixWord(
      fix.kind === "finance"
        ? "収支"
        : fix.kind === "connect"
          ? "つなぐ"
          : (SHORT_NAMES[fix.tool] ?? toolName(fix.tool)),
    ),
  );
  button.addEventListener("click", () => applyFix(fix));
  return button;
}

let causesShown = "";
/** 一覧の中を押しているあいだは作り直さない。押した要素が消えると、離しても押したことにならない。 */
let pressingCauses = false;

function renderCauses(): void {
  const list = document.querySelector<HTMLElement>("#overview-causes");
  if (list === null || pressingCauses) {
    return;
  }
  for (const button of document.querySelectorAll<HTMLElement>("#overview-parts button")) {
    button.setAttribute("aria-pressed", String(button.dataset.part === openPart));
  }
  const rows = causeTracker.rows(openPart, WORST_COUNT);
  // 見た目が同じなら作り直さない
  const key = JSON.stringify([
    openPart,
    feeTooHigh,
    cutKinds,
    rows.map((r) => [r.label, signedPoints(r.effect), r.citizens, r.change?.toFixed(1)]),
  ]);
  if (key === causesShown) {
    return;
  }
  causesShown = key;
  const focused = document.activeElement;
  const refocus =
    focused instanceof HTMLElement && list.contains(focused) ? focused.dataset.fix : undefined;
  const widest = Math.max(1, ...rows.map((r) => Math.abs(r.effect)));
  list.replaceChildren(
    ...(rows.length === 0 && openPart !== null
      ? [effectRow("下げている理由はない", 0, signedPoints(0))]
      : rows.map((r) => causeRow(r, widest))),
  );
  if (refocus !== undefined) {
    list.querySelector<HTMLElement>(`[data-fix="${refocus}"]`)?.focus();
  }
}

/** 点の絵を押すと、その点の理由だけを出す。もう一度押すと、街全体に戻る。fix は、手立ての絵を押したときに呼ぶ。 */
export function setupHappinessParts(fix: (fix: CauseFix) => void): void {
  applyFix = fix;
  document.querySelector("#overview-causes")?.addEventListener("pointerdown", () => {
    pressingCauses = true;
  });
  const release = () => {
    if (pressingCauses) {
      // click は pointerup のあとに届くので、それを待ってから作り直す
      setTimeout(() => {
        pressingCauses = false;
        renderCauses();
      });
    }
  };
  window.addEventListener("pointerup", release);
  window.addEventListener("pointercancel", release);
  for (const button of document.querySelectorAll<HTMLElement>("#overview-parts button")) {
    button.addEventListener("click", () => {
      const part = button.dataset.part as HappinessPartName;
      openPart = openPart === part ? null : part;
      renderCauses();
    });
  }
}

/** 点数を、段の色とメーターの長さと説明の文に写す。住民がいなければ、点数がまだないものとして出す。 */
function setScore(el: HTMLElement, score: number, text: string, empty: boolean): void {
  el.dataset.level = empty ? "none" : scoreLevel(score);
  el.style.setProperty("--v", empty ? "0" : (score / HAPPINESS_FULL).toFixed(3));
  el.title = text;
  el.setAttribute("aria-label", text);
}

let shownOverview: Overview | null = null;

function renderScores(): void {
  const o = shownOverview;
  if (o === null) {
    return;
  }
  const empty = o.population === 0;
  const total = document.querySelector<HTMLElement>("#overview-happiness");
  if (total !== null) {
    setScore(total, o.happiness, empty ? "幸福度：住民がいない" : formatHappiness(o), empty);
    total
      .querySelector("use")
      ?.setAttribute("href", FACES[empty ? "low" : scoreLevel(o.happiness)]);
    const number = total.querySelector("strong");
    if (number !== null) {
      number.textContent = empty ? "–" : n(o.happiness);
    }
  }
  for (const p of happinessParts(o)) {
    const button = document.querySelector<HTMLElement>(`#overview-parts [data-part="${p.name}"]`);
    if (button !== null) {
      const why = causeTracker.summary(p.name);
      const text = empty
        ? `${p.label}：住民がいない`
        : [p.text, why ?? ""].filter(Boolean).join("・");
      setScore(button, p.value, text, empty);
    }
  }
}

/** Worker から届いた、幸福度が下がっている理由を出す。 */
export function renderHappinessCauses(values: readonly number[], tick: number): void {
  causeTracker.observe(values, tick);
  renderScores();
  renderCauses();
}

/** 詳細の欄が見えているあいだだけ watch(true) になるよう、欄の開け閉めを伝える。 */
export function watchOverview(panel: HTMLElement, watch: (active: boolean) => void): void {
  let last = false;
  const update = () => {
    const active = !panel.hidden;
    if (active !== last) {
      last = active;
      watch(active);
    }
  };
  new MutationObserver(update).observe(panel, {
    attributes: true,
    attributeFilter: ["hidden"],
  });
  update();
}

export function renderOverview(o: Overview): void {
  const set = (selector: string, text: string) => {
    const el = document.querySelector<HTMLElement>(selector);
    if (el !== null) {
      el.textContent = text;
    }
  };
  set("#overview-population", n(o.population));
  set("#hud-population", n(o.population));
  set("#hud-target", n(o.nextPopulation));
  const progress = Math.min(1, o.population / Math.max(1, o.nextPopulation)).toFixed(3);
  const people = document.querySelector<HTMLElement>("#hud-people");
  if (people !== null) {
    people.title = `${formatPopulation(o)}。${formatNextMilestone(o)}`;
    people.setAttribute("aria-label", people.title);
    people.style.setProperty("--v", progress);
  }
  set("#overview-target", n(o.nextPopulation));
  set("#overview-next", formatNextMilestone(o));
  const summary = document.querySelector<HTMLElement>("#overview-goal summary");
  if (summary !== null) {
    const text = `${formatPopulation(o)}。${formatRemaining(o)}`;
    summary.title = text;
    summary.setAttribute("aria-label", text);
    summary.style.setProperty("--v", progress);
  }
  const ages = document.querySelector<HTMLElement>("#overview-ages");
  if (ages !== null) {
    const groups = agesText(o.ages);
    ages.hidden = groups.length === 0;
    ages.setAttribute("aria-label", groups.map((g) => g.text).join("、"));
    for (const [i, g] of groups.entries()) {
      const figure = ages.children[i];
      const number = figure?.querySelector("span");
      if (figure instanceof HTMLElement && number) {
        figure.title = g.text;
        number.textContent = g.percent;
      }
    }
  }
  shownOverview = o;
  renderScores();
  const root = document.querySelector<HTMLElement>("#overview");
  if (root !== null) {
    // test:wasm が読む
    root.dataset.population = String(o.population);
    root.dataset.milestone = String(o.milestone);
  }
  const notice = tracker.observe(o);
  if (notice !== null) {
    announce([notice]);
  }
}
