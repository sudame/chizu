// 地図を描く WebGL のコンテキストが失われたまま、最初の地図を描けないときの待ち方。
// iOS の Safari は、ページを開いた直後から失われているコンテキストを渡すことがある。そのときは createShader などが null を返す。
// ブラウザは少しあとで戻そうとするので、まず webglcontextrestored を待ち、戻らなければ 1 度だけページを読み直す。

/** 戻るのを待つ時間（ミリ秒）。WebKit は 1 秒おきに戻そうとするので、何度か試せる長さにする。 */
export const CONTEXT_WAIT_MS = 5_000;
/** 1 枠で数える時間の上限。裏に回っていたあいだは枠が来ず、ブラウザも戻さないので、待った時間に入れない。 */
const MAX_STEP_MS = 250;

/** 自動で読み直したことを覚える sessionStorage の鍵。 */
const RELOADED_KEY = "chizu:context-reloaded";

type Store = Pick<Storage, "getItem" | "setItem" | "removeItem">;

export class ContextWait {
  readonly #store: Store | null;
  #waited = 0;

  /** store が null なら、読み直しを繰り返さない保証がないので、自動では読み直さない。 */
  constructor(store: Store | null) {
    this.#store = store;
  }

  /** 失われているあいだ、枠ごとに呼ぶ。まだ待つか、ページを読み直すか、あきらめるかを返す。 */
  step(elapsedMs: number): "wait" | "reload" | "give-up" {
    this.#waited += Math.min(elapsedMs, MAX_STEP_MS);
    if (this.#waited < CONTEXT_WAIT_MS) {
      return "wait";
    }
    return this.#claimReload() ? "reload" : "give-up";
  }

  /** コンテキストが戻った。また失われたら、はじめから待つ。 */
  restart(): void {
    this.#waited = 0;
  }

  /** 地図を描けた。次に失われたら、また読み直せるようにする。 */
  drawn(): void {
    try {
      this.#store?.removeItem(RELOADED_KEY);
    } catch {
      // 消せなくても、自動の読み直しが減るだけである
    }
  }

  #claimReload(): boolean {
    try {
      if (this.#store === null || this.#store.getItem(RELOADED_KEY) !== null) {
        return false;
      }
      this.#store.setItem(RELOADED_KEY, "1");
      return true;
    } catch {
      return false;
    }
  }
}

/** 失敗の画面に添える、機種とブラウザの版。画面の写真だけで原因を絞れるようにする。 */
export function environmentText(
  userAgent: string,
  screen: { width: number; height: number; dpr: number },
): string {
  const browser = userAgent
    .replace(/^Mozilla\/5\.0 /, "")
    .replace(/AppleWebKit\/\S+ \(KHTML, like Gecko\) /, "");
  return `${browser} ${screen.width}×${screen.height}@${screen.dpr}`;
}
