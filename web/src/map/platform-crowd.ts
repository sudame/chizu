// 駅のホームで列車を待つ人（docs/map-style.md の「ホームの人」）。
// 待っている人の数と、乗り損ねた人の数は中核が数え（chizu-wasm の platforms）、どこに立つかは画面が決める。
// 1 人を 1 人として描くので、混んだ駅ではホームが人で埋まる。乗り損ねた人は赤い服にする。
// 列車が着くと、待っていた人がホームから列車の扉へ歩き、列車の下に隠れて消える。
// 列車が来ないうちに待ちきれなくなった人は、ホームの外へ歩いて出ていく。
// 描画だけで、乱数は使わない。歩く人と同じシェーダー（movers.ts）で描く。

import { layout } from "../protocol/snapshot.ts";
import { TICKS_PER_SECOND } from "./mover-interpolation.ts";
import { KIND_MISSED, KIND_WALK, STILL_BIT } from "./movers.ts";
import { PARKED_CAR_WORDS, type ParkedCars, type TileRect } from "./parked.ts";
import { showsMovers } from "./stages.ts";
import { type RailStation, stationFrame } from "./station.ts";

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

type Person = {
  slot: number;
  id: number;
  /** 歩き始めた tick。 */
  from: number;
  leaving: boolean;
  /** 出ていくときに、列車に乗るか。乗らない人はホームの外へ歩く。 */
  boards: boolean;
};

type Platform = {
  station: RailStation;
  front: boolean;
  people: Person[];
  /** 使っている立ち位置。 */
  taken: Set<number>;
  missed: number;
  /** 次の人の番号。服の色を決める。 */
  next: number;
};

/** 人が待っているホームの記録を読む。 */
export type PlatformRecord = {
  x: number;
  y: number;
  front: boolean;
  waiting: number;
  missed: number;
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
    this.#lastTick = frame.tick;
    let changed = this.#stale;
    this.#stale = false;
    const seen = new Set<string>();
    for (const r of records) {
      const station = this.#stations.get(`${r.x},${r.y}`);
      if (station === undefined || !overlaps(view, station)) {
        continue;
      }
      const key = `${r.x},${r.y},${r.front}`;
      seen.add(key);
      changed = this.#settle(key, station, r, cars) || changed;
    }
    for (const [key, p] of this.#platforms) {
      if (!overlaps(view, p.station)) {
        this.#platforms.delete(key);
        changed = true;
      } else if (!seen.has(key)) {
        changed = this.#leave(p, p.people.length, cars) || changed;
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

  /** ホームの人の数を記録にそろえる。変わったか、歩いている人がいれば true。 */
  #settle(key: string, station: RailStation, r: PlatformRecord, cars: () => Tiles): boolean {
    const known = this.#platforms.get(key);
    const p: Platform = known ?? {
      station,
      front: r.front,
      people: [],
      taken: new Set(),
      missed: 0,
      next: Math.imul(r.x, 7919) + Math.imul(r.y, 104729),
    };
    this.#platforms.set(key, p);
    const arrived = known !== undefined || this.#visible.has(station);
    const target = Math.min(r.waiting, r.front ? MAX_DRAWN_FRONT : MAX_DRAWN_BACK);
    const missed = Math.min(r.missed, target);
    const waiting = p.people.filter((q) => !q.leaving).length;
    const same = known !== undefined && waiting === target && p.missed === missed;
    p.missed = missed;
    if (waiting > target) {
      this.#leave(p, waiting - target, cars);
    }
    let slot = 0;
    for (let k = waiting; k < target; k++) {
      while (p.taken.has(slot)) {
        slot++;
      }
      p.taken.add(slot);
      const from = arrived ? this.#clock : this.#clock - ENTER_TICKS;
      p.people.push({ slot, id: p.next++ >>> 0, from, leaving: false, boards: false });
    }
    return !same;
  }

  /** 先に並んだ人から `count` 人を、少しずつずらして歩かせる。このホームに列車がいれば扉へ、いなければ外へ向かう。 */
  #leave(p: Platform, count: number, cars: () => Tiles): boolean {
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
        q.leaving = true;
        q.boards = boards;
        q.from = this.#clock + (BOARD_SPREAD * k) / Math.max(count, 1);
        k++;
      }
    }
    return k > 0;
  }

  /** 列車に乗り終えた人と、乗る途中で列車が動き出した人を消す。歩いている人がいれば true。 */
  #finish(p: Platform, cars: () => Tiles): boolean {
    const before = p.people.length;
    const at = p.people.some((q) => q.boards) ? carsAt(cars(), p) : [];
    const hasCar = (q: Person) => {
      const door = nearestDoor(standingAt(q.slot, p.front).s);
      return at.some((s) => Math.abs(s - door) <= CAR_REACH);
    };
    p.people = p.people.filter((q) => {
      const gone = q.leaving && (this.#clock >= q.from + BOARD_TICKS || (q.boards && !hasCar(q)));
      if (gone) {
        p.taken.delete(q.slot);
      }
      return !gone;
    });
    return (
      p.people.length !== before ||
      p.people.some((q) => q.leaving || this.#clock < q.from + ENTER_TICKS)
    );
  }

  #place(origin: { x: number; y: number }): ParkedCars {
    let count = 0;
    for (const p of this.#platforms.values()) {
      count += p.people.length;
    }
    const words = new Uint32Array(count * PARKED_CAR_WORDS);
    const floats = new Float32Array(words.buffer);
    let i = 0;
    for (const p of this.#platforms.values()) {
      const { point } = stationFrame(p.station);
      const side = p.front ? 1 : -1;
      let order = 0;
      for (const q of p.people) {
        const stand = standingAt(q.slot, p.front);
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
        } else if (!q.leaving && t < ENTER_TICKS) {
          // ホームの外の側から、立つ所まで歩いてくる
          const k = smooth(Math.max(t, 0) / ENTER_TICKS);
          to = stand;
          at = { s: stand.s, d: stand.d + side * (1 - k) * (OUTSIDE - Math.abs(stand.d)) };
          moving = true;
        }
        // 次の枠までに歩き終えても、立ち止まった姿に並べ直す
        this.#stale ||= moving;
        const missed = !q.leaving && order < p.missed;
        order += q.leaving ? 0 : 1;
        const [a, b] = [point(at.s, at.d), point(to.s, to.d)];
        const kind = (missed ? KIND_MISSED : KIND_WALK) | (moving ? 0 : STILL_BIT);
        const w = i * PARKED_CAR_WORDS;
        floats[w] = a.x - origin.x;
        floats[w + 1] = a.y - origin.y;
        words[w + 2] = (headingOf(b.x - a.x, b.y - a.y) | (kind << 16)) >>> 0;
        words[w + 3] = q.id;
        i++;
      }
    }
    return { origin, count, words };
  }
}
