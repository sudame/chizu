// 鉄道のテストが始まりに使う街。駅の敷地は x 21〜30 と x 41〜50 で、駅の線路は y = 30 を通る。

import type { Command } from "./city.ts";

const first = { index: 0, generation: 0 };
const second = { index: 1, generation: 0 };

const STATIONS_AND_TRACK: Command[] = [
  { type: "PlaceBuilding", kind: "Station", at: [30, 31], rotation: 2 },
  { type: "PlaceBuilding", kind: "Station", at: [50, 31], rotation: 2 },
  { type: "BuildRail", from: [30, 30], to: [41, 30] },
];

/** 駅 2 つを線路でつないだ街。路線はない。 */
export const TWO_STATIONS: Command[] = [
  { type: "BuildRoad", from: [8, 32], to: [56, 32], kind: "Small" },
  ...STATIONS_AND_TRACK,
];

/** 駅 2 つのあいだの線路が、(34, 30) から (41, 30) まで途切れている街。 */
export const TWO_STATIONS_WITH_GAP: Command[] = [
  { type: "BuildRoad", from: [8, 32], to: [56, 32], kind: "Small" },
  ...STATIONS_AND_TRACK.slice(0, 2),
  { type: "BuildRail", from: [30, 30], to: [34, 30] },
];

const ONE_TRAIN: Command[] = [
  { type: "CreateLine", from: first, to: second },
  { type: "SetLineTrains", line: first, trains: 1 },
];

/** 駅 2 つのあいだを列車が 1 本走る街。家がないので、乗る人はいない。 */
export const TRAIN_RUNNING: Command[] = [...TWO_STATIONS, ...ONE_TRAIN];

/** 列車の路線があり、駅前の道路を x 32〜39 で切り、縦の道路が線路を横切れるようにした街。 */
export const TRAIN_WITH_ROOM_FOR_CROSSING: Command[] = [
  { type: "BuildRoad", from: [8, 32], to: [31, 32], kind: "Small" },
  { type: "BuildRoad", from: [40, 32], to: [56, 32], kind: "Small" },
  ...STATIONS_AND_TRACK,
  ...ONE_TRAIN,
];

const CROSSING_ROAD: Command = {
  type: "BuildRoad",
  from: [36, 26],
  to: [36, 36],
  kind: "Small",
};

/** 上の街に、マス (36, 30) の踏切を足したもの。 */
export const TRAIN_WITH_CROSSING: Command[] = [...TRAIN_WITH_ROOM_FOR_CROSSING, CROSSING_ROAD];

/** 列車が来ないので、踏切が開いたままの街。 */
export const CROSSING_WITHOUT_TRAIN: Command[] = [
  { type: "BuildRoad", from: [8, 32], to: [31, 32], kind: "Small" },
  { type: "BuildRoad", from: [40, 32], to: [56, 32], kind: "Small" },
  ...STATIONS_AND_TRACK,
  CROSSING_ROAD,
];

/** TRAIN_RUNNING の駅の裏（y = 28）にも道路を引き、線路をまたぐ通路が付くようにした街。 */
export const TRAIN_UNDER_PASSAGE: Command[] = [
  ...TRAIN_RUNNING,
  { type: "BuildRoad", from: [8, 28], to: [56, 28], kind: "Small" },
];

/**
 * 駅 2 つを高架でつなぎ、列車を走らせる街。線路は y = 30 で、x 30〜39 が上る坂、x 39〜52 が高架、x 52〜61 が下る坂である。
 * 高架の下を、x = 42 の小さい道路と x = 48 の大きい道路が通る。
 */
export const VIADUCT_OVER_ROADS: Command[] = [
  { type: "BuildRoad", from: [8, 32], to: [80, 32], kind: "Small" },
  { type: "BuildRoad", from: [42, 20], to: [42, 44], kind: "Small" },
  { type: "BuildRoad", from: [48, 20], to: [48, 44], kind: "Large" },
  { type: "PlaceBuilding", kind: "Station", at: [30, 31], rotation: 2 },
  { type: "PlaceBuilding", kind: "Station", at: [70, 31], rotation: 2 },
  { type: "BuildElevatedRail", from: [30, 30], to: [61, 30] },
  ...ONE_TRAIN,
];

/** 線路の上を高架が縦に横切る街。185〜191 tick に、列車が高架の下を通る。 */
export const VIADUCT_OVER_TRAIN: Command[] = [
  { type: "BuildRoad", from: [8, 32], to: [80, 32], kind: "Small" },
  { type: "PlaceBuilding", kind: "Station", at: [30, 31], rotation: 2 },
  { type: "PlaceBuilding", kind: "Station", at: [70, 31], rotation: 2 },
  { type: "BuildRail", from: [30, 30], to: [61, 30] },
  { type: "BuildElevatedRail", from: [44, 12], to: [44, 50] },
  ...ONE_TRAIN,
];
