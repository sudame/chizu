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

type Sites = {
  buildings: ArrayLike<number>;
  facilities: ArrayLike<number>;
  stations: readonly TileBox[];
};

/** マスにある建物、施設、駅の範囲。なければ null。 */
export function siteAt(at: Tile, city: Sites): TileBox | null {
  return (
    buildingAt(city.buildings, at) ??
    boxAt(city.facilities, FACILITY_STRIDE, at) ??
    city.stations.find(
      ({ min, max }) => at.x >= min.x && at.x <= max.x && at.y >= min.y && at.y <= max.y,
    ) ??
    null
  );
}

/** 押せるもの。建物、施設、駅、道路の順に探す（chizu-wasm の `inspect` と同じ順）。道路は指しているマスだけを返す。何もなければ null。 */
export function pressableAt(at: Tile, city: Sites & { roads: RoadIndex }): TileBox | null {
  return siteAt(at, city) ?? (isRoadTile(city.roads, at) ? { min: at, max: at } : null);
}

/** 主題図の停留所の丸の大きさ（px）。 */
const TRANSIT_SIGN_PX = 14;
/** ふだんの地図で、停留所から離れていても選ぶ距離の上限（マス）。標識は道路の幅に収まる。 */
const STOP_REACH_MAX = 3;

/**
 * 「見る」で点 `point`（マスの座標）を押したときに選ぶ、いちばん近いバス停。`reach` は指やカーソルの寄せ幅（マス）である。
 * 公共交通の主題図では、丸が建物に重なっていても選ぶ。ふだんの地図では、建物、施設、駅を押したらそちらに譲る。
 */
export function stopNear<S extends { at: Tile }>(
  stops: readonly S[],
  point: Tile,
  view: { zoom: number; reach: number; transit: boolean; onSite: boolean },
): S | null {
  if (view.onSite && !view.transit) {
    return null;
  }
  const near = Math.min(view.reach, STOP_REACH_MAX);
  let best = view.transit ? Math.max(TRANSIT_SIGN_PX / view.zoom, near) : near;
  let found: S | null = null;
  for (const stop of stops) {
    const gap = Math.hypot(stop.at.x + 0.5 - point.x, stop.at.y + 0.5 - point.y);
    if (gap <= best) {
      best = gap;
      found = stop;
    }
  }
  return found;
}
