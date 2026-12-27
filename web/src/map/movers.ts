// 三重バッファの移動体の枠を読み、WebGL2 で描く。歩く人は紫の丸、車とトラックとバスは向きに沿った小さな車の形にする。
// 移動体の座標は枠の基準のチャンクの原点からのマスの数なので、カメラからの相対は基準の原点だけを
// CPU で求めて渡す。遠くの座標でも f32 の桁が足りるようにするためで、道路の描き方と同じである。

import { CHUNK_SIDE, type MoverArea } from "../protocol/messages.ts";
import { layout, type SnapshotHeader } from "../protocol/snapshot.ts";
import type { Camera, ChunkRange, Viewport } from "./camera.ts";
import { SIDEWALK_WIDTH } from "./lanes.ts";
import { LINE_COLORS } from "./lines.ts";
import {
  CAR_COLORS,
  CLOTHES_COLORS,
  HAIR_COLORS,
  MISSED_COLOR,
  WALKER_COLOR,
} from "./mover-colors.ts";
import { MoverInterpolator, type MoverPaths } from "./mover-interpolation.ts";
import { hex, hexRgb, type Rgb } from "./palette.ts";
import { PARKED_CAR_WORDS, type ParkedCars } from "./parked.ts";
import { showsMovers, stageWeights } from "./stages.ts";

/** 種類の番号。chizu-wasm の movers::KIND_WALK などと同じ。 */
export const KIND_WALK = 1;
export const KIND_CAR = 2;
/** 物流のトラック。3 は列車の種類の番号なので空ける。 */
export const KIND_TRUCK = 4;
/** 宅配の車。 */
export const KIND_VAN = 5;

/** 駐車場に停まっている車。画面の中だけで使う番号で、走る車と同じ形に描き、灯火だけを消す。 */
const KIND_PARKED = 6;

/** 満員の列車に乗り損ねて、ホームに残っている人。画面の中だけで使う番号で、歩く人と同じ形を赤で描く。 */
export const KIND_MISSED = 7;

/** 路線バス。路線の色の番号（0〜7）を足した番号で届く。 */
export const KIND_BUS = 16;

/** 止まっている移動体に立てる、種類の番号の印。画面の中だけで使う。車は制動灯を点け、人は足をそろえる。 */
export const STILL_BIT = 0x8000;

const glslVec3 = ([r, g, b]: readonly number[]) => `vec3(${r}, ${g}, ${b})`;

/** 車の影。`#3c4043` の 25% を、右下へ画面で 1px ずらす。細部の段でだけ描く。 */
export const CAR_SHADOW_COLOR = hex("#3c4043", 0.25);
const SHADOW_RGB = CAR_SHADOW_COLOR.slice(0, 3);
const SHADOW_SHIFT_PX = 1;
// 車の四角の外に描く、影とぼかしの分の余白（ピクセル）
const CAR_MARGIN_PX = "2.0";

// 車の窓と屋根の位置。車の四角の中の座標（前後と左右に -1〜1、x の正が進む向き）で書く。
// 前の窓を後ろの窓より広くして、どちらへ進むかを示す
export const CAR_FRONT_WINDOW = [0.14, 0.46] as const;
export const CAR_REAR_WINDOW = [-0.76, -0.56] as const;
/** 窓の半分の幅。前の窓は、屋根の側がこの幅で、鼻先の側へ広がる。 */
const CAR_WINDOW_SIDE = 0.66;
/** 屋根を白へ寄せる割合。 */
const CAR_ROOF_LIGHTEN = 0.16;
/** 車、バス、電車の窓。 */
export const GLASS_COLOR = hexRgb("#2f3b48");
export const HEADLIGHT_COLOR = hexRgb("#ffdf7a");
/** 尾灯と、止まっているあいだの制動灯。 */
export const TAIL_COLOR = hexRgb("#8e1b16");
export const BRAKE_COLOR = hexRgb("#ff2a1f");
// トラックの、運転席と荷台のあいだのすきま
const TRUCK_GAP = [0.42, 0.52] as const;
// 車の角の半径。車の幅の半分に対する割合
const CAR_CORNER = "0.7";

// 細部の段の、人の肩の楕円の半径（進む向き、横）と、頭の丸の半径。人の四角の中の座標で書く
export const WALKER_SHOULDER = [0.56, 1.0] as const;
export const WALKER_HEAD = 0.5;
/** 細部の段の、人の大きさの半分（マス）。形が見分けられるよう、歩道の幅の半分より少し大きくする。 */
const WALKER_FINE_HALF = 0.052;
/** 歩く人が 2 歩で進む距離（マス）。基準のチャンクが変わっても歩調がずれないよう、チャンクの 1 辺を割り切る長さにする。 */
const WALKER_STRIDE = 0.5;
// 足が前後に出る分、人の四角を広げる倍率
const WALKER_QUAD = "1.35";

const glslColors = (name: string, colors: readonly Rgb[]) =>
  `const vec3 ${name}[${colors.length}] = vec3[${colors.length}](\n  ${colors.map(glslVec3).join(",\n  ")}\n);`;

const VERTEX = `#version 300 es
in vec2 a_corner;
in vec2 a_pos;
in uint a_heading_kind;
in uint a_id;
uniform vec2 u_offset;
uniform float u_zoom;
uniform vec2 u_viewport;
uniform float u_fine;
// 0 でなければ、どの移動体もこの種類とみなす
uniform uint u_kind;
// v_local は、移動体の中心からの、進む向きと横の向きの画面のピクセル。v_shadow は、影のずれ（右下へ
// ${SHADOW_SHIFT_PX}px）を同じ向きで表したもの
out vec2 v_local;
flat out vec2 v_shadow;
flat out vec2 v_half_px;
flat out uint v_kind;
flat out vec3 v_color;
// 止まっていれば 1
flat out float v_still;
// 人の髪の色と、前後に出した足の位置（-1〜1）
flat out vec3 v_hair;
flat out float v_step;
${glslColors(
  "BUS",
  LINE_COLORS.map((c) => hexRgb(c)),
)}
${glslColors("CAR", CAR_COLORS)}
${glslColors("CLOTHES", CLOTHES_COLORS)}
${glslColors("HAIR", HAIR_COLORS)}
void main() {
  uint raw = u_kind != 0u ? u_kind : a_heading_kind >> 16u;
  uint kind = raw & ${STILL_BIT - 1}u;
  v_still = (raw & ${STILL_BIT}u) != 0u ? 1.0 : 0.0;
  float angle = float(a_heading_kind & 0xffffu) * (6.2831853 / 65536.0);
  vec2 along = vec2(cos(angle), sin(angle));
  vec2 across = vec2(-along.y, along.x);
  // 半分の大きさ（マス）。1 マスは 8m。車はいちばん狭い車線（大きい道路の 1.1m）に収まる幅にし、
  // 長さは幅の 3 倍ほどにして、車線の線と見分けられる形にする。人は、中核が置く歩道の中心から
  // 歩道の幅（0.08 マス）に収まる丸にし、車道やマスの外にはみ出さないようにする。
  // 縮小しても形が分かるよう、画面のピクセルの下限を置く
  // トラックは車の 1.6 倍、宅配の車は 1.15 倍の長さにする
  // バスはいちばん長く、少し広くして、遠目でも車と見分けられるようにする
  bool bus = kind >= ${KIND_BUS}u;
  bool missed = kind == ${KIND_MISSED}u;
  bool car = kind != ${KIND_WALK}u && !missed;
  vec2 half_px = car
    ? (bus
      ? max(vec2(0.42, 0.085) * u_zoom, vec2(4.5, 1.5))
      : kind == ${KIND_TRUCK}u
      ? max(vec2(0.32, 0.068) * u_zoom, vec2(3.0, 1.0))
      : kind == ${KIND_VAN}u
      ? max(vec2(0.23, 0.068) * u_zoom, vec2(2.0, 1.0))
      : max(vec2(0.2, 0.065) * u_zoom, vec2(2.0, 1.0)))
    : vec2(max(mix(${SIDEWALK_WIDTH / 2}, ${WALKER_FINE_HALF}, u_fine) * u_zoom, 1.5));
  // 縁のぼかしと影を同じ四角の中で描くので、四角をその分だけ広げる
  vec2 quad = car
    ? half_px + (u_fine > 0.0 ? ${CAR_MARGIN_PX} : 0.5)
    : half_px * (u_fine > 0.0 ? ${WALKER_QUAD} : 1.0) + 0.5;
  vec2 local = a_corner * quad;
  // 停止線は車の長さで決まるので、トラックの前の端も車の前の端に合わせ、長い分は後ろへ延ばす
  float back = bus || kind == ${KIND_TRUCK}u || kind == ${KIND_VAN}u ? half_px.x - max(0.2 * u_zoom, 2.0) : 0.0;
  vec2 p = a_pos * u_zoom + u_offset + along * (local.x - back) + across * local.y;
  p /= u_viewport * 0.5;
  gl_Position = vec4(p.x, -p.y, 0.0, 1.0);
  v_local = local;
  v_shadow = vec2(dot(vec2(${SHADOW_SHIFT_PX}.0), along), dot(vec2(${SHADOW_SHIFT_PX}.0), across));
  v_half_px = half_px;
  v_kind = kind;
  // mover-colors.ts の carColorIndex と同じ計算で、ID から車の色を選ぶ
  uint h = a_id * 0x9e3779b1u;
  h = (h ^ (h >> 16u)) * 0x85ebca6bu;
  h ^= h >> 13u;
  // 人は、丸で描くあいだはどの人も同じ色にし、人の形が見える細部の段で服の色を分ける
  v_color = bus
    ? BUS[(kind - ${KIND_BUS}u) % ${LINE_COLORS.length}u]
    : car
    ? CAR[h % ${CAR_COLORS.length}u]
    : missed
    ? ${glslVec3(MISSED_COLOR)}
    : mix(${glslVec3(WALKER_COLOR)}, CLOTHES[h % ${CLOTHES_COLORS.length}u], u_fine);
  v_hair = HAIR[(h >> 8u) % ${HAIR_COLORS.length}u];
  // 足は、時刻でなく進んだ距離で動かす。ゲームを止めれば足も止まる
  v_step = (1.0 - v_still) * sin(dot(a_pos, along) * ${6.2831853 / WALKER_STRIDE} + float(h & 7u));
}`;

// 車は、丸い角の車体に、暗い窓、前の灯火、尾灯を描いて、どちらへ進むかを形で示す。止まっている車は制動灯が
// 明るくなるので、詰まっている所が赤い灯の列で分かる。窓と灯火は、画面で描ける大きさのときだけ描く。
// 人は、引いているあいだは白い縁の丸にし、細部の段（u_fine）で、足、肩、手、頭の形に移す。
// 影のために描く回を分けると、ソフトウェアの描画で 1 フレームが数 ms 重くなるので、同じ回で描く
const FRAGMENT = `#version 300 es
precision mediump float;
in vec2 v_local;
flat in vec2 v_shadow;
flat in vec2 v_half_px;
flat in uint v_kind;
flat in vec3 v_color;
flat in float v_still;
flat in vec3 v_hair;
flat in float v_step;
uniform float u_alpha;
// 画面の 1 画素の大きさ（CSS のピクセル）。縁をこの幅でぼかす
uniform float u_pixel;
// 頂点のシェーダーと同じ精度にそろえる（そろえないと、つなぐときに断られる）
uniform highp float u_fine;
out vec4 color;
const vec3 GLASS = ${glslVec3(GLASS_COLOR)};
float roundedBox(vec2 p, vec2 half_px) {
  float r = ${CAR_CORNER} * half_px.y;
  vec2 q = abs(p) - half_px + r;
  return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}
bool within(float v, float a, float b) {
  return v > a && v < b;
}
// 車体の中の点の色。k は車の四角の中の座標（-1〜1）
vec3 carBody(vec2 k, vec3 c) {
  float side = abs(k.y);
  if (within(k.x, ${CAR_FRONT_WINDOW[0]}, ${CAR_FRONT_WINDOW[1]})) {
    // 前の窓は、鼻先へ向かって広がる台形
    return side < ${CAR_WINDOW_SIDE} + 0.5 * (k.x - ${CAR_FRONT_WINDOW[0]}) ? GLASS : c;
  }
  if (within(k.x, ${CAR_REAR_WINDOW[0]}, ${CAR_REAR_WINDOW[1]})) {
    return side < ${CAR_WINDOW_SIDE} ? GLASS : c;
  }
  if (within(k.x, ${CAR_REAR_WINDOW[1]}, ${CAR_FRONT_WINDOW[0]})) {
    // 屋根の両脇に、横の窓を細く見せる
    return side > ${CAR_WINDOW_SIDE} && side < 0.82
      ? mix(c, GLASS, u_fine)
      : mix(c, vec3(1.0), ${CAR_ROOF_LIGHTEN} * u_fine);
  }
  return c;
}
vec3 truckBody(vec2 k, vec3 c, bool van) {
  if (within(k.x, 0.68, 0.86) && abs(k.y) < 0.78) {
    return GLASS;
  }
  if (k.x > ${TRUCK_GAP[1]}) {
    return c;
  }
  if (k.x > ${TRUCK_GAP[0]}) {
    return van ? c : GLASS;
  }
  // 荷台は、車の色を残した明るい箱
  return mix(c, vec3(1.0), van ? 0.5 : 0.7);
}
vec3 busBody(vec2 k, vec3 c) {
  float side = abs(k.y);
  if (within(k.x, 0.82, 0.94) && side < 0.8) {
    return GLASS;
  }
  // 白い屋根の両脇に路線の色を残す
  if (within(k.x, -0.88, 0.72) && side < 0.55) {
    bool unit = side < 0.3 && (within(k.x, -0.62, -0.3) || within(k.x, 0.12, 0.44));
    return mix(vec3(1.0), vec3(0.78, 0.81, 0.84), unit ? u_fine : 0.0);
  }
  return c;
}
vec4 vehicle() {
  // 角丸の長方形の縁までの距離（画面のピクセル）。内側で負になる
  float sd = roundedBox(v_local, v_half_px);
  float cover = clamp(0.5 - sd / u_pixel, 0.0, 1.0);
  float shade = u_fine > 0.0 && cover < 1.0
    ? ${CAR_SHADOW_COLOR[3]} * u_fine * clamp(0.5 - 0.5 * roundedBox(v_local - v_shadow, v_half_px), 0.0, 1.0)
    : 0.0;
  float alpha = cover + shade * (1.0 - cover);
  if (alpha <= 0.0) {
    discard;
  }
  vec3 c = v_color;
  vec2 k = v_local / v_half_px;
  bool bus = v_kind >= ${KIND_BUS}u;
  if (v_half_px.y >= 1.3) {
    vec3 body = bus
      ? (v_half_px.y >= 2.0 ? busBody(k, c) : c)
      : v_kind == ${KIND_CAR}u || v_kind == ${KIND_PARKED}u
      ? carBody(k, c)
      : truckBody(k, c, v_kind == ${KIND_VAN}u);
    // 縁を少し暗くして、明るい道路から浮かせる
    float rim = v_half_px.y >= 2.0 ? 0.3 * clamp(sd + 1.25, 0.0, 1.0) : 0.0;
    c = body * (1.0 - rim);
  }
  // 灯火。明るい道路に溶けて角が欠けて見えないよう、車体の縁を残して内側に置く。長さは車の大きさによらず、幅の割合で決める
  float end = (v_half_px.x - abs(v_local.x)) / v_half_px.y;
  bool lamp = abs(k.y) > 0.34 && abs(k.y) < 0.9;
  if (v_local.x < 0.0) {
    if (v_still > 0.5 && end < 0.5) {
      c = ${glslVec3(BRAKE_COLOR)};
    } else if (lamp && end > 0.1 && end < 0.34) {
      c = mix(c, ${glslVec3(TAIL_COLOR)}, u_fine);
    }
  } else if (lamp && end > 0.12 && end < 0.42) {
    c = mix(c, v_kind == ${KIND_PARKED}u ? mix(c, vec3(1.0), 0.6) : ${glslVec3(HEADLIGHT_COLOR)}, u_fine);
  }
  return vec4(mix(${glslVec3(SHADOW_RGB)}, c, cover / alpha), alpha);
}
// 楕円の縁までのおよその距離（ピクセル）
float ellipse(vec2 p, vec2 radius) {
  return (length(p / radius) - 1.0) * min(radius.x, radius.y);
}
void over(inout vec4 under, vec3 top, float sd) {
  float a = clamp(0.5 - sd / u_pixel, 0.0, 1.0);
  under = vec4(mix(under.rgb, top, a), max(under.a, a));
}
vec4 walker() {
  float r = v_half_px.x;
  float d = length(v_local);
  float cover = clamp(0.5 - (d - r) / u_pixel, 0.0, 1.0);
  vec4 coarse = vec4(r >= 2.0 && r - d < 1.0 ? vec3(1.0) : v_color, cover);
  if (u_fine <= 0.0) {
    return coarse;
  }
  float s = v_local.y < 0.0 ? 1.0 : -1.0;
  vec2 q = vec2(v_local.x, abs(v_local.y)) / r;
  vec2 shoulder = vec2(${WALKER_SHOULDER[0]}, ${WALKER_SHOULDER[1]});
  // 足もとの影、足、手、肩、頭の順に重ねる。足と手は左右で逆に振る
  vec4 fine = vec4(${glslVec3(SHADOW_RGB)}, 0.3 * clamp(1.0 - ellipse(v_local - v_shadow, shoulder * r), 0.0, 1.0));
  over(fine, vec3(0.2, 0.22, 0.27), ellipse(q - vec2(0.1 + 0.62 * s * v_step, 0.38), vec2(0.42, 0.24)) * r);
  over(fine, vec3(0.91, 0.7, 0.55), ellipse(q - vec2(0.1 - 0.5 * s * v_step, 0.86), vec2(0.26, 0.2)) * r);
  over(fine, v_color, ellipse(q, shoulder) * r);
  over(fine, v_hair, (length(q) - ${WALKER_HEAD}) * r);
  float a = mix(coarse.a, fine.a, u_fine);
  return vec4(mix(coarse.rgb * coarse.a, fine.rgb * fine.a, u_fine) / max(a, 1e-3), a);
}
void main() {
  vec4 c = v_kind == ${KIND_WALK}u || v_kind == ${KIND_MISSED}u ? walker() : vehicle();
  if (c.a <= 0.0) {
    discard;
  }
  color = vec4(c.rgb, c.a * u_alpha);
}`;

export class MoverLayer {
  readonly #gl: WebGL2RenderingContext;
  readonly #program: WebGLProgram;
  readonly #vao: WebGLVertexArrayObject;
  readonly #instances: WebGLBuffer;
  readonly #parked: WebGLBuffer;
  readonly #parkedVao: WebGLVertexArrayObject;
  #parkedCount = 0;
  #parkedOrigin = { x: 0, y: 0 };
  readonly #crowd: WebGLBuffer;
  readonly #crowdVao: WebGLVertexArrayObject;
  #crowdCount = 0;
  #crowdOrigin = { x: 0, y: 0 };
  readonly #u: Record<
    "offset" | "zoom" | "viewport" | "alpha" | "fine" | "pixel" | "kind",
    WebGLUniformLocation | null
  >;
  // WebGL に SharedArrayBuffer を直に渡せないブラウザがあるので、枠の中身をここに写してから送る
  readonly #copy = new Uint32Array(layout.maxMovers * layout.moverWords);
  readonly #floats = new Float32Array(this.#copy.buffer);
  readonly #interpolator = new MoverInterpolator();
  /** 描いたすべての枠で、道筋に沿って補間した移動体と、届いている道筋を指す移動体の延べ数。test:wasm が読む。 */
  get alongPaths(): { along: number; routed: number } {
    return { along: this.#interpolator.along, routed: this.#interpolator.routed };
  }
  /** 最後に描いた枠の、最初の移動体のワールド座標（マス）。test:wasm が位置の変化を見るのに使う。 */
  first: { x: number; y: number } | null = null;
  /** 最後に描いた枠の、種類ごとの最初の移動体のワールド座標（マス）。test:wasm が画素を見るのに使う。 */
  firstOf: Map<number, { x: number; y: number }> = new Map();

  constructor(
    gl: WebGL2RenderingContext,
    link: (vertex: string, fragment: string) => WebGLProgram,
  ) {
    this.#gl = gl;
    this.#program = link(VERTEX, FRAGMENT);
    const program = this.#program;
    this.#u = {
      offset: gl.getUniformLocation(program, "u_offset"),
      zoom: gl.getUniformLocation(program, "u_zoom"),
      viewport: gl.getUniformLocation(program, "u_viewport"),
      alpha: gl.getUniformLocation(program, "u_alpha"),
      fine: gl.getUniformLocation(program, "u_fine"),
      pixel: gl.getUniformLocation(program, "u_pixel"),
      kind: gl.getUniformLocation(program, "u_kind"),
    };
    const corners = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, corners);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
    this.#instances = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, this.#instances);
    gl.bufferData(gl.ARRAY_BUFFER, this.#copy.byteLength, gl.DYNAMIC_DRAW);
    this.#vao = this.#instanceArray(corners, this.#instances, layout.moverWords, layout.mover);
    this.#parked = gl.createBuffer();
    const placed = { x: 0, headingKind: 2, id: 3 };
    this.#parkedVao = this.#instanceArray(corners, this.#parked, PARKED_CAR_WORDS, placed);
    this.#crowd = gl.createBuffer();
    this.#crowdVao = this.#instanceArray(corners, this.#crowd, PARKED_CAR_WORDS, placed);
  }

  /** 1 体が `stride` 語の並びを、四角 1 つずつに読む頂点の配列を作る。`at` は、その中の語の位置。 */
  #instanceArray(
    corners: WebGLBuffer,
    instances: WebGLBuffer,
    stride: number,
    at: { x: number; headingKind: number; id: number },
  ): WebGLVertexArrayObject {
    const gl = this.#gl;
    const program = this.#program;
    const vao = gl.createVertexArray();
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, corners);
    const corner = gl.getAttribLocation(program, "a_corner");
    gl.enableVertexAttribArray(corner);
    gl.vertexAttribPointer(corner, 2, gl.FLOAT, false, 0, 0);
    gl.bindBuffer(gl.ARRAY_BUFFER, instances);
    const pos = gl.getAttribLocation(program, "a_pos");
    gl.enableVertexAttribArray(pos);
    gl.vertexAttribPointer(pos, 2, gl.FLOAT, false, stride * 4, at.x * 4);
    gl.vertexAttribDivisor(pos, 1);
    const headingKind = gl.getAttribLocation(program, "a_heading_kind");
    gl.enableVertexAttribArray(headingKind);
    gl.vertexAttribIPointer(headingKind, 1, gl.UNSIGNED_INT, stride * 4, at.headingKind * 4);
    gl.vertexAttribDivisor(headingKind, 1);
    const id = gl.getAttribLocation(program, "a_id");
    gl.enableVertexAttribArray(id);
    gl.vertexAttribIPointer(id, 1, gl.UNSIGNED_INT, stride * 4, at.id * 4);
    gl.vertexAttribDivisor(id, 1);
    gl.bindVertexArray(null);
    return vao;
  }

  /** 停まっている車（parked.ts）を差し替える。 */
  setParked(cars: ParkedCars): void {
    const gl = this.#gl;
    gl.bindBuffer(gl.ARRAY_BUFFER, this.#parked);
    gl.bufferData(gl.ARRAY_BUFFER, cars.words, gl.DYNAMIC_DRAW);
    this.#parkedCount = cars.count;
    this.#parkedOrigin = cars.origin;
  }

  /** 停まっている車を、走る車と同じ形、同じ倍率で描く。 */
  drawParked(camera: Camera, viewport: Viewport): void {
    if (showsMovers(camera.zoom) && this.#parkedCount > 0) {
      this.#drawInstances(
        this.#parkedVao,
        this.#parkedCount,
        this.#parkedOrigin,
        KIND_PARKED,
        camera,
        viewport,
      );
    }
  }

  /** ホームで待つ人（platform-crowd.ts）を差し替える。 */
  setCrowd(people: ParkedCars): void {
    const gl = this.#gl;
    gl.bindBuffer(gl.ARRAY_BUFFER, this.#crowd);
    gl.bufferData(gl.ARRAY_BUFFER, people.words, gl.DYNAMIC_DRAW);
    this.#crowdCount = people.count;
    this.#crowdOrigin = people.origin;
  }

  /** ホームで待つ人を、歩く人と同じ形、同じ倍率で描く。列車に乗る人が車体の下に隠れるよう、列車より先に描く。 */
  drawCrowd(camera: Camera, viewport: Viewport): number {
    if (!showsMovers(camera.zoom) || this.#crowdCount === 0) {
      return 0;
    }
    this.#drawInstances(this.#crowdVao, this.#crowdCount, this.#crowdOrigin, 0, camera, viewport);
    return this.#crowdCount;
  }

  /** `kind` が 0 なら、種類は 1 体ごとの語から読む。 */
  #drawInstances(
    vao: WebGLVertexArrayObject,
    count: number,
    origin: { x: number; y: number },
    kind: number,
    camera: Camera,
    viewport: Viewport,
  ): void {
    const gl = this.#gl;
    const weights = stageWeights(camera.zoom);
    gl.useProgram(this.#program);
    gl.uniform1f(this.#u.zoom, camera.zoom);
    gl.uniform2f(this.#u.viewport, viewport.width, viewport.height);
    gl.uniform2f(
      this.#u.offset,
      (origin.x - camera.x) * camera.zoom,
      (origin.y - camera.y) * camera.zoom,
    );
    gl.uniform1f(this.#u.fine, weights.fine);
    gl.uniform1f(this.#u.alpha, weights.movers);
    gl.uniform1f(this.#u.pixel, viewport.width / gl.drawingBufferWidth);
    gl.uniform1ui(this.#u.kind, kind);
    gl.enable(gl.BLEND);
    // 色だけを重ね、フレームバッファのアルファは 1 のまま保つ（キャンバスがページの背景と混ざって白く飛ばないように）
    gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ZERO, gl.ONE);
    gl.bindVertexArray(vao);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, count);
    gl.bindVertexArray(null);
    gl.disable(gl.BLEND);
  }

  /**
   * 枠の移動体を描き、描いた数を返す。寄りの段より引いているときは描かない。
   * 寄りの段に入るあいだ（stages.ts の MOVER_BAND）は、薄く出す。
   * 位置は前の tick と今の tick のあいだを、時刻 `now`（ミリ秒）に合わせて補間する。車は `paths` の道筋に沿わせる。
   */
  draw(
    camera: Camera,
    viewport: Viewport,
    header: SnapshotHeader,
    words: Uint32Array,
    now: number,
    paths?: MoverPaths,
  ): number {
    const count = Math.min(header.moverCount, Math.floor(words.length / layout.moverWords));
    this.firstOf.clear();
    if (!showsMovers(camera.zoom) || count === 0) {
      this.first = null;
      return 0;
    }
    const gl = this.#gl;
    const used = count * layout.moverWords;
    this.#copy.set(words.subarray(0, used));
    this.#interpolator.apply(
      {
        tick: header.tick,
        speed: header.speed,
        paused: header.paused,
        baseCx: header.baseCx,
        baseCy: header.baseCy,
        count,
        words: this.#copy,
        floats: this.#floats,
      },
      now,
      this.#floats,
      paths,
    );
    const at = (i: number) => ({
      x: header.baseCx * CHUNK_SIDE + (this.#floats[i * layout.moverWords + layout.mover.x] ?? 0),
      y: header.baseCy * CHUNK_SIDE + (this.#floats[i * layout.moverWords + layout.mover.y] ?? 0),
    });
    this.first = at(0);
    for (
      let i = 0;
      i < count && !(this.firstOf.has(KIND_WALK) && this.firstOf.has(KIND_CAR));
      i++
    ) {
      const kind = (this.#copy[i * layout.moverWords + layout.mover.headingKind] ?? 0) >>> 16;
      if (!this.firstOf.has(kind)) {
        this.firstOf.set(kind, at(i));
      }
    }
    for (let i = 0; i < count; i++) {
      if (this.#interpolator.isStill(i)) {
        const at = i * layout.moverWords + layout.mover.headingKind;
        this.#copy[at] = (this.#copy[at] ?? 0) | (STILL_BIT << 16);
      }
    }
    gl.bindBuffer(gl.ARRAY_BUFFER, this.#instances);
    gl.bufferSubData(gl.ARRAY_BUFFER, 0, this.#copy, 0, used);
    const origin = { x: header.baseCx * CHUNK_SIDE, y: header.baseCy * CHUNK_SIDE };
    this.#drawInstances(this.#vao, count, origin, 0, camera, viewport);
    return count;
  }
}

/** 移動体を求めるマスの範囲。見えているチャンクの範囲をマスに直す。寄りの段より引いているときは null。 */
export function moverArea(range: ChunkRange, zoom: number): MoverArea | null {
  if (!showsMovers(zoom)) {
    return null;
  }
  return {
    minX: range.minCx * CHUNK_SIDE,
    minY: range.minCy * CHUNK_SIDE,
    maxX: (range.maxCx + 1) * CHUNK_SIDE - 1,
    maxY: (range.maxCy + 1) * CHUNK_SIDE - 1,
  };
}
