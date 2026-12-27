import { describe, expect, test } from "vitest";
import { HIGHWAY_CODE } from "./lanes.ts";
import {
  buildRoadIndex,
  DISCONNECTED_NOTICE,
  EMPTY_ROAD_INDEX,
  facilitySpot,
  isDisconnected,
  isRefused,
  isRoadTile,
  landRefusal,
  roadEndpoints,
  snapRadius,
  snapRoadEnd,
  snapRoadStart,
} from "./snap.ts";

// 区間は [ax, ay, bx, by, 種類]。(10, 10) から (20, 10) への道路と、(20, 10) から (20, 20) への道路
const roads = buildRoadIndex(
  new Float64Array([10, 10, 20, 10, 0, 0, 20, 10, 20, 20, 0, 0]),
  new Float64Array([10, 10, 20, 10, 20, 20]),
);
const t = (x: number, y: number) => ({ x, y });

describe("buildRoadIndex", () => {
  test("区間の途中のマスも道路として数える", () => {
    expect(isRoadTile(roads, t(15, 10))).toBe(true);
    expect(isRoadTile(roads, t(15, 11))).toBe(false);
    expect(isRoadTile(roads, t(20, 15))).toBe(true);
  });

  test("斜めの区間のマスも数える", () => {
    const diagonal = buildRoadIndex(new Float64Array([0, 0, 4, 4, 0, 0]), new Float64Array());
    expect(isRoadTile(diagonal, t(2, 2))).toBe(true);
    expect(isRoadTile(diagonal, t(2, 3))).toBe(false);
  });
});

describe("snapRoadStart", () => {
  test("1 マス離れた道路の端に吸い付ける", () => {
    expect(snapRoadStart(roads, t(9, 10))).toEqual(t(10, 10));
    expect(snapRoadStart(roads, t(9, 9))).toEqual(t(10, 10));
  });

  test("区間の 1 マス脇なら、区間の上のマスに吸い付ける", () => {
    expect(snapRoadStart(roads, t(15, 11))).toEqual(t(15, 10));
  });

  test("端が範囲にあれば、区間の上のマスより端を選ぶ", () => {
    expect(snapRoadStart(roads, t(11, 11))).toEqual(t(10, 10));
    expect(snapRoadStart(roads, t(19, 11))).toEqual(t(20, 10));
  });

  test("道路の上ならそのまま、2 マス以上離れていれば吸い付けない", () => {
    expect(snapRoadStart(roads, t(12, 10))).toEqual(t(12, 10));
    expect(snapRoadStart(roads, t(8, 10))).toEqual(t(8, 10));
    expect(snapRoadStart(roads, t(15, 12))).toEqual(t(15, 12));
  });

  test("高速道路の途中には吸い付けない", () => {
    const highway = buildRoadIndex(
      new Float64Array([0, 0, 10, 0, HIGHWAY_CODE, 0]),
      new Float64Array([0, 0, 1, 0, 0, 10, 0, 1, 1, 0]),
    );
    expect(snapRoadStart(highway, t(5, 1))).toEqual(t(5, 1));
    // 高速道路そのものを押したら、つなげる端を始点にする
    expect(snapRoadStart(highway, t(5, 0))).toEqual(t(0, 0));
    // 買っていない土地では、近くを押しただけでも同じにする
    const unowned = () => ({ owned: false, water: false });
    expect(snapRoadStart(highway, t(5, 2), 2, unowned)).toEqual(t(0, 0));
    expect(snapRoadStart(highway, t(5, 3), 2, unowned)).toEqual(t(5, 3));
    // 内側の端には吸い付けるが、外の世界につながる外側の端には吸い付けない
    expect(snapRoadStart(highway, t(-1, 1))).toEqual(t(0, 0));
    expect(snapRoadStart(highway, t(11, 0))).toEqual(t(11, 0));
  });

  test("道路がなければそのまま", () => {
    expect(snapRoadStart(EMPTY_ROAD_INDEX, t(3, 3))).toEqual(t(3, 3));
  });
});

describe("snapRoadEnd", () => {
  test("既存の道路の端の 1 マス手前で離すと、その端につながる", () => {
    expect(snapRoadEnd(roads, t(0, 10), t(9, 10))).toEqual(t(10, 10));
    expect(snapRoadEnd(roads, t(0, 10), t(9, 11))).toEqual(t(10, 10));
  });

  test("吸い付けたあとも、始点から縦横か 45 度の直線になる", () => {
    for (const [sx, sy] of [
      [0, 0],
      [3, 17],
      [30, 4],
      [-5, 12],
    ] as const) {
      for (let cx = 5; cx <= 25; cx++) {
        for (let cy = 5; cy <= 25; cy++) {
          const end = snapRoadEnd(roads, t(sx ?? 0, sy ?? 0), t(cx, cy));
          const dx = Math.abs(end.x - (sx ?? 0));
          const dy = Math.abs(end.y - (sy ?? 0));
          expect(dx === 0 || dy === 0 || dx === dy).toBe(true);
        }
      }
    }
  });

  test("直線にできない道路には吸い付けない", () => {
    // 始点 (0, 2) から斜めに引いた終点 (9, 11) の隣の端 (10, 10) は、始点から直線の外にある
    expect(snapRoadEnd(roads, t(0, 2), t(9, 11))).toEqual(t(9, 11));
  });

  test("斜めに引いても、直線の上の端に吸い付く", () => {
    expect(snapRoadEnd(roads, t(0, 0), t(9, 9))).toEqual(t(10, 10));
  });

  test("始点そのものには吸い付けない", () => {
    expect(snapRoadEnd(roads, t(10, 10), t(9, 10))).toEqual(t(9, 10));
  });

  test("終点がすでに道路の上ならそのまま", () => {
    expect(snapRoadEnd(roads, t(0, 10), t(12, 10))).toEqual(t(12, 10));
  });
});

describe("isDisconnected", () => {
  test("どの道路にも触れない道路はつながらない", () => {
    expect(isDisconnected(roads, t(10, 12), t(19, 12))).toBe(true);
    // 1 マス離れた平行な道路もつながらない
    expect(isDisconnected(roads, t(10, 11), t(19, 11))).toBe(true);
  });

  test("端や途中で既存の道路に触れればつながる", () => {
    expect(isDisconnected(roads, t(0, 10), t(10, 10))).toBe(false);
    expect(isDisconnected(roads, t(15, 5), t(15, 15))).toBe(false);
  });

  test("道路が 1 本もない街では知らせない", () => {
    expect(isDisconnected(EMPTY_ROAD_INDEX, t(0, 0), t(5, 0))).toBe(false);
  });

  test("高速道路の途中を横切る道路は、つながるとは数えない", () => {
    const highway = buildRoadIndex(
      new Float64Array([0, 0, 10, 0, HIGHWAY_CODE, 0]),
      new Float64Array([0, 0, 1, 0, 0, 10, 0, 1, 1, 0]),
    );
    expect(isDisconnected(highway, t(5, -3), t(5, 3))).toBe(true);
  });
});

describe("知らせの文言", () => {
  test("電気と水道が届かないことと、吸い付きを切る方法を伝える", () => {
    expect(DISCONNECTED_NOTICE).toContain("つながらない");
    expect(DISCONNECTED_NOTICE).toContain("電気と水道");
    expect(DISCONNECTED_NOTICE).toContain("Alt");
  });
});

describe("既存の道路と重なる吸い付けはしない", () => {
  test("道路の上の始点から 1 マス脇へ出す枝は、元の道路に沿って吸い付かない", () => {
    expect(snapRoadEnd(roads, t(15, 10), t(15, 11))).toEqual(t(15, 11));
    expect(snapRoadEnd(roads, t(14, 10), t(14, 11))).toEqual(t(14, 11));
    expect(snapRoadEnd(roads, t(16, 10), t(16, 9))).toEqual(t(16, 9));
  });

  test("同じ道路の端の手前でも、沿ってしまうなら吸い付かない", () => {
    // (11, 10) から (10, 10) へは、(10, 10)–(20, 10) に沿った1歩になる
    expect(snapRoadEnd(roads, t(11, 10), t(10, 11))).toEqual(t(10, 11));
  });

  test("沿わない吸い付けは今までどおりする", () => {
    expect(snapRoadEnd(roads, t(15, 5), t(15, 9))).toEqual(t(15, 10));
  });

  test("斜めの道路の角で交わる吸い付けもしない", () => {
    const diagonal = buildRoadIndex(
      new Float64Array([0, 0, 4, 4, 0, 0, 4, 0, 0, 4, 0, 0]),
      new Float64Array([0, 0, 1, 0, 4, 4, 1, 0, 4, 0, 1, 0, 0, 4, 1, 0]),
    );
    expect(isRefused(diagonal, t(1, 0), t(0, 1))).toBe(true);
    expect(isRefused(diagonal, t(10, 10), t(12, 10))).toBe(false);
  });

  test("高速道路の途中を通る道路は断られると数える", () => {
    const highway = buildRoadIndex(
      new Float64Array([0, 0, 10, 0, HIGHWAY_CODE, 0]),
      new Float64Array([0, 0, 1, 0, 0, 10, 0, 1, 1, 0]),
    );
    expect(isRefused(highway, t(5, -2), t(5, 2))).toBe(true);
    expect(isRefused(highway, t(0, -2), t(0, 2))).toBe(false);
  });
});

describe("roadEndpoints", () => {
  test("始点がなければ、カーソルを吸い付けた始点を返す", () => {
    expect(roadEndpoints(roads, null, t(9, 10), false)).toEqual({ from: t(10, 10), to: t(10, 10) });
  });

  test("始点があれば、終点を吸い付ける", () => {
    expect(roadEndpoints(roads, t(0, 10), t(9, 10), false)).toEqual({
      from: t(0, 10),
      to: t(10, 10),
    });
  });

  test("Alt を押しているあいだは吸い付けず、8 方向に寄せるだけにする", () => {
    expect(roadEndpoints(roads, null, t(9, 10), true)).toEqual({ from: t(9, 10), to: t(9, 10) });
    expect(roadEndpoints(roads, t(0, 10), t(9, 10), true)).toEqual({
      from: t(0, 10),
      to: t(9, 10),
    });
  });
});

describe("引いて見ているとき", () => {
  test("吸い付く範囲は、画面での大きさがそろうように広がる", () => {
    expect(snapRadius(32, false)).toBe(1);
    expect(snapRadius(8, false)).toBe(1);
    expect(snapRadius(4, false)).toBe(2);
    expect(snapRadius(4, true)).toBe(4);
    expect(snapRadius(1, true)).toBe(6);
  });

  test("離れた道路にも、近いほうから吸い付く。端は 1 マス遠くても選ぶ", () => {
    expect(snapRoadStart(roads, t(7, 10), 3)).toEqual(t(10, 10));
    expect(snapRoadStart(roads, t(15, 13), 3)).toEqual(t(15, 10));
    expect(snapRoadStart(roads, t(12, 11), 3)).toEqual(t(10, 10));
    expect(snapRoadStart(roads, t(13, 11), 3)).toEqual(t(13, 10));
  });

  test("終点は、まだ通っていない道路の手前で離すとつながる", () => {
    expect(snapRoadEnd(roads, t(15, 0), t(15, 7), 3)).toEqual(t(15, 10));
  });

  test("短く引いた道路を、曲げて隣の道路へつながない", () => {
    const corner = buildRoadIndex(
      new Float64Array([0, 0, 40, 0, 0, 0, 23, 0, 23, 30, 0, 0]),
      new Float64Array([0, 0, 1, 0, 0, 40, 0, 1, 0, 0, 23, 0, 3, 0, 0, 23, 30, 1, 0, 0]),
    );
    for (let y = 3; y <= 7; y++) {
      expect(snapRoadEnd(corner, t(20, 0), t(20, y), 4)).toEqual(t(20, y));
    }
  });

  test("通り越した道路へは戻さず、先へ短く突き出せる", () => {
    expect(snapRoadEnd(roads, t(15, 0), t(15, 12), 3)).toEqual(t(15, 12));
  });
});

describe("landRefusal", () => {
  const land = ({ x }: { x: number; y: number }) =>
    x > 20 ? null : { owned: x < 10, water: x === 5 };

  test("買っていない土地と水辺を通る道路を断り、分からないマスでは断らない", () => {
    expect(landRefusal(land, t(0, 0), t(4, 0))).toBeNull();
    expect(landRefusal(land, t(0, 0), t(8, 0))).toBe("水辺を通る");
    expect(landRefusal(land, t(0, 0), t(12, 0))).toBe("買っていない土地を通る");
    expect(landRefusal(land, t(21, 0), t(25, 0))).toBeNull();
  });
});

describe("facilitySpot", () => {
  const size = { width: 2, depth: 3 };
  const spot = (x: number, y: number, rotation: number | null = null) =>
    facilitySpot(roads, t(x, y), size, 2, rotation);

  test("道路のそばや敷地の奥を指すと、敷地がその場所に来る道路沿いへ寄る", () => {
    expect(spot(14, 11)).toEqual({ at: t(13, 11), rotation: 0 });
    expect(spot(14, 15)).toEqual({ at: t(13, 11), rotation: 0 });
    // 向き 2 の敷地は x の減る側へ延びる
    expect(spot(14, 8)).toEqual({ at: t(14, 9), rotation: 2 });
    // 縦の道路の右と左
    expect(spot(22, 15)).toEqual({ at: t(21, 15), rotation: 3 });
    expect(spot(18, 15)).toEqual({ at: t(19, 14), rotation: 1 });
  });

  test("道路の端を指しても、指した側に置く", () => {
    expect(spot(10, 9)).toEqual({ at: t(11, 9), rotation: 2 });
    const wide = { width: 10, depth: 3 };
    const row = buildRoadIndex(new Float64Array([10, 10, 30, 10, 0, 0]), new Float64Array());
    expect(facilitySpot(row, t(30, 11), wide, 2, null)).toEqual({ at: t(21, 11), rotation: 0 });
  });

  test("道路の上を指すと、道路に重ならない所へ寄る", () => {
    const at = spot(14, 10)?.at;
    expect(at === undefined || isRoadTile(roads, at)).toBe(false);
  });

  test("間口の全体が道路に面し、敷地が道路に掛からない所を選ぶ", () => {
    // 向き 0 の敷地は x の増える側へ 2 マス延びるので、(20, 10) の角では (19, 11) に置けない
    expect(spot(19, 11, 0)).toEqual({ at: t(18, 11), rotation: 0 });
  });

  test("ほかの施設に重ならない隣へ寄る", () => {
    const occupied = [{ min: t(13, 11), max: t(14, 13) }];
    expect(facilitySpot(roads, t(14, 12), size, 2, 0, undefined, occupied)).toEqual({
      at: t(15, 11),
      rotation: 0,
    });
  });

  test("向きを決めると、その向きだけを探す", () => {
    expect(spot(14, 11, 2)).toEqual({ at: t(14, 9), rotation: 2 });
    expect(spot(12, 11, 1)).toBeNull();
  });

  test("遠い所、高速道路、買っていない土地、水辺には寄せない", () => {
    expect(spot(14, 16)).toBeNull();
    const highway = buildRoadIndex(
      new Float64Array([10, 10, 20, 10, HIGHWAY_CODE, 0]),
      new Float64Array(),
    );
    expect(facilitySpot(highway, t(14, 11), size, 2, null)).toBeNull();
    for (const ground of [
      { owned: false, water: false },
      { owned: true, water: true },
    ]) {
      expect(facilitySpot(roads, t(14, 11), size, 2, null, () => ground)).toBeNull();
    }
  });
});
