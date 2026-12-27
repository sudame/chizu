// 駅の記号に付ける、混み具合の輪と、乗り損ねた人の札（docs/map-style.md の「駅の混み具合」）。
// 引いた地図でも、どの駅に人が溜まっているかを、文字を読まずに見分けるためにある。
// 輪は、待っている人が列車 1 本の定員に占める割合だけ上から時計回りに伸び、色は混み具合の段（transit.ts）とそろえる。
// 札は、直前の列車が満員で乗り損ねた人がいる駅だけに、人の形と数を出す。

import { SYMBOL_BORDER } from "./facility-symbols.ts";
import type { PlatformRecord } from "./platform-crowd.ts";
import type { RailStation } from "./station.ts";
import { CROWD_LEVELS, crowdLevel } from "./transit.ts";

/** 列車 1 本の定員。chizu-core の TRAIN_CAPACITY と同じ。 */
export const TRAIN_CAPACITY = 400;
/** これより少ない人しか待っていない駅には、輪を付けない。 */
export const RING_MIN_WAITING = 20;
/** 輪を伸ばす段の数。人が 1 人増えるたびに描き直さないよう、段で丸める。 */
const RING_STEPS = 24;
const RING_WIDTH = 3;
const PILL_HEIGHT = 16;
const PILL_COLOR = "#d93025";

/** 駅の混み具合。`fill` は輪の段（0〜RING_STEPS）。 */
export type StationCrowd = { fill: number; level: number; missed: number };

export const centerKey = (x: number, y: number) => `${x},${y}`;

/** 駅の真ん中の座標から引く、駅の混み具合。輪も札も出さない駅は入れない。 */
export function stationCrowds(
  stations: readonly RailStation[],
  records: readonly PlatformRecord[],
): Map<string, StationCrowd> {
  const sums = new Map<string, { waiting: number; missed: number }>();
  for (const r of records) {
    const sum = sums.get(`${r.x},${r.y}`) ?? { waiting: 0, missed: 0 };
    sum.waiting += r.waiting;
    sum.missed += r.missed;
    sums.set(`${r.x},${r.y}`, sum);
  }
  const out = new Map<string, StationCrowd>();
  for (const st of stations) {
    const sum = sums.get(`${st.min.x},${st.min.y}`);
    if (sum === undefined || (sum.waiting < RING_MIN_WAITING && sum.missed === 0)) {
      continue;
    }
    const share = sum.waiting / TRAIN_CAPACITY;
    out.set(centerKey((st.min.x + st.max.x + 1) / 2, (st.min.y + st.max.y + 1) / 2), {
      fill: Math.min(Math.max(Math.round(share * RING_STEPS), 1), RING_STEPS),
      // 乗り損ねた人がいれば、待っている人が少なくても「乗りきれない」の色にする
      level: sum.missed > 0 ? CROWD_LEVELS.length - 1 : crowdLevel(share * 1000),
      missed: sum.missed,
    });
  }
  return out;
}

/** 記号 1 つがまとめる駅の混み具合。輪はいちばん混んだ駅、札は乗り損ねた人の合計にする。 */
export function groupCrowd(
  crowds: ReadonlyMap<string, StationCrowd>,
  members: readonly { x: number; y: number }[],
): StationCrowd | null {
  let out: StationCrowd | null = null;
  for (const m of members) {
    const c = crowds.get(centerKey(m.x, m.y));
    if (c !== undefined) {
      out =
        out === null
          ? c
          : {
              fill: Math.max(out.fill, c.fill),
              level: Math.max(out.level, c.level),
              missed: out.missed + c.missed,
            };
    }
  }
  return out;
}

/** 同じ見え方か。 */
export function sameCrowds(
  a: ReadonlyMap<string, StationCrowd>,
  b: ReadonlyMap<string, StationCrowd>,
): boolean {
  return (
    a.size === b.size &&
    [...a].every(([key, c]) => {
      const o = b.get(key);
      return o !== undefined && o.fill === c.fill && o.level === c.level && o.missed === c.missed;
    })
  );
}

const pillText = (missed: number) => missed.toLocaleString("ja-JP");
/** 札の幅。数字の幅は字の数から見積もり、測らずに決める。 */
const pillWidth = (missed: number) => 21 + pillText(missed).length * 7;

/** 札が画面で占める範囲。ラベルを置けない範囲に使う。 */
export function pillBox(x: number, y: number, radius: number, missed: number) {
  const [w, top] = [pillWidth(missed), pillTop(y, radius)];
  return { x0: x - w / 2, y0: top, x1: x + w / 2, y1: top + PILL_HEIGHT };
}
const pillTop = (y: number, radius: number) =>
  y - radius - SYMBOL_BORDER - RING_WIDTH - PILL_HEIGHT - 1;

/** 輪と札を、画面の (x, y)（CSS ピクセル）にある半径 `radius` の記号に付ける。 */
export function drawStationCrowd(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  radius: number,
  c: StationCrowd,
  fontFamily: string,
): void {
  const r = radius + SYMBOL_BORDER + RING_WIDTH / 2;
  const start = -Math.PI / 2;
  ctx.lineCap = "butt";
  // 地図の色に紛れないよう、白い台の上に輪を引く
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = RING_WIDTH + 2;
  ctx.beginPath();
  ctx.arc(x, y, r, 0, Math.PI * 2);
  ctx.stroke();
  const [red, green, blue] = (CROWD_LEVELS[c.level]?.color ?? [0, 0, 0]).map((v) => v * 255);
  ctx.strokeStyle = `rgb(${red}, ${green}, ${blue})`;
  ctx.lineWidth = RING_WIDTH;
  ctx.beginPath();
  ctx.arc(x, y, r, start, start + (Math.PI * 2 * c.fill) / RING_STEPS);
  ctx.stroke();
  if (c.missed <= 0) {
    return;
  }
  const box = pillBox(x, y, radius, c.missed);
  const mid = (box.y0 + box.y1) / 2;
  ctx.fillStyle = "#ffffff";
  ctx.beginPath();
  ctx.roundRect(box.x0 - 1.5, box.y0 - 1.5, box.x1 - box.x0 + 3, PILL_HEIGHT + 3, 10);
  ctx.fill();
  ctx.fillStyle = PILL_COLOR;
  ctx.beginPath();
  ctx.roundRect(box.x0, box.y0, box.x1 - box.x0, PILL_HEIGHT, PILL_HEIGHT / 2);
  ctx.fill();
  // 人の形（頭と肩）
  const px = box.x0 + 10;
  ctx.fillStyle = "#ffffff";
  ctx.beginPath();
  ctx.arc(px, mid - 2.8, 2.4, 0, Math.PI * 2);
  ctx.fill();
  ctx.beginPath();
  ctx.arc(px, mid + 4.6, 4, Math.PI, 0);
  ctx.fill();
  ctx.font = `700 12px ${fontFamily}`;
  ctx.textAlign = "left";
  ctx.textBaseline = "middle";
  ctx.fillText(pillText(c.missed), px + 6, mid + 0.5);
}
