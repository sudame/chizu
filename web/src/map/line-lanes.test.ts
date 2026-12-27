import { describe, expect, test } from "vitest";
import { joinSplit, miterCorners, splitShared, trackLanes } from "./line-lanes.ts";
import { coursePieces, type RailEnd } from "./rail-course.ts";

type Track = { a: RailEnd; b: RailEnd };

/** 点を順に結ぶ線路。chizu-wasm と同じく、線路の a と b は座標の順で決める。 */
const path = (...points: [number, number][]): Track[] =>
  points.slice(1).map(([x, y], i) => {
    const [px = 0, py = 0] = points[i] ?? [];
    const [p, q] = [
      { x: px, y: py },
      { x, y },
    ];
    return px < x || (px === x && py < y) ? { a: p, b: q } : { a: q, b: p };
  });

/** 道なりに進むとき、路線が右に並ぶか左に並ぶか。`points` の順に進む。 */
const sides = (points: [number, number][]) => {
  const tracks = path(...points);
  const [lanes = []] = trackLanes([{ index: 0, tracks }]);
  return lanes.map(({ side }, i) => {
    const [x, y] = points[i] ?? [];
    const forward = tracks[i]?.a.x === x && tracks[i]?.a.y === y;
    return forward ? side : -side;
  });
};

describe("路線を並べる側", () => {
  test("どの向きへ曲がっても、道なりに同じ側に並ぶ", () => {
    const shapes: [number, number][][] = [
      // 東、北東、北、北東、東
      [
        [0, 30],
        [10, 30],
        [14, 26],
        [14, 10],
        [18, 6],
        [30, 6],
      ],
      // 東、南、西の直角の角（バス）
      [
        [0, 0],
        [10, 0],
        [10, 10],
        [0, 10],
      ],
      // 環状
      [
        [0, 0],
        [10, 0],
        [10, 10],
        [0, 10],
        [0, 0],
      ],
    ];
    for (const shape of shapes) {
      expect(new Set(sides(shape)).size).toBe(1);
    }
  });

  test("同じ線路を通る路線は、添え字の順に並び、同じ向きを基準にする", () => {
    const shared = path([0, 30], [10, 30], [10, 20]);
    const [late, early] = trackLanes([
      { index: 7, tracks: shared },
      { index: 2, tracks: shared.slice(0, 1) },
    ]);
    expect(late?.map((l) => [l.count, l.slot])).toEqual([
      [2, 1],
      [1, 0],
    ]);
    expect(early?.map((l) => [l.count, l.slot])).toEqual([[2, 0]]);
    expect(early?.[0]?.side).toBe(late?.[0]?.side);
  });
});

describe("端の合わない道", () => {
  test("止まる所の違う路線でも、同じ所を通れば同じ線路になり、横に並ぶ", () => {
    for (const [dx, dy] of [
      [1, 0],
      [0, 1],
      [1, 1],
      [1, -1],
    ] as const) {
      const at = (t: number): [number, number] => [40 + dx * t, 40 + dy * t];
      const split = splitShared([
        { tracks: path(at(0), at(8), at(20)) },
        { tracks: path(at(0), at(20)) },
        { tracks: path(at(5), at(12)) },
      ]);
      expect(split.map((s) => s.tracks.length)).toEqual([4, 4, 2]);
      expect(split[0]?.from).toEqual([[0], [0], [1], [1]]);
      const lanes = trackLanes(split.map((s, index) => ({ index, tracks: s.tracks })));
      expect(lanes[1]?.map((l) => l.count)).toEqual([2, 3, 3, 2]);
    }
  });

  test("並べ方が変わらない続きはつなぎ直し、本数が変わる所では分けたままにする", () => {
    // 1 本めは 8 で止まり、2 本めは 20 まで通り抜け、3 本めは 14 から先だけを通る
    const split = splitShared([
      { tracks: path([0, 0], [8, 0], [20, 0]) },
      { tracks: path([0, 0], [20, 0]) },
      { tracks: path([14, 0], [20, 0]) },
    ]);
    const lanes = trackLanes(split.map((s, index) => ({ index, tracks: s.tracks })));
    const joined = split.map((s, i) => joinSplit(s, lanes[i] ?? []));
    expect(joined[1]?.tracks).toEqual(path([0, 0], [14, 0], [20, 0]));
    expect(joined[1]?.lanes.map((l) => l.count)).toEqual([2, 3]);
    // 元の線路が違えば混み具合も違うので、つながない
    expect(joined[0]?.tracks).toEqual(path([0, 0], [8, 0], [14, 0], [20, 0]));
    expect(joined[0]?.from).toEqual([[0], [1], [1]]);
  });

  test("交わるだけの道と、並んだ別の道では切らない", () => {
    const lines = [path([0, 5], [20, 5]), path([10, 0], [10, 5], [10, 12]), path([4, 6], [9, 6])];
    const split = splitShared(lines.map((tracks) => ({ tracks })));
    expect(split.map((s) => s.tracks)).toEqual(lines);
  });

  test("1 本の路線の中で重なる道は、1 本にまとめて元の番号を残す", () => {
    const [split] = splitShared([
      { tracks: [...path([0, 0], [8, 0], [20, 0]), ...path([20, 0], [0, 0])] },
    ]);
    expect(split?.tracks).toEqual(path([0, 0], [8, 0], [20, 0]));
    expect(split?.from).toEqual([
      [0, 2],
      [1, 2],
    ]);
  });
});

describe("角の合わせ", () => {
  test("直角の角の両側の端が、同じ点で会う", () => {
    const corner = [10.5, 0.5];
    // 右の折れと左の折れ
    for (const y of [10, -10]) {
      const points: [number, number][] = [
        [0, 0],
        [10, 0],
        [10, y],
      ];
      const tracks = path(...points);
      const lanes = trackLanes([{ index: 0, tracks }])[0] ?? [];
      const ends = miterCorners(coursePieces(tracks, new Map()), tracks).map((piece, i) => {
        const p = piece.points.find((q) => q.x === corner[0] && q.y === corner[1]);
        const side = lanes[i]?.side ?? 1;
        return [(p?.nx ?? 0) * side, (p?.ny ?? 0) * side];
      });
      expect(ends).toHaveLength(2);
      expect(ends[0]).toEqual(ends[1]);
      expect(ends[0]?.map(Math.abs)).toEqual([1, 1]);
    }
  });

  test("まっすぐ続く所と、行き止まりは変えない", () => {
    const tracks = path([0, 0], [10, 0], [20, 0]);
    const pieces = coursePieces(tracks, new Map());
    expect(miterCorners(pieces, tracks)).toEqual(pieces);
  });
});
