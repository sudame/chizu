// WebGL2 でチャンクを描く。チャンクごとに 64×64 の整数テクスチャを 1 枚持ち、1 枚の四角に貼る。
// 位置はカメラからの相対で CPU が求めて渡す。遠くの座標でも f32 の桁が足りるようにするためである。

import {
  CHUNK_SIDE,
  TILE_BUILDING,
  TILE_WATER,
  TILE_ZONABLE,
  TILE_ZONE_SHIFT,
} from "../protocol/messages.ts";
import type { Camera, ChunkRange, Viewport } from "./camera.ts";
import { chunkKey, type StoredChunk } from "./chunk-sync.ts";
import { LayerOverlay, WASH } from "./layers.ts";
import { MoverLayer } from "./movers.ts";
import {
  GROUND_COLOR,
  OUTSIDE_COLOR,
  SHORE_COLOR,
  UNOWNED_COLOR,
  UNOWNED_HATCH_COLOR,
  UNOWNED_SHORE_COLOR,
  UNOWNED_WATER_COLOR,
  WATER_COLOR,
  ZONABLE_COLOR,
  ZONABLE_MIX,
} from "./palette.ts";
import { buildingEdgeColor, RoadLayer, ZONE_COLORS, zoneGroundColor } from "./roads.ts";
import { SHORE_LEVEL, SHORE_SIDE, type Shore, shoreOf } from "./shore.ts";
import { stageWeights } from "./stages.ts";
import { demandColor, demandShare } from "./themes.ts";
import { TrainLayer } from "./trains.ts";

const vec3 = ([r, g, b]: readonly number[]) => `vec3(${r}, ${g}, ${b})`;

// 区画ごとの色を、区画 1〜5 の順に 4 つずつ並べる。地面（roads.ts と共有する）、引きの段の街区の面の
// 建物のないマスと建物のあるマス（濃い）、寄りの段の空き地の模様（建物の縁の色）の順である。
// シェーダーの定数の配列にすると、ソフトウェアの描画ではマスの画素ごとに配列を作り直して重くなるので、uniform で渡す
const ZONE_PALETTE = new Float32Array(
  [1, 2, 3, 4, 5].flatMap((zone) =>
    [
      zoneGroundColor(zone),
      ZONE_COLORS[zone]?.blockEmpty ?? [0, 0, 0],
      ZONE_COLORS[zone]?.block ?? [0, 0, 0],
      buildingEdgeColor(zone),
    ].flatMap(([r = 0, g = 0, b = 0]) => [r, g, b]),
  ),
);
// 模様は、建物の縁の色を区画の地面に 60% 重ねる
const PATTERN_MIX = 0.6;
// 模様の周期は 0.5 マスにする（商業の点の間隔、オフィスの横線の間隔。工業の斜線は x + y の方向に 1 マス）。
// チャンクの 1 辺は、この周期の数で何個分か
const PATTERN_CELLS = CHUNK_SIDE * 2;

// 買っていない土地の斜線。画面で、線と線の間隔が 10px、線の太さが 1px の 45 度の線にする。
// x + y の方向では、間隔が 10 × √2、太さが √2 になる
const HATCH_PERIOD = 10 * Math.SQRT2;
const HATCH_WIDTH = Math.SQRT2;

const VERTEX = `#version 300 es
layout(location = 0) in vec2 a_corner;
uniform vec2 u_offset;
uniform float u_size;
uniform vec2 u_viewport;
out vec2 v_uv;
void main() {
  vec2 p = (u_offset + a_corner * u_size) / (u_viewport * 0.5);
  gl_Position = vec4(p.x, -p.y, 0.0, 1.0);
  v_uv = a_corner;
}`;

/**
 * なめらかな岸。GROUND_FRAGMENT がマスの水と陸だけで塗った上に、岸の線と、マスと水陸が違う画素だけを重ねる。
 * ソフトウェアの描画では重いので、岸のかかる範囲（shore.ts の cover）にだけかけ、区画の色や模様は計算しない。
 */
const SHORE_FRAGMENT = `#version 300 es
precision mediump float;
uniform mediump usampler2D u_tiles;
// 水の濃さ（shore.ts）
uniform mediump sampler2D u_field;
// CSS の 1 ピクセルが、描く画素のいくつぶんか
uniform float u_dpr;
uniform bool u_owned;
uniform highp float u_size;
uniform highp float u_hatch;
in highp vec2 v_uv;
out vec4 color;
// この画素の水の濃さ。いちばん近い 4 マスの真ん中の値の間をつなぐ。
// テクスチャの補間は 256 段しかなく、拡大すると岸がぎざぎざになるので、シェーダーで計算する
highp float waterAt() {
  highp vec2 p = v_uv * ${CHUNK_SIDE}.0 + 0.5;
  ivec2 t = clamp(ivec2(floor(p)), ivec2(0), ivec2(${SHORE_SIDE - 2}));
  highp vec2 f = p - vec2(t);
  highp float a = mix(texelFetch(u_field, t, 0).r, texelFetch(u_field, t + ivec2(1, 0), 0).r, f.x);
  highp float b = mix(texelFetch(u_field, t + ivec2(0, 1), 0).r, texelFetch(u_field, t + ivec2(1, 1), 0).r, f.x);
  return mix(a, b, f.y);
}
void main() {
  // 岸の線からの距離（画面のピクセル）。水の側が正
  highp float level = waterAt() - ${(SHORE_LEVEL / 255).toFixed(6)};
  highp float depth = level / max(length(vec2(dFdx(level), dFdy(level))), 1e-6);
  bool wet = depth > 0.0;
  // 1 ピクセルほどの線を、陸と水の側へぼかす
  float line = clamp(0.5 * u_dpr + 0.5 - abs(depth), 0.0, 1.0);
  ivec2 t = min(ivec2(floor(v_uv * ${CHUNK_SIDE}.0)), ivec2(${CHUNK_SIDE - 1}));
  bool tileWet = (texelFetch(u_tiles, t, 0).r & ${TILE_WATER}u) != 0u;
  vec3 edge = u_owned ? ${vec3(SHORE_COLOR)} : ${vec3(UNOWNED_SHORE_COLOR)};
  if (wet == tileWet) {
    color = vec4(edge, line);
    return;
  }
  // 斜線は GROUND_FRAGMENT とそろえる
  highp float s = u_hatch + (v_uv.x + v_uv.y) * u_size;
  bool hatch = !u_owned && mod(s, ${HATCH_PERIOD}) < ${HATCH_WIDTH};
  vec3 c = wet
    ? (hatch ? ${vec3(UNOWNED_SHORE_COLOR)} : u_owned ? ${vec3(WATER_COLOR)} : ${vec3(UNOWNED_WATER_COLOR)})
    : (hatch ? ${vec3(UNOWNED_HATCH_COLOR)} : u_owned ? ${vec3(GROUND_COLOR)} : ${vec3(UNOWNED_COLOR)});
  color = vec4(mix(c, edge, line), 1.0);
}`;

const GROUND_FRAGMENT = `#version 300 es
precision mediump float;
uniform mediump usampler2D u_tiles;
uniform bool u_owned;
uniform bool u_zonable;
uniform highp float u_size;
uniform highp float u_hatch;
// 街区の面の濃さ（引きで 1）と、空き地の模様の濃さ（寄りで 1）
uniform float u_block;
uniform float u_pattern;
in highp vec2 v_uv;
out vec4 color;
// 区画の色（ZONE_PALETTE）。区画の地面は淡い色で塗る。色は CS2 にならう（住宅は緑、商業は青、工業は黄、オフィスは水色）。
// 低密度の住宅は、高密度より黄に寄せた緑にする
uniform vec3 u_zone[20];
// 空き地の模様（高密度の住宅は無地、低密度の住宅は縦線、商業は点、工業は斜線、オフィスは横線）が、この画素にかかるか。
// 線と点の太さは画面で 1px ほどにする。ソフトウェアの描画では分岐の両方を計算するので、安い計算にとどめる
bool pattern(uint zone) {
  highp vec2 cell = fract(v_uv * ${PATTERN_CELLS}.0);
  float cellPx = u_size / ${PATTERN_CELLS}.0;
  if (zone == 2u) {
    vec2 d = (cell - 0.5) * cellPx;
    float r = max(1.0, 0.08 * cellPx);
    return dot(d, d) < r * r;
  }
  if (zone == 3u) {
    return fract((v_uv.x + v_uv.y) * ${CHUNK_SIDE}.0) * cellPx * 2.0 < 1.4;
  }
  if (zone == 5u) {
    return cell.x * cellPx < 1.0;
  }
  return cell.y * cellPx < 1.0;
}
void main() {
  ivec2 t = min(ivec2(floor(v_uv * ${CHUNK_SIDE}.0)), ivec2(${CHUNK_SIDE - 1}));
  uint tile = texelFetch(u_tiles, t, 0).r;
  vec3 c;
  if ((tile & ${TILE_WATER}u) != 0u) {
    c = u_owned ? ${vec3(WATER_COLOR)} : ${vec3(UNOWNED_WATER_COLOR)};
    // 買っていない水は、買っていない土地と同じく少し暗くして斜線を引く
    highp float sw = u_hatch + (v_uv.x + v_uv.y) * u_size;
    if (!u_owned && mod(sw, ${HATCH_PERIOD}) < ${HATCH_WIDTH}) {
      c = ${vec3(UNOWNED_SHORE_COLOR)};
    }
  } else if (!u_owned) {
    // 買っていない土地は、色の差がなくても分かるよう斜線を引く
    c = ${vec3(UNOWNED_COLOR)};
    // 斜線は世界の座標に付ける。u_hatch は、チャンクの左上の世界の位置（画面のピクセル）を周期で割った余りである
    highp float s = u_hatch + (v_uv.x + v_uv.y) * u_size;
    if (mod(s, ${HATCH_PERIOD}) < ${HATCH_WIDTH}) {
      c = ${vec3(UNOWNED_HATCH_COLOR)};
    }
  } else {
    c = ${vec3(GROUND_COLOR)};
    uint zone = (tile >> ${TILE_ZONE_SHIFT}u) & 7u;
    if (zone >= 1u && zone <= 5u) {
      int i = int(zone - 1u) * 4;
      bool built = (tile & ${TILE_BUILDING}u) != 0u;
      c = u_zone[i];
      // 引きでは街区の面で塗り、建物のあるマスを濃くする
      if (u_block > 0.0) {
        c = mix(c, u_zone[i + (built ? 2 : 1)], u_block);
      }
      // 寄りでは、建物のない区画に模様を付ける。高密度の住宅は無地
      if (u_pattern > 0.0 && !built && zone != 1u) {
        if (pattern(zone)) {
          c = mix(c, u_zone[i + 3], ${PATTERN_MIX} * u_pattern);
        }
      }
    } else if (u_zonable && (tile & ${TILE_ZONABLE}u) != 0u) {
      c = mix(c, ${vec3(ZONABLE_COLOR)}, ${ZONABLE_MIX});
    }
  }
  color = vec4(c, 1.0);
}`;

const DEMAND_PALETTE = new Float32Array(
  [1, 2, 3, 4].flatMap((zone) => {
    const [r = 0, g = 0, b = 0] = demandColor(zone);
    return [r, g, b];
  }),
);

// 需要の主題図。チャンクのマスの区画と建物のビットを読み、建物のない区画をその種類の需要の高さで濃く塗る。
// ほかのマスは白で薄める
const DEMAND_FRAGMENT = `#version 300 es
precision mediump float;
uniform mediump usampler2D u_tiles;
uniform bool u_owned;
uniform vec3 u_deep[4];
uniform float u_share[4];
uniform float u_wash;
in highp vec2 v_uv;
out vec4 color;
void main() {
  ivec2 t = min(ivec2(floor(v_uv * ${CHUNK_SIDE}.0)), ivec2(${CHUNK_SIDE - 1}));
  uint tile = texelFetch(u_tiles, t, 0).r;
  uint zone = (tile >> ${TILE_ZONE_SHIFT}u) & 7u;
  bool empty = (tile & (${TILE_BUILDING}u | ${TILE_WATER}u)) == 0u;
  if (u_owned && empty && zone >= 1u && zone <= 5u) {
    // 低密度の住宅の需要は、住宅の需要（高密度と同じ 1 つ）で見る
    int i = zone == 5u ? 0 : int(zone - 1u);
    color = vec4(mix(vec3(1.0), u_deep[i], u_share[i]), 1.0);
  } else {
    color = vec4(1.0, 1.0, 1.0, u_wash);
  }
}`;

// 下の地図を白で薄めるだけの全画面の四角。公共交通の主題図が、地図の上に路線と駅を重ねる前に引く
const WASH_VERTEX = `#version 300 es
in vec2 a_corner;
void main() {
  gl_Position = vec4(a_corner * 2.0 - 1.0, 0.0, 1.0);
}`;
const WASH_FRAGMENT = `#version 300 es
precision mediump float;
uniform float u_wash;
out vec4 color;
void main() {
  color = vec4(1.0, 1.0, 1.0, u_wash);
}`;

function compile(gl: WebGL2RenderingContext, type: GLenum, source: string): WebGLShader {
  const shader = gl.createShader(type);
  if (shader === null) {
    throw new Error("シェーダーを作れない");
  }
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    throw new Error(`シェーダーをコンパイルできない：${gl.getShaderInfoLog(shader)}`);
  }
  return shader;
}

function link(gl: WebGL2RenderingContext, vertex: string, fragment: string): WebGLProgram {
  const program = gl.createProgram();
  gl.attachShader(program, compile(gl, gl.VERTEX_SHADER, vertex));
  gl.attachShader(program, compile(gl, gl.FRAGMENT_SHADER, fragment));
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    throw new Error(`シェーダーをつなげない：${gl.getProgramInfoLog(program)}`);
  }
  return program;
}

function uniform(gl: WebGL2RenderingContext, program: WebGLProgram, name: string) {
  const location = gl.getUniformLocation(program, name);
  if (location === null) {
    throw new Error(`uniform ${name} がない`);
  }
  return location;
}

/** チャンクの座標と、その地面。 */
type ChunkEntry = [cx: number, cy: number, entry: Texture];

/** 地面と岸のシェーダーに共通の、シェーダーと uniform。 */
type Ground = ReturnType<typeof groundProgram>;

function groundProgram(gl: WebGL2RenderingContext, fragment: string) {
  const program = link(gl, VERTEX, fragment);
  gl.useProgram(program);
  gl.uniform1i(uniform(gl, program, "u_tiles"), 0);
  return {
    program,
    offset: uniform(gl, program, "u_offset"),
    size: uniform(gl, program, "u_size"),
    viewport: uniform(gl, program, "u_viewport"),
    owned: uniform(gl, program, "u_owned"),
    hatch: uniform(gl, program, "u_hatch"),
  };
}

/** 1 枠に作った岸がこの数に届いたら、隣が届いて古くなった岸の作り直しは次の枠に回す。まだ岸のないチャンクは待たせない。 */
const MAX_SHORE_REBUILDS = 6;

type Texture = {
  texture: WebGLTexture;
  owned: boolean;
  tiles: Uint8Array;
  /** 岸の形。null なら、描くときに作る。 */
  shore: Shore["kind"] | null;
  /** 隣のチャンクが届いたので、岸を作り直すか。 */
  stale: boolean;
  field: WebGLTexture | null;
  /** 岸の線がかかる範囲を覆う三角形（shore.ts）と、その頂点の数。 */
  cover: WebGLVertexArrayObject | null;
  coverBuffer: WebGLBuffer | null;
  coverSize: number;
};

export class MapRenderer {
  readonly canvas: HTMLCanvasElement;
  readonly #gl: WebGL2RenderingContext;
  readonly #vao: WebGLVertexArrayObject;
  /** 道路網と道具の仮の表示。チャンクの上に重ねて描く。 */
  readonly roads: RoadLayer;
  /** データレイヤー。道路と建物の上に重ねて描く。 */
  readonly layers: LayerOverlay;
  /** 移動体。道路の上に重ねて描く。 */
  readonly movers: MoverLayer;
  /** 列車。線路の上に重ねて描く。 */
  readonly trains: TrainLayer;
  readonly #textures = new Map<string, Texture>();
  readonly #ground: Ground;
  readonly #zonable: WebGLUniformLocation;
  readonly #block: WebGLUniformLocation;
  readonly #pattern: WebGLUniformLocation;
  readonly #shore: Ground;
  readonly #dpr: WebGLUniformLocation;
  /** 区画を塗れるマスを明るく示すか。区画の道具を選んでいるあいだだけ true にする。 */
  showZonable = false;
  /** 需要の主題図の、住宅・商業・工業・オフィスの需要の高さ（0〜1）。null なら需要の主題図を出さない。 */
  demand: readonly number[] | null = null;
  /** 公共交通の主題図を出すか。出すあいだは下の地図を薄め、路線と駅と徒歩圏の円を重ねる。 */
  transit = false;
  readonly #washProgram: WebGLProgram;
  readonly #washVao: WebGLVertexArrayObject;
  readonly #washU: WebGLUniformLocation;
  readonly #demandProgram: WebGLProgram;
  readonly #du: Record<
    "offset" | "size" | "viewport" | "tiles" | "owned" | "share" | "wash",
    WebGLUniformLocation
  >;

  constructor(canvas: HTMLCanvasElement) {
    this.canvas = canvas;
    // test:wasm が描いたあとの画素を読めるよう、描画の結果を残す
    const gl = canvas.getContext("webgl2", { antialias: false, preserveDrawingBuffer: true });
    if (gl === null) {
      throw new Error("WebGL2 を使えない");
    }
    this.#gl = gl;
    this.#ground = groundProgram(gl, GROUND_FRAGMENT);
    const ground = this.#ground.program;
    gl.uniform3fv(uniform(gl, ground, "u_zone"), ZONE_PALETTE);
    this.#zonable = uniform(gl, ground, "u_zonable");
    this.#block = uniform(gl, ground, "u_block");
    this.#pattern = uniform(gl, ground, "u_pattern");
    this.#shore = groundProgram(gl, SHORE_FRAGMENT);
    const shore = this.#shore.program;
    gl.uniform1i(uniform(gl, shore, "u_field"), 1);
    this.#dpr = uniform(gl, shore, "u_dpr");

    this.#vao = gl.createVertexArray();
    gl.bindVertexArray(this.#vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, 0, 1, 0, 0, 1, 1, 1]), gl.STATIC_DRAW);
    // VERTEX の a_corner
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindVertexArray(null);
    const demand = link(gl, VERTEX, DEMAND_FRAGMENT);
    this.#demandProgram = demand;
    gl.useProgram(demand);
    this.#du = {
      offset: uniform(gl, demand, "u_offset"),
      size: uniform(gl, demand, "u_size"),
      viewport: uniform(gl, demand, "u_viewport"),
      tiles: uniform(gl, demand, "u_tiles"),
      owned: uniform(gl, demand, "u_owned"),
      share: uniform(gl, demand, "u_share"),
      wash: uniform(gl, demand, "u_wash"),
    };
    gl.uniform1i(this.#du.tiles, 0);
    gl.uniform3fv(uniform(gl, demand, "u_deep"), DEMAND_PALETTE);
    const wash = link(gl, WASH_VERTEX, WASH_FRAGMENT);
    this.#washProgram = wash;
    this.#washU = uniform(gl, wash, "u_wash");
    this.#washVao = gl.createVertexArray();
    gl.bindVertexArray(this.#washVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, 0, 1, 0, 0, 1, 1, 1]), gl.STATIC_DRAW);
    const washCorner = gl.getAttribLocation(wash, "a_corner");
    gl.enableVertexAttribArray(washCorner);
    gl.vertexAttribPointer(washCorner, 2, gl.FLOAT, false, 0, 0);
    gl.bindVertexArray(null);
    this.roads = new RoadLayer(gl, (v, f) => link(gl, v, f));
    this.layers = new LayerOverlay(gl, (v, f) => link(gl, v, f));
    this.movers = new MoverLayer(gl, (v, f) => link(gl, v, f));
    this.trains = new TrainLayer(gl, (v, f) => link(gl, v, f));
  }

  /** チャンクのテクスチャを作るか、中身を書き換える。 */
  upload(chunk: StoredChunk): void {
    const gl = this.#gl;
    const key = chunkKey(chunk.cx, chunk.cy);
    let entry = this.#textures.get(key);
    if (entry === undefined) {
      const texture = gl.createTexture();
      gl.bindTexture(gl.TEXTURE_2D, texture);
      gl.texStorage2D(gl.TEXTURE_2D, 1, gl.R8UI, CHUNK_SIDE, CHUNK_SIDE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      entry = {
        texture,
        owned: chunk.owned,
        tiles: chunk.tiles,
        shore: null,
        stale: false,
        field: null,
        cover: null,
        coverBuffer: null,
        coverSize: 0,
      };
      this.#textures.set(key, entry);
      this.#forgetShores(chunk.cx, chunk.cy);
    }
    entry.owned = chunk.owned;
    entry.tiles = chunk.tiles;
    gl.bindTexture(gl.TEXTURE_2D, entry.texture);
    gl.texSubImage2D(
      gl.TEXTURE_2D,
      0,
      0,
      0,
      CHUNK_SIDE,
      CHUNK_SIDE,
      gl.RED_INTEGER,
      gl.UNSIGNED_BYTE,
      chunk.tiles,
    );
  }

  /** この枠で岸を作り直した数。 */
  #shoreRebuilds = 0;

  /** 地形は変わらないので、チャンクが新しく届いたときだけ、まわりの岸を作り直す。 */
  #forgetShores(cx: number, cy: number): void {
    for (let dy = -1; dy <= 1; dy++) {
      for (let dx = -1; dx <= 1; dx++) {
        const near = this.#textures.get(chunkKey(cx + dx, cy + dy));
        if (near !== undefined) {
          near.stale = true;
        }
      }
    }
  }

  /** チャンクの岸の形を、まだなければ作る。 */
  #prepareShore(entry: Texture, cx: number, cy: number, maxRebuilds: number): void {
    const gl = this.#gl;
    if (entry.shore === null || (entry.stale && this.#shoreRebuilds < maxRebuilds)) {
      this.#shoreRebuilds++;
      entry.stale = false;
      const shore = shoreOf((dx, dy) => this.#textures.get(chunkKey(cx + dx, cy + dy))?.tiles);
      entry.shore = shore.kind;
      if (shore.kind === "mixed") {
        this.#uploadCover(entry, shore.cover);
        gl.activeTexture(gl.TEXTURE1);
        if (entry.field === null) {
          entry.field = gl.createTexture();
          gl.bindTexture(gl.TEXTURE_2D, entry.field);
          gl.texStorage2D(gl.TEXTURE_2D, 1, gl.R8, SHORE_SIDE, SHORE_SIDE);
          gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
          gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
        }
        gl.bindTexture(gl.TEXTURE_2D, entry.field);
        gl.texSubImage2D(
          gl.TEXTURE_2D,
          0,
          0,
          0,
          SHORE_SIDE,
          SHORE_SIDE,
          gl.RED,
          gl.UNSIGNED_BYTE,
          shore.field,
        );
        gl.activeTexture(gl.TEXTURE0);
      }
    }
  }

  #uploadCover(entry: Texture, cover: Float32Array): void {
    const gl = this.#gl;
    if (entry.cover === null) {
      entry.cover = gl.createVertexArray();
      entry.coverBuffer = gl.createBuffer();
      gl.bindVertexArray(entry.cover);
      gl.bindBuffer(gl.ARRAY_BUFFER, entry.coverBuffer);
      // VERTEX の a_corner
      gl.enableVertexAttribArray(0);
      gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    }
    gl.bindBuffer(gl.ARRAY_BUFFER, entry.coverBuffer);
    gl.bufferData(gl.ARRAY_BUFFER, cover, gl.STATIC_DRAW);
    entry.coverSize = cover.length / 2;
  }

  remove(cx: number, cy: number): void {
    const key = chunkKey(cx, cy);
    const entry = this.#textures.get(key);
    if (entry !== undefined) {
      this.#gl.deleteTexture(entry.texture);
      this.#gl.deleteTexture(entry.field);
      this.#gl.deleteVertexArray(entry.cover);
      this.#gl.deleteBuffer(entry.coverBuffer);
      this.#textures.delete(key);
    }
    this.layers.remove(cx, cy);
  }

  /**
   * 範囲の中の、テクスチャのあるチャンクを描き、描いた数を返す。
   * `imageDpr` を渡すと、画面ではなく画像のために、その細かさで道具の仮の表示を除いて描く。
   */
  draw(camera: Camera, viewport: Viewport, range: ChunkRange, imageDpr?: number): number {
    const gl = this.#gl;
    const forImage = imageDpr !== undefined;
    const dpr = imageDpr ?? (window.devicePixelRatio || 1);
    const width = Math.round(viewport.width * dpr);
    const height = Math.round(viewport.height * dpr);
    if (this.canvas.width !== width || this.canvas.height !== height) {
      this.canvas.width = width;
      this.canvas.height = height;
    }
    gl.viewport(0, 0, width, height);
    gl.clearColor(...OUTSIDE_COLOR, 1);
    gl.clear(gl.COLOR_BUFFER_BIT);
    let drawn = 0;
    this.#shoreRebuilds = 0;
    const chunks: ChunkEntry[] = [];
    const shored: ChunkEntry[] = [];
    for (let cy = range.minCy; cy <= range.maxCy; cy++) {
      for (let cx = range.minCx; cx <= range.maxCx; cx++) {
        const entry = this.#textures.get(chunkKey(cx, cy));
        if (entry !== undefined) {
          // 画像は 1 枚しか描かないので、古い岸を次の枠に回さない
          this.#prepareShore(
            entry,
            cx,
            cy,
            forImage ? Number.POSITIVE_INFINITY : MAX_SHORE_REBUILDS,
          );
          chunks.push([cx, cy, entry]);
          if (entry.shore === "mixed") {
            shored.push([cx, cy, entry]);
          }
          drawn++;
        }
      }
    }
    // 岸を作ると、つないだ頂点の並びが替わる
    gl.bindVertexArray(this.#vao);
    this.#useGround(this.#ground, camera, viewport);
    gl.uniform1i(this.#zonable, this.showZonable && !forImage ? 1 : 0);
    const weights = stageWeights(camera.zoom);
    gl.uniform1f(this.#block, weights.blocks);
    gl.uniform1f(this.#pattern, weights.detail);
    for (const chunk of chunks) {
      this.#bindChunk(this.#ground, camera, chunk);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    }
    if (shored.length > 0) {
      this.#useGround(this.#shore, camera, viewport);
      gl.uniform1f(this.#dpr, dpr);
      gl.enable(gl.BLEND);
      gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ZERO, gl.ONE);
      for (const chunk of shored) {
        const [, , entry] = chunk;
        this.#bindChunk(this.#shore, camera, chunk);
        gl.activeTexture(gl.TEXTURE1);
        gl.bindTexture(gl.TEXTURE_2D, entry.field);
        gl.activeTexture(gl.TEXTURE0);
        gl.bindVertexArray(entry.cover);
        gl.drawArrays(gl.TRIANGLES, 0, entry.coverSize);
      }
      gl.disable(gl.BLEND);
    }
    gl.bindVertexArray(null);
    this.roads.draw(camera, viewport);
    // 停まっている車は、走る車と違って主題図の下に描く
    this.movers.drawParked(camera, viewport);
    this.layers.draw(camera, viewport, range);
    // 主題図が地図を薄めるときは、高架と駅の通路も一緒に薄める。ふだんは drawAbove で描く
    if (this.#washed) {
      this.roads.draw(camera, viewport, "high");
      this.roads.draw(camera, viewport, "over");
    }
    if (this.demand !== null) {
      this.#drawDemand(camera, viewport, range, this.demand);
    }
    if (this.transit) {
      this.#drawWash();
      this.roads.draw(camera, viewport, "theme");
    }
    // 道具の仮の表示は、主題図に隠れないよう最後に描く。高架があれば、高架に隠れないよう drawAbove で描く
    if (!forImage && !this.splitsLevels) {
      this.roads.draw(camera, viewport, "preview");
    }
    return drawn;
  }

  /** 地図を薄める主題図を出しているか。 */
  get #washed(): boolean {
    return this.transit || this.demand !== null;
  }

  /** 高架の上の列車を、地上の列車と分けて描くか。高架がない街では分けず、描く回数を増やさない。 */
  get splitsLevels(): boolean {
    return !this.#washed && this.roads.hasViaduct;
  }

  /** 地上の車と人と列車のあとに呼び、その上を通る高架、高架の上の列車、駅の通路を描く。 */
  drawAbove(camera: Camera, viewport: Viewport, forImage = false): void {
    if (this.#washed) {
      return;
    }
    if (this.splitsLevels) {
      this.roads.draw(camera, viewport, "high");
      this.trains.drawHigh(camera);
    }
    // 駅の線路をまたぐ通路は、列車と人の上に描く
    this.roads.draw(camera, viewport, "over");
    if (this.splitsLevels && !forImage) {
      this.roads.draw(camera, viewport, "preview");
    }
  }

  #useGround(ground: Ground, camera: Camera, viewport: Viewport): void {
    const gl = this.#gl;
    gl.useProgram(ground.program);
    gl.uniform2f(ground.viewport, viewport.width, viewport.height);
    gl.uniform1f(ground.size, CHUNK_SIDE * camera.zoom);
  }

  #bindChunk(ground: Ground, camera: Camera, [cx, cy, entry]: ChunkEntry): void {
    const gl = this.#gl;
    gl.uniform2f(
      ground.offset,
      (cx * CHUNK_SIDE - camera.x) * camera.zoom,
      (cy * CHUNK_SIDE - camera.y) * camera.zoom,
    );
    gl.uniform1i(ground.owned, entry.owned ? 1 : 0);
    gl.uniform1f(ground.hatch, ((cx + cy) * CHUNK_SIDE * camera.zoom) % HATCH_PERIOD);
    gl.bindTexture(gl.TEXTURE_2D, entry.texture);
  }

  #drawWash(): void {
    const gl = this.#gl;
    gl.useProgram(this.#washProgram);
    gl.bindVertexArray(this.#washVao);
    gl.enable(gl.BLEND);
    gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ZERO, gl.ONE);
    gl.uniform1f(this.#washU, WASH);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    gl.disable(gl.BLEND);
    gl.bindVertexArray(null);
  }

  #drawDemand(
    camera: Camera,
    viewport: Viewport,
    range: ChunkRange,
    demand: readonly number[],
  ): void {
    const gl = this.#gl;
    gl.useProgram(this.#demandProgram);
    gl.bindVertexArray(this.#vao);
    gl.enable(gl.BLEND);
    gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ZERO, gl.ONE);
    gl.uniform2f(this.#du.viewport, viewport.width, viewport.height);
    gl.uniform1f(this.#du.size, CHUNK_SIDE * camera.zoom);
    gl.uniform1f(this.#du.wash, WASH);
    gl.uniform1fv(
      this.#du.share,
      [0, 1, 2, 3].map((i) => demandShare(demand[i] ?? 0)),
    );
    for (let cy = range.minCy; cy <= range.maxCy; cy++) {
      for (let cx = range.minCx; cx <= range.maxCx; cx++) {
        const entry = this.#textures.get(chunkKey(cx, cy));
        if (entry === undefined) {
          continue;
        }
        gl.uniform2f(
          this.#du.offset,
          (cx * CHUNK_SIDE - camera.x) * camera.zoom,
          (cy * CHUNK_SIDE - camera.y) * camera.zoom,
        );
        gl.uniform1i(this.#du.owned, entry.owned ? 1 : 0);
        gl.bindTexture(gl.TEXTURE_2D, entry.texture);
        gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      }
    }
    gl.disable(gl.BLEND);
    gl.bindVertexArray(null);
  }
}
