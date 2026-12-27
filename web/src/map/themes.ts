// 主題図（docs/map-style.md の「主題図」）。地図アプリのレイヤーにならい、なし、交通、歩く人、電気、水道、需要などの
// 1 つだけを選ぶ。初めは交通を選び、選んだものはブラウザの localStorage に覚えさせる。
// 主題図は画面の側だけの設定で、記録にも保存データにも入れない。

import { demandBar } from "../city-panel.ts";
import type { LayerCode, ServiceName } from "../protocol/messages.ts";
import { PUBLIC_ICONS, PUBLIC_SERVICES, type PublicServiceId } from "../public-services.ts";
import { HIGHWAY_CODE } from "./lanes.ts";
import {
  CARLESS_LEVELS,
  GREEN_LAYER,
  GREEN_LEVELS,
  LAND_LAYER,
  LAND_LEVELS,
  NOISE_LAYER,
  NOISE_LEVELS,
  PARKING_LAYER,
  PARKING_LOT_LEVELS,
  POLLUTION_LAYER,
  POLLUTION_LEVELS,
  PUBLIC_LEVELS,
  THEME_COLORS,
  TRAFFIC_LAYER,
  TRAFFIC_LEVELS,
  WALKER_LAYER,
  WALKER_LEVELS,
} from "./layers.ts";
import { type Color, facilityStyle, hex } from "./palette.ts";
import { buildingEdgeColor, roadStyle } from "./roads.ts";
import { stageWeights } from "./stages.ts";
import type { Tool } from "./tools.ts";
import { TRAFFIC_UNCOUNTED_COLOR } from "./traffic.ts";
import { CROWD_LEVELS } from "./transit.ts";

export type ThemeId =
  | "none"
  | "traffic"
  | "walkers"
  | "power"
  | "water"
  | PublicServiceId
  | "parking"
  | "transit"
  | "noise"
  | "pollution"
  | "park"
  | "land"
  | "demand";

export type Theme = {
  id: ThemeId;
  label: string;
  /** Worker に値を頼むデータレイヤーの番号。需要は街の数字の需要で塗るので頼まない。 */
  layer: LayerCode | null;
  /** パネルの札と、地図の右下のボタンに出す絵（index.html の symbol の id）。 */
  icon: string;
  /** 絵を載せる丸の色。白い絵が読める濃さにする。null なら色を付けない。 */
  swatch: Color | null;
};

/** 公共交通の主題図のボタンの見本の色。駅の丸と同じ交通の系統の灰青である。 */
const TRANSIT_SWATCH = "#5f6b7a";

/** 段階の並びの i 番めの色。 */
function levelColor(levels: readonly { color: Color }[], i: number): Color | null {
  return levels[i]?.color ?? null;
}

type Level = { label: string; color: Color };

/** 物差しの両端に見える言葉。段の名前が長いときに決める。 */
type Ends = readonly [first: string, last: string];

/** 騒音、汚染、緑、歩く人の溜まり場の段階の凡例。 */
const levelLegend = (levels: readonly Level[], ends?: Ends): ThemeLegendItem[] =>
  onScale(
    levels.map((l) => ({ label: l.label, kind: "fill", color: overWash(l.color) })),
    ends,
  );

/** 段の並びを、1 本の物差しにつなげて見せる。言葉は両端だけに添える。 */
const onScale = (items: ThemeLegendItem[], ends?: Ends): ThemeLegendItem[] =>
  items.map((item, i): ThemeLegendItem => {
    const scale = i === 0 ? "first" : i === items.length - 1 ? "last" : "middle";
    const short = scale === "first" ? ends?.[0] : scale === "last" ? ends?.[1] : undefined;
    return { ...item, scale, ...(short === undefined ? {} : { short }) };
  });

/** パネルに並べる順。 */
export const THEMES: readonly Theme[] = [
  { id: "none", label: "なし", layer: null, icon: "i-land", swatch: null },
  {
    id: "traffic",
    label: "交通",
    layer: TRAFFIC_LAYER,
    icon: "i-car",
    swatch: levelColor(TRAFFIC_LEVELS, 2),
  },
  {
    id: "walkers",
    label: "歩く人",
    layer: WALKER_LAYER,
    icon: "i-walk",
    swatch: levelColor(WALKER_LEVELS, 1),
  },
  { id: "power", label: "電気", layer: 1, icon: "i-bolt", swatch: hex(facilityStyle(1).circle) },
  { id: "water", label: "水道", layer: 2, icon: "i-drop", swatch: hex(facilityStyle(2).circle) },
  ...PUBLIC_SERVICES.map(
    (s): Theme => ({
      id: s.id,
      label: s.label,
      layer: s.layer,
      icon: PUBLIC_ICONS[s.id],
      swatch: hex(s.swatch),
    }),
  ),
  {
    id: "parking",
    label: "駐車場",
    layer: PARKING_LAYER,
    icon: "i-parking",
    swatch: hex(facilityStyle(3).circle),
  },
  { id: "transit", label: "公共交通", layer: null, icon: "i-rail", swatch: hex(TRANSIT_SWATCH) },
  {
    id: "noise",
    label: "騒音",
    layer: NOISE_LAYER,
    icon: "i-sound",
    swatch: levelColor(NOISE_LEVELS, 2),
  },
  {
    id: "pollution",
    label: "汚染",
    layer: POLLUTION_LAYER,
    icon: "i-smoke",
    swatch: levelColor(POLLUTION_LEVELS, 2),
  },
  {
    id: "park",
    label: "公園",
    layer: GREEN_LAYER,
    icon: "i-leaf",
    swatch: levelColor(GREEN_LEVELS, 2),
  },
  {
    id: "land",
    label: "地価",
    layer: LAND_LAYER,
    icon: "i-coin",
    swatch: levelColor(LAND_LEVELS, 2),
  },
  { id: "demand", label: "需要", layer: null, icon: "i-zone", swatch: hex("#5b7f3a") },
];

/** 需要の主題図で、建物のない区画を塗る色の濃さの下限。需要が 0 以下でも、区画の種類は見分けられるようにする。 */
export const DEMAND_MIN_SHARE = 0.15;

/** 需要の主題図で、需要の高さに応じて白から寄せる区画の色。区画の種類ごとの建物の縁の色である。 */
export function demandColor(zone: number): Color {
  return buildingEdgeColor(zone);
}

/** 需要の高さ（0〜1）での、白から区画の色へ寄せる割合。 */
export function demandShare(level: number): number {
  const l = Math.min(Math.max(level, 0), 1);
  return DEMAND_MIN_SHARE + (1 - DEMAND_MIN_SHARE) * l;
}

/** 施設ごとの、置く場所を決めるのに見る主題図。どこに置いても効き目が同じものは null にする。 */
const SERVICE_THEMES: Readonly<Record<ServiceName, ThemeId | null>> = {
  PowerPlant: "power",
  WaterPump: "water",
  ParkingLot: "parking",
  ParkingGarage: "parking",
  Station: "transit",
  SmallPark: "park",
  LargePark: "park",
  Clinic: "health",
  Hospital: "health",
  Landfill: "garbage",
  Incinerator: "garbage",
  SmallSchool: "education",
  LargeSchool: "education",
  FireHouse: "fire",
  FireStation: "fire",
  PoliceBox: "police",
  PoliceStation: "police",
  BotanicalGarden: "park",
  ObservationTower: null,
  University: null,
  ExhibitionHall: null,
};

/** 道具を持っているあいだだけ出す主題図。施設なら、足りない家が地図に浮かぶものにする。なければ null。 */
export const toolTheme = (tool: Tool): ThemeId | null =>
  tool.kind === "service"
    ? SERVICE_THEMES[tool.service]
    : // 停留所のあいだと歩く範囲を見ながら引く
      tool.kind === "bus"
      ? "transit"
      : null;

/** 初めて開いたときと、覚えた値を読めないときの主題図。 */
export const DEFAULT_THEME: ThemeId = "traffic";
/** 選んだ主題図を覚える localStorage の鍵。 */
export const THEME_STORAGE_KEY = "chizu.theme";

const isThemeId = (v: unknown): v is ThemeId => THEMES.some((t) => t.id === v);

export function themeOf(id: ThemeId): Theme {
  return THEMES.find((t) => t.id === id) ?? (THEMES[0] as Theme);
}

/** ページの localStorage。使えない（ブロックされている、置き場がない）ときは null。 */
export function themeStorage(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

/** 覚えた主題図を読む。読めない、知らない値のときは交通にする。 */
export function loadTheme(storage: Pick<Storage, "getItem"> | null): ThemeId {
  try {
    const value = storage?.getItem(THEME_STORAGE_KEY);
    return isThemeId(value) ? value : DEFAULT_THEME;
  } catch {
    return DEFAULT_THEME;
  }
}

/** 選んだ主題図を覚える。書けないときは覚えずに続ける。 */
export function saveTheme(storage: Pick<Storage, "setItem"> | null, id: ThemeId): void {
  try {
    storage?.setItem(THEME_STORAGE_KEY, id);
  } catch {
    // 書けなくても、今の画面の主題図は変える
  }
}

/** 透かして塗る色を、白い紙の上に塗ったときの色にする。凡例の見本に使う。 */
function overWash([r, g, b, a]: Color): string {
  return cssColor([r, g, b].map((v) => v * a + (1 - a)));
}

function cssColor([r, g, b]: readonly number[]): string {
  const channel = (v: number | undefined) => Math.round((v ?? 0) * 255);
  return `rgb(${channel(r)} ${channel(g)} ${channel(b)})`;
}

/** 主題図の絵を載せた丸。 */
export function themeDot(theme: Theme): HTMLElement {
  const dot = document.createElement("span");
  dot.className = "layer-dot";
  dot.setAttribute("aria-hidden", "true");
  if (theme.swatch !== null) {
    dot.style.background = cssColor(theme.swatch);
    dot.style.color = "#fff";
  }
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("class", "icon");
  const use = document.createElementNS("http://www.w3.org/2000/svg", "use");
  use.setAttribute("href", `#${theme.icon}`);
  svg.append(use);
  dot.append(svg);
  return dot;
}

/**
 * 主題図を選ぶパネルの中身を作る。押すと onChange を呼ぶ。選んだものは、パネルの `data-active`（test:wasm が読む）と
 * ボタンの `aria-pressed` に出す。返す関数で、外から選んだものを変えられる。
 */
export function setupThemePanel(
  container: HTMLElement,
  initial: ThemeId,
  onChange: (id: ThemeId) => void,
): (id: ThemeId) => void {
  let selected = initial;
  const buttons = THEMES.map((theme) => {
    const b = document.createElement("button");
    b.type = "button";
    const text = document.createElement("span");
    text.textContent = theme.label;
    b.append(themeDot(theme), text);
    b.dataset.layer = theme.id;
    b.addEventListener("click", () => {
      select(theme.id);
      onChange(theme.id);
    });
    return b;
  });
  const select = (id: ThemeId) => {
    selected = id;
    buttons.forEach((b, i) => {
      b.setAttribute("aria-pressed", String(THEMES[i]?.id === selected));
    });
    container.dataset.active = selected;
  };
  container.replaceChildren(...buttons);
  select(initial);
  return select;
}

/**
 * 主題図の凡例の 1 項目。`line` は線の見本、`edged` は `accent` の色で縁取った線の見本、`dash` は破線の見本、`fill` は面の見本、`hatch` は斜線つきの面の見本、
 * `bar` は需要の棒（`value` は -1〜1）、`note` は見本のない断り書きである。
 */
export type ThemeLegendItem = {
  label: string;
  kind: "line" | "edged" | "dash" | "fill" | "hatch" | "bar" | "note";
  color: string;
  accent?: string;
  value?: number;
  /** 段の物差しの中の位置。ほかの項目とは 1 行ずつ分ける。 */
  scale?: "first" | "middle" | "last";
  /** 物差しの端に見せる短い言葉。なければ label を見せる。 */
  short?: string;
};

const ZONE_LABELS = ["住宅", "商業", "工業", "オフィス"];

/**
 * 主題図の凡例。交通は、引きの段では描かない「空いている」を外す。需要は、区画の種類ごとの需要の棒を出す。
 * `demand` は住宅・商業・工業・オフィスの需要（街の数字の値）である。
 * `coarse` は、移動を 1 人ずつ動かさない速さ（48 倍と最高速）で動いているかである。そのあいだは歩く人の待ちを 1 人ずつ計算しないので、溜まり場が出ないことを断る。
 */
export function themeLegend(
  id: ThemeId,
  zoom: number,
  demand: readonly number[] | null,
  coarse = false,
): ThemeLegendItem[] {
  switch (id) {
    case "none":
      return [];
    case "traffic": {
      const free = stageWeights(zoom).trafficFree >= 0.5;
      const levels = TRAFFIC_LEVELS.filter((_, i) => free || i > 0).map(
        (l): ThemeLegendItem => ({ label: l.label, kind: "line", color: cssColor(l.color) }),
      );
      return [
        ...onScale(levels),
        {
          label: "数えない（高速道路）",
          kind: "dash",
          color: cssColor(TRAFFIC_UNCOUNTED_COLOR),
          accent: cssColor(roadStyle(HIGHWAY_CODE).asphalt),
        },
      ];
    }
    case "power":
    case "water":
      return [
        { label: "届いている", kind: "fill", color: cssColor(THEME_COLORS.suppliedBuilding) },
        {
          label: "届いていない",
          kind: "hatch",
          color: cssColor(THEME_COLORS.unsuppliedBuilding),
          accent: cssColor(THEME_COLORS.unsuppliedHatch),
        },
        { label: "網が足りている", kind: "line", color: cssColor(THEME_COLORS.enoughRoad) },
        { label: "網が足りない", kind: "line", color: cssColor(THEME_COLORS.shortRoad) },
        {
          label: "施設につながっていない",
          kind: "dash",
          color: cssColor(THEME_COLORS.unconnectedRoad),
        },
      ];
    case "health":
    case "garbage":
    case "education":
    case "fire":
    case "police": {
      const from = PUBLIC_SERVICES.find((s) => s.id === id)?.wantedFrom ?? 0;
      return [
        ...levelLegend(PUBLIC_LEVELS),
        {
          label: "届いていない",
          kind: "hatch",
          color: cssColor(THEME_COLORS.unsuppliedBuilding),
          accent: cssColor(THEME_COLORS.unsuppliedHatch),
        },
        {
          label: `${from.toLocaleString("ja-JP")} 人までの街には要らない`,
          kind: "note",
          color: "transparent",
        },
      ];
    }
    case "parking":
      return [
        ...onScale(
          CARLESS_LEVELS.map(
            (l): ThemeLegendItem => ({
              label: `車を持てない世帯：${l.label}`,
              kind: "fill",
              color: cssColor(l.color),
            }),
          ),
          ["車を持てない 少ない", "とても多い"],
        ),
        ...onScale(
          PARKING_LOT_LEVELS.map(
            (l): ThemeLegendItem => ({
              label: `共同の駐車場：${l.label}`,
              kind: "fill",
              color: cssColor(l.color),
            }),
          ),
          ["駐車場 空き", "満車"],
        ),
      ];
    case "transit":
      return [
        {
          label: "歩いて乗れる範囲",
          kind: "fill",
          color: cssColor(hex("#1a73e8", 0.35)),
        },
        {
          label: "紫の点：歩いて乗り換えられる",
          kind: "fill",
          color: cssColor(hex("#703ab5")),
        },
        ...onScale(
          CROWD_LEVELS.map(
            (l): ThemeLegendItem => ({
              label: `車内：${l.label}`,
              kind: "edged",
              color: cssColor(hex("#0079c2")),
              accent: cssColor(l.color),
            }),
          ),
          ["車内 座れる", "乗りきれない"],
        ),
        {
          label: "丸：大きいほど乗り降りが多い",
          kind: "fill",
          color: cssColor(hex("#5f6b7a")),
        },
        { label: "乗りきれない人がいる所", kind: "fill", color: cssColor(hex("#ea4335")) },
      ];
    case "walkers":
      return [
        ...levelLegend(WALKER_LEVELS, ["待つ人 5 人〜", "100 人〜"]),
        ...(coarse
          ? [{ label: "48 倍以上では数えない", kind: "note", color: "transparent" } as const]
          : []),
      ];
    case "noise":
      return levelLegend(NOISE_LEVELS);
    case "pollution":
      return levelLegend(POLLUTION_LEVELS);
    case "park":
      return levelLegend(GREEN_LEVELS);
    case "land":
      return levelLegend(LAND_LEVELS);
    case "demand":
      return ZONE_LABELS.map((label, i) => ({
        label,
        kind: "bar",
        color: cssColor(demandColor(i + 1)),
        value: demandBar(demand?.[i] ?? 0),
      }));
  }
}

/** 凡例を描き直す必要があるかを見分ける鍵。倍率は、交通の「空いている」を出すかだけで見る。 */
export function themeLegendKey(
  id: ThemeId,
  zoom: number,
  demand: readonly number[] | null,
): string {
  return JSON.stringify(themeLegend(id, zoom, demand));
}

/**
 * 凡例の中身を container に作る。項目がなければ隠す。地図に浮かべるほうは `compact` にして段を物差しにつなぎ、
 * パネルの中では、段の名前をすべて並べる。
 */
export function renderThemeLegend(
  container: HTMLElement,
  items: ThemeLegendItem[],
  compact: boolean,
): void {
  container.hidden = items.length === 0;
  container.toggleAttribute(
    "data-scale",
    compact && items.some((item) => item.scale !== undefined),
  );
  container.replaceChildren(
    ...items.flatMap((item, i) => {
      const li = document.createElement("li");
      li.dataset.kind = item.kind;
      if (compact && item.scale !== undefined) {
        li.dataset.scale = item.scale;
      }
      const sample = document.createElement("span");
      sample.className = `theme-sample theme-${item.kind}`;
      sample.setAttribute("aria-hidden", "true");
      sample.style.setProperty("--c", item.color);
      if (item.accent !== undefined) {
        sample.style.setProperty("--a", item.accent);
      }
      if (item.kind === "bar") {
        const v = item.value ?? 0;
        // 正の需要は真ん中から右へ、負の需要は左へ伸ばす
        sample.style.setProperty("--v", String(Math.abs(v)));
        sample.dataset.sign = v < 0 ? "neg" : "pos";
      }
      const text = document.createElement("span");
      text.className = "theme-label";
      text.textContent = compact ? (item.short ?? item.label) : item.label;
      li.append(sample, text);
      // 2 本目の物差しは、次の行から始める
      if (compact && item.scale === "first" && items[i - 1]?.scale !== undefined) {
        const line = document.createElement("li");
        line.setAttribute("aria-hidden", "true");
        return [line, li];
      }
      return [li];
    }),
  );
}
