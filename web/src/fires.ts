// 街の火事。燃えている建物は地図に炎で描き、焼け落ちた建物があれば知らせを出す。

import type { Tile } from "./map/roads.ts";
import type { Notice } from "./notice-center.ts";

/** 火事の並びの、位置の前にある固定の個数。chizu-wasm の fires の並びに合わせる。 */
const FIRES_FIXED = 2;

export type Fires = {
  /** 燃えている建物の真ん中。 */
  burning: Tile[];
  /** 直近の 1 日に消し止めた数。 */
  saved: number;
  /** 直近の 1 日に焼け落ちた建物のあったマス。新しい順に並ぶ。 */
  burnt: Tile[];
};

/** 火事の並びの形をしているか。 */
export function isFires(v: unknown): v is number[] {
  return (
    Array.isArray(v) &&
    v.every((x) => typeof x === "number") &&
    v.length >= FIRES_FIXED &&
    v.length % 2 === 0 &&
    v.length >= FIRES_FIXED + (v[0] ?? 0) * 2
  );
}

export function parseFires(values: readonly number[]): Fires {
  const [burning = 0, saved = 0, ...rest] = values;
  const tiles: Tile[] = [];
  for (let i = 0; i + 1 < rest.length; i += 2) {
    tiles.push({ x: rest[i] as number, y: rest[i + 1] as number });
  }
  return { burning: tiles.slice(0, burning), saved, burnt: tiles.slice(burning) };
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
