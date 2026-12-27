// 街の火事。燃えている建物は地図に炎で描き、焼け落ちた建物があれば知らせを出す。

import type { Tile } from "./map/roads.ts";
import type { Notice } from "./notice-center.ts";

/** 燃えている建物と終わった火事の、1 件の数の個数。chizu-wasm の fires の並びに合わせる。 */
const STRIDE = 4;

/** 燃えている建物。x と y は建物の真ん中である。 */
export type Burning = Tile & {
  /** 燃え終わるまでの tick。 */
  ticksLeft: number;
  /** 消防の届き方。消し止める割合（%）でもある。 */
  cover: number;
};

/** 燃えている時間（tick）。chizu-core の BURN_TICKS と同じである。 */
export const BURN_TICKS = 600;
/** ゲーム内の 1 分の tick。 */
export const BURNING_MINUTE_TICKS = 5;
export const BURN_MINUTES = BURN_TICKS / BURNING_MINUTE_TICKS;

/** 消防が、焼け落ちるよりも消し止める見込みのほうが高いか。 */
export const savedLikely = (cover: number) => cover >= 50;

/** 終わった火事。x と y は、建物の道路に面したマスである。 */
export type Ended = Tile & {
  tick: number;
  /** 消し止めたか。偽なら焼け落ちた。 */
  saved: boolean;
};

export type Fires = {
  burning: Burning[];
  /** 直近の 1 日に終わった火事。新しい順に並ぶ。 */
  ended: Ended[];
};

/** 焼け落ちた建物のあったマス。新しい順に並ぶ。 */
export const burntSites = ({ ended }: Fires): Tile[] =>
  ended.filter((e) => !e.saved).map(({ x, y }) => ({ x, y }));

/** 建物の真ん中から、道路に面したマスまでの距離の上限（マス）。 */
const LOT_REACH = 6;

/** 火事の並びの形をしているか。 */
export function isFires(v: unknown): v is number[] {
  return (
    Array.isArray(v) &&
    v.every((x) => typeof x === "number") &&
    v.length % STRIDE === 1 &&
    v.length >= 1 + (v[0] ?? 0) * STRIDE
  );
}

export function parseFires(values: readonly number[]): Fires {
  const burning: Burning[] = [];
  const ended: Ended[] = [];
  for (let i = 1; i < values.length; i += STRIDE) {
    const [a = 0, b = 0, c = 0, d = 0] = values.slice(i, i + STRIDE);
    if (burning.length < (values[0] ?? 0)) {
      burning.push({ x: a, y: b, ticksLeft: c, cover: d });
    } else {
      ended.push({ tick: a, x: b, y: c, saved: d === 1 });
    }
  }
  return { burning, ended };
}

/** 焼け落ちた建物があるときの知らせ。燃えているだけのあいだは、地図の炎だけで伝える。 */
export function fireNotices(fires: Fires): Notice[] {
  const burnt = burntSites(fires);
  const saved = fires.ended.length - burnt.length;
  if (burnt.length === 0) {
    return [];
  }
  return [
    {
      id: "fire",
      key: "burnt",
      headline: "火事で建物が焼け落ちた",
      details: [
        `この 1 日に ${burnt.length} 棟が焼け落ち、${saved} 棟を消し止めた`,
        "消防がよく届く建物ほど消し止められる。焼け跡の近くに消防分署か消防署を置く",
      ],
      jump: { label: "焼け跡へ移動", targets: burnt, ordered: true },
    },
  ];
}

/** 前に見たときのあとに終わった火事を、印を出す位置とともに返す。 */
export function newlyEnded(before: Fires, now: Fires): { at: Tile; saved: boolean }[] {
  return now.ended
    .filter((e) => !before.ended.some((b) => b.tick === e.tick && b.x === e.x && b.y === e.y))
    .map((e) => {
      // 終わった火事が持つのは道路に面したマスなので、炎を出していた建物の真ん中を探す
      const reach = (b: Tile) => Math.max(Math.abs(e.x - b.x), Math.abs(e.y - b.y));
      const from = before.burning
        .filter((b) => reach(b) <= LOT_REACH)
        .sort((a, b) => reach(a) - reach(b))[0];
      const { x, y } = from ?? { x: e.x + 0.5, y: e.y + 0.5 };
      return { at: { x, y }, saved: e.saved };
    });
}
