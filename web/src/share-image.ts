// シェアする街の画像の、写す範囲と大きさを決め、地図とラベルを 1 枚に重ねる。

import { Camera, type Viewport } from "./map/camera.ts";
import { HIGHWAY_CODE } from "./map/lanes.ts";
import {
  BUILDING_STRIDE,
  FACILITY_STRIDE,
  RAIL_TRACK_STRIDE,
  SEGMENT_STRIDE,
} from "./protocol/messages.ts";

/** 画像に写すもの。街全体か、いま見えている画面。 */
export type ShareScope = "city" | "view";
/** マスの座標の長方形。max は含まない。 */
export type TileBox = { minX: number; minY: number; maxX: number; maxY: number };
/** 1 枚の画像の写し方。dpr は、CSS の 1 ピクセルを画像の何画素で描くか。 */
export type Shot = { camera: Camera; viewport: Viewport; dpr: number };

/** 街全体の画像の大きさ。SNS のカードの比（1200 × 630）に合わせる。 */
const CITY_IMAGE = { width: 1600, height: 840 };
/** 街全体を描く画面の幅。画像より小さくし、縮んだ一覧でも道と名前が読めるようにする。 */
const CITY_VIEW_WIDTH = 800;
/** 街のまわりに空ける余白（街の画面の幅と高さに対する割合。両側の合計）。 */
const CITY_MARGIN = 0.14;
/** 小さな街を大きく写しすぎないための、倍率の上限。 */
const CITY_MAX_ZOOM = 12;
/** 見えている画面の画像の、長いほうの辺の上限（画素）。 */
const VIEW_MAX_SIDE = 2400;
const VIEW_MAX_DPR = 3;

/** 街を作っているもの（建物、施設、引いた道路と線路）を囲む範囲。地図の外まで続く高速道路は数えない。何もなければ null。 */
export function cityBox(
  buildings: ArrayLike<number>,
  facilities: ArrayLike<number>,
  segments: ArrayLike<number>,
  tracks: ArrayLike<number>,
): TileBox | null {
  const box = {
    minX: Number.POSITIVE_INFINITY,
    minY: Number.POSITIVE_INFINITY,
    maxX: Number.NEGATIVE_INFINITY,
    maxY: Number.NEGATIVE_INFINITY,
  };
  // どの表も、1 件の先頭の 4 つが両端のマスである
  const add = (table: ArrayLike<number>, i: number) => {
    for (const at of [i, i + 2]) {
      const x = table[at] ?? 0;
      const y = table[at + 1] ?? 0;
      box.minX = Math.min(box.minX, x);
      box.minY = Math.min(box.minY, y);
      box.maxX = Math.max(box.maxX, x + 1);
      box.maxY = Math.max(box.maxY, y + 1);
    }
  };
  for (let i = 0; i < buildings.length; i += BUILDING_STRIDE) add(buildings, i);
  for (let i = 0; i < facilities.length; i += FACILITY_STRIDE) add(facilities, i);
  for (let i = 0; i < tracks.length; i += RAIL_TRACK_STRIDE) add(tracks, i);
  for (let i = 0; i < segments.length; i += SEGMENT_STRIDE) {
    if (segments[i + 4] !== HIGHWAY_CODE) add(segments, i);
  }
  return box.minX === Number.POSITIVE_INFINITY ? null : box;
}

/** 街全体が余白つきで収まる写し方。 */
export function cityShot(box: TileBox): Shot {
  const viewport = {
    width: CITY_VIEW_WIDTH,
    height: (CITY_VIEW_WIDTH * CITY_IMAGE.height) / CITY_IMAGE.width,
  };
  const usable = 1 - CITY_MARGIN;
  const zoom = Math.min(
    CITY_MAX_ZOOM,
    (viewport.width * usable) / (box.maxX - box.minX),
    (viewport.height * usable) / (box.maxY - box.minY),
  );
  const camera = new Camera((box.minX + box.maxX) / 2, (box.minY + box.maxY) / 2, zoom);
  // カメラの倍率には下限がある。収まらない大きな街は、その分だけ広い画面で描く
  const widen = camera.zoom / zoom;
  viewport.width *= widen;
  viewport.height *= widen;
  return { camera, viewport, dpr: CITY_IMAGE.width / viewport.width };
}

/** いま見えている画面の写し方。比は画面のままにする。 */
export function viewShot(camera: Camera, viewport: Viewport): Shot {
  const long = Math.max(viewport.width, viewport.height, 1);
  return {
    camera: new Camera(camera.x, camera.y, camera.zoom),
    viewport: { ...viewport },
    dpr: Math.min(VIEW_MAX_DPR, VIEW_MAX_SIDE / long),
  };
}

/** 街全体の画像の中で、いま見えている画面が占める長方形（画像の幅と高さに対する割合）。 */
export function viewFrame(
  city: Shot,
  view: Shot,
): { left: number; top: number; width: number; height: number } {
  const at = city.camera.worldToScreen(view.camera.x, view.camera.y, city.viewport);
  const scale = city.camera.zoom / view.camera.zoom;
  const width = (view.viewport.width * scale) / city.viewport.width;
  const height = (view.viewport.height * scale) / city.viewport.height;
  return {
    left: at.x / city.viewport.width - width / 2,
    top: at.y / city.viewport.height - height / 2,
    width,
    height,
  };
}

/** 地図にラベルを重ね、右下に遊べる場所の札を付けた画像を作る。 */
export function composeImage(
  map: HTMLCanvasElement,
  labels: HTMLCanvasElement,
  address: string,
): HTMLCanvasElement {
  const out = document.createElement("canvas");
  out.width = map.width;
  out.height = map.height;
  const ctx = out.getContext("2d");
  if (ctx === null) {
    throw new Error("Canvas 2D を使えない");
  }
  ctx.drawImage(map, 0, 0);
  ctx.drawImage(labels, 0, 0, out.width, out.height);
  // 画像だけが広まっても、どこで遊べるかが分かるようにする
  const size = Math.max(14, Math.round(Math.sqrt(out.width * out.height) * 0.027));
  ctx.font = `600 ${size}px system-ui, -apple-system, sans-serif`;
  ctx.textBaseline = "middle";
  const w = ctx.measureText(address).width + size * 1.6;
  const h = size * 2;
  const x = out.width - w - size;
  const y = out.height - h - size;
  ctx.shadowColor = "rgb(60 64 67 / 35%)";
  ctx.shadowBlur = size * 0.4;
  ctx.shadowOffsetY = size * 0.1;
  ctx.fillStyle = "#ffffff";
  ctx.beginPath();
  ctx.roundRect(x, y, w, h, h / 2);
  ctx.fill();
  ctx.shadowColor = "transparent";
  ctx.fillStyle = "#1a73e8";
  ctx.fillText(address, x + size * 0.8, y + h / 2);
  return out;
}
