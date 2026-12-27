// 火事の印。燃えている建物に、残り時間の輪と、消防が間に合うかを付けて見せ、終われば消し止めたか焼けたかを残す。
// 動く印は数個なので、地図のキャンバスを描き直さずに、地図の上の要素で見せる。

import {
  BURN_TICKS,
  type Burning,
  burntSites,
  type Fires,
  newlyEnded,
  savedLikely,
} from "./fires.ts";
import { GLYPH_PATHS } from "./map/facility-symbols.ts";
import type { Tile } from "./map/roads.ts";

/** 終わったばかりの火事の印を出しておく長さ（ミリ秒）。CSS の fire-ended と合わせる。 */
const ENDED_MS = 4000;

const FLAME = `<svg class="flame" viewBox="-1.1 -1.1 2.2 2.2"><path d="${GLYPH_PATHS.flame}" /></svg>`;
const icon = (id: string) => `<svg class="fire-icon"><use href="#${id}" /></svg>`;

type Mark = { el: HTMLElement; at: Tile };

/** `root` に火事の印を並べる。`isEmpty` は、マスにいま建物がないか。焼け跡に建て直されたら、焼け跡の印を消す。 */
export function setupFireMarks(root: HTMLElement, isEmpty: (at: Tile) => boolean) {
  let before: Fires = { burning: [], ended: [] };
  let started = false;
  const burning = new Map<string, Mark>();
  const burnt = new Map<string, Mark>();
  const ended = new Set<Mark>();
  let placed = "";

  const make = (kind: string, html: string, at: Tile): Mark => {
    const el = document.createElement("div");
    el.className = `fire-mark ${kind}`;
    el.innerHTML = html;
    root.append(el);
    placed = "";
    return { el, at };
  };
  /** 印を `wanted` に合わせる。残る印は作り直さず、動きが途切れないようにする。 */
  const sync = <T extends Tile>(
    marks: Map<string, Mark>,
    wanted: readonly T[],
    create: (t: T) => Mark,
  ) => {
    const next = new Map(wanted.map((t) => [`${t.x},${t.y}`, t]));
    for (const [key, mark] of marks) {
      if (!next.has(key)) {
        mark.el.remove();
        marks.delete(key);
      }
    }
    for (const [key, t] of next) {
      if (!marks.has(key)) {
        marks.set(key, create(t));
      }
    }
  };
  const dress = (mark: Mark, { ticksLeft, cover }: Burning) => {
    const safe = savedLikely(cover);
    mark.el.style.setProperty("--left", Math.min(1, ticksLeft / BURN_TICKS).toFixed(3));
    if (mark.el.dataset.safe !== String(safe)) {
      mark.el.dataset.safe = String(safe);
      mark.el.querySelector("use")?.setAttribute("href", safe ? "#i-check" : "#i-close");
    }
  };

  return {
    update(fires: Fires): void {
      // 開いたばかりのときと、街が入れ替わったときの差は、火事の終わりではない
      for (const { at, saved } of started ? newlyEnded(before, fires) : []) {
        // 焼け落ちた所は、すぐに建て直されても気づけるよう、焼け跡の印とは別に大きく出す
        const mark = make(saved ? "saved" : "lost", saved ? icon("i-check") : FLAME, at);
        ended.add(mark);
        setTimeout(() => {
          mark.el.remove();
          ended.delete(mark);
        }, ENDED_MS);
      }
      started = true;
      before = fires;
      sync(burning, fires.burning, (t) =>
        make(
          "burning",
          `<span class="fire-glow"></span><span class="fire-ring"></span>${FLAME}<span class="fire-badge">${icon("i-close")}</span>`,
          t,
        ),
      );
      for (const b of fires.burning) {
        const mark = burning.get(`${b.x},${b.y}`);
        if (mark !== undefined) {
          dress(mark, b);
        }
      }
      sync(burnt, burntSites(fires).filter(isEmpty), (t) =>
        make("burnt", FLAME, { x: t.x + 0.5, y: t.y + 0.5 }),
      );
      // test:wasm が読む
      root.dataset.marks = `${burning.size},${burnt.size}`;
    },
    /** 街を差し替えたとき。次の差を、火事の終わりと見なさない。 */
    reset(): void {
      started = false;
    },
    /** カメラが動いたか、印が増えたときだけ、位置を合わせる。 */
    frame(cameraKey: string, toScreen: (at: Tile) => { x: number; y: number }): void {
      if (cameraKey === placed) {
        return;
      }
      placed = cameraKey;
      for (const { el, at } of [...burning.values(), ...burnt.values(), ...ended]) {
        const p = toScreen(at);
        el.style.translate = `${p.x}px ${p.y}px`;
      }
    },
  };
}
