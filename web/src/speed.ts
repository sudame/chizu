/**
 * 速さの段は、等速の何倍かで持つ。1 倍は 1 秒に TICKS_PER_SECOND tick で、1 日（7,200 tick）を 24 分で回す。
 * 帯に出す段と、詳細の欄に出す段を合わせて、1 日 24 分（1 倍）から 5 秒（288 倍）までを分ける。
 */

import { TICKS_PER_SECOND } from "./map/mover-interpolation.ts";

/** 帯に出す速さ。眺める（1 日 24 分）、ふつうに遊ぶ（4 分）、早送り（30 秒）。 */
export const BAR_SPEEDS = [1, 6, 48] as const;
/** 詳細の欄に出す速さ。最高速（1 日 5 秒）。chizu-core の SimSpeed::MAX と同じ。 */
export const EXTRA_SPEEDS = [288] as const;

/**
 * どの段にも当たらない速さ（前の帯の 4 倍や 16 倍で保存した記録など）を、1 秒あたりの tick 数の比が
 * いちばん近い段にそろえる。段にあればそのまま返す。
 */
export function nearestSpeed(speed: number): number {
  let best: number = BAR_SPEEDS[0];
  for (const step of [...BAR_SPEEDS, ...EXTRA_SPEEDS]) {
    if (Math.abs(Math.log(speed / step)) < Math.abs(Math.log(speed / best))) {
      best = step;
    }
  }
  return best;
}

/** 1 秒に進める tick 数がこれを超える速さでは、移動を 1 人ずつ動かさない。chizu-core の SimSpeed と同じ。 */
export const FINE_MAX_TICKS_PER_SECOND = 120;

/** 移動を 1 人ずつ動かさない速さ（いまの段では 48 倍と最高速）か。chizu-core の SimSpeed::detail が細かい計算でないときと同じ。 */
export function isCoarseSpeed(speed: number): boolean {
  return tickRate(TICKS_PER_SECOND, speed) > FINE_MAX_TICKS_PER_SECOND;
}

export function describeSpeed(speed: number): string {
  return `速度 ${speed} 倍`;
}

/** 1 秒に進める tick 数。 */
export function tickRate(perSecond: number, speed: number): number {
  return perSecond * speed;
}

/**
 * 1 フレームぶんの tick 数を決める。budget は端数の持ち越しで、1 に満たないフレームは 0 tick になる。
 * 60 フレーム毎秒で、1 倍は 12 フレームに 1 tick 進む。
 */
export function stepBudget(
  budget: number,
  elapsedMs: number,
  rate: number,
  paused: boolean,
  maxBacklogSeconds: number,
): { ticks: number; budget: number } {
  const next = paused ? 0 : Math.min(budget + (elapsedMs / 1000) * rate, rate * maxBacklogSeconds);
  const ticks = Math.floor(next);
  return { ticks, budget: next - ticks };
}

/** 時間を確かめずに続けて進める tick 数。大きな街では 1 tick に数十ミリ秒かかることがあるので、小さくする。 */
const TICKS_PER_CHECK = 2;

/**
 * `ticks` を小分けに進め、`limitMs` を過ぎたら残りを次に回す。進めた tick 数を返す。
 * 時計を見るのは小分けのあとなので、少なくとも 1 回は進み、最後の小分けのぶんは `limitMs` を超える。
 */
export function advanceWithin(
  ticks: number,
  limitMs: number,
  now: () => number,
  advance: (ticks: number) => void,
): number {
  const start = now();
  let done = 0;
  while (done < ticks) {
    const chunk = Math.min(TICKS_PER_CHECK, ticks - done);
    advance(chunk);
    done += chunk;
    if (now() - start >= limitMs) {
      break;
    }
  }
  return done;
}
