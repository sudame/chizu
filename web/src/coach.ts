// 最初の手順の手本。次に押すボタンや、地図で引きずる動きを、動く手と図で見せる（docs/map-style.md の「絵で伝える」）。
// どこで何を見せるかの計算は DOM に頼らず、描くのは setupCoach が受け持つ。

import type { StepId } from "./first-steps.ts";
import type { Point } from "./map/camera.ts";
import { HIGHWAY_CODE } from "./map/lanes.ts";
import type { Tile } from "./map/roads.ts";
import { SEGMENT_STRIDE, type ServiceName } from "./protocol/messages.ts";
import { facilityMark } from "./tool-pictures.ts";

/** 手本にする道具。`tool` を勧め、`accepts` のどれを持っていても、地図での動きに進む。 */
type Lesson = {
  menu: string;
  tool: string;
  accepts: RegExp;
};

/** 手本の元になる、いまの手順の様子。 */
export type CoachStep = {
  id: StepId;
  /** 勧める施設。施設の手順でないときは null。 */
  service: ServiceName | null;
  /** 住む所の区画がもうある。 */
  homes: boolean;
  /** 押すだけの手順のボタン。 */
  button: string | null;
};

function lessonOf(step: CoachStep): Lesson | null {
  if (step.id === "road") {
    return { menu: "road", tool: "road-Medium", accepts: /^road-/ };
  }
  if (step.id === "utilities" && step.service !== null) {
    const tool = `service-${step.service}`;
    return { menu: "utility", tool, accepts: new RegExp(`^${tool}$`) };
  }
  if (step.id === "zones") {
    return step.homes
      ? { menu: "zone", tool: "zone-Commercial", accepts: /^zone-(Commercial|Industrial|Office)$/ }
      : { menu: "zone", tool: "zone-ResidentialLow", accepts: /^zone-Residential/ };
  }
  return null;
}

/**
 * いま手で指す所。ボタンのセレクターか、地図（"map"）か、何も指さない（null）。
 * 道具を選ぶまでは、帯のボタン、開いた 2 段目の札の順に指す。
 */
export function coachTarget(
  step: CoachStep,
  tool: string,
  isMenuOpen: (menu: string) => boolean,
  confirming = false,
): string | null {
  const lesson = lessonOf(step);
  if (lesson === null) {
    return step.button;
  }
  if (lesson.accepts.test(tool)) {
    return confirming ? "#ghost-place" : "map";
  }
  return isMenuOpen(lesson.menu)
    ? `button[data-tool="${lesson.tool}"]`
    : `button[data-menu="${lesson.menu}"]`;
}

/** 地図での手本。from から to へ手を動かし、corners が囲む形を伸ばす。座標はマスの単位のワールド座標である。 */
export type Demo = {
  from: Point;
  to: Point;
  /** 進み具合 t（0〜1）のときの形の角。 */
  shape(t: number): Point[];
  service: ServiceName | null;
  kind: "road" | "service" | "homes" | "jobs";
};

const ROAD_LENGTH = 14;
const ROAD_HALF = 0.5;
/** 塗る区画の手本の、道路に沿った長さと奥行き。 */
const ZONE_LENGTH = 10;
const ZONE_DEPTH = 4;

const add = (p: Point, u: Point, k: number): Point => ({ x: p.x + u.x * k, y: p.y + u.y * k });
const center = (t: Tile): Point => ({ x: t.x + 0.5, y: t.y + 0.5 });

/** 帯の角。a から b へ向かう線の、片側の offset から offset + width までを囲む。 */
function band(a: Point, b: Point, n: Point, offset: number, width: number): Point[] {
  return [
    add(a, n, offset),
    add(b, n, offset),
    add(b, n, offset + width),
    add(a, n, offset + width),
  ];
}

type Line = { a: Point; b: Point; length: number; u: Point; n: Point };
function lineOf(a: Point, b: Point): Line | null {
  const length = Math.hypot(b.x - a.x, b.y - a.y);
  if (length === 0) {
    return null;
  }
  const u = { x: (b.x - a.x) / length, y: (b.y - a.y) / length };
  return { a, b, length, u, n: { x: -u.y, y: u.x } };
}

function linesOf(segments: ArrayLike<number>, highway: boolean): Line[] {
  const lines: Line[] = [];
  for (let i = 0; i + SEGMENT_STRIDE <= segments.length; i += SEGMENT_STRIDE) {
    const at = (k: number) => segments[i + k] ?? 0;
    if ((at(4) === HIGHWAY_CODE) !== highway) {
      continue;
    }
    const line = lineOf(center({ x: at(0), y: at(1) }), center({ x: at(2), y: at(3) }));
    if (line !== null) {
      lines.push(line);
    }
  }
  return lines;
}

/** 角が囲む長方形の、すべてのマスが条件に合うか。 */
function everyTile(corners: readonly Point[], ok: (x: number, y: number) => boolean): boolean {
  const xs = corners.map((p) => p.x);
  const ys = corners.map((p) => p.y);
  for (let y = Math.round(Math.min(...ys)); y < Math.round(Math.max(...ys)); y++) {
    for (let x = Math.round(Math.min(...xs)); x < Math.round(Math.max(...xs)); x++) {
      if (!ok(x, y)) {
        return false;
      }
    }
  }
  return true;
}

/** 手本を置く街の様子。 */
export type CoachTown = {
  end: Tile | null;
  segments: ArrayLike<number>;
  /** 買ってあって、水でも道路でもなく、区画も建物も施設もないマスか。 */
  isFree(x: number, y: number): boolean;
  /** 施設の敷地の、間口と奥行き。 */
  siteOf(service: ServiceName): { width: number; depth: number };
};

/** 高速道路の端から、その向きのまま街の側へ延びる道路の手本。 */
function roadDemo({ end, segments }: CoachTown): Demo | null {
  if (end === null) {
    return null;
  }
  const from = center(end);
  const near = (p: Point) => Math.hypot(p.x - from.x, p.y - from.y);
  const highway = linesOf(segments, true).find((l) => near(l.a) === 0 || near(l.b) === 0);
  const u =
    highway === undefined
      ? { x: 0, y: -1 }
      : near(highway.b) === 0
        ? highway.u
        : { x: -highway.u.x, y: -highway.u.y };
  const n = { x: -u.y, y: u.x };
  return {
    from,
    to: add(from, u, ROAD_LENGTH),
    shape: (t) => band(from, add(from, u, ROAD_LENGTH * t), n, -ROAD_HALF, 2 * ROAD_HALF),
    service: null,
    kind: "road",
  };
}

/**
 * 地図での手本を作る。そのまままねれば置ける所だけで見せるので、縦横の道路の脇で、空いている所を探す。
 * 見つからなければ null。
 */
export function demoOf(step: CoachStep, town: CoachTown): Demo | null {
  if (step.id === "road") {
    return roadDemo(town);
  }
  const { service } = step;
  if (step.id !== "zones" && service === null) {
    return null;
  }
  const { end, segments, isFree } = town;
  const far = (p: Point) => (end === null ? 0 : Math.hypot(p.x - end.x, p.y - end.y));
  // 施設も区画も縦横にしか置けない
  const lines = linesOf(segments, false)
    .filter((l) => l.u.x === 0 || l.u.y === 0)
    .sort((p, q) => q.length - p.length);
  const site = service === null ? null : town.siteOf(service);
  for (const line of lines) {
    // 高速道路から遠い端から探す。近い端は、開いた道具の 2 段目に隠れやすい
    const back = far(line.b) > far(line.a);
    const start = back ? line.b : line.a;
    const u = back ? { x: -line.u.x, y: -line.u.y } : line.u;
    const width = site?.width ?? Math.min(ZONE_LENGTH, Math.floor(line.length));
    const depth = site?.depth ?? ZONE_DEPTH;
    // 線の端はマスの真ん中なので、マスの縁にそろえる
    const edge = add(start, u, -ROAD_HALF);
    for (let along = 0; along + width <= line.length + 1; along++) {
      for (const n of [
        { x: -u.y, y: u.x },
        { x: u.y, y: -u.x },
      ]) {
        const at = add(edge, u, along);
        const shape = (t: number) => band(at, add(at, u, width * t), n, ROAD_HALF, depth * t);
        if (!everyTile(shape(1), isFree)) {
          continue;
        }
        if (site !== null) {
          const middle = add(add(at, u, width / 2), n, ROAD_HALF + depth / 2);
          return { from: middle, to: middle, shape: () => shape(1), service, kind: "service" };
        }
        return {
          from: add(add(at, u, 0.5), n, ROAD_HALF + 0.5),
          to: add(add(at, u, width - 0.5), n, ROAD_HALF + depth - 0.5),
          shape,
          service: null,
          kind: step.homes ? "jobs" : "homes",
        };
      }
    }
  }
  return null;
}

/** 手本 1 回ぶんの時間（ミリ秒）。押す、動かす、見せておく、消える、の順である。 */
const PERIOD_MS = 2600;
const PRESS = 0.15;
const MOVE = 0.65;
const FADE = 0.9;
/** 手本の場所を選び直す間隔（ミリ秒）。 */
const REFRESH_MS = 1000;

/** 1 回押すのにかける時間の割合。 */
const CLICK = 0.15;

/**
 * 時刻 now での、動かす割合、手を押し込む割合、濃さ。
 * ふだんは押したまま動かす。`clicks` なら、始点と終点で 1 回ずつ押し、そのあいだは離して動かす。
 */
export function coachPhase(
  now: number,
  clicks = false,
): { move: number; press: number; alpha: number } {
  const t = (now % PERIOD_MS) / PERIOD_MS;
  const linear = Math.min(1, Math.max(0, (t - PRESS) / (MOVE - PRESS)));
  const click = (from: number) => Math.max(0, 1 - Math.abs(t - from - CLICK / 2) / (CLICK / 2));
  return {
    move: linear * linear * (3 - 2 * linear),
    press: clicks
      ? click(0) + click(MOVE)
      : t < PRESS
        ? t / PRESS
        : t < MOVE
          ? 1
          : Math.max(0, 1 - (t - MOVE) / 0.1),
    alpha: t < FADE ? 1 : 1 - (t - FADE) / (1 - FADE),
  };
}

const SVG_NS = "http://www.w3.org/2000/svg";
/** 指先が (0, 0) に来る手。 */
const HAND =
  '<path d="M-3 3a3 3 0 0 1 6 0v9l6.5 1.6a4 4 0 0 1 3 4.4l-1.2 6.5a5 5 0 0 1-4.9 4H.5a6 6 0 0 1-5-2.7l-5-7.7a2.6 2.6 0 0 1 4-3.2L-3 17.5Z" fill="#fff" stroke="#202124" stroke-width="1.8" stroke-linejoin="round"/>';

export type Coach = {
  /** 毎フレーム呼ぶ。toScreen はワールド座標を画面の座標に直す。 */
  frame(
    now: number,
    view: {
      step: CoachStep | null;
      tool: string;
      town: CoachTown;
      /** 指で施設を仮に置いて、決めるのを待っているか。 */
      confirming: boolean;
      toScreen: (p: Point) => Point;
    },
  ): void;
};

export function setupCoach(root: SVGSVGElement): Coach {
  const shape = document.createElementNS(SVG_NS, "path");
  const mark = document.createElementNS(SVG_NS, "g");
  const hand = document.createElementNS(SVG_NS, "g");
  const ring = document.createElementNS(SVG_NS, "circle");
  ring.setAttribute("class", "coach-ring");
  const palm = document.createElementNS(SVG_NS, "g");
  palm.innerHTML = HAND;
  hand.append(ring, palm);
  root.append(shape, mark, hand);
  const still = window.matchMedia("(prefers-reduced-motion: reduce)");
  // マウスでは、道路を引きずっても引けず、始点と終点を押す
  const touch = window.matchMedia("(pointer: coarse)");
  let marked: ServiceName | null = null;
  let cached: { key: string; at: number; demo: Demo | null } | null = null;
  /** 空いている所を探すのは重いので、手順が変わったときと、しばらくたったときだけ作り直す。 */
  const demoFor = (now: number, step: CoachStep, town: CoachTown): Demo | null => {
    const key = `${step.id}|${step.service}|${step.homes}|${town.segments.length}`;
    if (cached === null || cached.key !== key || now - cached.at > REFRESH_MS) {
      cached = { key, at: now, demo: demoOf(step, town) };
    }
    return cached.demo;
  };
  const place = (el: SVGElement, p: Point) =>
    el.setAttribute("transform", `translate(${p.x} ${p.y})`);

  return {
    frame(now, { step, tool, town, confirming, toScreen }) {
      const isMenuOpen = (menu: string) =>
        document.querySelector<HTMLElement>(`#menu-${menu}`)?.hidden === false;
      const target = step === null ? null : coachTarget(step, tool, isMenuOpen, confirming);
      // test:wasm が読む
      if (root.dataset.target !== (target ?? "")) {
        root.dataset.target = target ?? "";
      }
      const button = target === null || target === "map" ? null : document.querySelector(target);
      const demo = target === "map" && step !== null ? demoFor(now, step, town) : null;
      const shown = demo !== null || button !== null;
      root.classList.toggle("shown", shown);
      if (!shown) {
        return;
      }
      // 動きを控える設定では、終わりの形を止めて見せる
      const phase = still.matches
        ? { move: 1, press: 0, alpha: 1 }
        : coachPhase(now, demo?.kind === "road" && !touch.matches);
      ring.setAttribute("r", String(6 + 14 * phase.press));
      ring.setAttribute("opacity", String(phase.press * (1 - phase.press * 0.6)));
      palm.setAttribute("transform", `scale(${1 - 0.12 * phase.press})`);
      root.style.opacity = String(button === null ? phase.alpha : 1);
      shape.setAttribute("class", `coach-shape ${demo?.kind ?? ""}`);
      if (demo === null) {
        shape.setAttribute("d", "");
        mark.setAttribute("display", "none");
        const box = button?.getBoundingClientRect();
        // 絵の下の端を指し、絵そのものは隠さない
        place(hand, {
          x: (box?.x ?? 0) + (box?.width ?? 0) * 0.62,
          y: (box?.y ?? 0) + (box?.height ?? 0) * 0.6,
        });
        return;
      }
      const at = {
        x: demo.from.x + (demo.to.x - demo.from.x) * phase.move,
        y: demo.from.y + (demo.to.y - demo.from.y) * phase.move,
      };
      place(hand, toScreen(at));
      const corners = demo.shape(phase.move).map(toScreen);
      const placed = demo.kind !== "service" || phase.move > 0;
      shape.setAttribute("d", placed ? `M${corners.map((p) => `${p.x} ${p.y}`).join("L")}Z` : "");
      mark.setAttribute("display", demo.service !== null && placed ? "inline" : "none");
      if (demo.service !== null) {
        if (marked !== demo.service) {
          marked = demo.service;
          mark.innerHTML = facilityMark(demo.service, 0, 0, 10);
        }
        place(mark, toScreen(at));
      }
    },
  };
}
