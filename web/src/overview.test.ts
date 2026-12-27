import { describe, expect, test } from "vitest";
import {
  agesText,
  formatHappiness,
  formatNextMilestone,
  formatPopulation,
  formatRemaining,
  happinessParts,
  MilestoneTracker,
  parseOverview,
  scoreLevel,
} from "./overview.ts";

// 区画ごとの数（4 種類 × 3）。駐車場と環境の点数はそのあとにある
const blocks = Array<number>(12).fill(0);

// 人口、幸福度、通勤、生活サービス、暮らし向き、段階、次の人口、いまの枠、次の枠、区画ごとの数、駐車場、環境、土地の値段、買った数、公共サービス、
// 受け取った祝い金、次の段階までの祝い金、公共サービスの動く割合
const at = (population: number, milestone: number, slots: number, rewards = 0) =>
  parseOverview([
    population,
    64,
    80,
    90,
    41,
    milestone,
    600,
    slots,
    slots + 4,
    ...blocks,
    70,
    55,
    75_000,
    1,
    95,
    rewards,
    rewards + 20_000,
    100,
  ]);

describe("overview", () => {
  test("年齢の区分ごとに、割合と人数を出す", () => {
    expect(agesText([600, 2100, 300])).toEqual([
      { percent: "20%", text: "子ども 600 人（20%）" },
      { percent: "70%", text: "働く年齢の人 2,100 人（70%）" },
      { percent: "10%", text: "高齢の人 300 人（10%）" },
    ]);
    expect(agesText([0, 0, 0])).toEqual([]);
  });

  test("overview の並びを読む", () => {
    expect(
      parseOverview([
        ...[300, 64, 80, 90, 41, 1, 600, 9, 13],
        ...blocks,
        ...[70, 55, 75_000, 1, 95, 10_000, 30_000, 60, 60, 210, 30, 2],
      ]),
    ).toEqual({
      population: 300,
      happiness: 64,
      commute: 80,
      services: 90,
      parking: 70,
      wealth: 41,
      environment: 55,
      public: 95,
      milestone: 1,
      nextPopulation: 600,
      slots: 9,
      nextSlots: 13,
      rewards: 10_000,
      nextRewards: 30_000,
      publicFunding: 60,
      chunkPrice: 75_000,
      bought: 1,
      ages: [60, 210, 30],
      goalSlots: 2,
    });
  });

  test("人口と幸福度を桁区切りで整形する", () => {
    const o = parseOverview([12_345, 64]);
    expect(formatPopulation(o)).toBe("人口 12,345");
    expect(formatHappiness(o)).toBe("幸福度 64 / 100");
  });

  test("点数の段は 40 と 70 で変わる", () => {
    expect([39, 40, 69, 70].map(scoreLevel)).toEqual(["bad", "low", "low", "good"]);
  });

  test("次の段階までの残りを出す", () => {
    expect(formatRemaining(parseOverview([100, 50, 0, 0, 0, 0, 250, 6, 9]))).toBe(
      "次の段階まであと 150 人",
    );
  });

  test("残りが負にならない", () => {
    expect(formatRemaining(parseOverview([300, 50, 0, 0, 0, 0, 250, 6, 9]))).toBe(
      "次の段階まであと 0 人",
    );
  });

  test("次の段階で増える枠を出す", () => {
    expect(
      formatNextMilestone(
        parseOverview([100, 50, 0, 0, 0, 0, 250, 6, 9, ...Array(18).fill(0), 10_000]),
      ),
    ).toBe(
      "250 人に届くと、祝い金 10,000 を受け取り、買える土地の枠が 3 増える。政策「公園の手入れ」を収支のパネルで入れられるようになる",
    );
  });

  test("次の段階で使えるようになるものも出す", () => {
    expect(formatNextMilestone(at(300, 1, 9))).toBe(
      "600 人に届くと、祝い金 20,000 を受け取り、買える土地の枠が 4 増える。発電所と浄水場を段 2 に改良できるようになる",
    );
  });

  test("幸福度の内訳は通勤・生活サービス・駐車場・暮らし向き・環境・公共サービスの順", () => {
    expect(happinessParts(at(0, 0, 6)).map((p) => p.text)).toEqual([
      "通勤 80 / 100",
      "生活サービス 90 / 100",
      "駐車場 70 / 100",
      "暮らし向き 41 / 100",
      "環境 55 / 100",
      "公共サービス 95 / 100",
    ]);
  });
});

describe("MilestoneTracker", () => {
  test("最初に見た値は、すでに届いた段階でも知らせない", () => {
    expect(new MilestoneTracker().observe(at(700, 2, 13))).toBeNull();
  });

  test("段階が上がったら届いたことと増えた枠を知らせる", () => {
    const t = new MilestoneTracker();
    expect(t.observe(at(240, 0, 6))).toBeNull();
    expect(t.observe(at(240, 0, 6))).toBeNull();
    expect(t.observe(at(251, 1, 9, 10_000))).toMatchObject({
      headline: "人口が段階 1 に届いた",
      detail:
        "祝い金 10,000 を受け取った。買える土地の枠が 3 増えて 9 になった。政策「公園の手入れ」を収支のパネルで入れられるようになった",
      reward: 10_000,
      slots: 3,
      gifts: [{ icons: ["i-leaf"], note: "" }],
    });
    // 同じ段階の間は知らせない
    expect(t.observe(at(260, 1, 9))).toBeNull();
  });

  test("一度に何段階も進んだら、増えた枠をまとめて知らせる", () => {
    const t = new MilestoneTracker();
    t.observe(at(10, 0, 6));
    expect(t.observe(at(1_300, 3, 18, 60_000))?.detail).toBe(
      "祝い金 60,000 を受け取った。買える土地の枠が 12 増えて 18 になった。政策「公園の手入れ」を収支のパネルで入れられるようになった。発電所と浄水場を段 2 に改良できるようになった。政策「静かな舗装」を収支のパネルで入れられるようになった",
    );
  });

  test("絵に添える人口は、届く前に目標だった人口にする", () => {
    const t = new MilestoneTracker();
    t.observe(parseOverview([240, 50, 0, 0, 0, 0, 250, 6, 9]));
    expect(t.observe(at(251, 1, 9))?.goal).toBe(250);
    // 何段階も進んだら、届いた人口は分からない
    expect(t.observe(at(1_300, 3, 18))?.goal).toBeNull();
  });

  test("人口が減っても段階は戻らないので知らせない", () => {
    const t = new MilestoneTracker();
    t.observe(at(300, 1, 9));
    expect(t.observe(at(100, 1, 9))).toBeNull();
  });
});
