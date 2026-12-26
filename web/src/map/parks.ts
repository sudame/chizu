// 公園の敷地の描き足し（docs/map-style.md の「公園」）。芝の面は施設の敷地と同じ所（roads.ts）で塗り、
// ここでは園路、広場、池、木を足す。形は敷地の大きさだけで決まり、同じ種類の公園はどれも同じ形になる。

import type { Rect } from "./lots.ts";
import { type Color, hex } from "./palette.ts";
import type { Geometry } from "./roads.ts";

/** 小さな公園と大きな公園の ServiceKind の値。 */
export const SERVICE_SMALL_PARK = 6;
export const SERVICE_LARGE_PARK = 7;

export const isParkKind = (kind: number): boolean =>
  kind === SERVICE_SMALL_PARK || kind === SERVICE_LARGE_PARK;

export const PARK_PATH_COLOR: Color = hex("#f3eee0");
export const PARK_POND_COLOR: Color = hex("#a8d8ea");
export const PARK_TREE_COLOR: Color = hex("#8fc98b");
const PARK_TREE_SHADOW: Color = hex("#5e9a5c", 0.35);

/** 園路の半分の幅（マス）。 */
const PATH_HALF = 0.14;
/** 大きな公園の、敷地の端から園路の真ん中まで（マス）。 */
const RING_INSET = 1.15;

/** 木 1 本の、敷地の左上からの位置と半径（マス）。 */
type Tree = readonly [x: number, y: number, r: number];

const SMALL_TREES: readonly Tree[] = [
  [0.42, 0.42, 0.24],
  [1.58, 0.4, 0.2],
  [0.4, 1.58, 0.2],
  [1.56, 1.56, 0.26],
];

/** 大きな公園の木。敷地の 4 辺に沿って並べ、園路の内側にも数本置く。 */
const LARGE_TREES: readonly Tree[] = [
  ...[0.55, 1.45, 2.3, 3.7, 4.55, 5.45].flatMap((p, i): Tree[] => {
    const r = i % 2 === 0 ? 0.32 : 0.25;
    return [
      [p, 0.55, r],
      [p, 5.45, r],
    ];
  }),
  ...[1.4, 2.25, 3.75, 4.6].flatMap((p, i): Tree[] => {
    const r = i % 2 === 0 ? 0.25 : 0.32;
    return [
      [0.55, p, r],
      [5.45, p, r],
    ];
  }),
  [1.85, 1.85, 0.3],
  [1.8, 4.1, 0.26],
  [4.2, 1.8, 0.28],
];

/**
 * 公園 1 つを描き足す。`ground` には園路と池を、`trees` には寄りの段から現れる木を入れる。
 */
export function addPark(ground: Geometry, trees: Geometry, site: Rect, kind: number): void {
  const { x0, y0, x1, y1 } = site;
  const [cx, cy] = [(x0 + x1) / 2, (y0 + y1) / 2];
  const path = (ax: number, ay: number, bx: number, by: number) =>
    ground.line(ax, ay, bx, by, PATH_HALF, PARK_PATH_COLOR);
  const large = kind === SERVICE_LARGE_PARK;
  if (large) {
    const [l, t, r, b] = [x0 + RING_INSET, y0 + RING_INSET, x1 - RING_INSET, y1 - RING_INSET];
    // 四隅が欠けないよう、横の辺を園路の半分の幅だけ外へ伸ばす
    path(l - PATH_HALF, t, r + PATH_HALF, t);
    path(l - PATH_HALF, b, r + PATH_HALF, b);
    path(l, t, l, b);
    path(r, t, r, b);
    // 4 辺の真ん中の入口
    path(cx, y0 + 0.05, cx, t);
    path(cx, b, cx, y1 - 0.05);
    path(x0 + 0.05, cy, l, cy);
    path(r, cy, x1 - 0.05, cy);
    ground.disc(cx + 0.35, cy + 0.4, 0.95, PARK_POND_COLOR, 0);
    ground.disc(cx - 0.35, cy + 0.05, 0.6, PARK_POND_COLOR, 0);
  } else {
    path(cx, y0 + 0.05, cx, y1 - 0.05);
    path(x0 + 0.05, cy, x1 - 0.05, cy);
    ground.disc(cx, cy, 0.34, PARK_PATH_COLOR, 0);
  }
  for (const [x, y, r] of large ? LARGE_TREES : SMALL_TREES) {
    trees.disc(x0 + x + 0.05, y0 + y + 0.05, r, PARK_TREE_SHADOW, 0);
    trees.disc(x0 + x, y0 + y, r, PARK_TREE_COLOR, 0);
  }
}
