// 読み込み画面。ページを開いてから最初の地図が描けるまで、街が描かれていく絵で画面を覆う。
// 絵と動きは、スクリプトが届く前から出せるように index.html の中だけで作ってある。ここでは終わりと失敗だけを扱う。

import { type LoadingProgress, loadingProgress } from "./loading-progress.ts";

/** 溶けて消える長さ。index.html の #loading の transition に、余裕を足した値。 */
const FADE_MS = 400;

/** 待たせている理由。ダウンロードの理由は、スクリプトが届く前から出せるように index.html に書いてある。 */
const REASONS = {
  adjust: "新しいバージョン向けに、セーブデータを調整しています",
};

export interface LoadingScreen {
  /** まだ画面を覆っているか。 */
  covering: () => boolean;
  /** 進んだ所を伝え、バーを伸ばす。 */
  advance: (step: (progress: LoadingProgress) => void) => void;
  /** 待たせている理由をバーの下に出す。すぐ終わるときに見せないよう、少したってから現れる。null なら消す。 */
  explain: (reason: keyof typeof REASONS | null) => void;
  /** 地図が見えたので、読み込み画面を消す。2 回目からは何もしない。 */
  finish: () => void;
  /** 始められなかったことを示す。もう消したあとと、2 回目からは何もしない。 */
  fail: (message: string) => void;
}

export function setupLoading(root: HTMLElement): LoadingScreen {
  const detail = root.querySelector<HTMLElement>("#loading-error-detail");
  const bar = root.querySelector<HTMLElement>("#loading-bar");
  const reasonText = root.querySelector<HTMLElement>("#loading-reason");
  const progress = loadingProgress();
  const advance = (step: (progress: LoadingProgress) => void) => {
    step(progress);
    bar?.style.setProperty("--progress", String(progress.value));
    bar?.setAttribute("aria-valuenow", String(Math.round(progress.value * 100)));
  };
  advance(() => {});
  let open = true;
  let failed = false;
  return {
    covering: () => open,
    advance,
    explain: (reason) => {
      if (reasonText === null || reasonText.dataset.reason === (reason ?? "")) {
        return;
      }
      reasonText.dataset.reason = reason ?? "";
      reasonText.textContent = reason === null ? "" : REASONS[reason];
    },
    finish: () => {
      if (!open) {
        return;
      }
      open = false;
      advance((p) => p.finish());
      root.dataset.state = "done";
      setTimeout(() => root.remove(), FADE_MS);
    },
    fail: (message) => {
      if (!open || failed) {
        return;
      }
      failed = true;
      root.dataset.state = "error";
      if (detail !== null) {
        detail.textContent = message;
      }
      // 街を選ぶ画面が開いていると、失敗の印とやり直すボタンが下に隠れる
      for (const dialog of document.querySelectorAll<HTMLDialogElement>("dialog[open]")) {
        dialog.close();
      }
    },
  };
}
