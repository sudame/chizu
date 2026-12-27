// 駅のホームで列車を待つ人（docs/map-style.md の「ホームの人」）。
// 待っている人の数と、乗り損ねた人の数は中核が数え（chizu-wasm の platforms）、どこに立つかは画面が決める。
// 1 人を 1 人として描くので、混んだ駅ではホームが人で埋まる。乗り損ねた人は赤い服にする。
// 列車が着くと、待っていた人がホームから列車の扉へ歩き、列車の下に隠れて消える。
// 列車から降りた人は、扉から出てホームを歩き、駅舎か跨線橋の屋根の下へ消える。その先は歩く人（movers.ts）が出入口から始まる。
// 列車が来ないうちに待ちきれなくなった人は、ホームの外へ歩いて出ていく。
// 描画だけで、乱数は使わない。歩く人と同じシェーダー（movers.ts）で描く。

import { layout } from "../protocol/snapshot.ts";
import { TICKS_PER_SECOND } from "./mover-interpolation.ts";
import { KIND_MISSED, KIND_WALK, STILL_BIT } from "./movers.ts";
import { PARKED_CAR_WORDS, type ParkedCars, type TileRect } from "./parked.ts";
import { showsMovers } from "./stages.ts";
import { type RailStation, type StationWays, stationFrame, stationWays } from "./station.ts";

/** ホームに立てる範囲。間口に沿う位置の端と、線路の中心から離れる幅（マス）。前のホームは駅舎の手前まで。 */
const EDGE = 4.8;
const NEAR = 0.6;
const FAR_FRONT = 0.92;
const FAR_BACK = 1.44;
/** 1 つのホームに描く人の上限。ここまで来ると肩がぶつかる混み方で、これより増えても見え方は変わらない。 */
export const MAX_DRAWN_FRONT = 380;
export const MAX_DRAWN_BACK = 760;
/** 列車の扉の、間口に沿う位置（マス）。4 両に 2 つずつ。 */
const DOORS = [-4.35, -3.15, -1.85, -0.65, 0.65, 1.85, 3.15, 4.35];
/** 乗る人が消える所の、線路の中心からの幅（マス）。列車の車体の下になる。 */
const DOOR_AT = 0.24;

/** 来る人が歩き始め、出ていく人が消える、線路の中心からの幅（マス）。ホームの外の側になる。 */
const OUTSIDE = 1.45;

/** 乗る人の扉から車両の真ん中までの、間口に沿う幅（マス）の上限。これより離れたら、列車はもう動き出している。 */
const CAR_REACH = 1.25;

/** 1 人が立つ所まで歩いてくる時間と、乗るときに歩く時間、最初の人から最後の人までが歩き出す幅（tick）。 */
const ENTER_TICKS = 5;
const BOARD_TICKS = 5;
const BOARD_SPREAD = 8;

/** 降りた人が歩く速さ（マス/tick）。chizu-core の WALK_SPEED と同じ、時速 5km。 */
const ALIGHT_SPEED = 0.174;
/** 列車が止まってから、最初の人が降りるまで（tick）。画面の列車は、中核より 1 tick 遅れて止まる。 */
const DOORS_OPEN = 1;
/** 最初の人から最後の人までが列車を降りる幅（tick）の上限と、1 tick に降りる人数。乗る人は、降りる人を待ってから動く。 */
const ALIGHT_SPREAD = 5;
const ALIGHT_PER_TICK = 20;
/** 1 本の列車から降りる人を描く上限。列車の定員（chizu-core の TRAIN_CAPACITY）である。 */
const MAX_ALIGHTING = 400;
/** これより速いと、降りた人は 1 枠か 2 枠で歩き終えてちらつくだけなので描かない。 */
const MAX_ALIGHT_SPEED = 48;
/** 前の枠からこれより tick が進んでいたら（裏に回していたタブなど）、そのあいだに降りた人は描かない。列車が駅に止まる時間である。 */
const MAX_ALIGHT_GAP = 20;
/** 降りた人がホームに沿って歩く所の、線路の中心からの幅（マス）。黄色い線の外から、屋根の下に隠れない所まで。 */
const LANE_NEAR = 0.7;
const LANE_FAR = 0.92;
/** 向かいのホームの列車へ乗り換える人が、降りてから跨線橋を渡ってこちらのホームに出るまで（tick）。 */
const CROSS_TICKS = 12;
/** 駅舎の屋根の下に隠れる、線路の中心からの幅（マス）。 */
const UNDER_HALL = 1.05;

type Spot = { s: number; d: number };

/** 列車から降りて歩く人。`path` は駅の座標での折れ線で、`length` はその長さ（マス）。 */
type Alighter = { id: number; from: number; path: Spot[]; length: number };

type Person = {
  slot: number;
  id: number;
  /** 歩き始めた tick。 */
  from: number;
  leaving: boolean;
  /** 出ていくときに、列車に乗るか。乗らない人はホームの外へ歩く。 */
  boards: boolean;
  /** 歩き始める所と、立つ所まで歩く時間（tick）。乗り換える人は、列車の扉か跨線橋から来る。 */
  start: Spot;
  enter: number;
  /** 出ていくときに歩き始める所。立つ所へ歩いている途中なら、その途中の所になる。 */
  leaveAt: Spot;
};

type Platform = {
  station: RailStation;
  front: boolean;
  people: Person[];
  /** 列車から降りて、出入口へ歩いている人。 */
  alighters: Alighter[];
  /** 前の枠までに降りた人の合計。 */
  alighted: number;
  ways: StationWays;
  /** 使っている立ち位置。 */
  taken: Set<number>;
  missed: number;
  /** 次の人の番号。服の色を決める。 */
  next: number;
};

/** 人が待っているか、人が降りたホームの記録。 */
export type PlatformRecord = {
  x: number;
  y: number;
  front: boolean;
  waiting: number;
  missed: number;
  /** 数え始めてからこのホームで降りた人の合計（u32）。 */
  alighted: number;
};

export function parsePlatforms(words: ArrayLike<number>): PlatformRecord[] {
  const out: PlatformRecord[] = [];
  const at = layout.platform;
  for (let i = 0; i + layout.platformWords <= words.length; i += layout.platformWords) {
    out.push({
      x: words[i + at.x] ?? 0,
      y: words[i + at.y] ?? 0,
      front: words[i + at.front] === 1,
      waiting: words[i + at.waiting] ?? 0,
      missed: words[i + at.missed] ?? 0,
      alighted: (words[i + at.alighted] ?? 0) >>> 0,
    });
  }
  return out;
}

const nearestDoor = (s: number) =>
  DOORS.reduce((best, d) => (Math.abs(d - s) < Math.abs(best - s) ? d : best));

/** `n` から決まる、0 以上 1 未満のばらけた値。 */
const scatter = (n: number) => {
  const h = Math.imul(n ^ (n >>> 15), 0x2c1b3c6d);
  return (Math.imul(h ^ (h >>> 12), 0x297a2d39) >>> 8) / 2 ** 24;
};

/** 立ち位置の格子の、間口に沿う列の数。行の数は、上限の人数がちょうど収まるように決める。 */
const COLUMNS = 96;

/**
 * 立ち位置を、埋まっていく順に並べた表。扉の前と線路に近いほうから集まり、1 つおきに立ってから間を詰めるので、
 * 人が少ないと扉ごとの列に、多いとホームの奥まで埋まった人だかりに見える。
 */
function spotsOf(front: boolean): { s: number; d: number }[] {
  const depth = (front ? FAR_FRONT : FAR_BACK) - NEAR;
  const rows = Math.ceil((front ? MAX_DRAWN_FRONT : MAX_DRAWN_BACK) / COLUMNS);
  const spots = Array.from({ length: COLUMNS * rows }, (_, i) => {
    const [column, row] = [i % COLUMNS, Math.floor(i / COLUMNS)];
    const random = (k: number) => scatter(i * 4 + k + (front ? 1 : 100_003));
    const s = (((column + 0.15 + 0.7 * random(0)) / COLUMNS) * 2 - 1) * EDGE;
    const d = NEAR + ((row + 0.15 + 0.7 * random(1)) / rows) * depth;
    const order =
      Math.abs(s - nearestDoor(s)) * 0.8 +
      (d - NEAR) * 0.8 +
      ((column + row) % 2) * 0.5 +
      random(2) * 0.5;
    return { s, d: front ? d : -d, order };
  });
  return spots.sort((a, b) => a.order - b.order).map(({ s, d }) => ({ s, d }));
}

const SPOTS_FRONT = spotsOf(true);
const SPOTS_BACK = spotsOf(false);

/** 立ち位置 `slot` の、駅の座標（stationFrame）での位置。人が増えても、前からいる人は動かない。 */
export function standingAt(slot: number, front: boolean): { s: number; d: number } {
  const spots = front ? SPOTS_FRONT : SPOTS_BACK;
  return spots[slot % spots.length] ?? { s: 0, d: front ? NEAR : -NEAR };
}

/**
 * 扉 `door` から降りた人 `id` が、ホームを通って見えなくなるまでの道。このホームの側に出入口があれば駅舎へ、
 * 反対側にだけあれば跨線橋へ向かう。両側にあれば半分ずつに分かれる。
 */
export function alightingPath(door: number, id: number, front: boolean, ways: StationWays): Spot[] {
  const side = front ? 1 : -1;
  const random = (k: number) => scatter(Math.imul(id, 4) + k);
  const own = front ? ways.front : ways.back;
  const other = front ? ways.back : ways.front;
  const s = door + (random(0) - 0.5) * 0.24;
  const lane = side * (LANE_NEAR + (LANE_FAR - LANE_NEAR) * random(1));
  const start = [
    { s, d: side * DOOR_AT },
    { s, d: lane },
  ];
  if (ways.passage !== null && other !== undefined && (own === undefined || random(2) < 0.5)) {
    return [...start, { s: ways.passage, d: lane }];
  }
  // 跨線橋のない駅の奥のホームには駅舎がないので、出入口の真向かいからホームの外へ出る
  const out = Math.min(Math.max(own ?? other ?? 0, -EDGE), EDGE) + (random(3) - 0.5) * 0.5;
  const hidden = front || own !== undefined;
  return [...start, { s: out, d: lane }, { s: out, d: side * (hidden ? UNDER_HALL : OUTSIDE) }];
}

const lengthOf = (path: readonly Spot[]) =>
  path.reduce((sum, p, i) => {
    const q = path[i - 1];
    return q === undefined ? sum : sum + Math.hypot(p.s - q.s, p.d - q.d);
  }, 0);

/** 折れ線を `far` マス進んだ所と、そこから向かう点。 */
function along(path: readonly Spot[], far: number): { at: Spot; to: Spot } {
  let left = far;
  for (let i = 1; i < path.length; i++) {
    const [p, q] = [path[i - 1] as Spot, path[i] as Spot];
    const length = Math.hypot(q.s - p.s, q.d - p.d);
    if (left < length) {
      const k = left / length;
      return { at: { s: p.s + (q.s - p.s) * k, d: p.d + (q.d - p.d) * k }, to: q };
    }
    left -= length;
  }
  const last = path[path.length - 1] as Spot;
  return { at: last, to: last };
}

/** 点へ向かう向きを、移動体の向きの値（x 軸から y 軸へ回る角度、1 周を 65536）に直す。 */
const headingOf = (dx: number, dy: number) =>
  Math.round((Math.atan2(dy, dx) / (2 * Math.PI)) * 65536) & 0xffff;

const smooth = (t: number) => t * t * (3 - 2 * t);

const overlaps = (r: TileRect, st: RailStation) =>
  st.max.x + 1 >= r.minX && st.min.x <= r.maxX && st.max.y + 1 >= r.minY && st.min.y <= r.maxY;

type Tiles = readonly { x: number; y: number }[];

/** ホーム `p` に面した線路にいる車両の、間口に沿う位置。列車は、複線のホームに近い側の線路に止まる。 */
function carsAt(cars: Tiles, { station: st, front }: Platform): number[] {
  const out: number[] = [];
  for (const c of cars) {
    if (c.x < st.min.x || c.x > st.max.x + 1 || c.y < st.min.y || c.y > st.max.y + 1) {
      continue;
    }
    const dx = c.x - (st.min.x + st.max.x + 1) / 2;
    const dy = c.y - (st.min.y + st.max.y + 1) / 2;
    if (dx * st.toward.x + dy * st.toward.y > 0 === front) {
      out.push(dy * st.toward.x - dx * st.toward.y);
    }
  }
  return out;
}

/** ホーム `p` に止まっている列車の、車両のある所の扉。 */
function openDoors(cars: Tiles, p: Platform): number[] {
  const at = carsAt(cars, p);
  return DOORS.filter((door) => at.some((s) => Math.abs(s - door) <= CAR_REACH));
}

export class PlatformCrowd {
  #stations = new Map<string, RailStation>();
  readonly #platforms = new Map<string, Platform>();
  #clock = 0;
  #last: number | null = null;
  #lastTick = 0;
  /** 覚えている人を捨てたので、前に渡した並びが古い。 */
  #stale = false;
  /** 前の枠で見えていた駅。空のホームに来た人を、画面に入ったばかりのホームの人と分ける。 */
  #visible = new Set<RailStation>();
  /** 並びを作り直した数。動きがなければ増えない。 */
  builds = 0;

  setStations(stations: readonly RailStation[]): void {
    this.#stations = new Map(stations.map((s) => [`${s.min.x},${s.min.y}`, s]));
    this.#forget();
  }

  #forget(): void {
    this.#platforms.clear();
    this.#visible.clear();
    this.#stale = true;
  }

  /**
   * 見えているホームの人の並び。前と同じなら null を返す。寄りの段より引いているあいだは、何も並べない。
   * 画面に入ったばかりのホームと、時刻が戻った街では、歩いてくるところを見せずに立たせる。
   * `cars` は、いまの枠の列車の車両の位置を返す。人が減ったときと、乗る人が歩いているあいだだけ呼ぶ。
   */
  update(
    records: readonly PlatformRecord[],
    frame: { tick: number; speed: number; paused: boolean; now: number },
    zoom: number,
    view: TileRect,
    cars: () => Tiles,
  ): ParkedCars | null {
    const passed = this.#last === null ? 0 : Math.min(frame.now - this.#last, 250);
    this.#last = frame.now;
    if (!showsMovers(zoom)) {
      this.#forget();
      return null;
    }
    if (!frame.paused) {
      this.#clock += (passed / 1000) * TICKS_PER_SECOND * frame.speed;
    }
    // 取り消しや読み込みで街が替わった
    if (frame.tick < this.#lastTick) {
      this.#forget();
    }
    const skipped = frame.tick - this.#lastTick > MAX_ALIGHT_GAP;
    this.#lastTick = frame.tick;
    let changed = this.#stale;
    this.#stale = false;
    const seen = new Set<string>();
    const offs = skipped ? new Map<string, number>() : this.#alighted(records, frame.speed);
    for (const r of records) {
      const station = this.#stations.get(`${r.x},${r.y}`);
      if (station === undefined || !overlaps(view, station)) {
        continue;
      }
      const key = `${r.x},${r.y},${r.front}`;
      seen.add(key);
      const across = offs.get(`${r.x},${r.y},${!r.front}`) ?? 0;
      changed = this.#settle(key, station, r, offs.get(key) ?? 0, across, cars) || changed;
    }
    for (const [key, p] of this.#platforms) {
      if (!overlaps(view, p.station)) {
        this.#platforms.delete(key);
        changed = true;
      } else if (!seen.has(key)) {
        changed = this.#leave(p, p.people.length, 0, cars) || changed;
        p.missed = 0;
      }
      changed = this.#finish(p, cars) || changed;
    }
    this.#visible = new Set([...this.#stations.values()].filter((st) => overlaps(view, st)));
    if (!changed) {
      return null;
    }
    this.builds++;
    return this.#place({ x: Math.floor(view.minX), y: Math.floor(view.minY) });
  }

  /** 前の枠からあとに降りた人の、ホームごとの数。数え直されて減ったときと、画面に入る前に降りた人は数えない。 */
  #alighted(records: readonly PlatformRecord[], speed: number): Map<string, number> {
    const out = new Map<string, number>();
    if (speed > MAX_ALIGHT_SPEED) {
      return out;
    }
    for (const r of records) {
      const station = this.#stations.get(`${r.x},${r.y}`);
      const key = `${r.x},${r.y},${r.front}`;
      const known = this.#platforms.get(key);
      if (known === undefined && (station === undefined || !this.#visible.has(station))) {
        continue;
      }
      const off = (r.alighted - (known?.alighted ?? 0)) >>> 0;
      if (off > 0 && off < 2 ** 31) {
        out.set(key, off);
      }
    }
    return out;
  }

  /**
   * ホームの人の数を記録にそろえる。変わったか、歩いている人がいれば true。`off` はこのホームで、`across` は
   * 向かいのホームで、前の枠からあとに降りた人の数。
   */
  #settle(
    key: string,
    station: RailStation,
    r: PlatformRecord,
    off: number,
    across: number,
    cars: () => Tiles,
  ): boolean {
    const known = this.#platforms.get(key);
    const arrived = known !== undefined || this.#visible.has(station);
    const p: Platform = known ?? {
      station,
      front: r.front,
      people: [],
      alighters: [],
      alighted: r.alighted,
      ways: stationWays(station),
      taken: new Set(),
      missed: 0,
      next: Math.imul(r.x, 7919) + Math.imul(r.y, 104729),
    };
    this.#platforms.set(key, p);
    const target = Math.min(r.waiting, r.front ? MAX_DRAWN_FRONT : MAX_DRAWN_BACK);
    const missed = Math.min(r.missed, target);
    const waiting = p.people.filter((q) => !q.leaving).length;
    const same = known !== undefined && waiting === target && p.missed === missed;
    p.missed = missed;
    p.alighted = r.alighted;
    const doors = off > 0 ? openDoors(cars(), p) : [];
    const count = doors.length > 0 ? Math.min(off, MAX_ALIGHTING) : 0;
    // 降りたのと同じ枠でホームに増えた人は、乗り換える人とみなす。このホームで降りた人を先に数え、残りは向かいから来る
    const changing = Math.min(count, Math.max(target - waiting, 0));
    const spread = Math.min(count / ALIGHT_PER_TICK, ALIGHT_SPREAD);
    for (let k = changing; k < count; k++) {
      const id = p.next++ >>> 0;
      const path = alightingPath(doors[k % doors.length] ?? 0, id, p.front, p.ways);
      const from = this.#clock + DOORS_OPEN + (spread * k) / count;
      p.alighters.push({ id, from, path, length: lengthOf(path) });
    }
    if (waiting > target) {
      this.#leave(p, waiting - target, count > 0 ? DOORS_OPEN + spread : 0, cars);
    }
    let slot = 0;
    for (let k = waiting; k < target; k++) {
      while (p.taken.has(slot)) {
        slot++;
      }
      p.taken.add(slot);
      const n = k - waiting;
      const stand = standingAt(slot, p.front);
      const side = p.front ? 1 : -1;
      let start: Spot = { s: stand.s, d: side * OUTSIDE };
      let late = 0;
      let enter = ENTER_TICKS;
      if (n < changing) {
        start = { s: nearestDoor(stand.s), d: side * DOOR_AT };
        late = DOORS_OPEN + (spread * n) / count;
      } else if (n - changing < across) {
        late = CROSS_TICKS + scatter(p.next) * ALIGHT_SPREAD;
        if (p.ways.passage !== null) {
          start = { s: p.ways.passage, d: stand.d };
          enter = Math.max(Math.abs(stand.s - start.s) / ALIGHT_SPEED, ENTER_TICKS);
        }
      }
      const from = arrived ? this.#clock + late : this.#clock - enter;
      const id = p.next++ >>> 0;
      p.people.push({
        slot,
        id,
        from,
        leaving: false,
        boards: false,
        start,
        enter,
        leaveAt: stand,
      });
    }
    return !same || count > 0;
  }

  /** 先に並んだ人から `count` 人を、`delay` tick 待ってから、少しずつずらして歩かせる。このホームに列車がいれば扉へ、いなければ外へ向かう。 */
  #leave(p: Platform, count: number, delay: number, cars: () => Tiles): boolean {
    if (p.people.every((q) => q.leaving)) {
      return false;
    }
    const boards = carsAt(cars(), p).length > 0;
    let k = 0;
    for (const q of p.people) {
      if (k >= count) {
        break;
      }
      if (!q.leaving) {
        q.leaveAt = this.#entering(q, p.front);
        q.leaving = true;
        q.boards = boards;
        q.from = this.#clock + (boards ? delay : 0) + (BOARD_SPREAD * k) / Math.max(count, 1);
        k++;
      }
    }
    return k > 0;
  }

  /** 来たばかりの人 `q` がいまいる所。歩き終えていれば、立つ所になる。 */
  #entering(q: Person, front: boolean): Spot {
    const stand = standingAt(q.slot, front);
    const k = smooth(Math.min(Math.max(this.#clock - q.from, 0) / q.enter, 1));
    return {
      s: q.start.s + (stand.s - q.start.s) * k,
      d: q.start.d + (stand.d - q.start.d) * k,
    };
  }

  /** 列車に乗り終えた人、乗る途中で列車が動き出した人、降りて見えなくなる所まで歩いた人を消す。歩いている人がいれば true。 */
  #finish(p: Platform, cars: () => Tiles): boolean {
    const before = p.people.length;
    const at = p.people.some((q) => q.boards) ? carsAt(cars(), p) : [];
    const hasCar = (q: Person) => {
      const door = nearestDoor(q.leaveAt.s);
      return at.some((s) => Math.abs(s - door) <= CAR_REACH);
    };
    p.people = p.people.filter((q) => {
      const gone = q.leaving && (this.#clock >= q.from + BOARD_TICKS || (q.boards && !hasCar(q)));
      if (gone) {
        p.taken.delete(q.slot);
      }
      return !gone;
    });
    const walking = p.alighters.length > 0;
    p.alighters = p.alighters.filter((a) => (this.#clock - a.from) * ALIGHT_SPEED < a.length);
    return (
      walking ||
      p.people.length !== before ||
      p.people.some((q) => q.leaving || this.#clock < q.from + q.enter)
    );
  }

  #place(origin: { x: number; y: number }): ParkedCars {
    let count = 0;
    for (const p of this.#platforms.values()) {
      count += p.people.length + p.alighters.length;
    }
    const words = new Uint32Array(count * PARKED_CAR_WORDS);
    const floats = new Float32Array(words.buffer);
    let i = 0;
    const put = (
      a: { x: number; y: number },
      b: { x: number; y: number },
      kind: number,
      id: number,
    ) => {
      const w = i * PARKED_CAR_WORDS;
      floats[w] = a.x - origin.x;
      floats[w + 1] = a.y - origin.y;
      words[w + 2] = (headingOf(b.x - a.x, b.y - a.y) | (kind << 16)) >>> 0;
      words[w + 3] = id;
      i++;
    };
    for (const p of this.#platforms.values()) {
      const { point } = stationFrame(p.station);
      const side = p.front ? 1 : -1;
      let order = 0;
      for (const q of p.people) {
        const stand = q.leaving ? q.leaveAt : standingAt(q.slot, p.front);
        const t = this.#clock - q.from;
        let at = stand;
        let to = { s: stand.s + (((q.id * 7) % 11) - 5) * 0.06, d: 0 };
        let moving = false;
        if (q.leaving && t > 0) {
          to = q.boards
            ? { s: nearestDoor(stand.s), d: side * DOOR_AT }
            : { s: stand.s, d: side * OUTSIDE };
          const k = Math.min(t / BOARD_TICKS, 1);
          at = { s: stand.s + (to.s - stand.s) * k, d: stand.d + (to.d - stand.d) * k };
          moving = k < 1;
        } else if (!q.leaving && t < q.enter) {
          to = stand;
          at = this.#entering(q, p.front);
          moving = true;
        }
        // 次の枠までに歩き終えても、立ち止まった姿に並べ直す
        this.#stale ||= moving;
        const missed = !q.leaving && order < p.missed;
        order += q.leaving ? 0 : 1;
        // 乗り換える人は、まだこのホームに着いていないあいだは描かない
        if (!q.leaving && t < 0) {
          continue;
        }
        const [a, b] = [point(at.s, at.d), point(to.s, to.d)];
        const kind = (missed ? KIND_MISSED : KIND_WALK) | (moving ? 0 : STILL_BIT);
        put(a, b, kind, q.id);
      }
      for (const a of p.alighters) {
        // まだ降りていない人は、列車の下の扉の所にいて見えない
        const { at, to } = along(a.path, Math.max(this.#clock - a.from, 0) * ALIGHT_SPEED);
        put(point(at.s, at.d), point(to.s, to.d), KIND_WALK, a.id);
      }
    }
    return { origin, count: i, words };
  }
}
