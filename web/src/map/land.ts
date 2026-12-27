// 土地を買う道具で、買える土地を挙げ、指した土地が買えるかと値段を、押す前に見せる。

import type { Overview } from "../overview.ts";

/** 押す前に見せる文と、買ってあるか、買えないか、買えるか。 */
export type LandOffer = { state: "owned" | "denied" | "ok"; text: string };

/** 買った土地のチャンク。`parseLand` が作る。 */
export type Land = { cx: number; cy: number }[];

/** chizu-wasm の owned_chunks の並びを読む。 */
export function parseLand(values: readonly number[]): Land {
  return Array.from({ length: Math.floor(values.length / 2) }, (_, i) => ({
    cx: values[i * 2] ?? 0,
    cy: values[i * 2 + 1] ?? 0,
  }));
}

/** 買った土地に辺で接していて、まだ買っていない土地。 */
export function landBeside(land: Land): Land {
  const key = (cx: number, cy: number) => `${cx},${cy}`;
  const seen = new Set(land.map((c) => key(c.cx, c.cy)));
  const out: Land = [];
  for (const { cx, cy } of land) {
    for (const [x, y] of [
      [cx + 1, cy],
      [cx - 1, cy],
      [cx, cy + 1],
      [cx, cy - 1],
    ] as const) {
      if (!seen.has(key(x, y))) {
        seen.add(key(x, y));
        out.push({ cx: x, cy: y });
      }
    }
  }
  return out;
}

const n = (v: number) => v.toLocaleString("ja-JP");

/**
 * 指したチャンクを買えるか。順は中核の `World::check_buy_chunk` と同じで、最後に所持金を見る。
 * `owned` は、買った土地がまだ届いていなければ null を返す。分からないときは断らず、値段だけを見せる。
 */
export function landOffer(
  owned: (cx: number, cy: number) => boolean | null,
  at: { cx: number; cy: number },
  overview: Pick<Overview, "chunkPrice" | "bought" | "slots" | "nextPopulation"> | null,
  money: number,
): LandOffer {
  if (owned(at.cx, at.cy) === true) {
    return { state: "owned", text: "もう買ってある土地" };
  }
  const around = [
    owned(at.cx + 1, at.cy),
    owned(at.cx - 1, at.cy),
    owned(at.cx, at.cy + 1),
    owned(at.cx, at.cy - 1),
  ];
  if (around.every((o) => o === false)) {
    return { state: "denied", text: "買えない：買った土地に接していない" };
  }
  if (overview === null) {
    return { state: "ok", text: "" };
  }
  const left = overview.slots - overview.bought;
  if (left <= 0) {
    return {
      state: "denied",
      text: `買えない：買える土地の枠がない。人口が ${n(overview.nextPopulation)} 人に届くか、街の目標を達成すると増える`,
    };
  }
  const price = `値段 ${n(overview.chunkPrice)}・買える土地の残り ${n(left)}`;
  return money < overview.chunkPrice
    ? { state: "denied", text: `買えない：所持金が足りない・${price}` }
    : { state: "ok", text: `押すと買う：${price}` };
}
