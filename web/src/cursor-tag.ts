// カーソルのそばに出す小さな札。押す前に、置けるか、いくらか、何が起きるかを、文を読まずに絵と数で見せる。
// 道具の帯の上の行には、絵だけでは分かりにくい断った理由の文だけを添える（`visiblePart`）。

import type { RoadProbe } from "./road-probe.ts";

/** 札に並べる 1 つ。絵と数で見せ、文は持たない。 */
export type Chip = {
  /** index.html の symbol の id */
  icon: string;
  text?: string;
  /** 絵だけでは意味が決まらないものに添える、短い言葉 */
  label?: string;
  /** bad は足りない、消える。good は効く。soft は添え物 */
  tone?: "bad" | "good" | "soft";
};

export type CursorTag = {
  /** 置けない理由の文。絵に直して見せる。置けるなら null */
  refused: string | null;
  chips: Chip[];
};

export const EMPTY_TAG: CursorTag = { refused: null, chips: [] };

/**
 * 断った理由の文に含まれる言葉と、代わりに見せる絵。上から順に、最初に当たったものを使う。
 * 文は chizu-wasm の `deny_text` と、画面の側の見積もりが作る。
 */
const REASON_ICONS: readonly (readonly [string, string])[] = [
  ["バス", "i-bus"],
  ["右折レーン", "i-turn-lane"],
  ["まだ調べていない", "i-clock"],
  ["所持金", "i-coin"],
  ["借りられる額", "i-coin"],
  ["名所", "i-flag"],
  ["人口", "i-people"],
  ["水辺", "i-wave"],
  ["買っ", "i-land"],
  ["坂", "i-ramp"],
  ["踏切", "i-rail"],
  ["線路", "i-rail"],
  ["路線", "i-rail"],
  ["駅", "i-rail"],
  ["重なる", "i-overlap"],
  ["ほかの施設、", "i-overlap"],
  ["交わる", "i-overlap"],
  ["信号", "i-signal"],
  ["交差点", "i-signal"],
  ["横断歩道", "i-signal"],
  ["車が出られない", "i-car"],
  ["道路", "i-road"],
  ["駐車場", "i-parking"],
  ["施設", "i-service"],
  ["マスがない", "i-zone"],
];

/** 断った理由の絵。知らない理由は × にする。 */
export function reasonIcon(reason: string): string {
  return REASON_ICONS.find(([word]) => reason.includes(word))?.[1] ?? "i-close";
}

/**
 * 見積もりの文のうち、目に見せる頭の部分。札が値段や数を見せているあいだは、断った理由までに切る。
 * 残りは読み上げのためだけに置く。札に何も出ていなければ、文のすべてを見せる。
 */
export function visiblePart(text: string, tag: CursorTag): string {
  if (tag.refused !== null) {
    const at = text.indexOf(tag.refused);
    return at < 0 ? tag.refused : text.slice(0, at + tag.refused.length);
  }
  return tag.chips.length > 0 ? "" : text;
}

const n = (v: number) => v.toLocaleString("ja-JP");

/** 値段。所持金が足りなければ赤くする。 */
export function costChip(cost: number, money: number): Chip {
  return { icon: "i-coin", text: n(cost), ...(cost > money ? { tone: "bad" as const } : {}) };
}

/** 消えるものの数。0 なら並べない。 */
export function lossChips(
  losses: readonly (readonly [icon: string, count: number, label?: string])[],
): Chip[] {
  return losses
    .filter(([, count]) => count > 0)
    .map(([icon, count, label]) => ({
      icon,
      text: `−${n(count)}`,
      tone: "bad",
      ...(label === undefined ? {} : { label }),
    }));
}

/** 引くとできる踏切の数と、そのために下がる列車の本数の上限。踏切ができなければ並べない。 */
export function crossingChips(probe: RoadProbe | null): Chip[] {
  if (probe === null || probe.crossings === 0) {
    return [];
  }
  const fewer = probe.lowered.reduce((sum, l) => sum + l.before - l.after, 0);
  return [
    { icon: "i-rail", label: "踏切", text: `+${n(probe.crossings)}` },
    ...lossChips([["i-train", fewer, "本数の上限"]]),
  ];
}

/** 札とカーソルのすき間（px）。 */
const OFFSET = 18;
/** 指に隠れないよう、指から離すすき間（px）。 */
const FINGER_OFFSET = 44;

/**
 * 札の左上の位置。右下に置き、画面からはみ出す側は、カーソルの反対側へ回す。
 * 指で触っているときは、指と手に隠れない真上に置き、上に入らなければ下に置く。
 */
export function tagPlace(
  at: { x: number; y: number },
  size: { width: number; height: number },
  view: { width: number; height: number },
  finger = false,
): { x: number; y: number } {
  if (finger) {
    const above = at.y - FINGER_OFFSET - size.height;
    return {
      x: Math.max(0, Math.min(view.width - size.width, at.x - size.width / 2)),
      y: above >= 0 ? above : at.y + FINGER_OFFSET,
    };
  }
  const x = at.x + OFFSET + size.width > view.width ? at.x - OFFSET - size.width : at.x + OFFSET;
  const y = at.y + OFFSET + size.height > view.height ? at.y - OFFSET - size.height : at.y + OFFSET;
  return { x: Math.max(0, x), y: Math.max(0, y) };
}

const SVG = "http://www.w3.org/2000/svg";
function iconOf(id: string): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("class", "icon");
  const use = document.createElementNS(SVG, "use");
  use.setAttribute("href", `#${id}`);
  svg.append(use);
  return svg;
}

/** 断られた知らせを札に出しておく長さ（ミリ秒）。 */
const REFUSE_MS = 2500;

/** 断られた所からこれだけ離れたら、断りを消す（px）。 */
const FORGET_PX = 12;

/** 札を動かす。`el` の中身は、見せるものが変わったときだけ作り直す。 */
export function setupCursorTag(el: HTMLElement) {
  let tag = EMPTY_TAG;
  let at: { x: number; y: number } | null = null;
  let finger = false;
  let shown = "";
  let denied: string | null = null;
  let deniedAt: { x: number; y: number } | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const place = () => {
    if (at === null || el.hidden) {
      return;
    }
    const p = tagPlace(
      at,
      { width: el.offsetWidth, height: el.offsetHeight },
      { width: window.innerWidth, height: window.innerHeight },
      finger,
    );
    el.style.translate = `${p.x}px ${p.y}px`;
  };
  const render = () => {
    const refused = tag.refused ?? denied;
    const next = JSON.stringify([refused, tag.chips]);
    if (next !== shown) {
      shown = next;
      const parts = tag.chips.map(({ icon, text, label, tone }) => {
        const chip = document.createElement("span");
        chip.className = "tag-item";
        if (tone !== undefined) {
          chip.dataset.tone = tone;
        }
        chip.append(iconOf(icon));
        if (label !== undefined) {
          const word = document.createElement("span");
          word.className = "word";
          word.textContent = label;
          chip.append(word);
        }
        chip.append(text ?? "");
        return chip;
      });
      if (refused !== null) {
        const no = document.createElement("span");
        no.className = "no";
        no.append(iconOf(reasonIcon(refused)));
        parts.unshift(no);
      }
      el.replaceChildren(...parts);
      el.dataset.refused = refused === null ? "" : reasonIcon(refused);
    }
    el.hidden = at === null || (refused === null && tag.chips.length === 0);
    place();
  };
  const forget = () => {
    clearTimeout(timer);
    denied = null;
    deniedAt = null;
  };

  return {
    /** 指しているマスの見積もりを出す。 */
    show(next: CursorTag): void {
      tag = next;
      render();
    },
    /** カーソルか指に付いて動く。地図の外なら null。 */
    move(to: { x: number; y: number } | null, byFinger = false): void {
      at = to;
      finger = byFinger;
      // 断られた所から離れたら、次に指す所の話ではないので消す
      if (to !== null && deniedAt !== null) {
        if (Math.hypot(to.x - deniedAt.x, to.y - deniedAt.y) > FORGET_PX) {
          forget();
        }
      }
      render();
    },
    /** 押した結果。断られたら、理由の絵を出して札を揺らす。通ったら null で、前の断りを消す。 */
    settle(reason: string | null): void {
      forget();
      if (reason === null) {
        render();
        return;
      }
      deniedAt = at;
      denied = reason;
      timer = setTimeout(() => {
        denied = null;
        render();
      }, REFUSE_MS);
      render();
      if (!window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
        el.animate(
          { translate: [0, -5, 5, -3, 3, 0].map((d) => `${d}px 0`) },
          { duration: 320, composite: "add" },
        );
      }
    },
    /** 前の道具の断りを残さない。 */
    clear(): void {
      forget();
      tag = EMPTY_TAG;
      render();
    },
  };
}
