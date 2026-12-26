// 人口のマイルストーンで使えるようになるもの。一覧は unlocks.json にあり、Rust 側のテストが中核の表と突き合わせる。
import type { PolicyName } from "./protocol/messages.ts";
import table from "./protocol/unlocks.json" with { type: "json" };

export type Unlock = { milestone: number; kind: string; level?: number; policy?: string };

const UNLOCKS: readonly Unlock[] = table;

/** 街の政策の名前と効き目。並びは chizu-core の Policy と同じである。 */
export const POLICIES: readonly { policy: PolicyName; label: string; effect: string }[] = [
  { policy: "ParkCare", label: "公園の手入れ", effect: "公園から届く緑が 1.5 倍になる" },
  { policy: "QuietRoads", label: "静かな舗装", effect: "道路の騒音が 6 割減る" },
  {
    policy: "CleanIndustry",
    label: "工場の公害対策",
    effect: "工業の建物と発電所の騒音と汚染が半分になる",
  },
];

/** 使えるようになるものの言い方。「〜できる」の形で終える。 */
export function unlockText(unlock: Unlock): string {
  if (unlock.kind === "policy") {
    const label = POLICIES.find((p) => p.policy === unlock.policy)?.label ?? "新しい政策";
    return `政策「${label}」を収支のパネルで入れられる`;
  }
  return `発電所と浄水場を段 ${unlock.level} に改良できる`;
}

/** 段階 milestone までに、発電所と浄水場の改良が使えるようになっているか。 */
export function canUpgradeAt(milestone: number): boolean {
  return UNLOCKS.some((u) => u.kind === "facilityLevel" && u.milestone <= milestone);
}

/** 段階 after より後、through までのあいだに使えるようになるものの文。 */
export function unlocksBetween(after: number, through: number): string[] {
  return UNLOCKS.filter((u) => u.milestone > after && u.milestone <= through).map(unlockText);
}
