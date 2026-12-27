// 右折レーン。交差点の停止線の手前だけ、道幅を変えずに車線を 1 本増やして描く。車道の幅に、両方の向きの車線と
// 右折レーンを同じ幅で並べ直すので、中央線は対向の側へ寄る。車を詰めて描く位置（chizu-wasm の turn_zones.rs）と
// 同じ形にする。

import type { CommandMessage } from "../protocol/messages.ts";
import { lanesPerSide, laneWidth } from "./lanes.ts";
import { type Color, hex } from "./palette.ts";
import type { Geometry, Tile } from "./roads.ts";

/** chizu-wasm の turn_lane_arms の、腕 1 本の数の個数。 */
export const TURN_LANE_STRIDE = 7;

/**
 * 右折レーンのある腕か、作れる腕。`x`、`y` は交差点のマス、`dx`、`dy` は交差点から出ていく 1 歩、`stop` と `start` は
 * 停止線と右折レーンの始まりの、交差点の中心からの距離（マス）である。
 */
export type TurnLaneArm = {
  x: number;
  y: number;
  dx: number;
  dy: number;
  built: boolean;
  stop: number;
  start: number;
};

export function parseTurnLanes(data: ArrayLike<number>): TurnLaneArm[] {
  const out: TurnLaneArm[] = [];
  for (let i = 0; i + TURN_LANE_STRIDE <= data.length; i += TURN_LANE_STRIDE) {
    const at = (k: number) => data[i + k] ?? 0;
    out.push({
      x: at(0),
      y: at(1),
      dx: at(2),
      dy: at(3),
      built: at(4) !== 0,
      stop: at(5),
      start: at(6),
    });
  }
  return out;
}

/** 右折レーンのある腕を、交差点のマスと腕の向きから引く表。 */
export type TurnLanes = ReadonlyMap<string, TurnLaneArm>;

const armKey = (x: number, y: number, dx: number, dy: number) =>
  `${x},${y},${Math.sign(dx)},${Math.sign(dy)}`;

export function builtTurnLanes(arms: readonly TurnLaneArm[]): TurnLanes {
  return new Map(arms.filter((a) => a.built).map((a) => [armKey(a.x, a.y, a.dx, a.dy), a]));
}

/** 交差点 `at` から向き `(dx, dy)` に出る腕の右折レーン。向きは長さが 1 歩でなくてもよい。 */
export function turnLaneAt(
  lanes: TurnLanes,
  at: Tile,
  dx: number,
  dy: number,
): TurnLaneArm | undefined {
  // 斜めの腕の向きは、長さ 1 に直すと符号のほかは小さい誤差を持ちうる
  const near = (v: number) => (Math.abs(v) < 1e-6 ? 0 : v);
  return lanes.get(armKey(at.x, at.y, near(dx), near(dy)));
}

/** 車線の寄り始めから寄り終わりまでの長さ（マス）。chizu-core の BLEND_MM と同じである。 */
export const TURN_TAPER = 3 / 8;

/** 右折レーンのある所の、車線 1 本の幅（マス）。 */
export function squeezedWidth(kind: number): number {
  const n = lanesPerSide(kind);
  return (2 * n * laneWidth(kind)) / (2 * n + 1);
}

/** 右折レーンのある所の、対向の側から `k` 番目の車線の境の、中心線からのずれ。入ってくる車の側を正とする。 */
const border = (kind: number, k: number) =>
  k * squeezedWidth(kind) - lanesPerSide(kind) * laneWidth(kind);

/** 右折レーンのある所の中央線の、中心線からのずれ。入ってくる車の側を正とするので、負になる。 */
export const shiftedCenter = (kind: number) => border(kind, lanesPerSide(kind));

const laneMiddle = (kind: number) => shiftedCenter(kind) + squeezedWidth(kind) / 2;

/** 腕の上の点。`along` は交差点の中心からの距離、`side` は入ってくる車の側へのずれである。 */
function pointOn(arm: TurnLaneArm, along: number, side: number): { x: number; y: number } {
  const len = Math.hypot(arm.dx, arm.dy);
  const [ux, uy] = [arm.dx / len, arm.dy / len];
  return { x: arm.x + 0.5 + ux * along - uy * side, y: arm.y + 0.5 + uy * along + ux * side };
}

function lineOn(
  geometry: Geometry,
  arm: TurnLaneArm,
  from: readonly [along: number, side: number],
  to: readonly [along: number, side: number],
  half: number,
  color: Color,
  min: number,
): void {
  const [a, b] = [pointOn(arm, ...from), pointOn(arm, ...to)];
  geometry.line(a.x, a.y, b.x, b.y, half, color, min);
}

/** 右折レーンの塗りと、矢印の色。 */
export const TURN_LANE_COLOR = hex("#d5e3f7");
export const TURN_ARROW_COLOR = hex("#5c7089");

/** 右折レーンの塗り。車道の塗りの上に重ねる。 */
export function turnLaneFill(geometry: Geometry, arm: TurnLaneArm, kind: number): void {
  const half = squeezedWidth(kind) / 2;
  const side = laneMiddle(kind);
  lineOn(geometry, arm, [arm.stop, side], [arm.start - TURN_TAPER, side], half, TURN_LANE_COLOR, 0);
}

export type LineStyle = { color: Color; half: number };

/**
 * 右折レーンのある所の、中央線と車線の区切りの線。`from` は交差点の側の端の、交差点の中心からの距離で、
 * `limit` より外にはみ出す線は描かない。
 */
export function turnLaneLines(
  geometry: Geometry,
  arm: TurnLaneArm,
  kind: number,
  center: LineStyle,
  divider: LineStyle,
  from: number,
  limit: number,
  min: number,
): void {
  const n = lanesPerSide(kind);
  const w = laneWidth(kind);
  const lines: [plain: number, squeezed: number, style: LineStyle][] = [
    [0, border(kind, n), center],
    [0, border(kind, n + 1), divider],
  ];
  for (let i = 1; i < n; i++) {
    lines.push([i * w, border(kind, n + 1 + i), divider], [-i * w, border(kind, n - i), divider]);
  }
  const taper = arm.start - TURN_TAPER;
  for (const [plain, squeezed, { color, half }] of lines) {
    if (Math.max(Math.abs(plain), Math.abs(squeezed)) + half <= limit) {
      lineOn(geometry, arm, [from, squeezed], [taper, squeezed], half, color, min);
      lineOn(geometry, arm, [taper, squeezed], [arm.start, plain], half, color, min);
    }
  }
}

// 矢印の、停止線からの距離、軸の長さ、右へ曲がった先の長さ、矢じりの長さ（マス）
const ARROW_GAP = 0.12;
const ARROW_LENGTH = 0.36;
const ARROW_EVERY = 1.3;

/** 右折レーンの路面の、右へ曲がる矢印。長いレーンには間を空けて並べる。 */
export function turnLaneArrows(geometry: Geometry, arm: TurnLaneArm, kind: number): void {
  const w = squeezedWidth(kind);
  for (let at = arm.stop + ARROW_GAP; at + ARROW_LENGTH < arm.start; at += ARROW_EVERY) {
    turnArrow(geometry, arm, at, laneMiddle(kind), w, ARROW_LENGTH, 0.1 * w, TURN_ARROW_COLOR, 0);
  }
}

/**
 * 入ってくる車から見て右へ曲がる矢印。`at` は交差点の側の端の、交差点の中心からの距離、`side` は真ん中の、
 * 入ってくる車の側へのずれ、`width` と `length` は矢印の収まる大きさである。
 */
function turnArrow(
  geometry: Geometry,
  arm: TurnLaneArm,
  at: number,
  side: number,
  width: number,
  length: number,
  half: number,
  color: Color,
  min: number,
): void {
  const shaft = side + width * 0.2;
  const tip = side - width * 0.36;
  const bend = at + width * 0.3;
  const barb = width * 0.26;
  lineOn(geometry, arm, [at + length, shaft], [bend, shaft], half, color, min);
  lineOn(geometry, arm, [bend, shaft + half], [bend, tip], half, color, min);
  lineOn(geometry, arm, [bend, tip], [bend - barb, tip + barb], half, color, min);
  lineOn(geometry, arm, [bend, tip], [bend + barb, tip + barb], half, color, min);
}

// 道具の印。引いて見ても、腕ごとの帯と、どちらへ曲がるレーンかが分かる大きさ（ピクセル）を下限にする
const MARK_HALF = 0.2;
const MARK_PX = 3;
const MARK_PICKED_EXTRA_PX = 3;
const MARK_ARROW: Color = [1, 1, 1, 1];

const MARK_THIN = 0.5;

/** 道具で変えられる腕の印。右折レーンの所に色の帯を引き、右へ曲がる矢印を載せる。`thin` なら帯を細くする。 */
export function turnLaneMark(
  geometry: Geometry,
  arm: TurnLaneArm,
  color: Color,
  edge: Color | null,
  thin = false,
): void {
  const [near, far] = [arm.stop, arm.start];
  const size = thin && edge === null ? MARK_THIN : 1;
  if (edge !== null) {
    const pad = 0.08;
    lineOn(
      geometry,
      arm,
      [near - pad, MARK_HALF],
      [far + pad, MARK_HALF],
      MARK_HALF + pad,
      edge,
      MARK_PX + MARK_PICKED_EXTRA_PX,
    );
  }
  const [half, px] = [MARK_HALF * size, MARK_PX * size];
  lineOn(geometry, arm, [near, MARK_HALF], [far, MARK_HALF], half, color, px);
  if (size === 1) {
    turnArrow(geometry, arm, near + 0.15, MARK_HALF, 0.36, 0.9, 0.045, MARK_ARROW, 0.6);
  }
}

/** 点 `at` から、腕の印の帯の真ん中の線までの距離（マス）。 */
function distance(arm: TurnLaneArm, at: { x: number; y: number }): number {
  const [a, b] = [pointOn(arm, arm.stop, MARK_HALF), pointOn(arm, arm.start, MARK_HALF)];
  const [dx, dy] = [b.x - a.x, b.y - a.y];
  const t = ((at.x - a.x) * dx + (at.y - a.y) * dy) / (dx * dx + dy * dy || 1);
  const k = Math.min(1, Math.max(0, t));
  return Math.hypot(a.x + dx * k - at.x, a.y + dy * k - at.y);
}

/**
 * 点 `at` に近い、道具で変えられる腕の番号。足す道具（`on` が true）なら右折レーンのない腕、なくす道具ならある腕から、
 * 印の帯が `reach` マスより近いもののうち、いちばん近いものを選ぶ。なければ null を返す。
 */
export function pickTurnLane(
  arms: readonly TurnLaneArm[],
  at: { x: number; y: number },
  on: boolean,
  reach: number,
): number | null {
  let best: number | null = null;
  let bestDistance = reach;
  for (const [i, arm] of arms.entries()) {
    const d = arm.built === on ? Number.POSITIVE_INFINITY : distance(arm, at);
    if (d < bestDistance) {
      best = i;
      bestDistance = d;
    }
  }
  return best;
}

/** 腕に右折レーンを足すか（`on` が true）、なくす。 */
export function turnLaneCommand(arm: TurnLaneArm, on: boolean): CommandMessage {
  return { kind: "SetTurnLane", x: arm.x, y: arm.y, dx: arm.dx, dy: arm.dy, on };
}
