// 道具の操作をコマンドに直す部分。DOM に触らないので、Vitest で確かめられる。

import {
  CHUNK_SIDE,
  type CommandMessage,
  type RoadKindName,
  SEGMENT_STRIDE,
  type ServiceName,
  type ZoneName,
} from "../protocol/messages.ts";
import type { Camera, Point, Viewport } from "./camera.ts";
import type { CrosswalkArm, Tile } from "./roads.ts";

export type { Tile };

/** 1 回で引ける道路の長さの上限（マス）。chizu-core の MAX_ROAD_TILES と同じ。 */
export const MAX_ROAD_TILES = 1024;

export type Tool =
  | { kind: "none" }
  | { kind: "road"; road: RoadKindName }
  /** 線路を、始点と終点のマスを押して直線に引く。high なら高架で引く。 */
  | { kind: "rail"; high: boolean }
  /** 駅を 1 つずつ押して、路線を作る・延ばす。 */
  | { kind: "line" }
  /** 道路を順に押して、バスの路線を作る・延ばす。 */
  | { kind: "bus" }
  /** なぞった直線が通る既存の道路を、区間ごと road の種類に変える。 */
  | { kind: "upgrade"; road: RoadKindName }
  | { kind: "bulldoze" }
  | { kind: "zone"; zone: ZoneName }
  | { kind: "service"; service: ServiceName }
  | { kind: "signal"; on: boolean }
  /** 交差点の腕の横断歩道を戻すか（on が true）、外す。 */
  | { kind: "crosswalk"; on: boolean }
  /** 交差点の腕の右折レーンを足すか（on が true）、なくす。 */
  | { kind: "turn-lane"; on: boolean }
  | { kind: "buy" };

/** 画面の点（CSS ピクセル）の下にあるマス。 */
export function screenToTile(camera: Camera, sx: number, sy: number, viewport: Viewport): Tile {
  const w = camera.screenToWorld(sx, sy, viewport);
  return { x: Math.floor(w.x), y: Math.floor(w.y) };
}

// 22.5 度の正接。これより寝ていれば縦横に、立っていれば斜めに寄せる
const TAN_22_5 = Math.SQRT2 - 1;

/** 始点から見たカーソルのマスを、縦横と 45 度の 8 方向のうち近いものに寄せた終点。長さは上限で切る。 */
export function snapToEightDirections(from: Tile, cursor: Tile): Tile {
  const dx = cursor.x - from.x;
  const dy = cursor.y - from.y;
  const ax = Math.abs(dx);
  const ay = Math.abs(dy);
  let sx = Math.sign(dx);
  let sy = Math.sign(dy);
  let len: number;
  if (ay <= ax * TAN_22_5) {
    sy = 0;
    len = ax;
  } else if (ax <= ay * TAN_22_5) {
    sx = 0;
    len = ay;
  } else {
    len = Math.round((ax + ay) / 2);
  }
  len = Math.min(len, MAX_ROAD_TILES);
  return { x: from.x + sx * len, y: from.y + sy * len };
}

/** chizu-wasm の road_cost_table の中身。 */
export type RoadCostTable = {
  perTile: Record<RoadKindName, number>;
  tileMm: number;
  diagonalTileMm: number;
};

export function parseRoadCostTable(table: ArrayLike<number>): RoadCostTable {
  const at = (i: number) => {
    const v = table[i];
    if (v === undefined) {
      throw new Error("道路の費用の表が短い");
    }
    return v;
  };
  return {
    perTile: { Small: at(0), Medium: at(1), Large: at(2), Bus: at(3) },
    tileMm: at(4),
    diagonalTileMm: at(5),
  };
}

/** 8 方向に寄せた道路の建設費。中核の road_cost と同じく、長さ（mm）に比例させて端数を切り上げる。 */
export function roadCost(table: RoadCostTable, kind: RoadKindName, from: Tile, to: Tile): number {
  const steps = Math.max(Math.abs(to.x - from.x), Math.abs(to.y - from.y));
  const diagonal = to.x !== from.x && to.y !== from.y;
  const length = steps * (diagonal ? table.diagonalTileMm : table.tileMm);
  return Math.ceil((table.perTile[kind] * length) / table.tileMm);
}

export function buildRoadCommand(kind: RoadKindName, from: Tile, to: Tile): CommandMessage {
  return { kind: "BuildRoad", road: kind, fromX: from.x, fromY: from.y, toX: to.x, toY: to.y };
}

/** 道具を選んだばかりで、見積もりも始点もないときに出す使い方。路線と横断歩道は、選んだときから別の案内を出す。 */
export function toolHint(tool: Tool, touch = false): string {
  switch (tool.kind) {
    case "none":
      return "";
    case "road":
      return touch ? "指でなぞって引く" : "始点、終点の順に押して引く";
    case "rail":
      return touch ? "指でなぞって引く。縦横と 45 度" : "始点、終点の順に押して引く。縦横と 45 度";
    case "upgrade":
      return "道路を押すと、その区間の種類が変わる。なぞると続けて変わる";
    case "line":
      return "つなぐ駅を順に押す";
    case "bus":
      return "道路を押してバスを停め、つまんで動かす";
    case "zone":
      return tool.zone === "Clear" ? "消したい区画を引きずって囲む" : "道路沿いを引きずって塗る";
    case "bulldoze":
      return "壊すものを押すか、引きずって囲む";
    case "service":
      return "道路の近くを押すと、道路沿いに置く";
    case "buy":
      return "値札の付いた土地を押すと買える";
    case "signal":
    case "crosswalk":
    case "turn-lane":
      return "交差点を押す";
  }
}

export function buildRailCommand(high: boolean, from: Tile, to: Tile): CommandMessage {
  const kind = high ? "BuildElevatedRail" : "BuildRail";
  return { kind, fromX: from.x, fromY: from.y, toX: to.x, toY: to.y };
}

/** 駅まで歩く範囲（マス）。chizu-core の設計（docs/design.md の 3.10）の `STATION_WALK_RADIUS` と同じ。 */
export const STATION_WALK_RADIUS = 64;

export function upgradeRoadCommand(kind: RoadKindName, from: Tile, to: Tile): CommandMessage {
  return { kind: "UpgradeRoad", road: kind, fromX: from.x, fromY: from.y, toX: to.x, toY: to.y };
}

// chizu-wasm の segment_kind_code の番号の道路の種類。4 の高速道路は種類を変えない
const ROAD_KIND_BY_CODE: Record<number, RoadKindName | undefined> = {
  1: "Small",
  2: "Medium",
  3: "Large",
  5: "Bus",
};

/** 道路の種類を変える見積もり。segments は変わる区間の両端で、cost はその費用の合計。 */
export type UpgradePlan = {
  segments: { from: Tile; to: Tile }[];
  cost: number;
  /** 直線と同じ 1 歩を通る、高速道路でない道路の区間の数。変わらない区間も数える。 */
  roads: number;
};

/** 直線上の位置。直線の始点から 1 歩ごとに 1 増える。 */
function along(from: Tile, step: [number, number], t: Tile): number {
  return step[0] !== 0 ? (t.x - from.x) * step[0] : (t.y - from.y) * step[1];
}

/**
 * 直線 from → to と同じ 1 歩を通る道路の区間を、区間ごと kind に変える見積もり。
 * 中核の plan_road_kind と同じく、高速道路は変えず、上げるときだけ建設費の差額を払う。
 * segments は chizu-wasm の road_segmentsの並びである。
 */
export function upgradePlan(
  segments: ArrayLike<number>,
  table: RoadCostTable,
  kind: RoadKindName,
  from: Tile,
  to: Tile,
): UpgradePlan {
  const plan: UpgradePlan = { segments: [], cost: 0, roads: 0 };
  const len = Math.max(Math.abs(to.x - from.x), Math.abs(to.y - from.y));
  if (len === 0) {
    return plan;
  }
  const step: [number, number] = [Math.sign(to.x - from.x), Math.sign(to.y - from.y)];
  for (let i = 0; i + SEGMENT_STRIDE <= segments.length; i += SEGMENT_STRIDE) {
    const a = { x: segments[i] ?? 0, y: segments[i + 1] ?? 0 };
    const b = { x: segments[i + 2] ?? 0, y: segments[i + 3] ?? 0 };
    const old = ROAD_KIND_BY_CODE[segments[i + 4] ?? 0];
    if (old === undefined) {
      continue;
    }
    // 区間が直線と同じ向きの線の上にあり、1 歩以上重なるか
    const sx = Math.sign(b.x - a.x);
    const sy = Math.sign(b.y - a.y);
    const parallel = (sx === step[0] && sy === step[1]) || (sx === -step[0] && sy === -step[1]);
    const onLine = (a.x - from.x) * step[1] - (a.y - from.y) * step[0] === 0;
    if (!parallel || !onLine) {
      continue;
    }
    const ta = along(from, step, a);
    const tb = along(from, step, b);
    if (Math.min(Math.max(ta, tb), len) - Math.max(Math.min(ta, tb), 0) < 1) {
      continue;
    }
    plan.roads += 1;
    if (old !== kind) {
      plan.segments.push({ from: a, to: b });
      plan.cost += Math.max(0, roadCost(table, kind, a, b) - roadCost(table, old, a, b));
    }
  }
  return plan;
}

/** 2 つの角のマスを両端に含む長方形を消す。角の順番は問わない。 */
export function bulldozeCommand(a: Tile, b: Tile): CommandMessage {
  return {
    kind: "Bulldoze",
    minX: Math.min(a.x, b.x),
    minY: Math.min(a.y, b.y),
    maxX: Math.max(a.x, b.x),
    maxY: Math.max(a.y, b.y),
  };
}

/** 1 回で塗れる区画の長方形の 1 辺の上限（マス）。chizu-core の MAX_ZONE_SIDE と同じ。 */
export const MAX_ZONE_SIDE = 256;

/** 始点から見たカーソルのマスを、長方形の 1 辺が max マスを超えないところで止める。 */
export function clampArea(from: Tile, cursor: Tile, max: number): Tile {
  const clamp = (start: number, v: number) =>
    Math.min(Math.max(v, start - max + 1), start + max - 1);
  return { x: clamp(from.x, cursor.x), y: clamp(from.y, cursor.y) };
}

/** 2 つの角のマスを両端に含む長方形に区画を塗る。Clear なら区画を消す。 */
export function paintZoneCommand(zone: ZoneName, a: Tile, b: Tile): CommandMessage {
  return {
    kind: "PaintZone",
    zone,
    minX: Math.min(a.x, b.x),
    minY: Math.min(a.y, b.y),
    maxX: Math.max(a.x, b.x),
    maxY: Math.max(a.y, b.y),
  };
}

/**
 * chizu-wasm の service_table の中身。spaces は共同の駐車場の台数で、ほかの施設は 0。
 * people と reach は公共サービスの施設の、受け持てる人数と届く範囲（道のりのマス）で、ほかの施設は 0。
 */
export type ServiceInfo = {
  cost: number;
  width: number;
  depth: number;
  spaces: number;
  people: number;
  reach: number;
};

const SERVICE_STRIDE = 6;

export function parseServiceTable(table: ArrayLike<number>): Record<ServiceName, ServiceInfo> {
  const at = (i: number) => {
    const v = table[i];
    if (v === undefined) {
      throw new Error("施設の表が短い");
    }
    return v;
  };
  const info = (i: number): ServiceInfo => ({
    cost: at(i * SERVICE_STRIDE),
    width: at(i * SERVICE_STRIDE + 1),
    depth: at(i * SERVICE_STRIDE + 2),
    spaces: at(i * SERVICE_STRIDE + 3),
    people: at(i * SERVICE_STRIDE + 4),
    reach: at(i * SERVICE_STRIDE + 5),
  });
  return {
    PowerPlant: info(0),
    WaterPump: info(1),
    ParkingLot: info(2),
    ParkingGarage: info(3),
    Station: info(4),
    SmallPark: info(5),
    LargePark: info(6),
    Clinic: info(7),
    Hospital: info(8),
    Landfill: info(9),
    Incinerator: info(10),
    SmallSchool: info(11),
    LargeSchool: info(12),
    FireHouse: info(13),
    FireStation: info(14),
    PoliceBox: info(15),
    PoliceStation: info(16),
    BotanicalGarden: info(17),
    ObservationTower: info(18),
    University: info(19),
    ExhibitionHall: info(20),
  };
}

/** 公共サービスの施設を置く前に出す、受け持てる人数と届く範囲。範囲は道のりなので、円では描かない。 */
export function publicReachNote({ people, reach }: Pick<ServiceInfo, "people" | "reach">): string {
  return `${people.toLocaleString("ja-JP")} 人を受け持つ・道のり ${reach} マスまで届く`;
}

/**
 * 施設の rotation ごとの、間口のマスから道路へ向かう 1 歩。chizu-core の growth::DIRS と同じ順である。
 */
export const ROTATION_STEPS: readonly (readonly [number, number])[] = [
  [0, -1],
  [1, 0],
  [0, 1],
  [-1, 0],
];

const stepOf = (rotation: number) => ROTATION_STEPS[((rotation % 4) + 4) % 4] ?? [0, -1];

/**
 * 間口のマス at から置く施設が占める長方形。間口は道路に沿って width マス、奥へ depth マス伸びる。
 * chizu-core の lot_tiles と同じ向きに並べる。
 */
export function serviceFootprint(
  at: Tile,
  rotation: number,
  width: number,
  depth: number,
): { min: Tile; max: Tile } {
  const [dx, dy] = stepOf(rotation);
  const along = [-dy, dx];
  const back = [-dx, -dy];
  const far = {
    x: at.x + (along[0] ?? 0) * (width - 1) + (back[0] ?? 0) * (depth - 1),
    y: at.y + (along[1] ?? 0) * (width - 1) + (back[1] ?? 0) * (depth - 1),
  };
  return {
    min: { x: Math.min(at.x, far.x), y: Math.min(at.y, far.y) },
    max: { x: Math.max(at.x, far.x), y: Math.max(at.y, far.y) },
  };
}

/** 共同の駐車場の届く範囲（マス）。chizu-core の SHARED_LOT_RADIUS と同じ。 */
export const SHARED_LOT_RADIUS = 32;

/**
 * 共同の駐車場を置く前に出す、届く範囲の説明。carless は範囲の中の車を持てない世帯の数で、
 * 中核の答えがまだ届いていなければ null にする。
 */
export function parkingRangeNote(carless: number | null, spaces: number): string {
  const range = `範囲 ${SHARED_LOT_RADIUS} マス`;
  const lot = `${spaces.toLocaleString("ja-JP")} 台`;
  return carless === null
    ? `${range}・${lot}`
    : `${range}の中で車を持てない世帯 ${carless.toLocaleString("ja-JP")}・${lot}`;
}

/** 公園と植物園の緑が届く範囲（マス）。敷地の真ん中から測る。chizu-core の ServiceKind::park と同じ。 */
export const PARK_RADIUS = { SmallPark: 16, LargePark: 32, BotanicalGarden: 80 } as const;

/** 公園を置く前に出す、届く範囲と効き目の説明。 */
export function parkRangeNote(service: keyof typeof PARK_RADIUS): string {
  return `範囲 ${PARK_RADIUS[service]} マスの住宅の幸福度（環境）を上げる`;
}

/** 街じゅうの税収を増やす名所の効き目。 */
export type EarningsInfo = {
  /** 街にあるあいだの倍率。chizu-core の ServiceKind::landmark と同じ。 */
  times: number;
  /** 増えるもの。 */
  label: string;
  /** 増えるわけ。 */
  why: string;
  /** 区画の絵。index.html の symbol の id。 */
  icon: string;
};

const EARNINGS: Partial<Record<ServiceName, EarningsInfo>> = {
  ObservationTower: { times: 2, label: "店の売り上げ", why: "見物の客", icon: "i-shop" },
  University: { times: 3, label: "オフィスの稼ぎ", why: "研究と人材", icon: "i-office" },
  ExhibitionHall: { times: 2, label: "工場の稼ぎ", why: "買い付けの客", icon: "i-factory" },
};

/** 施設が街じゅうの税収を増やす名所なら、その効き目。そうでなければ null。 */
export const landmarkEarnings = (service: ServiceName): EarningsInfo | null =>
  EARNINGS[service] ?? null;

/** 街じゅうの税収を増やす名所の、効き目の説明。 */
export const earningsNote = ({ times, label, why }: EarningsInfo): string =>
  `${why}で、街じゅうの${label}が ${times} 倍になる`;

/** 中核に問い合わせた、向き 0〜3 ごとの置けるか。置けるなら null、置けないなら理由の文。 */
export type ServiceProbe = (string | null)[];

export type ServiceChoice = { rotation: number; placeable: boolean; reason: string | null };

/**
 * 置く向きを決める。手で決めた向きがあればそれを使い、なければ置ける最初の向きを選ぶ。
 * どの向きにも置けなければ向き 0 を、置けないものとして返す。
 */
export function chooseRotation(probe: ServiceProbe, manual: number | null): ServiceChoice {
  const at = (r: number) => (probe[r] === undefined ? "まだ調べていない" : probe[r]);
  const pick = (rotation: number): ServiceChoice => {
    const reason = at(rotation) ?? null;
    return { rotation, placeable: reason === null, reason };
  };
  if (manual !== null) {
    return pick(manual);
  }
  const ok = [0, 1, 2, 3].find((r) => at(r) === null);
  return pick(ok ?? 0);
}

export function placeServiceCommand(
  service: ServiceName,
  at: Tile,
  rotation: number,
): CommandMessage {
  return { kind: "PlaceBuilding", service, atX: at.x, atY: at.y, rotation };
}

/** マスの交差点に信号を置くか（on が true）、外す。 */
export function signalCommand(at: Tile, on: boolean): CommandMessage {
  return { kind: "SetSignal", x: at.x, y: at.y, on };
}

/** 腕の横断歩道を戻すか（on が true）、外す。 */
export function crosswalkCommand(arm: CrosswalkArm, on: boolean): CommandMessage {
  return { kind: "SetCrosswalk", x: arm.x, y: arm.y, dx: arm.dx, dy: arm.dy, on };
}

/** 横断歩道の縞の真ん中から、押したとみなす距離（マス）。 */
export const CROSSWALK_PICK_RADIUS = 0.6;

/**
 * 点 `at` に近い、道具で変えられる腕。外す道具（on が false）なら横断歩道のある腕、戻す道具なら外した腕から、
 * 縞の真ん中が `CROSSWALK_PICK_RADIUS` より近いもののうち、いちばん近いものを選ぶ。
 */
export function pickCrosswalk(arms: CrosswalkArm[], at: Point, on: boolean): CrosswalkArm | null {
  let best: CrosswalkArm | null = null;
  let bestDistance = CROSSWALK_PICK_RADIUS;
  for (const arm of arms) {
    if (arm.removed !== on) {
      continue;
    }
    const d = Math.hypot(arm.cx - at.x, arm.cy - at.y);
    if (d < bestDistance) {
      best = arm;
      bestDistance = d;
    }
  }
  return best;
}

/** マスを含むチャンクを買う。 */
export function buyChunkCommand(at: Tile): CommandMessage {
  return {
    kind: "BuyChunk",
    cx: Math.floor(at.x / CHUNK_SIDE),
    cy: Math.floor(at.y / CHUNK_SIDE),
  };
}
