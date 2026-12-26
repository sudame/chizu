import { describe, expect, it } from "vitest";
import { inspectCard, toneOf } from "./inspect-card.ts";
import { type InspectDetail, parseInspectDetail } from "./inspect-detail.ts";
import type { BuildingView, FacilityView, StationView } from "./inspector.ts";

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
  lot: { surface: 3, indoor: 0, surfaceParked: 1, indoorParked: 0 },
};

const DETAIL = parseInspectDetail([
  10, 20, 14, 24, 3, 1, 2, 0, 1, 1, 1, 0, 0, 1, 0, 0, 72, 90, 100, 40, 60, 20, 80, 1500, 2, 2, 2,
  -5, 20, 30, 40, 2, 1, 80, 0, 70, 1, 1, 30, 30, 40, 3, 1, 4, -5, 22, 2, 2, 1,
]) as InspectDetail;

const count = (html: string, needle: string) => html.split(needle).length - 1;

describe("inspectCard", () => {
  it("住宅は、住民を 1 人ずつ人の形で並べ、色で幸福度を示す", () => {
    const html = inspectCard(HOME, DETAIL, null);
    expect(count(html, 'class="person ')).toBe(3);
    expect(count(html, "#i-child")).toBe(1);
    expect(html).toContain('class="person bad"');
    // 並べきれない世帯の数と、空いている部屋
    expect(html).toContain("+1");
    expect(count(html, "household empty")).toBe(1);
    expect(html).toContain('class="face good"');
  });

  it("通う先を区画の絵と人数で出し、買い物の行き先は通勤に数えない", () => {
    const html = inspectCard(HOME, DETAIL, null);
    expect(html).toContain('aria-label="工場に通う 4 人"');
    expect(html).not.toContain("店に通う");
    expect(html).toContain("約 25 分");
  });

  it("届いていない水道を目立たせる", () => {
    const html = inspectCard(HOME, DETAIL, null);
    expect(html).toContain('class="supply ok" title="電気が届いている"');
    expect(html).toContain('class="supply missing" title="水道が届いていない"');
  });

  it("職場は、働く人の棒と、店なら客の数を出す", () => {
    const shop = inspectCard({ ...HOME, zone: "Commercial" }, DETAIL, null);
    expect(shop).toContain('aria-label="働く人 3 / 4"');
    expect(shop).toContain("いま店にいる客");
    expect(inspectCard({ ...HOME, zone: "Office" }, DETAIL, null)).not.toContain("いま店にいる客");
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
    expect(inspectCard(clinic, null, null)).toContain('class="gauge bad" title="受け持つ住民"');
  });

  it("駅は、待っている人と路線の色を出す", () => {
    const station: StationView = {
      kind: "station",
      target: [3, 0, 0],
      waiting: 12,
      boarded: 5,
      alighted: 6,
      households: 40,
      carless: 0,
      workers: 9,
      leftBehind: true,
      lines: [0, 1],
      walkedIn: 0,
      walkSeconds: null,
      walkGapSeconds: null,
    };
    const html = inspectCard(station, null, { boarded: 2, alighted: 3, fullDay: true });
    expect(html).toContain("乗りきれずに残った");
    expect(count(html, "line-chip")).toBe(2);
    expect(html).toContain('aria-label="今日乗った人 2"');
  });
});

describe("toneOf", () => {
  it("点の高い順に、良い、ふつう、悪いに分ける", () => {
    expect([65, 64, 40, 39].map(toneOf)).toEqual(["good", "mid", "mid", "bad"]);
  });
});
