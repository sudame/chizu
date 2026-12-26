// 公園と名所の敷地の描き足し（docs/map-style.md の「公園」と「名所」）。芝の面は施設の敷地と同じ所（roads.ts）で塗り、
// ここでは園路、広場、池、木を足す。形は敷地の大きさだけで決まり、同じ種類の公園はどれも同じ形になる。

import type { Rect } from "./lots.ts";
import { type Color, hex } from "./palette.ts";
import type { Geometry } from "./roads.ts";

/** 小さな公園と大きな公園の ServiceKind の値。 */
export const SERVICE_SMALL_PARK = 6;
export const SERVICE_LARGE_PARK = 7;
/** 名所の ServiceKind の値。 */
export const SERVICE_BOTANICAL_GARDEN = 18;
export const SERVICE_OBSERVATION_TOWER = 19;
export const SERVICE_UNIVERSITY = 20;
export const SERVICE_EXHIBITION_HALL = 21;

/** 敷地に絵を描き足す施設か。 */
export const isParkKind = (kind: number): boolean =>
  kind === SERVICE_SMALL_PARK ||
  kind === SERVICE_LARGE_PARK ||
  kind === SERVICE_BOTANICAL_GARDEN ||
  kind === SERVICE_OBSERVATION_TOWER ||
  kind === SERVICE_UNIVERSITY ||
  kind === SERVICE_EXHIBITION_HALL;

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

const GLASS_COLOR: Color = hex("#e3f4f6");
const GLASS_EDGE_COLOR: Color = hex("#7fb9c2");
/** 植物園の花壇の色。左から順に繰り返す。 */
const FLOWER_COLORS: readonly Color[] = [hex("#f28bb0"), hex("#fdd663"), hex("#b39ddb")];

/** 植物園。真ん中に温室を置き、まわりを園路で囲み、長い辺に沿って花壇を並べる。 */
function addGarden(ground: Geometry, trees: Geometry, site: Rect): void {
  const { at, line } = alongSite(ground, site);
  const [cx, cy] = at(0, 0);
  const [ru, rv] = [3.6, 2.2];
  for (const s of [-1, 1]) {
    line(-ru - PATH_HALF, s * rv, ru + PATH_HALF, s * rv, PATH_HALF, PARK_PATH_COLOR);
    line(s * ru, -rv, s * ru, rv, PATH_HALF, PARK_PATH_COLOR);
    line(0, s * rv, 0, s * 3.95, PATH_HALF, PARK_PATH_COLOR);
    line(s * ru, 0, s * 4.95, 0, PATH_HALF, PARK_PATH_COLOR);
    for (let i = 0; i < 6; i++) {
      const u = (i - 2.5) * 1.25 + (i < 3 ? -0.2 : 0.2);
      const color = FLOWER_COLORS[(i + (s > 0 ? 1 : 0)) % FLOWER_COLORS.length] ?? GLASS_COLOR;
      line(u - 0.4, s * 2.95, u + 0.4, s * 2.95, 0.28, color);
    }
  }
  // 温室。真ん中の丸い屋根の両側に、低い棟を伸ばす
  line(-2.5, 0, 2.5, 0, 0.85, GLASS_EDGE_COLOR);
  line(-2.4, 0, 2.4, 0, 0.75, GLASS_COLOR);
  for (const u of [-2, -1.5, 1.5, 2]) line(u, -0.75, u, 0.75, 0.04, GLASS_EDGE_COLOR);
  ground.disc(cx, cy, 1.4, GLASS_EDGE_COLOR, 0);
  ground.disc(cx, cy, 1.28, GLASS_COLOR, 0);
  ground.disc(cx, cy, 0.45, GLASS_EDGE_COLOR, 0);
  ground.disc(cx, cy, 0.36, GLASS_COLOR, 0);
  for (const u of [-4.4, 4.4]) {
    for (const v of [-3.3, -2.1, -0.9, 0.9, 2.1, 3.3]) {
      const [x, y] = at(u, v);
      addTree(trees, x, y, Math.abs(v) === 2.1 ? 0.27 : 0.34);
    }
  }
}

const TOWER_SHADOW_COLOR: Color = hex("#5f6368", 0.28);
const TOWER_COLOR: Color = hex("#d9583b");
const TOWER_DECK_COLOR: Color = hex("#ffffff");

/** 展望タワー。丸い広場に、上から見た 4 本の脚と展望台を置き、右下へ長い影を落とす。 */
function addTower(ground: Geometry, trees: Geometry, { x0, y0, x1, y1 }: Rect): void {
  const [cx, cy] = [(x0 + x1) / 2, (y0 + y1) / 2];
  ground.disc(cx, cy, 1.8, PARK_PATH_COLOR, 0);
  ground.line(cx, cy, x1 - 0.15, y1 - 0.15, 0.2, TOWER_SHADOW_COLOR);
  for (const [dx, dy] of [
    [-1, -1],
    [1, -1],
    [-1, 1],
    [1, 1],
  ] as const) {
    ground.line(cx, cy, cx + dx * 0.95, cy + dy * 0.95, 0.13, TOWER_COLOR);
    addTree(trees, cx + dx * 1.62, cy + dy * 1.62, 0.22);
  }
  ground.disc(cx, cy, 0.68, TOWER_COLOR, 0);
  ground.disc(cx, cy, 0.52, TOWER_DECK_COLOR, 0);
  ground.disc(cx, cy, 0.2, TOWER_COLOR, 0);
}

/**
 * 敷地の長い辺に沿う位置 u と、短い辺に沿う位置 v（どちらも真ん中から測る）で、`ground` に線を引く。
 * 縦長の敷地でも横長の敷地でも、同じ形を向きだけ変えて描く。
 */
function alongSite(ground: Geometry, { x0, y0, x1, y1 }: Rect) {
  const [cx, cy] = [(x0 + x1) / 2, (y0 + y1) / 2];
  const wide = x1 - x0 >= y1 - y0;
  const at = (u: number, v: number): readonly [number, number] =>
    wide ? [cx + u, cy + v] : [cx + v, cy + u];
  const line = (u0: number, v0: number, u1: number, v1: number, half: number, color: Color) => {
    const [a, b] = [at(u0, v0), at(u1, v1)];
    ground.line(a[0], a[1], b[0], b[1], half, color);
  };
  return { at, line };
}

const BRICK_COLOR: Color = hex("#c98b6b");
const BRICK_EDGE_COLOR: Color = hex("#9c6146");
const CAMPUS_ROOF_COLOR: Color = hex("#f6f1e6");

/** 大学。芝の中庭をれんがの校舎でコの字に囲み、真ん中の棟に時計塔を置く。中庭には斜めの小道を通す。 */
function addCampus(ground: Geometry, trees: Geometry, site: Rect): void {
  const { at, line } = alongSite(ground, site);
  line(-3.4, 2.9, 0, -1.4, PATH_HALF, PARK_PATH_COLOR);
  line(3.4, 2.9, 0, -1.4, PATH_HALF, PARK_PATH_COLOR);
  line(0, -1.4, 0, 3.9, PATH_HALF, PARK_PATH_COLOR);
  line(-3.2, 1.2, 3.2, 1.2, PATH_HALF, PARK_PATH_COLOR);
  // 校舎。縁の色を少し大きく敷いてから、屋根と棟の線を重ねる
  for (const [half, color] of [
    [0.75, BRICK_EDGE_COLOR],
    [0.65, BRICK_COLOR],
  ] as const) {
    line(-4 - half, -2.5, 4 + half, -2.5, half, color);
    for (const s of [-1, 1]) line(s * 4, -2.5, s * 4, 1.6 + half, half, color);
  }
  line(-4, -2.5, 4, -2.5, 0.05, BRICK_EDGE_COLOR);
  for (const s of [-1, 1]) line(s * 4, -2.5, s * 4, 1.6, 0.05, BRICK_EDGE_COLOR);
  const [tx, ty] = at(0, -2.5);
  ground.disc(tx, ty, 0.95, BRICK_EDGE_COLOR, 0);
  ground.disc(tx, ty, 0.82, CAMPUS_ROOF_COLOR, 0);
  ground.disc(tx, ty, 0.3, BRICK_COLOR, 0);
  for (const s of [-1, 1]) {
    for (const [u, v, r] of [
      [1.6, -0.9, 0.3],
      [2.7, -0.3, 0.25],
      [1.1, 2.2, 0.28],
      [2.2, 3.3, 0.33],
      [4.3, 3.2, 0.33],
      [3.4, 3.5, 0.22],
    ] as const) {
      const [x, y] = at(s * u, v);
      addTree(trees, x, y, r);
    }
  }
}

const HALL_EDGE_COLOR: Color = hex("#8fa1b3");
const HALL_ROOF_COLORS: readonly Color[] = [hex("#dfe7ee"), hex("#cdd8e2")];
/** 見本市会場の広場に並ぶ、催しの天幕の色。 */
const TENT_COLORS: readonly Color[] = [hex("#e57373"), hex("#fdd663"), hex("#64b5f6")];

/** 見本市会場。丸い屋根を横に連ねた大きな建物と、天幕の並ぶ広場を置く。 */
function addHall(ground: Geometry, trees: Geometry, site: Rect): void {
  const { at, line } = alongSite(ground, site);
  line(-5.1, -1.15, 5.1, -1.15, 2.2, HALL_EDGE_COLOR);
  for (let i = 0; i < 5; i++) {
    const u = (i - 2) * 2;
    line(u, -3.25, u, 0.95, 0.94, HALL_ROOF_COLORS[i % 2] ?? HALL_EDGE_COLOR);
    line(u, -3.25, u, 0.95, 0.05, HALL_EDGE_COLOR);
  }
  line(-5.4, 2.5, 5.4, 2.5, 0.95, PARK_PATH_COLOR);
  for (let i = 0; i < 6; i++) {
    const [x, y] = at((i - 2.5) * 1.5, 2.35);
    ground.disc(x, y, 0.42, TENT_COLORS[i % TENT_COLORS.length] ?? HALL_EDGE_COLOR, 0);
    ground.disc(x, y, 0.12, CAMPUS_ROOF_COLOR, 0);
  }
  for (const u of [-5.4, -3.3, -1.1, 1.1, 3.3, 5.4]) {
    const [x, y] = at(u, 3.6);
    addTree(trees, x, y, 0.24);
  }
}

function addTree(trees: Geometry, x: number, y: number, r: number): void {
  trees.disc(x + 0.05, y + 0.05, r, PARK_TREE_SHADOW, 0);
  trees.disc(x, y, r, PARK_TREE_COLOR, 0);
}

/**
 * 公園か名所 1 つを描き足す。`ground` には園路と池を、`trees` には寄りの段から現れる木を入れる。
 */
export function addPark(ground: Geometry, trees: Geometry, site: Rect, kind: number): void {
  if (kind === SERVICE_BOTANICAL_GARDEN) {
    addGarden(ground, trees, site);
    return;
  }
  if (kind === SERVICE_OBSERVATION_TOWER) {
    addTower(ground, trees, site);
    return;
  }
  if (kind === SERVICE_UNIVERSITY) {
    addCampus(ground, trees, site);
    return;
  }
  if (kind === SERVICE_EXHIBITION_HALL) {
    addHall(ground, trees, site);
    return;
  }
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
    addTree(trees, x0 + x, y0 + y, r);
  }
}
