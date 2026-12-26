// 土地を買う道具で、指した土地が買えるかと値段を、押す前に見せる。

import type { Overview } from "../overview.ts";

/** 押す前に見せる文と、買ってあるか、買えないか、買えるか。 */
export type LandOffer = { state: "owned" | "denied" | "ok"; text: string };

const n = (v: number) => v.toLocaleString("ja-JP");

/**
 * 指したチャンクを買えるか。順は中核の `World::check_buy_chunk` と同じで、最後に所持金を見る。
 * `owned` は、手元にないチャンクなら null を返す。分からないときは断らず、値段だけを見せる。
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
      text: `買えない：買える土地の枠がない。人口が ${n(overview.nextPopulation)} 人に届くと増える`,
    };
  }
  const price = `値段 ${n(overview.chunkPrice)}・買える土地の残り ${n(left)}`;
  return money < overview.chunkPrice
    ? { state: "denied", text: `買えない：所持金が足りない・${price}` }
    : { state: "ok", text: `押すと買う：${price}` };
}
