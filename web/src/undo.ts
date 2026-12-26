// 取り消しとやり直しのボタン、ショートカット、結果の文。
// 取り消すと街はその操作の直前へ時刻ごと戻るので、大きく戻るときは、押す前にも後にも移る先の時刻を見せる。

import type { CommandMessage, HistoryMove, HistoryStep } from "./protocol/messages.ts";
import { TICKS_PER_DAY } from "./utility-trend.ts";

const MINUTES_PER_DAY = 24 * 60;
/** 移る前と後の時刻がこれより離れていたら（ゲーム内の 1 時間）、移る先の時刻を書く。 */
const NOTABLE_TICKS = TICKS_PER_DAY / 24;

export type HistoryAction = HistoryMove["action"];

type KeyPress = Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "shiftKey" | "altKey">;

/** Ctrl か ⌘ と Z で取り消し、Shift も押すか Ctrl+Y でやり直し。ほかのキーは null。 */
export function historyKey(event: KeyPress): HistoryAction | null {
  if ((!event.ctrlKey && !event.metaKey) || event.altKey) {
    return null;
  }
  const key = event.key.toLowerCase();
  if (key === "z") {
    return event.shiftKey ? "redo" : "undo";
  }
  return key === "y" && event.ctrlKey && !event.shiftKey ? "redo" : null;
}

/** 上の帯の時計と同じ書き方の時刻。 */
export function clockAt(tick: number): string {
  const minutes = Math.floor(((tick % TICKS_PER_DAY) * MINUTES_PER_DAY) / TICKS_PER_DAY);
  const pad = (n: number) => String(n).padStart(2, "0");
  const day = Math.floor(tick / TICKS_PER_DAY) + 1;
  return `${day} 日目 ${pad(Math.floor(minutes / 60))}:${pad(minutes % 60)}`;
}

/** 移る先の時刻の添え書き。近ければ空にする。 */
function destination(from: number, to: number, end: string): string {
  if (Math.abs(to - from) < NOTABLE_TICKS) {
    return "";
  }
  return `（${clockAt(to)} ${to < from ? "に戻" : "へ進"}${end}）`;
}

/** 取り消したかやり直したあとの文。done は「道路を引いた」のような、操作の結果の文である。 */
export function movedText(move: HistoryMove, done: string): string {
  const what = move.action === "undo" ? "取り消した" : "やり直した";
  const end = move.to < move.from ? "った" : "んだ";
  return `${what}：${done}${destination(move.from, move.to, end)}`;
}

/** ボタンの説明。now はいまの tick である。 */
export function stepLabel(
  action: HistoryAction,
  step: HistoryStep | null,
  done: string,
  now: number,
): string {
  const what = action === "undo" ? "取り消す" : "やり直す";
  if (step === null) {
    return what;
  }
  return `${what}：${done}${destination(now, step.tick, step.tick < now ? "る" : "む")}`;
}

type Options = {
  undo: HTMLButtonElement;
  redo: HTMLButtonElement;
  send: (action: HistoryAction) => void;
  /** 操作の種類ごとの「道路を引いた」のような文。 */
  done: Record<CommandMessage["kind"], string>;
  now: () => number;
};

export function setupUndo({ undo, redo, send, done, now }: Options) {
  const steps: Record<HistoryAction, HistoryStep | null> = { undo: null, redo: null };
  const buttons = { undo, redo };
  const label = (action: HistoryAction) => {
    const step = steps[action];
    const text = stepLabel(action, step, step === null ? "" : done[step.command], now());
    const keys = action === "undo" ? "Ctrl+Z" : "Ctrl+Shift+Z";
    buttons[action].title = `${text}\n${keys}（Mac は ⌘）`;
    buttons[action].setAttribute("aria-label", text);
  };
  for (const action of ["undo", "redo"] as const) {
    buttons[action].addEventListener("click", () => send(action));
    // 時刻は進み続けるので、説明を見る直前に書き直す
    for (const event of ["pointerenter", "focus"]) {
      buttons[action].addEventListener(event, () => label(action));
    }
  }
  return {
    update(next: Record<HistoryAction, HistoryStep | null>): void {
      for (const action of ["undo", "redo"] as const) {
        steps[action] = next[action];
        buttons[action].disabled = next[action] === null;
        label(action);
      }
    },
    /** 取り消しかやり直しのキーなら送り、true を返す。 */
    handleKey(event: KeyboardEvent): boolean {
      const action = historyKey(event);
      if (action === null) {
        return false;
      }
      event.preventDefault();
      if (steps[action] !== null) {
        send(action);
      }
      return true;
    },
  };
}
