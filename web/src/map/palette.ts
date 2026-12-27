// 地図の色の表（docs/map-style.md の「色の表」）のうち、地面、水、選択と仮の表示の色。
// 値は sRGB の 16 進で書き、WebGL に渡すときは 255 で割った [0, 1] の値にする。

/** [r, g, b, a]。どれも 0〜1。 */
export type Color = readonly [number, number, number, number];

/** [r, g, b]。どれも 0〜1。 */
export type Rgb = readonly [number, number, number];

/** `#rrggbb` を [0, 1] の色にする。`alpha` は不透明度で、既定は 1。 */
export function hex(code: string, alpha = 1): Color {
  const m = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(code);
  if (m === null) {
    throw new Error(`色の書き方が違う：${code}`);
  }
  const ch = (i: number) => Number.parseInt(m[i] ?? "0", 16) / 255;
  return [ch(1), ch(2), ch(3), alpha];
}

/** `#rrggbb` を [0, 1] の RGB にする。 */
export function hexRgb(code: string): Rgb {
  const [r, g, b] = hex(code);
  return [r, g, b];
}

// 地面と水
export const GROUND_COLOR = hexRgb("#f4f2ec");
export const UNOWNED_COLOR = hexRgb("#e6e3db");
/** 買っていない土地の斜線。 */
export const UNOWNED_HATCH_COLOR = hexRgb("#d9d5ca");
export const WATER_COLOR = hexRgb("#a8cde5");
/** 水と陸の境目の線。 */
export const SHORE_COLOR = hexRgb("#8fbcd9");
/** 買っていない水。買った水を、買っていない土地と同じ 0.94 倍ほど暗くする。 */
export const UNOWNED_WATER_COLOR = hexRgb("#9ec1d7");
/** 買っていない水の斜線と岸の線。岸の線を 0.94 倍ほど暗くした色である。 */
export const UNOWNED_SHORE_COLOR = hexRgb("#86b1cc");
/** チャンクがまだない所（画面の外）。 */
export const OUTSIDE_COLOR = UNOWNED_COLOR;

// 選択と仮の表示
const BLUE = "#1a73e8";
const RED = "#d93025";
/** 置ける仮の表示の目印（始点のマスなど）。 */
export const PREVIEW_OK_COLOR = hex(BLUE, 0.55);
/** 置ける仮の表示の縁。 */
export const PREVIEW_OK_EDGE_COLOR = hex(BLUE);
/** 置けない仮の表示の塗り。 */
export const PREVIEW_BAD_COLOR = hex(RED, 0.35);
/** 置けない仮の表示の縁（破線）。 */
export const PREVIEW_BAD_EDGE_COLOR = hex(RED);
/** 道路を引くときの仮の表示の塗りの濃さ（選んだ種類の塗りに掛ける）。 */
export const PREVIEW_ROAD_FILL_ALPHA = 0.7;
/** 種類を変える道具でなぞった直線。変わる区間より薄くする。 */
export const PREVIEW_LINE_COLOR = hex(BLUE, 0.18);
/** 区画を引きずった範囲のうち、塗れない所の塗り。 */
export const UNPAINTABLE_COLOR = hex("#5f6368", 0.14);
/** 取り壊す範囲の塗り。 */
export const BULLDOZE_FILL_COLOR = hex(RED, 0.25);
/** 取り壊す範囲の縁。 */
export const BULLDOZE_EDGE_COLOR = hex(RED, 1);
/** 取り壊すと実際に消える道路の区間、施設、建物の塗り。範囲の塗りより濃くする。 */
export const BULLDOZE_REACH_FILL_COLOR = hex(RED, 0.45);
/** 区画を塗れるマスと、買える土地の塗り。 */
export const HINT_FILL_COLOR = hex(BLUE, 0.1);
/** 「見る」で押しているものを塗る色。 */
export const PRESS_FILL_COLOR = hex(BLUE, 0.35);
/** 買える土地の縁。 */
export const HINT_EDGE_COLOR = hex(BLUE, 1);
/** 区画を消す仮の表示。 */
export const CLEAR_ZONE_COLOR = hex("#9aa0a6", 0.5);
/** 区画を塗れるマスに重ねる青の割合。renderer.ts のシェーダーが使う。 */
export const ZONABLE_MIX = 0.1;
export const ZONABLE_COLOR = hexRgb(BLUE);

/** 施設の絵。丸の中に白く描く。 */
export type FacilityGlyph =
  | "bolt"
  | "drop"
  | "parking"
  | "train"
  | "tree"
  | "heart"
  | "bin"
  | "school"
  | "flame"
  | "badge"
  | "flower"
  | "tower"
  | "columns"
  | "hall";

/**
 * 施設の見た目（docs/map-style.md の「施設の記号」）。色は sRGB の 16 進である。
 * `circle` は丸の色、`site` と `siteEdge` は敷地の面と縁、`name` は名前の色である。
 */
export type FacilityStyle = {
  circle: string;
  glyph: FacilityGlyph;
  site: string;
  siteEdge: string;
  name: string;
};

/** 施設の見た目。キーは ServiceKind の値である。 */
export const FACILITY_STYLES: Readonly<Record<number, FacilityStyle>> = {
  1: { circle: "#e8710a", glyph: "bolt", site: "#f8e3cf", siteEdge: "#e8b98e", name: "#a8500a" },
  2: { circle: "#12a4af", glyph: "drop", site: "#d3ecef", siteEdge: "#95c9d0", name: "#0b6f78" },
  // 共同の駐車場（平面と駐車場ビル）は、決まりの「交通」の系統の灰青にする
  3: { circle: "#5f6b7a", glyph: "parking", site: "#e4e7eb", siteEdge: "#b9c0c9", name: "#5f6368" },
  // 駐車場ビルの敷地は、屋上の外周の壁に見えるよう、平面より暗くする（屋上の面は lots.ts の GARAGE_DECK_COLOR）
  4: { circle: "#5f6b7a", glyph: "parking", site: "#c5ccd5", siteEdge: "#8f98a5", name: "#5f6368" },
  // 駅。丸は交通の系統の灰青、敷地はホームの面（寄りの段の描き方は rail.ts）
  5: { circle: "#5f6b7a", glyph: "train", site: "#e4e7eb", siteEdge: "#b9c0c9", name: "#5f6368" },
  // 公園。敷地は芝の緑で、園路や木は parks.ts が描き足す
  6: { circle: "#188038", glyph: "tree", site: "#c8e6c0", siteEdge: "#a9d3a0", name: "#137333" },
  7: { circle: "#188038", glyph: "tree", site: "#c8e6c0", siteEdge: "#a9d3a0", name: "#137333" },
  // 診療所と病院。丸は「安全」の系統の赤
  8: { circle: "#d93025", glyph: "heart", site: "#fbe3e0", siteEdge: "#eeb4ae", name: "#b3261e" },
  9: { circle: "#d93025", glyph: "heart", site: "#fbe3e0", siteEdge: "#eeb4ae", name: "#b3261e" },
  // 埋立地と清掃工場。埋立地の敷地は、土の色にする
  10: { circle: "#795548", glyph: "bin", site: "#d9c8b4", siteEdge: "#b79f86", name: "#5d4037" },
  11: { circle: "#795548", glyph: "bin", site: "#e6dfd8", siteEdge: "#bfb1a4", name: "#5d4037" },
  // 小さな学校と大きな学校
  12: { circle: "#8e24aa", glyph: "school", site: "#f0e1f4", siteEdge: "#cfa9da", name: "#6a1b7f" },
  13: { circle: "#8e24aa", glyph: "school", site: "#f0e1f4", siteEdge: "#cfa9da", name: "#6a1b7f" },
  // 消防分署と消防署。丸は病院と同じ「安全」の系統の赤で、絵で分ける
  14: { circle: "#d93025", glyph: "flame", site: "#fbe3e0", siteEdge: "#eeb4ae", name: "#b3261e" },
  15: { circle: "#d93025", glyph: "flame", site: "#fbe3e0", siteEdge: "#eeb4ae", name: "#b3261e" },
  // 交番と警察署
  16: { circle: "#1a73e8", glyph: "badge", site: "#dfe9fb", siteEdge: "#a9c4f2", name: "#174ea6" },
  17: { circle: "#1a73e8", glyph: "badge", site: "#dfe9fb", siteEdge: "#a9c4f2", name: "#174ea6" },
  // 名所の植物園、展望タワー、大学、見本市会場。植物園の敷地は公園と同じ芝の緑にする
  18: { circle: "#c2185b", glyph: "flower", site: "#c8e6c0", siteEdge: "#a9d3a0", name: "#ad1457" },
  19: { circle: "#c2185b", glyph: "tower", site: "#ece7df", siteEdge: "#cbbfae", name: "#ad1457" },
  20: {
    circle: "#c2185b",
    glyph: "columns",
    site: "#d3e8c8",
    siteEdge: "#b0cfa2",
    name: "#ad1457",
  },
  21: { circle: "#c2185b", glyph: "hall", site: "#ece7df", siteEdge: "#cbbfae", name: "#ad1457" },
};

/** 知らない種類の施設の見た目。決まりの「交通」の系統の灰青にする。 */
const UNKNOWN_FACILITY_STYLE: FacilityStyle = {
  circle: "#5f6b7a",
  glyph: "bolt",
  site: "#e4e7eb",
  siteEdge: "#b9c0c9",
  name: "#5f6368",
};

export const facilityStyle = (kind: number): FacilityStyle =>
  FACILITY_STYLES[kind] ?? UNKNOWN_FACILITY_STYLE;
