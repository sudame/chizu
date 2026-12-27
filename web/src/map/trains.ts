// 三重バッファの列車の車両の欄を読み、WebGL2 で描く（docs/map-style.md の「移動体」の列車）。
// 車両は移動体と同じ語の並びで届く。座標は枠の車両の基準のチャンクの原点からのマスの数で、
// 補間は移動体と同じ MoverInterpolator に任せる（車両ごとに、前の tick と今の tick のあいだを、路線の道筋に沿って動かす）。
//
// 段ごとの見せ方：
// - 引き：編成ごとに 1 つの点（路線の色の丸に白い縁）
// - 標準：1 両ずつの角丸の長方形（20m × 2.9m）を路線の色で
// - 寄り：白い屋根（混むほど路線の色で埋まる）、両端の運転席の窓と丸い鼻先、両のあいだの幌
// - 細部：屋根の冷房の箱、前の灯火と尾灯、影
// 点と 4 両の形は、倍率 3〜5 のあいだで入れ替える（stages.ts の TRAIN_BAND）。

import { CHUNK_SIDE } from "../protocol/messages.ts";
import { layout, type SnapshotHeader } from "../protocol/snapshot.ts";
import type { Camera, Viewport } from "./camera.ts";
import { LINE_COLORS } from "./lines.ts";
import { MoverInterpolator, type TrainPaths } from "./mover-interpolation.ts";
import { BRAKE_COLOR, GLASS_COLOR, HEADLIGHT_COLOR } from "./movers.ts";
import { hexRgb } from "./palette.ts";
import { stageWeights } from "./stages.ts";

/** 種類の番号。chizu-wasm の trains::KIND_TRAIN と同じ。種類の上位 16 ビットの下位 2 ビットが種類で、残りが路線の色の番号。 */
export const KIND_TRAIN = 3;
/**
 * 混み具合の段階（0〜3）を置く位置。種類の上位 16 ビットのうち、路線の色の番号（3 ビット）の上の 2 ビットである。
 * chizu-wasm の trains::LOAD_SHIFT と同じ。屋根の色が段階とともに路線の色へ寄る（空いた列車は白く、混んだ列車は濃い屋根）。
 */
export const LOAD_SHIFT = 5;
/** 高架か坂の上にいる車両の印。種類の上位 16 ビットの中の位置で、chizu-wasm の trains::HIGH_TRAIN と同じ。 */
export const HIGH_TRAIN = 1 << 7;

/** 1 編成の両数。chizu-wasm の trains::CARS_PER_TRAIN と同じ。 */
export const CARS_PER_TRAIN = 4;

/** 1 両の描く大きさの半分（マス）。20m の車両の長さから、両のあいだに隙間を作る分だけ短くする。幅は 2.9m。 */
export const CAR_HALF = [1.18, 0.18] as const;
/** 画面の半分の大きさの下限（ピクセル）。 */
const CAR_MIN_PX = [2, 1.2] as const;
/** 引きの点の半径（ピクセル）。 */
export const DOT_RADIUS_PX = 3.2;
/** 屋根の白い面（車両の四角の中の座標で、-1〜1。x の正が進む向き）。両脇に路線の色を残す。 */
const ROOF = [0.88, 0.48] as const;
/** 運転席のある端で、屋根の面が終わる所と、窓。 */
const CAB_ROOF_END = "0.74";
const CAB_WINDOW = [0.83, 0.93, 0.74] as const;
/** 混み具合の段階 3 で、屋根の白を路線の色へ寄せる割合。 */
const LOAD_DARKEN = "0.72";
/** 両のあいだの幌が、車体の端から出る長さ（マス）。隣の両の幌とちょうど会う。 */
const GANGWAY = 0.075;

const glslVec3 = ([r, g, b]: readonly number[]) => `vec3(${r}, ${g}, ${b})`;

const VERTEX = `#version 300 es
in vec2 a_corner;
in vec2 a_pos;
in uint a_heading_kind;
in uint a_id;
uniform vec2 u_offset;
uniform float u_zoom;
uniform vec2 u_viewport;
uniform float u_dot;
uniform float u_level;
out vec2 v_local;
flat out vec2 v_half_px;
flat out vec2 v_shadow;
flat out vec3 v_color;
flat out float v_car;
flat out float v_load;
const vec3 LINE[${LINE_COLORS.length}] = vec3[${LINE_COLORS.length}](
  ${LINE_COLORS.map((c) => glslVec3(hexRgb(c))).join(",\n  ")}
);
void main() {
  uint raw = a_heading_kind >> 16u;
  uint color = (raw >> 2u) & 7u;
  uint load = (raw >> ${LOAD_SHIFT}u) & 3u;
  uint car = a_id & 3u;
  bool high = (raw & ${HIGH_TRAIN}u) != 0u;
  // 点は編成ごとに 1 つ（前から 2 両目）だけ描く。ほかの車両と、いま描く高さでない車両は画面の外へ追い出す
  if ((u_dot > 0.5 && car != 1u) || (u_level > 0.5 && high != (u_level > 1.5))) {
    gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
    v_local = vec2(0.0);
    v_half_px = vec2(1.0);
    v_shadow = vec2(0.0);
    v_color = vec3(0.0);
    v_car = 0.0;
    v_load = 0.0;
    return;
  }
  float angle = float(a_heading_kind & 0xffffu) * (6.2831853 / 65536.0);
  vec2 along = vec2(cos(angle), sin(angle));
  vec2 across = vec2(-along.y, along.x);
  vec2 half_px = u_dot > 0.5
    ? vec2(${DOT_RADIUS_PX})
    : max(vec2(${CAR_HALF[0]}, ${CAR_HALF[1]}) * u_zoom, vec2(${CAR_MIN_PX[0]}, ${CAR_MIN_PX[1]}));
  // 縁のぼかし、影、幌を同じ四角の中で描くので、四角をその分だけ広げる
  vec2 local = a_corner * (half_px + vec2(max(2.0, ${GANGWAY} * u_zoom), 2.0));
  vec2 p = a_pos * u_zoom + u_offset + along * local.x + across * local.y;
  p /= u_viewport * 0.5;
  gl_Position = vec4(p.x, -p.y, 0.0, 1.0);
  v_local = local;
  v_half_px = half_px;
  v_shadow = vec2(dot(vec2(1.0), along), dot(vec2(1.0), across));
  v_color = LINE[color % ${LINE_COLORS.length}u];
  v_car = float(car);
  v_load = float(load);
}`;

// 縁は 1px の暗い線。寄り（u_detail）で屋根と運転席と幌を、細部（u_fine）で冷房の箱と灯火と影を描き足す。
const FRAGMENT = `#version 300 es
precision mediump float;
in vec2 v_local;
flat in vec2 v_half_px;
flat in vec2 v_shadow;
flat in vec3 v_color;
flat in float v_car;
flat in float v_load;
uniform float u_alpha;
uniform float u_detail;
uniform float u_fine;
uniform float u_pixel;
// 頂点のシェーダーと同じ精度にそろえる（そろえないと、つなぐときに断られる）
uniform highp float u_dot;
uniform highp float u_zoom;
out vec4 color;
const vec3 GLASS = ${glslVec3(GLASS_COLOR)};
// 角丸の長方形までの符号つきの距離（ピクセル）
float box(vec2 p, vec2 half_px, float radius) {
  vec2 q = abs(p) - (half_px - radius);
  return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}
void main() {
  vec3 c = v_color;
  if (u_dot > 0.5) {
    float r = length(v_local);
    float edge = clamp(0.5 - (r - v_half_px.x) / u_pixel, 0.0, 1.0);
    if (edge <= 0.0) {
      discard;
    }
    vec3 rim = r > v_half_px.x - 1.2 ? vec3(1.0) : c;
    color = vec4(rim, edge * u_alpha);
    return;
  }
  // 編成の前と後ろの端は、運転席のある丸い鼻先にする。ほかの端は角ばらせ、幌で隣の両につなぐ
  bool front = v_car < 0.5 && v_local.x > 0.0;
  bool rear = v_car > ${CARS_PER_TRAIN - 1}.0 - 0.5 && v_local.x < 0.0;
  bool cab = front || rear;
  float radius = v_half_px.y * mix(0.7, cab ? 1.0 : 0.3, u_detail);
  float dist = box(v_local, v_half_px, radius);
  float body = clamp(0.5 - dist / u_pixel, 0.0, 1.0);
  bool gangway = !cab && u_detail > 0.0 && abs(v_local.y) < 0.6 * v_half_px.y
    && abs(v_local.x) - v_half_px.x < ${GANGWAY} * u_zoom;
  float cover = gangway ? max(body, u_detail) : body;
  float shade = u_fine > 0.0 && cover < 1.0
    ? 0.25 * u_fine * clamp(0.5 - 0.5 * box(v_local - v_shadow, v_half_px, radius), 0.0, 1.0)
    : 0.0;
  float alpha = cover + shade * (1.0 - cover);
  if (alpha <= 0.0) {
    discard;
  }
  vec2 k = v_local / v_half_px;
  float side = abs(k.y);
  float along = abs(k.x);
  if (v_half_px.y >= 2.0) {
    // 屋根は、混んだ列車ほど路線の色で埋まる
    vec3 roof = mix(vec3(1.0), c, ${LOAD_DARKEN} * v_load / 3.0);
    vec3 near = c;
    if (cab && along > ${CAB_WINDOW[0]} && along < ${CAB_WINDOW[1]} && side < ${CAB_WINDOW[2]}) {
      near = GLASS;
    } else if (side < ${ROOF[1]} && along < (cab ? ${CAB_ROOF_END} : ${ROOF[0]})) {
      // 冷房の箱を 1 両に 2 つ
      bool unit = side < 0.3 && along > 0.26 && along < 0.56;
      near = unit ? mix(roof, roof * 0.82, u_fine) : roof;
    }
    if (cab && side > 0.3 && side < 0.72 && along > 0.94) {
      near = mix(near, front ? ${glslVec3(HEADLIGHT_COLOR)} : ${glslVec3(BRAKE_COLOR)}, u_fine);
    }
    c = mix(c, near, u_detail) * (1.0 - 0.3 * clamp(dist + 1.25, 0.0, 1.0));
  }
  if (gangway) {
    c = mix(vec3(0.33, 0.36, 0.4), c, body);
  }
  color = vec4(mix(vec3(0.235, 0.25, 0.263), c, cover / alpha), alpha * u_alpha);
}`;

/** いまの枠の車両の真ん中（マス）。`words` は SnapshotReader の cars が返す並び。 */
export function trainCarTiles(
  header: Pick<SnapshotHeader, "trainBaseCx" | "trainBaseCy">,
  words: Uint32Array,
): { x: number; y: number }[] {
  const floats = new Float32Array(words.buffer, words.byteOffset, words.length);
  return Array.from({ length: words.length / layout.moverWords }, (_, i) => ({
    x: header.trainBaseCx * CHUNK_SIDE + (floats[i * layout.moverWords + layout.mover.x] ?? 0),
    y: header.trainBaseCy * CHUNK_SIDE + (floats[i * layout.moverWords + layout.mover.y] ?? 0),
  }));
}

export class TrainLayer {
  readonly #gl: WebGL2RenderingContext;
  readonly #program: WebGLProgram;
  readonly #vao: WebGLVertexArrayObject;
  readonly #instances: WebGLBuffer;
  readonly #u: Record<
    "offset" | "zoom" | "viewport" | "alpha" | "dot" | "detail" | "fine" | "pixel" | "level",
    WebGLUniformLocation | null
  >;
  // WebGL に SharedArrayBuffer を直に渡せないブラウザがあるので、枠の中身をここに写してから送る
  readonly #copy = new Uint32Array(layout.maxTrainCars * layout.moverWords);
  readonly #floats = new Float32Array(this.#copy.buffer);
  readonly #interpolator = new MoverInterpolator();
  /** 最後に描いた枠の、最初の車両のワールド座標（マス）。test:wasm が位置の変化を見るのに使う。 */
  first: { x: number; y: number } | null = null;
  /** 最後に描いた枠の車両の数。 */
  cars = 0;
  /** 高架の車両を、まだ描いていないか。 */
  #highLeft = false;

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
      dot: gl.getUniformLocation(program, "u_dot"),
      detail: gl.getUniformLocation(program, "u_detail"),
      fine: gl.getUniformLocation(program, "u_fine"),
      pixel: gl.getUniformLocation(program, "u_pixel"),
      level: gl.getUniformLocation(program, "u_level"),
    };
    this.#vao = gl.createVertexArray();
    gl.bindVertexArray(this.#vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
    const corner = gl.getAttribLocation(program, "a_corner");
    gl.enableVertexAttribArray(corner);
    gl.vertexAttribPointer(corner, 2, gl.FLOAT, false, 0, 0);

    this.#instances = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, this.#instances);
    gl.bufferData(gl.ARRAY_BUFFER, this.#copy.byteLength, gl.DYNAMIC_DRAW);
    const stride = layout.moverWords * 4;
    const pos = gl.getAttribLocation(program, "a_pos");
    gl.enableVertexAttribArray(pos);
    gl.vertexAttribPointer(pos, 2, gl.FLOAT, false, stride, layout.mover.x * 4);
    gl.vertexAttribDivisor(pos, 1);
    const headingKind = gl.getAttribLocation(program, "a_heading_kind");
    gl.enableVertexAttribArray(headingKind);
    gl.vertexAttribIPointer(headingKind, 1, gl.UNSIGNED_INT, stride, layout.mover.headingKind * 4);
    gl.vertexAttribDivisor(headingKind, 1);
    const id = gl.getAttribLocation(program, "a_id");
    gl.enableVertexAttribArray(id);
    gl.vertexAttribIPointer(id, 1, gl.UNSIGNED_INT, stride, layout.mover.id * 4);
    gl.vertexAttribDivisor(id, 1);
    gl.bindVertexArray(null);
  }

  /**
   * 枠の車両を描き、描いた車両の数を返す。列車は範囲によらず全部が届くので、画面に入るかは見ない。
   * 位置は前の tick と今の tick のあいだを、時刻 `now`（ミリ秒）に合わせて補間する。
   * `split` なら高架の上の車両を残す。高架を描いたあとで `drawHigh` を呼んで描く。
   */
  draw(
    camera: Camera,
    viewport: Viewport,
    header: SnapshotHeader,
    words: Uint32Array,
    now: number,
    paths?: TrainPaths,
    split = false,
  ): number {
    this.#highLeft = false;
    const count = Math.min(header.trainCarCount, Math.floor(words.length / layout.moverWords));
    this.cars = count;
    if (count === 0) {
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
        baseCx: header.trainBaseCx,
        baseCy: header.trainBaseCy,
        count,
        words: this.#copy,
        floats: this.#floats,
      },
      now,
      this.#floats,
      paths,
    );
    this.first = {
      x: header.trainBaseCx * CHUNK_SIDE + (this.#floats[layout.mover.x] ?? 0),
      y: header.trainBaseCy * CHUNK_SIDE + (this.#floats[layout.mover.y] ?? 0),
    };
    gl.bindBuffer(gl.ARRAY_BUFFER, this.#instances);
    gl.bufferSubData(gl.ARRAY_BUFFER, 0, this.#copy, 0, used);
    gl.useProgram(this.#program);
    gl.uniform1f(this.#u.zoom, camera.zoom);
    gl.uniform2f(this.#u.viewport, viewport.width, viewport.height);
    gl.uniform2f(
      this.#u.offset,
      (header.trainBaseCx * CHUNK_SIDE - camera.x) * camera.zoom,
      (header.trainBaseCy * CHUNK_SIDE - camera.y) * camera.zoom,
    );
    gl.uniform1f(this.#u.pixel, viewport.width / gl.drawingBufferWidth);
    this.#highLeft = split;
    this.#drawLevel(camera, split ? 1 : 0);
    return count;
  }

  /** `draw` で残した、高架の上の車両を描く。 */
  drawHigh(camera: Camera): void {
    if (!this.#highLeft) {
      return;
    }
    this.#highLeft = false;
    this.#gl.useProgram(this.#program);
    this.#drawLevel(camera, 2);
  }

  /** 送ってある車両のうち、`level` が 0 なら全部、1 なら地上、2 なら高架の上のものを描く。 */
  #drawLevel(camera: Camera, level: 0 | 1 | 2): void {
    const gl = this.#gl;
    const weights = stageWeights(camera.zoom);
    gl.uniform1f(this.#u.level, level);
    gl.uniform1f(this.#u.detail, weights.detail);
    gl.uniform1f(this.#u.fine, weights.fine);
    gl.enable(gl.BLEND);
    // 色だけを重ね、フレームバッファのアルファは 1 のまま保つ（キャンバスがページの背景と混ざって白く飛ばないように）
    gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ZERO, gl.ONE);
    gl.bindVertexArray(this.#vao);
    for (const [dot, alpha] of [
      [1, weights.trainDot],
      [0, weights.trains],
    ] as const) {
      if (alpha <= 0) {
        continue;
      }
      gl.uniform1f(this.#u.dot, dot);
      gl.uniform1f(this.#u.alpha, alpha);
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, this.cars);
    }
    gl.bindVertexArray(null);
    gl.disable(gl.BLEND);
  }
}
