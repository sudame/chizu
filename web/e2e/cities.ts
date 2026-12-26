// 街の画面のテストが始まりに使う街。

import type { Command } from "./city.ts";

/** マス (12, 32) から (52, 32) への小の道路。画面の真ん中を横切る。 */
export const ROAD: Command = { type: "BuildRoad", from: [12, 32], to: [52, 32], kind: "Small" };

/** 上の道路に北から 1 本つなぎ、(30, 32) を T 字路にした街。 */
export const T_JUNCTION: Command[] = [
  ROAD,
  { type: "BuildRoad", from: [30, 20], to: [30, 32], kind: "Small" },
];

/** 道路の下側の商業の区画。 */
export const COMMERCIAL: Command = {
  type: "PaintZone",
  area: [
    [40, 33],
    [50, 36],
  ],
  zone: "Commercial",
};

/** 道路の両側に住宅と商業の区画を塗った街。施設がないので、数棟の住宅が建ったところで新築が止まる。 */
export const WITHOUT_UTILITIES: Command[] = [
  ROAD,
  {
    type: "PaintZone",
    area: [
      [14, 26],
      [30, 31],
    ],
    zone: "Residential",
  },
  COMMERCIAL,
];

/** 施設を置くために、道路を (60, 32) まで延ばしたもの。 */
export const ROAD_FOR_UTILITIES: Command = {
  type: "BuildRoad",
  from: [52, 32],
  to: [60, 32],
  kind: "Small",
};

/** 発電所（敷地の左上は (53, 33)）と浄水場をつなぎ、電気と水が届く街。 */
export const WITH_UTILITIES: Command[] = [
  ...WITHOUT_UTILITIES,
  ROAD_FOR_UTILITIES,
  { type: "PlaceBuilding", kind: "PowerPlant", at: [53, 33], rotation: 0 },
  { type: "PlaceBuilding", kind: "WaterPump", at: [57, 33], rotation: 0 },
];

/** 施設のない街で、住宅が建ち、新築が止まるまでの時間（1 時間）。 */
export const UNTIL_HOMES = 300;

/** 種 42 の高速道路の端 (-64, 25) から道路を引き、沿いに住宅と工業を塗った、人の越してくる街。 */
export const CONNECTED: Command[] = [
  { type: "BuildRoad", from: [-64, 25], to: [-24, 25], kind: "Medium" },
  {
    type: "PaintZone",
    area: [
      [-63, 26],
      [-24, 31],
    ],
    zone: "Residential",
  },
  {
    type: "PaintZone",
    area: [
      [-63, 19],
      [-24, 24],
    ],
    zone: "Industrial",
  },
  { type: "PlaceBuilding", kind: "PowerPlant", at: [-54, 24], rotation: 2 },
  { type: "PlaceBuilding", kind: "WaterPump", at: [-48, 24], rotation: 2 },
];
