// 保存の枠に並べる街の絵。どの街かを、文字を読まずに形と色で見分けるためのものである。
// 自動保存のたびに描くので、地図（WebGL）は使わず、届いている表から四角と線だけで描く。

import { HIGHWAY_CODE } from "../map/lanes.ts";
import type { Color } from "../map/palette.ts";
import { buildingEdgeColor, facilityCircleColor } from "../map/roads.ts";
import {
  BUILDING_STRIDE,
  FACILITY_STRIDE,
  RAIL_TRACK_STRIDE,
  SEGMENT_STRIDE,
} from "../protocol/messages.ts";
import type { TileBox } from "../share-image.ts";

export const PICTURE = { width: 320, height: 180 };
/** 街が小さくても、これより寄らない（1 マスのピクセル数）。 */
const MAX_SCALE = 5;
const MARGIN = 12;

export type CityTables = {
  buildings: ArrayLike<number>;
  facilities: ArrayLike<number>;
  segments: ArrayLike<number>;
  tracks: ArrayLike<number>;
};

/** 街の範囲を絵の真ん中に収める倍率と、絵の左上に来るマスの座標。 */
export function pictureFrame(box: TileBox): { scale: number; x: number; y: number } {
  const scale = Math.min(
    MAX_SCALE,
    (PICTURE.width - 2 * MARGIN) / (box.maxX - box.minX),
    (PICTURE.height - 2 * MARGIN) / (box.maxY - box.minY),
  );
  return {
    scale,
    x: (box.minX + box.maxX - PICTURE.width / scale) / 2,
    y: (box.minY + box.maxY - PICTURE.height / scale) / 2,
  };
}

const css = ([r, g, b]: Color) =>
  `rgb(${Math.round(r * 255)} ${Math.round(g * 255)} ${Math.round(b * 255)})`;

/** 街の絵を描き、データの URL で返す。描けなければ null。 */
export function drawCityPicture(tables: CityTables, box: TileBox): string | null {
  const canvas = document.createElement("canvas");
  canvas.width = PICTURE.width;
  canvas.height = PICTURE.height;
  const ctx = canvas.getContext("2d");
  if (ctx === null) {
    return null;
  }
  const { scale, x: left, y: top } = pictureFrame(box);
  ctx.fillStyle = "#f4f2ec";
  ctx.fillRect(0, 0, PICTURE.width, PICTURE.height);
  ctx.setTransform(scale, 0, 0, scale, -left * scale, -top * scale);
  ctx.lineCap = "round";

  const lines = (
    table: ArrayLike<number>,
    stride: number,
    color: string,
    px: number,
    shown: (kind: number) => boolean,
  ) => {
    ctx.beginPath();
    for (let i = 0; i + stride <= table.length; i += stride) {
      if (shown(table[i + 4] ?? 0)) {
        ctx.moveTo((table[i] ?? 0) + 0.5, (table[i + 1] ?? 0) + 0.5);
        ctx.lineTo((table[i + 2] ?? 0) + 0.5, (table[i + 3] ?? 0) + 0.5);
      }
    }
    ctx.strokeStyle = color;
    ctx.lineWidth = px / scale;
    ctx.stroke();
  };
  // 数万棟あっても画面が止まらないよう、同じ種類は 1 回の塗りにまとめる
  const boxes = (table: ArrayLike<number>, stride: number, colorOf: (kind: number) => Color) => {
    const paths = new Map<number, Path2D>();
    for (let i = 0; i + stride <= table.length; i += stride) {
      const [x0, y0, kind] = [table[i] ?? 0, table[i + 1] ?? 0, table[i + 4] ?? 0];
      const path = paths.get(kind) ?? new Path2D();
      paths.set(kind, path);
      path.rect(x0, y0, (table[i + 2] ?? 0) - x0 + 1, (table[i + 3] ?? 0) - y0 + 1);
    }
    for (const [kind, path] of paths) {
      ctx.fillStyle = css(colorOf(kind));
      ctx.fill(path);
    }
  };
  // 道路は淡い地面の上で見えるよう、縁を先に引いてから白で重ねる
  const street = (kind: number) => kind !== HIGHWAY_CODE;
  lines(tables.segments, SEGMENT_STRIDE, "#b9b4a7", Math.max(scale, 2.4), street);
  lines(tables.segments, SEGMENT_STRIDE, "#ffffff", Math.max(scale * 0.7, 1.2), street);
  lines(tables.segments, SEGMENT_STRIDE, "#e8a04c", 3, (kind) => kind === HIGHWAY_CODE);
  boxes(tables.buildings, BUILDING_STRIDE, buildingEdgeColor);
  boxes(tables.facilities, FACILITY_STRIDE, facilityCircleColor);
  lines(tables.tracks, RAIL_TRACK_STRIDE, "#5f6368", 2, () => true);
  return canvas.toDataURL("image/webp", 0.85);
}
