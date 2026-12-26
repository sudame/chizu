// 押せる場所が決まっている道具（信号、路線）の、押せる場所の候補と、押した位置に近い候補の選び方。
// 候補には地図で印を付け、引いて見ても狙えるよう、印のそばを押せば選ぶ。

import { NODE_STRIDE, SIGNAL_STRIDE } from "../protocol/messages.ts";
import type { Point } from "./camera.ts";
import type { TileBox } from "./pressable.ts";
import type { Tile } from "./roads.ts";

/** 候補から離れていても選ぶ、画面での距離（ピクセル）。指はマウスより広くとる。 */
const REACH_PX = 12;
const TOUCH_REACH_PX = 24;

/** 候補から離れていても選ぶ距離（マス）。 */
export function targetReach(zoom: number, touch: boolean): number {
  return (touch ? TOUCH_REACH_PX : REACH_PX) / zoom;
}

/**
 * 信号を置ける交差点（on が true。3 本以上の道路が集まり、まだ信号がない）か、外せる交差点。
 * nodes は chizu-wasm の road_nodes、lights は signal_lights の並びである。
 */
export function signalTargets(
  nodes: ArrayLike<number>,
  lights: ArrayLike<number>,
  on: boolean,
): Tile[] {
  const lit = new Map<string, Tile>();
  for (let i = 0; i + SIGNAL_STRIDE <= lights.length; i += SIGNAL_STRIDE) {
    const t = { x: lights[i] ?? 0, y: lights[i + 1] ?? 0 };
    lit.set(`${t.x},${t.y}`, t);
  }
  if (!on) {
    return [...lit.values()];
  }
  const free: Tile[] = [];
  for (let i = 0; i + NODE_STRIDE <= nodes.length; i += NODE_STRIDE) {
    const t = { x: nodes[i] ?? 0, y: nodes[i + 1] ?? 0 };
    if ((nodes[i + 2] ?? 0) >= 3 && !lit.has(`${t.x},${t.y}`)) {
      free.push(t);
    }
  }
  return free;
}

/** 点（マスの座標）にいちばん近い範囲。reach マスより離れたものは選ばず、なければ null。 */
export function nearestTarget<T extends TileBox>(
  targets: readonly T[],
  at: Point,
  reach: number,
): T | null {
  let best: T | null = null;
  let bestGap = Number.POSITIVE_INFINITY;
  let bestCenter = Number.POSITIVE_INFINITY;
  for (const t of targets) {
    const gap = Math.hypot(
      Math.max(t.min.x - at.x, 0, at.x - t.max.x - 1),
      Math.max(t.min.y - at.y, 0, at.y - t.max.y - 1),
    );
    const center = Math.hypot(
      (t.min.x + t.max.x + 1) / 2 - at.x,
      (t.min.y + t.max.y + 1) / 2 - at.y,
    );
    if (gap <= reach && (gap < bestGap || (gap === bestGap && center < bestCenter))) {
      best = t;
      bestGap = gap;
      bestCenter = center;
    }
  }
  return best;
}
