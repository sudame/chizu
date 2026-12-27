// 駐車場に停まっている車（docs/design.md の 3.6「地図の描き方」と、docs/map-style.md の「駐車場」）。
// 停めてある台数は中核が数え（chizu-wasm の parked）、どの枠に置くかは画面が決める。
// 枠は並びの順に、枠の並びの先頭から詰めて埋める。車の色は、建物の位置と枠の番号から決める。
// 描画だけで、乱数は使わない。台数が変わると、同じ枠の車は同じ色のまま、増減した枠だけが変わる。
// ここでは車の位置と向きだけを並べ、走る車と同じシェーダー（movers.ts）で描く。形、大きさ、色、窓の出る倍率は
// 走る車とそろう。

import { PARKED_STRIDE } from "../protocol/messages.ts";
import { type Lot, lotKey, type Strip } from "./lots.ts";
import { showsMovers } from "./stages.ts";

export type TileRect = { minX: number; minY: number; maxX: number; maxY: number };

/** 停めてある台数。建物の左上のマスで引く。 */
export function parseParked(data: ArrayLike<number>): Map<string, number> {
  const out = new Map<string, number>();
  for (let i = 0; i + PARKED_STRIDE <= data.length; i += PARKED_STRIDE) {
    out.set(lotKey(data[i] ?? 0, data[i + 1] ?? 0), data[i + 2] ?? 0);
  }
  return out;
}

/** 停めてある台数のうち、建物の中に停めてある台数。1 台以上ある建物だけを、建物の左上のマスで引く。 */
export function parseIndoorParked(data: ArrayLike<number>): Map<string, number> {
  const out = new Map<string, number>();
  for (let i = 0; i + PARKED_STRIDE <= data.length; i += PARKED_STRIDE) {
    const indoor = data[i + 3] ?? 0;
    if (indoor > 0) {
      out.set(lotKey(data[i] ?? 0, data[i + 1] ?? 0), indoor);
    }
  }
  return out;
}

/** 建物の左上のマスと枠の番号から、車の色を決める番号。走る車の ID の代わりにシェーダーへ渡す。 */
export function parkedCarId(x: number, y: number, slot: number): number {
  return (Math.imul(x, 7919) + Math.imul(y, 104729) + Math.imul(slot, 31)) >>> 0;
}

/** 枠 1 つの中心と、車の長い辺の向き。 */
type Slot = { cx: number; cy: number; alongX: boolean; forward: number };

/** 枠の並び 1 本の枠。車の入る側の反対（枠の奥）へ鼻を向ける。 */
export function slotsOf(s: Strip): Slot[] {
  const out: Slot[] = [];
  if (s.count <= 0) {
    return out;
  }
  if (s.openX !== 0) {
    const step = (s.y1 - s.y0) / s.count;
    for (let k = 0; k < s.count; k++) {
      out.push({
        cx: (s.x0 + s.x1) / 2,
        cy: s.y0 + step * (k + 0.5),
        alongX: true,
        forward: -s.openX,
      });
    }
  } else {
    const step = (s.x1 - s.x0) / s.count;
    for (let k = 0; k < s.count; k++) {
      out.push({
        cx: s.x0 + step * (k + 0.5),
        cy: (s.y0 + s.y1) / 2,
        alongX: false,
        forward: -s.openY,
      });
    }
  }
  return out;
}

/** 停めてある台数ぶんの枠。並びの順に先頭から詰める。台数が平面の枠より多い分は建物の中にあるので、描かない。 */
export function filledSlots(lot: Lot, parked: number): { slot: Slot; index: number }[] {
  const out: { slot: Slot; index: number }[] = [];
  let index = 0;
  for (const s of lot.strips) {
    for (const slot of slotsOf(s)) {
      if (index >= parked) {
        return out;
      }
      out.push({ slot, index });
      index++;
    }
  }
  return out;
}

/** 停まっている車 1 台の語の数。基準からの x と y（f32、マス）、向き（1 周を 65536 とする）、色を決める番号。 */
export const PARKED_CAR_WORDS = 4;

/** 停まっている車の並び。1 台は PARKED_CAR_WORDS 語で、位置は origin からの相対である。 */
export type ParkedCars = { origin: { x: number; y: number }; count: number; words: Uint32Array };

/** 枠の向きを、移動体の向きの値（x 軸から y 軸へ回る角度、1 周を 65536）に直す。 */
function headingOf(slot: Slot): number {
  return (slot.alongX ? 0 : 16384) + (slot.forward > 0 ? 0 : 32768);
}

const overlaps = (r: TileRect, x0: number, y0: number, x1: number, y1: number) =>
  x1 >= r.minX && x0 <= r.maxX && y1 >= r.minY && y0 <= r.maxY;

/** 範囲 `rect` に枠のある駐車場の、停まっている車を並べる。 */
export function parkedCars(
  lots: ReadonlyMap<string, Lot>,
  keys: ReadonlyMap<string, number>,
  rect: TileRect,
): ParkedCars {
  const origin = { x: rect.minX, y: rect.minY };
  const cars: { slot: Slot; id: number }[] = [];
  for (const [key, parked] of keys) {
    const lot = lots.get(key);
    if (lot === undefined || parked <= 0) {
      continue;
    }
    const near = lot.strips.some((s) => overlaps(rect, s.x0, s.y0, s.x1, s.y1));
    if (!near) {
      continue;
    }
    const [bx = 0, by = 0] = key.split(",").map(Number);
    for (const { slot, index } of filledSlots(lot, parked)) {
      if (overlaps(rect, slot.cx, slot.cy, slot.cx, slot.cy)) {
        cars.push({ slot, id: parkedCarId(bx, by, index) });
      }
    }
  }
  const words = new Uint32Array(cars.length * PARKED_CAR_WORDS);
  const floats = new Float32Array(words.buffer);
  cars.forEach(({ slot, id }, i) => {
    const at = i * PARKED_CAR_WORDS;
    floats[at] = slot.cx - origin.x;
    floats[at + 1] = slot.cy - origin.y;
    words[at + 2] = headingOf(slot);
    words[at + 3] = id;
  });
  return { origin, count: cars.length, words };
}

const contains = (outer: TileRect, inner: TileRect) =>
  outer.minX <= inner.minX &&
  outer.minY <= inner.minY &&
  outer.maxX >= inner.maxX &&
  outer.maxY >= inner.maxY;

/**
 * 停まっている車の並びを、要るときだけ作る。寄りの段より引いているあいだは作らない。
 * 見えている範囲に画面の 1/4 ずつの余白を足した範囲のぶんだけ作り、画面がその範囲の中にあるうちは作り直さない。
 * 台数か駐車場の形が変わったときは作り直す。
 */
export class ParkedCache {
  #lots: ReadonlyMap<string, Lot> = new Map();
  #parked: ReadonlyMap<string, number> = new Map();
  #rect: TileRect | null = null;
  #dirty = true;
  /** 並びを作った回数。test:wasm が、引いたときに作っていないかを見るのに使う。 */
  builds = 0;

  setLots(lots: ReadonlyMap<string, Lot>): void {
    this.#lots = lots;
    this.#dirty = true;
  }

  /** 台数を差し替える。作った範囲の中の駐車場の台数が変わったときだけ、作り直す印を立てる。 */
  setParked(parked: ReadonlyMap<string, number>): void {
    const before = this.#parked;
    this.#parked = parked;
    if (this.#dirty) {
      return;
    }
    const rect = this.#rect;
    if (rect === null) {
      this.#dirty = true;
      return;
    }
    const changed = (key: string) => {
      if ((before.get(key) ?? 0) === (parked.get(key) ?? 0)) {
        return false;
      }
      const lot = this.#lots.get(key);
      return lot?.strips.some((s) => overlaps(rect, s.x0, s.y0, s.x1, s.y1)) ?? false;
    };
    for (const key of before.keys()) {
      if (changed(key)) {
        this.#dirty = true;
        return;
      }
    }
    for (const key of parked.keys()) {
      if (!before.has(key) && changed(key)) {
        this.#dirty = true;
        return;
      }
    }
  }

  /** 次に要るときに、作り直す（WebGL のコンテキストを作り直したときなど）。 */
  invalidate(): void {
    this.#dirty = true;
  }

  update(zoom: number, view: TileRect): ParkedCars | null {
    if (!showsMovers(zoom)) {
      return null;
    }
    const tooWide =
      this.#rect !== null && this.#rect.maxX - this.#rect.minX > 2.5 * (view.maxX - view.minX) + 4;
    const outside = this.#rect === null || !contains(this.#rect, view) || tooWide;
    if (!this.#dirty && !outside) {
      return null;
    }
    if (outside) {
      const mx = (view.maxX - view.minX) / 4 + 1;
      const my = (view.maxY - view.minY) / 4 + 1;
      this.#rect = {
        minX: Math.floor(view.minX - mx),
        minY: Math.floor(view.minY - my),
        maxX: Math.ceil(view.maxX + mx),
        maxY: Math.ceil(view.maxY + my),
      };
    }
    this.#dirty = false;
    this.builds++;
    return parkedCars(this.#lots, this.#parked, this.#rect as TileRect);
  }
}
