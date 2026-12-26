// 押したものから、通勤先や来る人の家へ引く線。地図の上に重ねた SVG に描く。
// 線の形はマスの単位で作り、地図を動かすあいだは変換だけを書き換える。太さと破線は画面のピクセルで保つ。

import { zoneIcon } from "../inspect-card.ts";
import type { InspectDetail, InspectLink } from "../inspect-detail.ts";
import { patchMarkup } from "../patch-dom.ts";
import type { Camera, Viewport } from "./camera.ts";

/** 区画の番号ごとの線の色。地図の区画の色を、道路の上でも見える濃さにしたもの。 */
const LINK_COLORS: Record<number, string> = {
  1: "#4d8a2f",
  2: "#3565c0",
  3: "#a27a16",
  4: "#1f8791",
  5: "#728f12",
};
/** 絵つきの丸を付ける線の数の上限。これより多ければ点にする。 */
export const MAX_ICON_ENDS = 12;
/** 線のふくらみ。両端の距離に対する割合。 */
const BEND = 0.14;

type Point = { x: number; y: number };

/** 線の太さ（画面のピクセル）。人の行き来は人数で変え、施設の受け持ちは本数が多いので細くそろえる。 */
function linkWidth(l: InspectLink): number {
  if (l.role === "service" || l.role === "parking") {
    return 1.5;
  }
  return l.count >= 10 ? 6 : l.count >= 3 ? 4 : 2.5;
}

const fixed = (v: number) => Number(v.toFixed(2));

/** a から b への、右にふくらむ曲線。 */
export function linkPath(a: Point, b: Point): string {
  const mx = (a.x + b.x) / 2 - (b.y - a.y) * BEND;
  const my = (a.y + b.y) / 2 + (b.x - a.x) * BEND;
  return `M${fixed(a.x)} ${fixed(a.y)}Q${fixed(mx)} ${fixed(my)} ${fixed(b.x)} ${fixed(b.y)}`;
}

/** 線の束。色、太さ、破線の形の同じ線は 1 つの path にまとめる。 */
export type LinkBundle = { color: string; width: number; dotted: boolean; d: string };

/** 線を束にまとめる。座標は `origin` からの距離で、人の向かう向き（家から行き先）に描く。 */
export function bundleLinks(
  links: readonly InspectLink[],
  self: Point,
  fromSelf: boolean,
  origin: Point,
): LinkBundle[] {
  const bundles = new Map<string, LinkBundle>();
  const local = (p: Point) => ({ x: p.x - origin.x, y: p.y - origin.y });
  for (const l of links) {
    const color = LINK_COLORS[l.zone] ?? "#5f6368";
    const width = linkWidth(l);
    const dotted = l.role === "shopping";
    const key = `${color}|${width}|${dotted}`;
    const [a, b] = fromSelf ? [self, l] : [l, self];
    const d = linkPath(local(a), local(b));
    const bundle = bundles.get(key);
    if (bundle === undefined) {
      bundles.set(key, { color, width, dotted, d });
    } else {
      bundle.d += d;
    }
  }
  return [...bundles.values()];
}

/** 地図に重ねる SVG。`show` で中身を、`frame` で毎フレームの位置を合わせる。 */
export class InspectLinks {
  readonly #svg: SVGSVGElement;
  #shown = "";
  #origin: Point = { x: 0, y: 0 };
  #world: SVGGElement | null = null;
  #ends: { el: SVGGElement; at: Point }[] = [];
  #placed = "";

  constructor(svg: SVGSVGElement) {
    this.#svg = svg;
  }

  /** `fromSelf` は、押したものが家で、線がそこから出ていくか。 */
  show(detail: InspectDetail | null, fromSelf: boolean): void {
    if (detail === null) {
      if (this.#shown !== "") {
        this.#shown = "";
        this.#svg.replaceChildren();
        this.#world = null;
        this.#ends = [];
      }
      this.#svg.dataset.links = "";
      return;
    }
    const { area, links } = detail;
    const key = JSON.stringify([area, links]);
    if (key === this.#shown) {
      return;
    }
    this.#shown = key;
    this.#placed = "";
    this.#origin = { x: area.minX, y: area.minY };
    const self = { x: (area.minX + area.maxX) / 2, y: (area.minY + area.maxY) / 2 };
    const bundles = bundleLinks(links, self, fromSelf, this.#origin);
    const path = (cls: string, width: number, color: string, d: string) =>
      `<path class="${cls}" d="${d}" stroke="${color}" stroke-width="${width}" />`;
    const lines = [
      ...bundles.map((b) => path("halo", b.width + 3, "#fff", b.d)),
      ...bundles.map((b) => path(b.dotted ? "dotted" : "flow", b.width, b.color, b.d)),
    ];
    const withIcons = links.length <= MAX_ICON_ENDS;
    // 長さ 0 の線は、丸い端だけが残って点になる
    const dots = withIcons
      ? []
      : links.flatMap((l) => {
          const d = `M${fixed(l.x - this.#origin.x)} ${fixed(l.y - this.#origin.y)}h0`;
          return [path("halo", 11, "#fff", d), path("dot", 8, LINK_COLORS[l.zone] ?? "#5f6368", d)];
        });
    const [w, h] = [area.maxX - area.minX, area.maxY - area.minY];
    const outline = ["halo", "outline"].map(
      (cls) => `<rect class="${cls}" x="0" y="0" width="${w}" height="${h}" rx="0.2" />`,
    );
    const ends = withIcons
      ? links.map(
          (l) =>
            `<g class="end"><circle r="13" fill="${LINK_COLORS[l.zone] ?? "#5f6368"}" /><use href="#i-${zoneIcon(l.zone)}" x="-8" y="-8" width="16" height="16" />` +
            (l.count > 1
              ? `<g transform="translate(12 -11)"><circle class="count" r="8" /><text y="3.5">${l.count}</text></g>`
              : "") +
            "</g>",
        )
      : [];
    const markup = `<g class="world">${outline.join("")}${lines.join("")}${dots.join("")}</g>${ends.join("")}`;
    patchMarkup(this.#svg, markup);
    this.#world = this.#svg.querySelector(".world");
    this.#ends = [...this.#svg.querySelectorAll<SVGGElement>(".end")].flatMap((el, i) => {
      const at = links[i];
      return at === undefined ? [] : [{ el, at }];
    });
    // test:wasm が読む
    this.#svg.dataset.links = String(links.length);
  }

  frame(camera: Camera, viewport: Viewport): void {
    if (this.#world === null) {
      return;
    }
    const key = `${camera.x},${camera.y},${camera.zoom},${viewport.width},${viewport.height}`;
    if (key === this.#placed) {
      return;
    }
    this.#placed = key;
    const o = camera.worldToScreen(this.#origin.x, this.#origin.y, viewport);
    this.#world.setAttribute("transform", `translate(${o.x} ${o.y}) scale(${camera.zoom})`);
    for (const { el, at } of this.#ends) {
      const p = camera.worldToScreen(at.x, at.y, viewport);
      el.setAttribute("transform", `translate(${p.x} ${p.y})`);
    }
  }
}
