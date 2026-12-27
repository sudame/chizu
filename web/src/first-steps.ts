// 新しく始めた街で、最初にすることを 1 つずつ案内する。することは動く手本（coach.ts）で見せ、札には進み具合の絵と短い見出しだけを出す。
// 街の様子から済んだ手順を見分け、次の手順に進める。
// 最後まで進むか閉じたら、ブラウザに覚えさせ、次に新しく始めたときは出さない。

import type { CoachStep } from "./coach.ts";
import type { Point, Viewport } from "./map/camera.ts";
import { HIGHWAY_CODE } from "./map/lanes.ts";
import type { Tile } from "./map/roads.ts";
import { buildRoadIndex } from "./map/snap.ts";
import {
  FACILITY_STRIDE,
  NODE_STRIDE,
  SEGMENT_STRIDE,
  serviceCode,
  TILE_ZONE_SHIFT,
} from "./protocol/messages.ts";

/** 街の、最初の手順に関わる様子。 */
export type Progress = {
  /** 高速道路の端に、引いた道路がつながっている。 */
  road: boolean;
  power: boolean;
  water: boolean;
  /** 住む所の区画がある。 */
  homes: boolean;
  /** 働く所の区画がある。 */
  jobs: boolean;
  population: number;
  /** 一時停止している。待つ手順では、先に解いてもらう。 */
  paused: boolean;
};

export const NO_PROGRESS: Progress = {
  road: false,
  power: false,
  water: false,
  homes: false,
  jobs: false,
  population: 0,
  paused: false,
};

export type StepId = "road" | "utilities" | "zones" | "wait" | "done";
export type Step = {
  id: StepId;
  title: string;
  /** 札にポインターを合わせたときと、読み上げで伝える、くわしいやり方。 */
  detail: string;
  /** 目印を付けるボタンの、属性か id のセレクター。 */
  target: string | null;
};

/** 札に並べる、手順ごとの絵（index.html の symbol の名前）。 */
const STEP_ICONS: readonly (readonly string[])[] = [
  ["road"],
  ["bolt", "drop"],
  ["home", "shop"],
  ["people"],
];
/** 最後の札を、閉じられなくても消すまでの時間（ミリ秒）。 */
const DONE_MS = 10_000;

/** 済ませる手順の数。最後の「done」は数えない。 */
export const STEP_COUNT = 4;

/** いま案内する手順と、その番号（1 から。最後は STEP_COUNT を超える）。 */
export function currentStep(p: Progress): { index: number; step: Step } {
  if (!p.road) {
    return {
      index: 1,
      step: {
        id: "road",
        title: "高速道路から道路を引く",
        detail:
          "下の「道路」で大きさを選び、地図の青い印を押してから、行き先を押す。続けて押すと、その先へ延ばせる。",
        target: '[data-menu="road"]',
      },
    };
  }
  if (!p.power || !p.water) {
    const missing = [...(p.power ? [] : ["発電所"]), ...(p.water ? [] : ["浄水場"])].join("と");
    return {
      index: 2,
      step: {
        id: "utilities",
        title: `${missing}を置く`,
        detail:
          "「電気・水道」から選び、道路のすぐ脇を押す。電気と水は、つながった道路に沿って届く。",
        target: '[data-menu="utility"]',
      },
    };
  }
  if (!p.homes || !p.jobs) {
    return {
      index: 3,
      step: {
        id: "zones",
        title: p.homes
          ? "働く所の区画を塗る"
          : p.jobs
            ? "住む所の区画を塗る"
            : "家と職場の区画を塗る",
        detail:
          "「区画」から選び、道路沿いを引きずって塗る。住宅に人が住み、商業、工業、オフィスで働く。",
        target: '[data-menu="zone"]',
      },
    };
  }
  if (p.population === 0 && p.paused) {
    return {
      index: 4,
      step: {
        id: "wait",
        title: "一時停止を解く",
        detail: "時間が止まっている。左上の一時停止のボタンをもう一度押すと、建物が建ちはじめる。",
        target: "#pause",
      },
    };
  }
  if (p.population === 0) {
    return {
      index: 4,
      step: {
        id: "wait",
        title: "人が越してくるのを待つ",
        detail: "速度を 48 倍にすると、すぐに建物が建ちはじめる。",
        target: '[data-speed="48"]',
      },
    };
  }
  return {
    index: STEP_COUNT + 1,
    step: {
      id: "done",
      title: "街が動きはじめた",
      detail:
        "ここからは、需要を見て区画を足していく。困ったことは右上の鐘に届き、人口が増えると土地と設備が増える。",
      target: null,
    },
  };
}

/** 高速道路の、街の側の端。外の世界につながる端は除く。高速道路がなければ null。 */
export function highwayEnd(segments: Float64Array, nodes: Float64Array): Tile | null {
  const outside = new Set<string>();
  for (let i = 0; i + NODE_STRIDE <= nodes.length; i += NODE_STRIDE) {
    if (nodes[i + 3] === 1) {
      outside.add(`${nodes[i]},${nodes[i + 1]}`);
    }
  }
  // 区間が分かれていても、街の側の端は 1 つの区間だけが使う
  const ends = new Map<string, { tile: Tile; uses: number }>();
  for (let i = 0; i + SEGMENT_STRIDE <= segments.length; i += SEGMENT_STRIDE) {
    const [ax = 0, ay = 0, bx = 0, by = 0, kind = 0] = segments.subarray(i, i + SEGMENT_STRIDE);
    if (kind !== HIGHWAY_CODE) {
      continue;
    }
    for (const tile of [
      { x: ax, y: ay },
      { x: bx, y: by },
    ]) {
      const key = `${tile.x},${tile.y}`;
      if (!outside.has(key)) {
        ends.set(key, { tile, uses: (ends.get(key)?.uses ?? 0) + 1 });
      }
    }
  }
  return [...ends.values()].find((e) => e.uses === 1)?.tile ?? null;
}

/** 高速道路の端 end に、高速道路でない道路がつながっているか。 */
export function isHighwayJoined(
  segments: Float64Array,
  nodes: Float64Array,
  end: Tile | null,
): boolean {
  if (end === null) {
    return segments.length > 0;
  }
  const index = buildRoadIndex(segments, nodes);
  return (index.through.get(`${end.x},${end.y}`) ?? []).some(
    (id) => index.segments[id]?.highway === false,
  );
}

/** 端を画面の真ん中からずらす量。画面の短い辺に対する割合。 */
const END_OFFSET = 0.2;
/** 道具の帯、その上に開いた 2 段目、見積もりの行が覆う、画面の下からの高さ（CSS ピクセル）。余白を含む。 */
const TOOLS_HEIGHT = 270;
/** 道具の帯が 2 段になる幅（index.html の 560px の区切り）と、そのときの高さ。 */
const NARROW_WIDTH = 560;
const NARROW_TOOLS_HEIGHT = 365;
/** 道路の 2 段目が 2 行になる幅（index.html の 1200px の区切り）と、そのときの高さ。 */
const MIDDLE_WIDTH = 1200;
const MIDDLE_TOOLS_HEIGHT = 345;
/** 背の低い画面でも、端をこれより上（画面の高さに対する割合）には上げない。街をつくる側が見えなくなる。 */
const END_HIGHEST = 0.42;

/**
 * 新しい街を見始める位置。高速道路の端を見せながら、街をつくる側（inside）を広く取る。
 * 端は画面の真ん中の近くに置き、背の低い画面でも、開いた道具の 2 段目に隠れない高さまで上げる。
 */
export function startView(end: Tile, inside: Point, viewport: Viewport, zoom: number): Point {
  const from = { x: end.x + 0.5, y: end.y + 0.5 };
  const dx = inside.x - from.x;
  const dy = inside.y - from.y;
  const distance = Math.hypot(dx, dy);
  if (distance === 0) {
    return from;
  }
  const shift = Math.min(distance, (Math.min(viewport.width, viewport.height) * END_OFFSET) / zoom);
  const at = { x: from.x + (dx / distance) * shift, y: from.y + (dy / distance) * shift };
  const endY = viewport.height / 2 + (from.y - at.y) * zoom;
  const tools =
    viewport.width <= NARROW_WIDTH
      ? NARROW_TOOLS_HEIGHT
      : viewport.width <= MIDDLE_WIDTH
        ? MIDDLE_TOOLS_HEIGHT
        : TOOLS_HEIGHT;
  const lowest = Math.max(viewport.height - tools, viewport.height * END_HIGHEST);
  return { x: at.x, y: at.y + Math.max(0, endY - lowest) / zoom };
}

const STORAGE_KEY = "chizu.first-steps";
const FINISHED = "finished";

function isFinished(storage: Storage | null): boolean {
  try {
    return storage?.getItem(STORAGE_KEY) === FINISHED;
  } catch {
    return false;
  }
}
function markFinished(storage: Storage | null): void {
  try {
    storage?.setItem(STORAGE_KEY, FINISHED);
  } catch {
    // 覚えられないときは、次に新しく始めたときにもう一度出る
  }
}

// マスのバイトに入る区画の番号。chizu-wasm の Zone の値である
const HOMES: readonly number[] = [1, 5];
const JOBS: readonly number[] = [2, 3, 4];

/** 手元のチャンクのマスに、住む所と働く所の区画があるか。 */
export function zonedKinds(chunks: Iterable<{ owned: boolean; tiles: Uint8Array }>): {
  homes: boolean;
  jobs: boolean;
} {
  let homes = false;
  let jobs = false;
  for (const { owned, tiles } of chunks) {
    if (!owned) {
      continue;
    }
    for (const tile of tiles) {
      const zone = (tile >> TILE_ZONE_SHIFT) & 7;
      homes ||= HOMES.includes(zone);
      jobs ||= JOBS.includes(zone);
    }
  }
  return { homes, jobs };
}

export type FirstSteps = {
  /** 街を始めた。案内を出すのは、新しく始めた街だけである。 */
  begin(isNew: boolean): void;
  /** 道路網が届いた。 */
  roads(segments: Float64Array, nodes: Float64Array): void;
  facilities(facilities: Float64Array): void;
  /** 届いたチャンクで手元が変わった。 */
  chunks(all: Iterable<{ owned: boolean; tiles: Uint8Array }>): void;
  paused(paused: boolean): void;
  population(count: number): void;
  /** 始まりの印を付けるマス。印を出さないときは null。 */
  marker(): Tile | null;
  /** 手本で見せる手順。案内していないときは null。 */
  coachStep(): CoachStep | null;
  /** 高速道路の、街の側の端。 */
  highwayEnd(): Tile | null;
};

export function setupFirstSteps(card: HTMLElement, storage: Storage | null): FirstSteps {
  let active = false;
  let progress = NO_PROGRESS;
  let end: Tile | null = null;
  let shown = "";
  const progressList = document.createElement("ol");
  progressList.className = "step-icons";
  progressList.setAttribute("aria-hidden", "true");
  const icons = STEP_ICONS.map((names) => {
    const item = document.createElement("li");
    item.className = "step-icon";
    item.innerHTML = names
      .map((name) => `<svg class="icon"><use href="#i-${name}" /></svg>`)
      .join("");
    progressList.append(item);
    return item;
  });
  const title = document.createElement("strong");
  const detail = document.createElement("span");
  detail.className = "icon-label";
  const close = document.createElement("button");
  close.type = "button";
  close.id = "first-steps-close";
  close.textContent = "×";
  close.setAttribute("aria-label", "案内を閉じる");
  card.replaceChildren(progressList, title, detail, close);
  let doneTimer: ReturnType<typeof setTimeout> | undefined;

  const point = (target: string | null) => {
    for (const el of document.querySelectorAll("[data-next-step]")) {
      el.removeAttribute("data-next-step");
    }
    if (target !== null) {
      document.querySelector(target)?.setAttribute("data-next-step", "");
    }
  };
  // 最後の札まで進んだら、閉じるまでそのまま出す。街が育ってから施設や道路を作り直しても、前の手順へは戻らない
  const watching = () => active && card.dataset.step !== "done";
  const render = () => {
    const { index, step } = currentStep(progress);
    card.hidden = !active;
    const key = active ? step.title : "";
    if (key === shown) {
      return;
    }
    shown = key;
    point(active ? step.target : null);
    icons.forEach((item, i) => {
      item.dataset.state = i + 1 < index ? "done" : i + 1 === index ? "now" : "later";
    });
    title.textContent = step.title;
    detail.textContent = step.detail;
    card.title = step.detail;
    card.dataset.step = step.id;
    if (active && step.id === "done") {
      markFinished(storage);
      doneTimer = setTimeout(finish, DONE_MS);
    }
  };
  const finish = () => {
    active = false;
    markFinished(storage);
    render();
  };
  const update = (next: Partial<Progress>) => {
    progress = { ...progress, ...next };
    render();
  };
  close.addEventListener("click", finish);
  render();

  return {
    begin(isNew) {
      clearTimeout(doneTimer);
      progress = NO_PROGRESS;
      end = null;
      active = isNew && !isFinished(storage);
      delete card.dataset.step;
      shown = "";
      render();
    },
    roads(segments, nodes) {
      if (!watching()) {
        return;
      }
      end ??= highwayEnd(segments, nodes);
      update({ road: isHighwayJoined(segments, nodes, end) });
    },
    facilities(facilities) {
      if (!watching()) {
        return;
      }
      const kinds = new Set<number>();
      for (let i = 0; i + FACILITY_STRIDE <= facilities.length; i += FACILITY_STRIDE) {
        kinds.add(facilities[i + 4] ?? 0);
      }
      update({
        power: kinds.has(serviceCode("PowerPlant")),
        water: kinds.has(serviceCode("WaterPump")),
      });
    },
    chunks(all) {
      if (watching()) {
        update(zonedKinds(all));
      }
    },
    paused(paused) {
      if (watching() && progress.paused !== paused) {
        update({ paused });
      }
    },
    population(count) {
      if (watching()) {
        update({ population: count });
      }
    },
    marker: () => (active && !progress.road ? end : null),
    highwayEnd: () => end,
    coachStep() {
      if (!active) {
        return null;
      }
      const { step } = currentStep(progress);
      return {
        id: step.id,
        service: step.id !== "utilities" ? null : progress.power ? "WaterPump" : "PowerPlant",
        homes: progress.homes,
        button: step.target,
      };
    },
  };
}
