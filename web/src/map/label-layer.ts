// 地図のラベルを、地図の上に重ねた Canvas 2D に描く。字は 1 つのラベルごとに画像にして覚えておき、
// 描くときは画像を並べるだけにする。置き場所を求め直すのは、データが変わったときとカメラが動いたときだけで、
// 止まっていて出し入れの途中でもないときは何も描き直さない。

import { TILE_WATER } from "../protocol/messages.ts";
import {
  drawBurning,
  drawSymbol,
  facilityOwner,
  layoutSymbols,
  type PlacedSymbol,
  SYMBOL_BORDER,
  symbolBox,
  symbolLook,
} from "./facility-symbols.ts";
import {
  type CameraView,
  type Candidate,
  type DistrictLabel,
  districtCandidates,
  districtLabels,
  type FacilityLabel,
  facilityCandidates,
  facilityLabels,
  indoorChanged,
  LabelFader,
  type LabelSize,
  nextLabelStage,
  type Obstacle,
  type ParkingLabel,
  parkingCandidates,
  parkingLabels,
  placeLabels,
  type RoadRun,
  roadCandidates,
  roadRuns,
  STAGE_STANDARD,
  styleKey,
  type TextStyle,
  type Viewport,
} from "./labels.ts";
import type { Lot } from "./lots.ts";
import { chunkOf, segmentRoadName } from "./names.ts";
import type { Tile } from "./roads.ts";
import {
  drawStationCrowd,
  groupCrowd,
  pillBox,
  type StationCrowd,
  sameCrowds,
} from "./station-crowd.ts";
import { segmentAt } from "./targets.ts";
import type { TransitText } from "./transit.ts";

/** 施設の種類の番号のうち駅（ServiceKind::Station）。 */
const STATION_KIND = 5;

const FONT_FAMILY = '"Hiragino Sans", "Noto Sans JP", system-ui, sans-serif';
const HALO = "#ffffff";
// 公共交通の主題図の文字（駅の徒歩圏の世帯の数）。交通の系統の灰青より濃い色にする
const TRANSIT_TEXT_PX = 12;
const TRANSIT_TEXT_COLOR = "#3c4a5c";
// この倍率より引くと、車を持てない世帯の数を省いて、世帯の数だけにする
const TRANSIT_FULL_TEXT_ZOOM = 3;
const SHIELD_COLOR = "#1e7b4a";
const SHIELD_RADIUS = 5;
const SHIELD_BORDER = 1.5;
const SHIELD_PAD_X = 5;
const SHIELD_PAD_Y = 3;
// 縦書きの 1 字の送り（字の大きさに掛ける）
const VERTICAL_ADVANCE = 1.05;
// 覚えておく画像の数の上限。超えたら全部捨てて作り直す
const MAX_SPRITES = 2000;
// 地図の上に重なるパネル。見えているものの下にはラベルを置かない
// この濃さ（入れ替わりの途中の半分）より薄い記号は、ラベルを置けない範囲に入れない
const OBSTACLE_ALPHA = 0.5;
const PANEL_SELECTOR = "[data-map-panel]";

type Sprite = { image: HTMLCanvasElement; w: number; h: number };

/** 縁取りの太さ。地図の上の文字は 3.5〜4px の白の縁取りを付ける。 */
const haloWidth = (style: TextStyle) => (style.size >= 13 ? 4 : 3.5);
const font = (style: TextStyle) => `${style.weight} ${style.size}px ${FONT_FAMILY}`;

/** チャンクのマスに水があるか。地区の名前の「浜」に使う。 */
export function hasWater(tiles: Uint8Array): boolean {
  for (const t of tiles) {
    if ((t & TILE_WATER) !== 0) return true;
  }
  return false;
}

const sameNumbers = (a: ArrayLike<number>, b: ArrayLike<number>) =>
  a.length === b.length && Array.from(a).every((v, i) => v === b[i]);

export class LabelLayer {
  readonly canvas: HTMLCanvasElement;
  readonly #ctx: CanvasRenderingContext2D;
  readonly #measureCtx: CanvasRenderingContext2D;
  readonly #sprites = new Map<string, Sprite>();
  readonly #fader = new LabelFader();
  readonly #water = new Map<string, boolean>();
  #seed: string | null = null;
  #segments: ArrayLike<number> = [];
  #buildings: ArrayLike<number> = [];
  #lots: ReadonlyMap<string, Lot> = new Map();
  #facilities: ArrayLike<number> = [];
  #runs: RoadRun[] = [];
  #districts: DistrictLabel[] = [];
  #facilityLabels: FacilityLabel[] = [];
  #indoor: ReadonlyMap<string, number> = new Map();
  #parking: ParkingLabel[] = [];
  #parkingDirty = false;
  /** 建物の中の台数を出すか。駐車場の主題図のあいだだけ true にする。 */
  #parkingShown = false;
  #symbols: PlacedSymbol[] = [];
  /** 公共交通の主題図で、駅の丸の下に書く文字（徒歩圏の世帯の数）。主題図を選んでいなければ空。 */
  #transit: TransitText[] = [];
  /** 駅の真ん中の座標で引く、駅の混み具合。 */
  #crowds: ReadonlyMap<string, StationCrowd> = new Map();
  /** 燃えている建物の真ん中。 */
  #fires: readonly Tile[] = [];
  #roadsDirty = false;
  #placesDirty = false;
  #facilitiesDirty = false;
  #stage = STAGE_STANDARD;
  #viewKey = "";
  #lastFrame: number | null = null;
  #animating = false;
  #dpr = 1;
  /** 画像のための写し（image）の細かさ。画面に重ねる層では null で、画面の細かさに合わせる。 */
  readonly #imageDpr: number | null;

  constructor(canvas: HTMLCanvasElement, imageDpr: number | null = null) {
    this.canvas = canvas;
    this.#imageDpr = imageDpr;
    const ctx = canvas.getContext("2d");
    const measure = document.createElement("canvas").getContext("2d");
    if (ctx === null || measure === null) {
      throw new Error("Canvas 2D を使えない");
    }
    this.#ctx = ctx;
    this.#measureCtx = measure;
    if (imageDpr !== null) {
      return;
    }
    // パネルの開け閉め、知らせの出し入れ、大きさの変化で置き直す
    const replace = () => {
      this.#viewKey = "";
    };
    const resized = new ResizeObserver(replace);
    for (const el of document.querySelectorAll(PANEL_SELECTOR)) resized.observe(el);
    new MutationObserver((records) => {
      if (records.some((r) => this.#panelChanged(r, resized))) replace();
    }).observe(document.body, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ["hidden", "open", "class", "style"],
      attributeOldValue: true,
    });
  }

  /**
   * パネルの見え方が変わりうる変化か。毎フレーム同じ値を書き直す属性と、文字だけの書き換え
   * （時計など）は数えない。足されたパネルは大きさの変化も見る。
   */
  #panelChanged(r: MutationRecord, resized: ResizeObserver): boolean {
    if (r.type === "attributes") {
      return (
        r.target instanceof Element &&
        r.attributeName !== null &&
        r.target.getAttribute(r.attributeName) !== r.oldValue
      );
    }
    let changed = false;
    for (const node of [...r.addedNodes, ...r.removedNodes]) {
      if (!(node instanceof Element)) continue;
      changed = true;
      if (node.isConnected && node.matches(PANEL_SELECTOR)) resized.observe(node);
    }
    return changed;
  }

  /** 街の種。名前はこの種から作る。 */
  setSeed(seed: string): void {
    this.#seed = seed;
    this.#roadsDirty = true;
    this.#placesDirty = true;
    this.#facilitiesDirty = true;
  }

  setRoads(segments: ArrayLike<number>): void {
    this.#segments = segments;
    this.#roadsDirty = true;
  }

  setBuildings(
    buildings: ArrayLike<number>,
    facilities: ArrayLike<number>,
    lots: ReadonlyMap<string, Lot>,
  ): void {
    this.#buildings = buildings;
    this.#lots = lots;
    // 建物の知らせは施設が変わらなくても届く。施設が同じなら、名前と記号のずらし方を求め直さない
    if (!sameNumbers(this.#facilities, facilities)) {
      this.#facilities = facilities;
      this.#facilitiesDirty = true;
    }
    this.#placesDirty = true;
    this.#parkingDirty = true;
  }

  /** 建物の中の駐車場に停めてある台数（parseIndoorParked）。変わったときだけ置き直す。 */
  setIndoorParked(indoor: ReadonlyMap<string, number>): void {
    const before = this.#indoor;
    this.#indoor = indoor;
    if (indoorChanged(before, indoor)) {
      this.#parkingDirty = true;
    }
  }

  /** 建物の中の台数は、駐車場の主題図を選んでいるあいだだけ出す。ふだんの地図では、何の数か伝わらない。 */
  showParking(on: boolean): void {
    this.#parkingShown = on;
    // 次のフレームで描き直す
    this.#viewKey = "";
  }

  /** チャンクのマスが届いたときに、水があるかを覚える。変わったときだけ地区の名前を作り直す。 */
  setChunkTiles(cx: number, cy: number, tiles: Uint8Array): void {
    const key = `${cx},${cy}`;
    const water = hasWater(tiles);
    if (this.#water.get(key) !== water) {
      this.#water.set(key, water);
      this.#placesDirty = true;
      this.#facilitiesDirty = true;
    }
  }

  readonly #isWaterside = (cx: number, cy: number) => this.#water.get(`${cx},${cy}`) === true;
  // マスが届く前のチャンクは水辺か分からず、「浜」の地区が別の名前で出てしまうので、届くまで出さない
  readonly #known = (x: number, y: number) =>
    this.#water.has(`${chunkOf(Math.floor(x))},${chunkOf(Math.floor(y))}`);

  /**
   * 駅の名前。`min` は駅の敷地の左上のマスで、`max` は右下のマスである。駅の名前は同じ地区の駅のまとまりで決まる
   * ので、地図に出している名前（施設の名前）を引く。マスが届く前のチャンクの駅など、まだ名前がないときは null。
   */
  stationName(min: Tile, max: Tile): string | null {
    const cx = (min.x + max.x + 1) / 2;
    const cy = (min.y + max.y + 1) / 2;
    const found = this.#facilityLabels.find(
      (f) => f.kind === STATION_KIND && f.members.some((m) => m.x === cx && m.y === cy),
    );
    return found?.name ?? null;
  }

  /** マス `at` を通る道路の名前。道路がないか、街の種がまだ届いていないときは null。 */
  roadNameAt(at: Tile): string | null {
    const found = segmentAt(this.#segments, { x: at.x + 0.5, y: at.y + 0.5 }, 0);
    return found === null || this.#seed === null
      ? null
      : segmentRoadName(this.#seed, found.from, found.to, found.kind);
  }

  /** 公共交通の主題図の文字を差し替える。空にすれば消す。 */
  setTransit(texts: readonly TransitText[]): void {
    this.#transit = [...texts];
    // 次のフレームで描き直す
    this.#viewKey = "";
  }

  /** 燃えている建物の真ん中を差し替える。変わったときだけ描き直す。 */
  setFires(fires: readonly Tile[]): void {
    const same = (f: Tile, i: number) => f.x === this.#fires[i]?.x && f.y === this.#fires[i]?.y;
    if (fires.length === this.#fires.length && fires.every(same)) {
      return;
    }
    this.#fires = [...fires];
    this.#viewKey = "";
    // e2e が読む
    this.canvas.dataset.fires = String(fires.length);
  }

  /** 駅の混み具合を差し替える。見え方が変わったときだけ描き直す。 */
  setCrowds(crowds: ReadonlyMap<string, StationCrowd>): void {
    if (sameCrowds(this.#crowds, crowds)) {
      return;
    }
    this.#crowds = crowds;
    this.#viewKey = "";
  }

  /** 駅の記号に付ける混み具合。1 つずつの記号はその駅だけ、まとまりの記号はまとまりの駅を合わせる。 */
  #crowdOf(s: PlacedSymbol): StationCrowd | null {
    if (s.kind !== STATION_KIND || this.#crowds.size === 0) {
      return null;
    }
    if (s.phase === "member") {
      return groupCrowd(this.#crowds, [s]);
    }
    const group = this.#facilityLabels.find((f) => facilityOwner(f) === s.owner);
    return group === undefined ? null : groupCrowd(this.#crowds, group.members);
  }

  /** 変わったデータから、名前と駐車場の表を作り直す。作り直したものがあれば true。 */
  #rebuild(): boolean {
    let changed = false;
    if (this.#seed !== null && this.#roadsDirty) {
      this.#runs = roadRuns(this.#seed, this.#segments);
      this.#roadsDirty = false;
      changed = true;
    }
    if (this.#seed !== null && this.#placesDirty) {
      this.#districts = districtLabels(this.#seed, this.#buildings, this.#isWaterside).filter((d) =>
        this.#water.has(`${d.cx},${d.cy}`),
      );
      this.#placesDirty = false;
      changed = true;
    }
    if (this.#seed !== null && this.#facilitiesDirty) {
      this.#facilityLabels = facilityLabels(this.#seed, this.#facilities, this.#isWaterside).filter(
        (f) => this.#known(f.x, f.y),
      );
      this.#facilitiesDirty = false;
      changed = true;
    }
    if (this.#parkingDirty) {
      this.#parking = parkingLabels(this.#buildings, this.#indoor, this.#lots);
      this.#parkingDirty = false;
      changed = true;
    }
    return changed;
  }

  /** 同じ街のラベルを、画面の部品を避けずに、別の canvas へ dpr の細かさで描く。 */
  image(camera: CameraView, viewport: Viewport, dpr: number): HTMLCanvasElement {
    // 届いたばかりのチャンクの地区と施設の名前も入れる。作り直したぶんは、次の枠で画面にも出す
    if (this.#rebuild()) {
      this.#viewKey = "";
    }
    const copy = new LabelLayer(document.createElement("canvas"), dpr);
    copy.#runs = this.#runs;
    copy.#districts = this.#districts;
    copy.#facilityLabels = this.#facilityLabels;
    copy.#parking = this.#parking;
    copy.#parkingShown = this.#parkingShown;
    copy.#transit = this.#transit;
    copy.#fires = this.#fires;
    copy.#crowds = this.#crowds;
    // 段の境目の近くでは、前の段によって出るラベルが変わる
    copy.#stage = this.#stage;
    // 1 枠目で置き、出し入れの途中を飛ばして 2 枠目で濃く描く
    copy.frame(camera, viewport, 0);
    copy.frame(camera, viewport, Number.MAX_SAFE_INTEGER);
    return copy.canvas;
  }

  /** 毎フレーム呼ぶ。要るときだけ置き場所を求め直し、描き直す。 */
  frame(camera: CameraView, viewport: Viewport, now: number): void {
    const dt = this.#lastFrame === null ? 0 : now - this.#lastFrame;
    this.#lastFrame = now;
    const dpr = this.#imageDpr ?? (window.devicePixelRatio || 1);
    let changed = this.#rebuild();
    const key = `${camera.x},${camera.y},${camera.zoom},${viewport.width},${viewport.height},${dpr}`;
    if (key !== this.#viewKey) {
      this.#viewKey = key;
      changed = true;
    }
    if (dpr !== this.#dpr) {
      this.#dpr = dpr;
      this.#sprites.clear();
    }
    if (changed) {
      this.#place(camera, viewport);
    }
    const moving = this.#fader.step(dt);
    if (changed || moving || this.#animating) {
      this.#draw(camera, viewport);
    }
    this.#animating = moving;
  }

  #place(camera: CameraView, viewport: Viewport): void {
    const start = performance.now();
    this.#stage = nextLabelStage(camera.zoom, this.#stage);
    const measure = (text: string, style: TextStyle, vertical: boolean): LabelSize => {
      const s = this.#sprite(text, style, vertical);
      return { w: s.w, h: s.h };
    };
    // 記号の位置は 1 回だけ求め、名前の候補と置けない範囲と描画で使う
    this.#symbols = layoutSymbols(this.#facilityLabels, camera, viewport);
    const shown = this.#fader.shown();
    const candidates: Candidate[] = [
      ...roadCandidates(this.#runs, camera, viewport, this.#stage, measure),
      ...districtCandidates(this.#districts, camera, viewport, this.#stage, measure),
      ...facilityCandidates(
        this.#facilityLabels,
        camera,
        viewport,
        this.#stage,
        measure,
        this.#symbols,
        shown,
      ),
      ...parkingCandidates(
        this.#parkingShown ? this.#parking : [],
        camera,
        viewport,
        this.#stage,
        measure,
      ),
    ];
    // 描いている記号は、ほかのラベルを置けない範囲にする。入れ替わりの途中は、濃いほうの記号だけにする
    // （名前を置く段が切り替わる倍率 12 で、薄いほうと濃いほうが入れ替わる）。
    // 名前を添える記号は、名前の置き方で余白を外す
    const look = symbolLook(camera.zoom);
    const symbolObstacles: Obstacle[] = this.#symbols
      .filter((s) => s.alpha > OBSTACLE_ALPHA)
      .flatMap((s) => {
        const missed = this.#crowdOf(s)?.missed ?? 0;
        const pill = missed > 0 ? [pillBox(s.sx, s.sy, look.radius, missed)] : [];
        return [{ ...symbolBox(s, look.radius), owner: s.key }, ...pill];
      });
    const placed = placeLabels(candidates, shown, [...this.#readObstacles(), ...symbolObstacles]);
    this.#fader.update(placed);
    // test:wasm が読む
    const texts = placed.map((c) => c.text).join("|");
    if (this.canvas.dataset.labels !== texts) {
      this.canvas.dataset.labels = texts;
    }
    this.canvas.dataset.labelStage = String(this.#stage);
    this.canvas.dataset.placeMs = (performance.now() - start).toFixed(3);
  }

  /** 見えているパネルの範囲。置き場所を求めるたびに読み直す。 */
  #readObstacles(): Obstacle[] {
    if (this.#imageDpr !== null) {
      return [];
    }
    const map = this.canvas.getBoundingClientRect();
    const out: Obstacle[] = [];
    for (const el of document.querySelectorAll(PANEL_SELECTOR)) {
      const r = el.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) continue;
      out.push({
        x0: r.left - map.left,
        y0: r.top - map.top,
        x1: r.right - map.left,
        y1: r.bottom - map.top,
      });
    }
    return out;
  }

  #draw(camera: CameraView, viewport: Viewport): void {
    const ctx = this.#ctx;
    const dpr = this.#dpr;
    const width = Math.round(viewport.width * dpr);
    const height = Math.round(viewport.height * dpr);
    if (this.canvas.width !== width || this.canvas.height !== height) {
      this.canvas.width = width;
      this.canvas.height = height;
    } else {
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.clearRect(0, 0, width, height);
    }
    this.#drawSymbols(camera, viewport);
    this.#drawFires(camera, viewport);
    this.#drawTransit(camera, viewport);
    for (const { label, alpha } of this.#fader.items()) {
      const sprite = this.#sprite(label.text, label.style, label.vertical);
      const sx = (label.wx - camera.x) * camera.zoom + viewport.width / 2;
      const sy = (label.wy - camera.y) * camera.zoom + viewport.height / 2;
      ctx.globalAlpha = alpha * label.style.alpha;
      if (label.angle === 0) {
        // 画素の境目にそろえて、字をにじませない
        const x = Math.round((sx + label.ox) * dpr);
        const y = Math.round((sy + label.oy) * dpr);
        ctx.setTransform(1, 0, 0, 1, 0, 0);
        ctx.drawImage(sprite.image, x, y);
      } else {
        const c = Math.cos(label.angle) * dpr;
        const s = Math.sin(label.angle) * dpr;
        ctx.setTransform(c, s, -s, c, sx * dpr, sy * dpr);
        ctx.drawImage(sprite.image, label.ox, label.oy, sprite.w, sprite.h);
      }
    }
    ctx.globalAlpha = 1;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
  }

  /** 公共交通の主題図の、駅の徒歩圏の世帯の数。駅の記号の下に書く。画面の外のものは描かない。 */
  #drawTransit(camera: CameraView, viewport: Viewport): void {
    if (this.#transit.length === 0) {
      return;
    }
    const ctx = this.#ctx;
    const look = symbolLook(camera.zoom);
    ctx.setTransform(this.#dpr, 0, 0, this.#dpr, 0, 0);
    ctx.font = `600 ${TRANSIT_TEXT_PX}px ${FONT_FAMILY}`;
    ctx.textAlign = "center";
    ctx.textBaseline = "top";
    ctx.lineJoin = "round";
    ctx.lineWidth = 3.5;
    ctx.strokeStyle = HALO;
    ctx.fillStyle = TRANSIT_TEXT_COLOR;
    for (const t of this.#transit) {
      const sx = (t.x - camera.x) * camera.zoom + viewport.width / 2;
      const sy = (t.y - camera.y) * camera.zoom + viewport.height / 2 + look.radius + 4;
      if (sx < -200 || sy < -20 || sx > viewport.width + 200 || sy > viewport.height + 20) {
        continue;
      }
      const text = camera.zoom < TRANSIT_FULL_TEXT_ZOOM ? t.short : t.text;
      ctx.strokeText(text, sx, sy);
      ctx.fillText(text, sx, sy);
    }
    ctx.setTransform(1, 0, 0, 1, 0, 0);
  }

  /** 施設の丸い記号。ラベルの下に描く。画面の外のものは描かない。 */
  #drawSymbols(camera: CameraView, viewport: Viewport): void {
    const ctx = this.#ctx;
    const look = symbolLook(camera.zoom);
    const reach = look.radius + SYMBOL_BORDER + 2;
    ctx.setTransform(this.#dpr, 0, 0, this.#dpr, 0, 0);
    for (const s of this.#symbols) {
      const crowd = this.#crowdOf(s);
      // 札は記号より広く、上へはみ出すので、記号が画面の外でも札が見えることがある
      const pill = pillBox(s.sx, s.sy, look.radius, crowd?.missed ?? 0);
      const [side, below] =
        crowd !== null && crowd.missed > 0
          ? [Math.max(reach, pill.x1 - s.sx + 2), Math.max(reach, s.sy - pill.y0 + 2)]
          : [reach, reach];
      if (
        s.sx < -side ||
        s.sy < -reach ||
        s.sx > viewport.width + side ||
        s.sy > viewport.height + below
      ) {
        continue;
      }
      drawSymbol(ctx, s, look);
      if (crowd !== null) {
        ctx.globalAlpha = s.alpha;
        drawStationCrowd(ctx, s.sx, s.sy, look.radius, crowd, FONT_FAMILY);
      }
    }
    ctx.globalAlpha = 1;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
  }

  /** 燃えている建物の炎。施設の記号の上、ラベルの下に描く。画面の外のものは描かない。 */
  #drawFires(camera: CameraView, viewport: Viewport): void {
    const ctx = this.#ctx;
    const { radius } = symbolLook(camera.zoom);
    const reach = radius + SYMBOL_BORDER;
    ctx.setTransform(this.#dpr, 0, 0, this.#dpr, 0, 0);
    for (const f of this.#fires) {
      const sx = (f.x - camera.x) * camera.zoom + viewport.width / 2;
      const sy = (f.y - camera.y) * camera.zoom + viewport.height / 2;
      if (
        sx >= -reach &&
        sy >= -reach &&
        sx <= viewport.width + reach &&
        sy <= viewport.height + reach
      ) {
        drawBurning(ctx, sx, sy, radius);
      }
    }
    ctx.setTransform(1, 0, 0, 1, 0, 0);
  }

  /** ラベルの画像。文字と見た目と向きごとに 1 度だけ作る。 */
  #sprite(text: string, style: TextStyle, vertical: boolean): Sprite {
    const key = `${vertical ? "v" : "h"}|${styleKey(style)}|${text}`;
    const cached = this.#sprites.get(key);
    if (cached !== undefined) return cached;
    if (this.#sprites.size >= MAX_SPRITES) this.#sprites.clear();
    const sprite = style.shield
      ? this.#shieldSprite(text, style)
      : vertical
        ? this.#verticalSprite(text, style)
        : this.#horizontalSprite(text, style);
    this.#sprites.set(key, sprite);
    return sprite;
  }

  #canvas(w: number, h: number): { image: HTMLCanvasElement; ctx: CanvasRenderingContext2D } {
    const image = document.createElement("canvas");
    image.width = Math.max(1, Math.ceil(w * this.#dpr));
    image.height = Math.max(1, Math.ceil(h * this.#dpr));
    const ctx = image.getContext("2d");
    if (ctx === null) throw new Error("Canvas 2D を使えない");
    ctx.scale(this.#dpr, this.#dpr);
    return { image, ctx };
  }

  /** 字ごとの幅。字の間隔を空けるときは 1 字ずつ置く。 */
  #glyphWidths(
    text: string,
    style: TextStyle,
  ): { chars: string[]; widths: number[]; total: number } {
    const m = this.#measureCtx;
    m.font = font(style);
    const chars = [...text];
    if (style.spacing === 0) {
      return {
        chars: [text],
        widths: [m.measureText(text).width],
        total: m.measureText(text).width,
      };
    }
    const widths = chars.map((ch) => m.measureText(ch).width);
    const total = widths.reduce((a, b) => a + b, 0) + style.spacing * (chars.length - 1);
    return { chars, widths, total };
  }

  #horizontalSprite(text: string, style: TextStyle): Sprite {
    const halo = haloWidth(style);
    const pad = Math.ceil(halo / 2) + 1;
    const { chars, widths, total } = this.#glyphWidths(text, style);
    const w = Math.ceil(total) + pad * 2;
    const h = Math.ceil(style.size * 1.25) + pad * 2;
    const { image, ctx } = this.#canvas(w, h);
    ctx.font = font(style);
    ctx.textBaseline = "middle";
    ctx.lineJoin = "round";
    ctx.lineWidth = halo;
    ctx.strokeStyle = HALO;
    ctx.fillStyle = style.color;
    for (const pass of ["stroke", "fill"] as const) {
      let x = pad;
      chars.forEach((ch, i) => {
        if (pass === "stroke") ctx.strokeText(ch, x, h / 2);
        else ctx.fillText(ch, x, h / 2);
        x += (widths[i] ?? 0) + style.spacing;
      });
    }
    return { image, w, h };
  }

  /** 縦書き。1 字ずつ縦に積み、長音（ー）は 90 度回す。 */
  #verticalSprite(text: string, style: TextStyle): Sprite {
    const halo = haloWidth(style);
    const pad = Math.ceil(halo / 2) + 1;
    const chars = [...text];
    const step = style.size * VERTICAL_ADVANCE;
    const w = Math.ceil(style.size) + pad * 2;
    const h = Math.ceil(step * chars.length) + pad * 2;
    const { image, ctx } = this.#canvas(w, h);
    ctx.font = font(style);
    ctx.textBaseline = "middle";
    ctx.textAlign = "center";
    ctx.lineJoin = "round";
    ctx.lineWidth = halo;
    ctx.strokeStyle = HALO;
    ctx.fillStyle = style.color;
    for (const pass of ["stroke", "fill"] as const) {
      chars.forEach((ch, i) => {
        ctx.save();
        ctx.translate(w / 2, pad + step * (i + 0.5));
        if (ch === "ー" || ch === "〜" || ch === "～") ctx.rotate(Math.PI / 2);
        if (pass === "stroke") ctx.strokeText(ch, 0, 0);
        else ctx.fillText(ch, 0, 0);
        ctx.restore();
      });
    }
    return { image, w, h };
  }

  /** 高速道路の盾。緑の角丸に白い字を置き、外に白い縁を付ける。 */
  #shieldSprite(text: string, style: TextStyle): Sprite {
    const { total } = this.#glyphWidths(text, style);
    const innerW = Math.ceil(total) + SHIELD_PAD_X * 2;
    const innerH = Math.ceil(style.size * 1.2) + SHIELD_PAD_Y * 2;
    const b = SHIELD_BORDER;
    const w = innerW + b * 2 + 2;
    const h = innerH + b * 2 + 2;
    const { image, ctx } = this.#canvas(w, h);
    ctx.fillStyle = HALO;
    ctx.beginPath();
    ctx.roundRect(1, 1, innerW + b * 2, innerH + b * 2, SHIELD_RADIUS + b);
    ctx.fill();
    ctx.fillStyle = style.badge ?? SHIELD_COLOR;
    ctx.beginPath();
    ctx.roundRect(1 + b, 1 + b, innerW, innerH, SHIELD_RADIUS);
    ctx.fill();
    ctx.font = font(style);
    ctx.textBaseline = "middle";
    ctx.textAlign = "center";
    ctx.fillStyle = style.color;
    ctx.fillText(text, w / 2, h / 2);
    return { image, w, h };
  }
}
