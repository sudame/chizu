// 縮尺の段（docs/map-style.md の「縮尺の段」と「溶け込み」）。引き、標準、寄りの描き分けと、
// 段のあいだで前の描き方と次の描き方を薄く出し入れする重みを、倍率から求める。

/** 倍率の幅 [a, b]。重みは a で 0、b で 1 になる。 */
export type Band = readonly [number, number];

/** 小の道路の濃さが 55% から 100% になる幅。 */
export const MINOR_ROAD_BAND: Band = [2, 5];
/** 小の道路の、引いたときの濃さ。 */
export const MINOR_ROAD_MIN_ALPHA = 0.55;
/** 街区の面から建物のまとまりへ移る幅。 */
export const BLOCK_BAND: Band = [3, 5];
/**
 * 道路の線から車道と歩道へ（路面の線、横断歩道、信号も）、建物のまとまりから 1 軒ずつへ、
 * 空き地の模様が現れる幅。
 */
export const DETAIL_BAND: Band = [10, 14];
/** 低い段階の住宅の、屋根の棟の線が現れる幅。 */
export const RIDGE_BAND: Band = [16, 20];
/** 一方通行の矢印が現れる幅。矢印は画面で 10px を下回らないので、道路が細い引きでは描かない。 */
export const ONE_WAY_BAND: Band = [5, 8];
/** 車と人が現れる幅。 */
export const MOVER_BAND: Band = [12, 16];
/**
 * 列車が点から 4 両の形に替わる幅。80m の編成は倍率 4（標準の始まり）で 40px になり、形が見分けられる。
 * 引きでは編成ごとに 1 つの点で示す。
 */
export const TRAIN_BAND: Band = [3, 5];
/** 交通の主題図の「空いている」（緑）が現れる幅。引きでは、やや混んでいる以上だけを描く。 */
export const TRAFFIC_FREE_BAND: Band = [4, 6];
/**
 * 細部（家の形、車の窓、人の形、低木、停止線、3 つ並びの信号）が現れる幅。
 * 細部の段は寄りの描き方に描き足すだけで、寄りの描き方は消さない。
 */
export const FINE_BAND: Band = [32, 48];

/** これより引いたら移動体を描かず、Worker にも移動体の範囲を頼まない。 */
export const MIN_MOVER_ZOOM = MOVER_BAND[0];

/** GLSL の smoothstep と同じ。a で 0、b で 1 になり、両端でなめらかにつなぐ。 */
export function smoothstep(a: number, b: number, x: number): number {
  const t = Math.min(Math.max((x - a) / (b - a), 0), 1);
  return t * t * (3 - 2 * t);
}

const weight = ([a, b]: Band, zoom: number) => smoothstep(a, b, zoom);

/** 倍率ごとの、描き分けの重み。どれも 0〜1 である。 */
export type StageWeights = {
  /** 小の道路の線の濃さ（55%〜100%）。 */
  minorRoad: number;
  /** 街区の面の濃さ。引きで 1、標準に入ると 0。 */
  blocks: number;
  /** 建物のまとまりの濃さ。引きで 0、標準で 1、寄りに入ると 0。 */
  clusters: number;
  /** 寄りの描き方（車線、歩道、路面の線、横断歩道、信号、1 軒ずつの建物の縁と影、空き地の模様）の濃さ。 */
  detail: number;
  /** 大きい道路の街路樹の濃さ。寄りの描き方と一緒に現れ、細部がそろうと細部の街路樹に替わって 0 になる。 */
  nearTrees: number;
  /** 低い段階の住宅の、棟の線の濃さ。16 から現れ、細部がそろうと寄棟の屋根の線に替わって 0 になる。 */
  ridges: number;
  /** 一方通行の矢印の濃さ。 */
  oneWay: number;
  /** 車と人の濃さ。 */
  movers: number;
  /** 電気や水道が届いていない印の濃さ。引きでは描かない。 */
  marks: number;
  /** 交通の主題図の「空いている」の濃さ。引きで 0、標準で 1。 */
  trafficFree: number;
  /** 細部の段で描き足すものの濃さ。寄りで 0、細部で 1。 */
  fine: number;
  /** 列車の点の濃さ。引きで 1、標準に入ると 0。 */
  trainDot: number;
  /** 列車の 4 両の形の濃さ。引きで 0、標準で 1。 */
  trains: number;
};

export function stageWeights(zoom: number): StageWeights {
  const block = weight(BLOCK_BAND, zoom);
  const detail = weight(DETAIL_BAND, zoom);
  return {
    minorRoad: MINOR_ROAD_MIN_ALPHA + (1 - MINOR_ROAD_MIN_ALPHA) * weight(MINOR_ROAD_BAND, zoom),
    blocks: 1 - block,
    clusters: block * (1 - detail),
    detail,
    nearTrees: showsNear(zoom) ? detail : 0,
    ridges: showsNear(zoom) ? weight(RIDGE_BAND, zoom) : 0,
    oneWay: weight(ONE_WAY_BAND, zoom),
    movers: showsMovers(zoom) ? weight(MOVER_BAND, zoom) : 0,
    marks: block,
    trafficFree: weight(TRAFFIC_FREE_BAND, zoom),
    fine: showsFine(zoom) ? weight(FINE_BAND, zoom) : 0,
    trainDot: 1 - weight(TRAIN_BAND, zoom),
    trains: weight(TRAIN_BAND, zoom),
  };
}

/** 移動体を描き、Worker に範囲を頼む倍率か。 */
export function showsMovers(zoom: number): boolean {
  return zoom >= MIN_MOVER_ZOOM;
}

/** 細部を描く倍率か。これより引いたら、細部の頂点を作らない。 */
export function showsFine(zoom: number): boolean {
  return zoom > FINE_BAND[0];
}

/**
 * 寄りの段だけの描き足し（大きい道路の街路樹、低い段階の住宅の棟の線）を描く倍率か。細部は寄りの描き足しと同じ位置に
 * 重ねて濃くなるので、細部がそろうまで残す。そろったあとは細部の下に隠れるので描かない。
 */
export function showsNear(zoom: number): boolean {
  return zoom > DETAIL_BAND[0] && zoom < FINE_BAND[1];
}
