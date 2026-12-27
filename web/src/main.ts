import { setupBgm } from "./bgm/panel.ts";
import {
  type CityStats,
  demandBar,
  mainRunsLow,
  parseCityStats,
  renderCityStats,
  setupDemandFactors,
  utilityNotices,
} from "./city-panel.ts";
import { setupCoach } from "./coach.ts";
import {
  type Chip,
  type CursorTag,
  costChip,
  crossingChips,
  EMPTY_TAG,
  lossChips,
  setupCursorTag,
  visiblePart,
} from "./cursor-tag.ts";
import { DEV_TOOLS } from "./dev-tools.ts";
import { DEV_WALK_TOOL, setupDevWalks } from "./dev-walks.ts";
import { closeEscapePanels, closeWithEscape, escapeStep, handlesEscape } from "./escape.ts";
import { setupFeedback } from "./feedback.ts";
import {
  balanceNote,
  barShare,
  canBuyPower,
  compactMoney,
  debtNotices,
  deficitNote,
  type Finance,
  type FinancePanel,
  formatSigned,
  parseFinance,
  setupFinance,
} from "./finance.ts";
import { setupFireMarks } from "./fire-marks.ts";
import { type Fires, fireNotices, parseFires } from "./fires.ts";
import { highwayEnd, setupFirstSteps, startView } from "./first-steps.ts";
import { setupGhostBar } from "./ghost-bar.ts";
import { forgetGoals, renderGoals, setupGoals } from "./goals.ts";
import {
  carlessByFee,
  growthNotices,
  type Isolated,
  type LotShortageSince,
  parseCarless,
  parseGrowthBlocks,
  parseIsolated,
  parseParkingShortage,
  parseStalls,
  persistedLotShortage,
  trackLotShortage,
} from "./growth-notice.ts";
import { setupHudPanel, trackHeight } from "./hud-panel.ts";
import { burningCard, inspectCard, setupInspectCard, upgradeMarkup } from "./inspect-card.ts";
import { type InspectDetail, parseInspectDetail } from "./inspect-detail.ts";
import {
  type FlowWay,
  flowCommand,
  parseRoadDetail,
  type RoadDetail,
  type RoadFlow,
  type RoadScope,
  roadCard,
} from "./inspect-road.ts";
import { parseStationDetail, type StationSide, stationCard } from "./inspect-station.ts";
import { applyInspectReply, type InspectView, setupInspector } from "./inspector.ts";
import { isSaveKey, keyAction, PanKeys, shortcutText } from "./keys.ts";
import { setupLandMarks } from "./land-marks.ts";
import { renderLegend } from "./legend.ts";
import { LineMoney } from "./line-money.ts";
import { linesMark, renderLines, showOpenLine } from "./line-panel.ts";
import { setupLoading } from "./loading.ts";
import {
  type BulldozePreview,
  bulldozeSummary,
  parseBulldozePreview,
  removedRailTiles,
  removedRoadTiles,
} from "./map/bulldoze-preview.ts";
import {
  adoptBusLines,
  type BusDraft,
  type BusNetwork,
  type BusStats,
  busPreview,
  busStopMesh,
  type ChangeWalk,
  EMPTY_BUS_DRAFT,
  gripPreview,
  openLines,
  parseBusNetwork,
  parseBusStats,
  parseChanges,
  pressBusStop,
} from "./map/bus.ts";
import {
  type BusGrip,
  dropCommand,
  insertHandles,
  pickBusGrip,
  TAKEN_REASON,
  trashCommand,
} from "./map/bus-grip.ts";
import { type BusStreetUse, busStreetUses } from "./map/bus-street.ts";
import {
  Camera,
  type ChunkRange,
  chunksByDistance,
  MAX_ZOOM,
  MIN_ZOOM,
  type Viewport,
} from "./map/camera.ts";
import { ChunkStore } from "./map/chunk-sync.ts";
import { ContextWait, environmentText } from "./map/context-wait.ts";
import { DetailCache, roofBody } from "./map/detail.ts";
import { InspectLinks } from "./map/inspect-links.ts";
import { LabelLayer } from "./map/label-layer.ts";
import { type Land, landBeside, landOffer, parseLand } from "./map/land.ts";
import { BUS_STREET_CODE } from "./map/lanes.ts";
import { TRAFFIC_LEVELS } from "./map/layers.ts";
import {
  abandonPending,
  adoptCreated,
  clickStation,
  EMPTY_DRAFT,
  extendTarget,
  insertTarget,
  type LineDraft,
  type LineRef,
  lineKey,
  lineToolHint,
} from "./map/line-tool.ts";
import {
  isBusLine,
  type LineMeshes,
  lineColorCode,
  lineMeshes,
  lineName,
  parseLines,
  type RailLineInfo,
} from "./map/lines.ts";
import { homeCount, lotKey, parseLots, siteOf } from "./map/lots.ts";
import { MoverPaths, TrainPaths } from "./map/mover-interpolation.ts";
import { KIND_CAR, KIND_WALK, moverArea } from "./map/movers.ts";
import {
  BULLDOZE_EDGE_COLOR,
  BULLDOZE_FILL_COLOR,
  BULLDOZE_REACH_FILL_COLOR,
  CLEAR_ZONE_COLOR,
  HINT_EDGE_COLOR,
  HINT_FILL_COLOR,
  hex,
  PRESS_FILL_COLOR,
  PREVIEW_BAD_COLOR,
  PREVIEW_BAD_EDGE_COLOR,
  PREVIEW_LINE_COLOR,
  PREVIEW_OK_COLOR,
  PREVIEW_OK_EDGE_COLOR,
  PREVIEW_ROAD_FILL_ALPHA,
  UNPAINTABLE_COLOR,
} from "./map/palette.ts";
import { ParkedCache, parseIndoorParked, parseParked } from "./map/parked.ts";
import { Fingers } from "./map/pinch.ts";
import { PlatformCrowd, parsePlatforms } from "./map/platform-crowd.ts";
import {
  buildingAt,
  fingerTile,
  type PressableCity,
  pressableAt,
  siteAt,
  stopNear,
  type TileBox,
} from "./map/pressable.ts";
import {
  type CrossingMeshes,
  closedCrossingMeshes,
  crossingMeshes,
  parseCrossings,
  parseCrossovers,
  parseStations,
  parseTracks,
  RAIL_MID_COLOR,
  type RailCrossing,
  type RailMeshes,
  railMeshes,
} from "./map/rail.ts";
import { type NodeCuts, nodeCuts } from "./map/rail-course.ts";
import { type Ramps, railHeightMarks, rampReach, rampsFit } from "./map/rail-preview.ts";
import { MapRenderer } from "./map/renderer.ts";
import { centerShift, Glide, revealShift } from "./map/reveal.ts";
import {
  type BuildingMeshes,
  buildingEdgeColor,
  buildingMeshes,
  type Color,
  type CrosswalkArm,
  crosswalkArms,
  facilityCircleColor,
  footprintOutline,
  Geometry,
  MIN_PX,
  ROAD_VISUAL_HALF,
  type RoadMeshes,
  roadFootprint,
  roadMeshes,
  roadStyle,
  signalGeometry,
  unsuppliedCount,
  zoneBlockColor,
} from "./map/roads.ts";
import { demolishText, parseServiceSite } from "./map/service-site.ts";
import {
  buildRoadIndex,
  DISCONNECTED_NOTICE,
  diagonalFront,
  EMPTY_ROAD_INDEX,
  type FacilitySpot,
  facilitySpot,
  isDisconnected,
  type LandAt,
  landRefusal,
  type RoadIndex,
  roadEndpoints,
  snapRadius,
  zoneDepthFrom,
} from "./map/snap.ts";
import { showsFine } from "./map/stages.ts";
import { type RailStation, stationDoorMarks } from "./map/station.ts";
import { stationCrowds } from "./map/station-crowd.ts";
import {
  type Junction,
  nearestTarget,
  segmentAt,
  signalJunctions,
  targetReach,
} from "./map/targets.ts";
import {
  loadTheme,
  renderThemeLegend,
  saveTheme,
  setupThemePanel,
  type ThemeId,
  themeDot,
  themeLegend,
  themeOf,
  themeStorage,
  toolTheme,
} from "./map/themes.ts";
import {
  buildRailCommand,
  buildRoadCommand,
  bulldozeCommand,
  buyChunkCommand,
  chooseRotation,
  clampArea,
  crosswalkCommand,
  earningsNote,
  landmarkEarnings,
  MAX_ZONE_SIDE,
  PARK_RADIUS,
  paintZoneCommand,
  parkingRangeNote,
  parkRangeNote,
  parseRoadCostTable,
  parseServiceTable,
  pickCrosswalk,
  placeServiceCommand,
  publicReachNote,
  type RoadCostTable,
  roadCost,
  type ServiceInfo,
  type ServiceProbe,
  SHARED_LOT_RADIUS,
  STATION_WALK_RADIUS,
  screenToTile,
  serviceFootprint,
  signalCommand,
  snapToEightDirections,
  type Tile,
  type Tool,
  toolHint,
  upgradePlan,
  upgradeRoadCommand,
} from "./map/tools.ts";
import { TrafficLines } from "./map/traffic.ts";
import { trainCarTiles } from "./map/trains.ts";
import {
  BUS_STOP_PX,
  busStopRadius,
  householdsText,
  parseRailStats,
  parseStationProbe,
  type RailStats,
  stationKey,
  tileCenter,
  transitMeshes,
  transitTexts,
} from "./map/transit.ts";
import {
  builtTurnLanes,
  parseTurnLanes,
  pickTurnLane,
  type TurnLaneArm,
  turnLaneCommand,
  turnLaneMark,
} from "./map/turn-lanes.ts";
import { paintableRuns, snapZoneToRoad, type ZoneGround } from "./map/zone-snap.ts";
import { setupNoticeCenter } from "./notice-center.ts";
import { BUY_POWER_FIX, CONNECT_TOOL } from "./notice-look.ts";
import {
  announce,
  forgetMilestones,
  type Overview,
  parseOverview,
  renderHappinessCauses,
  renderOverview,
  setCarlessByFee,
  setCutFacilities,
  setupHappinessParts,
  watchOverview,
} from "./overview.ts";
import { createPopovers } from "./popover.ts";
import {
  CHUNK_SIDE,
  type CommandMessage,
  FACILITY_STRIDE,
  type HistoryMove,
  type InspectQuery,
  isPark,
  isParking,
  isWorkerToMain,
  type MainToWorker,
  type Outcome,
  type PolicyName,
  type RoadEnds,
  type RoadKindName,
  SEGMENT_STRIDE,
  type ServiceName,
  SIGNAL_STRIDE,
  serviceCode,
  TILE_BUILDING,
  TILE_ROAD,
  TILE_WATER,
  TILE_ZONE_SHIFT,
  type WorkerToMain,
  type ZoneName,
} from "./protocol/messages.ts";
import { type SnapshotHeader, SnapshotReader } from "./protocol/snapshot.ts";
import { breakCenters, parseRailBreaks, type RailBreaks, setupRailBreaks } from "./rail-breaks.ts";
import { GaveUpWindow, RecentRides, railNotices } from "./rail-notice.ts";
import { parseRoadProbe, type RoadProbe, RoadProbeGate, roadProbeText } from "./road-probe.ts";
import { type SaveLook, setupSaves } from "./save/main-side.ts";
import { drawCityPicture } from "./save/picture.ts";
import { setupScaleBar } from "./scale-bar.ts";
import { SHARE_ADDRESS, type ShareImages, setupShare } from "./share.ts";
import { cityBox, cityShot, composeImage, type Shot, viewFrame, viewShot } from "./share-image.ts";
import { BAR_SPEEDS, describeSpeed, isCoarseSpeed, nearestSpeed } from "./speed.ts";
import {
  drawToolPictures,
  markIdle,
  markLocked,
  markUnaffordable,
  priceTurnLane,
  toolPictureOf,
} from "./tool-pictures.ts";
import { movedText, setupUndo } from "./undo.ts";
import { canUpgradeAt } from "./unlocks.ts";

function element<T extends Element>(selector: string): T {
  const found = document.querySelector<T>(selector);
  if (found === null) {
    throw new Error(`${selector} が見つからない`);
  }
  return found;
}

const status = element<HTMLElement>("#status");
const loadingScreen = setupLoading(element<HTMLElement>("#loading"));
/** 動かせなくなったことを示す。 */
function fail(message: string): void {
  status.textContent = message;
  status.dataset.state = "error";
  loadingScreen.fail(message);
}
const hud = element<HTMLElement>("#hud");
const hudDay = element<HTMLElement>("#hud-day");
const hudTime = element<HTMLElement>("#hud-time");
const financeToggle = element<HTMLButtonElement>("#finance-toggle");
const hudMoney = element<HTMLElement>("#hud-money");
/** 上の帯を 2 行に決める幅。index.html の @media とそろえる。 */
const narrowScreen = window.matchMedia("(max-width: 480px)");
// レイヤーのパネルが地図のほとんどを覆う画面。選んだら閉じて、塗り分けた地図と凡例を見せる
const smallScreen = window.matchMedia(
  "(max-width: 480px), (min-width: 561px) and (max-width: 1040px) and (max-height: 500px)",
);
const hudDeficit = element<HTMLElement>("#hud-deficit");
const speedButtons = [...document.querySelectorAll<HTMLButtonElement>("button[data-speed]")];
const hudSpeed = element<HTMLElement>("#hud-speed");
const mapCanvas = element<HTMLCanvasElement>("#map");
renderLegend(element<HTMLElement>("#legend-body"));
const pauseButton = element<HTMLButtonElement>("#pause");
const toolInfo = element<HTMLElement>("#tool-info");
const toolMessage = element<HTMLElement>("#tool-message");
const cursorTag = setupCursorTag(element<HTMLElement>("#cursor-tag"));
const ghostBar = setupGhostBar(element<HTMLElement>("#ghost-bar"), {
  cancel: () => cancelTool(),
  rotate: () => rotateService(),
  place: () => placeGhost(),
});
const toolButtons = [...document.querySelectorAll<HTMLButtonElement>("button[data-tool]")];
drawToolPictures(toolButtons, null);

const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
setupDemandFactors();

function send(message: MainToWorker): void {
  worker.postMessage(message);
}

// 送ったコマンドの種類を、画面が振った番号で引く。結果の通知はこの番号で突き合わせる
let nextCommandId = 0;
const sentCommands = new Map<number, CommandMessage>();
function sendCommand(command: CommandMessage): number {
  const id = nextCommandId++;
  sentCommands.set(id, command);
  send({ kind: "command", id, command });
  return id;
}

// 最後に届いた収支の見込み。所持金の横の赤字の表示に使う
let finance: Finance | null = null;
let cityStats: CityStats | null = null;
const financePanel: FinancePanel = setupFinance(
  element<HTMLDetailsElement>("#finance"),
  sendCommand,
  () => money,
);

const pad = (n: number) => String(n).padStart(2, "0");

function describeTime(header: SnapshotHeader): string {
  const hour = Math.floor(header.secondOfDay / 3600);
  const minute = Math.floor(header.secondOfDay / 60) % 60;
  return ` ${pad(hour)}:${pad(minute)}`;
}

// 同じ文字なら書き換えない（毎フレーム呼ぶので、レイアウトをやり直させない）
function setText(el: HTMLElement, text: string): void {
  if (el.textContent !== text) {
    el.textContent = text;
  }
}

// 読み込んだ記録の速さが段にないとき（前の帯の 4 倍や 16 倍など）、最初の枠で近い段にそろえる。
// SetSimSpeed のコマンドで変えるので、記録にも残る
let speedAligned = false;
function alignSpeed(speed: number): void {
  if (speedAligned || speed < 1) {
    return;
  }
  speedAligned = true;
  const next = nearestSpeed(speed);
  if (next !== speed) {
    sendCommand({ kind: "SetSimSpeed", speed: next });
  }
}

const hudBalance = element<HTMLElement>("#hud-balance");
let shownBalance: Finance | null = null;
/** 所持金の横の、収入と支出の小さな棒。長いほうをいっぱいにする。 */
function showHudBalance(): void {
  if (finance === shownBalance || finance === null) {
    return;
  }
  shownBalance = finance;
  const { income, expenses } = finance;
  const longest = Math.max(income, expenses);
  hudBalance.hidden = longest === 0;
  [income, expenses].forEach((amount, i) => {
    const bar = hudBalance.children[i] as HTMLElement | undefined;
    bar?.style.setProperty("--v", barShare(amount, longest).toFixed(3));
  });
}

function draw(header: SnapshotHeader): void {
  alignSpeed(header.speed);
  setText(hudTime, describeTime(header));
  // 狭い幅では桁を縮める。全部の桁は、ボタンの名前と収支の欄にある
  const compact = narrowScreen.matches;
  setText(hudDay, compact ? `${header.day + 1}日` : `${header.day + 1} 日目`);
  setText(hudMoney, compact ? compactMoney(header.money) : header.money.toLocaleString("ja-JP"));
  // 収支が赤字のあいだは、所持金の横に知らせる
  const note = deficitNote(finance);
  const balance = balanceNote(finance);
  const net = finance?.net ?? 0;
  setText(hudDeficit, compact ? compactMoney(Math.abs(net), 1e4) : formatSigned(net));
  const moneyLabel = `お金 ${header.money.toLocaleString("ja-JP")}${balance === "" ? "" : `、${balance}`}`;
  if (financeToggle.title !== moneyLabel) {
    financeToggle.title = moneyLabel;
    financeToggle.setAttribute("aria-label", moneyLabel);
  }
  hudDeficit.hidden = finance === null || finance.net === 0;
  hudDeficit.dataset.deficit = String(note !== "");
  showHudBalance();
  const speed = header.speed;
  setText(hudSpeed, header.paused ? "一時停止中" : describeSpeed(speed));
  // 帯のボタンに出ていない速度（288 倍）のときと、止めているときだけ、速度の文字を出す
  hudSpeed.hidden = !header.paused && (BAR_SPEEDS as readonly number[]).includes(speed);
  for (const b of speedButtons) {
    b.setAttribute("aria-pressed", String(!header.paused && Number(b.dataset.speed) === speed));
  }
  pauseButton.setAttribute("aria-pressed", String(header.paused));
  firstSteps.paused(header.paused);
  hud.dataset.deficit = String(note !== "");
  // test:wasm が読む
  hud.dataset.tick = String(header.tick);
  hud.dataset.speed = String(speed);
  hud.dataset.paused = String(header.paused);
  hud.dataset.day = String(header.day);
  hud.dataset.secondOfDay = String(header.secondOfDay);
  hud.dataset.money = String(header.money);
  if (money !== header.money) {
    money = header.money;
    markUnaffordable(toolButtons, money);
    refreshLandOffer();
  }
}

// 手元に置くチャンクの数の上限。超えたら見えていないものから捨てる
const MAX_STORED_CHUNKS = 4096;
// ホイールの 1 ピクセル分の拡大率の変わり方
const WHEEL_ZOOM_RATE = 0.0015;
// トラックパッドを 2 本の指でつまむと、小さな値の Ctrl つきのホイールとして届く。指の動きに合う速さにする
const PINCH_WHEEL_ZOOM_RATE = 0.01;
// マウスで Ctrl を押しながらホイールを回しても同じ形で届くので、1 回で飛びすぎないように切る
const PINCH_WHEEL_MAX_PIXELS = 20;
const WHEEL_LINE_PIXELS = 16;

/** 新しい街を見始める拡大率。最初に引く道路や塗る区画が、指の先より大きく見える所まで寄る。 */
const START_ZOOM = 8;
// 開始地点の買ってあるチャンク（-1〜1）の真ん中から見始める
const START_CENTER = { x: CHUNK_SIDE / 2, y: CHUNK_SIDE / 2 };
// 何も建てていない街をシェアするときに写す範囲
const START_BOX = {
  minX: -CHUNK_SIDE,
  minY: -CHUNK_SIDE,
  maxX: 2 * CHUNK_SIDE,
  maxY: 2 * CHUNK_SIDE,
};
const camera = new Camera(START_CENTER.x, START_CENTER.y, 4);
// 最初の手順の案内と、高速道路の端に付ける青い印
const firstSteps = setupFirstSteps(element<HTMLElement>("#first-steps"), themeStorage());
/** 街の火事。燃えている建物を押したときに、検査の欄でも読む。 */
let fires: Fires = { burning: [], ended: [] };
const fireMarks = setupFireMarks(
  element<HTMLElement>("#fire-marks"),
  (at) => buildingAt(cityBuildings, at) === null,
);
const landMarks = setupLandMarks(element<HTMLElement>("#land-marks"));
const railBreaks = setupRailBreaks(document.querySelector("#rail-breaks") as SVGSVGElement);
const firstMarker = element<HTMLElement>("#first-marker");
const coach = setupCoach(document.querySelector<SVGSVGElement>("#coach") as SVGSVGElement);
// 新しく始めた街では、道路網が届いたら、高速道路の端が見える所へ地図を動かす
let frameStart = false;
// 見ていた所を覚えていない保存データを開いたら、道路と建物が届くのを待って、街全体が収まる所へ地図を動かす
let frameCityAfter = new Set<"roads" | "buildings">();
function frameCity(arrived: "roads" | "buildings"): void {
  if (!frameCityAfter.delete(arrived) || frameCityAfter.size > 0) {
    return;
  }
  const box = cityBox(cityBuildings, cityFacilities, roadSegments, cityTracks);
  if (box !== null) {
    camera.fit(box, viewport(), CITY_INSET);
  }
}
/** 街全体を見せるときに空ける、画面の端の幅。上の帯、下の道具、右のボタンの分である。 */
const CITY_INSET = { left: 32, right: 64, top: 110, bottom: 112 };
const store = new ChunkStore();
// Worker から届いた、車を描く道筋
const moverPaths = new MoverPaths();
const trainPaths = new TrainPaths();
/** 線路の折れるノードごとの、円弧の長さ。路線の線を線路の曲線に沿わせる。 */
let railCuts: NodeCuts = new Map();
// WebGL2 を使えないと、読み込み画面が失敗の印を出す
let mapError: string | null = null;
/** window.sessionStorage を取る。アクセスだけで例外になることがあるので、取れなければ null にする。 */
function tabStorage(): Storage | null {
  try {
    return window.sessionStorage;
  } catch {
    return null;
  }
}
const contextWait = new ContextWait(tabStorage());
/** 地図を描けない理由に、画面の写真だけで原因を絞れるよう、機種とブラウザの版を添える。 */
function mapErrorText(reason: string): string {
  const screen = { width: innerWidth, height: innerHeight, dpr: devicePixelRatio };
  return `地図を描けない：${reason} ${environmentText(navigator.userAgent, screen)}`;
}
/** 地図の描き手を作る。コンテキストが失われているだけなら、戻るのを待てるよう mapError を立てずに null を返す。 */
function createRenderer(): MapRenderer | null {
  try {
    const created = new MapRenderer(mapCanvas);
    mapError = null;
    return created;
  } catch (error) {
    // 作られていれば同じものが返る。失われたコンテキストでは、シェーダーなどを作る関数がどれも失敗する
    const lost = mapCanvas.getContext("webgl2")?.isContextLost() === true;
    mapError = lost ? null : mapErrorText(String(error));
    return null;
  }
}
let renderer = createRenderer();
// 道路名、地区名、施設名。WebGL2 とは別の Canvas 2D に描くので、地図を描けなくても作る
const labels = new LabelLayer(element<HTMLCanvasElement>("#labels"));
// 最後に届いた道路網と建物。コンテキストを失ったあとに貼り直す
let roads: RoadMeshes | null = null;
let buildings: BuildingMeshes | null = null;
let signals: Geometry | null = null;
// 最後に届いた建物、施設、線路の表。シェアする画像に街全体を収めるのに使う
let cityBuildings: ArrayLike<number> = [];
let cityFacilities: ArrayLike<number> = [];
let cityTracks: ArrayLike<number> = [];
// 最後に届いた線路と駅
let rail: RailMeshes | null = null;
// 最後に届いた踏切。閉じている踏切は枠ごとに届くので、マスから形を引けるようにしておく
let crossingBase: CrossingMeshes | null = null;
let crossingInfo = new Map<string, RailCrossing>();
// 最後に描いた、閉じている踏切の並び。変わったときだけ、棒と警報灯を作り直す
let closedKey: string | null = null;
// 最後に届いた駅と路線。路線の道具が駅を指すのと、路線の一覧に使う
let railStations: RailStation[] = [];
// 信号の道具が相手にする交差点。元の表が変わったときだけ作り直す
let roadNodes: ArrayLike<number> = [];
let signalLights: ArrayLike<number> = [];
let junctions: Junction[] = [];
let railLines: RailLineInfo[] = [];
let lineMeshesLast: LineMeshes | null = null;
// 最後に届いた、駅と路線の読み取り用の数。公共交通の主題図、駅の検査の欄、鉄道の知らせが読む
let railStats: RailStats | null = null;
const gaveUpWindow = new GaveUpWindow();
const recentRides = new RecentRides();
// 別の街になるので、駅の乗った人と歩いた人の控えは前の街のものを捨てる
/** 保存データに添える、見ている所と街の絵。 */
function currentLook(): SaveLook {
  const tables = {
    buildings: cityBuildings,
    facilities: cityFacilities,
    segments: roadSegments,
    tracks: cityTracks,
  };
  let picture: string | null = null;
  try {
    const box = cityBox(cityBuildings, cityFacilities, roadSegments, cityTracks);
    picture = box === null ? null : drawCityPicture(tables, box);
  } catch (error) {
    // 絵は飾りなので、描けなくても街は保存する
    console.warn("街の絵を描けなかった", error);
  }
  return {
    view: { x: camera.x, y: camera.y, zoom: camera.zoom },
    picture,
    population: overview?.population ?? 0,
  };
}
const saves = setupSaves(
  worker,
  element<HTMLElement>("#controls"),
  loadingScreen,
  currentLook,
  (isNew, view) => {
    firstSteps.begin(isNew);
    frameStart = isNew;
    frameCityAfter = new Set(isNew || view !== null ? [] : (["roads", "buildings"] as const));
    if (view !== null) {
      camera.x = view.x;
      camera.y = view.y;
      camera.zoom = Math.min(Math.max(view.zoom, MIN_ZOOM), MAX_ZOOM);
    }
    gaveUpWindow.reset();
    recentRides.reset();
    railStats = null;
    lineMoney.forgetPresses();
  },
);
// 路線の道具の途中の状態。路線を作るコマンドを送った時点で知っていた路線を覚え、できた路線を見分ける
let lineDraft: LineDraft = EMPTY_DRAFT;
let busNetwork: BusNetwork = { stops: [], lines: [] };
let changeWalks: ChangeWalk[] = [];
let busStats: BusStats | null = null;
let busDraft: BusDraft = EMPTY_BUS_DRAFT;
/** つまんでいるバスの停留所か路線の途中。 */
let busGrip: BusGrip | null = null;
/** つまんだものを、捨てる所の上に持ってきているか。 */
let overBusTrash = false;
const busTrash = element<HTMLElement>("#bus-trash");
/** 指しているマスに決まる停留所。答えが届くまでは null。 */
let busShown: Extract<WorkerToMain, { kind: "bus-probe" }> | null = null;
let busSent = "";
/** 前に描いたときに、バス停を置くものとして選んでいたマス。 */
let busAsked: Tile | null = null;
const LOOPED_NOTICE = "環状にした路線は、これ以上駅を足せない";
let knownLines = new Set<string>();
/** 路線を作るコマンドを送ったときに、もうあったバスの路線。 */
let knownBusLines = new Set<string>();
// 細部の段で描き足すもの。細部の段に入っているときだけ、見えている範囲のぶんを作る
const detail = new DetailCache();
// 駐車場に停まっている車の並び（寄りの段から、見えている範囲のぶんだけ作る）
const parkedCars = new ParkedCache();
const platformCrowd = new PlatformCrowd();
/** 駅の輪と札を数え直す間隔（ミリ秒）。数字を読めるよう、ホームの人より間を空ける。 */
const STATION_CROWD_MS = 500;
let stationCrowdAt = Number.NEGATIVE_INFINITY;
// 主題図。選んだものはブラウザに覚えさせ、次に開いたときも同じものにする
let chosenTheme: ThemeId = loadTheme(themeStorage());
// いま出している主題図。施設の道具を持っているあいだは、選んだものの代わりに、その施設の主題図を出す
let theme: ThemeId = chosenTheme;
const layersOf = (id: ThemeId): number[] => {
  const layer = themeOf(id).layer;
  return layer === null ? [] : [layer];
};
let activeLayers: number[] = layersOf(theme);
// 交通の主題図の線。区間ごとの値か道路網が変わったときだけ作り直す
const trafficLines = new TrafficLines();
let trafficBuilds = 0;
let trafficValues = 0;
/** 最後に届いた、区間ごとの 1 日の待ちの段階と、その道路網の版。バス通りの使いどころを示すのに使う。 */
let dayWaiting: { revision: number; values: Uint8Array } | null = null;
let waitingAskedTick = 0;
let roadsRevision = Number.NaN;
let busStreetsFrom: readonly unknown[] | null = null;
let busStreetsLast: BusStreetUse[] = [];
// 需要の主題図と凡例に使う、住宅・商業・工業・オフィスの需要（街の数字の値）
let demand: number[] | null = null;
// 電気か水道が届いていない建物の数。街の数字だけを送り直されたときの表示に使う
let unsupplied = 0;
// 主題図の凡例。レイヤーのボタンの左に浮かべるものと、レイヤーのパネルの中のもの
const themeLegendElements = [
  element<HTMLElement>("#theme-legend"),
  element<HTMLElement>("#layer-theme-legend"),
];
let themeLegendShown = "";
setupHudPanel(
  [element<HTMLButtonElement>("#hud-toggle"), element<HTMLButtonElement>("#hud-demand")],
  element<HTMLElement>("#hud-details"),
);
watchOverview(element<HTMLElement>("#hud-details"), (active) =>
  send({ kind: "watch-happiness", active }),
);
/** 道具 name の札がある 2 段目の、入口の帯のボタン。帯に直接ある道具なら null。 */
const menuToggleOf = (name: string) => {
  const menu = document
    .querySelector(`#toolstack button[data-tool="${name}"]`)
    ?.closest(".tool-menu");
  return document.querySelector<HTMLElement>(`button[aria-controls="${menu?.id}"]`);
};
/** 2 段目の札を開かずに道具を持つ。 */
const pickToolByName = (name: string) => {
  document.querySelector<HTMLElement>(`#toolstack button[data-tool="${name}"]`)?.click();
};
/** 政策の行を光らせておく長さ（ミリ秒）。index.html の pointed-row の長さに合わせる。 */
const POINTED_MS = 1600;
/** 収支の欄を開き、政策の行を見える所まで送って光らせる。 */
function showPolicy(policy: PolicyName, byKeyboard: boolean): void {
  const panel = element<HTMLElement>("#finance");
  if (panel.hidden) {
    financeToggle.click();
  }
  const row = panel.querySelector<HTMLElement>(`[data-policy="${policy}"]`);
  row?.scrollIntoView({ block: "center" });
  row?.classList.add("pointed");
  setTimeout(() => row?.classList.remove("pointed"), POINTED_MS);
  if (byKeyboard) {
    // 指やマウスで来たときに移すと、次に押した Space が、一時停止でなく政策を入れてしまう
    row?.querySelector("button")?.focus({ preventScroll: true });
  }
}
/** 街の道路網から切れていて、つなげば主な道路網の不足が減る施設。 */
let worthConnecting: Isolated[] = [];
/** マスの真ん中へカメラを動かす。拡大率は変えない。 */
function centerOn(x: number, y: number): void {
  stopGlide();
  camera.x = x + 0.5;
  camera.y = y + 0.5;
}
setupGoals();
setupHappinessParts((fix) => {
  const byKeyboard = document.activeElement?.matches(":focus-visible") === true;
  if (narrowScreen.matches) {
    // 詳細の欄は狭い画面で地図を覆うので、道具や収支に移ったら閉じる
    element<HTMLElement>("#hud-toggle").click();
  }
  if (fix.kind === "tool" || fix.kind === "connect") {
    const name = fix.kind === "tool" ? fix.tool : CONNECT_TOOL;
    const at =
      fix.kind === "connect" ? worthConnecting.find((f) => f.kind === fix.facility) : undefined;
    if (at !== undefined) {
      centerOn(at.x, at.y);
    }
    pickToolByName(name);
    if (narrowScreen.matches && byKeyboard) {
      // 閉じた欄の中にあったフォーカスを、道具の帯へ移す
      menuToggleOf(name)?.focus();
    }
  } else if (fix.kind === "finance" && element<HTMLElement>("#finance").hidden) {
    element<HTMLElement>("#finance-toggle").click();
  }
});
// 道具の帯と、その上の見積もりと 2 段目の高さ。狭い画面で、下の知らせをその上へ積むのに使う
trackHeight(element<HTMLElement>("#toolstack"), "--toolbar-h");
// 道具の帯だけの高さ。狭い画面で、左下と右下の部品を帯の上へ上げるのに使う
trackHeight(element<HTMLElement>("#toolbar"), "--bar-h");
trackHeight(element<HTMLElement>("#hudbar"), "--hudbar-h");
trackHeight(element<HTMLElement>("#map-meta"), "--meta-h");
// 知らせの高さ。狭い画面で、左上の欄を積む列の高さを、知らせの上までに収めるのに使う
trackHeight(element<HTMLElement>("#notices"), "--notices-h");
const updateScale = setupScaleBar(element<HTMLElement>("#scale"));
const popovers = createPopovers();
for (const toggle of document.querySelectorAll<HTMLButtonElement>("button[data-menu]")) {
  popovers.add(toggle, element<HTMLElement>(`#menu-${toggle.dataset.menu}`));
}
const layersPopover = popovers.add(
  element<HTMLElement>("#layers-open"),
  element<HTMLElement>("#layer-panel"),
);
popovers.add(element<HTMLElement>("#finance-toggle"), element<HTMLElement>("#finance"));
// 警告の知らせは通知センターにまとめる。
const noticePopover = popovers.add(
  element<HTMLElement>("#notice-bell"),
  element<HTMLElement>("#notice-panel"),
);
let overview: Overview | null = null;
// overview で届いた、人口のマイルストーンの段階
let milestone = 0;
// 知らせの覚えに使う、overview で届いた最後のゲームの tick
let latestTick = 0;
const noticeCenter = setupNoticeCenter(
  centerOn,
  () => noticePopover.open(),
  () => noticePopover.isOpen(),
  () => latestTick,
  (name) => {
    // 一覧は狭い画面で置く所を覆うので、道具を持ったら閉じる
    const byKeyboard = document.activeElement?.matches(":focus-visible") === true;
    noticePopover.close();
    if (name === BUY_POWER_FIX) {
      showPolicy("BuyPower", byKeyboard);
    } else {
      pickToolByName(name);
    }
  },
);
/** 電気と水道の知らせを作り直す。街の数字か収支が届いたときに呼ぶ。 */
function refreshUtilityNotices(): void {
  if (cityStats !== null) {
    const buys = canBuyPower(finance);
    const notices = utilityNotices(cityStats, unsupplied, canUpgradeAt(milestone), buys);
    noticeCenter.set("utility", notices);
  }
}
const toolGroups = [...document.querySelectorAll<HTMLButtonElement>("button[data-menu]")].map(
  (toggle) => ({ toggle, menu: element<HTMLElement>(`#menu-${toggle.dataset.menu}`) }),
);
// 道具の 2 段目を開いているあいだは、狭い画面で下の隅の部品が 2 段目に重なるので、CSS で隠す
const syncMenuOpen = () => {
  document.body.toggleAttribute(
    "data-menu-open",
    toolGroups.some(({ menu }) => !menu.hidden),
  );
};
for (const { menu } of toolGroups) {
  new MutationObserver(syncMenuOpen).observe(menu, {
    attributes: true,
    attributeFilter: ["hidden"],
  });
}
// レイヤーのパネルを開いているあいだも、狭い画面で左下の部品と知らせが重なるので、CSS で隠す
const layerPanel = element<HTMLElement>("#layer-panel");
new MutationObserver(() => {
  document.body.toggleAttribute("data-layers-open", !layerPanel.hidden);
}).observe(layerPanel, { attributes: true, attributeFilter: ["hidden"] });
setupBgm(popovers);
// 右上のボタンで開く欄（通知センターの一覧と音楽）を開いているあいだも、狭い画面で隅の部品と知らせが重なるので、CSS で隠す
const cornerPanels = [element<HTMLElement>("#notice-panel"), element<HTMLElement>("#bgm-panel")];
for (const panel of cornerPanels) {
  new MutationObserver(() => {
    document.body.toggleAttribute(
      "data-corner-open",
      cornerPanels.some((p) => !p.hidden),
    );
  }).observe(panel, { attributes: true, attributeFilter: ["hidden"] });
}
const zoomInButton = element<HTMLButtonElement>("#zoom-in");
const zoomOutButton = element<HTMLButtonElement>("#zoom-out");
/** 主題図を画面と Worker に伝える。 */
function applyTheme(): void {
  activeLayers = layersOf(theme);
  renderer?.layers.setActive(activeLayers);
  send({ kind: "layers", active: activeLayers });
  trafficLines.clear();
  labels.showParking(theme === "parking");
  updateDemandTheme();
  rebuildTransit();
  updateThemeLegend();
  // 凡例を隠していても、いま何を見ているかが分かるように、レイヤーのボタンに主題図の絵を重ねる
  const button = element<HTMLElement>("#layers-open");
  button.querySelector(".layer-dot")?.remove();
  const shown = themeOf(theme);
  button.title = shown.id === "none" ? "レイヤー" : `レイヤー（${shown.label}）`;
  if (shown.id !== "none") {
    button.append(themeDot(shown));
  }
}
/** 公共交通の主題図を選んでいるあいだだけ、徒歩圏の円、路線、駅と、駅の下の世帯の数を作り直して渡す。 */
function rebuildTransit(): void {
  const on = theme === "transit";
  if (renderer !== null) {
    renderer.transit = on;
    renderer.roads.setTransit(
      on
        ? transitMeshes(
            [...railLines, ...busNetwork.lines],
            railStations,
            railStats,
            { stops: busNetwork.stops, stats: busStats },
            railCuts,
            changeWalks,
          )
        : null,
    );
  }
  labels.setTransit(on ? transitTexts(railStations, railStats) : []);
}
/** 鉄道の知らせを出し直す。 */
function updateRailNotices(): void {
  noticeCenter.set(
    "rail",
    railNotices(railLines, railStats, gaveUpWindow.perDay(), stationLabel, recentRides),
  );
}
function updateDemandTheme(): void {
  if (renderer !== null) {
    renderer.demand = theme === "demand" ? (demand ?? [0, 0, 0, 0]).map(demandBar) : null;
  }
}
const showThemeButton = setupThemePanel(element<HTMLElement>("#layers"), theme, (id) => {
  chosenTheme = id;
  theme = id;
  saveTheme(themeStorage(), id);
  applyTheme();
  if (smallScreen.matches) {
    // キーボードで来たときだけ、開いたボタンへ戻す
    const byKeyboard = document.activeElement?.matches(":focus-visible") === true;
    layersPopover.close();
    if (byKeyboard) {
      element<HTMLElement>("#layers-open").focus({ preventScroll: true });
    }
  }
});
applyTheme();

// コンテキストが戻ったら作り直し、手元のチャンクを貼り直す
mapCanvas.addEventListener("webglcontextlost", (event) => {
  event.preventDefault();
  renderer = null;
  // 失われた知らせより先に、描き手を作るのに失敗していることがある。失敗にせず、戻るのを待つ
  mapError = null;
});
mapCanvas.addEventListener("webglcontextrestored", () => {
  contextWait.restart();
  renderer = createRenderer();
  if (renderer !== null) {
    renderer.showZonable = tool.kind === "zone";
  }
  for (const chunk of store.all()) {
    renderer?.upload(chunk);
  }
  if (roads !== null) {
    renderer?.roads.setRoads(roads);
  }
  if (buildings !== null) {
    renderer?.roads.setBuildings(buildings);
  }
  if (signals !== null) {
    renderer?.roads.setSignals(signals);
  }
  if (rail !== null) {
    renderer?.roads.setRail(rail);
  }
  if (lineMeshesLast !== null) {
    renderer?.roads.setRailLines(lineMeshesLast);
  }
  renderer?.roads.setBusStops(busStopMesh(busNetwork));
  if (crossingBase !== null) {
    renderer?.roads.setCrossings(crossingBase);
  }
  closedKey = null;
  detail.invalidate();
  parkedCars.invalidate();
  platformCrowd.setStations(railStations);
  applyTheme();
  updatePreview();
});

const viewport = (): Viewport => ({
  width: mapCanvas.clientWidth,
  height: mapCanvas.clientHeight,
});
const inRange = (r: ChunkRange, cx: number, cy: number) =>
  cx >= r.minCx && cx <= r.maxCx && cy >= r.minCy && cy <= r.maxCy;

let sentRange = "";
// 見えているチャンクの範囲が変わったときだけ、その範囲と捨てたチャンクを Worker に伝える
function sendView(range: ChunkRange, camera: Camera): void {
  const movers = moverArea(range, camera.zoom);
  const key = `${range.minCx},${range.maxCx},${range.minCy},${range.maxCy},${movers !== null}`;
  if (key === sentRange) {
    return;
  }
  sentRange = key;
  const visible = chunksByDistance(range, { x: camera.x, y: camera.y });
  store.touch(visible);
  const removed = store.evict((cx, cy) => inRange(range, cx, cy), MAX_STORED_CHUNKS);
  for (const chunk of removed) {
    renderer?.remove(chunk.cx, chunk.cy);
  }
  send({
    kind: "view",
    visible: visible.map(([cx, cy]) => ({ cx, cy })),
    forgotten: removed.map(({ cx, cy }) => ({ cx, cy })),
    movers,
  });
}

// 閉じている踏切は、列車と同じ枠で届く。前の枠と変わったときだけ、遮断機の棒と警報灯を作り直す
function rebuildClosedCrossings(closed: Int32Array): void {
  const key = closed.join(",");
  if (key === closedKey) {
    return;
  }
  closedKey = key;
  renderer?.roads.setClosedCrossings(closedCrossingMeshes(crossingInfo, closed));
  // test:wasm が読む
  mapCanvas.dataset.closedCrossings = String(closed.length / 2);
}
let trainDrawMs = 0;
let mapDrawMs = 0;

// シェアする画像を求められているあいだの、撮りかけの画像。街全体のチャンクがそろうのを枠ごとに待つ
type PendingShare = {
  city: Shot;
  view: Shot;
  viewImage: HTMLCanvasElement | null;
  start: number;
  resolve: (images: ShareImages) => void;
  reject: (error: Error) => void;
};
let pendingShare: PendingShare | null = null;
/** 街全体のチャンクを待つ時間の上限と、車と人を写す倍率で移動体が届くのを待つ時間（ミリ秒）。 */
const SHARE_WAIT_MS = 5000;
const SHARE_MOVERS_MS = 400;

/** シェアする画像を求める。signal で取り消すと、画面のチャンクを頼む形にすぐ戻る。 */
function captureShare(signal: AbortSignal): Promise<ShareImages> {
  const box = cityBox(cityBuildings, cityFacilities, roadSegments, cityTracks) ?? START_BOX;
  return new Promise((resolve, reject) => {
    const share: PendingShare = {
      city: cityShot(box),
      view: viewShot(camera, viewport()),
      viewImage: null,
      start: performance.now(),
      resolve,
      reject,
    };
    pendingShare = share;
    const giveUp = (reason: string) => {
      if (pendingShare === share) {
        pendingShare = null;
      }
      reject(new Error(reason));
    };
    signal.addEventListener("abort", () => giveUp("取り消した"));
    // 地図を描き始めていないときは、枠ごとの待ちの上限が働かない
    setTimeout(() => giveUp("地図を描けていない"), SHARE_WAIT_MS * 2);
  });
}

/** 地図の canvas に shot を描いて写し取る。同じ枠の中で画面を描き直すので、画面には出ない。 */
function drawShot(shot: Shot, reader: SnapshotReader, header: SnapshotHeader | null) {
  if (renderer === null) {
    throw new Error(mapError ?? "地図を描けない");
  }
  const { camera: cam, viewport: vp, dpr } = shot;
  rebuildTraffic(cam);
  rebuildDetail(vp, cam);
  rebuildParked(vp, cam);
  renderer.draw(cam, vp, cam.visibleChunks(vp), dpr);
  if (header !== null) {
    const now = performance.now();
    renderer.movers.draw(cam, vp, header, reader.movers(header.moverCount), now, moverPaths);
    rebuildCrowd(reader, header, vp, cam);
    renderer.movers.drawCrowd(cam, vp);
    const cars = reader.cars(header.trainCarCount);
    renderer.trains.draw(cam, vp, header, cars, now, trainPaths, renderer.splitsLevels);
  }
  renderer.drawAbove(cam, vp, true);
  return composeImage(mapCanvas, labels.image(cam, vp, dpr), SHARE_ADDRESS);
}

/** 求められていれば、シェアする画像を進める。街全体のチャンクを待っているあいだは true を返す。 */
function advanceShare(reader: SnapshotReader, header: SnapshotHeader | null): boolean {
  const share = pendingShare;
  if (share === null) {
    return false;
  }
  try {
    // 見えている画面は、車と人が画面のぶんだけ届いている 1 枠目で写す
    share.viewImage ??= drawShot(share.view, reader, header);
    const { camera: cam, viewport: vp } = share.city;
    const range = cam.visibleChunks(vp);
    sendView(range, cam);
    const waited = performance.now() - share.start;
    const ready =
      waited > (moverArea(range, cam.zoom) === null ? 0 : SHARE_MOVERS_MS) &&
      chunksByDistance(range, cam).every(
        ([cx, cy]) => store.get(cx, cy) !== undefined && renderer?.layers.ready(cx, cy) !== false,
      );
    if (!ready && waited < SHARE_WAIT_MS) {
      return true;
    }
    pendingShare = null;
    share.resolve({
      images: { city: drawShot(share.city, reader, header), view: share.viewImage },
      frame: viewFrame(share.city, share.view),
    });
  } catch (error) {
    pendingShare = null;
    share.reject(error instanceof Error ? error : new Error(String(error)));
  }
  return false;
}

function drawMap(reader: SnapshotReader, header: SnapshotHeader | null): void {
  const sharing = advanceShare(reader, header);
  const drawStart = performance.now();
  const vp = viewport();
  const range = camera.visibleChunks(vp);
  // 街全体のチャンクを待つあいだは、画面のぶんを頼み直さない
  if (!sharing) {
    sendView(range, camera);
  }
  rebuildTraffic(camera);
  if (header !== null) {
    rebuildClosedCrossings(reader.closedCrossings(header.closedCrossingCount));
  }
  rebuildDetail(vp, camera);
  rebuildParked(vp, camera);
  if (header !== null) {
    rebuildCrowd(reader, header, vp, camera);
  }
  updateThemeLegend();
  const drawn = renderer?.draw(camera, vp, range) ?? 0;
  labels.frame(camera, vp, performance.now());
  inspectLinks.frame(camera, vp);
  const movers =
    header === null
      ? 0
      : (renderer?.movers.draw(
          camera,
          vp,
          header,
          reader.movers(header.moverCount),
          performance.now(),
          moverPaths,
        ) ?? 0);
  mapCanvas.dataset.drawnCrowd = String(renderer?.movers.drawCrowd(camera, vp) ?? 0);
  const trainStart = performance.now();
  const trains =
    header === null
      ? 0
      : (renderer?.trains.draw(
          camera,
          vp,
          header,
          reader.cars(header.trainCarCount),
          performance.now(),
          trainPaths,
          renderer.splitsLevels,
        ) ?? 0);
  // test:wasm が読む。列車を描くのにかかった時間（ミリ秒）と、地図を描くのにかかった時間を、指数移動平均で均す
  trainDrawMs += (performance.now() - trainStart - trainDrawMs) * 0.1;
  renderer?.drawAbove(camera, vp);
  mapDrawMs += (performance.now() - drawStart - mapDrawMs) * 0.1;
  mapCanvas.dataset.trainDrawMs = trainDrawMs.toFixed(3);
  mapCanvas.dataset.mapDrawMs = mapDrawMs.toFixed(3);
  mapCanvas.dataset.drawnTrainCars = String(trains);
  const firstTrain = renderer?.trains.first;
  mapCanvas.dataset.firstTrainCar = firstTrain ? `${firstTrain.x},${firstTrain.y}` : "";
  mapCanvas.dataset.drawnMovers = String(movers);
  mapCanvas.dataset.moverPaths = String(moverPaths.size);
  mapCanvas.dataset.moversAlongPath = String(renderer?.movers.alongPaths.along ?? 0);
  mapCanvas.dataset.moversRouted = String(renderer?.movers.alongPaths.routed ?? 0);
  const first = renderer?.movers.first;
  mapCanvas.dataset.firstMover = first ? `${first.x},${first.y}` : "";
  const firstOf = (kind: number) => {
    const p = renderer?.movers.firstOf.get(kind);
    return p ? `${p.x},${p.y}` : "";
  };
  mapCanvas.dataset.firstWalker = firstOf(KIND_WALK);
  mapCanvas.dataset.firstCar = firstOf(KIND_CAR);
  mapCanvas.dataset.drawnChunks = String(drawn);
  mapCanvas.dataset.visibleChunks = String(
    (range.maxCx - range.minCx + 1) * (range.maxCy - range.minCy + 1),
  );
  mapCanvas.dataset.storedChunks = String(store.size);
  mapCanvas.dataset.cameraX = String(camera.x);
  mapCanvas.dataset.cameraY = String(camera.y);
  mapCanvas.dataset.zoom = String(camera.zoom);
  drawFirstSteps(vp);
  const cameraKey = `${camera.x},${camera.y},${camera.zoom},${vp.width},${vp.height}`;
  const toScreen = (at: Tile) => camera.worldToScreen(at.x, at.y, vp);
  fireMarks.frame(cameraKey, toScreen);
  landMarks.frame(cameraKey, CHUNK_SIDE * camera.zoom, toScreen);
  railBreaks.frame(cameraKey, toScreen);
  updateScale(camera.zoom);
  zoomInButton.disabled = camera.zoom >= MAX_ZOOM;
  zoomOutButton.disabled = camera.zoom <= MIN_ZOOM;
}

/** 始まりの印を高速道路の端の上に置き、いまの手順の手本を動かす。 */
function drawFirstSteps(vp: Viewport): void {
  const at = firstSteps.marker();
  firstMarker.hidden = at === null;
  if (at !== null) {
    const p = camera.worldToScreen(at.x + 0.5, at.y + 0.5, vp);
    firstMarker.style.transform = `translate(${p.x}px, ${p.y}px)`;
  }
  coach.frame(performance.now(), {
    confirming: ghostSite?.placeable === true && ghostBar.visible(),
    step: firstSteps.coachStep(),
    tool: mapCanvas.dataset.tool ?? "none",
    town: {
      end: firstSteps.highwayEnd(),
      segments: roadSegments,
      isFree: isFreeTile,
      siteOf: (service) => services?.[service] ?? { width: 1, depth: 1 },
    },
    toScreen: (p) => camera.worldToScreen(p.x, p.y, vp),
  });
}

/** 寄りの段に入っていて、台数か駐車場の形が変わったか、画面が前に作った範囲を出たら、停まっている車を並べ直す。 */
function rebuildParked(vp: Viewport, camera: Camera): void {
  const min = camera.screenToWorld(0, 0, vp);
  const max = camera.screenToWorld(vp.width, vp.height, vp);
  const started = performance.now();
  const cars = parkedCars.update(camera.zoom, {
    minX: min.x,
    minY: min.y,
    maxX: max.x,
    maxY: max.y,
  });
  if (cars === null) {
    return;
  }
  renderer?.movers.setParked(cars);
  // 手元の計測用。parkedMs は車を並べて送るまでにかかった時間（ミリ秒）
  mapCanvas.dataset.parkedMs = (performance.now() - started).toFixed(2);
  mapCanvas.dataset.parkedBuilds = String(parkedCars.builds);
  mapCanvas.dataset.parkedCars = String(cars.count);
}

/** ホームで待つ人を、いまの枠の人数にそろえる。駅の記号の輪と札は、間を空けて直す。 */
function rebuildCrowd(
  reader: SnapshotReader,
  header: SnapshotHeader,
  vp: Viewport,
  camera: Camera,
): void {
  const now = performance.now();
  const records = parsePlatforms(reader.platforms(header.platformCount));
  const min = camera.screenToWorld(0, 0, vp);
  const max = camera.screenToWorld(vp.width, vp.height, vp);
  const people = platformCrowd.update(
    records,
    { tick: header.tick, speed: header.speed, paused: header.paused, now },
    camera.zoom,
    { minX: min.x, minY: min.y, maxX: max.x, maxY: max.y },
    () => trainCarTiles(header, reader.cars(header.trainCarCount)),
  );
  if (people !== null) {
    renderer?.movers.setCrowd(people);
  }
  if (now - stationCrowdAt >= STATION_CROWD_MS) {
    stationCrowdAt = now;
    const crowds = stationCrowds(railStations, records);
    labels.setCrowds(crowds);
    // 手元で見た目を確かめるときに読む。輪の段と、乗り損ねた人の数
    mapCanvas.dataset.stationCrowds = [...crowds.values()]
      .map((c) => `${c.fill}/${c.missed}`)
      .join(",");
  }
}

/** 寄りか細部の段に入っていて、画面が前に作った範囲を出たか、形が変わっていれば、描き足すものの頂点を作り直す。 */
function rebuildDetail(vp: Viewport, camera: Camera): void {
  const min = camera.screenToWorld(0, 0, vp);
  const max = camera.screenToWorld(vp.width, vp.height, vp);
  const view = { minX: min.x, minY: min.y, maxX: max.x, maxY: max.y };
  const near = detail.updateNear(camera.zoom, view);
  if (near !== null) {
    renderer?.roads.setDetail(near);
  }
  const meshes = detail.update(camera.zoom, view);
  if (meshes === null) {
    return;
  }
  renderer?.roads.setDetail(meshes);
  // test:wasm が読む
  mapCanvas.dataset.detailBuilds = String(detail.builds);
  if (meshes.roofs !== undefined) {
    mapCanvas.dataset.detailRoofs = String(meshes.roofs.vertexCount);
  }
  if (meshes.streets !== undefined) {
    mapCanvas.dataset.detailStreets = String(meshes.streets.vertexCount);
  }
  if (meshes.lamps !== undefined) {
    mapCanvas.dataset.detailLamps = String(meshes.lamps.vertexCount);
  }
}

/** 交通の値か道路網が変わっていれば、交通の主題図の線を作り直す。毎フレームは作らない。 */
function rebuildTraffic(camera: Camera): void {
  const meshes = trafficLines.take(showsFine(camera.zoom));
  if (meshes === undefined) {
    return;
  }
  renderer?.roads.setTraffic(meshes);
  if (meshes !== null) {
    trafficBuilds++;
    // test:wasm が読む
    mapCanvas.dataset.trafficBuilds = String(trafficBuilds);
  }
}

/** 主題図の凡例を、中身が変わったときだけ描き直す。 */
function updateThemeLegend(): void {
  const items = themeLegend(theme, camera.zoom, demand, isCoarseSpeed(Number(hud.dataset.speed)));
  const key = `${theme}:${JSON.stringify(items)}`;
  if (key === themeLegendShown) {
    return;
  }
  themeLegendShown = key;
  for (const container of themeLegendElements) {
    renderThemeLegend(container, items, container.id === "theme-legend");
    // test:wasm が読む
    container.dataset.theme = theme;
  }
}

function startDrawing(reader: SnapshotReader): void {
  let last = performance.now();
  /** 最初の地図を描けたか。 */
  let mapSeen = false;
  const frame = () => {
    const now = performance.now();
    const elapsed = now - last;
    const step = panKeys.step(elapsed);
    last = now;
    if (step !== null) {
      camera.pan(-step.dx, -step.dy);
    }
    const slide = glide.step(now, stillMotion.matches);
    if (slide !== null) {
      camera.pan(slide.dx, slide.dy);
    }
    followCursor();
    drawGhostBar();
    const header = reader.acquire();
    if (header !== null) {
      draw(header);
    }
    drawMap(reader, header);
    // 地形が届く前の枠は何も描いていない
    if (!mapSeen && Number(mapCanvas.dataset.drawnChunks) > 0) {
      mapSeen = true;
      contextWait.drawn();
      loadingScreen.finish();
    } else if (!mapSeen && mapError !== null) {
      // 覆いを消すと、無地の画面が残る
      loadingScreen.fail(mapError);
    } else if (!mapSeen && renderer === null) {
      const next = contextWait.step(elapsed);
      if (next === "reload") {
        location.reload();
        return;
      }
      if (next === "give-up") {
        loadingScreen.fail(mapErrorText("WebGL のコンテキストが失われたまま戻らない"));
      }
    }
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
}

/** 仮に置いた施設のそばに、やめる、回す、決めるのボタンを出す。 */
function drawGhostBar(): void {
  if (ghost === null || ghostSite === null) {
    ghostBar.hide();
    return;
  }
  const vp = viewport();
  const { min, max, placeable } = ghostSite;
  const key = [camera.x, camera.y, camera.zoom, vp.width, vp.height, min.x, min.y, max.x, max.y];
  const tagAt = ghostBar.show(key.join(), placeable, {
    min: camera.worldToScreen(min.x, min.y, vp),
    max: camera.worldToScreen(max.x + 1, max.y + 1, vp),
  });
  if (tagAt !== undefined) {
    cursorTag.move(tagAt);
  }
}

// 左のボタンは、この距離（CSS ピクセル）より動かしたら地図を引きずる操作とみなす。中のボタンはいつも引きずる
const CLICK_SLOP_PX = 4;
/** 指は押すだけでも揺れるので、マウスより大きく取る。 */
const TOUCH_SLOP_PX = 12;
// 区画を塗る長方形の色。街区の面・建物の色の 70% に、建物の縁の色の縁を付ける
const ZONE_CODE: Partial<Record<ZoneName, number>> = {
  Residential: 1,
  Commercial: 2,
  Industrial: 3,
  Office: 4,
  ResidentialLow: 5,
};
const zoneArea = (zone: ZoneName): { fill: Color; edge: Color } => {
  const code = ZONE_CODE[zone];
  return code === undefined
    ? { fill: CLEAR_ZONE_COLOR, edge: CLEAR_ZONE_COLOR }
    : { fill: zoneBlockColor(code), edge: buildingEdgeColor(code) };
};
// 縁の太さと、破線の周期（画面のピクセル）
const AREA_EDGE_PX = 1.5;
// 共同の駐車場の届く範囲の円の塗りの濃さ
const PARKING_RANGE_FILL_ALPHA = 0.12;
const BUY_EDGE_PX = 2;
// 線路を引く仮の表示の塗り。標準の段の線路の色の 70% にする
const RAIL_PREVIEW_COLOR: Color = [RAIL_MID_COLOR[0], RAIL_MID_COLOR[1], RAIL_MID_COLOR[2], 0.7];
const DASH_PX = 8;

const ROAD_CODE: Record<RoadKindName, number> = {
  Small: 1,
  Medium: 2,
  Large: 3,
  Bus: BUS_STREET_CODE,
};

/**
 * 道路を引くときの仮の表示。置けるときは、選んだ種類の塗りの 70% に青の縁、
 * 置けないときは、赤の 35% の塗りに赤の破線の縁にする。
 */
function roadPreview(geometry: Geometry, from: Tile, to: Tile, road: RoadKindName, ok: boolean) {
  const [r, g, b] = roadStyle(ROAD_CODE[road]).asphalt;
  roadFootprint(geometry, from, to, ok ? [r, g, b, PREVIEW_ROAD_FILL_ALPHA] : PREVIEW_BAD_COLOR, 0);
  footprintOutline(
    geometry,
    from,
    to,
    ok ? PREVIEW_OK_EDGE_COLOR : PREVIEW_BAD_EDGE_COLOR,
    AREA_EDGE_PX,
    ok ? 0 : DASH_PX,
  );
}
// 信号を置ける交差点の印。青い枠の四角で、引いて見ても見える大きさ（ピクセル）を下限にする
const TARGET_HALF = 0.8;
const TARGET_PX = 6;
const TARGET_HOLE_HALF = 0.55;
const TARGET_HOLE_PX = 3.5;
const TARGET_HOLE_COLOR: Color = [1, 1, 1, 1];
const TARGET_PICKED_HALF = 1.1;
const TARGET_PICKED_PX = 9;
// 横断歩道の道具で変えられる腕の目印と、いま押すと変わる腕の印。置ける仮の表示の色を使う
const CROSSWALK_HALF = 0.14;
const CROSSWALK_PICKED_HALF = 0.24;
// 右折レーンの道具で、いま押すと変わる腕の縁
const PICKED_EDGE_COLOR = hex("#202124");

let tool: Tool = { kind: "none" };
let roadCosts: RoadCostTable | null = null;
let services: Record<ServiceName, ServiceInfo> | null = null;
// 施設の向き。近くの道路に向くよう自動で決め、R キーで回すと手で決めた向きを使う
let manualRotation: number | null = null;
/**
 * 指で仮に置いた施設。決めるまで建てない。マウスでは使わない。
 * snap は置いたときの道路へ寄せる範囲で、拡大や縮小で別の道路へ飛ばないよう覚えておく。
 * sent は建てるコマンドの番号で、結果を待っていなければ null である。
 */
let ghost: { at: Tile; snap: number; sent: number | null } | null = null;
/** 仮に置いた施設の敷地と、そこに置けるか。仮の表示と一緒に求める。 */
let ghostSite: { min: Tile; max: Tile; placeable: boolean } | null = null;
// 施設を置けるかの、中核の答え。カーソルのマスが変わるたびに Worker に問い合わせる
let probe: {
  service: ServiceName;
  x: number;
  y: number;
  results: ServiceProbe;
  sites: number[][];
  carless: number;
  /** 駅だけ。向きごとの `[徒歩圏の世帯, 車を持てない世帯, 出入口の x, y]`。出入口が 2 つなら続く。 */
  doors: (number[] | null)[];
} | null = null;
let probeSent = "";
// 答えを待つあいだは次を送らない。大きな街でカーソルを走らせても、問い合わせが Worker に溜まらないようにする
let probeWaiting = false;
// 取り壊しで消えるものの、中核の答え。範囲が変わるたびに Worker に問い合わせ、答えを待つあいだは次を送らない
let bulldozeShown: { key: string; preview: BulldozePreview | null } | null = null;
let bulldozeSent = "";
let bulldozeWaiting = false;
// 線路を引けるかと建設費の、中核の答え。引く直線が変わるたびに Worker に問い合わせる
let railShown: { key: string; reason: string | null; cost: number; ramps: Ramps } | null = null;
let railSent = "";
// 道路を引いたときの踏切と路線の上限への響きの、中核の答え。道路の直線が変わるたびに Worker に問い合わせ、
// 答えを待つあいだは次を送らない。街が変わったときと道具を変えたときは捨てる
const roadProbe = new RoadProbeGate();
// 最後に問い合わせた tick。カーソルが動かなくても、街の数字が届いたときに円の中の数と、消える建物を問い合わせ直す
let probeAskedTick = 0;
let money = 0;
// 空き区画がない状態が続いた長さは、Worker の tick で数える（描画は背景のタブで止まる）
let lotShortageSince: LotShortageSince = [];
let roadStart: Tile | null = null;
// 送った道路と線路の、続きの始点。断られたら、宙に浮いた終点から続けないよう、もとの始点に戻す
const chained = new Map<number, { start: Tile; end: Tile }>();
let roadIndex: RoadIndex = EMPTY_ROAD_INDEX;
const touchScreen = window.matchMedia("(pointer: coarse)");
const roadSnapRadius = () => snapRadius(camera.zoom, touchScreen.matches);
/** 道路を引けるかを押す前に見る、手元のチャンクの土地。 */
const landAt: LandAt = ({ x, y }) => {
  const cx = Math.floor(x / CHUNK_SIDE);
  const cy = Math.floor(y / CHUNK_SIDE);
  const chunk = store.get(cx, cy);
  if (chunk === undefined) {
    return null;
  }
  const tile = chunk.tiles[(y - cy * CHUNK_SIDE) * CHUNK_SIDE + (x - cx * CHUNK_SIDE)] ?? 0;
  return { owned: chunk.owned, water: (tile & TILE_WATER) !== 0 };
};
/** 手元のチャンクの、マスのバイト。届いていないマスは null。 */
const tileByteAt = ({ x, y }: Tile): number | null => {
  const cx = Math.floor(x / CHUNK_SIDE);
  const cy = Math.floor(y / CHUNK_SIDE);
  const tiles = store.get(cx, cy)?.tiles;
  return tiles?.[(y - cy * CHUNK_SIDE) * CHUNK_SIDE + (x - cx * CHUNK_SIDE)] ?? null;
};
const zoneGround: ZoneGround = {
  byteAt: tileByteAt,
  depthFrom: (road, toward) => zoneDepthFrom(roadIndex, road, toward),
  diagonalFront: (front) => diagonalFront(roadIndex, front),
};
/** 引きずった 2 つの角から、区画を塗る長方形を作る。Alt を押していなければ、すぐそばの道路の際まで伸ばす。 */
function zoneBox(zone: ZoneName, start: Tile, cursor: Tile): TileBox {
  const end = clampArea(start, cursor, MAX_ZONE_SIDE);
  const box = {
    min: { x: Math.min(start.x, end.x), y: Math.min(start.y, end.y) },
    max: { x: Math.max(start.x, end.x), y: Math.max(start.y, end.y) },
  };
  const code = ZONE_CODE[zone];
  return code === undefined || noSnap ? box : snapZoneToRoad(box, code, zoneGround, MAX_ZONE_SIDE);
}
/** 買ってあって、何も置かれていないマスか。最初の手順の手本を置く所に使う。 */
function isFreeTile(x: number, y: number): boolean {
  const cx = Math.floor(x / CHUNK_SIDE);
  const cy = Math.floor(y / CHUNK_SIDE);
  const chunk = store.get(cx, cy);
  if (chunk === undefined || !chunk.owned) {
    return false;
  }
  const tile = chunk.tiles[(y - cy * CHUNK_SIDE) * CHUNK_SIDE + (x - cx * CHUNK_SIDE)] ?? 0;
  return (
    (tile & (TILE_WATER | TILE_ROAD | TILE_BUILDING | (7 << TILE_ZONE_SHIFT))) === 0 &&
    !facilitySites.some((s) => x >= s.min.x && x <= s.max.x && y >= s.min.y && y <= s.max.y)
  );
}
// 最後に届いた道路の区間（chizu-wasm の road_segments）。種類を変える道具の見積もりに使う
let roadSegments: ArrayLike<number> = [];
// Alt を押しているあいだは、道路を近くの道路に吸い付けない
let noSnap = false;
// プレビューで最後に見せた道路。押したときは、これと同じ道路を送る
let shownRoad: {
  start: Tile | null;
  cursor: Tile;
  noSnap: boolean;
  from: Tile;
  to: Tile;
} | null = null;
let cursor: Tile | null = null;
// カーソルのワールド座標（マスの単位）。横断歩道の道具は、マスの中のどの腕に近いかで選ぶ
let cursorPoint: { x: number; y: number } | null = null;
// 交差点の、横断歩道を置ける腕。道路網が届くたびに作り直す
let crosswalks: CrosswalkArm[] = [];
// プレビューで最後に見せた横断歩道の腕。押したときは、これと同じ腕を送る
let shownCrosswalk: CrosswalkArm | null = null;
// 右折レーンのある腕と作れる腕。道路網が届くたびに作り直す
let turnLanes: TurnLaneArm[] = [];
// 右折レーンの道具のために届いた、腕ごとの待ちの段階。revision は道路網の版である
let turnLaneWaits: { revision: number; values: Uint8Array } | null = null;
let turnLaneCost = 0;
// プレビューで最後に見せた右折レーンの腕の番号
let shownTurnLane: number | null = null;
// 押し続けて地図を動かすキー
const panKeys = new PanKeys();
let pointer: {
  id: number;
  x: number;
  y: number;
  /** draw は、指で道路か線路を引いているあいだ。grip は、バスの停留所か路線の途中をつまんでいるあいだ。 */
  mode: "click" | "pan" | "area" | "draw" | "grip";
  /** 押した所から、指やマウスの揺れより大きく動いたか。 */
  dragged: boolean;
  /** 指で触れているか。 */
  touch: boolean;
  /** 押した所の、マスより細かい位置。 */
  startPoint: { x: number; y: number };
  start: Tile;
  /** 引きはじめる前に、押して選んであった始点。引かずにやめたら戻す。 */
  pickedStart: Tile | null;
} | null = null;

// 地図の上で最後に見た、ポインターの画面での位置と、そのときのカメラ
let hover: { x: number; y: number } | null = null;
let hoverCamera = "";
let hoverRadius = 0;
/** 地図に出している、バスの路線の途中をつまむ所の数。拡大率で変わる。 */
let shownHandles = 0;
/** ポインターを止めたまま地図のほうが動いたとき（キーでの移動や拡大）も、指しているマスと仮の表示を合わせる。 */
function followCursor(): void {
  if (tool.kind === "bus" && busHandles().length !== shownHandles) {
    updatePreview();
  }
  const key = `${camera.x},${camera.y},${camera.zoom}`;
  if (ghost !== null) {
    // 仮の表示は、指で地図を動かしても、仮に置いたマスに留める
    return;
  }
  if (pointer?.touch === true) {
    // 触れているあいだのマスは、指の動きのほうで選ぶ
    return;
  }
  if (hover === null || key === hoverCamera) {
    return;
  }
  hoverCamera = key;
  const radius = roadSnapRadius();
  const rescaled = radius !== hoverRadius;
  hoverRadius = radius;
  cursorPoint = camera.screenToWorld(hover.x, hover.y, viewport());
  const at = screenToTile(camera, hover.x, hover.y, viewport());
  // 寄せる範囲は倍率で変わるので、同じマスでも見せ直す
  const moved = cursor?.x !== at.x || cursor.y !== at.y;
  cursor = at;
  if (moved || rescaled || (tool.kind === "bus" && !samePlace(busStopAt(), busAsked))) {
    updatePreview();
  }
}

const tileAt = (event: PointerEvent): Tile => {
  const rect = mapCanvas.getBoundingClientRect();
  return screenToTile(camera, event.clientX - rect.left, event.clientY - rect.top, viewport());
};
const pointAt = (event: PointerEvent): { x: number; y: number } => {
  const rect = mapCanvas.getBoundingClientRect();
  return camera.screenToWorld(event.clientX - rect.left, event.clientY - rect.top, viewport());
};
const pressableCity = (): PressableCity => ({
  buildings: cityBuildings,
  facilities: cityFacilities,
  stations: railStations,
  roads: roadIndex,
});
/** 押したことにするマス。指で見るか取り壊すときは、細い道路や小さな建物を外しても、そばのものを選ぶ。 */
const pressTile = (event: PointerEvent): Tile =>
  event.pointerType === "touch" && (tool.kind === "none" || tool.kind === "bulldoze")
    ? fingerTile(
        pointAt(event),
        camera.zoom,
        pressableCity(),
        tool.kind === "bulldoze" ? cityTracks : [],
      )
    : tileAt(event);

// 道具の仮の表示と、道路の長さと費用の見積もりを書き直す
let shownSignal: Tile | null = null;
let shownStation: Tile | null = null;
const samePlace = (a: Tile | null, b: Tile | null): boolean => a?.x === b?.x && a?.y === b?.y;
/**
 * カーソルに近い交差点。変えられない交差点（置く道具なら、もう信号のある交差点）も選ぶ。
 * 外すと、その上を押したときに、となりの交差点を変えてしまう。
 */
function pickJunction(): Junction | null {
  return cursorPoint === null || cursor === null
    ? null
    : nearestTarget(junctions, cursorPoint, targetReach(camera.zoom, touchScreen.matches));
}
/** カーソルに近い駅。 */
function pickStation(): RailStation | null {
  return cursorPoint === null || cursor === null
    ? null
    : nearestTarget(railStations, cursorPoint, targetReach(camera.zoom, touchScreen.matches));
}

/** 範囲を引く道具で、押した所から引きずっているか。その場で押しただけのときと分ける。 */
const isDragging = () => pointer?.mode === "area" && pointer.dragged;
/**
 * 種類を変える道路の直線。押すだけなら、押した所に近い区間の全体にする。引きずっていれば、
 * 押した区間の上から引いた直線にする。その直線が道路を通らなければ、押した区間に戻す。
 */
function upgradeLine(): { from: Tile; to: Tile } | null {
  const at = pointer?.mode === "area" ? pointer.startPoint : cursorPoint;
  if (cursor === null || at === null || tool.kind !== "upgrade" || roadCosts === null) {
    return null;
  }
  const picked = segmentAt(roadSegments, at, targetReach(camera.zoom, touchScreen.matches));
  if (picked !== null && isDragging()) {
    const line = roadEndpoints(roadIndex, picked.near, cursor, noSnap, roadSnapRadius(), landAt);
    if (upgradePlan(roadSegments, roadCosts, tool.road, line.from, line.to).roads > 0) {
      return line;
    }
  }
  return picked;
}

/** 長く待たされる道の印の縁の太さと、バスの通る道の線の、半分の太さ（マス）と下限（ピクセル）。 */
const BUS_STREET_EDGE_PX = 4;
const BUS_ROUTE_HALF = 0.3;
const BUS_ROUTE_PX = 2;
/** バスの通る道の線の色。車が待たされる長さの段階で、交通の主題図と同じ色を使う。届くまでは灰色にする。 */
const WAITING_COLORS = [hex("#9aa0a6"), ...[0, 1, 2].map((i) => TRAFFIC_LEVELS[i]?.color)];

/** 道具がバス通りを引くか、バス通りに変えるものか。 */
const holdsBusStreet = () =>
  (tool.kind === "road" || tool.kind === "upgrade") && tool.road === "Bus";

/** カーソルに近い、右折レーンの道具で変えられる腕の番号。 */
function pickTurnLaneArm(on: boolean): number | null {
  return cursorPoint === null
    ? null
    : pickTurnLane(turnLanes, cursorPoint, on, targetReach(camera.zoom, touchScreen.matches));
}

/** 1 日の待ちの段階を使う道具を持っているか。 */
const usesDayWaiting = () => holdsBusStreet() || (tool.kind === "turn-lane" && tool.on);

/** 1 日の待ちの段階を問い合わせる。道具を選んだとき、道路網が変わったとき、街の時間が進んだときに呼ぶ。 */
function askDayWaiting(): void {
  waitingAskedTick = latestProbeTick;
  send({ kind: tool.kind === "turn-lane" ? "turn-lane-waits" : "day-waiting" });
}

/** バスの路線が通る区間。道路網、待ちの段階、路線のどれかが届き直したときだけ求め直す。 */
function busStreets(): BusStreetUse[] {
  const from = [roadSegments, dayWaiting, busNetwork] as const;
  if (busStreetsFrom === null || from.some((v, i) => v !== busStreetsFrom?.[i])) {
    busStreetsFrom = from;
    // 道路網が変わる前の答えは、区間の並びが合わないので使わない
    const values = dayWaiting?.revision === roadsRevision ? dayWaiting.values : [];
    busStreetsLast = busStreetUses(roadSegments, values, busNetwork.lines);
  }
  return busStreetsLast;
}

/** バス通りの使いどころを描く。バスの通る道に待ちの長さの色の線を引き、長く待たされる道を、押せる場所の青で囲む。 */
function drawBusStreets(geometry: Geometry): void {
  const uses = busStreets();
  for (const u of uses.filter((u) => u.helps)) {
    roadFootprint(geometry, u.from, u.to, HINT_FILL_COLOR, 0);
    footprintOutline(geometry, u.from, u.to, HINT_EDGE_COLOR, BUS_STREET_EDGE_PX);
  }
  // 引いて見ても線の色が枠に隠れないよう、線を枠より上に描く
  for (const u of uses) {
    const color = WAITING_COLORS[u.level] ?? HINT_EDGE_COLOR;
    geometry.segment(u.from, u.to, BUS_ROUTE_HALF, color, BUS_ROUTE_PX);
  }
  // test:wasm が読む
  mapCanvas.dataset.busStreets = `${uses.filter((u) => u.helps).length}/${uses.length}`;
}

/** 選んだ区間をバス通りにしたときの効き目を、通る路線の数と、移動の時間が縮むかの絵で示す。 */
function busStreetChips(segments: readonly { from: Tile; to: Tile }[]): Chip[] {
  const uses = busStreets().filter((u) =>
    segments.some((s) => samePlace(s.from, u.from) && samePlace(s.to, u.to)),
  );
  const lines = Math.max(0, ...uses.map((u) => u.lines));
  if (lines === 0) {
    return [{ icon: "i-bus", label: "バスが通らない", tone: "bad" }];
  }
  const chips: Chip[] = [{ icon: "i-bus", label: "路線", text: String(lines) }];
  if (uses.some((u) => u.level === 0)) {
    // 待ちの段階が届くまでは、効くとも効かないとも言わない
    return chips;
  }
  const helps = uses.some((u) => u.helps);
  return [
    ...chips,
    helps
      ? { icon: "i-clock", label: "待ち", text: "▼", tone: "good" }
      : { icon: "i-clock", label: "待ち", text: "±0", tone: "soft" },
  ];
}

/** 道路から少し外れても選ぶ、いちばん狭い距離（マス）。寄って見ると、道路はマスより太く見える。 */
const BUS_REACH_MIN = 0.5;

/** バスの道具で、押したらバス停にするマス。道路のそばなら道路に寄せる。駅の上は駅をそのまま停留所にする。 */
function busStopAt(): Tile | null {
  if (cursor === null || cursorPoint === null || nearestTarget(railStations, cursorPoint, 0)) {
    return cursor;
  }
  return segmentAt(roadSegments, cursorPoint, busReach())?.near ?? cursor;
}

const busReach = () => Math.max(BUS_REACH_MIN, targetReach(camera.zoom, touchScreen.matches));
/** これより引いていると、停留所をつままない（1 マスのピクセル）。どのマスに置くかも狙えない。 */
const GRIP_MIN_ZOOM = 2;
/** 区間の長さが、つまめる広さのこの倍より短ければ、途中をつまむ所を出さない。路線の上から地図を動かせる所を残す。 */
const HANDLE_GAP_REACHES = 6;

/** 路線の途中をつまむ所。 */
const busHandles = () =>
  insertHandles(openLines(busNetwork, busDraft), HANDLE_GAP_REACHES * busReach());

/** 駅とバス停の識別子の種類。chizu-wasm の decode_target と同じ。 */
const STATION_TARGET = 3;

/** 「見る」で `at` のマスを押したときに選ぶバス停。`at` は、指ではそばのものに寄せてある。 */
function pressedBusStop(at: Tile): (typeof busNetwork.stops)[number] | null {
  if (cursorPoint === null) {
    return null;
  }
  // 駅の丸はバス停の丸の上に描くので、駅の敷地の中では駅を選ぶ
  const under = { x: Math.floor(cursorPoint.x), y: Math.floor(cursorPoint.y) };
  if (siteAt(under, { ...pressableCity(), buildings: [], facilities: [] }) !== null) {
    return null;
  }
  const drawn = theme === "transit";
  const stats = new Map(drawn ? busStats?.stops.map((s) => [stationKey(s), s]) : []);
  return stopNear(busNetwork.stops, cursorPoint, {
    reach: targetReach(camera.zoom, touchScreen.matches),
    drawn: (stop) =>
      drawn ? Math.max(busStopRadius(stats.get(stationKey(stop))), BUS_STOP_PX / camera.zoom) : 0,
    site: siteAt(at, pressableCity()),
  });
}
/** いま縁取っているバス停のマス。 */
let shownStop: Tile | null = null;

/** 地図の位置 `point` でつまめる、バスの停留所か路線の途中。 */
const busGripAt = (point: { x: number; y: number }): BusGrip | null =>
  camera.zoom < GRIP_MIN_ZOOM
    ? null
    : pickBusGrip(busNetwork.lines, busHandles(), point, busReach());

type BusProbe = Extract<WorkerToMain, { kind: "bus-probe" }>;
/** 停留所を置けない理由の文。置けるなら null。 */
function busRefusal(p: BusProbe): string | null {
  const taken = busGrip?.taken.some((t) => t.x === p.atX && t.y === p.atY) ?? false;
  return p.reason ?? (taken ? TAKEN_REASON : null);
}

/** 停留所をつまみ始めるか、放す。つまんでいるかで答えが変わるので、前の答えは捨てる。 */
function holdBusGrip(grip: BusGrip | null): void {
  busGrip = grip;
  overBusTrash = false;
  busSent = "";
  busShown = null;
}

/** 捨てる所の中か。狙いやすいよう、まわりも少し含める。 */
function isOverBusTrash(event: PointerEvent): boolean {
  if (busTrash.hidden) {
    return false;
  }
  const r = busTrash.getBoundingClientRect();
  const slack = 12;
  return (
    event.clientX >= r.left - slack &&
    event.clientX <= r.right + slack &&
    event.clientY >= r.top - slack &&
    event.clientY <= r.bottom + slack
  );
}

/** つまんだものを離した。捨てる所なら路線から抜き、道路の上ならそこへ動かす。 */
function dropBusGrip(grip: BusGrip, at: Tile, trashed: boolean): void {
  const stop = busStopAt() ?? at;
  const p = busShown?.x === stop.x && busShown.y === stop.y ? busShown : null;
  const refusal = p === null ? null : busRefusal(p);
  const to = p === null ? stop : { x: p.atX, y: p.atY };
  holdBusGrip(null);
  if (trashed) {
    const command = trashCommand(grip);
    if (command === null) {
      refuseBusDrop("バスの停留所が 2 つ要る");
    } else {
      sendCommand(command);
    }
    return;
  }
  if (refusal !== null) {
    refuseBusDrop(refusal);
    return;
  }
  const command = dropCommand(grip, to);
  if (command !== null) {
    if (busDraft.first !== null && samePlace(busDraft.first, grip.at)) {
      busDraft = { ...busDraft, first: to };
    }
    sendCommand(command);
  }
}
function refuseBusDrop(reason: string): void {
  showToolMessage(reason);
  cursorTag.settle(reason);
}

/** 買った土地のチャンク。まだ届いていなければ空。 */
let ownedLand: Land = [];
const isOwned = (cx: number, cy: number) =>
  ownedLand.length === 0 ? null : ownedLand.some((c) => c.cx === cx && c.cy === cy);
const LAND_WAIT_COLOR = hex("#9aa0a6");
const chunkMin = (c: { cx: number; cy: number }): Tile => ({
  x: c.cx * CHUNK_SIDE,
  y: c.cy * CHUNK_SIDE,
});
const hasLandSlot = () => overview === null || overview.bought < overview.slots;
const canBuyLand = () => hasLandSlot() && money >= (overview?.chunkPrice ?? 0);

/** 土地の道具を持っていれば、買える土地に値札を付ける。持っていなければ外す。土地の並びを返す。 */
function showLandMarks(): { cx: number; cy: number }[] {
  const land = tool.kind === "buy" ? landBeside(ownedLand) : [];
  const half = CHUNK_SIDE / 2;
  const marks = land.map((c) => ({ x: chunkMin(c).x + half, y: chunkMin(c).y + half }));
  landMarks.update(overview === null ? [] : marks, {
    price: overview?.chunkPrice ?? 0,
    short: money < (overview?.chunkPrice ?? 0),
    waitsFor: hasLandSlot() ? null : (overview?.nextPopulation ?? 0),
  });
  return land;
}

/** 買える土地が 1 つも画面の中にないとき、買った土地とそのまわりが収まる所まで引く。 */
function frameLand(): void {
  const inset = { left: 16, right: 72, top: 96, bottom: 136 };
  const vp = viewport();
  const seen = landBeside(ownedLand).some((c) => {
    const p = camera.worldToScreen(
      chunkMin(c).x + CHUNK_SIDE / 2,
      chunkMin(c).y + CHUNK_SIDE / 2,
      vp,
    );
    return (
      p.x > inset.left &&
      p.x < vp.width - inset.right &&
      p.y > inset.top &&
      p.y < vp.height - inset.bottom
    );
  });
  if (seen || ownedLand.length === 0) {
    return;
  }
  const xs = ownedLand.map((c) => c.cx);
  const ys = ownedLand.map((c) => c.cy);
  camera.fit(
    {
      minX: (Math.min(...xs) - 1) * CHUNK_SIDE,
      minY: (Math.min(...ys) - 1) * CHUNK_SIDE,
      maxX: (Math.max(...xs) + 2) * CHUNK_SIDE,
      maxY: (Math.max(...ys) + 2) * CHUNK_SIDE,
    },
    vp,
    inset,
  );
}

function updatePreview(): void {
  let geometry: Geometry | null = null;
  let grippable = false;
  let info = "";
  let infoText = "";
  let tag = EMPTY_TAG;
  // 中核の答えを待つあいだは、説明の行を書き直さず、ちらつかせない
  let waiting = false;
  if (holdsBusStreet()) {
    geometry = new Geometry(cursor ?? { x: 0, y: 0 });
    drawBusStreets(geometry);
  }
  const land = showLandMarks();
  if (land.length > 0) {
    geometry = new Geometry(chunkMin(land[0] ?? { cx: 0, cy: 0 }));
    for (const c of land) {
      const min = chunkMin(c);
      const max = { x: min.x + CHUNK_SIDE, y: min.y + CHUNK_SIDE };
      const color = canBuyLand() ? HINT_EDGE_COLOR : LAND_WAIT_COLOR;
      geometry.outline(min.x, min.y, max.x, max.y, color, BUY_EDGE_PX, DASH_PX);
    }
  }
  if (tool.kind === "upgrade") {
    const line = upgradeLine();
    info =
      tool.road === "Bus"
        ? "青い枠の、バスが列に並んでいる道をバス通りにすると、バスが速くなる"
        : "道路を押すと、その区間の種類が変わる。なぞると続けて変わる";
    if (line !== null && roadCosts !== null) {
      const { from, to } = line;
      // 変わるのは直線が通る区間の全体なので、区間ごと塗る
      const plan = upgradePlan(roadSegments, roadCosts, tool.road, from, to);
      const short = plan.cost > 0 && plan.cost > money;
      geometry ??= new Geometry(from);
      if (isDragging()) {
        roadFootprint(geometry, from, to, PREVIEW_LINE_COLOR, MIN_PX);
      }
      for (const s of plan.segments) {
        roadPreview(geometry, s.from, s.to, tool.road, !short);
      }
      if (plan.segments.length > 0) {
        info = `区間 ${plan.segments.length} 本・費用 ${plan.cost.toLocaleString("ja-JP")}`;
        const probe = askRoadProbe(upgradeRoadCommand(tool.road, from, to));
        info += roadProbeSuffix(probe);
        tag = {
          refused: short ? "所持金が足りない" : null,
          chips: [costChip(plan.cost, money), ...crossingChips(probe)],
        };
        if (tool.road === "Bus") {
          tag.chips.push(...busStreetChips(plan.segments));
        }
      } else {
        info =
          plan.roads === 0
            ? "変えられる道路がない（高速道路は変えない）"
            : "道路はもうその種類になっている";
      }
      mapCanvas.dataset.previewCost = String(plan.cost);
    }
  } else if (tool.kind === "rail" && cursor !== null) {
    const from = roadStart ?? cursor;
    const to = roadStart === null ? cursor : snapToEightDirections(roadStart, cursor);
    geometry = new Geometry(from);
    if (roadStart === null) {
      info = toolHint(tool, touchScreen.matches);
    } else if (to.x !== from.x || to.y !== from.y) {
      const key = requestRailProbe(from, to, tool.high);
      const answer = railShown?.key === key ? railShown : null;
      const ramps = answer?.ramps ?? ([0, 0] as const);
      waiting = answer === null;
      // 答えが届くまでは、引けるものとして示す
      const ok = answer === null || answer.reason === null;
      const length = Math.max(Math.abs(to.x - from.x), Math.abs(to.y - from.y));
      roadFootprint(geometry, from, to, ok ? RAIL_PREVIEW_COLOR : PREVIEW_BAD_COLOR, 0);
      footprintOutline(
        geometry,
        from,
        to,
        ok ? PREVIEW_OK_EDGE_COLOR : PREVIEW_BAD_EDGE_COLOR,
        AREA_EDGE_PX,
        ok ? 0 : DASH_PX,
      );
      railHeightMarks(geometry, from, to, ramps, tool.high);
      if (!rampsFit(from, to, ramps)) {
        // 坂に要る長さまでの枠を見せて、どこまで引けばよいかを示す
        const reach = rampReach(from, to, ramps);
        footprintOutline(geometry, from, reach, HINT_EDGE_COLOR, AREA_EDGE_PX, DASH_PX);
        railHeightMarks(geometry, from, reach, ramps, tool.high, HINT_EDGE_COLOR);
      }
      const cost =
        answer === null || answer.cost === 0 ? "" : `・費用 ${answer.cost.toLocaleString("ja-JP")}`;
      info =
        answer?.reason == null
          ? `長さ ${length} マス${cost}`
          : `引けない：${answer.reason}・長さ ${length} マス${cost}`;
      tag = {
        refused: answer?.reason ?? null,
        chips: answer === null || answer.cost === 0 ? [] : [costChip(answer.cost, money)],
      };
      // test:wasm が読む
      mapCanvas.dataset.railPlaceable = String(ok);
      mapCanvas.dataset.railRamps = ramps.join(",");
      mapCanvas.dataset.previewCost = String(answer?.cost ?? 0);
    }
    if (roadStart !== null && info === "") {
      info = "終点を押す";
    }
    geometry.square(from, ROAD_VISUAL_HALF, PREVIEW_OK_COLOR, MIN_PX);
  } else if (tool.kind === "line") {
    const g = new Geometry(railStations[0]?.min ?? { x: 0, y: 0 });
    geometry = g;
    const target = extendTarget(lineDraft, railLines) ?? insertTarget(lineDraft, railLines);
    // 延ばしている路線の駅は、路線の色で縁取る。最初に押した駅は濃く、指している駅は薄く塗る
    const box = (st: RailStation, fill: Color, edge: Color) => {
      g.rect(st.min, st.max, fill);
      g.outline(st.min.x, st.min.y, st.max.x + 1, st.max.y + 1, edge, AREA_EDGE_PX);
    };
    const same = (a: Tile, b: Tile) => a.x === b.x && a.y === b.y;
    if (target !== null) {
      const edge = hex(lineColorCode(target.index));
      for (const s of railStations) {
        if (target.stations.some((t) => same(t, s.min))) {
          box(s, hex(lineColorCode(target.index), 0.25), edge);
        }
      }
    }
    const first = lineDraft.first;
    for (const s of railStations) {
      // 次に押せる駅を縁取る。延ばしている路線の駅は、上で路線の色にしてある
      if (target === null || !target.stations.some((t) => same(t, s.min))) {
        g.outline(s.min.x, s.min.y, s.max.x + 1, s.max.y + 1, HINT_EDGE_COLOR, AREA_EDGE_PX);
      }
      if (first !== null && same(first, s.min)) {
        box(s, PREVIEW_OK_COLOR, PREVIEW_OK_EDGE_COLOR);
      }
    }
    const hovered = pickStation();
    shownStation = hovered?.min ?? null;
    if (hovered !== null && !(first !== null && same(first, hovered.min))) {
      box(hovered, HINT_FILL_COLOR, HINT_EDGE_COLOR);
    }
    info =
      railStations.length === 0
        ? "駅がない。先に「公共交通」から駅を置く"
        : lineToolHint(lineDraft, stationLabel, (line) => lineName(line.index));
  } else if (tool.kind === "bus") {
    const at = busStopAt();
    busAsked = at;
    const key = at === null ? "" : `${at.x},${at.y}`;
    if (at !== null && key !== busSent) {
      busSent = key;
      const moving = busGrip?.kind === "move" ? busGrip.stop : null;
      const ref = moving === null ? [] : [moving.index, moving.generation];
      send({ kind: "probe-bus", x: at.x, y: at.y, moving: ref });
    }
    // 次のマスの答えが届くまでは、前の答えを出したままにして、印をちらつかせない
    const p = cursor === null ? null : busShown;
    const reason = p === null ? null : busRefusal(p);
    const handles = busHandles();
    shownHandles = handles.length;
    const stationDoors = railStations.map((s) => s.doors);
    const next = p === null ? null : { at: { x: p.atX, y: p.atY }, ok: reason === null };
    geometry =
      busGrip === null
        ? busPreview(busNetwork, busDraft, next, stationDoors, handles)
        : gripPreview(busNetwork, busGrip, overBusTrash ? null : next, stationDoors);
    if (p !== null && !overBusTrash) {
      tag = { refused: reason, chips: p.cost > 0 ? [costChip(p.cost, money)] : [] };
    }
    if (busGrip === null && cursorPoint !== null && !touchScreen.matches) {
      grippable = busGripAt(cursorPoint) !== null;
    }
    mapCanvas.dataset.busAt = next?.ok === true ? `${next.at.x},${next.at.y}` : "";
  } else if (tool.kind === "road" && cursor !== null) {
    const { from, to } = roadEndpoints(
      roadIndex,
      roadStart,
      cursor,
      noSnap,
      roadSnapRadius(),
      landAt,
    );
    shownRoad = { start: roadStart, cursor, noSnap, from, to };
    geometry ??= new Geometry(from);
    // 置いたあとの道路と同じく、通るマスをマスいっぱいに塗る
    if (roadStart !== null && roadCosts !== null) {
      const cost = roadCost(roadCosts, tool.road, from, to);
      const length = Math.max(Math.abs(to.x - from.x), Math.abs(to.y - from.y));
      const refused = landRefusal(landAt, from, to) ?? (cost > money ? "所持金が足りない" : null);
      roadPreview(geometry, from, to, tool.road, refused === null);
      info = `${refused === null ? "" : `引けない：${refused}・`}長さ ${length} マス・費用 ${cost.toLocaleString("ja-JP")}`;
      // test:wasm が読む
      mapCanvas.dataset.roadPlaceable = String(refused === null);
      if (length > 0) {
        tag = { refused, chips: [costChip(cost, money)] };
      }
      if (refused === null && isDisconnected(roadIndex, from, to)) {
        info += `・${DISCONNECTED_NOTICE}`;
        // 引けるが、電気も水道も届かない
        if (length > 0) {
          tag.chips.push({ icon: "i-bolt", label: "つながらない", tone: "bad" });
        }
      }
      const probe = askRoadProbe(buildRoadCommand(tool.road, from, to));
      info += roadProbeSuffix(probe);
      if (length > 0) {
        tag.chips.push(...crossingChips(probe));
      }
      mapCanvas.dataset.previewCost = String(cost);
    }
    geometry.square(from, ROAD_VISUAL_HALF, PREVIEW_OK_COLOR, MIN_PX);
  } else if ((tool.kind === "bulldoze" || tool.kind === "zone") && cursor !== null) {
    // 指で押しているだけなら、囲まずに、選んだ 1 つだけを見せる
    const pressing = pointer?.touch === true && !pointer.dragged && tool.kind === "bulldoze";
    const start = pointer?.mode === "area" && !pressing ? pointer.start : cursor;
    geometry = new Geometry(start);
    const area = tool.kind === "zone" ? zoneArea(tool.zone) : null;
    const { min, max } =
      tool.kind === "zone"
        ? zoneBox(tool.zone, start, cursor)
        : {
            min: { x: Math.min(start.x, cursor.x), y: Math.min(start.y, cursor.y) },
            max: { x: Math.max(start.x, cursor.x), y: Math.max(start.y, cursor.y) },
          };
    if (tool.kind === "bulldoze") {
      // 実際に消える区間、施設、建物を、範囲より先に（下に）塗る
      const key = requestBulldozePreview(min, max);
      const preview = bulldozeShown?.key === key ? bulldozeShown.preview : null;
      waiting = preview === null;
      if (preview !== null) {
        for (const t of removedRoadTiles(preview)) {
          geometry.square(t, ROAD_VISUAL_HALF, BULLDOZE_REACH_FILL_COLOR, MIN_PX);
        }
        for (const t of removedRailTiles(preview)) {
          geometry.square(t, ROAD_VISUAL_HALF, BULLDOZE_REACH_FILL_COLOR, MIN_PX);
        }
        for (const b of [...preview.buildings, ...preview.facilities, ...preview.stations]) {
          geometry.rect(b.min, b.max, BULLDOZE_REACH_FILL_COLOR);
          geometry.outline(
            b.min.x,
            b.min.y,
            b.max.x + 1,
            b.max.y + 1,
            BULLDOZE_EDGE_COLOR,
            AREA_EDGE_PX,
          );
        }
        for (const s of preview.segments) {
          footprintOutline(geometry, s.from, s.to, BULLDOZE_EDGE_COLOR, AREA_EDGE_PX);
        }
        infoText = bulldozeSummary(preview);
        tag = {
          refused: null,
          chips: lossChips([
            ["i-road", preview.roadTiles],
            ["i-rail", preview.railTiles],
            ["i-office", preview.buildings.length, "建物"],
            ["i-service", preview.facilities.length + preview.stations.length, "施設"],
            ["i-people", preview.displacedHouseholds, "世帯"],
          ]),
        };
        // test:wasm が読む
        mapCanvas.dataset.bulldozeRoadTiles = String(preview.roadTiles);
        mapCanvas.dataset.bulldozeBuildings = String(preview.buildings.length);
        mapCanvas.dataset.bulldozeFacilities = String(preview.facilities.length);
        mapCanvas.dataset.bulldozeHouseholds = String(preview.displacedHouseholds);
        mapCanvas.dataset.bulldozeSegments = String(preview.segments.length);
        mapCanvas.dataset.bulldozeRailTiles = String(preview.railTiles);
        mapCanvas.dataset.bulldozeStations = String(preview.stations.length);
      } else {
        for (const k of [
          "RoadTiles",
          "Buildings",
          "Facilities",
          "Households",
          "Segments",
          "RailTiles",
          "Stations",
        ]) {
          delete mapCanvas.dataset[`bulldoze${k}`];
        }
      }
    }
    const code = tool.kind === "zone" ? ZONE_CODE[tool.zone] : undefined;
    if (area !== null && code !== undefined) {
      // 範囲の全体は灰色にし、実際に塗れるマスだけを区画の色で塗る
      const runs = paintableRuns({ min, max }, code, zoneGround);
      geometry.rect(min, max, UNPAINTABLE_COLOR);
      let tiles = 0;
      for (const run of runs) {
        geometry.rect(run.min, run.max, area.fill);
        tiles += run.max.x - run.min.x + 1;
      }
      // test:wasm が読む
      mapCanvas.dataset.previewZoneTiles = String(tiles);
    } else {
      geometry.rect(min, max, area?.fill ?? BULLDOZE_FILL_COLOR);
    }
    geometry.outline(
      min.x,
      min.y,
      max.x + 1,
      max.y + 1,
      area?.edge ?? BULLDOZE_EDGE_COLOR,
      AREA_EDGE_PX,
    );
  } else if (tool.kind === "service" && cursor !== null && services !== null) {
    const info = services[tool.service];
    const spot = serviceSpot(tool.service, cursor);
    const { at } = spot;
    requestProbe(tool.service, at);
    const choice = serviceChoice(tool.service, spot);
    const { min, max } = serviceFootprint(at, choice.rotation, info.width, info.depth);
    ghostSite = ghost === null ? null : { min, max, placeable: choice.placeable };
    geometry = new Geometry(min);
    const base = facilityCircleColor(serviceCode(tool.service));
    const color: Color = choice.placeable ? [base[0], base[1], base[2], 0.7] : PREVIEW_BAD_COLOR;
    const parking = isParking(tool.service);
    if (parking) {
      // 借りる世帯を探す範囲を、施設の丸の色の円で見せる。間口のマスの真ん中から測る
      geometry.circle(
        at.x + 0.5,
        at.y + 0.5,
        SHARED_LOT_RADIUS,
        [base[0], base[1], base[2], PARKING_RANGE_FILL_ALPHA],
        [base[0], base[1], base[2], 1],
        AREA_EDGE_PX,
      );
    }
    if (isPark(tool.service)) {
      // 緑の届く範囲を、敷地の真ん中から描く
      geometry.circle(
        (min.x + max.x + 1) / 2,
        (min.y + max.y + 1) / 2,
        PARK_RADIUS[tool.service],
        [base[0], base[1], base[2], PARKING_RANGE_FILL_ALPHA],
        [base[0], base[1], base[2], 1],
        AREA_EDGE_PX,
      );
    }
    // 駅は、中核が乗る駅を探す物差し（家の正面から駅の出入口まで）と同じ出入口から円を描く。出入口は中核の答えから受ける
    let station: { households: number; carless: number; doors: Tile[] } | null = null;
    if (tool.service === "Station") {
      const fresh = probe?.service === tool.service && probe.x === at.x && probe.y === at.y;
      station = fresh ? parseStationProbe(probe?.doors[choice.rotation]) : null;
      if (station !== null) {
        geometry.reach(
          station.doors.map((d) => ({ ...tileCenter(d), radius: STATION_WALK_RADIUS })),
          [base[0], base[1], base[2], PARKING_RANGE_FILL_ALPHA],
          [base[0], base[1], base[2], 1],
          AREA_EDGE_PX,
        );
      }
    }
    geometry.rect(min, max, color);
    const siteFresh = probe?.service === tool.service && probe.x === at.x && probe.y === at.y;
    const site = siteFresh ? parseServiceSite(probe?.sites[choice.rotation]) : null;
    // 置くと消える建物と、置けない理由になったマスを、敷地の上に重ねて示す
    for (const b of site?.buildings ?? []) {
      geometry.rect(b.min, b.max, BULLDOZE_REACH_FILL_COLOR);
      geometry.outline(
        b.min.x,
        b.min.y,
        b.max.x + 1,
        b.max.y + 1,
        BULLDOZE_EDGE_COLOR,
        AREA_EDGE_PX,
      );
    }
    for (const t of site?.blocked ?? []) {
      geometry.rect(t, t, BULLDOZE_REACH_FILL_COLOR);
      geometry.outline(t.x, t.y, t.x + 1, t.y + 1, PREVIEW_BAD_EDGE_COLOR, AREA_EDGE_PX);
    }
    if (station !== null) {
      stationDoorMarks(geometry, min, max, station.doors);
    }
    // test:wasm が読む
    mapCanvas.dataset.serviceBlocked = String(site?.blocked.length ?? "");
    mapCanvas.dataset.serviceDemolishes = String(site?.buildings.length ?? "");
    const chips: Chip[] = [costChip(info.cost, money)];
    let cost = `費用 ${info.cost.toLocaleString("ja-JP")}${ghost === null ? "・R で回す" : ""}`;
    if (tool.service === "Station") {
      const near = station === null ? "" : `・${householdsText(station)}`;
      if (station !== null) {
        chips.push({
          icon: "i-people",
          label: "近くの世帯",
          text: station.households.toLocaleString("ja-JP"),
        });
      }
      cost = `徒歩圏 ${STATION_WALK_RADIUS} マス${near}・${cost}`;
      // test:wasm が読む
      mapCanvas.dataset.stationCatchment =
        station === null ? "" : `${station.households},${station.carless}`;
      mapCanvas.dataset.stationDoors =
        station === null ? "" : station.doors.map((d) => `${d.x},${d.y}`).join(" ");
    }
    if (isPark(tool.service)) {
      cost = `${parkRangeNote(tool.service)}・${cost}`;
      chips.push({ icon: "i-face-good", label: "幸福度", text: "▲", tone: "good" });
    }
    const earnings = landmarkEarnings(tool.service);
    if (earnings !== null) {
      cost = `${earningsNote(earnings)}・${cost}`;
      chips.push({ icon: earnings.icon, label: earnings.label, text: `×${earnings.times}` });
    }
    if (info.people > 0) {
      cost = `${publicReachNote(info)}・${cost}`;
      chips.push({
        icon: "i-people",
        label: "受け持つ人",
        text: info.people.toLocaleString("ja-JP"),
      });
    }
    if (parking) {
      const fresh = probe?.service === tool.service && probe.x === at.x && probe.y === at.y;
      const carless = fresh && probe !== null ? probe.carless : null;
      cost = `${parkingRangeNote(carless, info.spaces)}・${cost}`;
      chips.push({ icon: "i-parking", text: `${info.spaces.toLocaleString("ja-JP")} 台` });
      if (carless !== null) {
        // 円の中の、車を持てない世帯。いなければ、ここに置いても効かない
        chips.push({
          icon: "i-car",
          label: "車のない世帯",
          text: carless.toLocaleString("ja-JP"),
          tone: carless > 0 ? "good" : "soft",
        });
      }
      // test:wasm が読む
      mapCanvas.dataset.parkingCarless = String(carless ?? "");
    }
    const demolishes = site === null ? "" : demolishText(site);
    if (choice.placeable && demolishes !== "") {
      cost = `${demolishes}・${cost}`;
    }
    chips.push(
      ...lossChips([
        ["i-office", site?.buildings.length ?? 0, "建物"],
        ["i-people", site?.displacedHouseholds ?? 0, "世帯"],
      ]),
    );
    if (ghost === null) {
      chips.push({ icon: "i-rotate", label: "回す", text: "R", tone: "soft" });
    }
    // 答えが届くまでは、断らない
    tag = { refused: siteFresh && !choice.placeable ? choice.reason : null, chips };
    infoText = choice.placeable ? cost : `置けない：${choice.reason}・${cost}`;
    // test:wasm が読む
    mapCanvas.dataset.serviceRotation = String(choice.rotation);
    mapCanvas.dataset.servicePlaceable = String(choice.placeable);
  } else if (tool.kind === "crosswalk") {
    // 変えられる腕に印を付け、カーソルに近い腕を大きく示す
    const on = tool.on;
    const candidates = crosswalks.filter((arm) => arm.removed === on);
    geometry = new Geometry(candidates[0] ?? { x: 0, y: 0 });
    for (const arm of candidates) {
      geometry.dot(arm.cx, arm.cy, CROSSWALK_HALF, PREVIEW_OK_COLOR, MIN_PX);
    }
    shownCrosswalk = cursorPoint === null ? null : pickCrosswalk(crosswalks, cursorPoint, on);
    if (shownCrosswalk !== null) {
      const { cx, cy } = shownCrosswalk;
      geometry.dot(cx, cy, CROSSWALK_PICKED_HALF, PREVIEW_OK_EDGE_COLOR, MIN_PX);
    }
    info = on
      ? candidates.length === 0
        ? "外した横断歩道がない"
        : "印を押して戻す。歩く人は近道し、曲がる車は待つ"
      : candidates.length === 0
        ? "横断歩道のある交差点がない"
        : "印を押して外す。曲がる車は止まらず、歩く人は回り道する";
  } else if (tool.kind === "turn-lane") {
    // 変えられる腕に、停止線の手前の帯を引く。足す道具では、車が長く待たされる腕に色を付け、足すと効く所を見せる
    const { on } = tool;
    const waits = turnLaneWaits?.revision === roadsRevision ? turnLaneWaits.values : null;
    const level = (i: number) => waits?.[i] ?? 0;
    const targets = turnLanes.flatMap((arm, i) => (arm.built === on ? [] : [{ arm, i }]));
    // 待たされる腕の帯が、ほかの腕の帯に隠れないようにする
    targets.sort((p, q) => level(p.i) - level(q.i));
    geometry = new Geometry(targets[0]?.arm ?? { x: 0, y: 0 });
    shownTurnLane = pickTurnLaneArm(on);
    for (const { arm, i } of targets) {
      // 足しても効かない腕は、目を引かない細い灰色にする
      const plain = on && level(i) < 2;
      const color = plain ? WAITING_COLORS[0] : on ? WAITING_COLORS[level(i)] : undefined;
      const edge = i === shownTurnLane ? PICKED_EDGE_COLOR : null;
      turnLaneMark(geometry, arm, color ?? HINT_EDGE_COLOR, edge, plain);
    }
    if (shownTurnLane !== null) {
      const helps = level(shownTurnLane);
      const chips: Chip[] = on ? [costChip(turnLaneCost, money)] : [];
      if (on && helps > 0) {
        // 待たされない腕に足しても、移動は速くならない
        chips.push(
          helps > 1
            ? { icon: "i-clock", text: "▼", tone: "good" }
            : { icon: "i-clock", text: "±0", tone: "soft" },
        );
      }
      tag = { refused: null, chips };
    }
    // test:wasm が読む
    mapCanvas.dataset.turnLaneTargets = String(targets.length);
    info = on
      ? targets.length === 0
        ? "右折レーンを足せる所がない"
        : `車が長く待つ所に色が付く。押して足す・費用 ${turnLaneCost.toLocaleString("ja-JP")}`
      : targets.length === 0
        ? "右折レーンがない"
        : "印を押して外す。費用は戻らない";
  } else if (tool.kind === "signal") {
    // 押せる交差点に印を付け、カーソルに近い交差点を大きく示す
    const { on } = tool;
    const targets = junctions.filter((j) => j.lit !== on);
    geometry = new Geometry(targets[0]?.min ?? { x: 0, y: 0 });
    for (const { min } of targets) {
      geometry.square(min, TARGET_HALF, HINT_EDGE_COLOR, TARGET_PX);
      geometry.square(min, TARGET_HOLE_HALF, TARGET_HOLE_COLOR, TARGET_HOLE_PX);
    }
    const picked = pickJunction();
    shownSignal = picked?.min ?? null;
    if (picked !== null && picked.lit !== on) {
      geometry.square(picked.min, TARGET_PICKED_HALF, HINT_EDGE_COLOR, TARGET_PICKED_PX);
    }
    // test:wasm が読む
    mapCanvas.dataset.signalTargets = String(targets.length);
    info = on
      ? targets.length === 0
        ? "信号を置ける交差点がない。道路が 3 本以上集まる所に置ける"
        : "印の交差点を押して信号を置く"
      : targets.length === 0
        ? "信号のある交差点がない"
        : "印の交差点を押して信号を外す";
  } else if (tool.kind === "buy" && cursor !== null) {
    const c = buyChunkCommand(cursor);
    if (c.kind === "BuyChunk") {
      const min = chunkMin(c);
      const offer = landOffer(isOwned, c, overview, money);
      // 買ってある土地は、断る印も買う印も付けない
      if (offer.state !== "owned") {
        const ok = offer.state === "ok";
        geometry ??= new Geometry(min);
        geometry.rect(
          min,
          { x: min.x + CHUNK_SIDE - 1, y: min.y + CHUNK_SIDE - 1 },
          ok ? HINT_FILL_COLOR : PREVIEW_BAD_COLOR,
        );
        geometry.outline(
          min.x,
          min.y,
          min.x + CHUNK_SIDE,
          min.y + CHUNK_SIDE,
          ok ? HINT_EDGE_COLOR : PREVIEW_BAD_EDGE_COLOR,
          BUY_EDGE_PX,
          DASH_PX,
        );
      }
      info = offer.text;
      if (offer.state !== "owned" && overview !== null) {
        tag = {
          refused: offer.state === "denied" ? offer.text.replace("買えない：", "") : null,
          chips: [
            costChip(overview.chunkPrice, money),
            {
              icon: "i-land",
              label: "あと",
              text: (overview.slots - overview.bought).toLocaleString("ja-JP"),
              tone: "soft",
            },
          ],
        };
      }
    }
  }
  let pressable: TileBox | null = null;
  if (tool.kind === "none" && cursor !== null && pointer?.mode !== "pan") {
    const stop = pressedBusStop(cursor);
    shownStop = stop?.at ?? null;
    pressable =
      stop === null ? pressableAt(cursor, pressableCity()) : { min: stop.at, max: stop.at };
    if (pressable !== null) {
      // 押せるものを薄く縁取り、押しているあいだは濃くする
      const { min, max } = pressable;
      const pressed = pointer?.mode === "click";
      geometry = new Geometry(min);
      geometry.rect(min, max, pressed ? PRESS_FILL_COLOR : HINT_FILL_COLOR);
      geometry.outline(min.x, min.y, max.x + 1, max.y + 1, HINT_EDGE_COLOR, AREA_EDGE_PX);
    }
  }
  mapCanvas.toggleAttribute("data-pressable", pressable !== null);
  mapCanvas.toggleAttribute("data-grippable", grippable);
  document.body.toggleAttribute("data-bus-grip", busGrip !== null);
  busTrash.hidden = busGrip === null || busGrip.kind !== "move";
  busTrash.toggleAttribute("data-over", overBusTrash);
  busTrash.toggleAttribute("data-refused", busGrip?.kind === "move" && !busGrip.removable);
  mapCanvas.toggleAttribute("data-panning", pointer?.mode === "pan");
  renderer?.roads.setPreview(geometry);
  if (!waiting) {
    // 使い方の文は札に出ないので、いつも見せる
    const estimate = infoText || info;
    showToolInfo(
      estimate || toolHint(tool, touchScreen.matches),
      estimate === "" ? EMPTY_TAG : tag,
    );
  }
  cursorTag.show(tag);
}

/** 道具の説明の行を書く。札が絵と数で見せているものは、読み上げにだけ残す。 */
function showToolInfo(text: string, tag: CursorTag): void {
  const seen = visiblePart(text, tag);
  const rest = text.startsWith(seen) ? text.slice(seen.length) : `・${text}`;
  if (toolInfo.textContent === seen + rest && toolInfo.dataset.seen === seen) {
    return;
  }
  toolInfo.dataset.seen = seen;
  const quiet = document.createElement("span");
  quiet.className = "quiet";
  quiet.textContent = rest;
  toolInfo.replaceChildren(seen, ...(rest === "" ? [] : [quiet]));
}

/** 買った土地や値段、所持金が変わったら、土地の道具の文と枠を書き直す。 */
function refreshLandOffer(): void {
  if (tool.kind === "buy") {
    updatePreview();
  }
}

/**
 * 押した位置の道路の始点と終点。プレビューで最後に見せた道路と同じ条件ならそれをそのまま使い、
 * 道路網が届いて索引が変わっていても、プレビューと違う道路を送らない。
 */
function roadAt(at: Tile): { from: Tile; to: Tile } {
  const shown = shownRoad;
  if (
    shown !== null &&
    shown.noSnap === noSnap &&
    shown.cursor.x === at.x &&
    shown.cursor.y === at.y &&
    shown.start?.x === roadStart?.x &&
    shown.start?.y === roadStart?.y
  ) {
    return shown;
  }
  return roadEndpoints(roadIndex, roadStart, at, noSnap, roadSnapRadius(), landAt);
}

/** 同じマスへの問い合わせを、これだけの tick が空くまで繰り返さない（移住を見る間隔と同じ）。 */
const PROBE_REFRESH_TICKS = 60;
let latestProbeTick = 0;
let bulldozeAskedTick = 0;
let railAskedTick = 0;

/** 街の数字が届いたとき、道具が同じマスに出していた数と消えるものを、間隔を空けて問い合わせ直す。 */
function refreshProbe(tick: number): void {
  latestProbeTick = tick;
  // 取り壊す範囲は、街が動くと消えるものが変わるので、間隔を空けて問い合わせ直す
  if (
    tool.kind === "bulldoze" &&
    cursor !== null &&
    tick - bulldozeAskedTick >= PROBE_REFRESH_TICKS
  ) {
    bulldozeAskedTick = tick;
    bulldozeSent = "";
    updatePreview();
  }
  // 線路の見積もりは、所持金が動くと「お金が足りない」かどうかが変わるので、同じ直線でも間隔を空けて問い直す
  if (tool.kind === "rail" && tick - railAskedTick >= PROBE_REFRESH_TICKS) {
    railAskedTick = tick;
    railSent = "";
    updatePreview();
  }
  // 取り消しで tick が戻ることがあるので、差の大きさで見る
  if (usesDayWaiting() && Math.abs(tick - waitingAskedTick) >= PROBE_REFRESH_TICKS) {
    askDayWaiting();
  }
  if (tool.kind === "service" && cursor !== null) {
    if (tick - probeAskedTick >= PROBE_REFRESH_TICKS) {
      probeSent = "";
      updatePreview();
    }
  }
}

/** 範囲を取り壊したときに消えるものを問い合わせる。範囲の印を返す。答えを待っているあいだは、答えが届いてから最新の範囲を送る。 */
function requestBulldozePreview(min: Tile, max: Tile): string {
  const key = `${min.x},${min.y},${max.x},${max.y}`;
  if (key !== bulldozeSent && !bulldozeWaiting) {
    bulldozeSent = key;
    bulldozeWaiting = true;
    send({ kind: "bulldoze-preview", x0: min.x, y0: min.y, x1: max.x, y1: max.y });
  }
  return key;
}

/**
 * 道路のコマンドが作る踏切と、それで下がる路線の本数の上限の見積もり。路線がなければ null。
 * 直線の端が変わるたびに、状態を変えずに Worker へ問い合わせる。答えが届くまでは出さない。
 */
function askRoadProbe(command: CommandMessage): RoadProbe | null {
  if (railLines.length === 0) {
    delete mapCanvas.dataset.roadCrossings;
    delete mapCanvas.dataset.roadLowered;
    return null;
  }
  const key = roadProbe.keyOf(command);
  if (roadProbe.shouldSend(key)) {
    send({ kind: "probe-road", key, command });
  }
  const probe = roadProbe.answer(key);
  // test:wasm が読む
  mapCanvas.dataset.roadCrossings = String(probe?.crossings ?? 0);
  mapCanvas.dataset.roadLowered = (probe?.lowered ?? [])
    .map((l) => `${l.index}.${l.generation}:${l.before}>${l.after}`)
    .join(",");
  return probe;
}

/** 踏切の見積もりの文。先頭に「・」を付け、踏切ができなければ空にする。 */
function roadProbeSuffix(probe: RoadProbe | null): string {
  const text = roadProbeText(probe);
  return text === "" ? "" : `・${text}`;
}

const railKey = (x0: number, y0: number, x1: number, y1: number, high: boolean) =>
  `${x0},${y0},${x1},${y1},${high}`;

/** 線路を引けるかを問い合わせる。直線の印を返す。同じ直線は問い合わせ直さない。 */
function requestRailProbe(from: Tile, to: Tile, high: boolean): string {
  const key = railKey(from.x, from.y, to.x, to.y, high);
  if (key !== railSent) {
    railSent = key;
    send({ kind: "probe-rail", x0: from.x, y0: from.y, x1: to.x, y1: to.y, high });
  }
  return key;
}

function requestProbe(service: ServiceName, at: Tile): void {
  const key = `${service},${at.x},${at.y}`;
  if (key !== probeSent && !probeWaiting) {
    probeSent = key;
    probeWaiting = true;
    probeAskedTick = latestProbeTick;
    send({ kind: "probe-service", service, x: at.x, y: at.y });
  }
}

/** 街が変わったので、施設を置けるか、取り壊しで消えるもの、線路や道路を引けるかの古い答えを捨てて問い合わせ直す。 */
function forgetProbes(): void {
  probeSent = "";
  bulldozeSent = "";
  bulldozeShown = null;
  railSent = "";
  railShown = null;
  busSent = "";
  roadProbe.reset();
  if (
    tool.kind === "service" ||
    tool.kind === "bulldoze" ||
    tool.kind === "rail" ||
    tool.kind === "bus"
  ) {
    updatePreview();
  }
}

/** 寄って見ているときの、施設を寄せる範囲（敷地の端からのマス）。 */
const FACILITY_SNAP_RADIUS = 2;
/** 施設と駅の敷地。重ねて置けないので、寄せる先から外す。 */
let facilitySites: { min: Tile; max: Tile }[] = [];

/** 施設を道路沿いへ寄せた置き方。Alt を押しているか、近くに寄せる先がなければ null。 */
function snappedSpot(service: ServiceName, at: Tile, rotation: number | null): FacilitySpot | null {
  const info = services?.[service];
  if (info === undefined || noSnap) {
    return null;
  }
  // 敷地の端から少し外れても寄せる。向きを決めたときは、道路の反対側にも届かせる
  const near = ghost?.snap ?? Math.max(FACILITY_SNAP_RADIUS, roadSnapRadius());
  const radius = rotation === null ? near : near + info.depth + 1;
  return facilitySpot(roadIndex, at, info, radius, rotation, landAt, facilitySites);
}

/** 施設を置くマスと向き。寄せる先がなければ、指したマスのままにする。 */
function serviceSpot(service: ServiceName, at: Tile): FacilitySpot {
  return snappedSpot(service, at, manualRotation) ?? { at, rotation: manualRotation };
}

/** R で回した次の向き。道路沿いへ寄せているあいだは、寄せる先のある向きだけを回る（道路の反対側など）。 */
function nextRotation(service: ServiceName): number {
  if (cursor === null) {
    return 1;
  }
  const at = cursor;
  const current = serviceChoice(service, serviceSpot(service, at)).rotation;
  const turned = [1, 2, 3].map((step) => (current + step) % 4);
  const next = turned.find((r) => snappedSpot(service, at, r) !== null);
  // いまの向きのほかに寄せる先がなければ、回さない
  return next ?? (snappedSpot(service, at, current) !== null ? current : (current + 1) % 4);
}

/** 置く向き。中核の答えがまだ届いていないマスでは、置けないものとして扱う。 */
function serviceChoice(service: ServiceName, { at, rotation }: FacilitySpot) {
  const fresh = probe?.service === service && probe.x === at.x && probe.y === at.y;
  return chooseRotation(fresh && probe !== null ? probe.results : [], rotation);
}

// 「見る」で押したマス。パネルを出しているあいだ、数百 ms ごとに中核へ問い合わせ直す
const INSPECT_INTERVAL_MS = 400;
// 最初はマスで引き、答えが届いたら押したものの識別子で引く。消えたら閉じる
let inspected: InspectQuery | null = null;
let inspectedDetail: Pick<InspectDetail | RoadDetail, "bounds"> | null = null;
/** 駅の欄で見ている側。 */
let stationSide: StationSide = "board";
/** 道路の欄で、向きを変える範囲。 */
let roadScope: RoadScope = "segment";
/** 道路の欄の、カーソルで指している向き。押す前に、地図の道路に見せる。 */
let pointedWay: FlowWay | null = null;
/**
 * 最後に出した道路の、両端のマス。種類や向きを変えた道路と、取り消しで戻った道路は、別の区間に作り直されて識別子が変わる。
 * 区間が見つからなくなったら、この両端で引き直す。
 */
let roadEnds: RoadEnds | null = null;
/** 最後に出した答え。駅の側か、道路の向きを変える範囲を切り替えたときに出し直す。 */
let inspectShown: { view: InspectView | null; data: number[] } = { view: null, data: [] };
const inspectorPanel = element<HTMLElement>("#inspector");
const inspectLinks = new InspectLinks(element<SVGSVGElement>("#inspect-links"));
const showCard = setupInspectCard(
  element<HTMLElement>("#inspector [data-inspector-card]"),
  () => {
    if (inspectedDetail !== null) {
      stopGlide();
      camera.fit(inspectedDetail.bounds, viewport(), fitInset());
    }
  },
  (side) => {
    stationSide = side;
    showInspected(inspectShown.view, inspectShown.data);
  },
  (name) => {
    const byKeyboard = document.activeElement?.matches(":focus-visible") === true;
    pickToolByName(name);
    if (byKeyboard) {
      // 道具を持つと欄が閉じるので、中にあったフォーカスを道具の帯へ移す
      menuToggleOf(name)?.focus();
    }
  },
  (pick) => {
    const road = inspectShown.view?.kind === "road" ? parseRoadDetail(inspectShown.data) : null;
    if (road === null) {
      return;
    }
    if ("scope" in pick) {
      roadScope = pick.scope;
      showInspected(inspectShown.view, inspectShown.data);
      revealRange(road.flows[roadScope]);
    } else if ("preview" in pick) {
      pointedWay = pick.preview;
      showInspected(inspectShown.view, inspectShown.data);
    } else if (road.flows[roadScope].now !== pick.way) {
      sendCommand(flowCommand(road.flows[roadScope], pick.way));
      requestInspect();
    }
  },
);
const fireHousePicture = toolPictureOf("service-FireHouse").outerHTML;
/** 行き先を見渡すときに空ける、画面の端の幅。広い画面では、左の欄に隠れない所に収める。 */
function fitInset() {
  const box = inspectorPanel.getBoundingClientRect();
  const beside = box.right < viewport().width / 2;
  return {
    left: beside ? box.right + 32 : 32,
    right: 64,
    top: beside ? 64 : Math.min(box.bottom, viewport().height * 0.65) + 32,
    bottom: 112,
  };
}
/** 向きを変える範囲の端が画面の外か欄の下にあれば、押す前にどこまで変わるかが見えるよう、範囲が収まるまで引く。 */
function revealRange({ line }: RoadFlow): void {
  const [inset, view] = [fitInset(), viewport()];
  const hidden = [
    { x: line.ax, y: line.ay },
    { x: line.bx, y: line.by },
  ].some((end) => {
    const p = camera.worldToScreen(end.x, end.y, view);
    return (
      p.x < inset.left ||
      p.x > view.width - inset.right ||
      p.y < inset.top ||
      p.y > view.height - inset.bottom
    );
  });
  if (hidden) {
    stopGlide();
    const bounds = {
      minX: Math.min(line.ax, line.bx) - 1,
      minY: Math.min(line.ay, line.by) - 1,
      maxX: Math.max(line.ax, line.bx) + 1,
      maxY: Math.max(line.ay, line.by) + 1,
    };
    camera.fit(bounds, view, inset);
  }
}
/** 押したものの絵と、地図の線を出す。null なら消す。`data` は inspect_detail の数の並び。 */
function showInspected(view: InspectView | null, data: number[] = []): void {
  inspectShown = { view, data };
  if (view?.kind === "station") {
    const station = parseStationDetail(data);
    inspectedDetail = station?.[stationSide] ?? null;
    showCard(station === null ? "" : stationCard(view, station, stationSide, stopLabel));
    inspectLinks.showStation(station, stationSide);
    return;
  }
  if (view?.kind === "road") {
    const road = parseRoadDetail(data);
    inspectedDetail = road;
    showCard(road === null ? "" : roadCard(view, road, roadScope));
    inspectLinks.showRoad(road, roadScope, pointedWay, view.highway);
    return;
  }
  const detail = view === null ? null : parseInspectDetail(data);
  inspectedDetail = detail;
  const area = view?.kind === "building" ? detail?.area : undefined;
  const fire = fires.burning.find(
    (b) =>
      area !== undefined &&
      b.x > area.minX &&
      b.x < area.maxX &&
      b.y > area.minY &&
      b.y < area.maxY,
  );
  const burning = fire === undefined ? "" : burningCard(fire, fireHousePicture);
  showCard(view === null ? "" : burning + inspectCard(view, detail));
  const home =
    view?.kind === "building" && (view.zone === "Residential" || view.zone === "ResidentialLow");
  inspectLinks.show(detail, home);
}
/** 「見る」で押した点。開いた欄に隠れていないかを確かめたら消す。 */
let tapped: { x: number; y: number } | null = null;
const glide = new Glide();
const stillMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
/** 別の操作でカメラを動かすときは、滑りを止め、これから滑らせるのもやめる。 */
function stopGlide(): void {
  glide.stop();
  tapped = null;
}
/** 押したものが、開いた欄の下に隠れていたら、見える所まで地図を滑らせる。 */
function revealTapped(opened: boolean): void {
  const at = tapped;
  tapped = null;
  if (at === null || !opened) {
    return;
  }
  const vp = viewport();
  const shift = revealShift(
    camera.worldToScreen(at.x, at.y, vp),
    inspectorPanel.getBoundingClientRect(),
    { right: vp.width, bottom: element("#toolbar").getBoundingClientRect().top },
    element("#map-meta").getBoundingClientRect(),
  );
  if (shift !== null) {
    glide.start(shift, performance.now());
  }
}
/** 路線を引けなかった理由になった所を地図に示す。どれも見えていなければ、押した駅にいちばん近い所まで滑らせる。 */
function showRailBreaks(breaks: RailBreaks): void {
  railBreaks.show(breaks);
  const spots = breakCenters(breaks);
  const vp = viewport();
  const free = {
    left: 0,
    top: element("#hudbar").getBoundingClientRect().bottom,
    right: linesPanel.hidden ? vp.width : linesPanel.getBoundingClientRect().left,
    bottom: element("#toolbar").getBoundingClientRect().top,
  };
  const shifts = spots.map((at) => centerShift(camera.worldToScreen(at.x, at.y, vp), free));
  const last = shifts.at(-1);
  if (last != null && !shifts.includes(null)) {
    glide.start(last, performance.now());
  }
}
const inspector = setupInspector(
  inspectorPanel,
  () => {
    inspected = null;
    showInspected(null);
  },
  (command) => {
    sendCommand(command);
    requestInspect();
  },
  upgradeMarkup,
);
function closeInspector(): void {
  inspected = null;
  showInspected(null);
  inspector.close();
}
closeWithEscape({ isOpen: () => inspected !== null, close: closeInspector });
function requestInspect(): void {
  if (inspected !== null) {
    send({ kind: "inspect", query: inspected });
  }
}
setInterval(requestInspect, INSPECT_INTERVAL_MS);

const lineList = element<HTMLElement>("#line-list");
const linesPanel = element<HTMLElement>("#lines-panel");
const linesButton = element<HTMLButtonElement>("#lines-open");
/** 路線のパネルを地図の横に出したままにできる幅。index.html の幅と合わせる。 */
const roomForLines = window.matchMedia("(min-width: 761px)");
const linesPopover = popovers.add(linesButton, linesPanel, () => roomForLines.matches);
element("#lines-close").addEventListener("click", () => {
  linesPopover.close();
  linesButton.focus();
});
/** 詳細を開いている路線の鍵。 */
let openLine: string | null = null;
function setOpenLine(key: string | null): void {
  openLine = key;
  showOpenLine(lineList, key);
  revealOpenLine();
}
/** 詳細を開いた路線を、一覧の見える所まで送る。 */
function revealOpenLine(): void {
  lineList.querySelector("li[data-open]")?.scrollIntoView({ block: "nearest" });
}
let linesShown = false;
// 開いているあいだは、一覧の色と見比べられるよう、地図を公共交通の主題図にする
new MutationObserver(() => {
  const open = !linesPanel.hidden;
  // ほかのパネルを開くと、閉じているこのパネルにも hidden が入り直す。そのときに、選んだ主題図を戻さない
  if (open === linesShown) {
    return;
  }
  linesShown = open;
  document.body.toggleAttribute("data-lines-open", open);
  const only = railLines.length + busNetwork.lines.length === 1;
  if (open && openLine === null && only) {
    setOpenLine(lineList.querySelector<HTMLElement>("li")?.dataset.line ?? null);
  }
  revealOpenLine();
  followTheme();
}).observe(linesPanel, { attributes: true, attributeFilter: ["hidden"] });
let lineListShown = "";
const lineMoney = new LineMoney(sendCommand);
/** 駅の名前。地図に出している施設の名前を引き、まだ名前がないあいだは「駅」とする。 */
function stationLabel(min: Tile): string {
  const st = railStations.find((s) => s.min.x === min.x && s.min.y === min.y);
  return st === undefined ? "駅" : (labels.stationName(st.min, st.max) ?? "駅");
}
/** 駅の名前か、バス停のある通りの名前。 */
function stopLabel(min: Tile): string {
  return railStations.some((s) => samePlace(s.min, min))
    ? stationLabel(min)
    : (labels.roadNameAt(min) ?? "道路");
}
/** 狭い画面では路線のパネルが地図を覆うので、地図を押す道具を持ったら閉じる。 */
function showMapForLine(): void {
  if (!roomForLines.matches) {
    linesPopover.close();
  }
}
/** 路線の一覧を書き直す。中身が変わっていないときは、押している途中のボタンを作り直さない。 */
function showLines(): void {
  const lines = [...railLines, ...busNetwork.lines];
  if (!lines.some((l) => lineKey(l) === openLine)) {
    openLine = null;
  }
  linesButton.hidden = lines.length === 0;
  linesButton.dataset.mark = linesMark(lines);
  if (lines.length === 0 && linesPopover.isOpen()) {
    linesPopover.close();
  }
  const extending = lineDraft.extend ?? busDraft.extend;
  const key = JSON.stringify([
    lines,
    railLines.flatMap((l) => l.stations.map(stationLabel)),
    extending,
    lineDraft.insert?.line,
  ]);
  if (key === lineListShown) {
    return;
  }
  lineListShown = key;
  const handlers = {
    send: sendCommand,
    extend: (line: LineRef) => {
      const kind = isBusLine(line) ? "bus" : "line";
      const button = toolButtons.find((b) => b.dataset.tool === kind);
      if (button !== undefined) {
        selectTool({ kind }, button);
        if (kind === "bus") {
          busDraft = { ...EMPTY_BUS_DRAFT, extend: line };
        } else {
          lineDraft = { ...EMPTY_DRAFT, extend: line };
        }
        showLines();
        updatePreview();
        showMapForLine();
      }
    },
    insert: (line: LineRef) => {
      const button = toolButtons.find((b) => b.dataset.tool === "line");
      if (button !== undefined) {
        selectTool({ kind: "line" }, button);
        lineDraft = { ...EMPTY_DRAFT, insert: { line, after: null } };
        showLines();
        updatePreview();
        showMapForLine();
      }
    },
    open: setOpenLine,
  };
  const inserting = lineDraft.insert?.line ?? null;
  renderLines(lineList, lines, stationLabel, extending, inserting, openLine, handlers, lineMoney);
}
// 駅の名前は、地図の名前の置き場所を求めたあとに決まるので、遅れて届いたぶんを直す
setInterval(showLines, 1000);

/** 結果の文を出しておく長さ。読み終えたころに消し、古い結果を残さない。 */
const TOOL_MESSAGE_MS = 8000;
let toolMessageTimer: ReturnType<typeof setTimeout> | undefined;
function clearToolMessage(): void {
  clearTimeout(toolMessageTimer);
  toolMessage.textContent = "";
}
function showToolMessage(text: string): void {
  clearToolMessage();
  toolMessage.textContent = text;
  toolMessageTimer = setTimeout(clearToolMessage, TOOL_MESSAGE_MS);
}

/** 仮に置いた施設を片付ける。 */
function dropGhost(): void {
  if (ghost === null) {
    return;
  }
  ghost = null;
  ghostSite = null;
  cursor = null;
  hover = null;
  cursorTag.move(null);
}

/** 施設を、寄せた先と向きで置く。答えの届いていないマスでも送り、置けるかは中核に決めさせる。 */
function placeService(service: ServiceName, at: Tile): number {
  const spot = serviceSpot(service, at);
  return sendCommand(placeServiceCommand(service, spot.at, serviceChoice(service, spot).rotation));
}

/** 持っている施設を次の向きへ回す。 */
function rotateService(): void {
  if (tool.kind === "service") {
    manualRotation = nextRotation(tool.service);
    updatePreview();
  }
}

/** 仮に置いた施設を建てる。断られたら直せるよう、建ったと分かるまで残す。 */
function placeGhost(): void {
  if (tool.kind !== "service" || ghost === null || ghost.sent !== null) {
    return;
  }
  clearToolMessage();
  ghost.sent = placeService(tool.service, ghost.at);
}

/** 指で押した所から、道路か線路を引きはじめる。押して選んだ始点があっても、押した所から引く。 */
function startDrawingLine(from: NonNullable<typeof pointer>): void {
  from.mode = "draw";
  from.pickedStart = roadStart;
  // 前に引いた続きが断られても、いま引いている始点を動かさない
  chained.clear();
  roadStart = null;
  roadStart = tool.kind === "road" ? roadAt(from.start).from : from.start;
}

/** 引いている途中の道路や線路、塗っている途中の範囲を、確定させずに捨てる。 */
function dropDrag(): void {
  if (pointer?.mode === "draw") {
    roadStart = pointer.pickedStart;
  }
  if (pointer?.mode === "grip") {
    holdBusGrip(null);
  }
  pointer = null;
}

/** 引きずって範囲を選ぶ道具か。 */
const picksArea = (): boolean =>
  tool.kind === "bulldoze" || tool.kind === "zone" || tool.kind === "upgrade";

/** 指を離したか 2 本目を置いたあとに、範囲を選ぶ道具の枠を、次に消えるか塗る所のように残さない。 */
function forgetFinger(event: PointerEvent): void {
  if (event.pointerType === "touch" && picksArea()) {
    cursor = null;
    hover = null;
  }
}

/** 指で施設を置いているか。仮に置いたものは、指を動かして地図を動かしても付いてこない。 */
const placesByTouch = (event: PointerEvent): boolean =>
  event.pointerType === "touch" && tool.kind === "service";

/** `keepBreaks` は、線路の途切れた所の印を残すか。つなぎに行くあいだも見えるように、線路の道具へ持ち替えるときに残す。 */
function cancelTool(keepBreaks = false): void {
  if (!keepBreaks) {
    railBreaks.clear();
  }
  dropGhost();
  cursorTag.clear();
  roadStart = null;
  chained.clear();
  lineDraft = EMPTY_DRAFT;
  busDraft = EMPTY_BUS_DRAFT;
  showLines();
  if (pointer?.mode === "grip") {
    holdBusGrip(null);
  }
  if (pointer?.mode === "area" || pointer?.mode === "draw" || pointer?.mode === "grip") {
    pointer = null;
  }
  devWalks?.cancel();
  updatePreview();
}

/** 主題図を、持っている道具、路線のパネル、選んだものの順に決めて、変わっていれば当てる。 */
function followTheme(): void {
  const next = toolTheme(tool) ?? (linesPanel.hidden ? chosenTheme : "transit");
  if (next !== theme) {
    theme = next;
    showThemeButton(theme);
    applyTheme();
  }
}

function selectTool(next: Tool, button: HTMLButtonElement): void {
  tool = next;
  // 道具は地図の外で選ぶので、前に通ったマスの見積もりを出さない。地図に入れば決まる
  cursor = null;
  if (usesDayWaiting()) {
    askDayWaiting();
  }
  if (next.kind === "buy") {
    frameLand();
    // 地図が動くと、前に指していた所は別の土地になる
    hover = null;
  }
  bulldozeSent = "";
  bulldozeShown = null;
  roadProbe.reset();
  for (const b of toolButtons) {
    b.setAttribute("aria-pressed", String(b === button));
  }
  // 2 段目の中の道具を選んでいるあいだは、その入口の帯のボタンを押した状態にする
  for (const { toggle, menu } of toolGroups) {
    const chosen = menu.contains(button);
    toggle.setAttribute("aria-pressed", String(chosen));
    // 2 段目を閉じても何を持っているかが分かるよう、入口のボタンの絵を、選んだ道具の絵に替える
    toggle.querySelector(".tool-picture")?.remove();
    if (chosen) {
      toggle.prepend(toolPictureOf(button.dataset.tool ?? ""));
    }
  }
  mapCanvas.dataset.tool = button.dataset.tool;
  manualRotation = null;
  if (renderer !== null) {
    renderer.showZonable = next.kind === "zone";
  }
  closeInspector();
  followTheme();
  // 前の道具の結果を、次の道具の結果と取り違えないようにする
  clearToolMessage();
  cancelTool(next.kind === "rail" || next.kind === "line");
}

function clickTile(at: Tile): void {
  // 前に押した結果が、次にすることの案内と混ざらないようにする
  clearToolMessage();
  if (tool.kind === "road") {
    if (roadStart === null) {
      roadStart = roadAt(at).from;
    } else {
      const end = roadAt(at).to;
      if (end.x !== roadStart.x || end.y !== roadStart.y) {
        const id = sendCommand(buildRoadCommand(tool.road, roadStart, end));
        chained.set(id, { start: roadStart, end });
        // 手本のゲームと同じく、引いた終点から続けて引ける
        roadStart = end;
      }
    }
  } else if (tool.kind === "rail") {
    if (roadStart === null) {
      roadStart = at;
    } else {
      const end = snapToEightDirections(roadStart, at);
      if (end.x !== roadStart.x || end.y !== roadStart.y) {
        chained.set(sendCommand(buildRailCommand(tool.high, roadStart, end)), {
          start: roadStart,
          end,
        });
        // 道路と同じく、引いた終点から続けて引ける
        roadStart = end;
      }
    }
  } else if (tool.kind === "line") {
    cursor = at;
    const station = pickStation();
    if (station === null) {
      showToolMessage("駅を押す");
      return;
    }
    if (extendTarget(lineDraft, railLines)?.looped === true) {
      // 環状にした路線は延ばせない。環状にしたのが届く前に押された場合
      lineDraft = EMPTY_DRAFT;
      showToolMessage(LOOPED_NOTICE);
      showLines();
      updatePreview();
      return;
    }
    const known = new Set(railLines.map(lineKey));
    const step = clickStation(
      lineDraft,
      station.min,
      insertTarget(lineDraft, railLines)?.stations ?? [],
    );
    lineDraft = step.draft;
    railBreaks.clear();
    if (step.command?.kind === "CreateLine") {
      knownLines = known;
    }
    if (step.command !== null) {
      sendCommand(step.command);
    }
    showLines();
    updatePreview();
  } else if (tool.kind === "bus") {
    cursor = at;
    const stop = busStopAt() ?? at;
    // 停まれない所を押したら、送らずに理由を見せる。答えが届いていなければ、中核に決めさせる
    const p = busShown?.x === stop.x && busShown.y === stop.y ? busShown : null;
    if (p?.reason != null) {
      showToolMessage(p.reason);
      cursorTag.settle(p.reason);
      return;
    }
    const step = pressBusStop(busDraft, p === null ? stop : { x: p.atX, y: p.atY });
    busDraft = step.draft;
    if (step.command !== null) {
      knownBusLines = new Set(busNetwork.lines.map(lineKey));
      sendCommand(step.command);
    }
    showLines();
    updatePreview();
  } else if (tool.kind === "buy") {
    sendCommand(buyChunkCommand(at));
  } else if (tool.kind === "signal") {
    // 交差点のそばを押せば、その交差点にする。近くになければ押したマスのまま送り、断る理由を出す
    cursor = at;
    sendCommand(signalCommand(pickJunction()?.min ?? at, tool.on));
  } else if (tool.kind === "crosswalk") {
    // 触って操作する画面では押す前にカーソルが動かないので、押した位置から選び直す
    const arm = cursorPoint === null ? null : pickCrosswalk(crosswalks, cursorPoint, tool.on);
    if (arm !== null) {
      sendCommand(crosswalkCommand(arm, tool.on));
    }
  } else if (tool.kind === "turn-lane") {
    // 触って操作する画面では押す前にカーソルが動かないので、押した位置から選び直す
    const arm = turnLanes[pickTurnLaneArm(tool.on) ?? -1];
    if (arm !== undefined) {
      sendCommand(turnLaneCommand(arm, tool.on));
    }
  } else if (devWalks !== null && mapCanvas.dataset.tool === DEV_WALK_TOOL) {
    devWalks.click(at);
  } else if (tool.kind === "service") {
    placeService(tool.service, at);
  } else if (tool.kind === "none") {
    // 何もないところを押すと、答えが空で返ってきてパネルが閉じる
    const stop = pressedBusStop(at);
    inspected =
      stop === null
        ? { kind: "tile", x: at.x, y: at.y }
        : { kind: "target", target: [STATION_TARGET, stop.index, stop.generation] };
    roadEnds = null;
    roadScope = "segment";
    pointedWay = null;
    tapped = cursorPoint;
    requestInspect();
  }
}

/** Esc 1 回ぶん（escape.ts） */
function escapeOnce(): void {
  const drawing =
    roadStart !== null ||
    ghost !== null ||
    lineDraft.first !== null ||
    lineDraft.extend !== null ||
    lineDraft.insert !== null ||
    busDraft !== EMPTY_BUS_DRAFT ||
    pointer?.mode === "area" ||
    pointer?.mode === "grip" ||
    devWalks?.pending() === true;
  if (escapeStep(drawing) === "cancel-drawing") {
    cancelTool();
    return;
  }
  closeEscapePanels();
  const view = toolButtons.find((b) => b.dataset.tool === "none");
  // 開発用の道具は tool には出ないので、選んでいるボタンの名前で見分ける
  if (mapCanvas.dataset.tool !== "none" && view !== undefined) {
    selectTool({ kind: "none" }, view);
  }
}

mapCanvas.addEventListener("contextmenu", (event) => event.preventDefault());
/** Alt を押すか離したら、ポインターを動かさなくても、寄せるかどうかを見せ直す。 */
function setNoSnap(on: boolean): void {
  if (noSnap !== on) {
    noSnap = on;
    updatePreview();
  }
}
element<HTMLElement>("#save-key").textContent = shortcutText("S");
window.addEventListener("keydown", (event) => {
  // 開けないときも、ブラウザの「ページを保存」は出さない
  if (isSaveKey(event)) {
    event.preventDefault();
    if (
      !event.repeat &&
      !loadingScreen.covering() &&
      document.querySelector("dialog[open]") === null
    ) {
      saves.openDialog();
    }
    return;
  }
  // 覆いの裏の街を、見えないまま止めたり動かしたりさせない
  if (loadingScreen.covering()) {
    return;
  }
  setNoSnap(event.altKey);
  // 文字を打っているあいだは、道具のキーとして扱わない
  const target = event.target;
  if (
    event.isComposing ||
    target instanceof HTMLInputElement ||
    target instanceof HTMLTextAreaElement ||
    (target instanceof HTMLElement && target.isContentEditable)
  ) {
    return;
  }
  if (document.querySelector("dialog[open]") === null && undoHistory.handleKey(event)) {
    return;
  }
  if (event.key === "Escape") {
    // 保存やフィードバックのダイアログは、ブラウザが Esc で閉じる。裏の道具は戻さない
    const dialogOpen =
      document.querySelector("dialog[open]") !== null ||
      (target instanceof Element && target.closest("dialog") !== null);
    if (handlesEscape({ repeat: event.repeat, dialogOpen })) {
      escapeOnce();
    }
  } else if ((event.key === "r" || event.key === "R") && tool.kind === "service") {
    rotateService();
  } else if (document.querySelector("dialog[open]") === null) {
    // キーボードで選んでいる部品があれば、矢印と Space はその部品のものにする
    const onControl =
      target instanceof Element && target.closest("button, summary, a, [tabindex]") !== null;
    if (onControl && (event.code === "Space" || event.code.startsWith("Arrow"))) {
      return;
    }
    if (event.key === "Meta") {
      // macOS では、⌘ を押しているあいだに離した文字のキーの keyup が届かない
      panKeys.clear();
    }
    if (panKeys.press(event)) {
      event.preventDefault();
      return;
    }
    const action = event.repeat ? null : keyAction(event);
    if (action === null) {
      return;
    }
    event.preventDefault();
    if (action.kind === "pause") {
      setPaused(!paused);
    } else if (action.kind === "speed") {
      setSpeed(action.speed);
    } else {
      zoomByButton(action.direction > 0 ? ZOOM_BUTTON_FACTOR : 1 / ZOOM_BUTTON_FACTOR);
    }
  }
});
window.addEventListener("keyup", (event) => {
  panKeys.release(event.code);
  setNoSnap(event.altKey);
});
// 押したままほかの窓へ移ると keyup が届かない
window.addEventListener("blur", () => panKeys.clear());
// マウスや指で押したボタンにフォーカスを残さない。残すと、次の Space がそのボタンをもう一度押す
document.addEventListener("click", (event) => {
  const pressed =
    event.target instanceof Element ? event.target.closest<HTMLElement>("button, summary") : null;
  if (event.detail > 0 && pressed !== null && pressed === document.activeElement) {
    pressed.blur();
  }
});
// 触れている指と押しているボタン。2 本目が来たら、どの操作も確定させずに取り消し、地図をつまむ操作にする
const fingers = new Fingers();
const fingerAt = (event: PointerEvent) => {
  const rect = mapCanvas.getBoundingClientRect();
  return { x: event.clientX - rect.left, y: event.clientY - rect.top };
};
/** 離した指を忘れる。つまんだあとに 1 本残っていれば、その指で地図を動かし続ける。 */
function liftFinger(id: number): void {
  const pinching = fingers.count > 1;
  fingers.up(id);
  const rest = fingers.only();
  if (pinching && rest !== null) {
    const rect = mapCanvas.getBoundingClientRect();
    const x = rest.at.x + rect.left;
    const y = rest.at.y + rect.top;
    pointer = {
      id: rest.id,
      x,
      y,
      mode: "pan",
      start: screenToTile(camera, rest.at.x, rest.at.y, viewport()),
      dragged: true,
      startPoint: camera.screenToWorld(rest.at.x, rest.at.y, viewport()),
      touch: true,
      pickedStart: null,
    };
  }
}
mapCanvas.addEventListener("pointerdown", (event) => {
  stopGlide();
  fingers.down(event.pointerId, fingerAt(event));
  if (fingers.count > 1) {
    dropDrag();
    forgetFinger(event);
    mapCanvas.setPointerCapture(event.pointerId);
    updatePreview();
    return;
  }
  if (event.button === 2) {
    cancelTool();
    return;
  }
  if (event.button !== 0 && event.button !== 1) {
    return;
  }
  const area = picksArea();
  const mode = event.button === 1 ? "pan" : area ? "area" : "click";
  pointer = {
    id: event.pointerId,
    x: event.clientX,
    y: event.clientY,
    mode,
    start: tileAt(event),
    startPoint: pointAt(event),
    pickedStart: null,
    dragged: false,
    touch: event.pointerType === "touch",
  };
  if (!placesByTouch(event)) {
    cursorTag.move(fingerAt(event), event.pointerType === "touch");
  } else if (ghost === null) {
    // 前の道具で触った所に、仮の表示を出さない
    hover = null;
  }
  if (area || tool.kind === "none") {
    // 指で触ると、動かさないかぎり pointermove が来ない
    cursor = pressTile(event);
  }
  cursorPoint = pointAt(event);
  mapCanvas.setPointerCapture(event.pointerId);
  updatePreview();
});
mapCanvas.addEventListener("pointermove", (event) => {
  const pinch = fingers.move(event.pointerId, fingerAt(event));
  if (pinch !== null) {
    camera.pan(pinch.dx, pinch.dy);
    camera.zoomAt(pinch.center.x, pinch.center.y, pinch.factor, viewport());
    return;
  }
  const byTouch = placesByTouch(event);
  if (!byTouch) {
    // マウスに持ち替えたら、指すだけの仮の表示に戻す
    dropGhost();
    hover = fingerAt(event);
    cursorTag.move(hover, event.pointerType === "touch");
  }
  const at = byTouch
    ? (ghost?.at ?? null)
    : pointer?.touch === true && pointer.mode === "pan" && picksArea()
      ? null
      : pointer?.dragged === true
        ? tileAt(event)
        : pressTile(event);
  cursorPoint = pointAt(event);
  const picked =
    // 交差点のマスの中では、どの区間に近いかがマスの中の位置で変わる
    tool.kind === "upgrade" ||
    (tool.kind === "crosswalk" &&
      pickCrosswalk(crosswalks, cursorPoint, tool.on) !== shownCrosswalk) ||
    (tool.kind === "turn-lane" && pickTurnLaneArm(tool.on) !== shownTurnLane) ||
    (tool.kind === "signal" && !samePlace(pickJunction()?.min ?? null, shownSignal)) ||
    (tool.kind === "line" && !samePlace(pickStation()?.min ?? null, shownStation)) ||
    (tool.kind === "bus" && !samePlace(busStopAt(), busAsked)) ||
    (tool.kind === "none" &&
      pointer === null &&
      at !== null &&
      !samePlace(pressedBusStop(at)?.at ?? null, shownStop));
  if (cursor?.x !== at?.x || cursor?.y !== at?.y || noSnap !== event.altKey || picked) {
    noSnap = event.altKey;
    cursor = at;
    updatePreview();
  }
  if (pointer?.id !== event.pointerId) {
    return;
  }
  const dx = event.clientX - pointer.x;
  const dy = event.clientY - pointer.y;
  if (
    !pointer.dragged &&
    Math.hypot(dx, dy) > (event.pointerType === "touch" ? TOUCH_SLOP_PX : CLICK_SLOP_PX)
  ) {
    pointer.dragged = true;
    if (pointer.mode === "area") {
      cursor = tileAt(event);
    }
    if (pointer.mode === "click") {
      if (event.pointerType === "touch" && (tool.kind === "road" || tool.kind === "rail")) {
        startDrawingLine(pointer);
      } else {
        const grip = tool.kind === "bus" ? busGripAt(pointer.startPoint) : null;
        pointer.mode = grip === null ? "pan" : "grip";
        if (grip !== null) {
          clearToolMessage();
          holdBusGrip(grip);
        }
      }
    }
    updatePreview();
  }
  if (pointer.mode === "grip") {
    const over = isOverBusTrash(event);
    if (over !== overBusTrash) {
      overBusTrash = over;
      updatePreview();
    }
  }
  if (pointer.mode === "pan") {
    camera.pan(dx, dy);
    pointer.x = event.clientX;
    pointer.y = event.clientY;
  }
});
mapCanvas.addEventListener("pointerup", (event) => {
  liftFinger(event.pointerId);
  if (pointer?.id !== event.pointerId) {
    return;
  }
  const done = pointer;
  noSnap = event.altKey;
  if (placesByTouch(event)) {
    if (done.mode === "click") {
      clearToolMessage();
      dropGhost();
      ghost = {
        at: tileAt(event),
        snap: Math.max(FACILITY_SNAP_RADIUS, roadSnapRadius()),
        sent: null,
      };
      cursor = ghost.at;
    }
    pointer = null;
    updatePreview();
    return;
  }
  const shown = cursor;
  cursor = tileAt(event);
  cursorPoint = pointAt(event);
  const upgrade = tool.kind === "upgrade" ? upgradeLine() : null;
  pointer = null;
  if (done.mode === "click") {
    cursorPoint = pointAt(event);
    clickTile(pressTile(event));
  } else if (done.mode === "grip" && busGrip !== null) {
    dropBusGrip(busGrip, tileAt(event), isOverBusTrash(event));
  } else if (done.mode === "draw") {
    const end = tileAt(event);
    if (end.x === done.start.x && end.y === done.start.y) {
      // 同じマスで離したら、指が揺れただけなので、押したものとして扱う
      roadStart = done.pickedStart;
      clickTile(end);
    } else {
      clickTile(end);
      // 引き終えたあとに押した所まで、続けて引かない
      roadStart = null;
    }
  } else if (done.mode === "area") {
    const end = tileAt(event);
    if (tool.kind === "zone") {
      const { min, max } = zoneBox(tool.zone, done.start, end);
      sendCommand(paintZoneCommand(tool.zone, min, max));
    } else if (tool.kind === "upgrade") {
      if (upgrade === null) {
        showToolMessage("道路を押す");
      } else {
        sendCommand(upgradeRoadCommand(tool.road, upgrade.from, upgrade.to));
      }
    } else {
      // 押しているあいだに街が変わっても、赤く見せていたものだけを取り壊す
      const pressed = done.touch && !done.dragged ? shown : null;
      sendCommand(bulldozeCommand(pressed ?? done.start, pressed ?? end));
    }
  }
  forgetFinger(event);
  updatePreview();
});
mapCanvas.addEventListener("pointerleave", (event) => {
  // 指は離すと地図から出る。仮の表示と同じく、触った所に残す
  if (event.pointerType !== "touch") {
    cursorTag.move(null);
  }
  // 押せるものの縁取りは、指しているあいだだけ出す
  if (tool.kind === "none") {
    cursor = null;
    hover = null;
    updatePreview();
  }
});
mapCanvas.addEventListener("pointercancel", (event) => {
  liftFinger(event.pointerId);
  if (pointer?.id === event.pointerId) {
    dropDrag();
    forgetFinger(event);
    updatePreview();
  }
});
mapCanvas.addEventListener(
  "wheel",
  (event) => {
    event.preventDefault();
    const pixels =
      event.deltaMode === WheelEvent.DOM_DELTA_LINE
        ? WHEEL_LINE_PIXELS
        : event.deltaMode === WheelEvent.DOM_DELTA_PAGE
          ? mapCanvas.clientHeight
          : 1;
    const rect = mapCanvas.getBoundingClientRect();
    const delta = event.deltaY * pixels;
    const zoomed = event.ctrlKey
      ? Math.max(-PINCH_WHEEL_MAX_PIXELS, Math.min(PINCH_WHEEL_MAX_PIXELS, delta)) *
        PINCH_WHEEL_ZOOM_RATE
      : delta * WHEEL_ZOOM_RATE;
    camera.zoomAt(
      event.clientX - rect.left,
      event.clientY - rect.top,
      Math.exp(-zoomed),
      viewport(),
    );
  },
  { passive: false },
);

let paused = false;
function setPaused(next: boolean): void {
  paused = next;
  pauseButton.setAttribute("aria-pressed", String(paused));
  send({ kind: "pause", paused });
}
pauseButton.addEventListener("click", () => setPaused(!paused));

// Worker に求めたフィードバックの状態。届いたら解決し、失敗の返事なら断る
type FeedbackState = { state: string; commands: ArrayBuffer };
let feedbackWaiter: { resolve: (v: FeedbackState) => void; reject: (e: Error) => void } | null =
  null;
// 開発用の UI は、本番のビルドでは index.html から外してある
if (DEV_TOOLS) {
  setupFeedback({
    isPaused: () => paused,
    setPaused,
    requestState: () =>
      new Promise((resolve, reject) => {
        feedbackWaiter = { resolve, reject };
        send({ kind: "feedback" });
      }),
    map: mapCanvas,
    overlays: [labels.canvas],
    camera: () => ({ x: camera.x, y: camera.y, zoom: camera.zoom }),
  });
}

setupShare({
  isPaused: () => paused,
  setPaused,
  capture: captureShare,
  population: () => overview?.population ?? 0,
});

const devWalks = DEV_TOOLS
  ? setupDevWalks({
      button: element<HTMLButtonElement>(`button[data-tool="${DEV_WALK_TOOL}"]`),
      info: element<HTMLElement>("#dev-info"),
      flag: element<HTMLElement>("#dev-flag"),
      map: mapCanvas,
      send,
    })
  : null;

/** これより背の低い画面では、2 段目が地図のほとんどを覆うので、どの道具でも選んだら閉じる（px）。 */
const SHORT_HEIGHT = 560;
// 施設の札は、どの 2 段目にあっても、選んだら 2 段目を閉じ、置く所を見せる
for (const { toggle, menu } of toolGroups) {
  menu.addEventListener("click", (event) => {
    if (
      event.target instanceof Element &&
      event.target.closest(
        window.innerHeight < SHORT_HEIGHT ? "button[data-tool]" : 'button[data-tool^="service-"]',
      ) !== null
    ) {
      // キーボードで選んだときは、見えなくなる札のかわりに、入口のボタンへフォーカスを移す。
      // 通知センターもこの札を押すので、フォーカスが札にあったかも見る
      const byKeyboard = event.detail === 0 && menu.contains(document.activeElement);
      popovers.closeAll();
      if (byKeyboard) {
        toggle.focus();
      }
    }
  });
}
/** 使える所がない道具を選んだときに、代わりに持つ道具。 */
const TOOL_NEEDS: Readonly<Record<string, string>> = { line: "service-Station" };
/** 駅のない街の路線のように、使える所がない道具の札を薄くする。駅、信号、横断歩道が届いたときに呼ぶ。 */
function refreshIdleTools(): void {
  markIdle(
    toolButtons,
    {
      line: railStations.length === 0,
      "signal-on": junctions.every((j) => j.lit),
      "signal-off": !junctions.some((j) => j.lit),
      "crosswalk-off": crosswalks.every((arm) => arm.removed),
      "crosswalk-on": !crosswalks.some((arm) => arm.removed),
      "turn-lane-on": turnLanes.every((arm) => arm.built),
      "turn-lane-off": !turnLanes.some((arm) => arm.built),
    },
    TOOL_NEEDS,
  );
}

for (const button of toolButtons) {
  button.addEventListener("click", () => {
    const name = button.dataset.tool ?? "none";
    const need = TOOL_NEEDS[name];
    if (need !== undefined && button.hasAttribute("data-idle")) {
      const byKeyboard = button.matches(":focus-visible");
      pickToolByName(need);
      if (byKeyboard) {
        // 2 段目が閉じるので、中にあったフォーカスを、代わりの道具の入口へ移す
        menuToggleOf(need)?.focus();
      }
      showToolMessage(button.title);
      return;
    }
    const road = name.startsWith("road-") ? (name.slice(5) as RoadKindName) : null;
    const upgrade = name.startsWith("upgrade-") ? (name.slice(8) as RoadKindName) : null;
    const zone = name.startsWith("zone-") ? (name.slice(5) as ZoneName) : null;
    const service = name.startsWith("service-") ? (name.slice(8) as ServiceName) : null;
    const next: Tool =
      road !== null
        ? { kind: "road", road }
        : upgrade !== null
          ? { kind: "upgrade", road: upgrade }
          : zone !== null
            ? { kind: "zone", zone }
            : service !== null
              ? { kind: "service", service }
              : name === "signal-on" || name === "signal-off"
                ? { kind: "signal", on: name === "signal-on" }
                : name === "crosswalk-on" || name === "crosswalk-off"
                  ? { kind: "crosswalk", on: name === "crosswalk-on" }
                  : name === "turn-lane-on" || name === "turn-lane-off"
                    ? { kind: "turn-lane", on: name === "turn-lane-on" }
                    : name === "bulldoze" || name === "buy" || name === "line" || name === "bus"
                      ? { kind: name }
                      : name === "rail" || name === "rail-high"
                        ? { kind: "rail", high: name === "rail-high" }
                        : { kind: "none" };
    selectTool(next, button);
  });
}

const DONE: Record<CommandMessage["kind"], string> = {
  BuildRoad: "道路を引いた",
  BuildRail: "線路を引いた",
  BuildElevatedRail: "高架を引いた",
  CreateLine: "路線を引いた",
  ExtendLine: "路線に駅を足した",
  InsertLineStation: "路線に駅を挿した",
  CreateBusLine: "バスが走り出した",
  ExtendBusLine: "停留所を足した",
  MoveBusStop: "停留所を動かした",
  InsertBusStop: "停留所を足した",
  RemoveBusStop: "停留所を抜いた",
  RemoveLine: "路線を消した",
  SetLineTrains: "本数を変えた",
  UpgradeRoad: "道路の種類を変えた",
  SetOneWay: "車の通る向きを変えた",
  Bulldoze: "取り壊した",
  BuyChunk: "土地を買った",
  PaintZone: "区画を塗った",
  PlaceBuilding: "施設を置いた",
  SetSignal: "信号を切り替えた",
  SetCrosswalk: "横断歩道を切り替えた",
  SetTurnLane: "右折レーンを切り替えた",
  SetSimSpeed: "速度を変えた",
  SetTaxRate: "税率を変えた",
  SetParkingFee: "駐車場の料金を変えた",
  SetLotFee: "この駐車場の料金を変えた",
  SetFare: "運賃を変えた",
  SetLineFare: "この路線の運賃を変えた",
  UpgradeFacility: "施設を改良した",
  SetPolicy: "政策を変えた",
  SetLoan: "借りる額を変えた",
};
/** 地図を押して送るコマンド。断られたら、カーソルのそばで知らせる。 */
const MAP_COMMANDS: ReadonlySet<CommandMessage["kind"]> = new Set([
  "BuildRoad",
  "BuildRail",
  "BuildElevatedRail",
  "CreateLine",
  "ExtendLine",
  "InsertLineStation",
  "CreateBusLine",
  "ExtendBusLine",
  "MoveBusStop",
  "InsertBusStop",
  "RemoveBusStop",
  "UpgradeRoad",
  "Bulldoze",
  "BuyChunk",
  "PaintZone",
  "PlaceBuilding",
  "SetSignal",
  "SetCrosswalk",
  "SetTurnLane",
]);
/** 効いたコマンドの知らせ。足すか外すかを選ぶものは、したほうの言葉にする。 */
function doneText(command: CommandMessage): string {
  switch (command.kind) {
    case "SetSignal":
      return command.on ? "信号を置いた" : "信号を外した";
    case "SetCrosswalk":
      return command.on ? "横断歩道を戻した" : "横断歩道を外した";
    case "SetTurnLane":
      return command.on ? "右折レーンを足した" : "右折レーンを外した";
    default:
      return DONE[command.kind];
  }
}
function showOutcome(command: CommandMessage, outcome: Outcome, reason?: string): void {
  const done = doneText(command);
  const text: Record<Outcome, string> = {
    Applied: reason === undefined ? done : `${done}（${reason}）`,
    // 塗れなかった所は、引きずっているあいだの灰色で見えている
    AppliedPartly: done,
    Denied: `できなかった：${reason ?? ""}`,
    Rejected: `受け付けなかった：${reason ?? ""}`,
    NotImplemented: "まだ使えない",
  };
  showToolMessage(text[outcome]);
  if (MAP_COMMANDS.has(command.kind)) {
    cursorTag.settle(outcome === "Denied" || outcome === "Rejected" ? (reason ?? "") : null);
  }
  // test:wasm が読む
  toolMessage.dataset.command = command.kind;
  toolMessage.dataset.outcome = outcome;
  toolMessage.dataset.count = String(Number(toolMessage.dataset.count ?? 0) + 1);
}

const undoHistory = setupUndo({
  undo: element<HTMLButtonElement>("#undo"),
  redo: element<HTMLButtonElement>("#redo"),
  send: (action) => send({ kind: action }),
  done: DONE,
  now: () => Number(hud.dataset.tick ?? 0),
});

/** 取り消しかやり直しで街が移った。引きかけの操作は、なくなった道路や駅を指しうるので捨てる。 */
function showMoved(move: HistoryMove): void {
  fireMarks.reset();
  cancelTool();
  // tick が戻ると、前に問い合わせた tick からの間が空かなくなるので、すぐ問い合わせ直せるようにする
  probeAskedTick = Number.NEGATIVE_INFINITY;
  bulldozeAskedTick = Number.NEGATIVE_INFINITY;
  railAskedTick = Number.NEGATIVE_INFINITY;
  forgetProbes();
  showToolMessage(movedText(move, DONE[move.command]));
  // test:wasm が読む
  toolMessage.dataset.command = move.action;
  toolMessage.dataset.outcome = "Applied";
  toolMessage.dataset.count = String(Number(toolMessage.dataset.count ?? 0) + 1);
}

const ZOOM_BUTTON_FACTOR = 1.5;
function zoomByButton(factor: number): void {
  const vp = viewport();
  camera.zoomAt(vp.width / 2, vp.height / 2, factor, vp);
}
zoomInButton.addEventListener("click", () => zoomByButton(ZOOM_BUTTON_FACTOR));
zoomOutButton.addEventListener("click", () => zoomByButton(1 / ZOOM_BUTTON_FACTOR));

/** 速度を変える。止めているときは、選んだ速度で動かしはじめる。 */
function setSpeed(speed: number): void {
  sendCommand({ kind: "SetSimSpeed", speed });
  if (paused) {
    setPaused(false);
  }
}
for (const button of speedButtons) {
  button.addEventListener("click", () => {
    setSpeed(Number(button.dataset.speed));
  });
}

worker.addEventListener("message", (event: MessageEvent<unknown>) => {
  const message = event.data;
  if (!isWorkerToMain(message)) {
    return;
  }
  if (message.kind === "download") {
    loadingScreen.advance((p) => p.download(message.ratio));
    if (message.ratio === 1) {
      loadingScreen.explain(null);
    }
    return;
  }
  if (message.kind === "chunks") {
    for (const chunk of store.receive(message.chunks)) {
      renderer?.upload(chunk);
      labels.setChunkTiles(chunk.cx, chunk.cy, chunk.tiles);
    }
    firstSteps.chunks(store.all());
    refreshLandOffer();
    return;
  }
  if (message.kind === "layer-chunks") {
    if (activeLayers.includes(message.layer)) {
      // 画面が捨てた直後に届いたチャンクは、手元の地形と一緒に捨てる
      for (const c of message.chunks.filter((c) => store.get(c.cx, c.cy) !== undefined)) {
        renderer?.layers.upload(message.layer, c.cx, c.cy, c.version, new Uint8Array(c.values));
      }
    }
    return;
  }
  if (message.kind === "traffic") {
    // test:wasm が読む
    mapCanvas.dataset.trafficValues = String(++trafficValues);
    if (theme === "traffic") {
      trafficLines.setValues(message.revision, new Uint8Array(message.values));
    }
    return;
  }
  if (message.kind === "roads") {
    turnLanes = parseTurnLanes(message.turnLanes);
    const builtLanes = builtTurnLanes(turnLanes);
    roads = roadMeshes(message.segments, message.nodes, builtLanes);
    roadIndex = buildRoadIndex(message.segments, message.nodes);
    roadSegments = message.segments;
    roadsRevision = message.revision;
    if (usesDayWaiting()) {
      askDayWaiting();
    }
    // 道路網が変わったら、交通の主題図の線も作り直す。新しい網の値が届くまでは描かない
    trafficLines.setRoads(message.revision, message.segments, message.nodes);
    detail.setRoads(message.segments, message.nodes, builtLanes);
    crosswalks = crosswalkArms(message.segments, message.nodes);
    roadNodes = message.nodes;
    junctions = signalJunctions(roadNodes, signalLights);
    refreshIdleTools();
    firstSteps.roads(message.segments, message.nodes);
    if (frameStart) {
      frameStart = false;
      const end = highwayEnd(message.segments, message.nodes);
      if (end !== null) {
        camera.zoom = START_ZOOM;
        const at = startView(end, START_CENTER, viewport(), START_ZOOM);
        camera.x = at.x;
        camera.y = at.y;
      }
    }
    frameCity("roads");
    // test:wasm が読む
    mapCanvas.dataset.turnLanes = String(builtLanes.size);
    mapCanvas.dataset.removedCrosswalks = String(crosswalks.filter((arm) => arm.removed).length);
    updatePreview();
    renderer?.roads.setRoads(roads);
    labels.setRoads(message.segments);
    // test:wasm が読む
    mapCanvas.dataset.roadRevision = String(message.revision);
    mapCanvas.dataset.roadSegments = String(message.segments.length / SEGMENT_STRIDE);
    return;
  }
  if (message.kind === "rail") {
    // 線路が変わったら、途切れた所も変わりうる
    if (String(cityTracks) !== String(message.tracks)) {
      railBreaks.clear();
    }
    cityTracks = message.tracks;
    const tracks = parseTracks(message.tracks);
    const stations = parseStations(message.stations);
    trainPaths.receive(message.trainPaths);
    railCuts = nodeCuts(tracks);
    rail = railMeshes(tracks, stations, parseCrossovers(message.crossovers));
    renderer?.roads.setRail(rail);
    railStations = stations;
    platformCrowd.setStations(stations);
    stationCrowdAt = Number.NEGATIVE_INFINITY;
    refreshIdleTools();
    if (tool.kind === "none" && cursor !== null) {
      updatePreview();
    }
    const crossings = parseCrossings(message.crossings);
    crossingBase = crossingMeshes(crossings);
    detail.setCrossings(crossings.map((c) => c.at));
    renderer?.roads.setCrossings(crossingBase);
    crossingInfo = new Map(crossings.map((c) => [`${c.at.x},${c.at.y}`, c]));
    closedKey = null;
    railLines = parseLines(message.lines);
    lineMeshesLast = lineMeshes(railLines, railCuts);
    busNetwork = parseBusNetwork(message.buses);
    changeWalks = parseChanges(message.changes);
    mapCanvas.dataset.changeWalks = String(changeWalks.length);
    renderer?.roads.setBusStops(busStopMesh(busNetwork));
    busDraft = adoptBusLines(busDraft, busNetwork.lines, knownBusLines);
    if (tool.kind === "bus" || holdsBusStreet()) {
      updatePreview();
    }
    renderer?.roads.setRailLines(lineMeshesLast);
    const making = lineDraft.pending !== null;
    lineDraft = adoptCreated(lineDraft, railLines, knownLines);
    // 延ばしていた路線が消えるか、環状になったら、延ばすのをやめる
    if (lineDraft.extend !== null) {
      const target = extendTarget(lineDraft, railLines);
      if (target === null || target.looped) {
        lineDraft = EMPTY_DRAFT;
        if (target?.looped === true) {
          showToolMessage(LOOPED_NOTICE);
        }
      }
    }
    // 駅を挿していた路線が消えたら、挿すのをやめる
    if (lineDraft.insert !== null && insertTarget(lineDraft, railLines) === null) {
      lineDraft = EMPTY_DRAFT;
    }
    showLines();
    if (making && lineDraft.extend !== null) {
      // 引いただけでは 1 本も走らないので、本数を決める所を見せる。狭い画面では地図を覆うので、ボタンの印だけにする
      setOpenLine(lineKey(lineDraft.extend));
      if (roomForLines.matches) {
        linesPopover.open();
      }
    }
    if (tool.kind === "line") {
      updatePreview();
    }
    rebuildTransit();
    updateRailNotices();
    // test:wasm が読む
    mapCanvas.dataset.railTracks = String(tracks.length);
    mapCanvas.dataset.railHighTracks = String(tracks.filter((t) => t.a.high || t.b.high).length);
    mapCanvas.dataset.railStations = String(stations.length);
    mapCanvas.dataset.railCrossings = String(crossings.length);
    mapCanvas.dataset.railLines = String(railLines.length);
    mapCanvas.dataset.busLines = busNetwork.lines
      .map((l) => `${l.stations.length}${l.looped ? "o" : ""}`)
      .join(",");
    mapCanvas.dataset.busStops = busNetwork.stops.map((s) => `${s.at.x},${s.at.y}`).join(" ");
    mapCanvas.dataset.railRevision = String(message.revision);
    return;
  }
  if (message.kind === "rail-stats") {
    railStats = parseRailStats(message.tick, message.stats);
    gaveUpWindow.update(railStats.tick, railStats.gaveUp);
    recentRides.update(railStats);
    busStats = parseBusStats(message.buses);
    lineMoney.update([...railStats.lines, ...busStats.lines]);
    mapCanvas.dataset.busRunning = busStats.lines.map((l) => l.running).join(",");
    rebuildTransit();
    updateRailNotices();
    // test:wasm が読む
    mapCanvas.dataset.railStats = railStats.stations
      .map((st) => `${st.households}/${st.carless}/${st.waiting}`)
      .join(",");
    return;
  }
  if (message.kind === "rail-probe") {
    const { x0, y0, x1, y1, high, reason, cost, ramps } = message;
    railShown = { key: railKey(x0, y0, x1, y1, high), reason, cost, ramps };
    updatePreview();
    return;
  }
  if (message.kind === "day-waiting") {
    dayWaiting = message;
    if (holdsBusStreet()) {
      updatePreview();
    }
    return;
  }
  if (message.kind === "turn-lane-waits") {
    turnLaneWaits = message;
    if (tool.kind === "turn-lane") {
      updatePreview();
    }
    return;
  }
  if (message.kind === "bus-probe") {
    busShown = message;
    if (tool.kind === "bus") {
      updatePreview();
    }
    return;
  }
  if (message.kind === "road-probe") {
    roadProbe.receive(message.key, parseRoadProbe(message.info));
    updatePreview();
    return;
  }
  if (message.kind === "mover-paths") {
    moverPaths.receive(message.data);
    return;
  }
  if (message.kind === "signals") {
    signals = signalGeometry(message.lights);
    signalLights = message.lights;
    // 灯火の色が変わるたびに届くので、信号のある交差点が変わったときだけ描き直す
    const next = signalJunctions(roadNodes, signalLights);
    const changed = next.some((j, i) => j.lit !== junctions[i]?.lit);
    junctions = next;
    if (changed) {
      refreshIdleTools();
    }
    if (tool.kind === "signal" && changed) {
      updatePreview();
    }
    detail.setSignals(message.lights);
    renderer?.roads.setSignals(signals);
    // test:wasm が読む
    mapCanvas.dataset.signalArms = String(message.lights.length / SIGNAL_STRIDE);
    return;
  }
  if (message.kind === "buildings") {
    buildings = buildingMeshes(message.buildings, message.facilities, message.lots);
    cityBuildings = message.buildings;
    cityFacilities = message.facilities;
    frameCity("buildings");
    if (tool.kind === "none" && cursor !== null) {
      updatePreview();
    }
    firstSteps.facilities(message.facilities);
    facilitySites = [];
    for (let i = 0; i + FACILITY_STRIDE <= message.facilities.length; i += FACILITY_STRIDE) {
      const [x0 = 0, y0 = 0, x1 = 0, y1 = 0] = message.facilities.slice(i, i + 4);
      facilitySites.push({ min: { x: x0, y: y0 }, max: { x: x1, y: y1 } });
    }
    detail.setBuildings(message.buildings, message.lots);
    const lots = parseLots(message.lots);
    parkedCars.setLots(lots);
    renderer?.roads.setBuildings(buildings);
    labels.setBuildings(message.buildings, message.facilities, lots);
    const stats = parseCityStats(message.stats);
    unsupplied = unsuppliedCount(message.buildings);
    renderCityStats(stats, unsupplied, message.tick);
    cityStats = stats;
    refreshUtilityNotices();
    demand = [...stats.demand];
    updateDemandTheme();
    // test:wasm が読む
    mapCanvas.dataset.firstBuilding = Array.from(message.buildings.subarray(0, 4)).join(",");
    // 最初の建物の屋根を置く本体の長方形（駐車場に切り欠いた所を除く）
    const [fx0 = 0, fy0 = 0, fx1 = 0, fy1 = 0, fzone = 0, flevel = 1] = message.buildings.subarray(
      0,
      6,
    );
    const firstLot = lots.get(lotKey(fx0, fy0));
    const roof = roofBody(
      fx0,
      fy0,
      fx1,
      fy1,
      firstLot,
      homeCount(fzone, flevel, siteOf(fx0, fy0, fx1, fy1), firstLot),
    );
    mapCanvas.dataset.firstRoof =
      roof === undefined ? "" : [roof.minX, roof.minY, roof.maxX, roof.maxY].join(",");
    mapCanvas.dataset.unsupplied = String(unsuppliedCount(message.buildings));
    mapCanvas.dataset.facilities = String(message.facilities.length / FACILITY_STRIDE);
    return;
  }
  if (message.kind === "parked") {
    parkedCars.setParked(parseParked(message.data));
    labels.setIndoorParked(parseIndoorParked(message.data));
    return;
  }
  if (message.kind === "cityStats") {
    // 建物の表が変わらないまま動いた需要と内訳
    const stats = parseCityStats(message.stats);
    refreshProbe(message.tick);
    renderCityStats(stats, unsupplied, message.tick);
    cityStats = stats;
    refreshUtilityNotices();
    demand = [...stats.demand];
    updateDemandTheme();
    return;
  }
  if (message.kind === "finance") {
    finance = parseFinance(message.values);
    if (finance !== null) {
      financePanel.update(finance);
      refreshUtilityNotices();
    }
    return;
  }
  if (message.kind === "happiness-causes") {
    renderHappinessCauses(message.causes, message.tick);
    return;
  }
  if (message.kind === "overview") {
    overview = parseOverview(message.overview);
    milestone = overview.milestone;
    markLocked(toolButtons, milestone);
    renderOverview(overview);
    announce(renderGoals(message.goals, overview.population));
    noticeCenter.set("debt", debtNotices(overview.publicFunding));
    fires = parseFires(message.fires);
    fireMarks.update(fires);
    ownedLand = parseLand(message.land);
    labels.setFires(fires.burning);
    noticeCenter.set("fire", fireNotices(fires));
    refreshLandOffer();
    firstSteps.population(overview.population);
    lotShortageSince = trackLotShortage(lotShortageSince, message.lotShortage, message.tick);
    latestTick = message.tick;
    refreshProbe(message.tick);
    const carless = parseCarless(message.carless);
    setCarlessByFee(carlessByFee(carless));
    const isolated = parseIsolated(message.isolated);
    const stats = cityStats;
    worthConnecting = isolated.filter((f) => stats !== null && mainRunsLow(stats, f.kind));
    setCutFacilities(worthConnecting.map((f) => f.kind));
    noticeCenter.setCut(worthConnecting);
    noticeCenter.set(
      "growth",
      growthNotices(
        parseGrowthBlocks(message.overview),
        parseStalls(message.stalls),
        isolated,
        persistedLotShortage(lotShortageSince, message.tick),
        parseParkingShortage(message.parkingShortage),
        carless,
      ),
    );
    return;
  }
  if (message.kind === "outcome") {
    const sent = sentCommands.get(message.id);
    const command = sent?.kind;
    sentCommands.delete(message.id);
    if (ghost !== null && ghost.sent === message.id) {
      ghost.sent = null;
      if (message.outcome === "Applied") {
        dropGhost();
        updatePreview();
      }
    }
    const chain = chained.get(message.id);
    chained.delete(message.id);
    if (
      chain !== undefined &&
      message.outcome !== "Applied" &&
      message.outcome !== "AppliedPartly"
    ) {
      const fromEnd = (t: Tile | null) => t?.x === chain.end.x && t.y === chain.end.y;
      // 結果が届く前に続きを引いていたら、その続きが断られたときに戻る先も付け替える
      for (const later of chained.values()) {
        if (fromEnd(later.start)) {
          later.start = chain.start;
        }
      }
      if (fromEnd(roadStart)) {
        roadStart = chain.start;
        updatePreview();
      }
    }
    forgetProbes();
    // 路線を作れなかったら、最初の駅を選んだ状態に戻す
    if (command === "CreateBusLine" && message.outcome !== "Applied") {
      busDraft = { ...busDraft, pending: false };
    }
    if (command === "CreateLine" && message.outcome !== "Applied") {
      lineDraft = abandonPending(lineDraft);
      showLines();
      updatePreview();
    }
    if (
      (command === "SetTaxRate" ||
        command === "SetParkingFee" ||
        command === "SetFare" ||
        command === "SetPolicy" ||
        command === "SetLoan") &&
      message.outcome !== "Applied"
    ) {
      financePanel.rejected();
    }
    if (command === "SetLineFare" && message.outcome !== "Applied") {
      lineMoney.forgetPresses();
    }
    if (sent !== undefined && command !== "SetSimSpeed") {
      showOutcome(sent, message.outcome, message.reason);
      const breaks = parseRailBreaks(message.railGaps, message.railTurns);
      if (breaks !== null && tool.kind === "line") {
        showRailBreaks(breaks);
      }
    }
    if (command === "SetOneWay") {
      requestInspect();
    }
    return;
  }
  if (message.kind === "history") {
    undoHistory.update(message);
    if (message.moved !== null) {
      lineMoney.forgetPresses();
      forgetMilestones();
      forgetGoals();
      showMoved(message.moved);
    }
    return;
  }
  if (message.kind === "feedback") {
    feedbackWaiter?.resolve({ state: message.state, commands: message.commands });
    feedbackWaiter = null;
    return;
  }
  if (message.kind === "service-probe") {
    probeWaiting = false;
    probe = message;
    updatePreview();
    return;
  }
  if (message.kind === "bulldoze-preview") {
    bulldozeWaiting = false;
    const { x0, y0, x1, y1, info } = message;
    bulldozeShown = { key: `${x0},${y0},${x1},${y1}`, preview: parseBulldozePreview(info) };
    updatePreview();
    return;
  }
  if (message.kind === "inspect") {
    // 押し直したあとに、前の問い合わせの答えが遅れて届くことがある
    const result = applyInspectReply(inspected, message.query, message.info);
    if (!result.stale) {
      if (result.view === null && roadEnds !== null) {
        inspected = { kind: "road", ends: roadEnds };
        roadEnds = null;
        requestInspect();
        return;
      }
      inspected = result.query;
      const road = result.view?.kind === "road" ? parseRoadDetail(message.detail) : null;
      roadEnds =
        road === null
          ? null
          : [
              Math.floor(road.line.ax),
              Math.floor(road.line.ay),
              Math.floor(road.line.bx),
              Math.floor(road.line.by),
            ];
      inspector.show(result.view);
      showInspected(result.view, message.detail);
      revealTapped(result.view !== null);
    }
    return;
  }
  if (message.kind === "feedback-error") {
    feedbackWaiter?.reject(new Error(message.message));
    feedbackWaiter = null;
    return;
  }
  if (message.kind === "dev-spawned") {
    devWalks?.spawned(message.count);
    return;
  }
  if (message.kind === "error") {
    fail(`WASM を動かせなかった：${message.message}`);
    return;
  }
  roadCosts = parseRoadCostTable(message.roadCosts);
  services = parseServiceTable(message.serviceTable);
  drawToolPictures(toolButtons, services);
  turnLaneCost = message.turnLaneCost;
  priceTurnLane(toolButtons, turnLaneCost);
  markUnaffordable(toolButtons, money);
  markLocked(toolButtons, milestone);
  labels.setSeed(message.seed);
  let reader: SnapshotReader;
  try {
    reader = new SnapshotReader(message.memory, message.snapshotOffset);
  } catch (error) {
    fail(`三重バッファを読めない：${String(error)}`);
    return;
  }
  // 遊ぶ人には、うまく動いているあいだは何も出さない
  const running = DEV_TOOLS ? `動いている（スレッド ${message.threads} 本）` : "";
  status.textContent = [running, mapError ?? ""].filter((s) => s !== "").join("。");
  status.dataset.state = "running";
  status.dataset.n = String(message.n);
  status.dataset.sum = String(message.sum);
  status.dataset.threads = String(message.threads);
  status.dataset.workerIsolated = String(message.crossOriginIsolated);
  startDrawing(reader);
});

worker.addEventListener("error", (event) => {
  // スクリプトを取れなかったときの知らせには、message がない
  fail(["Worker を起こせなかった", event.message].filter(Boolean).join("："));
});
