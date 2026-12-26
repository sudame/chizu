// 街の画像を SNS に送る画面。写す範囲は、実際の画像の札を見比べて選ぶ。
// スマホでは端末の共有の画面に画像ごと渡し、パソコンでは画像をコピーしてから SNS の投稿の画面を開く。

import type { ShareScope } from "./share-image.ts";

export const SHARE_ADDRESS = "chizu.sudame.net";
export const SHARE_URL = `https://${SHARE_ADDRESS}/`;
const FILE_NAME = "chizu.png";
/** 済んだ印を出しておく長さ（ミリ秒）。 */
const DONE_MS = 2500;

export type ShareImages = {
  images: Record<ShareScope, HTMLCanvasElement>;
  /** 街全体の画像の中の、いま見えている画面の位置（画像に対する割合）。 */
  frame: { left: number; top: number; width: number; height: number };
};

export type ShareDeps = {
  isPaused: () => boolean;
  setPaused: (paused: boolean) => void;
  /** いまの街の画像を 2 枚とも描く。地図を描けないときと、signal で取り消したときは断る。 */
  capture: (signal: AbortSignal) => Promise<ShareImages>;
  population: () => number;
};

/** 投稿の文の下書き。 */
export function shareText(population: number): string {
  return population > 0
    ? `人口 ${population.toLocaleString("ja-JP")} 人の街をつくっています`
    : "地図の上に街をつくっています";
}

export type SnsId = "x" | "bluesky";

/** 文を入れた、SNS の投稿の画面の URL。 */
export function composeUrl(sns: SnsId, text: string): string {
  if (sns === "x") {
    return `https://x.com/intent/post?${new URLSearchParams({ text, url: SHARE_URL })}`;
  }
  return `https://bsky.app/intent/compose?${new URLSearchParams({ text: `${text}\n${SHARE_URL}` })}`;
}

function find<T extends Element>(selector: string): T {
  const found = document.querySelector<T>(selector);
  if (found === null) {
    throw new Error(`${selector} が見つからない`);
  }
  return found;
}

const toBlob = (canvas: HTMLCanvasElement) =>
  new Promise<Blob>((resolve, reject) =>
    canvas.toBlob(
      (blob) => (blob === null ? reject(new Error("画像を作れない")) : resolve(blob)),
      "image/png",
    ),
  );

/** 端末の共有の画面に、画像のファイルを渡せるか。 */
function canShareFiles(): boolean {
  const file = new File([], FILE_NAME, { type: "image/png" });
  return navigator.canShare?.({ files: [file] }) === true;
}

export function setupShare(deps: ShareDeps): void {
  const open = find<HTMLButtonElement>("#share-open");
  const dialog = find<HTMLDialogElement>("#share");
  const frame = find<HTMLElement>("#share-frame");
  const status = find<HTMLElement>("#share-status");
  const native = find<HTMLButtonElement>('[data-share="native"]');
  const paste = find<HTMLElement>("#share-paste");
  const buttons = [...dialog.querySelectorAll<HTMLButtonElement>("button[data-share]")];

  // 指で触る端末では、共有の画面から SNS のアプリに画像ごと渡せる。ブラウザの投稿の画面は、貼り付けられるパソコンだけに出す
  const hasNative = canShareFiles();
  const touch = matchMedia("(hover: none) and (pointer: coarse)").matches;
  native.hidden = !hasNative;
  find<HTMLElement>("#share-web").hidden = hasNative && touch;
  find<HTMLElement>("#share-paste-key").textContent = /Mac|iPhone|iPad/.test(navigator.userAgent)
    ? "⌘ V"
    : "Ctrl V";

  let blobs: Record<ShareScope, Blob> | null = null;
  let doneTimer: ReturnType<typeof setTimeout> | undefined;

  const scope = (): ShareScope =>
    find<HTMLInputElement>('input[name="share-scope"]:checked').value === "view" ? "view" : "city";

  const clearDone = () => {
    clearTimeout(doneTimer);
    for (const b of buttons) {
      delete b.dataset.done;
      delete b.dataset.failed;
    }
  };
  /** ボタンの絵を、しばらくチェックかばつに変え、文は読み上げと補助のために添える。 */
  const showResult = (button: HTMLButtonElement, result: "done" | "failed", text: string) => {
    clearDone();
    button.dataset[result] = "true";
    status.textContent = text;
    doneTimer = setTimeout(clearDone, DONE_MS);
  };

  /** 画面を開き、画像を描く。閉じたら signal で取り消される。 */
  const show = async (signal: AbortSignal) => {
    blobs = null;
    clearDone();
    status.textContent = "";
    paste.removeAttribute("data-now");
    dialog.dataset.state = "drawing";
    for (const b of buttons) b.disabled = true;
    for (const old of dialog.querySelectorAll("[data-shot] canvas")) old.remove();
    frame.hidden = true;
    dialog.showModal();
    try {
      const { images, frame: at } = await deps.capture(signal);
      const [city, view] = await Promise.all([toBlob(images.city), toBlob(images.view)]);
      if (signal.aborted) {
        return;
      }
      blobs = { city, view };
      for (const id of ["city", "view"] as const) {
        find<HTMLElement>(`[data-shot="${id}"]`).prepend(images[id]);
      }
      for (const key of ["left", "top", "width", "height"] as const) {
        frame.style[key] = `${at[key] * 100}%`;
      }
      frame.hidden = false;
      for (const b of buttons) b.disabled = false;
      dialog.dataset.state = "ready";
    } catch (error) {
      if (!signal.aborted) {
        dialog.dataset.state = "error";
        status.textContent = `画像を作れなかった：${String(error)}`;
      }
    }
  };

  let finish = () => {};
  open.addEventListener("click", () => {
    // close の知らせは遅れて届くので、閉じてすぐ開き直したときは、先に前の回を片づける
    finish();
    // 選んでいるあいだに街が進まないよう止め、閉じたら元に戻す
    const wasPaused = deps.isPaused();
    deps.setPaused(true);
    const drawing = new AbortController();
    finish = () => {
      finish = () => {};
      drawing.abort();
      deps.setPaused(wasPaused);
    };
    void show(drawing.signal);
  });
  dialog.addEventListener("close", () => {
    // 開き直したあとに届いた、前の回の知らせでは片づけない
    if (!dialog.open) {
      finish();
    }
  });
  find<HTMLButtonElement>("#share-close").addEventListener("click", () => dialog.close());
  // 窓の外を押しても閉じる
  dialog.addEventListener("click", (event) => {
    // 窓の中の余白を押したときも target は窓になるので、位置で見分ける
    const r = dialog.getBoundingClientRect();
    const inside =
      event.clientX >= r.left &&
      event.clientX <= r.right &&
      event.clientY >= r.top &&
      event.clientY <= r.bottom;
    if (event.target === dialog && !inside) {
      dialog.close();
    }
  });

  const save = (blob: Blob) => {
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = FILE_NAME;
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 60_000);
  };
  const copy = async (blob: Blob): Promise<boolean> => {
    try {
      await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
      return true;
    } catch {
      return false;
    }
  };

  const act = async (button: HTMLButtonElement, blob: Blob) => {
    const text = shareText(deps.population());
    const kind = button.dataset.share;
    if (kind === "native") {
      try {
        // url を分けて渡すと、画像を付けたときに落とすアプリがあるので、文に入れる
        await navigator.share({
          files: [new File([blob], FILE_NAME, { type: "image/png" })],
          text: `${text}\n${SHARE_URL}`,
        });
      } catch (error) {
        // 共有の画面を閉じただけなら、何も言わない
        if (!(error instanceof DOMException && error.name === "AbortError")) {
          showResult(button, "failed", "共有の画面を開けなかった");
        }
      }
    } else if (kind === "save") {
      save(blob);
      showResult(button, "done", "画像を保存した");
    } else if (kind === "copy") {
      if (await copy(blob)) {
        showResult(button, "done", "画像をコピーした");
      } else {
        showResult(button, "failed", "画像をコピーできなかった");
      }
    } else if (kind === "x" || kind === "bluesky") {
      // 新しいタブへ移るとコピーできなくなるので、先にコピーする
      const copied = await copy(blob);
      if (!copied) {
        save(blob);
      }
      const tab = window.open(composeUrl(kind, text), "_blank");
      paste.toggleAttribute("data-now", copied && tab !== null);
      if (tab === null) {
        showResult(button, "failed", "投稿の画面を開けなかった。ポップアップを許すと開く");
      } else if (copied) {
        showResult(button, "done", "画像をコピーした。投稿の欄に貼り付ける");
      } else {
        showResult(button, "done", "画像をコピーできなかったので保存した。投稿に添える");
      }
    }
  };
  for (const button of buttons) {
    button.addEventListener("click", () => {
      const blob = blobs?.[scope()];
      if (blob !== undefined) {
        void act(button, blob);
      }
    });
  }
}
