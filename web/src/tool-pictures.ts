// 道具の 2 段目の札に描く絵（docs/map-style.md の「絵で伝える」）。名前を読まなくても、何ができるかが分かるようにする。
// 道路、建物、施設の色と記号は、地図に描くものと同じ定数から取る。

import { cssColor } from "./legend.ts";
import { GLYPH_PATHS, GLYPH_SCALE } from "./map/facility-symbols.ts";
import { BUS_STREET_CODE, lanesPerSide } from "./map/lanes.ts";
import { BUS_ID, lineColorCode } from "./map/lines.ts";
import { CAR_COLORS } from "./map/mover-colors.ts";
import { facilityStyle } from "./map/palette.ts";
import {
  BUS_LANE_COLOR,
  buildingColor,
  buildingEdgeColor,
  MARKING_COLORS,
  roadStyle,
  zoneGroundColor,
} from "./map/roads.ts";
import { earningsNote, landmarkEarnings, type ServiceInfo } from "./map/tools.ts";
import { SERVICE_NAMES, type ServiceName, serviceCode } from "./protocol/messages.ts";
import { lockedUntil } from "./unlocks.ts";

/** 絵の幅と高さ。 */
const W = 56;
const H = 40;

const GREEN = "#188038";
const RED = "#b3261e";
const BLUE = "#1a73e8";
const GRASS = "#eef3e8";
const POWER_COLOR = "#e8a400";

const rect = (x: number, y: number, w: number, h: number, fill: string, more = "") =>
  `<rect x="${x}" y="${y}" width="${w}" height="${h}" fill="${fill}" ${more}/>`;
const path = (d: string, attributes: string) => `<path d="${d}" ${attributes}/>`;
const disc = (x: number, y: number, r: number, fill: string) =>
  `<circle cx="${x}" cy="${y}" r="${r}" fill="${fill}"/>`;

/** 右下の丸い印。置くか、消すか、変えるかを示す。 */
function badge(kind: "add" | "remove" | "change"): string {
  const [x, y] = [W - 9, H - 9];
  const color = { add: GREEN, remove: RED, change: BLUE }[kind];
  const mark = {
    add: `M${x - 3.5} ${y}h7M${x} ${y - 3.5}v7`,
    remove: `M${x - 3.5} ${y}h7`,
    change: `M${x - 3} ${y + 1}L${x} ${y - 2.5}L${x + 3} ${y + 1}`,
  }[kind];
  return (
    disc(x, y, 8, "#fff") +
    disc(x, y, 6.5, color) +
    path(
      mark,
      'fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"',
    )
  );
}

const ROAD_KINDS: Readonly<Record<string, number>> = {
  Small: 1,
  Medium: 2,
  Large: 3,
  Bus: BUS_STREET_CODE,
};
/** 車線 1 本の太さ。 */
const LANE = 4.6;

/** 上から見た道路の、x0 から x1 まで。車線の数だけ車を並べて、流せる量の違いを見せる。 */
function road(kind: number, x0: number, x1: number, cars: boolean): string {
  const lanes = lanesPerSide(kind);
  const half = lanes * LANE;
  const mid = H / 2;
  const style = roadStyle(kind);
  const marking = MARKING_COLORS[kind];
  let out =
    rect(x0, mid - half - 1.5, x1 - x0, 2 * half + 3, cssColor(style.edge)) +
    rect(x0, mid - half, x1 - x0, 2 * half, cssColor(style.asphalt));
  const forBus = kind === BUS_STREET_CODE;
  if (forBus) {
    for (const y of [mid - half, mid + half - LANE]) {
      out += rect(x0, y, x1 - x0, LANE, cssColor(BUS_LANE_COLOR));
    }
  }
  const line = (y: number, color: string, dash: string) =>
    path(`M${x0} ${y}H${x1}`, `stroke="${color}" stroke-width="1" ${dash}`);
  out += line(mid, marking === undefined ? "#d9d3c7" : cssColor(marking.center), "");
  for (let i = 1; i < lanes; i++) {
    const color = marking === undefined ? "#d9d3c7" : cssColor(marking.divider);
    for (const y of [mid - i * LANE, mid + i * LANE]) {
      out += line(y, color, 'stroke-dasharray="4 3"');
    }
  }
  if (cars) {
    for (let i = 0; i < 2 * lanes; i++) {
      const y = mid - half + (i + 0.5) * LANE;
      const x = x0 + 6 + ((i * 17) % (x1 - x0 - 18));
      if (forBus && (i === 0 || i === 2 * lanes - 1)) {
        out += rect(i === 0 ? x0 + 8 : x1 - 26, y - 1.7, 18, 3.4, lineColorCode(BUS_ID), 'rx="1"');
        continue;
      }
      const color = cssColor(CAR_COLORS[(i * 3 + 1) % CAR_COLORS.length] ?? [0.4, 0.4, 0.4]);
      out += rect(x, y - 1.3, 7, 2.6, color, 'rx="1"');
    }
  }
  return out;
}

/** 正面から見た窓。cols 列、rows 段に並べる。 */
function windows(x: number, y: number, cols: number, rows: number, dx: number, dy: number): string {
  let out = "";
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < cols; c++) {
      out += rect(x + c * dx, y + r * dy, 2.6, 3, "#fff", 'opacity=".85"');
    }
  }
  return out;
}

/** 区画の色の地面に、そこに建つ建物を正面から見た形で立てる。 */
function zone(name: string): string {
  if (name === "Clear") {
    return (
      rect(
        9,
        5,
        38,
        30,
        "#f1f3f4",
        'rx="4" stroke="#9aa0a6" stroke-width="1.5" stroke-dasharray="4 3"',
      ) + badge("remove")
    );
  }
  const code = { Residential: 1, Commercial: 2, Industrial: 3, Office: 4, ResidentialLow: 5 }[name];
  if (code === undefined) {
    return "";
  }
  const wall = cssColor(buildingColor(code));
  const edge = cssColor(buildingEdgeColor(code));
  const stroke = `fill="${wall}" stroke="${edge}" stroke-width="1.2" stroke-linejoin="round"`;
  const base = H - 6;
  const ground = rect(1, 1, W - 2, H - 2, cssColor(zoneGroundColor(code)), 'rx="6"');
  const house = (x: number) =>
    path(`M${x + 2} ${base}V${base - 9}H${x + 16}V${base}Z`, stroke) +
    path(`M${x} ${base - 8.5}L${x + 9} ${base - 17}L${x + 18} ${base - 8.5}Z`, `fill="${edge}"`) +
    rect(x + 7, base - 6, 4, 6, "#fff", 'opacity=".85"');
  const box = (x: number, w: number, h: number) =>
    path(`M${x} ${base}V${base - h}h${w}V${base}Z`, stroke);
  const drawn: Readonly<Record<string, () => string>> = {
    ResidentialLow: () => house(7) + house(31),
    Residential: () =>
      box(10, 16, 28) +
      windows(12.6, base - 25, 3, 4, 4.4, 6) +
      box(30, 16, 22) +
      windows(32.6, base - 19, 3, 3, 4.4, 6),
    Commercial: () =>
      box(12, 32, 18) +
      rect(17, base - 9, 12, 9, "#fff", 'opacity=".85"') +
      rect(33, base - 9, 7, 5, "#fff", 'opacity=".85"') +
      [0, 1, 2, 3, 4, 5]
        .map((i) =>
          path(
            `M${10 + i * 6} ${base - 19}h6v5a3 3 0 01-6 0Z`,
            `fill="${i % 2 === 0 ? edge : "#fff"}" stroke="${edge}" stroke-width=".8"`,
          ),
        )
        .join(""),
    Industrial: () =>
      rect(11, base - 24, 5, 24, edge) +
      disc(17, base - 27, 2.5, "#fff") +
      disc(22, base - 29, 3.2, "#fff") +
      path(`M16 ${base}V${base - 10}l10 -6v6l10 -6v6l10 -6V${base}Z`, stroke) +
      windows(20, base - 6, 5, 1, 5, 0),
    Office: () =>
      box(20, 17, 30) +
      [0, 1, 2, 3, 4]
        .map((i) => rect(22.5, base - 27 + i * 5, 12, 2.6, "#fff", 'opacity=".85"'))
        .join(""),
  };
  return ground + (drawn[name]?.() ?? "");
}

/** 施設の札で、敷地の見取り図に使う幅。 */
const PLAN_WIDTH = 30;

/** 見取り図のマス 1 つぶんの長さ。いちばん大きい施設の敷地が収まるようにする。 */
function tileSize(services: Readonly<Record<ServiceName, ServiceInfo>>): number {
  const all = Object.values(services);
  return Math.min(
    PLAN_WIDTH / Math.max(...all.map((s) => s.width)),
    (H - 4) / Math.max(...all.map((s) => s.depth)),
  );
}

/** 地図と同じ丸い記号の右に、敷地を施設どうしの大きさの比のまま並べる。 */
function service(
  name: ServiceName,
  services: Readonly<Record<ServiceName, ServiceInfo>> | null,
): string {
  const style = facilityStyle(serviceCode(name));
  const cy = H / 2;
  const cx = services === null ? W / 2 : 11;
  const r = 10;
  let site = "";
  if (services !== null) {
    const size = tileSize(services);
    const [w, h] = [services[name].width * size, services[name].depth * size];
    const stroke = `rx="1.5" stroke="${style.circle}" stroke-width="1.2"`;
    site = rect(W - 1 - PLAN_WIDTH / 2 - w / 2, cy - h / 2, w, h, style.site, stroke);
  }
  return site + facilityMark(name, cx, cy, r);
}

/** 地図と同じ施設の丸い記号の、SVG の中身。 */
export function facilityMark(name: ServiceName, x: number, y: number, r: number): string {
  const style = facilityStyle(serviceCode(name));
  return (
    disc(x, y, r, style.circle) +
    path(
      GLYPH_PATHS[style.glyph],
      `fill="#fff" transform="translate(${x} ${y}) scale(${r * GLYPH_SCALE})"`,
    )
  );
}

function track(): string {
  const ties = [0, 1, 2, 3, 4, 5, 6].map((i) => rect(5 + i * 7, 11, 3, 18, "#b9a68c", 'rx="1"'));
  return `${ties.join("")}${rect(2, 14, W - 4, 2.4, "#5f6b7a")}${rect(2, 23.6, W - 4, 2.4, "#5f6b7a")}`;
}

/** 道路の上を越える高架の線路。両脇の白い縁で、下の道路が途切れる。 */
function viaduct(): string {
  const deck = [
    rect(-2, 9, W + 4, 22, "#7d8590"),
    rect(-2, 10.6, W + 4, 18.8, "#fff"),
    rect(-2, 12.6, W + 4, 14.8, "#eceae5"),
  ];
  const ties = [0, 1, 2, 3, 4, 5, 6].map((i) => rect(5 + i * 7, 13.5, 3, 13, "#b9a68c"));
  const rails = [16, 22].map((y) => rect(-2, y, W + 4, 2, "#5f6b7a"));
  return [
    rect(20, 0, 16, H, "#c8c2b6"),
    rect(21.5, 0, 13, H, "#fff"),
    path(`M28 1V${H}`, 'stroke="#d9d3c7" stroke-width="1.4" stroke-dasharray="4 3"'),
    ...deck,
    ...ties,
    ...rails,
  ].join("");
}

/** 路線の色の線で、駅を 3 つつなぐ。 */
function line(): string {
  const stop = (x: number, y: number) =>
    `<circle cx="${x}" cy="${y}" r="4.5" fill="#fff" stroke="#202124" stroke-width="2"/>`;
  return (
    path(
      "M8 30H20L36 12H48",
      `fill="none" stroke="${lineColorCode(0)}" stroke-width="5" stroke-linejoin="round" stroke-linecap="round"`,
    ) +
    stop(9, 30) +
    stop(28, 21) +
    stop(47, 12)
  );
}

/** 正面から見たバスと、停留所の標識。 */
function bus(): string {
  const color = lineColorCode(BUS_ID);
  return (
    rect(4, 4, 29, 28, color, 'rx="5"') +
    rect(7.5, 9, 22, 11, "#e8f0fe", 'rx="2"') +
    disc(10, 26, 2.4, "#fff") +
    disc(27, 26, 2.4, "#fff") +
    rect(7, 32, 6, 4, "#3c4043", 'rx="1.5"') +
    rect(24, 32, 6, 4, "#3c4043", 'rx="1.5"') +
    rect(43, 14, 2.4, 22, "#5f6b7a") +
    disc(44.2, 11, 7.5, "#fff") +
    disc(44.2, 11, 6, color) +
    disc(44.2, 11, 2.6, "#fff")
  );
}

function signal(on: boolean): string {
  return (
    rect(20, 3, 14, 32, "#3c4043", 'rx="6"') +
    disc(27, 10, 3.6, "#f28b82") +
    disc(27, 19, 3.6, "#fdd663") +
    disc(27, 28, 3.6, "#81c995") +
    badge(on ? "add" : "remove")
  );
}

function crosswalk(on: boolean): string {
  const bars = [0, 1, 2, 3, 4].map((i) => rect(7 + i * 9, 10, 5, 20, "#fff"));
  return rect(1, 5, W - 2, 30, "#8a8f98", 'rx="4"') + bars.join("") + badge(on ? "add" : "remove");
}

/** 停止線の手前だけ車線が増え、右へ曲がる矢印のある道路。 */
function turnLane(on: boolean): string {
  const white = 'fill="none" stroke="#fff" stroke-linecap="round" stroke-linejoin="round"';
  return (
    rect(1, 3, W - 2, 34, "#8a8f98", 'rx="4"') +
    path("M1 20H14L22 25H44", `${white} stroke-width="1.6"`) +
    path("M14 20L22 15H44", `${white} stroke-width="1.6" stroke-dasharray="4 3"`) +
    path("M22 25H44V15H22L14 20Z", 'fill="#7baaf7" opacity="0.75"') +
    path("M24 19H36V31M31.5 27L36 32L40.5 27", `${white} stroke-width="3"`) +
    rect(45, 4, 2.6, 21, "#fff") +
    badge(on ? "add" : "remove")
  );
}

/** 街の外から電気を買う政策。差し込みと稲妻に、お金の印を添える。 */
function buyPower(): string {
  const use = (id: string, x: number, y: number, size: number, more: string) =>
    `<use href="#${id}" x="${x}" y="${y}" width="${size}" height="${size}" ${more}/>`;
  const stroke = (color: string, width: number) =>
    `fill="none" stroke="${color}" stroke-width="${width}" stroke-linecap="round" stroke-linejoin="round"`;
  return (
    use("i-plug", 3, 6, 28, stroke("#3c4043", 1.6)) +
    use("i-bolt", 24, 2, 18, `fill="${POWER_COLOR}"`) +
    disc(W - 12, H - 12, 11, "#fff") +
    use("i-coin", W - 22, H - 22, 20, stroke("#9a6700", 1.8))
  );
}

/** 道具の名前（data-tool）に合う絵の、SVG の中身。絵のない道具は空にする。 */
export function toolPicture(
  tool: string,
  services: Readonly<Record<ServiceName, ServiceInfo>> | null,
): string {
  const dash = tool.indexOf("-");
  const [group, name] = dash < 0 ? [tool, ""] : [tool.slice(0, dash), tool.slice(dash + 1)];
  const grass = rect(0, 0, W, H, GRASS);
  const kind = ROAD_KINDS[name];
  if (group === "road" && kind !== undefined) {
    return grass + road(kind, 0, W, true);
  }
  if (group === "upgrade" && kind !== undefined) {
    // 左が今の道路で、右が変えたあとの道路である
    return (
      grass +
      road(kind === 1 ? 2 : 1, 0, W * 0.4, false) +
      road(kind, W * 0.4, W, false) +
      badge("change")
    );
  }
  if (group === "zone") {
    return zone(name);
  }
  const known = SERVICE_NAMES.find((s) => s === name);
  if (group === "service" && known !== undefined) {
    return service(known, services);
  }
  const others: Readonly<Record<string, () => string>> = {
    rail: track,
    "rail-high": viaduct,
    line,
    bus,
    "signal-on": () => signal(true),
    "signal-off": () => signal(false),
    "crosswalk-on": () => crosswalk(true),
    "crosswalk-off": () => crosswalk(false),
    "turn-lane-on": () => turnLane(true),
    "turn-lane-off": () => turnLane(false),
    "policy-BuyPower": buyPower,
  };
  return others[tool]?.() ?? "";
}

function pictureSvg(): SVGSVGElement {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("class", "tool-picture");
  svg.setAttribute("viewBox", `0 0 ${W} ${H}`);
  svg.setAttribute("aria-hidden", "true");
  return svg;
}

/** 道具の絵。2 段目の札のほかの所で、その道具を指すのに使う。 */
export function toolPictureOf(tool: string): SVGSVGElement {
  const svg = pictureSvg();
  svg.innerHTML = toolPicture(tool, null);
  return svg;
}

/** 道具の帯に書いてある、道具の名前。 */
export function toolName(tool: string): string {
  const button = document.querySelector(`#toolstack button[data-tool="${tool}"]`);
  const text = [...(button?.childNodes ?? [])].find((node) => node instanceof Text);
  return button?.getAttribute("aria-label") ?? text?.textContent ?? "";
}

/** 2 段目の札に絵を入れる。施設の札には、敷地の大きさの比と費用も出す。 */
export function drawToolPictures(
  buttons: Iterable<HTMLButtonElement>,
  services: Readonly<Record<ServiceName, ServiceInfo>> | null,
): void {
  for (const button of buttons) {
    const tool = button.dataset.tool ?? "";
    const picture = toolPicture(tool, services);
    if (picture === "") {
      continue;
    }
    let svg = button.querySelector("svg.tool-picture");
    if (svg === null) {
      svg = pictureSvg();
      button.prepend(svg);
    }
    svg.innerHTML = picture;
    const known = SERVICE_NAMES.find((s) => tool === `service-${s}`);
    if (services === null || known === undefined) {
      continue;
    }
    const effect = landmarkEarnings(known);
    if (effect !== null && button.querySelector(".tool-effect") === null) {
      // 街じゅうの稼ぎを増やす名所は、建物の絵だけでは効き目が分からないので、何が何倍になるかを添える
      const mark = document.createElement("span");
      mark.className = "tool-effect";
      mark.role = "img";
      mark.ariaLabel = earningsNote(effect);
      mark.innerHTML = `<svg class="icon" aria-hidden="true"><use href="#${effect.icon}" /></svg>×${effect.times}`;
      button.append(mark);
    }
    setPrice(button, services[known].cost);
  }
}

/** 札に費用を出す。所持金が足りないときの印（`markUnaffordable`）もこの費用で決める。 */
function setPrice(button: HTMLButtonElement, cost: number): void {
  let price = button.querySelector<HTMLElement>(".tool-price");
  if (price === null) {
    price = document.createElement("span");
    price.className = "tool-price";
    button.append(price);
  }
  button.dataset.cost = String(cost);
  price.textContent = cost.toLocaleString("ja-JP");
}

/** 右折レーンの札に費用を出す。 */
export function priceTurnLane(buttons: Iterable<HTMLButtonElement>, cost: number): void {
  for (const button of buttons) {
    if (button.dataset.tool === "turn-lane-on") {
      setPrice(button, cost);
    }
  }
}

/** まだ建てられない名所の札に、費用の代わりに要る人口を出す。milestone は街の人口のマイルストーンの段階である。 */
export function markLocked(buttons: Iterable<HTMLButtonElement>, milestone: number): void {
  for (const button of buttons) {
    const known = SERVICE_NAMES.find((s) => button.dataset.tool === `service-${s}`);
    const price = button.querySelector<HTMLElement>(".tool-price");
    if (known === undefined || price === null) {
      continue;
    }
    const population = lockedUntil(known, milestone);
    const locked = population !== null;
    if (button.hasAttribute("data-locked") === locked) {
      continue;
    }
    button.toggleAttribute("data-locked", locked);
    if (locked) {
      const text = population.toLocaleString("ja-JP");
      price.innerHTML = `<svg class="icon" aria-hidden="true"><use href="#i-people" /></svg>${text}`;
      button.title = `人口が ${text} 人になると建てられる`;
    } else {
      price.textContent = Number(button.dataset.cost).toLocaleString("ja-JP");
      button.title = button.hasAttribute("data-poor") ? "所持金が足りない" : "";
    }
  }
}

/**
 * 使える所が街にない道具の札を薄くする。`idle` は、道具の名前から、使える所がないかを引く。
 * 先に置く施設がある道具には、その絵を小さく添える。`needs` は、道具の名前から、先に持つ道具の名前を引く。
 */
export function markIdle(
  buttons: Iterable<HTMLButtonElement>,
  idle: Readonly<Record<string, boolean>>,
  needs: Readonly<Record<string, string>>,
): void {
  for (const button of buttons) {
    const name = button.dataset.tool ?? "";
    const now = idle[name];
    if (now === undefined || button.hasAttribute("data-idle") === now) {
      continue;
    }
    button.toggleAttribute("data-idle", now);
    button.querySelector(".tool-needs")?.remove();
    const need = needs[name];
    if (now && need !== undefined) {
      const badge = document.createElement("span");
      badge.className = "tool-needs";
      badge.append(toolPictureOf(need));
      button.append(badge);
      button.title = `先に${toolName(need)}を置く`;
    } else {
      button.title = now ? "使える所がない" : "";
    }
  }
}

/** 所持金で買えない札に印を付ける。まだ建てられない札の説明は変えない。 */
export function markUnaffordable(buttons: Iterable<HTMLButtonElement>, money: number): void {
  for (const button of buttons) {
    const { cost } = button.dataset;
    if (cost !== undefined) {
      const poor = Number(cost) > money;
      if (button.hasAttribute("data-poor") !== poor) {
        button.toggleAttribute("data-poor", poor);
        if (!button.hasAttribute("data-locked")) {
          button.title = poor ? "所持金が足りない" : "";
        }
      }
    }
  }
}
