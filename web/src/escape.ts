// Esc を押したときに、いつもの状態（「見る」の道具で、何も開いていない）へ戻すしくみ。
// 引きかけの操作があれば、1 回めはそれだけを取り消す。なければ 1 回で、道具も開いている欄もまとめて戻す。

/** Esc で閉じる欄。 */
export type EscapePanel = {
  isOpen(): boolean;
  close(): void;
};

const panels: EscapePanel[] = [];

/** 欄を Esc で閉じるようにする。欄を新しく作ったら呼ぶ。`<dialog>` はブラウザが閉じるので要らない。 */
export function closeWithEscape(panel: EscapePanel): void {
  panels.push(panel);
}

/** 開いている欄をすべて閉じる。 */
export function closeEscapePanels(): void {
  for (const panel of panels) {
    if (panel.isOpen()) {
      panel.close();
    }
  }
}

/** Esc 1 回ですること。drawing は、道路の始点を置いた、範囲を引いているなど、引きかけの操作があることを示す。 */
export function escapeStep(drawing: boolean): "cancel-drawing" | "reset" {
  return drawing ? "cancel-drawing" : "reset";
}

/**
 * Esc の打鍵を道具の側で扱うか。ダイアログはブラウザが Esc で閉じるので、道具は戻さない。
 * 押し続けた自動の繰り返しでは、引きかけの取り消しの先まで一気に進めない。
 */
export function handlesEscape(key: { repeat: boolean; dialogOpen: boolean }): boolean {
  return !key.repeat && !key.dialogOpen;
}
