// キーボードの操作。どのキーが何をするかと、押し続けて地図を動かす量を決める。
// 保存のほかは、Ctrl、⌘、Alt を押しているときは、ブラウザやほかの操作のものとして何もしない。

import { BAR_SPEEDS, EXTRA_SPEEDS } from "./speed.ts";

export type KeyAction =
  | { kind: "pause" }
  | { kind: "speed"; speed: number }
  | { kind: "zoom"; direction: 1 | -1 };

type KeyInput = {
  key: string;
  code: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
};

const modified = (e: KeyInput) => e.ctrlKey || e.metaKey || e.altKey;

/** 街を保存する画面を開くキー（Ctrl か ⌘ と S）。 */
export function isSaveKey(event: KeyInput): boolean {
  return (
    (event.ctrlKey || event.metaKey) &&
    !event.altKey &&
    !event.shiftKey &&
    event.key.toLowerCase() === "s"
  );
}

/** 遊んでいる機種に合わせた、「Ctrl S」か「⌘ S」のようなキーの書き方。 */
export function shortcutText(letter: string, userAgent = navigator.userAgent): string {
  return `${/Mac|iPhone|iPad/.test(userAgent) ? "⌘" : "Ctrl"} ${letter}`;
}

/** 押したときに 1 回だけ働くキー。関わりのないキーは null。 */
export function keyAction(event: KeyInput): KeyAction | null {
  if (modified(event)) {
    return null;
  }
  if (event.code === "Space") {
    return { kind: "pause" };
  }
  const digit = /^(?:Digit|Numpad)([1-9])$/.exec(event.code)?.[1];
  const speed = [...BAR_SPEEDS, ...EXTRA_SPEEDS][Number(digit) - 1];
  if (speed !== undefined) {
    return { kind: "speed", speed };
  }
  if (event.key === "+" || event.key === "=") {
    return { kind: "zoom", direction: 1 };
  }
  if (event.key === "-") {
    return { kind: "zoom", direction: -1 };
  }
  return null;
}

/** 押しているあいだ地図を動かすキーと、見る場所が動く向き。文字の並びが違うキーボードでも同じ位置のキーにする。 */
const PAN_KEYS: Readonly<Record<string, readonly [number, number]>> = {
  ArrowUp: [0, -1],
  ArrowDown: [0, 1],
  ArrowLeft: [-1, 0],
  ArrowRight: [1, 0],
  KeyW: [0, -1],
  KeyS: [0, 1],
  KeyA: [-1, 0],
  KeyD: [1, 0],
};

/** 地図を動かす速さ（1 秒あたりの CSS ピクセル）。 */
const PAN_SPEED = 700;
/** 枠が長く空いたとき（ほかのタブを見ていたなど）に、一気に飛ばないようにする上限（ミリ秒）。 */
const MAX_FRAME_MS = 100;

/** 押し続けている移動のキーを覚え、枠ごとに動かす量を出す。 */
export class PanKeys {
  readonly #held = new Set<string>();

  /** 移動のキーなら覚えて true を返す。 */
  press(event: KeyInput): boolean {
    if (modified(event) || PAN_KEYS[event.code] === undefined) {
      return false;
    }
    this.#held.add(event.code);
    return true;
  }

  release(code: string): void {
    this.#held.delete(code);
  }

  clear(): void {
    this.#held.clear();
  }

  /** 見る場所を動かす量（CSS ピクセル）。斜めでも速さは変えない。 */
  step(elapsedMs: number): { dx: number; dy: number } | null {
    let x = 0;
    let y = 0;
    for (const code of this.#held) {
      const [kx = 0, ky = 0] = PAN_KEYS[code] ?? [];
      x += kx;
      y += ky;
    }
    const length = Math.hypot(x, y);
    if (length === 0) {
      return null;
    }
    const distance = (PAN_SPEED * Math.min(elapsedMs, MAX_FRAME_MS)) / 1000;
    return { dx: (x / length) * distance, dy: (y / length) * distance };
  }
}
