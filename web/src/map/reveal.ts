// 押したものが、押して開いた欄の下に隠れたとき、地図をずらして見える所へ出す量の計算。

import type { Point } from "./camera.ts";

type Box = { left: number; top: number; right: number; bottom: number };

/** 欄の縁からこれより内か近くにあれば、隠れているとみなす（px）。 */
const MARGIN = 16;
/** 欄の右にこれだけ空いていれば、右へずらす。狭ければ欄の下へずらす（px）。 */
const BESIDE = 240;
/** 右へずらすとき、欄の縁から離す量（px）。 */
const BESIDE_GAP = 80;

/**
 * 地図をずらす量（px）。隠れていなければ null にする。
 * `free` は、地図のうち、右と下の部品に隠れない範囲の端、`corner` は左下の部品（縮尺など）である。
 */
export function revealShift(
  at: Point,
  panel: Box,
  free: { right: number; bottom: number },
  corner: Box | null = null,
): { dx: number; dy: number } | null {
  if (
    at.x < panel.left - MARGIN ||
    at.x > panel.right + MARGIN ||
    at.y < panel.top - MARGIN ||
    at.y > panel.bottom + MARGIN
  ) {
    return null;
  }
  if (free.right - panel.right >= BESIDE) {
    return { dx: panel.right + BESIDE_GAP - at.x, dy: 0 };
  }
  // 欄が下の部品の近くまで伸びていても、部品の下には入れない
  const y = Math.min((panel.bottom + free.bottom) / 2, free.bottom - MARGIN);
  if (y <= at.y) {
    return null;
  }
  const covered = corner !== null && y > corner.top - MARGIN && at.x < corner.right + MARGIN;
  return { dx: covered ? corner.right + MARGIN * 2 - at.x : 0, dy: y - at.y };
}

/**
 * 点 `at` を、部品に隠れていない範囲 `free` の真ん中へ出すためにずらす量（px）。もう範囲の中にあれば null にする。
 */
export function centerShift(at: Point, free: Box): { dx: number; dy: number } | null {
  if (
    at.x >= free.left + MARGIN &&
    at.x <= free.right - MARGIN &&
    at.y >= free.top + MARGIN &&
    at.y <= free.bottom - MARGIN
  ) {
    return null;
  }
  return { dx: (free.left + free.right) / 2 - at.x, dy: (free.top + free.bottom) / 2 - at.y };
}

/** 地図を滑らせる時間（ミリ秒）。 */
const GLIDE_MS = 260;

/** 決めた量だけ地図を滑らせる。毎フレーム、前からの差ぶんを返すので、ほかの動きと重なってもよい。 */
export class Glide {
  private from = 0;
  private shift: { dx: number; dy: number } | null = null;
  private done = 0;

  start(shift: { dx: number; dy: number }, now: number): void {
    this.shift = shift;
    this.from = now;
    this.done = 0;
  }

  stop(): void {
    this.shift = null;
  }

  /** このフレームでずらす量。動いていなければ null。 */
  step(now: number, still = false): { dx: number; dy: number } | null {
    if (this.shift === null) {
      return null;
    }
    const t = still ? 1 : Math.min(1, Math.max(0, (now - this.from) / GLIDE_MS));
    const eased = 1 - (1 - t) ** 3;
    const part = eased - this.done;
    this.done = eased;
    const { dx, dy } = this.shift;
    if (t === 1) {
      this.shift = null;
    }
    return { dx: dx * part, dy: dy * part };
  }
}
