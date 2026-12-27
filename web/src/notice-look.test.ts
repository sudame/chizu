import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import { BUY_POWER_REASON } from "./city-panel.ts";
import { growthNotices, type Isolated } from "./growth-notice.ts";
import { BUY_POWER_FIX, fixTarget, foldCut, noticeLook } from "./notice-look.ts";

const html = readFileSync(new URL("../index.html", import.meta.url), "utf8");
const block = (blocked: number, noPower: number, noWater: number) => ({
  blocked,
  noPower,
  noWater,
});
const none = [0, 1, 2, 3].map(() => block(0, 0, 0));

describe("noticeLook", () => {
  test("止まった区画は、足りないほうの絵と施設を出す", () => {
    const of = (b: ReturnType<typeof block>) => {
      const [notice] = growthNotices([b, ...none.slice(1)], []);
      return notice === undefined ? null : noticeLook(notice);
    };
    expect(of(block(3, 3, 0))).toEqual({
      level: "bad",
      icons: ["i-bolt"],
      tools: ["service-PowerPlant"],
    });
    expect(of(block(3, 0, 3))?.tools).toEqual(["service-WaterPump"]);
    expect(of(block(3, 3, 3))?.icons).toEqual(["i-bolt", "i-drop"]);
  });

  test("区画がない知らせは、その種類の区画を塗る道具を出す", () => {
    const [notice] = growthNotices(none, [], [], [1, 3]);
    expect(notice && noticeLook(notice).tools).toEqual(["zone-Commercial", "zone-Office"]);
  });

  test("電気と水道の知らせは、理由に出た施設だけを出す", () => {
    const details = ["水道が 40 足りない。浄水場を足す"];
    expect(noticeLook({ id: "utility", key: "short:x", details })).toEqual({
      level: "bad",
      icons: ["i-drop"],
      tools: ["service-WaterPump"],
    });
    expect(noticeLook({ id: "utility", key: "low:x", details }).level).toBe("low");
  });

  test("どの知らせの絵も道具も、index.html にある", () => {
    const cut: Isolated[] = [{ x: 0, y: 0, kind: 1 }];
    const ids = [
      ...growthNotices(none, [], cut, [0, 1, 2, 3]),
      ...["parking", "carless", "rail-stopped", "rail-halted", "rail-crowded"].map((id) => ({
        id,
      })),
      ...["rail-gave-up", "rail-unused", "rail-overlap", "unknown"].map((id) => ({ id })),
    ];
    for (const notice of ids) {
      const { icons, tools } = noticeLook({ key: "", details: [], ...notice });
      expect(icons.length, notice.id).toBeGreaterThan(0);
      for (const icon of icons) {
        expect(html).toContain(`<symbol id="${icon}"`);
      }
      for (const tool of tools) {
        expect(html).toContain(`data-tool="${tool}"`);
      }
    }
  });
});

describe("fixTarget", () => {
  const targets = [
    { x: 1, y: 1, lacks: 2 },
    { x: 2, y: 2, lacks: 1 },
    { x: 3, y: 3, lacks: 3 },
  ];
  test("その道具で直せる所へ移り、もう見に来ていれば留まる", () => {
    expect(fixTarget("service-PowerPlant", targets, null)).toMatchObject({ x: 2 });
    expect(fixTarget("service-WaterPump", targets, null)).toMatchObject({ x: 1 });
    expect(fixTarget("service-PowerPlant", targets, { x: 3, y: 3 })).toMatchObject({ x: 3 });
    expect(fixTarget("service-PowerPlant", targets, { x: 1, y: 1 })).toMatchObject({ x: 2 });
    expect(fixTarget("road-Small", [{ x: 9, y: 9 }], null)).toMatchObject({ x: 9 });
    expect(fixTarget("road-Small", [], null)).toBeNull();
  });
});

test("電気を買う政策を勧める知らせには、政策へ移るボタンが並ぶ", () => {
  const details = ["電気が 5 足りない。発電所を足す", BUY_POWER_REASON];
  expect(noticeLook({ id: "utility", key: "short:x", details }).tools).toEqual([
    "service-PowerPlant",
    BUY_POWER_FIX,
  ]);
});

describe("foldCut", () => {
  const n = (id: string, key: string, headline = id, details: string[] = []) => ({
    id,
    key,
    headline,
    details,
    jump: null,
  });
  const dark = n("utility", "short:x", "届いていない建物", [
    "電気が 5 足りない。発電所を足す",
    "水道が 5 足りない。浄水場を足す",
    BUY_POWER_REASON,
  ]);
  const stall = n("stall", "true:true:1");
  const lot = n("lot", "0");

  test("発電所と浄水場が切れていれば、つなぐ知らせに 1 つにまとめて先頭に出す", () => {
    const out = foldCut([dark, stall, lot, n("cut", "1,2", "切れている", ["つなぐ"])]);
    expect(out.map((x) => x.id)).toEqual(["cut", "lot"]);
    expect(out[0]?.details).toEqual(["つなぐ", "届いていない建物", "stall"]);
    expect(out[0] && noticeLook(out[0])).toEqual({
      level: "bad",
      icons: ["i-road", "i-bolt", "i-drop"],
      tools: ["road-Small"],
    });
  });

  test("切れていないほうの施設は、建てる手を残す", () => {
    const out = foldCut([dark, n("cut", "1")]);
    expect(out.map((x) => x.id)).toEqual(["cut", "utility"]);
    expect(out[1] && noticeLook(out[1]).tools).toEqual(["service-WaterPump"]);
  });

  test("切れた施設がなければ、そのまま返す", () => {
    expect(foldCut([dark, stall])).toEqual([dark, stall]);
  });
});
