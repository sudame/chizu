import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import { Camera } from "./camera.ts";
import {
  buildRailCommand,
  buildRoadCommand,
  bulldozeCommand,
  buyChunkCommand,
  chooseRotation,
  clampArea,
  crosswalkCommand,
  landmarkEarnings,
  MAX_ROAD_TILES,
  MAX_ZONE_SIDE,
  paintZoneCommand,
  parkingRangeNote,
  parseRoadCostTable,
  parseServiceTable,
  pickCrosswalk,
  placeServiceCommand,
  publicReachNote,
  roadCost,
  screenToTile,
  serviceFootprint,
  signalCommand,
  snapToEightDirections,
  upgradePlan,
  upgradeRoadCommand,
} from "./tools.ts";

const viewport = { width: 800, height: 600 };

describe("screenToTile", () => {
  test("画面の点の下のマスを、負の座標でも床で求める", () => {
    const camera = new Camera(10, -4, 8);
    expect(screenToTile(camera, 400, 300, viewport)).toEqual({ x: 10, y: -4 });
    expect(screenToTile(camera, 399, 299, viewport)).toEqual({ x: 9, y: -5 });
    expect(screenToTile(camera, 400 + 8 * 3.5, 300 - 8 * 0.5, viewport)).toEqual({ x: 13, y: -5 });
  });
});

describe("snapToEightDirections", () => {
  const o = { x: 5, y: 5 };
  const snap = (dx: number, dy: number) => {
    const t = snapToEightDirections(o, { x: o.x + dx, y: o.y + dy });
    return [t.x - o.x, t.y - o.y];
  };

  test("縦横に近ければ縦横に、45 度に近ければ斜めに寄せる", () => {
    expect(snap(10, 2)).toEqual([10, 0]);
    expect(snap(-10, -4)).toEqual([-10, 0]);
    expect(snap(1, -9)).toEqual([0, -9]);
    expect(snap(7, 5)).toEqual([6, 6]);
    expect(snap(-6, 8)).toEqual([-7, 7]);
    expect(snap(4, -4)).toEqual([4, -4]);
    expect(snap(0, 0)).toEqual([0, 0]);
  });

  test("寄せた終点はいつも 8 方向のどれかにある", () => {
    for (let dx = -12; dx <= 12; dx++) {
      for (let dy = -12; dy <= 12; dy++) {
        const [x = 0, y = 0] = snap(dx, dy);
        expect(x === 0 || y === 0 || Math.abs(x) === Math.abs(y)).toBe(true);
      }
    }
  });

  test("長さは上限で切る", () => {
    expect(snap(5000, 0)).toEqual([MAX_ROAD_TILES, 0]);
    expect(snap(-3000, 3000)).toEqual([-MAX_ROAD_TILES, MAX_ROAD_TILES]);
  });
});

describe("roadCost", () => {
  const table = parseRoadCostTable([250, 450, 750, 550, 8000, 11314]);

  test("縦横は 1 マスの費用に長さを掛け、斜めは長さに比例させて端数を切り上げる", () => {
    expect(roadCost(table, "Small", { x: 0, y: 0 }, { x: 4, y: 0 })).toBe(1000);
    expect(roadCost(table, "Large", { x: 0, y: 0 }, { x: 0, y: -2 })).toBe(1500);
    // 450 × 3 × 11314 / 8000 = 1909.2…
    expect(roadCost(table, "Medium", { x: 0, y: 0 }, { x: 3, y: 3 })).toBe(1910);
  });

  test("短い表は受け付けない", () => {
    expect(() => parseRoadCostTable([1, 2, 3])).toThrow();
  });
});

describe("upgradePlan", () => {
  const table = parseRoadCostTable([250, 450, 750, 550, 8000, 11314]);
  // 小の横の道路 2 本（0〜10 と 10〜20）、それにつながる中の縦の道路、大の斜めの道路、高速道路
  const segments = [
    [0, 0, 10, 0, 1, 0],
    [10, 0, 20, 0, 1, 0],
    [10, 0, 10, 10, 2, 0],
    [20, 0, 23, 3, 3, 0],
    [20, 0, 40, 0, 4, 0],
  ].flat();
  const plan = (kind: "Small" | "Medium" | "Large", a: [number, number], b: [number, number]) =>
    upgradePlan(segments, table, kind, { x: a[0], y: a[1] }, { x: b[0], y: b[1] });

  test("なぞった直線が通る区間を、区間ごと変え、上げるときだけ差額を払う", () => {
    // 一部だけなぞっても区間の全体が変わる。縦の道路は交差点で触れるだけなので変えない。
    const p = plan("Large", [12, 0], [3, 0]);
    expect(p.roads).toBe(2);
    expect(p.segments).toEqual([
      { from: { x: 0, y: 0 }, to: { x: 10, y: 0 } },
      { from: { x: 10, y: 0 }, to: { x: 20, y: 0 } },
    ]);
    expect(p.cost).toBe(2 * 10 * 500);
    expect(plan("Small", [10, 2], [10, 8]).cost).toBe(0);
    // 斜めの区間は、中核と同じく長さに比例させて端数を切り上げた建設費の差額になる
    expect(plan("Medium", [20, 0], [22, 2]).cost).toBe(0);
    expect(plan("Large", [10, 5], [10, 6]).cost).toBe(3000);
  });

  test("高速道路と、すでにその種類の道路は変えない", () => {
    expect(plan("Large", [25, 0], [35, 0])).toEqual({ segments: [], cost: 0, roads: 0 });
    const same = plan("Small", [0, 0], [5, 0]);
    expect([same.roads, same.segments.length]).toEqual([1, 0]);
    // 横切るだけの直線と、同じ向きでも隣の列の直線は通らない
    expect(plan("Large", [5, -3], [5, 3]).roads).toBe(0);
    expect(plan("Large", [0, 1], [10, 1]).roads).toBe(0);
    expect(plan("Large", [3, 0], [3, 0]).roads).toBe(0);
  });
});

describe("コマンドの組み立て", () => {
  test("種類を変える道具は、道路と同じく始点と終点と種類を送る", () => {
    expect(upgradeRoadCommand("Medium", { x: 1, y: 2 }, { x: 1, y: 9 })).toEqual({
      kind: "UpgradeRoad",
      road: "Medium",
      fromX: 1,
      fromY: 2,
      toX: 1,
      toY: 9,
    });
  });

  test("道路は始点と終点と種類を送る", () => {
    expect(buildRoadCommand("Large", { x: -1, y: 2 }, { x: 3, y: 2 })).toEqual({
      kind: "BuildRoad",
      road: "Large",
      fromX: -1,
      fromY: 2,
      toX: 3,
      toY: 2,
    });
  });

  test("ブルドーザは角の順番によらず min と max をそろえる", () => {
    expect(bulldozeCommand({ x: 4, y: -1 }, { x: -2, y: 3 })).toEqual({
      kind: "Bulldoze",
      minX: -2,
      minY: -1,
      maxX: 4,
      maxY: 3,
    });
  });

  test("区画は角の順番によらず min と max をそろえて塗る", () => {
    expect(paintZoneCommand("Office", { x: 3, y: 9 }, { x: -1, y: 2 })).toEqual({
      kind: "PaintZone",
      zone: "Office",
      minX: -1,
      minY: 2,
      maxX: 3,
      maxY: 9,
    });
  });

  test("低密度の住宅は、高密度の住宅と別の区画の名前で塗る", () => {
    expect(paintZoneCommand("ResidentialLow", { x: 1, y: 2 }, { x: 3, y: 4 })).toMatchObject({
      kind: "PaintZone",
      zone: "ResidentialLow",
    });
    expect(paintZoneCommand("Residential", { x: 1, y: 2 }, { x: 3, y: 4 })).toMatchObject({
      zone: "Residential",
    });
  });

  test("区画の道具のボタンは、住宅（低密度）、住宅（高密度）の順に並ぶ", () => {
    const html = readFileSync(new URL("../../index.html", import.meta.url), "utf8");
    const start = html.indexOf('id="menu-zone"');
    const buttons = [
      ...html
        .slice(start, html.indexOf("</div>", html.indexOf("</div>", start) + 1))
        .matchAll(/data-tool="zone-(\w+)"[^>]*>([^<]*)</g),
    ].map((m) => [m[1], m[2]]);
    expect(buttons).toEqual([
      ["ResidentialLow", "住宅（低密度）"],
      ["Residential", "住宅（高密度）"],
      ["Commercial", "商業"],
      ["Industrial", "工業"],
      ["Office", "オフィス"],
      ["Clear", "区画を消す"],
    ]);
  });

  test("区画の長方形は 1 辺が上限を超えないところで止める", () => {
    const from = { x: 10, y: -5 };
    expect(clampArea(from, { x: 20, y: 0 }, MAX_ZONE_SIDE)).toEqual({ x: 20, y: 0 });
    expect(clampArea(from, { x: 1000, y: -1000 }, MAX_ZONE_SIDE)).toEqual({ x: 265, y: -260 });
    const end = clampArea(from, { x: -999, y: 999 }, MAX_ZONE_SIDE);
    const c = paintZoneCommand("Residential", from, end);
    expect(c.kind === "PaintZone" && [c.maxX - c.minX + 1, c.maxY - c.minY + 1]).toEqual([
      MAX_ZONE_SIDE,
      MAX_ZONE_SIDE,
    ]);
  });

  test("土地はマスを含むチャンクを買う", () => {
    expect(buyChunkCommand({ x: 64, y: -1 })).toEqual({ kind: "BuyChunk", cx: 1, cy: -1 });
    expect(buyChunkCommand({ x: 63, y: -64 })).toEqual({ kind: "BuyChunk", cx: 0, cy: -1 });
    expect(buyChunkCommand({ x: -65, y: 0 })).toEqual({ kind: "BuyChunk", cx: -2, cy: 0 });
  });
});

describe("施設", () => {
  test("向きごとの占める長方形は、間口が道路に沿い、奥行きが道路から離れる", () => {
    const at = { x: 10, y: 10 };
    // 0：道路は上。間口は右へ、奥行きは下へ
    expect(serviceFootprint(at, 0, 4, 2)).toEqual({ min: { x: 10, y: 10 }, max: { x: 13, y: 11 } });
    // 1：道路は右。間口は下へ、奥行きは左へ
    expect(serviceFootprint(at, 1, 4, 2)).toEqual({ min: { x: 9, y: 10 }, max: { x: 10, y: 13 } });
    // 2：道路は下。間口は左へ、奥行きは上へ
    expect(serviceFootprint(at, 2, 4, 2)).toEqual({ min: { x: 7, y: 9 }, max: { x: 10, y: 10 } });
    // 3：道路は左。間口は上へ、奥行きは右へ
    expect(serviceFootprint(at, 3, 4, 2)).toEqual({ min: { x: 10, y: 7 }, max: { x: 11, y: 10 } });
  });

  test("中核が置けるとした最初の向きを選び、どれも置けなければ置けないものとして返す", () => {
    // 高速道路の脇：北（0）は歩道がなくて置けず、東（1）の普通の道路には置ける
    const probe = ["道路に面していない", null, "ほかの施設か道路がある", "道路に面していない"];
    expect(chooseRotation(probe, null)).toEqual({ rotation: 1, placeable: true, reason: null });
    const none = ["道路に面していない", "道路に面していない", "水辺を通る", "道路に面していない"];
    expect(chooseRotation(none, null)).toEqual({
      rotation: 0,
      placeable: false,
      reason: "道路に面していない",
    });
  });

  test("手で回した向きは、置けなくてもそのまま使う", () => {
    const probe = [null, "道路に面していない", null, null];
    expect(chooseRotation(probe, 1)).toEqual({
      rotation: 1,
      placeable: false,
      reason: "道路に面していない",
    });
    expect(chooseRotation([], null).placeable).toBe(false);
  });

  test("施設の表を読み、置くコマンドを組み立てる", () => {
    const table = parseServiceTable([
      60000, 4, 4, 0, 0, 0, 25000, 2, 2, 0, 0, 0, 3000, 2, 2, 12, 0, 0, 72000, 4, 4, 240, 0, 0,
      40000, 10, 3, 0, 0, 0, 6000, 2, 2, 0, 0, 0, 80000, 6, 6, 0, 0, 0, 25000, 3, 3, 0, 1500, 64,
      250000, 6, 6, 0, 8000, 192, 40000, 8, 8, 0, 4000, 320, 300000, 5, 5, 0, 14000, 320, 45000, 4,
      4, 0, 4000, 96, 280000, 8, 6, 0, 16000, 256, 35000, 3, 3, 0, 3000, 96, 240000, 6, 5, 0, 12000,
      224, 15000, 2, 2, 0, 1500, 48, 260000, 6, 5, 0, 14000, 256, 600000, 10, 8, 0, 0, 0, 1000000,
      4, 4, 0, 0, 0, 2000000, 10, 8, 0, 0, 0, 3000000, 12, 8, 0, 0, 0,
    ]);
    const none = { people: 0, reach: 0 };
    expect(table.WaterPump).toEqual({ cost: 25000, width: 2, depth: 2, spaces: 0, ...none });
    expect(table.ParkingLot).toEqual({ cost: 3000, width: 2, depth: 2, spaces: 12, ...none });
    expect(table.ParkingGarage).toEqual({ cost: 72000, width: 4, depth: 4, spaces: 240, ...none });
    expect(table.Station).toEqual({ cost: 40000, width: 10, depth: 3, spaces: 0, ...none });
    expect(table.SmallPark).toEqual({ cost: 6000, width: 2, depth: 2, spaces: 0, ...none });
    expect(table.LargePark).toEqual({ cost: 80000, width: 6, depth: 6, spaces: 0, ...none });
    expect(table.Clinic).toMatchObject({ width: 3, people: 1500, reach: 64 });
    expect(table.Hospital).toMatchObject({ width: 6, people: 8000, reach: 192 });
    expect(table.LargeSchool).toMatchObject({ width: 8, depth: 6, people: 16000, reach: 256 });
    expect(table.PoliceStation).toMatchObject({ width: 6, depth: 5, people: 14000, reach: 256 });
    expect(table.BotanicalGarden).toMatchObject({ cost: 600000, width: 10, depth: 8 });
    expect(table.ObservationTower).toMatchObject({ cost: 1000000, width: 4, depth: 4 });
    expect(table.University).toMatchObject({ cost: 2000000, width: 10, depth: 8 });
    expect(table.ExhibitionHall).toMatchObject({ cost: 3000000, width: 12, depth: 8 });
    // 倍率は、chizu-core の economy.rs のテストとそろえる
    const times = (
      ["ObservationTower", "University", "ExhibitionHall", "BotanicalGarden"] as const
    ).map((s) => landmarkEarnings(s)?.times);
    expect(times).toEqual([2, 3, 2, undefined]);
    expect(publicReachNote(table.Clinic)).toBe("1,500 人を受け持つ・道のり 64 マスまで届く");
    expect(() => parseServiceTable([1, 2])).toThrow();
    expect(placeServiceCommand("PowerPlant", { x: -3, y: 4 }, 2)).toEqual({
      kind: "PlaceBuilding",
      service: "PowerPlant",
      atX: -3,
      atY: 4,
      rotation: 2,
    });
  });
});

describe("線路の道具", () => {
  test("線路を引くコマンドは、道路と同じく両端のマスを指す", () => {
    expect(buildRailCommand(false, { x: 3, y: 4 }, { x: 9, y: 10 })).toEqual({
      kind: "BuildRail",
      fromX: 3,
      fromY: 4,
      toX: 9,
      toY: 10,
    });
    expect(buildRailCommand(true, { x: 3, y: 4 }, { x: 9, y: 10 }).kind).toBe("BuildElevatedRail");
  });

  test("駅は施設と同じコマンドで置く", () => {
    expect(placeServiceCommand("Station", { x: 12, y: 9 }, 2)).toEqual({
      kind: "PlaceBuilding",
      service: "Station",
      atX: 12,
      atY: 9,
      rotation: 2,
    });
  });
});

describe("横断歩道の道具", () => {
  const arm = (x: number, removed: boolean) => ({
    x,
    y: 0,
    dx: 0,
    dy: 1,
    removed,
    cx: x + 0.5,
    cy: 0.95,
  });
  const arms = [arm(0, false), arm(1, true), arm(5, false)];

  test("外す道具は横断歩道のある腕を、戻す道具は外した腕を、近いものから選ぶ", () => {
    expect(pickCrosswalk(arms, { x: 0.6, y: 1 }, false)).toBe(arms[0]);
    expect(pickCrosswalk(arms, { x: 0.9, y: 1 }, false)).toBe(arms[0]);
    expect(pickCrosswalk(arms, { x: 1.2, y: 1 }, true)).toBe(arms[1]);
    expect(pickCrosswalk(arms, { x: 0.5, y: 1 }, true)).toBeNull();
    // 縞から離れたところでは選ばない
    expect(pickCrosswalk(arms, { x: 3, y: 1 }, false)).toBeNull();
  });

  test("交差点のマスと腕の向きを送る", () => {
    expect(crosswalkCommand({ ...arm(3, false), dx: -1, dy: 1 }, false)).toEqual({
      kind: "SetCrosswalk",
      x: 3,
      y: 0,
      dx: -1,
      dy: 1,
      on: false,
    });
  });
});

describe("signalCommand", () => {
  test("押したマスと、置くか外すかをそのまま送る", () => {
    expect(signalCommand({ x: -3, y: 7 }, true)).toEqual({
      kind: "SetSignal",
      x: -3,
      y: 7,
      on: true,
    });
    expect(signalCommand({ x: 0, y: 0 }, false)).toEqual({
      kind: "SetSignal",
      x: 0,
      y: 0,
      on: false,
    });
  });
});

describe("共同の駐車場の届く範囲", () => {
  test("範囲の中の車を持てない世帯の数と台数を出す", () => {
    expect(parkingRangeNote(1200, 240)).toBe("範囲 32 マスの中で車を持てない世帯 1,200・240 台");
    expect(parkingRangeNote(0, 12)).toBe("範囲 32 マスの中で車を持てない世帯 0・12 台");
    // 中核の答えがまだ届いていないときは、世帯の数を出さない
    expect(parkingRangeNote(null, 12)).toBe("範囲 32 マス・12 台");
  });

  test("共同の駐車場を置くコマンドは施設の名前を送る", () => {
    expect(placeServiceCommand("ParkingGarage", { x: 5, y: -2 }, 1)).toEqual({
      kind: "PlaceBuilding",
      service: "ParkingGarage",
      atX: 5,
      atY: -2,
      rotation: 1,
    });
  });
});
