// 押せる場所が決まっている道具（信号、路線）の、押せる場所の候補と、押した位置に近い候補の選び方。
// 候補には地図で印を付け、引いて見ても狙えるよう、印のそばを押せば選ぶ。

import { NODE_STRIDE, SEGMENT_STRIDE, SIGNAL_STRIDE } from "../protocol/messages.ts";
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

/** 信号の道具が相手にする交差点。lit は、いま信号があるか。 */
export type Junction = TileBox & { lit: boolean };

/**
 * 信号のある交差点と、信号を置ける交差点（3 本以上の道路が集まる）。
 * nodes は chizu-wasm の road_nodes、lights は signal_lights の並びである。
 */
export function signalJunctions(nodes: ArrayLike<number>, lights: ArrayLike<number>): Junction[] {
  const lit = new Set<string>();
  for (let i = 0; i + SIGNAL_STRIDE <= lights.length; i += SIGNAL_STRIDE) {
    lit.add(`${lights[i]},${lights[i + 1]}`);
  }
  const junctions: Junction[] = [];
  for (let i = 0; i + NODE_STRIDE <= nodes.length; i += NODE_STRIDE) {
    const at = { x: nodes[i] ?? 0, y: nodes[i + 1] ?? 0 };
    const isLit = lit.has(`${at.x},${at.y}`);
    if (isLit || (nodes[i + 2] ?? 0) >= 3) {
      junctions.push({ min: at, max: at, lit: isLit });
    }
  }
  return junctions;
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

// chizu-wasm の segment_kind_code の高速道路。種類を変えられない
const HIGHWAY = 4;

/** 選んだ区間の両端と種類の番号と、その上で押した点にいちばん近いマス。 */
export type PickedSegment = { from: Tile; to: Tile; near: Tile; kind: number };

/**
 * 点（マスの座標）にいちばん近い道路の区間。reach マスより離れたものは選ばず、なければ null。
 * 高速道路がいちばん近いときも null にし、そばの道路を代わりに選ばない。segments は chizu-wasm の road_segments の並びである。
 */
export function segmentAt(
  segments: ArrayLike<number>,
  at: Point,
  reach: number,
): PickedSegment | null {
  let best: PickedSegment | null = null;
  // 道路はマスの中心を通るので、マスの半分までは道路の上に数える
  let bestGap = reach + 0.5;
  for (let i = 0; i + SEGMENT_STRIDE <= segments.length; i += SEGMENT_STRIDE) {
    const from = { x: segments[i] ?? 0, y: segments[i + 1] ?? 0 };
    const to = { x: segments[i + 2] ?? 0, y: segments[i + 3] ?? 0 };
    const [dx, dy] = [to.x - from.x, to.y - from.y];
    const [px, py] = [at.x - 0.5 - from.x, at.y - 0.5 - from.y];
    const t = Math.min(1, Math.max(0, (px * dx + py * dy) / Math.max(1, dx * dx + dy * dy)));
    const gap = Math.hypot(px - t * dx, py - t * dy);
    if (gap < bestGap) {
      // マスの数で丸める。x と y を別々に丸めると、斜めの道路で外のマスになることがある
      const steps = Math.max(1, Math.abs(dx), Math.abs(dy));
      const k = Math.round(t * steps);
      const near = { x: from.x + (dx / steps) * k, y: from.y + (dy / steps) * k };
      const kind = segments[i + 4] ?? HIGHWAY;
      best = kind === HIGHWAY ? null : { from, to, near, kind };
      bestGap = gap;
    }
  }
  return best;
}
