// 施設を置く前に、敷地で当たるものと消える建物を示す部分。DOM に触らないので、Vitest で確かめられる。

import type { TileBox } from "./bulldoze-preview.ts";
import type { Tile } from "./roads.ts";

/** 施設の敷地の様子。 */
export type ServiceSite = {
  /** 家をなくす世帯の数。 */
  displacedHouseholds: number;
  /** ほかのものがあるか、買っていないか、水辺で、施設を置けないマス。 */
  blocked: Tile[];
  /** 置くと消える建物の敷地。 */
  buildings: TileBox[];
};

/** 先頭の個数の欄の数。chizu-wasm の `Sim::service_sites` と同じ。 */
const HEADER = 3;

/** `service_sites` の 1 つの向きの数の並びを読む。形が合わなければ `null` を返す。 */
export function parseServiceSite(info: ArrayLike<number> | undefined): ServiceSite | null {
  if (info === undefined || info.length < HEADER) {
    return null;
  }
  const at = (i: number): number => info[i] ?? 0;
  const [displacedHouseholds, blocked, buildings] = [at(0), at(1), at(2)] as const;
  if (info.length !== HEADER + 2 * blocked + 4 * buildings) {
    return null;
  }
  const boxes = HEADER + 2 * blocked;
  return {
    displacedHouseholds,
    blocked: Array.from({ length: blocked }, (_, i) => ({
      x: at(HEADER + 2 * i),
      y: at(HEADER + 2 * i + 1),
    })),
    buildings: Array.from({ length: buildings }, (_, i) => ({
      min: { x: at(boxes + 4 * i), y: at(boxes + 4 * i + 1) },
      max: { x: at(boxes + 4 * i + 2), y: at(boxes + 4 * i + 3) },
    })),
  };
}

/** 道具の説明の欄に出す、置くと消える建物の文。消えなければ空の文字列。 */
export function demolishText(site: ServiceSite): string {
  if (site.buildings.length === 0) {
    return "";
  }
  const homeless =
    site.displacedHouseholds > 0
      ? `・家をなくす世帯 ${site.displacedHouseholds.toLocaleString("ja-JP")}`
      : "";
  return `消える：建物 ${site.buildings.length.toLocaleString("ja-JP")} 棟${homeless}`;
}
