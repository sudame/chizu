// 押した建物や施設に関わる人の内訳と、その人たちの行き先か家。chizu-wasm の inspect_detail の数を読む。

/** 見出しの数の個数と、線 1 本の数の個数。chizu-wasm の inspect_detail::HEADER と LINK と同じ。 */
export const DETAIL_HEADER = 31;
export const LINK_LENGTH = 5;

export const LIFE_STAGES = ["child", "adult", "elder"] as const;
export type LifeStage = (typeof LIFE_STAGES)[number];

/** 線の意味。chizu-wasm の inspect_detail::Role の番号の順。 */
const ROLES = ["commute", "shopping", "service", "parking", "travel"] as const;
export type LinkRole = (typeof ROLES)[number];

export type Person = { stage: LifeStage; happiness: number };

/** 押したものとつながる建物。x と y は建物の中心で、マスの単位。 */
export type InspectLink = { x: number; y: number; zone: number; role: LinkRole; count: number };

export type Rect = { minX: number; minY: number; maxX: number; maxY: number };

/** いま居る場所ごとの人数。 */
export type Places = {
  home: number;
  work: number;
  shop: number;
  walking: number;
  driving: number;
  riding: number;
};

/** 幸福度の平均と、点ごとの平均。 */
export type Happiness = {
  total: number;
  commute: number;
  services: number;
  parking: number;
  wealth: number;
  environment: number;
  public: number;
};

export type InspectDetail = {
  area: Rect;
  /** 住宅なら住民、職場なら働く人の数。施設と駅では 0。 */
  people: number;
  stages: Record<LifeStage, number>;
  /** 職のない働く年齢の人。 */
  jobless: number;
  places: Places;
  /** 店の中にいる客。 */
  customers: number;
  happiness: Happiness | null;
  /** 通勤の時間の平均（時計の秒）。 */
  commuteSeconds: number | null;
  /** 世帯ごとの住民。多い建物では、はじめの世帯だけが届く。 */
  households: Person[][];
  /** 人数の多い順の線。多いときは、はじめの線だけが届く。 */
  links: InspectLink[];
  linkTotal: number;
  /** 押したものと、届かなかったぶんも含めてつながる建物のすべてを囲む範囲。 */
  bounds: Rect;
};

/** 数の並びの `from` から、線を `count` 本読む。 */
export function parseLinks(data: ArrayLike<number>, from: number, count: number): InspectLink[] {
  const at = (i: number) => data[i] ?? 0;
  return Array.from({ length: count }, (_, k): InspectLink => {
    const l = from + k * LINK_LENGTH;
    return {
      x: at(l),
      y: at(l + 1),
      zone: at(l + 2),
      role: ROLES[at(l + 3) - 1] ?? "commute",
      count: at(l + 4),
    };
  });
}

/** 線を区画ごとにまとめた、区画の番号と数の組。数の多い順に並べる。 */
export function zonesByCount(links: readonly InspectLink[]): [number, number][] {
  const sums = new Map<number, number>();
  for (const l of links) {
    sums.set(l.zone, (sums.get(l.zone) ?? 0) + l.count);
  }
  return [...sums].sort((a, b) => b[1] - a[1]);
}

/** 数の並びを読む。空か、長さが合わなければ null。 */
export function parseInspectDetail(data: ArrayLike<number>): InspectDetail | null {
  if (data.length < DETAIL_HEADER) {
    return null;
  }
  const at = (i: number) => data[i] ?? 0;
  const households: Person[][] = [];
  let i = DETAIL_HEADER;
  for (let h = 0; h < at(24); h++) {
    const members: Person[] = [];
    const size = at(i++);
    for (let k = 0; k < size; k++, i += 2) {
      members.push({ stage: LIFE_STAGES[at(i)] ?? "adult", happiness: at(i + 1) });
    }
    households.push(members);
  }
  if (i + at(26) * LINK_LENGTH !== data.length) {
    return null;
  }
  const links = parseLinks(data, i, at(26));
  return {
    area: { minX: at(0), minY: at(1), maxX: at(2), maxY: at(3) },
    people: at(4),
    stages: { child: at(5), adult: at(6), elder: at(7) },
    jobless: at(8),
    places: {
      home: at(9),
      work: at(10),
      shop: at(11),
      walking: at(12),
      driving: at(13),
      riding: at(14),
    },
    customers: at(15),
    happiness:
      at(16) < 0
        ? null
        : {
            total: at(16),
            commute: at(17),
            services: at(18),
            parking: at(19),
            wealth: at(20),
            environment: at(21),
            public: at(22),
          },
    commuteSeconds: at(23) < 0 ? null : at(23),
    households,
    links,
    linkTotal: at(25),
    bounds: { minX: at(27), minY: at(28), maxX: at(29), maxY: at(30) },
  };
}
