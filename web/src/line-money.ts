// 路線の一覧の、運賃と収支の行。運賃を 1 ずつ上げ下げし、運賃の収入と維持費を 2 本の棒で見比べる。
// 数は 1 秒ごとに届くので、押している途中のボタンを作り直さないよう、行を残して中身だけを替える。

import { barShare, formatSigned, PendingFee } from "./finance.ts";
import { element, figure, icon, iconButton } from "./line-panel.ts";
import { type LineRef, setLineFareCommand } from "./map/line-tool.ts";
import type { LineStat } from "./map/transit.ts";
import type { CommandMessage } from "./protocol/messages.ts";

/** 運賃の上限。chizu-core の `MAX_FARE` と同じ。 */
export const MAX_FARE = 20;

/** いちばん大きい収入か維持費。どの路線の棒も、この額をいっぱいにして比べる。 */
export function widestMoney(stats: readonly LineStat[]): number {
  return Math.max(0, ...stats.flatMap((s) => [s.dayFares, s.upkeep]));
}

/** 収支の棒を読み上げる文。 */
export function moneyText(stat: LineStat): string {
  const n = (v: number) => v.toLocaleString("ja-JP");
  return `直近 24 時間の運賃 ${n(stat.dayFares)}、1 日の維持費 ${n(stat.upkeep)}（車両と、使う路線で分けた駅やバス停と線路）`;
}

type Row = { update(stat: LineStat, widest: number): void };

const keyOf = (line: LineRef) => `${line.index}.${line.generation}`;

/** 路線ごとの行を作って覚え、届いた数で書き直す。 */
export class LineMoney {
  private rows = new Map<string, Row>();
  private pending = new Map<string, PendingFee>();
  private stats = new Map<string, LineStat>();

  private readonly send: (command: CommandMessage) => void;

  constructor(send: (command: CommandMessage) => void) {
    this.send = send;
  }

  /** 一覧を作り直す前に呼び、前の行を忘れる。 */
  clear(): void {
    this.rows.clear();
  }

  /** 路線 `ref` の運賃と収支の行と、一覧にいつも出す差し引きを作る。数が届くまでは隠しておく。 */
  row(ref: LineRef, name: string): { row: HTMLElement; net: HTMLElement } {
    const key = keyOf(ref);
    const pending = this.pending.get(key) ?? new PendingFee();
    this.pending.set(key, pending);
    const el = element("div", "line-money");
    el.hidden = true;

    const fare = element("div", "line-stepper line-fare");
    const count = element("span", "line-count");
    const press = (direction: 1 | -1) => {
      const stat = this.stats.get(key);
      const next = stat && pending.press(direction, stat.fare, MAX_FARE);
      if (next !== undefined && next !== null) {
        this.send(setLineFareCommand(ref, next));
        this.refresh();
      }
    };
    const minus = iconButton("i-minus", `${name}の運賃を下げる`, () => press(-1));
    const plus = iconButton("i-plus", `${name}の運賃を上げる`, () => press(1));
    fare.append(icon("i-coin"), minus, count, plus);
    const reset = iconButton("i-undo", `${name}の運賃を、街の運賃に戻す`, () => {
      pending.reject();
      // 次の数が届くまで、戻す前の運賃から上げ下げさせない
      this.stats.delete(key);
      this.send(setLineFareCommand(ref, null));
    });
    reset.classList.add("line-fare-reset");

    const riders = figure("i-people", "", "");
    const bars = element("div", "line-bars");
    bars.role = "img";
    const income = element("i");
    income.dataset.sign = "plus";
    const upkeep = element("i");
    upkeep.dataset.sign = "minus";
    bars.append(income, upkeep);
    el.append(fare, reset, riders, bars);
    const net = element("span", "line-net");

    const update = (stat: LineStat, widest: number) => {
      el.hidden = false;
      pending.receive(stat.fare);
      const shown = pending.shown(stat.fare);
      const own = stat.ownFare || shown !== stat.fare;
      count.textContent = String(shown);
      count.title = own ? `この路線の運賃 ${shown}` : `街の運賃 ${shown}`;
      minus.disabled = shown <= 0;
      plus.disabled = shown >= MAX_FARE;
      const people = stat.dayBoarded.toLocaleString("ja-JP");
      riders.lastChild?.replaceWith(`乗客 ${people}`);
      riders.title = `直近 24 時間に乗った人 ${people}`;
      riders.ariaLabel = riders.title;
      income.style.setProperty("--v", barShare(stat.dayFares, widest).toFixed(3));
      upkeep.style.setProperty("--v", barShare(stat.upkeep, widest).toFixed(3));
      bars.title = moneyText(stat);
      bars.ariaLabel = bars.title;
      const left = stat.dayFares - stat.upkeep;
      net.textContent = formatSigned(left);
      net.title = `1 日の差し引き ${net.textContent}`;
      // test:wasm も読む
      el.dataset.fare = String(stat.fare);
      el.dataset.own = String(own);
      net.dataset.net = left < 0 ? "minus" : left > 0 ? "plus" : "zero";
    };
    this.rows.set(key, { update });
    return { row: el, net };
  }

  /** 届いた数を覚え、出ている行を書き直す。 */
  update(stats: readonly LineStat[]): void {
    this.stats = new Map(stats.map((s) => [keyOf(s), s]));
    for (const key of this.pending.keys()) {
      if (!this.stats.has(key) && !this.rows.has(key)) {
        this.pending.delete(key);
      }
    }
    this.refresh();
  }

  /** 押した先の値を捨てる。運賃を断られたとき、取り消したとき、別の街を開いたときに呼ぶ。 */
  forgetPresses(): void {
    for (const p of this.pending.values()) {
      p.reject();
    }
    this.refresh();
  }

  refresh(): void {
    const widest = widestMoney([...this.stats.values()]);
    for (const [key, row] of this.rows) {
      const stat = this.stats.get(key);
      if (stat !== undefined) {
        row.update(stat, widest);
      }
    }
  }
}
