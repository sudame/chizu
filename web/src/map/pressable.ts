// 「見る」のときに、押すと欄が開くものを、指しているマスから探す。カーソルの形と、乗せたときの強調に使う。
// 判定は手元に届いているデータだけで済ませ、中核には問い合わせない。

import { BUILDING_STRIDE, FACILITY_STRIDE, RAIL_TRACK_STRIDE } from "../protocol/messages.ts";
import type { Point } from "./camera.ts";
import type { Tile } from "./roads.ts";
import { isRoadTile, type RoadIndex } from "./snap.ts";
import { nearestTarget } from "./targets.ts";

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

/** 押せるものを探す、手元の街のデータ。 */
export type PressableCity = {
  buildings: ArrayLike<number>;
  facilities: ArrayLike<number>;
  stations: readonly TileBox[];
  roads: RoadIndex;
};

/** マスにある建物、施設、駅の範囲。なければ null。 */
export function siteAt(at: Tile, city: Omit<PressableCity, "roads">): TileBox | null {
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
export function pressableAt(at: Tile, city: PressableCity): TileBox | null {
  return siteAt(at, city) ?? (isRoadTile(city.roads, at) ? { min: at, max: at } : null);
}

/** 停留所から離れていても選ぶ距離の上限（マス）。標識は道路の幅に収まる。 */
const STOP_REACH_MAX = 3;

/** 点からマスの範囲の縁までの距離（マス）。中なら 0。 */
const gapTo = ({ min, max }: TileBox, { x, y }: Point): number =>
  Math.hypot(Math.max(min.x - x, 0, x - max.x - 1), Math.max(min.y - y, 0, y - max.y - 1));

/**
 * 「見る」で点 `point`（マスの座標）を押したときに選ぶ、いちばん近いバス停。`reach` は指やカーソルの寄せ幅、
 * `drawn` は主題図に出ている停留所の丸の半径（どちらもマス。丸が出ていなければ 0）である。丸の中を押せば、丸が建物に
 * 重なっていても選ぶ。丸の外では、`site`（押した所か、指を寄せた先の建物、施設、駅）のほうが近ければ譲る。
 */
export function stopNear<S extends { at: Tile }>(
  stops: readonly S[],
  point: Point,
  view: { reach: number; drawn: (stop: S) => number; site: TileBox | null },
): S | null {
  const siteGap = view.site === null ? Number.POSITIVE_INFINITY : gapTo(view.site, point);
  const near = siteGap === 0 ? 0 : Math.min(view.reach, STOP_REACH_MAX);
  let best = Number.POSITIVE_INFINITY;
  let found: S | null = null;
  for (const stop of stops) {
    const gap = Math.hypot(stop.at.x + 0.5 - point.x, stop.at.y + 0.5 - point.y);
    const edge = gapTo({ min: stop.at, max: stop.at }, point);
    if (gap < best && (gap <= view.drawn(stop) || (gap <= near && edge <= siteGap))) {
      best = gap;
      found = stop;
    }
  }
  return found;
}

/** 指が外れたときに、そばのものを選ぶ、画面での距離（ピクセル）と、引いて見たときの上限（マス）。 */
const FINGER_REACH_PX = 16;
const MAX_FINGER_REACH = 6;

/** 線路のマスか。tracks は chizu-wasm の rail_tracks の並びである。 */
function isRailTile(tracks: ArrayLike<number>, { x, y }: Tile): boolean {
  for (let i = 0; i + RAIL_TRACK_STRIDE <= tracks.length; i += RAIL_TRACK_STRIDE) {
    const [ax = 0, ay = 0, bx = 0, by = 0] = [
      tracks[i],
      tracks[i + 1],
      tracks[i + 2],
      tracks[i + 3],
    ];
    const len = Math.max(Math.abs(bx - ax), Math.abs(by - ay));
    const k = Math.max(Math.abs(x - ax), Math.abs(y - ay));
    if (k <= len && x === ax + Math.sign(bx - ax) * k && y === ay + Math.sign(by - ay) * k) {
      return true;
    }
  }
  return false;
}

/**
 * 指で押した点（マスの座標）から、押したことにするマスを決める。指の下にものがあれば押したマスのままにし、
 * なければ、指の太さの中でいちばん近いもののマスにする。近くに何もなければ押したマスを返す。
 * tracks を渡すと、線路も選ぶ（取り壊しの道具）。
 */
export function fingerTile(
  at: Point,
  zoom: number,
  city: PressableCity,
  tracks: ArrayLike<number> = [],
): Tile {
  const tile = { x: Math.floor(at.x), y: Math.floor(at.y) };
  if (pressableAt(tile, city) !== null || isRailTile(tracks, tile)) {
    return tile;
  }
  const reach = Math.min(MAX_FINGER_REACH, FINGER_REACH_PX / zoom);
  const near: TileBox[] = [];
  // 大きなものは、指にいちばん近いマスで比べる
  const add = (x0: number, y0: number, x1: number, y1: number): void => {
    const x = Math.min(x1, Math.max(x0, tile.x));
    const y = Math.min(y1, Math.max(y0, tile.y));
    if (Math.max(Math.abs(x - tile.x), Math.abs(y - tile.y)) <= span) {
      near.push({ min: { x, y }, max: { x, y } });
    }
  };
  const span = Math.ceil(reach);
  for (const [rows, stride] of [
    [city.buildings, BUILDING_STRIDE],
    [city.facilities, FACILITY_STRIDE],
  ] as const) {
    for (let i = 0; i + stride <= rows.length; i += stride) {
      add(rows[i] ?? 0, rows[i + 1] ?? 0, rows[i + 2] ?? 0, rows[i + 3] ?? 0);
    }
  }
  for (const { min, max } of city.stations) {
    add(min.x, min.y, max.x, max.y);
  }
  for (let y = tile.y - span; y <= tile.y + span; y++) {
    for (let x = tile.x - span; x <= tile.x + span; x++) {
      if (isRoadTile(city.roads, { x, y }) || isRailTile(tracks, { x, y })) {
        near.push({ min: { x, y }, max: { x, y } });
      }
    }
  }
  return nearestTarget(near, at, reach)?.min ?? tile;
}
