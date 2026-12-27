// 同じ線路（バスは道路）を通る路線を横に並べる順と、並べる側。
// 線路の両端のどちらが a かは座標の順で決まり、道なりにはそろわない。a から b の右側に並べると、曲がった先で左右が
// 入れ替わって線が交差する。そこで、つながった線路の向きを道なりにそろえてから、並べる側を決める。

import type { CoursePiece, RailEnd } from "./rail-course.ts";
import { tileKey } from "./rail-course.ts";

type Tracks = readonly { a: RailEnd; b: RailEnd }[];

export type TrackLane = {
  /** この線路を通る路線の数。 */
  count: number;
  /** この線路を通る路線の中での、路線の添え字の順。 */
  slot: number;
  /** 線路の a から b の向きが、道なりにそろえた向きと同じなら 1、逆なら -1。 */
  side: 1 | -1;
};

/** 折り返しとみなさない曲がり。これより鋭く戻る組は、道なりにつながっているとみなさない。 */
const FOLLOWS = -0.5;

/** 向きによらない線路の名前と、線路の a が名前の先の端か。 */
function trackKey({ a, b }: Tracks[number]): { key: string; forward: boolean } {
  const forward = a.x < b.x || (a.x === b.x && a.y <= b.y);
  const [p, q] = forward ? [a, b] : [b, a];
  return { key: `${p.x},${p.y},${q.x},${q.y}`, forward };
}

/** 線路の端。`out` は端から遠ざかる向き、`starts` は線路の a の端か。 */
type Arm = { track: number; out: readonly [number, number]; starts: boolean };

/** 端のマスごとに、そこから出る線路を集める。 */
function armsAt(tracks: Tracks): Map<string, Arm[]> {
  const nodes = new Map<string, Arm[]>();
  tracks.forEach(({ a, b }, track) => {
    const length = Math.hypot(b.x - a.x, b.y - a.y);
    if (length === 0) {
      return;
    }
    const [ux, uy] = [(b.x - a.x) / length, (b.y - a.y) / length];
    for (const [tile, arm] of [
      [a, { track, out: [ux, uy], starts: true }],
      [b, { track, out: [-ux, -uy], starts: false }],
    ] as const) {
      const list = nodes.get(tileKey(tile)) ?? [];
      list.push(arm);
      nodes.set(tileKey(tile), list);
    }
  });
  return nodes;
}

/** 片方から入ってもう片方へ出るときの、向きの内積。まっすぐなら 1。 */
const straightness = (p: Arm, q: Arm) => -(p.out[0] * q.out[0] + p.out[1] * q.out[1]);

const gcd = (a: number, b: number): number => (b === 0 ? Math.abs(a) : gcd(b, a % b));

/** 分けた線路と、それが重なる元の線路の番号。 */
export type SplitTracks = { tracks: { a: RailEnd; b: RailEnd }[]; from: number[][] };

/**
 * バスの路線の通る道を、どの路線の端でも切り、同じ所を通る路線どうしが同じ線路を持つようにする。バスの道は停留所でも
 * 切れているので、止まる所の違う路線は、同じ道路を通っていても端が合わない。1 本の路線の中で重なる道は 1 本にまとめる。
 * 路線の順に返す。
 */
export function splitShared(lines: readonly { tracks: Tracks }[]): SplitTracks[] {
  // 同じ直線の上の線路ごとに、端の位置を集める
  const along = ({ a, b }: Tracks[number]) => {
    const step = gcd(b.x - a.x, b.y - a.y) * (b.x < a.x || (b.x === a.x && b.y < a.y) ? -1 : 1);
    const [dx, dy] = [(b.x - a.x) / step, (b.y - a.y) / step];
    const at = (t: RailEnd) => (dx === 0 ? t.y : t.x / dx);
    return { key: `${dx},${dy},${a.x * dy - a.y * dx}`, dx, dy, at };
  };
  const ends = new Map<string, Set<number>>();
  const real = ({ a, b }: Tracks[number]) => a.x !== b.x || a.y !== b.y;
  for (const track of lines.flatMap((l) => l.tracks).filter(real)) {
    const { key, at } = along(track);
    const set = ends.get(key) ?? new Set();
    ends.set(key, set.add(at(track.a)).add(at(track.b)));
  }
  const sorted = new Map([...ends].map(([key, set]) => [key, [...set].sort((x, y) => x - y)]));
  return lines.map(({ tracks }) => {
    const out: SplitTracks = { tracks: [], from: [] };
    const known = new Map<string, number>();
    tracks.forEach((track, i) => {
      if (!real(track)) {
        return;
      }
      const { key, dx, dy, at } = along(track);
      const [low, high] = [at(track.a), at(track.b)].sort((x, y) => x - y) as [number, number];
      const cuts = (sorted.get(key) ?? []).filter((t) => t >= low && t <= high);
      const tile = (t: number): RailEnd => ({
        x: track.a.x + dx * (t - at(track.a)),
        y: track.a.y + dy * (t - at(track.a)),
      });
      cuts.slice(1).forEach((end, k) => {
        const piece = { a: tile(cuts[k] ?? low), b: tile(end) };
        const name = trackKey(piece).key;
        const same = known.get(name);
        if (same === undefined) {
          known.set(name, out.tracks.length);
          out.tracks.push(piece);
          out.from.push([i]);
        } else {
          out.from[same]?.push(i);
        }
      });
    });
    return out;
  });
}

/** 路線ごと、線路ごとの並べ方。路線の `tracks` と同じ順に返す。 */
export function trackLanes(lines: readonly { index: number; tracks: Tracks }[]): TrackLane[][] {
  const users = new Map<string, number[]>();
  // 線路ごとの、向きをそろえる組の親と、親と同じ向きか（重みつきの素集合）
  const parents = new Map<string, { parent: string; same: boolean }>();
  const find = (key: string): { root: string; same: boolean } => {
    const up = parents.get(key);
    if (up === undefined || up.parent === key) {
      return { root: key, same: true };
    }
    const top = find(up.parent);
    const same = up.same === top.same;
    parents.set(key, { parent: top.root, same });
    return { root: top.root, same };
  };
  const links: { p: string; q: string; same: boolean; straight: number }[] = [];
  for (const line of lines) {
    const keys = line.tracks.map(trackKey);
    for (const key of new Set(keys.map((k) => k.key))) {
      users.set(key, [...(users.get(key) ?? []), line.index]);
    }
    for (const arms of armsAt(line.tracks).values()) {
      arms.forEach((p, i) => {
        for (const q of arms.slice(i + 1)) {
          const [kp, kq] = [keys[p.track], keys[q.track]];
          const straight = straightness(p, q);
          if (kp !== undefined && kq !== undefined && kp.key !== kq.key && straight > FOLLOWS) {
            // 片方が入り、もう片方が出れば、道なりに同じ向きである
            const same = (p.starts === kp.forward) !== (q.starts === kq.forward);
            links.push({ p: kp.key, q: kq.key, same, straight });
          }
        }
      });
    }
  }
  // まっすぐな組からそろえる。三角線のように全部はそろわない形では、きつい曲がりのほうで入れ替える
  links.sort((x, y) => y.straight - x.straight);
  for (const { p, q, same } of links) {
    const [rp, rq] = [find(p), find(q)];
    if (rp.root !== rq.root) {
      parents.set(rq.root, { parent: rp.root, same: (rp.same === rq.same) === same });
    }
  }
  for (const list of users.values()) {
    list.sort((x, y) => x - y);
  }
  return lines.map((line) =>
    line.tracks.map((track) => {
      const { key, forward } = trackKey(track);
      const list = users.get(key) ?? [line.index];
      return {
        count: list.length,
        slot: list.indexOf(line.index),
        side: find(key).same === forward ? 1 : -1,
      };
    }),
  );
}

/**
 * `splitShared` で分けた線路のうち、並べ方も元の線路も変わらない続きをつなぎ直す。ほかの路線が止まるだけの所で
 * 分かれたままにすると、バスの多い街で描く片が何倍にも増える。
 */
export function joinSplit(
  { tracks, from }: SplitTracks,
  lanes: readonly TrackLane[],
): SplitTracks & { lanes: TrackLane[] } {
  const out: SplitTracks & { lanes: TrackLane[] } = { tracks: [], from: [], lanes: [] };
  tracks.forEach((track, i) => {
    const [lane, sources = []] = [lanes[i], from[i]];
    if (lane === undefined) {
      return;
    }
    const [last, lastLane, lastSources] = [out.tracks.at(-1), out.lanes.at(-1), out.from.at(-1)];
    const follows =
      last !== undefined &&
      last.b.x === track.a.x &&
      last.b.y === track.a.y &&
      lastLane?.count === lane.count &&
      lastLane.slot === lane.slot &&
      lastLane.side === lane.side &&
      lastSources?.join() === sources.join();
    if (follows) {
      last.b = track.b;
    } else {
      out.tracks.push({ ...track });
      out.from.push(sources);
      out.lanes.push(lane);
    }
  });
  return out;
}

/**
 * 円弧でつながない角（バスの通る道路の角）で、角を出入りする 2 つの片の端を、角を 2 等分する線の上でそろえる。
 * 横に並べた線が、角の外側で途切れず、内側で突き抜けない。
 */
export function miterCorners(pieces: readonly CoursePiece[], tracks: Tracks): CoursePiece[] {
  const normals = new Map<string, readonly [number, number]>();
  for (const [key, [p, q, ...rest]] of armsAt(tracks)) {
    if (p === undefined || q === undefined || rest.length > 0) {
      continue;
    }
    const dot = straightness(p, q);
    if (dot > 0.99 || dot <= FOLLOWS) {
      continue;
    }
    // p から入って q へ出る向きの、それぞれの右の法線の和。長さは、線の幅が角の前後で変わらない値にする
    const x = (p.out[1] - q.out[1]) / (1 + dot);
    const y = (-p.out[0] + q.out[0]) / (1 + dot);
    normals.set(`${key}/${p.track}`, p.starts ? [-x, -y] : [x, y]);
    normals.set(`${key}/${q.track}`, q.starts ? [x, y] : [-x, -y]);
  }
  return pieces.map((piece) => {
    const [only, joined] = piece.tracks;
    const track = tracks[only?.track ?? -1];
    if (only === undefined || track === undefined || joined !== undefined) {
      return piece;
    }
    const last = piece.points.length - 1;
    const points = piece.points.map((point, i) => {
      const tile = i === 0 ? track.a : i === last ? track.b : null;
      const normal = tile && normals.get(`${tileKey(tile)}/${only.track}`);
      // 円弧に譲った端は、角の真ん中にない
      const atNode = tile && point.x === tile.x + 0.5 && point.y === tile.y + 0.5;
      return normal && atNode ? { ...point, nx: normal[0], ny: normal[1] } : point;
    });
    return { ...piece, points };
  });
}
