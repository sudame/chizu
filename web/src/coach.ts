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
    return { menu: "service", tool, accepts: new RegExp(`^${tool}$`) };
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
): string | null {
  const lesson = lessonOf(step);
  if (lesson === null) {
    return step.button;
  }
  if (lesson.accepts.test(tool)) {
    return "map";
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
/** 施設の手本の、敷地の 1 辺。 */
const SITE = 3;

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

/** 地図での手本を作る。もとになる道路がなければ null。 */
export function demoOf(
  step: CoachStep,
  end: Tile | null,
  segments: ArrayLike<number>,
): Demo | null {
  if (step.id === "road") {
    if (end === null) {
      return null;
    }
    const from = center(end);
    // 高速道路の向きのまま、街の側へ延ばす
    const near = (p: Point) => Math.hypot(p.x - from.x, p.y - from.y);
    const highway = linesOf(segments, true).find((l) => near(l.a) === 0 || near(l.b) === 0);
    const u =
      highway === undefined
        ? { x: 0, y: -1 }
        : near(highway.b) === 0
          ? highway.u
          : { x: -highway.u.x, y: -highway.u.y };
    const to = add(from, u, ROAD_LENGTH);
    const n = { x: -u.y, y: u.x };
    return {
      from,
      to,
      shape: (t) => band(from, add(from, u, ROAD_LENGTH * t), n, -ROAD_HALF, 2 * ROAD_HALF),
      service: null,
      kind: "road",
    };
  }
  const longest = linesOf(segments, false).sort((p, q) => q.length - p.length)[0];
  if (longest === undefined) {
    return null;
  }
  // 高速道路から遠い端から始める。近い端は、開いた道具の 2 段目に隠れやすい
  const far = (p: Point) => (end === null ? 0 : Math.hypot(p.x - end.x, p.y - end.y));
  const line = far(longest.b) > far(longest.a) ? lineOf(longest.b, longest.a) : longest;
  const { a, u, n, length } = line ?? longest;
  if (step.id === "utilities") {
    const along = Math.max(0, Math.min(length - SITE, step.service === "WaterPump" ? 7 : 3));
    const start = add(a, u, along);
    const at = add(add(start, u, SITE / 2), n, ROAD_HALF + SITE / 2);
    return {
      from: at,
      to: at,
      shape: () => band(start, add(start, u, SITE), n, ROAD_HALF, SITE),
      service: step.service,
      kind: "service",
    };
  }
  if (step.id === "zones") {
    // 施設の手本と反対の側に、住む所と働く所を道路に沿って並べる
    const side = { x: -n.x, y: -n.y };
    const size = Math.min(ZONE_LENGTH, length / 2);
    const start = add(a, u, step.homes ? size : 0);
    const stop = add(start, u, size);
    return {
      from: add(start, side, ROAD_HALF + 0.5),
      to: add(stop, side, ROAD_HALF + ZONE_DEPTH - 0.5),
      shape: (t) => band(start, add(start, u, size * t), side, ROAD_HALF, ZONE_DEPTH * t),
      service: null,
      kind: step.homes ? "jobs" : "homes",
    };
  }
  return null;
}

/** 手本 1 回ぶんの時間（ミリ秒）。押す、動かす、見せておく、消える、の順である。 */
const PERIOD_MS = 2600;
const PRESS = 0.15;
const MOVE = 0.65;
const FADE = 0.9;

/** 時刻 now での、動かす割合、手を押し込む割合、濃さ。 */
export function coachPhase(now: number): { move: number; press: number; alpha: number } {
  const t = (now % PERIOD_MS) / PERIOD_MS;
  const linear = Math.min(1, Math.max(0, (t - PRESS) / (MOVE - PRESS)));
  return {
    move: linear * linear * (3 - 2 * linear),
    press: t < PRESS ? t / PRESS : t < MOVE ? 1 : Math.max(0, 1 - (t - MOVE) / 0.1),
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
      end: Tile | null;
      segments: ArrayLike<number> | null;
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
  let marked: ServiceName | null = null;
  const place = (el: SVGElement, p: Point) =>
    el.setAttribute("transform", `translate(${p.x} ${p.y})`);

  return {
    frame(now, { step, tool, end, segments, toScreen }) {
      const isMenuOpen = (menu: string) =>
        document.querySelector<HTMLElement>(`#menu-${menu}`)?.hidden === false;
      const target = step === null ? null : coachTarget(step, tool, isMenuOpen);
      // test:wasm が読む
      if (root.dataset.target !== (target ?? "")) {
        root.dataset.target = target ?? "";
      }
      const button = target === null || target === "map" ? null : document.querySelector(target);
      const demo =
        target === "map" && step !== null && segments !== null ? demoOf(step, end, segments) : null;
      const shown = demo !== null || button !== null;
      root.classList.toggle("shown", shown);
      if (!shown) {
        return;
      }
      // 動きを控える設定では、終わりの形を止めて見せる
      const phase = still.matches ? { move: 1, press: 0, alpha: 1 } : coachPhase(now);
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
