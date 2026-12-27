// 線路を引く前の、高さの見せ方。高架になる所は両脇に白い線を付け、坂になる所は上る向きの山形を並べる。
// 坂を置く長さが足りないときは、要る長さまでの枠を先に伸ばして見せ、どこまで引けばよいかを示す。

import type { Color } from "./palette.ts";
import { type Geometry, isDiagonal, type Tile } from "./roads.ts";

const MARK_COLOR: Color = [1, 1, 1, 0.95];
/** 白い線を、線路の中心線から離す幅（マス）と、線の半分の幅（マス）と下限（ピクセル）。 */
const EDGE_OFFSET = 0.3;
const LINE_HALF = 0.05;
const LINE_MIN_PX = 0.75;
/** 山形の、進む向きと横の張り出し（マス）と、線の太さの下限（ピクセル）。 */
const CHEVRON = { along: 0.2, across: 0.24, half: 0.06, minPx: 0.9 } as const;

/** 坂の長さの組（始点の側、終点の側）。坂にならない端は 0 である。 */
export type Ramps = readonly [number, number];

/** 坂が置けるだけの長さがあるか。 */
export function rampsFit(from: Tile, to: Tile, ramps: Ramps): boolean {
  const steps = Math.max(Math.abs(to.x - from.x), Math.abs(to.y - from.y));
  return ramps[0] + ramps[1] <= steps;
}

/** 坂を置くのに要る長さまで、線を延ばした終点。足りていれば `to` のままである。 */
export function rampReach(from: Tile, to: Tile, ramps: Ramps): Tile {
  if (rampsFit(from, to, ramps)) {
    return to;
  }
  const need = ramps[0] + ramps[1];
  return {
    x: from.x + Math.sign(to.x - from.x) * need,
    y: from.y + Math.sign(to.y - from.y) * need,
  };
}

/** 線 from → to の高さの印を、色 `color` で描く。`high` は高架で引くか。 */
export function railHeightMarks(
  g: Geometry,
  from: Tile,
  to: Tile,
  ramps: Ramps,
  high: boolean,
  color: Color = MARK_COLOR,
): void {
  const steps = Math.max(Math.abs(to.x - from.x), Math.abs(to.y - from.y));
  if (steps === 0 || !rampsFit(from, to, ramps)) {
    return;
  }
  const step = { x: Math.sign(to.x - from.x), y: Math.sign(to.y - from.y) };
  const size = isDiagonal(from, to) ? Math.SQRT2 : 1;
  const [ux, uy] = [step.x / size, step.y / size];
  /** 始点から `k` 歩の所から、進む向きに `along`、右に `across` だけ離れた点。 */
  const at = (k: number, along: number, across: number): [number, number] => [
    from.x + 0.5 + step.x * k + ux * along - uy * across,
    from.y + 0.5 + step.y * k + uy * along + ux * across,
  ];
  const line = (p: [number, number], q: [number, number], half: number, min: number) =>
    g.line(p[0], p[1], q[0], q[1], half, color, min);
  const [first, last] = [ramps[0], steps - ramps[1]];
  if (high && first < last) {
    for (const side of [-EDGE_OFFSET, EDGE_OFFSET]) {
      line(at(first, 0, side), at(last, 0, side), LINE_HALF, LINE_MIN_PX);
    }
  }
  /** 坂の途中のマスに、上る向き（進む向きなら 1）の山形を置く。 */
  const climb = (k0: number, k1: number, up: number) => {
    for (let k = k0 + 0.5; k < k1; k += 1) {
      const tip = at(k, CHEVRON.along * up, 0);
      for (const side of [-1, 1]) {
        const tail = at(k, -CHEVRON.along * up, CHEVRON.across * side);
        line(tail, tip, CHEVRON.half, CHEVRON.minPx);
      }
    }
  };
  climb(0, first, high ? 1 : -1);
  climb(last, steps, high ? -1 : 1);
}
