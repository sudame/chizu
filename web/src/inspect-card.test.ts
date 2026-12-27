import { describe, expect, it } from "vitest";
import { burningCard, inspectCard, toneOf, upgradeMarkup } from "./inspect-card.ts";
import { type InspectDetail, parseInspectDetail } from "./inspect-detail.ts";
import type { BuildingView, FacilityView } from "./inspector.ts";

const HOME: BuildingView = {
  kind: "building",
  target: [1, 5, 0],
  zone: "ResidentialLow",
  level: 2,
  power: true,
  water: false,
  capacity: 4,
  occupied: 3,
  residents: null,
  carPlaces: null,
  environment: { score: 50, noise: 0, pollution: 0, green: 0 },
  publicQuality: null,
  nextLevelHappiness: null,
  land: { value: 25, earnings: 95 },
  rent: 0,
  haul: null,
  lot: { surface: 3, indoor: 0, surfaceParked: 1, indoorParked: 0 },
};

const DETAIL = parseInspectDetail([
  10, 20, 14, 24, 3, 1, 2, 0, 1, 1, 1, 0, 0, 1, 0, 0, 72, 90, 100, 40, 60, 20, 80, 1500, 2, 2, 2,
  -5, 20, 30, 40, 2, 1, 80, 0, 70, 1, 1, 30, 30, 40, 3, 1, 4, -5, 22, 2, 2, 1,
]) as InspectDetail;

const count = (html: string, needle: string) => html.split(needle).length - 1;

describe("burningCard", () => {
  it("消し止められそうにないときだけ、消防分署の道具を出す", () => {
    const card = (cover: number) =>
      burningCard({ x: 0, y: 0, ticksLeft: 300, cover }, "<svg></svg>");
    expect(card(49)).toContain('data-inspect-tool="service-FireHouse"');
    expect(card(50)).not.toContain("data-inspect-tool");
  });
});

describe("inspectCard", () => {
  it("住宅は、住民を 1 人ずつ人の形で並べ、色で幸福度を示す", () => {
    const html = inspectCard(HOME, DETAIL);
    expect(count(html, 'class="person ')).toBe(3);
    expect(count(html, "#i-child")).toBe(1);
    expect(html).toContain('class="person bad"');
    // 並べきれない世帯の数と、空いている部屋
    expect(html).toContain("+1");
    expect(count(html, "household empty")).toBe(1);
    expect(html).toContain('class="face good"');
  });

  it("通う先を区画の絵と人数で出し、ほかの用の行き先は通勤に数えない", () => {
    const html = inspectCard(HOME, DETAIL);
    expect(html).toContain('aria-label="工場に通う 4 人"');
    expect(html).not.toContain("店に通う");
    expect(html).toContain("約 25 分");
  });

  it("通う人がいなければ、行き先の帯を通勤とは書かない", () => {
    const purpose = '<span class="word">通勤</span><b>';
    const links = DETAIL.links.filter((l) => l.role !== "commute");
    expect(inspectCard(HOME, DETAIL)).toContain(purpose);
    const html = inspectCard(HOME, { ...DETAIL, links });
    expect(html).toContain('<span class="word">用事</span>');
    expect(html).not.toContain(purpose);
  });

  it("届いていない水道を目立たせる", () => {
    const html = inspectCard(HOME, DETAIL);
    expect(html).toContain('class="supply ok" title="電気が届いている"');
    expect(html).toContain('class="supply missing" title="水道が届いていない"');
  });

  it("職場は、働く人の棒と、店なら客の数を出す", () => {
    const shop = inspectCard({ ...HOME, zone: "Commercial" }, DETAIL);
    expect(shop).toContain('aria-label="働く人 3 / 4"');
    expect(shop).toContain("いま店にいる客");
    expect(inspectCard({ ...HOME, zone: "Office" }, DETAIL)).not.toContain("いま店にいる客");
  });

  it("受け持ちがいっぱいの診療所は、棒を赤くする", () => {
    const clinic: FacilityView = {
      kind: "facility",
      target: [2, 1, 1],
      service: "Clinic",
      capacity: 0,
      upkeepPerDay: 1800,
      parking: null,
      upgrade: null,
      public: { served: 1500, capacity: 1500, reach: 64 },
    };
    expect(inspectCard(clinic, null)).toContain('class="gauge bad" title="受け持つ住民"');
  });

  it("公園は、いま遊びに来ている人の数を出す", () => {
    const park: FacilityView = {
      kind: "facility",
      target: [2, 1, 1],
      service: "SmallPark",
      capacity: 0,
      upkeepPerDay: 100,
      parking: null,
      upgrade: null,
      public: null,
    };
    expect(inspectCard(park, DETAIL)).toContain("いま遊びに来ている人");
    expect(inspectCard({ ...park, service: "Landfill" }, DETAIL)).not.toContain("いま遊びに");
  });
});

describe("toneOf", () => {
  it("点の高い順に、良い、ふつう、悪いに分ける", () => {
    expect([65, 64, 40, 39].map(toneOf)).toEqual(["good", "mid", "mid", "bad"]);
  });
});

describe("upgradeMarkup", () => {
  const offer = {
    note: "",
    button: "",
    service: "PowerPlant" as const,
    level: 2,
    capacity: [3600, 10_800] as [number, number],
    upkeepPerDay: [1200, 3600] as [number, number],
    cleaner: 0,
    cost: 120_000,
    population: 0,
    command: null,
  };

  it("いまの値と改良したあとの値を矢印でつなぎ、ボタンに費用を出す", () => {
    const { note, button } = upgradeMarkup(offer);
    expect(note).toMatch(/供給量.*3,600.*#i-next.*10,800/);
    expect(note).toMatch(/維持費.*−1,200.*#i-next.*−3,600/);
    expect(note).toContain('aria-label="維持費 −1,200 から −3,600/日 へ"');
    expect(note).not.toContain("汚染");
    expect(button).toMatch(/段 2 に改良.*120,000/);
  });

  it("人口が足りないあいだは、費用の代わりに要る人口を出す", () => {
    const { note, button } = upgradeMarkup({ ...offer, cleaner: 60, population: 2500 });
    expect(note).toMatch(/騒音・汚染.*−60%/);
    expect(button).toMatch(/#i-people.*2,500/);
    expect(button).not.toContain("120,000");
  });
});
