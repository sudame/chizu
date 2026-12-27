// 読み込み画面のバーの長さを決める。ページのスクリプト、WASM のダウンロード、街を作る所までを 1 本のバーに並べる。

/** スクリプトが動き出した所。index.html の #loading-bar の始めの長さは、これより短くする。 */
const SCRIPT = 0.08;
const DOWNLOADED = 0.85;
/** WASM が動き出し、街を作り始められる所。 */
const STARTED = 0.9;
/** 街ができ、あとは最初の地図を描くだけの所。 */
const CITY = 0.96;

export interface LoadingProgress {
  /** バーの長さ（0 から 1）。戻ることがあるのは restart だけである。 */
  readonly value: number;
  /** WASM のうち、届いた割合。 */
  download: (ratio: number) => void;
  /** WASM が動き出した。 */
  started: () => void;
  /** 選んだ街を読み込み直し始めた。人が選ぶのを待ったあとなので、バーを始めから伸ばす。 */
  restart: () => void;
  /** 記録の再生が進んだ割合。バーの残りを使う。 */
  restore: (ratio: number) => void;
  /** 街ができた。 */
  city: () => void;
  /** 地図が見えた。 */
  finish: () => void;
}

export function loadingProgress(): LoadingProgress {
  let value = SCRIPT;
  /** 再生が始まったときの長さ。 */
  let restoreFrom: number | null = null;
  const reach = (to: number) => {
    value = Math.max(value, to);
  };
  const between = (from: number, to: number, ratio: number) =>
    from + (to - from) * Math.min(Math.max(ratio, 0), 1);
  return {
    get value() {
      return value;
    },
    download: (ratio) => reach(between(SCRIPT, DOWNLOADED, ratio)),
    started: () => reach(STARTED),
    restart: () => {
      value = SCRIPT;
      restoreFrom = null;
    },
    restore: (ratio) => {
      restoreFrom ??= value;
      reach(between(restoreFrom, CITY, ratio));
    },
    city: () => reach(CITY),
    finish: () => reach(1),
  };
}
