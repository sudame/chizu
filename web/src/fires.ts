// 街の火事。燃えている建物は地図に炎で描き、焼け落ちた建物があれば知らせを出す。

import type { Tile } from "./map/roads.ts";
import type { Notice } from "./notice-center.ts";

/** 火事の並びの、位置の前にある固定の個数。chizu-wasm の fires の並びに合わせる。 */
const FIRES_FIXED = 2;
/** 燃えている建物 1 棟の数の個数。 */
const BURNING_STRIDE = 4;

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

export type Fires = {
  burning: Burning[];
  /** 直近の 1 日に消し止めた数。 */
  saved: number;
  /** 直近の 1 日に焼け落ちた建物のあったマス。新しい順に並ぶ。 */
  burnt: Tile[];
};

/** 建物の真ん中から、道路に面したマスまでの距離の上限（マス）。 */
const LOT_REACH = 6;

/** 火事の並びの形をしているか。 */
export function isFires(v: unknown): v is number[] {
  return (
    Array.isArray(v) &&
    v.every((x) => typeof x === "number") &&
    v.length >= FIRES_FIXED &&
    v.length % 2 === 0 &&
    v.length >= FIRES_FIXED + (v[0] ?? 0) * BURNING_STRIDE
  );
}

export function parseFires(values: readonly number[]): Fires {
  const [burning = 0, saved = 0, ...rest] = values;
  const at = (i: number) => rest[i] ?? 0;
  const burnt: Tile[] = [];
  for (let i = burning * BURNING_STRIDE; i + 1 < rest.length; i += 2) {
    burnt.push({ x: at(i), y: at(i + 1) });
  }
  return {
    burning: Array.from({ length: burning }, (_, k) => {
      const i = k * BURNING_STRIDE;
      return { x: at(i), y: at(i + 1), ticksLeft: at(i + 2), cover: at(i + 3) };
    }),
    saved,
    burnt,
  };
}

/** 焼け落ちた建物があるときの知らせ。燃えているだけのあいだは、地図の炎だけで伝える。 */
export function fireNotices({ saved, burnt }: Fires): Notice[] {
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

/** 前の火事から、終わった火事とその終わり方を求める。 */
export function endedFires(before: Fires, now: Fires): { at: Tile; saved: boolean }[] {
  const same = (a: Tile) => (b: Tile) => a.x === b.x && a.y === b.y;
  const newlyBurnt = now.burnt.filter((b) => !before.burnt.some(same(b)));
  // 焼け跡の位置は道路に面したマスで、建物の真ん中とは少し離れる
  const near = (a: Tile, b: Tile) =>
    Math.max(Math.abs(a.x - b.x), Math.abs(a.y - b.y)) <= LOT_REACH;
  return before.burning
    .filter((b) => !now.burning.some(same(b)))
    .flatMap((b): { at: Tile; saved: boolean }[] => {
      if (newlyBurnt.some((t) => near(t, b))) {
        return [{ at: b, saved: false }];
      }
      // 取り壊した建物の火事は、どちらの数にも入らないので何も示さない
      return now.saved > before.saved ? [{ at: b, saved: true }] : [];
    });
}
