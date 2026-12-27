// 路線の一覧。鉄道の道具の帯の中に出し、路線ごとに色、駅の並び、本数と上限、止まっている印を見せる。
// 本数は 1 ずつ上げ下げできる。運賃と収支の行は line-money.ts が作る。路線を延ばす、駅を挿す、消すこともここから行う。

import type { LineMoney } from "./line-money.ts";
import { type LineRef, removeLineCommand, setLineTrainsCommand } from "./map/line-tool.ts";
import {
  isBusLine,
  lineColorCode,
  lineLimit,
  lineName,
  MAX_LINE_TRAINS,
  moveMinutes,
  type RailLineInfo,
  stationChain,
  type ZoneShare,
} from "./map/lines.ts";
import type { Tile } from "./map/roads.ts";
import type { CommandMessage } from "./protocol/messages.ts";

export type LineRow = {
  name: string;
  /** 駅の並び。 */
  stops: string;
  /** 本数と上限の文。 */
  trains: string;
  /** 運転間隔の文。走る列車がなければ空。 */
  headway: string;
  /** 止まっている、走れない、などの注意。なければ空。 */
  warning: string;
  /** 本数を 1 つ上げられるか。 */
  canAdd: boolean;
  /** 本数を 1 つ下げられるか。 */
  canSubtract: boolean;
};

/**
 * 上限が 0 の理由の文。待てる所が 2 つ未満か、ほかの路線と共有する区画の枠の分け前がないかを言う。
 */
export function capZeroReason(line: RailLineInfo): string {
  const names = line.sharedWith.map((l) => lineName(l.index)).join("、");
  const shared = names !== "" ? `この路線は${names}と進路を共有していて、` : "";
  if (line.waitPlaces < 2 || names === "") {
    return `${shared}待てる所が足りないので走れない（待てる所 ${line.waitPlaces}、2 つ以上いる）`;
  }
  return `${shared}共有する所に止まれる列車の枠が回ってこないので走れない（同じ所を使う路線を減らすと走れる）`;
}

/**
 * 終点の駅で折り返せる本数で走らせる本数を抑えている理由の文。どの終点で、ホームがいくつあり、ほかの路線と
 * 分け合っているかを言う。抑えている駅が路線の終点でないときは、ほかの路線が折り返すホームを通り抜けている。
 */
export function turnLimitReason(line: RailLineInfo, nameOf: (station: Tile) => string): string {
  const t = line.turnLimit;
  if (t === null) {
    return `終点の駅で折り返せるのは ${line.turnCap} 本まで`;
  }
  const shared =
    t.sharedLines > 0 ? `。同じホームを使うほかの路線（${t.sharedLines} 本）と分け合っている` : "";
  const ends = line.looped ? [] : [line.stations[0], line.stations[line.stations.length - 1]];
  const terminal = ends.some((s) => s !== undefined && s.x === t.station.x && s.y === t.station.y);
  if (!terminal) {
    return `${nameOf(t.station)}でほかの路線が折り返すホームを通るので、走らせるのは ${line.turnCap} 本まで（増やしてもホームの手前に並ぶだけ）${shared}`;
  }
  const head = `終点の${nameOf(t.station)}で折り返せるのは ${line.turnCap} 本まで`;
  const platforms =
    t.platforms >= 2
      ? "（ホーム 2 つを交互に使っても足りない。増やしても終点の手前に並ぶだけ）"
      : "（駅の線路をほかにも通る列車があるので、着いたホーム 1 つで折り返す。ほかに通る列車がなければ 2 つ使える）";
  return `${head}${platforms}${shared}`;
}

/** 区画の枠の分け方を言う文。 */
function zoneShareText(z: ZoneShare): string {
  const others = z.sharedLines > 0 ? ` を ${z.sharedLines + 1} 本の路線で分け、` : "、";
  return `共有する所に止まれる列車の枠 ${z.room}${others}この路線の分は ${z.share}`;
}

/**
 * 上限が決めた本数より小さいとき、その上限を決めているものの文。待てる所の数か、共有の区画の枠の分け前を言う。
 * 区画の分け直しで折り返せる本数を分までに抑えているときは、その分け前を言う。
 */
export function capLimitReason(line: RailLineInfo): string {
  const c = line.capLimit;
  if (c === null) {
    return `走らせられるのは ${line.cap} 本まで`;
  }
  if (c.kind === "zone") {
    return `${zoneShareText(c)}なので、走らせられるのは ${line.cap} 本まで（増やしても区画の手前で待つだけ）`;
  }
  return `待てる所が ${line.waitPlaces} 個なので、走らせられるのは ${line.cap} 本まで`;
}

/** 路線 1 本の一覧の行に出す文。 */
export function lineRow(line: RailLineInfo, nameOf: (station: Tile) => string): LineRow {
  let warning = "";
  if (line.stopped) {
    warning = "止まっている（線路がつながっていない）";
  } else if (line.cap === 0) {
    warning = `列車を走らせられない（本数の上限が 0）。${capZeroReason(line)}`;
  } else if (line.trains > line.allowed) {
    let why = "";
    if (line.turnCap < line.cap) {
      const zone = line.turnLimit === null && line.turnZone !== null ? line.turnZone : null;
      why =
        zone !== null
          ? `。${zoneShareText(zone)}なので、走らせるのは ${line.turnCap} 本まで`
          : `。${turnLimitReason(line, nameOf)}`;
    } else if (line.trains > line.cap) {
      why = `。${capLimitReason(line)}`;
    }
    warning = `決めた本数 ${line.trains} のうち、走らせるのは ${line.allowed} 本${why}`;
  }
  return {
    name: lineName(line.index),
    stops: isBusLine(line)
      ? `停留所 ${line.stations.length}${line.looped ? "・環状" : ""}`
      : stationChain(line, nameOf),
    trains: isBusLine(line) ? `${line.trains} 台` : `本数 ${line.trains} / 上限 ${lineLimit(line)}`,
    headway:
      line.stopped || line.allowed === 0 || line.headway === 0
        ? ""
        : `運転間隔 ${moveMinutes(line.headway)}・1 周 ${moveMinutes(line.roundTrip)}`,
    warning,
    canAdd: line.trains < Math.min(lineLimit(line), MAX_LINE_TRAINS),
    canSubtract: line.trains > 0,
  };
}

export type LinePanelHandlers = {
  send: (command: CommandMessage) => void;
  /** 路線を延ばす道具にする。 */
  extend: (line: LineRef) => void;
  /** 路線の途中に駅を挿す道具にする。 */
  insert: (line: LineRef) => void;
};

export function element<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className?: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  if (className !== undefined) {
    el.className = className;
  }
  if (text !== undefined) {
    el.textContent = text;
  }
  return el;
}

const SVG = "http://www.w3.org/2000/svg";
export function icon(id: string): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("class", "icon");
  svg.setAttribute("aria-hidden", "true");
  const use = document.createElementNS(SVG, "use");
  use.setAttribute("href", `#${id}`);
  svg.append(use);
  return svg;
}

export function iconButton(id: string, label: string, onClick: () => void): HTMLButtonElement {
  const button = element("button", "line-button");
  button.type = "button";
  button.ariaLabel = label;
  button.title = label;
  button.append(icon(id));
  button.addEventListener("click", onClick);
  return button;
}

/** 絵だけの部品に、読み上げと title の文を付ける。 */
function describe(el: HTMLElement, label: string): void {
  el.role = "img";
  el.ariaLabel = label;
  el.title = label;
}

/** 絵に添える数。読み上げと title には、何の数かの文を置く。 */
export function figure(id: string, text: string, label: string): HTMLElement {
  const el = element("span", "line-figure");
  describe(el, label);
  el.append(icon(id), text);
  return el;
}

/** 止まる所を丸で並べるのはこの数まで。超えるぶんは、あいだを省いて数を添える。 */
const MAX_STOP_DOTS = 8;

/** 並べる丸の数と、省いたときに添える止まる所の数（省かなければ null）。 */
export function stopDots(stations: number): { dots: number; total: number | null } {
  return stations <= MAX_STOP_DOTS
    ? { dots: stations, total: null }
    : { dots: MAX_STOP_DOTS, total: stations };
}

/** 路線の形。路線の色の線に、止まる所を丸で並べる。環状なら両端をつなぐ印を添える。 */
function lineStrip(line: RailLineInfo, row: LineRow, nameOf: (station: Tile) => string) {
  const strip = element("div", "line-stops");
  describe(strip, row.stops);
  const name = (at: Tile | undefined) => {
    if (at !== undefined && !isBusLine(line)) {
      strip.append(element("span", "line-end", nameOf(at)));
    }
  };
  name(line.stations[0]);
  const track = element("span", "line-track");
  const { dots, total } = stopDots(line.stations.length);
  for (let i = 0; i < dots; i++) {
    track.append(element("i"));
  }
  strip.append(track);
  if (total !== null) {
    strip.append(String(total));
  }
  if (line.looped) {
    strip.append(icon("i-rotate"));
  } else {
    name(line.stations[line.stations.length - 1]);
  }
  return strip;
}

/** 一覧を書き直す。`extending` は、いま延ばしている路線。 */
export function renderLines(
  list: HTMLElement,
  lines: readonly RailLineInfo[],
  nameOf: (station: Tile) => string,
  extending: LineRef | null,
  inserting: LineRef | null,
  handlers: LinePanelHandlers,
  money: LineMoney,
): void {
  list.replaceChildren();
  money.clear();
  list.dataset.count = String(lines.length);
  const isRef = (at: LineRef | null, ref: LineRef) =>
    String(at?.index === ref.index && at.generation === ref.generation);
  for (const line of lines) {
    const row = lineRow(line, nameOf);
    const ref: LineRef = { index: line.index, generation: line.generation };
    const bus = isBusLine(line);
    const item = element("li");
    item.dataset.line = `${line.index}.${line.generation}`;
    item.dataset.stopped = String(line.stopped);
    item.dataset.trains = String(line.trains);
    item.dataset.cap = String(line.cap);
    item.style.setProperty("--line-color", lineColorCode(line.index));
    const badge = element("span", "line-badge");
    badge.append(icon(bus ? "i-bus" : "i-train"));

    const stepper = element("div", "line-stepper");
    const minus = iconButton("i-minus", `${row.name}の本数を減らす`, () =>
      handlers.send(setLineTrainsCommand(ref, line.trains - 1)),
    );
    minus.disabled = !row.canSubtract;
    const plus = iconButton("i-plus", `${row.name}の本数を増やす`, () =>
      handlers.send(setLineTrainsCommand(ref, line.trains + 1)),
    );
    plus.disabled = !row.canAdd;
    // 作ったばかりの路線は 1 本も走らないので、次に押す所を示す
    plus.toggleAttribute("data-next", line.trains === 0 && row.canAdd);
    const count = element("span", "line-count", String(line.trains));
    describe(count, row.trains);
    if (!bus) {
      count.append(element("small", "", `/${lineLimit(line)}`));
    }
    stepper.append(minus, count, plus);

    const actions = element("div", "line-actions");
    // 環状にした路線は延ばせない
    if (!line.looped) {
      const extend = iconButton(
        "i-line-extend",
        bus ? `${row.name}を延ばす` : `${row.name}の端に駅を足す`,
        () => handlers.extend(ref),
      );
      extend.setAttribute("aria-pressed", isRef(extending, ref));
      actions.append(extend);
    }
    if (!bus) {
      const insert = iconButton("i-line-insert", `${row.name}の途中に駅を挿す`, () =>
        handlers.insert(ref),
      );
      insert.setAttribute("aria-pressed", isRef(inserting, ref));
      actions.append(insert);
    }
    actions.append(
      iconButton("i-trash", `${row.name}を消す`, () => handlers.send(removeLineCommand(ref))),
    );
    item.append(badge, element("span", "line-name", row.name), stepper, actions);

    const shape = element("div", "line-shape");
    shape.append(lineStrip(line, row, nameOf));
    if (row.headway !== "") {
      shape.append(
        figure(
          "i-clock",
          `間隔 ${moveMinutes(line.headway)}`,
          `${row.headway}（来るまでの間と、1 周にかかる時間）`,
        ),
      );
    }
    item.append(shape, money.row(ref, row.name));
    if (row.warning !== "") {
      const warning = element("span", "line-warn");
      warning.dataset.warning = line.stopped ? "stopped" : "limit";
      const ban = element("span", "line-ban");
      ban.append(icon(line.stopped ? "i-rail" : bus ? "i-bus" : "i-train"));
      warning.append(ban, element("span", "", row.warning));
      item.append(warning);
    }
    list.append(item);
  }
  money.refresh();
}
