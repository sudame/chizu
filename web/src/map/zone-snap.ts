// 区画を塗る長方形を、すぐそばの道路まで伸ばす。
// 区画は道路に面したマスから途切れずに続く所にしか塗れない（chizu-core の `paint_zone`）。
// 道路から 1 マス離して引きずっただけで 1 マスも塗れずに断られるので、間のマスも塗る形に直して送る。

import { TILE_BUILDING, TILE_ZONABLE, TILE_ZONE_SHIFT } from "../protocol/messages.ts";
import type { TileBox } from "./pressable.ts";
import type { Tile } from "./roads.ts";

/** 道路との間に空いていても、埋めて塗るマスの数。区画の奥行きの半分まで。 */
export const ZONE_SNAP_GAP = 3;
/** 道路から区画を塗れる奥行きの上限。 */
const MAX_DEPTH = 6;

/** 手元の地図。 */
export type ZoneGround = {
  /** マスのバイト。届いていないマスは null。 */
  byteAt: (at: Tile) => number | null;
  /** 道路のマスへ toward の向きに面した間口から、奥へ塗れるマスの数。面せなければ 0（`zoneDepthFrom`）。 */
  depthFrom: (road: Tile, toward: Tile) => number;
};

const SIDES: readonly Tile[] = [
  { x: -1, y: 0 },
  { x: 1, y: 0 },
  { x: 0, y: -1 },
  { x: 0, y: 1 },
];

const zoneOf = (byte: number): number => (byte >> TILE_ZONE_SHIFT) & 7;
const step = (t: Tile, d: Tile, n: number): Tile => ({ x: t.x + d.x * n, y: t.y + d.y * n });

/** 長方形の、side の側の辺のマス。 */
function edgeOf({ min, max }: TileBox, side: Tile): Tile[] {
  const tiles: Tile[] = [];
  if (side.x !== 0) {
    for (let y = min.y; y <= max.y; y++) {
      tiles.push({ x: side.x < 0 ? min.x : max.x, y });
    }
  } else {
    for (let x = min.x; x <= max.x; x++) {
      tiles.push({ x, y: side.y < 0 ? min.y : max.y });
    }
  }
  return tiles;
}

const contains = ({ min, max }: TileBox, t: Tile): boolean =>
  t.x >= min.x && t.x <= max.x && t.y >= min.y && t.y <= max.y;

/** 道路の近くの、建物のない空いたマスか。 */
function isEmpty(byteAt: ZoneGround["byteAt"], t: Tile): boolean {
  const b = byteAt(t);
  return b !== null && (b & TILE_ZONABLE) !== 0 && (b & TILE_BUILDING) === 0;
}

/** box を zone で塗ると、t がどれかの向きの道路から途切れずに続くか。 */
function reachable(t: Tile, box: TileBox, zone: number, { byteAt, depthFrom }: ZoneGround) {
  return SIDES.some((d) => {
    for (let n = 1; n <= MAX_DEPTH; n++) {
      const at = step(t, d, n);
      if (depthFrom(at, d) >= n) {
        return true;
      }
      if (!isEmpty(byteAt, at) || !(contains(box, at) || zoneOf(byteAt(at) ?? 0) === zone)) {
        return false;
      }
    }
    return false;
  });
}

/**
 * box を zone で塗ると実際に塗れるマスを、横に続くひとまとまりごとに返す。中核の `paint_zone` と同じ決まりである。
 * 広い範囲を引きずるあいだ何度も呼ぶので、道路から奥へ 1 列ずつなぞり、1 マスを向きごとに 1 回だけ見る。
 */
export function paintableRuns(box: TileBox, zone: number, ground: ZoneGround): TileBox[] {
  const { byteAt, depthFrom } = ground;
  const { min, max } = box;
  const width = max.x - min.x + 1;
  const can = new Uint8Array(width * (max.y - min.y + 1));
  for (const side of SIDES) {
    const length = side.x !== 0 ? width : max.y - min.y + 1;
    for (const edge of edgeOf(box, side)) {
      // 手前の道路から、あと何マス奥まで塗れるか
      let left = 0;
      for (let n = MAX_DEPTH; n > -length; n--) {
        const t = step(edge, side, n);
        if (!isEmpty(byteAt, t)) {
          left = depthFrom(t, side);
          continue;
        }
        const inside = n <= 0;
        if (left > 0 && inside) {
          can[(t.y - min.y) * width + t.x - min.x] = 1;
        }
        left = inside || zoneOf(byteAt(t) ?? 0) === zone ? Math.max(0, left - 1) : 0;
      }
    }
  }
  const runs: TileBox[] = [];
  for (let y = min.y; y <= max.y; y++) {
    let from: number | null = null;
    for (let x = min.x; x <= max.x + 1; x++) {
      const painted = x <= max.x && can[(y - min.y) * width + x - min.x] === 1;
      if (painted && from === null) {
        from = x;
      } else if (!painted && from !== null) {
        runs.push({ min: { x: from, y }, max: { x: x - 1, y } });
        from = null;
      }
    }
  }
  return runs;
}

/**
 * どこかの辺を 1〜3 マス先の道路の際まで伸ばすと、引いた範囲のうち塗れるマスが増えるとき、
 * いちばん増える辺を伸ばして返す。増えなければ、そのまま返す。
 * 伸ばす所に別の区画があるときは、頼まれていない塗り替えになるので伸ばさない。
 */
export function snapZoneToRoad(
  box: TileBox,
  zone: number,
  ground: ZoneGround,
  maxSide: number,
): TileBox {
  const { byteAt, depthFrom } = ground;
  const { min, max } = box;
  let best: { side: Tile; gap: number; gain: number } | null = null;
  for (const side of SIDES) {
    const edge = edgeOf(box, side);
    // 道路まで gap マス空いた列で、伸ばすと新しく塗れるようになるマスの数
    const gains = new Array<number>(ZONE_SNAP_GAP + 1).fill(0);
    for (const start of edge) {
      let gap = 0;
      while (gap <= ZONE_SNAP_GAP && depthFrom(step(start, side, gap + 1), side) === 0) {
        gap++;
        if (!isEmpty(byteAt, step(start, side, gap))) {
          gap = ZONE_SNAP_GAP + 1;
        }
      }
      if (gap === 0 || gap > ZONE_SNAP_GAP) {
        continue;
      }
      const depth = depthFrom(step(start, side, gap + 1), side) - gap;
      for (let n = 0; n < depth; n++) {
        const t = step(start, side, -n);
        if (!contains(box, t) || !isEmpty(byteAt, t)) {
          break;
        }
        if (!reachable(t, box, zone, ground)) {
          gains[gap] = (gains[gap] ?? 0) + 1;
        }
      }
    }
    let gain = 0;
    for (let gap = 1; gap <= ZONE_SNAP_GAP; gap++) {
      const other = edge.some((t) => {
        const z = zoneOf(byteAt(step(t, side, gap)) ?? 0);
        return z !== 0 && z !== zone;
      });
      if (other) {
        break;
      }
      gain += gains[gap] ?? 0;
      if (gain > 0 && (best === null || gain > best.gain)) {
        best = { side, gap, gain };
      }
    }
  }
  if (best === null) {
    return box;
  }
  const { side, gap } = best;
  const grown = {
    min: { x: min.x - (side.x < 0 ? gap : 0), y: min.y - (side.y < 0 ? gap : 0) },
    max: { x: max.x + (side.x > 0 ? gap : 0), y: max.y + (side.y > 0 ? gap : 0) },
  };
  return grown.max.x - grown.min.x < maxSide && grown.max.y - grown.min.y < maxSide ? grown : box;
}
