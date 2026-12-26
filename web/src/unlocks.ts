// 人口のマイルストーンで使えるようになるもの。一覧は unlocks.json にあり、Rust 側のテストが中核の表と突き合わせる。
import table from "./protocol/unlocks.json" with { type: "json" };

export type Unlock = { milestone: number; kind: string; level: number };

const UNLOCKS: readonly Unlock[] = table;

/** 使えるようになるものの言い方。「〜できる」の形で終える。 */
export function unlockText(unlock: Unlock): string {
  return `発電所と浄水場を段 ${unlock.level} に改良できる`;
}

/** 段階 after より後、through までのあいだに使えるようになるものの文。 */
export function unlocksBetween(after: number, through: number): string[] {
  return UNLOCKS.filter((u) => u.milestone > after && u.milestone <= through).map(unlockText);
}
