// 公共サービスの表。並びは chizu-core の PublicService::ALL と同じで、維持費、届き方の質、レイヤーがこの順に並ぶ。

export type PublicServiceId = "health" | "garbage" | "education" | "fire" | "police";

export type PublicServiceInfo = {
  id: PublicServiceId;
  label: string;
  /** 維持費の行の名前。 */
  upkeepLabel: string;
  /** データレイヤーの番号。chizu-wasm の layers::LAYERS の番号である。 */
  layer: number;
  /** 求められ始める人口。chizu-core の PublicService::wanted_from と同じ。 */
  wantedFrom: number;
  /** レイヤーのボタンの見本の色。施設の丸と同じ色である。 */
  swatch: string;
};

export const PUBLIC_SERVICES: readonly PublicServiceInfo[] = [
  {
    id: "health",
    label: "医療",
    upkeepLabel: "医療の維持費",
    layer: 9,
    wantedFrom: 1_500,
    swatch: "#d93025",
  },
  {
    id: "garbage",
    label: "ゴミ処理",
    upkeepLabel: "ゴミ処理の維持費",
    layer: 10,
    wantedFrom: 6_000,
    swatch: "#795548",
  },
  {
    id: "education",
    label: "教育",
    upkeepLabel: "教育の維持費",
    layer: 11,
    wantedFrom: 4_000,
    swatch: "#8e24aa",
  },
  {
    id: "fire",
    label: "消防",
    upkeepLabel: "消防の維持費",
    layer: 12,
    wantedFrom: 8_000,
    swatch: "#d93025",
  },
  {
    id: "police",
    label: "警察",
    upkeepLabel: "警察の維持費",
    layer: 13,
    wantedFrom: 12_000,
    swatch: "#1a73e8",
  },
];

/** レイヤーと収支の行に出す絵（index.html の symbol の id）。 */
export const PUBLIC_ICONS: Readonly<Record<PublicServiceId, string>> = {
  health: "i-health",
  garbage: "i-garbage",
  education: "i-school",
  fire: "i-fire",
  police: "i-police",
};
