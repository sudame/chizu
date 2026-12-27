// 「見る」のときに、押すと欄が開くものを、指しているマスから探す。カーソルの形と、乗せたときの強調に使う。
// 判定は手元に届いているデータだけで済ませ、中核には問い合わせない。

import { BUILDING_STRIDE, FACILITY_STRIDE } from "../protocol/messages.ts";
import type { Tile } from "./roads.ts";
import { isRoadTile, type RoadIndex } from "./snap.ts";

/** 占めるマスの範囲。max のマスも含む。 */
export type TileBox = { min: Tile; max: Tile };

/** [x0, y0, x1, y1, ...] が stride ごとに並ぶ表から、マスを含む最初の範囲を探す。 */
function boxAt(rows: ArrayLike<number>, stride: number, { x, y }: Tile): TileBox | null {
  for (let i = 0; i + stride <= rows.length; i += stride) {
    const [x0, y0, x1, y1] = [rows[i], rows[i + 1], rows[i + 2], rows[i + 3]] as number[];
    if (
      x0 !== undefined &&
      y0 !== undefined &&
      x1 !== undefined &&
      y1 !== undefined &&
      x >= x0 &&
      x <= x1 &&
      y >= y0 &&
      y <= y1
    ) {
      return { min: { x: x0, y: y0 }, max: { x: x1, y: y1 } };
    }
  }
  return null;
}

/** マスにある建物の範囲。なければ null。 */
export const buildingAt = (buildings: ArrayLike<number>, at: Tile): TileBox | null =>
  boxAt(buildings, BUILDING_STRIDE, at);

/** 押せるもの。建物、施設、駅、道路の順に探す（chizu-wasm の `inspect` と同じ順）。道路は指しているマスだけを返す。何もなければ null。 */
export function pressableAt(
  at: Tile,
  city: {
    buildings: ArrayLike<number>;
    facilities: ArrayLike<number>;
    stations: readonly TileBox[];
    roads: RoadIndex;
  },
): TileBox | null {
  return (
    buildingAt(city.buildings, at) ??
    boxAt(city.facilities, FACILITY_STRIDE, at) ??
    city.stations.find(
      ({ min, max }) => at.x >= min.x && at.x <= max.x && at.y >= min.y && at.y <= max.y,
    ) ??
    (isRoadTile(city.roads, at) ? { min: at, max: at } : null)
  );
}
