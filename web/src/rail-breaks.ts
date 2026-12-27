// 路線を引けなかったとき、線路のどこを直せばよいかを地図の上に示す印。途切れた所には、端と端を結ぶ赤い破線と切れた線路の絵を、
// つながっていても列車が折り返さないと通れない所には、折り返しの絵を出す。

import type { Tile } from "./map/roads.ts";

export type RailBreaks = {
  /** 途切れた所の、手前の端と先の端のマス。 */
  gaps: { from: Tile; to: Tile }[];
  /** 列車が向きを変えないと通れない所のマス。 */
  turns: Tile[];
};

/** outcome の `railGaps` と `railTurns` を読む。示す所がなければ null。 */
export function parseRailBreaks(
  gaps: readonly number[] = [],
  turns: readonly number[] = [],
): RailBreaks | null {
  const tile = (v: readonly number[], i: number): Tile => ({ x: v[i] ?? 0, y: v[i + 1] ?? 0 });
  const out: RailBreaks = { gaps: [], turns: [] };
  for (let i = 0; i + 4 <= gaps.length; i += 4) {
    out.gaps.push({ from: tile(gaps, i), to: tile(gaps, i + 2) });
  }
  for (let i = 0; i + 2 <= turns.length; i += 2) {
    out.turns.push(tile(turns, i));
  }
  return out.gaps.length + out.turns.length === 0 ? null : out;
}

/** 印ごとの真ん中の、地図の上の座標。 */
export function breakCenters({ gaps, turns }: RailBreaks): Tile[] {
  return [
    ...gaps.map(({ from, to }) => ({ x: (from.x + to.x + 1) / 2, y: (from.y + to.y + 1) / 2 })),
    ...turns.map((t) => ({ x: t.x + 0.5, y: t.y + 0.5 })),
  ];
}

/** 途切れた所がこれより短く見えるときは、絵を線の横へずらして、線を隠さない（px）。 */
const SHORT_PX = 64;
const ASIDE_PX = 34;

/** 途切れた所の絵の位置。長ければ線の真ん中、短ければ真ん中から線の横へずらした所にする。 */
export function badgeAt(
  a: { x: number; y: number },
  b: { x: number; y: number },
): { x: number; y: number } {
  const [dx, dy] = [b.x - a.x, b.y - a.y];
  const length = Math.hypot(dx, dy);
  const middle = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
  if (length >= SHORT_PX || length === 0) {
    return middle;
  }
  // 右か、横に延びる線なら上へずらす
  const side = dy > 0 || (dy === 0 && dx > 0) ? 1 : -1;
  return {
    x: middle.x + (side * dy * ASIDE_PX) / length,
    y: middle.y - (side * dx * ASIDE_PX) / length,
  };
}

const badge = (icon: string) =>
  `<g class="rail-badge"><g class="pop"><circle r="17" /><use href="#${icon}" x="-11" y="-11" width="22" height="22" /></g></g>`;

/** `root` に印を並べる。 */
export function setupRailBreaks(root: SVGSVGElement) {
  let shown: RailBreaks = { gaps: [], turns: [] };
  let placed = "";
  const show = (breaks: RailBreaks) => {
    shown = breaks;
    placed = "";
    root.innerHTML =
      breaks.gaps
        .map(
          () =>
            `<g class="rail-gap"><line class="halo" /><line class="dash" /><circle r="5" /><circle r="5" />${badge("i-rail-gap")}</g>`,
        )
        .join("") +
      breaks.turns.map(() => `<g class="rail-turn">${badge("i-rail-turn")}</g>`).join("");
    // test:wasm が読む
    root.dataset.gaps = breaks.gaps
      .map(({ from, to }) => `${from.x},${from.y},${to.x},${to.y}`)
      .join(" ");
    root.dataset.turns = breaks.turns.map((t) => `${t.x},${t.y}`).join(" ");
  };
  return {
    show,
    clear(): void {
      if (shown.gaps.length + shown.turns.length > 0) {
        show({ gaps: [], turns: [] });
      }
    },
    /** カメラが動いたか、印が変わったときだけ、位置を合わせる。 */
    frame(cameraKey: string, toScreen: (at: Tile) => { x: number; y: number }): void {
      if (cameraKey === placed) {
        return;
      }
      placed = cameraKey;
      const center = (t: Tile) => toScreen({ x: t.x + 0.5, y: t.y + 0.5 });
      const move = (el: Element | null | undefined, p: { x: number; y: number }) =>
        el?.setAttribute("transform", `translate(${p.x} ${p.y})`);
      shown.gaps.forEach(({ from, to }, i) => {
        const el = root.children[i];
        const [a, b] = [center(from), center(to)];
        for (const line of el?.querySelectorAll("line") ?? []) {
          line.setAttribute("x1", String(a.x));
          line.setAttribute("y1", String(a.y));
          line.setAttribute("x2", String(b.x));
          line.setAttribute("y2", String(b.y));
        }
        const ends = el?.querySelectorAll(":scope > circle");
        move(ends?.[0], a);
        move(ends?.[1], b);
        move(el?.querySelector(".rail-badge"), badgeAt(a, b));
      });
      shown.turns.forEach((t, i) => {
        move(root.children[shown.gaps.length + i]?.querySelector(".rail-badge"), center(t));
      });
    },
  };
}
