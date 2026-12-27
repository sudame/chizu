// 路線のパネルの一覧。路線を引く道具とは別に、右下の「路線」のボタンで開く。
// ふだんは 1 本を 1 行にし、色、止まる所の数、本数、差し引きだけを見比べる。押した 1 本だけ、その下に詳細を開く。
// 詳細では、本数と運賃（line-money.ts）を変え、路線を延ばす、駅を挿す、消すことができる。

import type { LineMoney } from "./line-money.ts";
import { type LineRef, lineKey, removeLineCommand, setLineTrainsCommand } from "./map/line-tool.ts";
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
  /** 詳細を開く路線を替える。null なら閉じる。 */
  open: (key: string | null) => void;
};

/** 「路線」のボタンに付ける印。走れない路線があれば bad、まだ 1 本も走らせていない路線があれば next。 */
export function linesMark(lines: readonly RailLineInfo[]): "bad" | "next" | "" {
  if (lines.some((l) => l.stopped || l.cap === 0)) {
    return "bad";
  }
  return lines.some((l) => l.trains === 0) ? "next" : "";
}

/** `key` の路線だけ、詳細を開く。行は作り直さない。 */
export function showOpenLine(list: HTMLElement, key: string | null): void {
  for (const item of list.querySelectorAll<HTMLElement>("li")) {
    const open = item.dataset.line === key;
    item.toggleAttribute("data-open", open);
    item.querySelector(".line-head")?.setAttribute("aria-expanded", String(open));
    const body = item.querySelector<HTMLElement>(".line-body");
    if (body !== null) {
      body.hidden = !open;
    }
  }
}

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

/** 路線の形。路線の色の線に、止まる所を丸で並べる。環状なら回る印を添える。 */
function lineTrack(line: RailLineInfo, label: string): HTMLElement {
  const strip = element("span", "line-stops");
  describe(strip, label);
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
  }
  return strip;
}

/** 両端の駅の名前。環状なら最初の駅だけにする。バスの停留所には名前がないので null。 */
function lineEnds(line: RailLineInfo, nameOf: (station: Tile) => string): HTMLElement | null {
  const first = line.stations[0];
  const last = line.stations[line.stations.length - 1];
  if (isBusLine(line) || first === undefined || last === undefined) {
    return null;
  }
  const ends = element("div", "line-ends");
  ends.append(element("span", "line-end", nameOf(first)));
  if (!line.looped) {
    ends.append(element("i"), element("span", "line-end", nameOf(last)));
  }
  return ends;
}

/** 一覧を書き直す。`extending` は、いま延ばしている路線。`open` は、詳細を開く路線の鍵。 */
export function renderLines(
  list: HTMLElement,
  lines: readonly RailLineInfo[],
  nameOf: (station: Tile) => string,
  extending: LineRef | null,
  inserting: LineRef | null,
  open: string | null,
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
    const key = lineKey(line);
    const bus = isBusLine(line);
    const vehicle = bus ? "i-bus" : "i-train";
    const item = element("li");
    item.dataset.line = key;
    item.dataset.stopped = String(line.stopped);
    item.dataset.trains = String(line.trains);
    item.dataset.cap = String(line.cap);
    item.style.setProperty("--line-color", lineColorCode(line.index));
    const { row: moneyRow, net } = money.row(ref, row.name);

    const head = element("button", "line-head");
    head.type = "button";
    head.addEventListener("click", () =>
      handlers.open(item.hasAttribute("data-open") ? null : key),
    );
    const badge = element("span", "line-badge");
    badge.append(icon(vehicle));
    const running = figure(vehicle, String(line.trains), row.trains);
    running.toggleAttribute("data-next", line.trains === 0 && row.canAdd);
    if (row.warning !== "") {
      running.dataset.warning = "";
    }
    const chevron = icon("i-next");
    chevron.classList.add("line-chevron");
    head.append(
      badge,
      element("span", "line-name", row.name),
      lineTrack(line, row.stops),
      running,
      net,
      chevron,
    );

    const body = element("div", "line-body");
    const ends = lineEnds(line, nameOf);
    if (ends !== null) {
      body.append(ends);
    }
    if (row.warning !== "") {
      const warning = element("div", "line-warn");
      warning.dataset.warning = line.stopped ? "stopped" : "limit";
      const ban = element("span", "line-ban");
      ban.append(icon(line.stopped ? "i-rail" : vehicle));
      warning.append(ban, element("span", "", row.warning));
      body.append(warning);
    }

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
    stepper.append(icon(vehicle), minus, count, plus);
    const service = element("div", "line-service");
    service.append(stepper);
    if (row.headway !== "") {
      service.append(
        figure(
          "i-clock",
          `間隔 ${moveMinutes(line.headway)}`,
          `${row.headway}（来るまでの間と、1 周にかかる時間）`,
        ),
      );
    }

    const actions = element("div", "line-actions");
    const action = (id: string, word: string, label: string, onClick: () => void) => {
      const button = iconButton(id, label, onClick);
      button.className = "line-action";
      button.append(element("span", "", word));
      actions.append(button);
      return button;
    };
    // 環状にした路線は延ばせない
    if (!line.looped) {
      action(
        "i-line-extend",
        "延ばす",
        bus ? `${row.name}を延ばす` : `${row.name}の端に駅を足す`,
        () => handlers.extend(ref),
      ).setAttribute("aria-pressed", isRef(extending, ref));
    }
    if (!bus) {
      action("i-line-insert", "駅を挿す", `${row.name}の途中に駅を挿す`, () =>
        handlers.insert(ref),
      ).setAttribute("aria-pressed", isRef(inserting, ref));
    }
    action("i-trash", "消す", `${row.name}を消す`, () => handlers.send(removeLineCommand(ref)));
    body.append(service, moneyRow, actions);
    item.append(head, body);
    list.append(item);
  }
  showOpenLine(list, open);
  money.refresh();
}
