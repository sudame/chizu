// 駅の描き方（docs/map-style.md の「鉄道」）。寄りの段で、真上から見た駅を敷地の上に描く。
// ホームには点字ブロックの黄色い線と屋根、駅舎には寄棟の屋根とひさし、両側に出入口がある駅には線路をまたぐ跨線橋と階段を描く。
// 屋根と跨線橋は、列車とホームの人より上に描く。ホームの屋根は、下に立つ人が見えるように透かす。

import { hex } from "./palette.ts";
import type { Color, Geometry, Tile, Triangle } from "./roads.ts";

export const PLATFORM_COLOR = hex("#e6e3dc");
const PLATFORM_EDGE_COLOR = hex("#a39d90");
export const PLATFORM_LINE_COLOR = hex("#ffffff");
/** 点字ブロックの黄色い線。 */
export const PLATFORM_BLOCK_COLOR = hex("#f2c037");
/** ホームの屋根と、屋根の継ぎ目と縁。 */
const CANOPY_COLOR = hex("#aab6c4", 0.72);
const CANOPY_RIDGE_COLOR = hex("#eef1f4", 0.9);
const CANOPY_EDGE_COLOR = hex("#7f8c9c");
/** 駅舎と跨線橋の屋根。左上から光が当たるので、右と下の面を暗くする。 */
export const ROOF_LIT_COLOR = hex("#8ea3bd");
const ROOF_SHADE_COLOR = hex("#6f859f");
const ROOF_EDGE_COLOR = hex("#4f6076");
const ROOF_RIDGE_COLOR = hex("#dfe6ee");
/** 出入口のひさしと、跨線橋の窓。 */
const PORCH_COLOR = hex("#ffffff");
const WINDOW_COLOR = hex("#cfe6f3");
const STAIR_COLOR = hex("#c3c7cd");
const STAIR_STEP_COLOR = hex("#848c96");
const SHADOW_COLOR = hex("#202124", 0.2);
/** 出入口の印の丸（駅の記号と同じ交通の系統の灰青）と矢印、道路がなくてまだ開いていない出入口の印。 */
export const DOOR_MARK_COLOR = hex("#5f6b7a");
const DOOR_ARROW_COLOR = hex("#ffffff");
const DOOR_CLOSED_COLOR = hex("#9aa0a6");

/** 屋根を置く、敷地の外の縁の側の帯（敷地の真ん中からの位置、マス）。ホームの人は、奥のホームが混むとこの下にも立つ（platform-crowd.ts）。 */
const ROOF_IN = 0.96;
const ROOF_OUT = 1.45;
/** 屋根を、間口の両端から離す幅（マス）。 */
const END_GAP = 0.15;
/** 駅舎の間口の半分（マス）。道路の側の駅舎を大きくする。 */
const FRONT_HALL_HALF = 1.7;
const BACK_HALL_HALF = 1.1;
const PASSAGE_HALF = 0.3;
/** 跨線橋の窓の帯の幅（マス）。 */
const WINDOW_WIDTH = 0.07;
/** ひさしの間口の半分と、敷地の縁から道路の側へ出る幅（マス）。 */
const PORCH_HALF = 0.35;
const PORCH_OUT = 0.1;
/** 階段の長さと段の間隔、ホームの中での位置（マス）。 */
const STAIR_LENGTH = 1.1;
const STAIR_STEP = 0.11;
const STAIR_IN = 0.66;
const STAIR_OUT = 0.92;
/** 屋根の継ぎ目の間隔（マス）。 */
const SEAM = 0.5;
/** 建物と跨線橋の影を右下へずらす画面のピクセル数。高い跨線橋の影を長くする。 */
const HALL_SHADOW_PX = 3;
const PASSAGE_SHADOW_PX = 6;
/** ホームの端の白線と黄色い線を、ホームの線路側の縁から離す幅と、半分の太さ（マス）。 */
const LINE_GAP = 0.05;
const LINE_HALF = 0.02;
const BLOCK_GAP = 0.12;
const BLOCK_HALF = 0.03;
const LINE_MIN_PX = 0.5;
/** 出入口の印の半径と白い縁の幅（マス）と、画面での半径の下限（ピクセル）。 */
const DOOR_MARK_HALF = 0.22;
const DOOR_MARK_EDGE = 0.05;
const DOOR_MARK_MIN_PX = 6;

/** 出入口の印の矢印。右（+x）を向く。 */
const DOOR_ARROW_SHAPE: readonly Triangle[] = [
  [
    [0.65, 0],
    [-0.4, 0.6],
    [-0.4, -0.6],
  ],
];

/** 駅。`doors` は出入口の前の道路のマスで、駅舎の側、線路をはさんだ反対側の順に並べる。道路に面していない側は入らない。 */
export type RailStation = { min: Tile; max: Tile; toward: Tile; doors: Tile[] };

export type StationMeshes = {
  /** 寄り。ホームの面、黄色い線、階段。列車と人より下に描く。 */
  station: Geometry;
  /** 細部。ホームの端の白線と、階段の段。 */
  stationFine: Geometry;
  /** 寄り。屋根、駅舎、跨線橋、出入口の印。列車と人より上に描く。 */
  stationOver: Geometry;
};

/**
 * 駅の敷地を、道路の側から数えた 3 列に分けるための座標。`s` は間口に沿った位置、`d` は敷地の真ん中から
 * 道路へ向かう位置で、どちらもマスの単位である。列 0 が道路の側（駅舎とホーム）、列 1 が線路、列 2 が奥のホーム。
 */
export function stationFrame(st: RailStation): {
  point: (s: number, d: number) => { x: number; y: number };
  frontage: number;
} {
  const [ux, uy] = [st.toward.x, st.toward.y];
  const [fx, fy] = [-uy, ux];
  const cx = (st.min.x + st.max.x + 1) / 2;
  const cy = (st.min.y + st.max.y + 1) / 2;
  const frontage = ux !== 0 ? st.max.y - st.min.y + 1 : st.max.x - st.min.x + 1;
  return {
    point: (s, d) => ({ x: cx + fx * s + ux * d, y: cy + fy * s + uy * d }),
    frontage,
  };
}

/** 駅の座標で描くための筆。間口の位置 `s` と、敷地の真ん中から道路への位置 `d` で指す。 */
function stationPen(g: Geometry, st: RailStation) {
  const { point } = stationFrame(st);
  const corners = (s0: number, s1: number, d0: number, d1: number) => {
    const [p, q] = [point(s0, d0), point(s1, d1)];
    return [
      Math.min(p.x, q.x),
      Math.min(p.y, q.y),
      Math.max(p.x, q.x),
      Math.max(p.y, q.y),
    ] as const;
  };
  return {
    box: (s0: number, s1: number, d0: number, d1: number, color: Color, shiftPx = 0) =>
      g.box(...corners(s0, s1, d0, d1), color, shiftPx),
    outline: (s0: number, s1: number, d0: number, d1: number, color: Color) =>
      g.outline(...corners(s0, s1, d0, d1), color, 1),
    line: (
      s0: number,
      d0: number,
      s1: number,
      d1: number,
      color: Color,
      half = 0,
      minPx = LINE_MIN_PX,
    ) => {
      const [p, q] = [point(s0, d0), point(s1, d1)];
      g.line(p.x, p.y, q.x, q.y, half, color, minPx);
    },
    /** 屋根の面。外へ向かう向き (os, od) が画面の左か上なら明るく、右か下なら暗く塗る。 */
    slope: (points: readonly (readonly [number, number])[], os: number, od: number) => {
      const [o, p] = [point(0, 0), point(os, od)];
      const lit = p.x - o.x + (p.y - o.y) < 0;
      g.polygon(
        points.map(([s, d]) => {
          const q = point(s, d);
          return [q.x, q.y] as const;
        }),
        lit ? ROOF_LIT_COLOR : ROOF_SHADE_COLOR,
      );
    },
  };
}

type Pen = ReturnType<typeof stationPen>;

/** 寄棟の屋根の駅舎。`side` は道路の側なら 1、線路をはさんだ反対側なら -1 である。 */
function addHall(pen: Pen, s0: number, s1: number, side: number): void {
  const [a, b] = [side * ROOF_IN, side * ROOF_OUT];
  const mid = (a + b) / 2;
  const hip = Math.abs(b - a) / 2;
  pen.box(s0, s1, a, b, SHADOW_COLOR, HALL_SHADOW_PX);
  const [r0, r1] = [s0 + hip, s1 - hip];
  pen.slope(
    [
      [s0, a],
      [s1, a],
      [r1, mid],
      [r0, mid],
    ],
    0,
    -side,
  );
  pen.slope(
    [
      [s0, b],
      [s1, b],
      [r1, mid],
      [r0, mid],
    ],
    0,
    side,
  );
  pen.slope(
    [
      [s0, a],
      [s0, b],
      [r0, mid],
    ],
    -1,
    0,
  );
  pen.slope(
    [
      [s1, a],
      [s1, b],
      [r1, mid],
    ],
    1,
    0,
  );
  pen.line(r0, mid, r1, mid, ROOF_RIDGE_COLOR);
  pen.outline(s0, s1, a, b, ROOF_EDGE_COLOR);
}

/** ホームの屋根。間口の位置 s0 から s1 まで。短すぎる所には付けない。 */
function addCanopy(pen: Pen, s0: number, s1: number, side: number): void {
  if (s1 - s0 < SEAM) {
    return;
  }
  const [a, b] = [side * ROOF_IN, side * ROOF_OUT];
  pen.box(s0, s1, a, b, CANOPY_COLOR);
  const seams = Math.round((s1 - s0) / SEAM);
  for (let k = 1; k < seams; k++) {
    const s = s0 + ((s1 - s0) * k) / seams;
    pen.line(s, a, s, b, CANOPY_EDGE_COLOR, 0, 0.25);
  }
  pen.line(s0, (a + b) / 2, s1, (a + b) / 2, CANOPY_RIDGE_COLOR);
  pen.outline(s0, s1, a, b, CANOPY_EDGE_COLOR);
}

/** 線路をまたぐ跨線橋。両脇の窓の帯のあいだに、棟で分けた屋根を載せる。 */
function addPassage(pen: Pen, s: number): void {
  const [s0, s1] = [s - PASSAGE_HALF, s + PASSAGE_HALF];
  pen.box(s0, s1, -ROOF_IN, ROOF_IN, WINDOW_COLOR);
  const [r0, r1] = [s0 + WINDOW_WIDTH, s1 - WINDOW_WIDTH];
  pen.slope(
    [
      [r0, -ROOF_IN],
      [r0, ROOF_IN],
      [s, ROOF_IN],
      [s, -ROOF_IN],
    ],
    -1,
    0,
  );
  pen.slope(
    [
      [r1, -ROOF_IN],
      [r1, ROOF_IN],
      [s, ROOF_IN],
      [s, -ROOF_IN],
    ],
    1,
    0,
  );
  pen.line(s, -ROOF_IN, s, ROOF_IN, ROOF_RIDGE_COLOR);
  pen.outline(s0, s1, -ROOF_IN, ROOF_IN, ROOF_EDGE_COLOR);
}

/** 跨線橋からホームへ下りる階段。段の線は、細かすぎてつぶれないよう細部の段でだけ描く。`along` は下りる向きで、間口に沿って 1 か -1 である。 */
function addStairs(pen: Pen, fine: Pen, s: number, along: number, side: number): void {
  const [a, b] = [side * STAIR_IN, side * STAIR_OUT];
  const end = s + along * STAIR_LENGTH;
  pen.box(s, end, a, b, STAIR_COLOR);
  for (let k = 1; k * STAIR_STEP < STAIR_LENGTH; k++) {
    const at = s + along * k * STAIR_STEP;
    fine.line(at, a, at, b, STAIR_STEP_COLOR);
  }
  pen.outline(s, end, a, b, STAIR_STEP_COLOR);
}

/** 出入口の、間口に沿う位置。道路に面していない側は undefined になる。 */
export type StationWays = {
  front: number | undefined;
  back: number | undefined;
  /** 跨線橋の真ん中の、間口に沿う位置。裏に出入口がなければ跨線橋もない。 */
  passage: number | null;
};

const clampTo = (s: number, room: number, end: number) =>
  Math.min(Math.max(s, room - end), end - room);

/** 駅の出入口と跨線橋の場所。 */
export function stationWays(st: RailStation): StationWays {
  const [cx, cy] = [(st.min.x + st.max.x + 1) / 2, (st.min.y + st.max.y + 1) / 2];
  const { toward } = st;
  // 敷地の真ん中から道路へ向かう向きの位置が負なら、反対側の出入口である
  const doorOf = (side: number) => {
    const door = st.doors.find(
      (t) => ((t.x + 0.5 - cx) * toward.x + (t.y + 0.5 - cy) * toward.y) * side > 0,
    );
    return door && (door.x + 0.5 - cx) * -toward.y + (door.y + 0.5 - cy) * toward.x;
  };
  const back = doorOf(-1);
  const end = stationFrame(st).frontage / 2 - END_GAP;
  return {
    front: doorOf(1),
    back,
    passage: back === undefined ? null : clampTo(back, PASSAGE_HALF, end),
  };
}

/** 駅 1 つを描き足す。 */
export function addStation(meshes: StationMeshes, st: RailStation): void {
  const { frontage } = stationFrame(st);
  const half = frontage / 2;
  const end = half - END_GAP;
  const ground = stationPen(meshes.station, st);
  const fine = stationPen(meshes.stationFine, st);
  const over = stationPen(meshes.stationOver, st);
  const clamp = (s: number, room: number) => clampTo(s, room, end);
  const { front, back, passage } = stationWays(st);
  if (passage !== null) {
    // 影は、つながる駅舎の屋根にかからないよう先に描く
    const [s0, s1] = [passage - PASSAGE_HALF, passage + PASSAGE_HALF];
    over.box(s0, s1, -ROOF_IN, ROOF_IN, SHADOW_COLOR, PASSAGE_SHADOW_PX);
  }
  for (const side of [1, -1]) {
    ground.box(-half, half, side * 0.5, side * 1.5, PLATFORM_COLOR);
    ground.line(-half, side * 0.5, half, side * 0.5, PLATFORM_EDGE_COLOR);
    const [line, block] = [side * (0.5 + LINE_GAP), side * (0.5 + BLOCK_GAP)];
    ground.line(-end, block, end, block, PLATFORM_BLOCK_COLOR, BLOCK_HALF);
    fine.line(-end, line, end, line, PLATFORM_LINE_COLOR, LINE_HALF);
    if (passage !== null) {
      // 階段は、間口の広く空いている向きへ下ろす
      const along = passage > 0 ? -1 : 1;
      addStairs(ground, fine, passage + along * PASSAGE_HALF, along, side);
    }
    const door = side > 0 ? (front ?? 0) : back;
    if (door === undefined) {
      addCanopy(over, -end, end, side);
      continue;
    }
    // 駅舎は出入口の前に置き、跨線橋の付け根まで広げる。残りの間口にホームの屋根を載せる
    const hall = side > 0 ? FRONT_HALL_HALF : BACK_HALL_HALF;
    const at = clamp(door, hall);
    const s0 = Math.min(at - hall, (passage ?? at) - PASSAGE_HALF);
    const s1 = Math.max(at + hall, (passage ?? at) + PASSAGE_HALF);
    addCanopy(over, -end, s0, side);
    addCanopy(over, s1, end, side);
    addHall(over, s0, s1, side);
  }
  if (passage !== null) {
    addPassage(over, passage);
  }
  for (const side of [1, -1]) {
    const door = side > 0 ? front : back;
    if (door !== undefined) {
      const s = clamp(door, PORCH_HALF);
      const [a, b] = [side * (ROOF_OUT - 0.12), side * (1.5 + PORCH_OUT)];
      over.box(s - PORCH_HALF, s + PORCH_HALF, a, b, SHADOW_COLOR, HALL_SHADOW_PX);
      over.box(s - PORCH_HALF, s + PORCH_HALF, a, b, PORCH_COLOR);
      over.outline(s - PORCH_HALF, s + PORCH_HALF, a, b, ROOF_EDGE_COLOR);
    }
  }
  for (const door of st.doors) {
    doorMark(meshes.stationOver, st.min, st.max, door);
  }
}

/** 出入口の印の中心と、中へ向かう向き。敷地の縁の、出入口のマス `door` にいちばん近いマスの前に置く。 */
export function doorMarkAt(min: Tile, max: Tile, door: Tile): { at: Tile; into: Tile } {
  const x = Math.min(Math.max(door.x, min.x), max.x);
  const y = Math.min(Math.max(door.y, min.y), max.y);
  const up = door.y > max.y ? 1 : door.y < min.y ? -1 : 0;
  // 縁のどちらかの外にある。上下の外でなければ左右の外である
  const side = up !== 0 ? 0 : door.x > max.x ? 1 : -1;
  return {
    at: { x: x + 0.5 + side / 2, y: y + 0.5 + up / 2 },
    into: { x: -side, y: -up },
  };
}

/**
 * 出入口の印。白い縁の丸に、駅の中へ向かう矢印を描く。`open` が偽なら、道路を引けば開く出入口として、
 * 中を抜いた薄い印にする。
 */
export function doorMark(g: Geometry, min: Tile, max: Tile, door: Tile, open = true): void {
  const { at, into } = doorMarkAt(min, max, door);
  const { x, y } = at;
  const ring = open ? DOOR_MARK_COLOR : DOOR_CLOSED_COLOR;
  if (open) {
    g.disc(x, y, DOOR_MARK_HALF + DOOR_MARK_EDGE, DOOR_ARROW_COLOR, DOOR_MARK_MIN_PX + 1, 24);
    g.disc(x, y, DOOR_MARK_HALF, ring, DOOR_MARK_MIN_PX, 24);
  } else {
    g.disc(x, y, DOOR_MARK_HALF + DOOR_MARK_EDGE, ring, DOOR_MARK_MIN_PX + 1, 24);
    g.disc(x, y, DOOR_MARK_HALF, DOOR_ARROW_COLOR, DOOR_MARK_MIN_PX, 24);
  }
  // 丸が下限の大きさのときも、矢印を同じ割合に保つ
  const arrow = open ? DOOR_ARROW_COLOR : ring;
  g.turned([x, y], [into.x, into.y], DOOR_MARK_HALF, arrow, DOOR_MARK_MIN_PX, DOOR_ARROW_SHAPE);
}

/** 駅を置く前の出入口の印。裏に道路がなければ、道路を引けば開く所に、中を抜いた印を出す。 */
export function stationDoorMarks(g: Geometry, min: Tile, max: Tile, doors: readonly Tile[]): void {
  const [front, back] = doors;
  if (front === undefined) {
    return;
  }
  doorMark(g, min, max, front);
  if (back !== undefined) {
    doorMark(g, min, max, back);
    return;
  }
  const { at, into } = doorMarkAt(min, max, front);
  const [w, h] = [max.x - min.x + 1, max.y - min.y + 1];
  // 敷地をはさんだ真向かいの、1 マス外側
  const across = {
    x: Math.floor(at.x - into.x / 2 + into.x * (w + 1)),
    y: Math.floor(at.y - into.y / 2 + into.y * (h + 1)),
  };
  doorMark(g, min, max, across, false);
}
