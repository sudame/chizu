import { describe, expect, test } from "vitest";
import { hex } from "./palette.ts";
import {
  closedCrossingMeshes,
  crossingMeshes,
  doorMarkAt,
  parseCrossings,
  parseCrossovers,
  parseStations,
  parseTracks,
  RAIL_BED_COLOR,
  RAIL_FAR_COLOR,
  RAIL_MID_COLOR,
  railMeshes,
  stationDoorMarks,
  stationFrame,
} from "./rail.ts";
import { Geometry, roadDrawOrder, VERTEX_FLOATS } from "./roads.ts";

describe("線路と駅の数の並び", () => {
  test("線路は両端のマスと駅の線路かと、円弧に譲る長さを読む", () => {
    expect(parseTracks([3, 8, 12, 8, 1, 0, 0, 0, 12, 8, 20, 8, 0, 0, 2, 0])).toEqual([
      { a: { x: 3, y: 8 }, b: { x: 12, y: 8 }, station: true, cutA: 0, cutB: 0 },
      { a: { x: 12, y: 8 }, b: { x: 20, y: 8 }, station: false, cutA: 0, cutB: 2 },
    ]);
    expect(parseTracks([])).toEqual([]);
  });

  test("駅は敷地と道路へ向かう向きを読む", () => {
    const [one] = parseStations([3, 7, 12, 9, 0, 1, 10, 10, 1, 10, 6, 1]);
    expect(one?.doors).toEqual([
      { x: 10, y: 10 },
      { x: 10, y: 6 },
    ]);
    expect(parseStations([3, 7, 12, 9, 0, 1, 0, 0, 0, 0, 0, 0])).toEqual([
      { min: { x: 3, y: 7 }, max: { x: 12, y: 9 }, toward: { x: 0, y: 1 }, doors: [] },
    ]);
  });
});

describe("色の表", () => {
  test("引きは灰色、標準は濃い灰色、寄りの道床は砂色", () => {
    expect(RAIL_FAR_COLOR).toEqual(hex("#80868b"));
    expect(RAIL_MID_COLOR).toEqual(hex("#5f6368"));
    expect(RAIL_BED_COLOR).toEqual(hex("#d8d3c7"));
  });
});

describe("駅の出入口", () => {
  const [min, max] = [
    { x: 3, y: 7 },
    { x: 12, y: 9 },
  ];

  test("印は、出入口の前の敷地の縁に置き、駅の中を指す", () => {
    expect(doorMarkAt(min, max, { x: 5, y: 10 })).toEqual({
      at: { x: 5.5, y: 10 },
      into: { x: -0, y: -1 },
    });
    expect(doorMarkAt(min, max, { x: 5, y: 6 }).at).toEqual({ x: 5.5, y: 7 });
    // 出入口のマスが敷地の角の外にずれていても、縁のマスの真ん中に置く
    expect(doorMarkAt(min, max, { x: 2, y: 10 }).at).toEqual({ x: 3.5, y: 10 });
    expect(doorMarkAt(min, max, { x: 13, y: 8 })).toEqual({
      at: { x: 13, y: 8.5 },
      into: { x: -1, y: -0 },
    });
  });

  test("両側に出入口がある駅だけ、線路をまたぐ通路を描く", () => {
    const over = (doors: { x: number; y: number }[]) =>
      railMeshes([], [{ min, max, toward: { x: 0, y: 1 }, doors }]).stationOver.vertexCount;
    const [front, back] = [
      { x: 5, y: 10 },
      { x: 5, y: 6 },
    ];
    const mark = over([front]);
    expect(mark).toBeGreaterThan(0);
    expect(over([])).toBe(0);
    expect(over([front, back])).toBeGreaterThan(2 * mark);
    expect(over([back])).toBeGreaterThan(mark);
  });

  test("置く前は、裏に道路がなくても、真向かいに薄い印を出す", () => {
    const words = (doors: { x: number; y: number }[]) => {
      const g = new Geometry({ x: 0, y: 0 });
      stationDoorMarks(g, min, max, doors);
      return [...g.build()];
    };
    const closed = words([{ x: 5, y: 10 }]);
    const open = words([
      { x: 5, y: 10 },
      { x: 5, y: 6 },
    ]);
    expect(closed).toHaveLength(open.length);
    // 位置は同じで、色だけが違う
    const spots = (w: number[]) => w.filter((_, i) => i % VERTEX_FLOATS < 2);
    expect(spots(closed)).toEqual(spots(open));
    expect(closed).not.toEqual(open);
  });
});

describe("駅の敷地の座標", () => {
  const south = { min: { x: 3, y: 7 }, max: { x: 12, y: 9 }, toward: { x: 0, y: 1 }, doors: [] };
  const north = { min: { x: 3, y: 7 }, max: { x: 12, y: 9 }, toward: { x: 0, y: -1 }, doors: [] };
  const east = { min: { x: 3, y: 7 }, max: { x: 5, y: 16 }, toward: { x: 1, y: 0 }, doors: [] };

  test("間口の長さは道路に沿う辺の長さである", () => {
    expect(stationFrame(south).frontage).toBe(10);
    expect(stationFrame(east).frontage).toBe(10);
  });

  test("道路の側へ進むと、敷地の道路に面した辺に着く", () => {
    // 敷地は y 7〜9 なので、南の道路に面した辺は y = 10、真ん中は y = 8.5
    expect(stationFrame(south).point(0, 1.5).y).toBe(10);
    expect(stationFrame(south).point(0, 0).y).toBe(8.5);
    expect(stationFrame(north).point(0, 1.5).y).toBe(7);
    expect(stationFrame(east).point(0, 1.5).x).toBe(6);
  });
});

describe("線路と駅の頂点", () => {
  const tracks = parseTracks([3, 8, 12, 8, 1, 0, 0, 0, 12, 8, 20, 8, 0, 0, 0, 0]);
  const stations = parseStations([3, 7, 12, 9, 0, 1, 10, 10, 1, 0, 0, 0]);

  test("線路も駅もなければ、どれも空である", () => {
    const empty = railMeshes([], []);
    const { high, ...ground } = empty;
    for (const mesh of [...Object.values(ground), ...Object.values(high)]) {
      expect(mesh.vertexCount).toBe(0);
    }
  });

  test("高架と坂は、地上と分けたメッシュに、下を途切れさせる縁を付けて描く", () => {
    // 地上 (0,0)〜(4,0)、上る坂 (4,0)〜(13,0)、高架 (13,0)〜(30,0)
    const m = railMeshes(
      parseTracks([
        ...[0, 0, 4, 0, 0, 0, 0, 0],
        ...[4, 0, 13, 0, 0, 0, 0, 2],
        ...[13, 0, 30, 0, 0, 0, 0, 3],
      ]),
      [],
    );
    const ground = railMeshes(parseTracks([0, 0, 4, 0, 0, 0, 0, 0]), []);
    expect(m.rails.vertexCount).toBe(ground.rails.vertexCount);
    expect(m.high.rails.vertexCount).toBe(2 * ground.rails.vertexCount);
    // 縁の張り出しは、坂の下の端で 0、高架で最大になる
    const data = m.high.mid.build();
    const extra = (x: number) => {
      const out: number[] = [];
      for (let i = 0; i + VERTEX_FLOATS <= data.length; i += VERTEX_FLOATS) {
        if (Math.abs((data[i] ?? 0) - x) < 1e-6) {
          out.push(data[i + 10] ?? 0);
        }
      }
      return Math.max(...out);
    };
    expect(extra(4.5)).toBe(0);
    expect(extra(13.5)).toBeGreaterThan(1);
    expect(extra(30.5)).toBeCloseTo(extra(13.5), 6);
  });

  test("同じマスの地上と高架の端は、つながらない", () => {
    // (10,0) で地上の行き止まりと高架の行き止まりが重なっても、どちらも行き止まりとして伸ばす
    const ground = [0, 0, 10, 0, 0, 0, 0, 0];
    const alone = railMeshes(parseTracks(ground), []);
    const both = railMeshes(parseTracks([...ground, 10, 0, 10, 9, 0, 0, 0, 3]), []);
    expect(both.bed.vertexCount).toBe(alone.bed.vertexCount);
  });

  test("線路があれば、段ごとの頂点が作られ、駅がなければ駅の頂点はない", () => {
    const m = railMeshes(tracks, []);
    for (const name of ["far", "mid", "bed", "rails", "sleepers"] as const) {
      expect(m[name].vertexCount).toBeGreaterThan(0);
    }
    expect(m.station.vertexCount).toBe(0);
    expect(m.stationFine.vertexCount).toBe(0);
    // レールは線路 1 本につき、上りと下りの 2 本ずつ。駅の線路の行き止まりの端は、もう 1 区切り伸ばす
    expect(m.rails.vertexCount).toBe((tracks.length + 1) * 4 * 6);
  });

  test("駅はホームの面 2 つと駅舎、白線 2 本を作る", () => {
    const m = railMeshes(tracks, stations);
    expect(m.station.vertexCount).toBeGreaterThan(0);
    expect(m.stationFine.vertexCount).toBe(2 * 6);
  });
});

describe("描く順", () => {
  const alphaOf = (zoom: number, name: string) =>
    roadDrawOrder(zoom).find(([n]) => n === name)?.[1] ?? Number.NaN;

  test("引きは線だけ、標準は白の破線のある線、寄りは道床とレール、細部は枕木を描く", () => {
    expect([alphaOf(1.5, "railFar"), alphaOf(1.5, "railMid"), alphaOf(1.5, "railBed")]).toEqual([
      1, 0, 0,
    ]);
    expect([alphaOf(8, "railFar"), alphaOf(8, "railMid"), alphaOf(8, "railBed")]).toEqual([
      0, 1, 0,
    ]);
    expect([alphaOf(20, "railMid"), alphaOf(20, "railBed"), alphaOf(20, "railSleepers")]).toEqual([
      0, 1, 0,
    ]);
    expect(alphaOf(64, "railSleepers")).toBe(1);
    expect(alphaOf(64, "railStationFine")).toBe(1);
    expect(alphaOf(20, "railStation")).toBe(1);
    expect(alphaOf(8, "railStation")).toBe(0);
  });

  test("段の境目では、前の段と次の段の両方を薄く描く", () => {
    const far = alphaOf(4, "railFar");
    const mid = alphaOf(4, "railMid");
    expect(far).toBeGreaterThan(0);
    expect(far).toBeLessThan(1);
    expect(mid).toBeGreaterThan(0);
    expect(mid).toBeLessThan(1);
  });
});

describe("曲がり角と分岐のつなぎ目", () => {
  // 頂点を (x, y) の組で取り出す。頂点は 13 個の数で、先頭の 2 つが座標である
  const points = (mesh: { build(): Float32Array }) => {
    const data = mesh.build();
    const out: [number, number][] = [];
    for (let i = 0; i + 13 <= data.length; i += 13) {
      out.push([data[i] ?? 0, data[i + 1] ?? 0]);
    }
    return out;
  };

  test("曲がり角の中心線は、角の内側を通る", () => {
    // (0,0) から東へ (8,0)、そこから南東へ (14,6) の 45 度の曲がり
    const m = railMeshes(parseTracks([0, 0, 8, 0, 0, 0, 3, 0, 8, 0, 14, 6, 0, 3, 0, 0]), []);
    const near = points(m.bed).map(([x, y]) => Math.hypot(x - 8.5, y - 0.5));
    // 角から円弧までの距離は、譲る長さ × tan(22.5 度の半分)
    expect(Math.min(...near)).toBeCloseTo(3 * Math.tan(Math.PI / 16), 3);
  });

  test("まっすぐにつながる 2 本には、丸みを足さない", () => {
    const straight = parseTracks([0, 0, 5, 0, 0, 0, 0, 0, 5, 0, 9, 0, 0, 0, 0, 0]);
    for (const [, y] of points(railMeshes(straight, []).bed)) {
      expect(y).toBeCloseTo(0.5, 6);
    }
  });

  test("わたり線は、レール 2 本の線になる", () => {
    const line = parseCrossovers([3, 0, 0, 2, 0.2, 4, 0.4]);
    expect(line).toHaveLength(1);
    expect(railMeshes([], [], line).rails.vertexCount).toBe(2 * 2 * 6);
  });

  test("坂の上のわたり線は、床版に隠れないよう高架のレールと一緒に描く", () => {
    const line = parseCrossovers([3, 1, 0.3, 2, 0.5, 4, 0.7]);
    const ramp = parseTracks([0, 0, 9, 0, 0, 0, 0, 2]);
    const [plain, crossed] = [railMeshes(ramp, []), railMeshes(ramp, [], line)];
    expect(crossed.rails.vertexCount).toBe(0);
    expect(crossed.high.rails.vertexCount).toBe(plain.high.rails.vertexCount + 2 * 2 * 6);
  });

  test("地上のわたり線は、上を斜めに横切る高架には描かない", () => {
    const line = parseCrossovers([3, 1, 5.3, 3, 5.5, 5, 5.7]);
    const above = parseTracks([-7, -5, 13, 15, 0, 0, 0, 3]);
    const [plain, crossed] = [railMeshes(above, []), railMeshes(above, [], line)];
    expect(crossed.high.rails.vertexCount).toBe(plain.high.rails.vertexCount);
    expect(crossed.rails.vertexCount).toBe(2 * 2 * 6);
  });
});

describe("踏切", () => {
  // (30, 8) を縦の小さな道路が横切り、線路は横に通る
  const crossings = parseCrossings([30, 8, 0, 1, 1, 0, 1]);
  const info = new Map(crossings.map((c) => [`${c.at.x},${c.at.y}`, c]));

  test("踏切はマスと、道路と線路の向きと、道路の種類を読む", () => {
    expect(crossings).toEqual([
      { at: { x: 30, y: 8 }, road: { x: 0, y: 1 }, rail: { x: 1, y: 0 }, kind: 1 },
    ]);
    expect(parseCrossings([])).toEqual([]);
  });

  test("踏切がなければ何も描かない", () => {
    expect(crossingMeshes([]).base.vertexCount).toBe(0);
    expect(closedCrossingMeshes(new Map(), []).arms.vertexCount).toBe(0);
  });

  test("踏切は踏板、レール、縞、台を描き、踏切の数に比例して頂点が増える", () => {
    const one = crossingMeshes(crossings).base.vertexCount;
    expect(one).toBeGreaterThan(0);
    const two = crossingMeshes(parseCrossings([30, 8, 0, 1, 1, 0, 1, 40, 8, 0, 1, 1, 0, 1]));
    expect(two.base.vertexCount).toBe(2 * one);
  });

  test("閉じている踏切だけに、棒と点いた警報灯が出る", () => {
    const open = closedCrossingMeshes(info, []);
    expect([open.arms, open.lampsA, open.lampsB].map((g) => g.vertexCount)).toEqual([0, 0, 0]);
    const closed = closedCrossingMeshes(info, [30, 8]);
    expect(closed.arms.vertexCount).toBeGreaterThan(0);
    // 警報灯は台ごとに 2 つで、交互に点く 2 組は同じ数になる
    expect(closed.lampsA.vertexCount).toBeGreaterThan(0);
    expect(closed.lampsA.vertexCount).toBe(closed.lampsB.vertexCount);
    // 形を知らない踏切は飛ばす
    expect(closedCrossingMeshes(info, [99, 99]).arms.vertexCount).toBe(0);
  });

  test("棒は入ってくる車線の側に下りる（左側通行）", () => {
    const g = closedCrossingMeshes(info, [30, 8]).arms;
    const xs = Array.from(g.build())
      .filter((_, i) => i % 13 === 0)
      .map((x) => x + g.origin.x);
    // 縦の道路（北から南へ進む車は西側を通る）なので、棒は中心 30.5 の両側にある
    expect(Math.min(...xs)).toBeLessThan(30.5);
    expect(Math.max(...xs)).toBeGreaterThan(30.5);
  });

  test("踏切は寄りから描き、引きと標準では描かない。警報灯は交互に点く", () => {
    const alphaOf = (zoom: number, name: string, blink: 0 | 1 = 0) =>
      roadDrawOrder(zoom, blink).find(([n]) => n === name)?.[1] ?? Number.NaN;
    expect([alphaOf(2, "crossings"), alphaOf(8, "crossings")]).toEqual([0, 0]);
    expect(alphaOf(20, "crossings")).toBe(1);
    expect(alphaOf(64, "crossingArms")).toBe(1);
    expect([alphaOf(20, "crossingLampsA", 0), alphaOf(20, "crossingLampsB", 0)]).toEqual([1, 0]);
    expect([alphaOf(20, "crossingLampsA", 1), alphaOf(20, "crossingLampsB", 1)]).toEqual([0, 1]);
  });
});
