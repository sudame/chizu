// 2 本の指で地図をつまむ操作。指の真ん中の動きで地図を動かし、指の間の広がりで拡大率を変える。

import type { Point } from "./camera.ts";

export type PinchStep = {
  /** 指の真ん中。ここを動かさずに拡大する。 */
  center: Point;
  dx: number;
  dy: number;
  factor: number;
};

/** 指が重なるほど近いときに、わずかな揺れで拡大率が飛ばないようにする下限（CSS ピクセル）。 */
const MIN_SPREAD = 24;

/** 触れている指の位置を覚え、2 本そろっているあいだ、動きを 1 歩ずつ出す。 */
export class Fingers {
  readonly #at = new Map<number, Point>();

  get count(): number {
    return this.#at.size;
  }

  down(id: number, at: Point): void {
    this.#at.set(id, at);
  }

  up(id: number): void {
    this.#at.delete(id);
  }

  /** 残っている 1 本の指。1 本でなければ null。 */
  only(): { id: number; at: Point } | null {
    const [first] = this.#at;
    return this.#at.size === 1 && first !== undefined ? { id: first[0], at: first[1] } : null;
  }

  /** 指を動かす。先に触れた 2 本のどちらかが動いたときだけ、つまむ動きを返す。 */
  move(id: number, to: Point): PinchStep | null {
    if (!this.#at.has(id)) {
      return null;
    }
    const before = this.#pair();
    this.#at.set(id, to);
    const after = this.#pair();
    if (before === null || after === null) {
      return null;
    }
    return {
      center: after.center,
      dx: after.center.x - before.center.x,
      dy: after.center.y - before.center.y,
      factor: after.spread / before.spread,
    };
  }

  #pair(): { center: Point; spread: number } | null {
    const [a, b] = this.#at.values();
    if (a === undefined || b === undefined) {
      return null;
    }
    return {
      center: { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 },
      spread: Math.max(MIN_SPREAD, Math.hypot(a.x - b.x, a.y - b.y)),
    };
  }
}
