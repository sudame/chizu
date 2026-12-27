// 細部の段（docs/map-style.md の「細部の段で描き足すもの」）。倍率 32 から上で、寄りの描き方の上に
// 家の屋根の形、屋上の設備、工場の屋根の筋、街路樹と低木、停止線、3 つ並びの信号を描き足す。
// 頂点は、細部の段に入っているときだけ、見えている範囲（と少しの余白）のぶんだけ作る。
// 寄りの段の途中からも、大きい道路の街路樹と、低い段階の住宅の棟の線だけを、同じ位置に描く。
// どれも中核から届いた形と建物のマスの座標だけから決め、乱数を使わないので、同じ街を同じ場面で開けば同じ絵になる。

import { BUILDING_STRIDE, SEGMENT_STRIDE, SIGNAL_STRIDE } from "../protocol/messages.ts";
import { carriagewayHalfWidth, HIGHWAY_CODE, hasSidewalks, SIDEWALK_WIDTH } from "./lanes.ts";
import {
  bodyShape,
  homeCount,
  type Lot,
  largestPiece,
  lotKey,
  parseLots,
  siteOf,
  tileHash,
} from "./lots.ts";
import { type Color, hex } from "./palette.ts";
import {
  ARROW_LIGHT,
  asphaltHalfWidth,
  BUILDING_EDGE,
  BUILDING_INSET,
  buildingEdgeColor,
  DIAGONAL_ASPHALT_HALF,
  Geometry,
  headingBit,
  isDiagonal,
  isThrough,
  ROAD_VISUAL_HALF,
  type RoadNet,
  roadNet,
  SIGNAL_BASE_COLOR,
  SIGNAL_COLOR,
  signalLampCenter,
  type Tile,
  tilesOnLine,
  ZEBRA_COLOR,
  ZEBRA_LENGTH,
} from "./roads.ts";
import { RIDGE_BAND, showsFine, showsNear } from "./stages.ts";
import { shiftedCenter, type TurnLanes, turnLaneAt } from "./turn-lanes.ts";
import { isResidentialZone, ZONE_COMMERCIAL, ZONE_INDUSTRIAL, ZONE_OFFICE } from "./zones.ts";

/** ワールド座標（マス）の長方形。min は含み、max は含まない。 */
export type TileRect = { minX: number; minY: number; maxX: number; maxY: number };

const contains = (outer: TileRect, inner: TileRect) =>
  inner.minX >= outer.minX &&
  inner.minY >= outer.minY &&
  inner.maxX <= outer.maxX &&
  inner.maxY <= outer.maxY;

/** 長方形 (x0, y0)〜(x1, y1) が rect に少しでもかかるか。 */
const overlaps = (r: TileRect, x0: number, y0: number, x1: number, y1: number) =>
  x1 >= r.minX && x0 <= r.maxX && y1 >= r.minY && y0 <= r.maxY;

/** 住宅の屋根の棟と隅棟の、半分の太さ（画面のピクセル）。線の太さは 1.5px である。 */
export const ROOF_RIDGE_HALF_PX = 0.75;
/** 工業の屋根の筋の、半分の太さ（画面のピクセル）と間隔（マス）。 */
export const ROOF_STRIPE_HALF_PX = 0.5;
export const ROOF_STRIPE_SPACING = 0.25;
/** 商業とオフィスの屋上の設備の、半分の大きさ（マス）。0.25 マス角である。 */
export const EQUIPMENT_HALF = 0.125;

/** 屋上の設備の中心（マス）。数は 1〜2 個で、建物の長い辺を等分した区切りごとに 1 個ずつ置く。 */
export function equipmentCenters(
  x0: number,
  y0: number,
  x1: number,
  y1: number,
  hash: number,
): { x: number; y: number }[] {
  const count = 1 + (hash & 1);
  const wide = x1 - x0 >= y1 - y0;
  const [long0, long1] = wide ? [x0, x1] : [y0, y1];
  const [short0, short1] = wide ? [y0, y1] : [x0, x1];
  const margin = EQUIPMENT_HALF + 0.08;
  const out: { x: number; y: number }[] = [];
  for (let k = 0; k < count; k++) {
    const part = (long1 - long0) / count;
    const lo = long0 + part * k + margin;
    const hi = long0 + part * (k + 1) - margin;
    // 区切りの中と短い辺の向きの位置を、ハッシュのビットから 0〜1 の割合で選ぶ
    const u = ((hash >>> (1 + k * 8)) & 0xf) / 15;
    const v = ((hash >>> (5 + k * 8)) & 0xf) / 15;
    const along = hi > lo ? lo + (hi - lo) * u : (lo + hi) / 2;
    const s0 = short0 + margin;
    const s1 = short1 - margin;
    const across = s1 > s0 ? s0 + (s1 - s0) * v : (short0 + short1) / 2;
    out.push(wide ? { x: along, y: across } : { x: across, y: along });
  }
  return out;
}

/**
 * 屋根を置く本体の長方形。駐車場に切り欠いた所があれば、それを除いたいちばん広い長方形である。
 * 私道の敷地や、`homes` が 2 以上の低密度の家なら、いちばん広い家になる（roofGeometry は家ごとに屋根を描く）。
 */
export function roofBody(
  tx0: number,
  ty0: number,
  tx1: number,
  ty1: number,
  lot: Lot | undefined,
  homes = 1,
): TileRect | undefined {
  const piece = largestPiece(
    bodyShape(siteOf(tx0, ty0, tx1, ty1), BUILDING_INSET, BUILDING_EDGE, lot, homes).inner,
  );
  return piece === undefined
    ? undefined
    : { minX: piece.x0, minY: piece.y0, maxX: piece.x1, maxY: piece.y1 };
}

type Roof = { x0: number; y0: number; x1: number; y1: number; zone: number; level: number };

/**
 * `rect` にかかる建物の、屋根を置く長方形を順に渡す。私道の敷地と、通りに面した低密度の家は、家ごとに 1 つである。
 * `tx`、`ty` は建物の左上のマスである。
 */
function eachRoof(
  buildings: Float64Array,
  rect: TileRect,
  lots: ReadonlyMap<string, Lot>,
  visit: (roof: Roof, tx: number, ty: number) => void,
): void {
  for (let i = 0; i + BUILDING_STRIDE <= buildings.length; i += BUILDING_STRIDE) {
    // 見えない建物も含めて全部を回るので、配列を切り出さずに読む
    const tx0 = buildings[i] ?? 0;
    const ty0 = buildings[i + 1] ?? 0;
    const tx1 = buildings[i + 2] ?? 0;
    const ty1 = buildings[i + 3] ?? 0;
    if (!overlaps(rect, tx0, ty0, tx1 + 1, ty1 + 1)) {
      continue;
    }
    const zone = buildings[i + 4] ?? 0;
    const level = buildings[i + 5] ?? 1;
    const site = siteOf(tx0, ty0, tx1, ty1);
    const lot = lots.get(lotKey(tx0, ty0));
    const homes = homeCount(zone, level, site, lot);
    // 本体（縁の内側）の長方形。駐車場に切り欠いた所があれば、それを除いたいちばん広い長方形に置く
    for (const part of bodyShape(site, BUILDING_INSET, BUILDING_EDGE, lot, homes).parts) {
      const h = largestPiece(part);
      if (h !== undefined && overlaps(rect, h.x0, h.y0, h.x1, h.y1)) {
        visit({ ...h, zone, level }, tx0, ty0);
      }
    }
  }
}

/**
 * 建物の屋根の形。住宅は屋根の棟と隅棟（寄棟の屋根）、商業とオフィスは屋上の設備、工業は屋根の筋にする。
 * `rect` にかかる建物だけを描く。
 */
export function roofGeometry(
  buildings: Float64Array,
  rect: TileRect,
  lots: ReadonlyMap<string, Lot> = new Map(),
): Geometry {
  const geometry = new Geometry({ x: Math.floor(rect.minX), y: Math.floor(rect.minY) });
  eachRoof(buildings, rect, lots, ({ x0, y0, x1, y1, zone }, tx, ty) => {
    const edge = buildingEdgeColor(zone);
    if (isResidentialZone(zone)) {
      hipRoof(geometry, x0, y0, x1, y1, edge);
    } else if (zone === ZONE_INDUSTRIAL) {
      roofStripes(geometry, x0, y0, x1, y1, edge);
    } else if (zone === ZONE_COMMERCIAL || zone === ZONE_OFFICE) {
      for (const c of equipmentCenters(x0, y0, x1, y1, tileHash(tx, ty))) {
        geometry.box(
          c.x - EQUIPMENT_HALF,
          c.y - EQUIPMENT_HALF,
          c.x + EQUIPMENT_HALF,
          c.y + EQUIPMENT_HALF,
          edge,
        );
      }
    }
  });
  return geometry;
}

/** 寄りの段で棟の線を描く、住宅の段階の上限。 */
export const RIDGE_MAX_LEVEL = 4;
/** 寄りの段の棟の線の、半分の太さ（画面のピクセル）。線の太さは 1px である。 */
export const RIDGE_HALF_PX = 0.5;
/** 寄りの段で引く棟の、長さの下限（マス）。正方形に近い家の棟は点にしか見えないので引かない。 */
const RIDGE_MIN_LENGTH = 0.2;

/**
 * 寄りの段の、低い段階の住宅の棟の線。細部の段の寄棟の屋根と同じ位置に、棟だけを引く。
 * 正方形に近い家は棟が点に見えるので、線を引かない。
 */
export function ridgeGeometry(
  buildings: Float64Array,
  rect: TileRect,
  lots: ReadonlyMap<string, Lot> = new Map(),
): Geometry {
  const geometry = new Geometry({ x: Math.floor(rect.minX), y: Math.floor(rect.minY) });
  eachRoof(buildings, rect, lots, ({ x0, y0, x1, y1, zone, level }) => {
    if (isResidentialZone(zone) && level <= RIDGE_MAX_LEVEL) {
      const [ax, ay, bx, by] = ridgeOf(x0, y0, x1, y1);
      if (Math.hypot(bx - ax, by - ay) >= RIDGE_MIN_LENGTH) {
        geometry.line(ax, ay, bx, by, 0, buildingEdgeColor(zone), RIDGE_HALF_PX);
      }
    }
  });
  return geometry;
}

/** 寄棟の屋根の棟の両端。長い辺の向きに、短い辺の半分ずつ内側に入る。 */
function ridgeOf(x0: number, y0: number, x1: number, y1: number): [number, number, number, number] {
  const w = x1 - x0;
  const d = y1 - y0;
  if (w >= d) {
    const cy = (y0 + y1) / 2;
    return [x0 + d / 2, cy, x1 - d / 2, cy];
  }
  const cx = (x0 + x1) / 2;
  return [cx, y0 + w / 2, cx, y1 - w / 2];
}

/** 寄棟の屋根。長い辺の向きに棟を引き、4 つの角から棟の両端へ隅棟を引く。正方形なら棟は点になる。 */
function hipRoof(g: Geometry, x0: number, y0: number, x1: number, y1: number, color: Color) {
  const h = ROOF_RIDGE_HALF_PX;
  const [ax, ay, bx, by] = ridgeOf(x0, y0, x1, y1);
  // 棟の a の側の端へは (x0, y0) と、長い辺の向きで同じ側のもう 1 つの角から引く
  const [px, py, qx, qy] = x1 - x0 >= y1 - y0 ? [x0, y1, x1, y0] : [x1, y0, x0, y1];
  g.line(ax, ay, bx, by, 0, color, h);
  g.line(x0, y0, ax, ay, 0, color, h);
  g.line(px, py, ax, ay, 0, color, h);
  g.line(qx, qy, bx, by, 0, color, h);
  g.line(x1, y1, bx, by, 0, color, h);
}

/** 工場の屋根の筋。長い辺の向きに、ROOF_STRIPE_SPACING マスごとに引く。 */
function roofStripes(g: Geometry, x0: number, y0: number, x1: number, y1: number, color: Color) {
  const h = ROOF_STRIPE_HALF_PX;
  const wide = x1 - x0 >= y1 - y0;
  const [s0, s1] = wide ? [y0, y1] : [x0, x1];
  for (
    let s = s0 + ROOF_STRIPE_SPACING;
    s < s1 - ROOF_STRIPE_SPACING / 2;
    s += ROOF_STRIPE_SPACING
  ) {
    if (wide) {
      g.line(x0, s, x1, s, 0, color, h);
    } else {
      g.line(s, y0, s, y1, 0, color, h);
    }
  }
}

/** 街路樹と低木の色と半径（マス）。街路樹の半径は、画面で 1.5px を下回らない。 */
export const STREET_TREE_COLOR = hex("#bcd6a4");
export const SHRUB_COLOR = hex("#cfe3bb");
export const STREET_TREE_HALF = 0.07;
export const SHRUB_HALF = 0.04;
/** 停止線の、腕の向きの太さ（マス）と、横断歩道の外側からのすき間（マス）。 */
export const STOP_LINE_WIDTH = 0.04;
const STOP_LINE_GAP = 0.05;
// 低木を置く、マスの中心からの道路の向きの位置。0.5 マスおきに並べ、街路樹はそのあいだ（マスの中心）に立つ
const SHRUB_STEPS = [-0.25, 0.25];

/**
 * 低木まで描く倍率。細部が濃さをそろえる 48 より手前では、引いていて見える範囲が広く、低木の点は 1〜2px にしかならないので、
 * 街路樹だけにして頂点を減らす。同じ理由で、48 より手前では街路樹を六角形に、信号の灯火を四角にする。
 */
export const SHRUB_ZOOM = 48;

/** 街路樹を置くマスか。ワールドの座標の偶奇で決めるので、道路を引き直しても同じ所に立つ。 */
export const hasStreetTree = (t: Tile) => (t.x + t.y) % 2 === 0;

/**
 * 歩道のある道路の植え込みのうち `rect` にかかるマスを、道路の両側で 1 つずつ渡す。`cx`、`cy` は植え込みの帯の真ん中、
 * `ux`、`uy` は道路の向きである。高速道路には歩道がなく、斜めの区間には植え込みがないので渡さない。
 * 踏切のマス（`crossings`、鍵は tileKey）も、踏板の上に木が立たないよう渡さない。
 */
function eachPlanting(
  net: RoadNet,
  rect: TileRect,
  crossings: ReadonlySet<string>,
  visit: (t: Tile, kind: number, cx: number, cy: number, ux: number, uy: number) => void,
): void {
  const { ends, each } = net;
  // 植え込みの帯がつながるのは、区間の中のマスと、まっすぐ通り抜けるノードのマスである
  const planted = (t: Tile, end: boolean) => {
    if (crossings.has(tileKey(t))) {
      return false;
    }
    if (!end) {
      return true;
    }
    const node = ends.get(tileKey(t));
    return node !== undefined && isThrough(node);
  };
  const throughDrawn = new Set<string>();
  each((a, b, kind) => {
    if (!hasSidewalks(kind) || isDiagonal(a, b)) {
      return;
    }
    if (
      !overlaps(
        rect,
        Math.min(a.x, b.x),
        Math.min(a.y, b.y),
        Math.max(a.x, b.x) + 1,
        Math.max(a.y, b.y) + 1,
      )
    ) {
      return;
    }
    const len = Math.hypot(b.x - a.x, b.y - a.y);
    if (len === 0) {
      return;
    }
    const [ux, uy] = [(b.x - a.x) / len, (b.y - a.y) / len];
    const outer = asphaltHalfWidth(kind) + SIDEWALK_WIDTH;
    // 大きい道路は歩道がマスの縁まであって植え込みの幅がないので、隣のマスにはみ出さないよう歩道の真ん中に立てる
    const offset = Math.min((outer + ROAD_VISUAL_HALF) / 2, ROAD_VISUAL_HALF - SIDEWALK_WIDTH / 2);
    const tiles = tilesOnLine(a, b);
    for (const [k, t] of tiles.entries()) {
      const end = k === 0 || k === tiles.length - 1;
      if (!tileInRect(rect, t) || !planted(t, end)) {
        continue;
      }
      // 通り抜けるノードのマスは、両側の区間で 2 度描かない
      if (end) {
        const key = tileKey(t);
        if (throughDrawn.has(key)) {
          continue;
        }
        throughDrawn.add(key);
      }
      for (const side of [-1, 1]) {
        visit(t, kind, t.x + 0.5 - uy * offset * side, t.y + 0.5 + ux * offset * side, ux, uy);
      }
    }
  });
}

/** 踏切のマスの集まりの鍵。 */
export const tileKey = (t: Tile) => `${t.x},${t.y}`;

const NO_TILES: ReadonlySet<string> = new Set();

const tileInRect = (rect: TileRect, t: Tile) =>
  t.x + 1 >= rect.minX && t.x <= rect.maxX && t.y + 1 >= rect.minY && t.y <= rect.maxY;

// 大きい道路（幹線）の種類の番号。chizu-wasm の segment_kind_code と同じ
const LARGE_ROAD_CODE = 3;

/** 寄りの段の、大きい道路の街路樹。細部の段の街路樹（streetGeometry）と同じ位置に、六角形で描く。 */
export function nearTreeGeometry(
  net: RoadNet,
  rect: TileRect,
  crossings: ReadonlySet<string> = NO_TILES,
): Geometry {
  const geometry = new Geometry({ x: Math.floor(rect.minX), y: Math.floor(rect.minY) });
  eachPlanting(net, rect, crossings, (t, kind, cx, cy) => {
    if (kind === LARGE_ROAD_CODE && hasStreetTree(t)) {
      geometry.disc(cx, cy, STREET_TREE_HALF, STREET_TREE_COLOR, undefined, 6);
    }
  });
  return geometry;
}

/**
 * 道路の細部。歩道の外の植え込みに、2 マスごとの街路樹と、`shrubs` が true ならそのあいだの低木の点を並べる。
 * 交差点の腕ごとに、横断歩道の外側の、入ってくる車線の側に停止線を引く。横断歩道を外した腕では、縞の分だけ
 * 交差点の側に寄せる。一方通行の腕では、入ってくる腕の車道の幅いっぱいに引き、出ていくだけの腕には引かない。`rect` にかかるものだけを描く。
 * 高速道路には歩道も横断歩道もないので描かない。斜めの区間には植え込みがないので、街路樹は描かない。
 */
export function streetGeometry(
  segments: Float64Array,
  nodes: Float64Array,
  rect: TileRect,
  withShrubs = true,
  net: RoadNet = roadNet(segments, nodes),
  crossings: ReadonlySet<string> = NO_TILES,
  turnLanes: TurnLanes = new Map(),
): Geometry {
  const geometry = new Geometry({ x: Math.floor(rect.minX), y: Math.floor(rect.minY) });
  const shrubs: [number, number][] = [];
  const trees: [number, number][] = [];
  eachPlanting(net, rect, crossings, (t, _kind, cx, cy, ux, uy) => {
    if (hasStreetTree(t)) {
      trees.push([cx, cy]);
    }
    for (const step of withShrubs ? SHRUB_STEPS : []) {
      shrubs.push([cx + ux * step, cy + uy * step]);
    }
  });
  for (const [x, y] of shrubs) {
    geometry.disc(x, y, SHRUB_HALF, SHRUB_COLOR, 0, 6);
  }
  for (const [x, y] of trees) {
    // 低木を描かない引いた倍率では、街路樹も六角形にして頂点を減らす
    geometry.disc(x, y, STREET_TREE_HALF, STREET_TREE_COLOR, undefined, withShrubs ? 8 : 6);
  }
  for (const { x, y, node, noCrosswalk } of net.nodeList) {
    if (node.arms.length < 3 || !tileInRect(rect, { x, y })) {
      continue;
    }
    for (const arm of node.arms) {
      const kind = segments[arm.segment * SEGMENT_STRIDE + 4] ?? 0;
      if (kind !== HIGHWAY_CODE) {
        const zebra = (noCrosswalk & headingBit(arm)) === 0;
        const lanes = incomingLanes(segments, arm.segment, { x, y });
        const turn = turnLaneAt(turnLanes, { x, y }, arm.dx, arm.dy) !== undefined;
        if (lanes !== "none") {
          const cover = turn ? "turn-lane" : lanes;
          stopLine(geometry, { x, y }, arm, node.half, kind, zebra, cover);
        }
      }
    }
  }
  return geometry;
}

/** 区間 `index` の車線のうち、端のノード `at` へ向かうもの。両方の向きに通れば半分、一方通行なら全部か、1 本もない。 */
function incomingLanes(segments: Float64Array, index: number, at: Tile): "half" | "all" | "none" {
  const i = index * SEGMENT_STRIDE;
  const flow = segments[i + 5] ?? 0;
  if (flow === 0) {
    return "half";
  }
  const start = segments[i] === at.x && segments[i + 1] === at.y;
  return start === flow < 0 ? "all" : "none";
}

/**
 * 交差点 `at` の腕 `arm` の停止線。横断歩道の外側に、入ってくる車線（左側通行なので、交差点から出ていく向きの右）の
 * 幅だけ、腕を横切る線を引く。`zebra` が false（横断歩道を外した腕）なら、縞の分だけ交差点の側に寄せる。
 * `cover` が `all`（一方通行）なら車道の幅いっぱいに、`turn-lane` なら対向の側へ寄った中央線まで引く。
 */
function stopLine(
  geometry: Geometry,
  at: Tile,
  arm: { dx: number; dy: number },
  half: number,
  kind: number,
  zebra: boolean,
  cover: "half" | "all" | "turn-lane",
): void {
  const sx = Math.sign(arm.dx);
  const sy = Math.sign(arm.dy);
  const diagonal = sx !== 0 && sy !== 0;
  const next = { x: at.x + sx, y: at.y + sy };
  const len = Math.hypot(sx, sy);
  const carriage = carriagewayHalfWidth(kind);
  const width = diagonal ? Math.min(carriage, DIAGONAL_ASPHALT_HALF) : carriage;
  const inner = { half: 0, all: -width, "turn-lane": shiftedCenter(kind) }[cover];
  const start = (diagonal ? half * Math.SQRT2 : half) + (zebra ? ZEBRA_LENGTH : 0) + STOP_LINE_GAP;
  geometry.strip(
    at,
    next,
    (width + inner) / 2,
    (width - inner) / 2,
    ZEBRA_COLOR,
    0,
    start,
    len - start - STOP_LINE_WIDTH,
  );
}

/** 3 つ並びの信号の、消えている灯火の色。 */
export const SIGNAL_OFF_COLOR = hex("#5f6368");
// 3 つ並びの灯火の半径と間隔、台の半分の長さと半分の太さ（マス）
export const LAMP_HALF = 0.045;
export const LAMP_SPACING = 0.11;
const HOUSING_HALF_LENGTH = 0.17;
const HOUSING_HALF = 0.065;
// 灯火の並び。chizu-core の Light の値（0 青、1 黄、2 赤）で、入ってくる車から見て左から青、黄、赤の順にする
const LAMP_ORDER = [0, 1, 2] as const;

/**
 * 腕ごとの、3 つ並びの信号。暗い台の上に、入ってくる車から見て左から青、黄、赤の灯火を並べ、点いている灯火だけを
 * 明るくする。台は腕を横切る向きに置く。`rect` にかかる腕だけを描く。
 */
export function lampGeometry(lights: Float64Array, rect: TileRect, round = true): Geometry {
  const geometry = new Geometry({ x: Math.floor(rect.minX), y: Math.floor(rect.minY) });
  for (let i = 0; i + SIGNAL_STRIDE <= lights.length; i += SIGNAL_STRIDE) {
    const x = lights[i] ?? 0;
    const y = lights[i + 1] ?? 0;
    const dx = lights[i + 2] ?? 0;
    const dy = lights[i + 3] ?? 0;
    const light = lights[i + 4] ?? 2;
    if (!overlaps(rect, x, y, x + 1, y + 1)) {
      continue;
    }
    const c = signalLampCenter(x, y, dx, dy);
    const len = Math.hypot(dx, dy) || 1;
    // 入ってくる車の左（交差点から出ていく向きの右）。y は下向きなので (-dy, dx) である
    const [lx, ly] = [-dy / len, dx / len];
    const h = HOUSING_HALF_LENGTH;
    geometry.line(
      c.x - lx * h,
      c.y - ly * h,
      c.x + lx * h,
      c.y + ly * h,
      HOUSING_HALF,
      SIGNAL_BASE_COLOR,
      1,
    );
    if (light === ARROW_LIGHT) {
      turnArrowLamp(geometry, c, [lx, ly]);
    }
    const lit = light === ARROW_LIGHT ? 2 : light;
    for (const [k, lamp] of LAMP_ORDER.entries()) {
      const s = (1 - k) * LAMP_SPACING;
      const color = lamp === lit ? (SIGNAL_COLOR[lamp] ?? SIGNAL_OFF_COLOR) : SIGNAL_OFF_COLOR;
      // 低木を描かない引いた倍率では、灯火は 2px ほどなので四角にして頂点を減らす
      if (round) {
        geometry.disc(c.x + lx * s, c.y + ly * s, LAMP_HALF, color, 0.75, 6);
      } else {
        geometry.dot(c.x + lx * s, c.y + ly * s, LAMP_HALF, color, 0.75);
      }
    }
  }
  return geometry;
}

/** 赤の灯火の右に並べる、右折の矢印の灯火。`left` は、入ってくる車から見て左の向きである。 */
function turnArrowLamp(geometry: Geometry, c: Tile, left: readonly [number, number]): void {
  const [lx, ly] = left;
  const s = HOUSING_HALF_LENGTH + HOUSING_HALF;
  // 車の進む向きは、左の向きを右回りに 90 度回したものである
  const at = (right: number, ahead: number) =>
    [c.x - lx * (s + right) - ly * ahead, c.y - ly * (s + right) + lx * ahead] as const;
  const green = SIGNAL_COLOR[0] ?? SIGNAL_OFF_COLOR;
  geometry.disc(...at(0.02, 0), 0.085, SIGNAL_BASE_COLOR, 1.2, 8);
  const [tail, tip] = [at(-0.035, 0), at(0.075, 0)];
  geometry.line(...tail, ...tip, 0.012, green, 0.6);
  for (const side of [-1, 1]) {
    geometry.line(...at(0.03, side * 0.045), ...tip, 0.012, green, 0.6);
  }
}

/** 細部の頂点。作り直したものだけを入れる。 */
export type DetailMeshes = { roofs?: Geometry; streets?: Geometry; lamps?: Geometry };

/** 寄りの段で描き足すものの頂点。作り直したものだけを入れる。 */
export type NearMeshes = { ridges?: Geometry; nearTrees?: Geometry };

/**
 * 見えている範囲 `view` を描くのに、頂点を作る範囲を作り直すなら、その範囲を返す。前の範囲 `rect` のままでよければ null を返す。
 */
function nextRect(rect: TileRect | null, view: TileRect): TileRect | null {
  // 寄ったあとも引いたときの広い範囲を持ち続けると、見えない所の頂点まで描くので、広すぎる範囲も作り直す
  const tooWide = rect !== null && rect.maxX - rect.minX > 2.5 * (view.maxX - view.minX) + 4;
  if (rect !== null && contains(rect, view) && !tooWide) {
    return null;
  }
  // 画面の幅と高さの 1/4 ずつを余白にし、少し動かしただけでは作り直さない
  const mx = (view.maxX - view.minX) / 4 + 1;
  const my = (view.maxY - view.minY) / 4 + 1;
  return {
    minX: Math.floor(view.minX - mx),
    minY: Math.floor(view.minY - my),
    maxX: Math.ceil(view.maxX + mx),
    maxY: Math.ceil(view.maxY + my),
  };
}

/**
 * 細部の頂点を、要るときだけ作る。細部の段より引いているあいだは何も作らない。
 * 作るときは見えている範囲に余白を足した範囲のぶんだけ作り、画面がその範囲の中にあるうちは作り直さない。
 * 建物、道路網、信号が変わったときは、変わったものだけを同じ範囲で作り直す。
 */
export class DetailCache {
  #buildings: Float64Array = new Float64Array();
  #lots: Map<string, Lot> = new Map();
  #segments: Float64Array = new Float64Array();
  #nodes: Float64Array = new Float64Array();
  #lights: Float64Array = new Float64Array();
  #crossings: ReadonlySet<string> = NO_TILES;
  #rect: TileRect | null = null;
  #dirty = { roofs: true, streets: true, lamps: true };
  #shrubs = false;
  // 寄りの段で描き足すものの範囲と、作り直すもの
  #nearRect: TileRect | null = null;
  #nearDirty = { ridges: true, nearTrees: true };
  // 道路網のつながり。細部の段で初めて要るときに作り、道路網が変わるまで使い回す
  #net: RoadNet | null = null;
  #turnLanes: TurnLanes = new Map();
  /** 頂点を作った回数。test:wasm が、引いたときに作っていないかを見るのに使う。 */
  builds = 0;

  setBuildings(buildings: Float64Array, lots: Float64Array = new Float64Array()): void {
    this.#buildings = buildings;
    this.#lots = parseLots(lots);
    this.#dirty.roofs = true;
    this.#nearDirty.ridges = true;
  }

  setRoads(segments: Float64Array, nodes: Float64Array, turnLanes: TurnLanes = new Map()): void {
    this.#turnLanes = turnLanes;
    this.#segments = segments;
    this.#nodes = nodes;
    this.#net = null;
    this.#dirty.streets = true;
    this.#nearDirty.nearTrees = true;
  }

  /** 踏切のマス。街路樹と低木を植えない。 */
  setCrossings(tiles: readonly Tile[]): void {
    this.#crossings = new Set(tiles.map(tileKey));
    this.#dirty.streets = true;
    this.#nearDirty.nearTrees = true;
  }

  setSignals(lights: Float64Array): void {
    this.#lights = lights;
    this.#dirty.lamps = true;
  }

  /** 次に要るときに、すべて作り直す（WebGL のコンテキストを作り直したときなど）。 */
  invalidate(): void {
    this.#rect = null;
    this.#nearRect = null;
  }

  /**
   * 倍率 `zoom` で、見えている範囲 `view` を描くのに作り直す頂点を返す。作り直すものがなければ null を返す。
   */
  update(zoom: number, view: TileRect): DetailMeshes | null {
    if (!showsFine(zoom)) {
      return null;
    }
    const next = nextRect(this.#rect, view);
    const all = next !== null;
    const rect = next ?? (this.#rect as TileRect);
    this.#rect = rect;
    // 低木を描くかが変わったら、道路の細部と信号を作り直す
    const shrubs = zoom >= SHRUB_ZOOM;
    if (shrubs !== this.#shrubs) {
      this.#shrubs = shrubs;
      this.#dirty.streets = true;
      this.#dirty.lamps = true;
    }
    const out: DetailMeshes = {};
    if (all || this.#dirty.roofs) {
      out.roofs = roofGeometry(this.#buildings, rect, this.#lots);
    }
    if (all || this.#dirty.streets) {
      this.#net ??= roadNet(this.#segments, this.#nodes);
      out.streets = streetGeometry(
        this.#segments,
        this.#nodes,
        rect,
        shrubs,
        this.#net,
        this.#crossings,
        this.#turnLanes,
      );
    }
    if (all || this.#dirty.lamps) {
      out.lamps = lampGeometry(this.#lights, rect, shrubs);
    }
    this.#dirty = { roofs: false, streets: false, lamps: false };
    if (out.roofs === undefined && out.streets === undefined && out.lamps === undefined) {
      return null;
    }
    this.builds++;
    return out;
  }
  /**
   * 倍率 `zoom` で、寄りの段で描き足すもののうち作り直す頂点を返す。作り直すものがなければ null を返す。
   * 棟の線は、現れる倍率に入るまで作らない。
   */
  updateNear(zoom: number, view: TileRect): NearMeshes | null {
    if (!showsNear(zoom)) {
      return null;
    }
    const next = nextRect(this.#nearRect, view);
    const rect = next ?? (this.#nearRect as TileRect);
    this.#nearRect = rect;
    if (next !== null) {
      this.#nearDirty = { ridges: true, nearTrees: true };
    }
    const out: NearMeshes = {};
    if (this.#nearDirty.ridges && zoom > RIDGE_BAND[0]) {
      out.ridges = ridgeGeometry(this.#buildings, rect, this.#lots);
      this.#nearDirty.ridges = false;
    }
    if (this.#nearDirty.nearTrees) {
      this.#net ??= roadNet(this.#segments, this.#nodes);
      out.nearTrees = nearTreeGeometry(this.#net, rect, this.#crossings);
      this.#nearDirty.nearTrees = false;
    }
    return out.ridges === undefined && out.nearTrees === undefined ? null : out;
  }
}
