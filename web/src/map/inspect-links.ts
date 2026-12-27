// 押したものから、通勤先や来る人の家へ引く線。地図の上に重ねた SVG に描く。
// 線の形はマスの単位で作り、地図を動かすあいだは変換だけを書き換える。太さと破線は画面のピクセルで保つ。

import { zoneIcon } from "../inspect-card.ts";
import type { InspectDetail, InspectLink, Rect } from "../inspect-detail.ts";
import {
  type FlowWay,
  hasScopes,
  type RoadDetail,
  type RoadFlow,
  type RoadPath,
  type RoadScope,
  SCOPE_NAMES,
} from "../inspect-road.ts";
import type { StationDetail, StationSide } from "../inspect-station.ts";
import { patchMarkup } from "../patch-dom.ts";
import type { Camera, Viewport } from "./camera.ts";

/** 区画の番号ごとの線の色。地図の区画の色を、道路の上でも見える濃さにしたもの。 */
const LINK_COLORS: Record<number, string> = {
  0: "#5f6368",
  255: "#5f6368",
  1: "#4d8a2f",
  2: "#3565c0",
  3: "#a27a16",
  4: "#1f8791",
  5: "#728f12",
};
/** 絵つきの丸を付ける線の数の上限。これより多ければ点にする。 */
export const MAX_ICON_ENDS = 12;
/**
 * 受け持つ家と、駅を使う人の建物に引く線の数の上限。大きな街の埋立地や学校は 100 棟以上を受け持ち、
 * すべてに線を引くと、地図を塗りつぶして、どこを受け持つのかも読めなくなる。
 */
export const MAX_LINES = 40;
/** 線のふくらみ。両端の距離に対する割合。 */
const BEND = 0.14;

type Point = { x: number; y: number };

/** 線の太さ（画面のピクセル）。人の行き来は人数で変え、施設の受け持ちは本数が多いので細くそろえる。 */
function linkWidth(l: InspectLink): number {
  if (l.role === "service" || l.role === "parking") {
    return 1.5;
  }
  if (l.role === "travel") {
    // 駅を使う人の線は、駅に集まって重なるので細めにする
    return l.count >= 10 ? 4 : l.count >= 3 ? 2.5 : 1.5;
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

/**
 * 線を引く相手を選ぶ。引かない相手も、先の点は残る。受け持つ家は、多ければどれも引かない。線はどれも同じ施設へ
 * 向かい、点だけで伝わる。駅を使う人は、太さが人数を伝えるので、人数の多い建物だけに引く。
 */
export function drawnLinks(links: readonly InspectLink[]): readonly InspectLink[] {
  if (links.length <= MAX_LINES) {
    return links;
  }
  const service = (l: InspectLink) => l.role === "service" || l.role === "parking";
  const many = links.filter(service).length > MAX_LINES;
  const busiest = new Set(
    links
      .filter((l) => l.role === "travel")
      .sort((a, b) => b.count - a.count)
      .slice(0, MAX_LINES),
  );
  return links.filter((l) => (service(l) ? !many : l.role !== "travel" || busiest.has(l)));
}

/** 線を束にまとめる。座標は `origin` からの距離で、人の向かう向き（家から行き先）に描く。 */
export function bundleLinks(
  links: readonly InspectLink[],
  self: Point,
  fromSelf: boolean,
  origin: Point,
): LinkBundle[] {
  const bundles = new Map<string, LinkBundle>();
  const local = (p: Point) => ({ x: p.x - origin.x, y: p.y - origin.y });
  for (const l of drawnLinks(links)) {
    const color = LINK_COLORS[l.zone] ?? "#5f6368";
    const width = linkWidth(l);
    const dotted = l.role === "errand";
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

/** 道筋の、押した道路を抜けてから通る道と、着くまでに通る道の色。 */
const ONWARD_COLOR = "#1a73e8";
const COMING_COLOR = "#80868b";
/** 鉄道で動く区間の色。 */
const RIDE_COLOR = "#1a73e8";

/** 道筋の帯の太さ（画面のピクセル）。 */
const bandWidth = (count: number) => (count >= 10 ? 9 : count >= 3 ? 6 : 3.5);

type Segment = { ax: number; ay: number; bx: number; by: number };
const straight = (l: Segment, o: Point) =>
  `M${fixed(l.ax - o.x)} ${fixed(l.ay - o.y)}L${fixed(l.bx - o.x)} ${fixed(l.by - o.y)}`;

export type PathBundle = { color: string; width: number; onward: boolean; d: string };

/** 道筋を、太さと、来る道か行く道かでまとめる。両方に使われる道は、行く道として描く。行く道が上に重なるよう後ろに置く。 */
export function bundlePaths(paths: readonly RoadPath[], origin: Point): PathBundle[] {
  const bundles = new Map<string, PathBundle>();
  for (const p of paths) {
    const onward = p.onward > 0;
    const width = bandWidth(onward ? p.onward : p.coming);
    const key = `${onward}|${width}`;
    const d = straight(p, origin);
    const bundle = bundles.get(key);
    if (bundle === undefined) {
      bundles.set(key, { color: onward ? ONWARD_COLOR : COMING_COLOR, width, onward, d });
    } else {
      bundle.d += d;
    }
  }
  return [...bundles.values()].sort(
    (a, b) => Number(a.onward) - Number(b.onward) || a.width - b.width,
  );
}

const path = (cls: string, width: number, color: string, d: string) =>
  `<path class="${cls}" d="${d}" stroke="${color}" stroke-width="${width}" />`;

/** 線の先に付ける、絵つきの丸。 */
type LinkEnd = Point & { icon: string; color: string; count: number };

/** 丸の右上に付ける数。桁が多いほど横に延ばす。 */
function countBadge(count: number): string {
  const text = count.toLocaleString("ja-JP");
  const w = Math.max(16, 6 * text.length + 7);
  return `<g transform="translate(${4 + w / 2} -11)"><rect class="count" x="${-w / 2}" y="-8" width="${w}" height="16" rx="8" /><text y="3.5">${text}</text></g>`;
}

/** 地図の 1 点に、画面で決まった大きさのまま置く、向きの山形。 */
type Chevron = Point & { angle: number };

/** 山形を並べる間隔（マス）。 */
const CHEVRON_SPACING = 5;

/** 一方通行の道路の線に、車の通る向きの山形を並べる。両方の向きに通る道路には置かない。 */
export function chevrons({ line, now }: Pick<RoadFlow, "line" | "now">): Chevron[] {
  if (now !== "along" && now !== "back") {
    return [];
  }
  const [dx, dy] = [line.bx - line.ax, line.by - line.ay];
  const angle = (Math.atan2(dy, dx) * 180) / Math.PI + (now === "back" ? 180 : 0);
  const count = Math.max(1, Math.round(Math.hypot(dx, dy) / CHEVRON_SPACING));
  return Array.from({ length: count }, (_, k) => {
    const t = (k + 0.5) / count;
    return { x: line.ax + dx * t, y: line.ay + dy * t, angle };
  });
}

/** 地図の 1 点に、画面で決まった大きさのまま置く絵。 */
type Pin = Point & { svg: string };

/** 札の文字 1 つの幅と、道路の線から札の真ん中までの距離（画面のピクセル）。 */
const TAG_LETTER = 12;
const TAG_AWAY = 26;

/** 向きを変える範囲の両端の止めと、`tag` があれば、範囲の名前の札。札は、線の上（縦の道路なら左）に離して置く。 */
function rangePins({ line }: Pick<RoadFlow, "line">, tag: string | null): Pin[] {
  const angle = Math.atan2(line.by - line.ay, line.bx - line.ax);
  const cap = `<g class="range-end" transform="rotate(${fixed((angle * 180) / Math.PI)})"><path class="halo" d="M0 -13V13" stroke-width="9" /><path d="M0 -13V13" /></g>`;
  const ends = [
    { x: line.ax, y: line.ay, svg: cap },
    { x: line.bx, y: line.by, svg: cap },
  ];
  if (tag === null) {
    return ends;
  }
  const w = tag.length * TAG_LETTER + 16;
  const [nx, ny] = [Math.sin(angle), -Math.cos(angle)];
  const side = ny < -0.01 || (Math.abs(ny) <= 0.01 && nx < 0) ? 1 : -1;
  const away = TAG_AWAY + Math.abs(nx) * (w / 2 - 11);
  const at = `translate(${fixed(nx * side * away)} ${fixed(ny * side * away)})`;
  const svg = `<g class="range-tag" transform="${at}"><rect x="${-w / 2}" y="-11" width="${w}" height="22" rx="11" /><text y="4.5">${tag}</text></g>`;
  return [...ends, { x: (line.ax + line.bx) / 2, y: (line.ay + line.by) / 2, svg }];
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
      this.#clear();
      return;
    }
    const { area, links } = detail;
    if (!this.#changed([area, links], area)) {
      return;
    }
    const self = { x: (area.minX + area.maxX) / 2, y: (area.minY + area.maxY) / 2 };
    const bundles = bundleLinks(links, self, fromSelf, this.#origin);
    const [w, h] = [area.maxX - area.minX, area.maxY - area.minY];
    const outline = ["halo", "outline"].map(
      (cls) => `<rect class="${cls}" x="0" y="0" width="${w}" height="${h}" rx="0.2" />`,
    );
    this.#draw(
      [
        ...outline,
        ...bundles.map((b) => path("halo", b.width + 3, "#fff", b.d)),
        ...bundles.map((b) => path(b.dotted ? "dotted" : "flow", b.width, b.color, b.d)),
      ],
      links,
    );
  }

  /**
   * 道路を通る人と車の道筋を、道路に沿った帯で描く。来る道は灰色、行く道は青で、太いほど多い。
   * 押した道路は、向きを変える範囲 `scope` の太い線で示し、両端に止めを、範囲を選べるなら名前の札を付ける。
   * 一方通行なら車の通る向きの山形を重ねる。`preview` は、欄のボタンで指している向きで、押す前にその山形を見せる。
   */
  showRoad(
    road: RoadDetail | null,
    scope: RoadScope = "segment",
    preview: FlowWay | null = null,
    highway = false,
  ): void {
    if (road === null) {
      this.#clear();
      return;
    }
    const { area, paths, ends } = road;
    const flow = road.flows[scope];
    const now = preview ?? flow.now;
    const tag = !highway && hasScopes(road) ? SCOPE_NAMES[scope] : null;
    if (!this.#changed([flow.line, now, tag, paths, ends], area)) {
      return;
    }
    const bands = bundlePaths(paths, this.#origin);
    const own = straight(flow.line, this.#origin);
    this.#draw(
      [
        ...bands.map((b) => path("halo", b.width + 3, "#fff", b.d)),
        ...bands.map((b) => path(b.onward ? "onward" : "coming", b.width, b.color, b.d)),
        path("halo picked", 17, "#fff", own),
        path("picked own", 13, ONWARD_COLOR, own),
      ],
      ends,
      [],
      [
        ...(highway ? [] : rangePins(flow, tag)),
        ...chevrons({ line: flow.line, now }).map((c) => ({
          x: c.x,
          y: c.y,
          svg: `<g class="way-head"><path d="M-3 -4L2 0L-3 4" transform="rotate(${c.angle})" /></g>`,
        })),
      ],
    );
  }

  /** 駅で乗った人か降りた人の、建物と駅を結ぶ線と、つながる駅とのあいだの太い線を、人の動く向きに描く。 */
  showStation(station: StationDetail | null, side: StationSide): void {
    if (station === null) {
      this.#clear();
      return;
    }
    const { area } = station;
    const { places, stops: all } = station[side];
    if (!this.#changed([area, side, places, all], area)) {
      return;
    }
    const o = this.#origin;
    const self = { x: (area.minX + area.maxX) / 2, y: (area.minY + area.maxY) / 2 };
    const stops = all
      .filter((s) => s.kind !== "gone")
      .map((s) => ({
        x: (s.min.x + s.max.x + 1) / 2,
        y: (s.min.y + s.max.y + 1) / 2,
        icon: s.kind === "bus" ? "bus" : "rail",
        color: RIDE_COLOR,
        count: s.count,
      }));
    const rides = stops.map((s) => {
      const [a, b] = side === "board" ? [self, s] : [s, self];
      return {
        width: bandWidth(s.count),
        d: straight({ ax: a.x, ay: a.y, bx: b.x, by: b.y }, o),
      };
    });
    const bundles = bundleLinks(places, self, side === "alight", o);
    const [w, h] = [area.maxX - area.minX, area.maxY - area.minY];
    const outline = ["halo", "outline"].map(
      (cls) => `<rect class="${cls}" x="0" y="0" width="${w}" height="${h}" rx="0.2" />`,
    );
    this.#draw(
      [
        ...rides.map((r) => path("halo", r.width + 3, "#fff", r.d)),
        ...rides.map((r) => path("flow", r.width, RIDE_COLOR, r.d)),
        ...bundles.map((b) => path("halo", b.width + 3, "#fff", b.d)),
        ...bundles.map((b) => path("flow", b.width, b.color, b.d)),
        ...outline,
      ],
      places,
      stops,
    );
  }

  #clear(): void {
    if (this.#shown !== "") {
      this.#shown = "";
      this.#svg.replaceChildren();
      this.#world = null;
      this.#ends = [];
    }
    this.#svg.dataset.links = "";
  }

  /** 前に描いたものと違えば、描く起点を `area` の角に移して true を返す。 */
  #changed(content: unknown, area: Rect): boolean {
    const key = JSON.stringify(content);
    if (key === this.#shown) {
      return false;
    }
    this.#shown = key;
    this.#placed = "";
    this.#origin = { x: area.minX, y: area.minY };
    return true;
  }

  /** 線と、その先の建物の印を描く。印は、数が多ければ点にする。`stops` の印は、いつも絵と数で出す。 */
  #draw(
    lines: readonly string[],
    links: readonly InspectLink[],
    stops: readonly LinkEnd[] = [],
    pins: readonly Pin[] = [],
  ): void {
    const withIcons = links.length <= MAX_ICON_ENDS;
    // 長さ 0 の線は、丸い端だけが残って点になる
    const dots = withIcons
      ? []
      : links.flatMap((l) => {
          const d = `M${fixed(l.x - this.#origin.x)} ${fixed(l.y - this.#origin.y)}h0`;
          return [path("halo", 11, "#fff", d), path("dot", 8, LINK_COLORS[l.zone] ?? "#5f6368", d)];
        });
    const marks: LinkEnd[] = [
      ...(withIcons
        ? links.map((l) => ({
            x: l.x,
            y: l.y,
            icon: zoneIcon(l.zone),
            color: LINK_COLORS[l.zone] ?? "#5f6368",
            count: l.count,
          }))
        : []),
      ...stops,
    ];
    const ends = marks.map(
      (m) =>
        `<g class="pin end"><circle r="13" fill="${m.color}" /><use href="#i-${m.icon}" x="-8" y="-8" width="16" height="16" />${m.count > 1 ? countBadge(m.count) : ""}</g>`,
    );
    const heads = pins.map((p) => `<g class="pin">${p.svg}</g>`);
    patchMarkup(
      this.#svg,
      `<g class="world">${lines.join("")}${dots.join("")}</g>${heads.join("")}${ends.join("")}`,
    );
    this.#world = this.#svg.querySelector(".world");
    const placed: Point[] = [...pins, ...marks];
    this.#ends = [...this.#svg.querySelectorAll<SVGGElement>(".pin")].flatMap((el, i) => {
      const at = placed[i];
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
