// 人口のマイルストーンで使えるようになるもの。一覧は unlocks.json にあり、Rust 側のテストが中核の表と突き合わせる。
import type { PolicyName, ServiceName } from "./protocol/messages.ts";
import table from "./protocol/unlocks.json" with { type: "json" };

export type Unlock = {
  milestone: number;
  kind: string;
  level?: number;
  policy?: string;
  service?: string;
  population?: number;
};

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
  {
    policy: "BuyPower",
    label: "電気の買い足し",
    effect: "足りない電気を、発電所の供給量と同じ量まで、街の外から 1 あたり 1 日 4 で買う",
  },
  {
    policy: "HousingAid",
    label: "住まいの支援",
    effect: "高い家賃と、子どものいる世帯に手狭な集合住宅の、暮らしにくさが半分になる",
  },
];

/** 街の政策の絵。 */
export const POLICY_ICONS: Readonly<Record<PolicyName, string>> = {
  ParkCare: "i-leaf",
  QuietRoads: "i-sound",
  CleanIndustry: "i-factory",
  BuyPower: "i-plug",
  HousingAid: "i-home",
};

/** 名所の名前と絵。1 つの街に 1 つずつ建てられる。 */
export const LANDMARKS: Partial<Record<ServiceName, { label: string; icon: string }>> = {
  BotanicalGarden: { label: "植物園", icon: "i-flower" },
  ObservationTower: { label: "展望タワー", icon: "i-tower" },
  University: { label: "大学", icon: "i-university" },
  ExhibitionHall: { label: "見本市会場", icon: "i-hall" },
};

/** 段階 milestone の街で、名所 service を建てるのに要る人口。もう建てられるか、名所でなければ null。 */
export function lockedUntil(service: ServiceName, milestone: number): number | null {
  const unlock = UNLOCKS.find((u) => u.kind === "landmark" && u.service === service);
  return unlock !== undefined && unlock.milestone > milestone ? (unlock.population ?? null) : null;
}

/** 使えるようになるものの言い方。「〜できる」の形で終える。 */
export function unlockText(unlock: Unlock): string {
  if (unlock.kind === "policy") {
    const label = POLICIES.find((p) => p.policy === unlock.policy)?.label ?? "新しい政策";
    return `政策「${label}」を収支のパネルで入れられる`;
  }
  if (unlock.kind === "landmark") {
    const label = LANDMARKS[unlock.service as ServiceName]?.label ?? "新しい名所";
    return `名所「${label}」を建てられる`;
  }
  return `発電所と浄水場を段 ${unlock.level} に改良できる`;
}

/** 段階 milestone までに、発電所と浄水場の改良が使えるようになっているか。 */
export function canUpgradeAt(milestone: number): boolean {
  return UNLOCKS.some((u) => u.kind === "facilityLevel" && u.milestone <= milestone);
}

const between = (after: number, through: number): Unlock[] =>
  UNLOCKS.filter((u) => u.milestone > after && u.milestone <= through);

/** 段階 after より後、through までのあいだに使えるようになるものの文。 */
export function unlocksBetween(after: number, through: number): string[] {
  return between(after, through).map(unlockText);
}

/** 節目の知らせに並べる、もらえるもの。icons は index.html の symbol の id で、note は絵に添える数。 */
export type Gift = { icons: string[]; note: string; text: string };

/** 段階 after より後、through までのあいだに使えるようになるものの絵。 */
export function unlockGifts(after: number, through: number): Gift[] {
  return between(after, through).map((u) => {
    const text = unlockText(u);
    if (u.kind === "policy") {
      return { icons: [POLICY_ICONS[u.policy as PolicyName] ?? "i-coin"], note: "", text };
    }
    if (u.kind === "landmark") {
      return { icons: [LANDMARKS[u.service as ServiceName]?.icon ?? "i-flag"], note: "", text };
    }
    return { icons: ["i-bolt", "i-drop"], note: `段 ${u.level}`, text };
  });
}
