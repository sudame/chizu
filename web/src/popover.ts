// ボタンを押すと開く、浮いたパネル（道具の 2 段目、レイヤーの選択、収支）。
// 開いているのは同時に 1 つだけで、パネルの外を押すか Esc を押すと閉じる（escape.ts）。
// 地図を触りながら見るパネル（路線）は、外を押しても開いたままにできる。

import { closeWithEscape } from "./escape.ts";

export type Popover = {
  open(): void;
  close(): void;
  isOpen(): boolean;
};

export type Popovers = {
  /** toggle を押すと panel を出し入れするようにつなぐ。`stays` が true を返すあいだは、外を押しても閉じない。 */
  add(toggle: HTMLElement, panel: HTMLElement, stays?: () => boolean): Popover;
  closeAll(): void;
};

export function createPopovers(doc: Document = document): Popovers {
  const entries: {
    toggle: HTMLElement;
    panel: HTMLElement;
    popover: Popover;
    stays: () => boolean;
  }[] = [];

  const closeAll = () => {
    for (const e of entries) {
      e.popover.close();
    }
  };

  doc.addEventListener("pointerdown", (event) => {
    const target = event.target;
    if (!(target instanceof Node)) {
      return;
    }
    for (const e of entries) {
      if (
        e.popover.isOpen() &&
        !e.panel.contains(target) &&
        !e.toggle.contains(target) &&
        !e.stays()
      ) {
        e.popover.close();
      }
    }
  });

  return {
    closeAll,
    add(toggle, panel, stays = () => false) {
      const popover: Popover = {
        open() {
          for (const e of entries) {
            if (e.popover !== popover) {
              e.popover.close();
            }
          }
          panel.hidden = false;
          toggle.setAttribute("aria-expanded", "true");
        },
        close() {
          panel.hidden = true;
          toggle.setAttribute("aria-expanded", "false");
        },
        isOpen: () => !panel.hidden,
      };
      entries.push({ toggle, panel, popover, stays });
      popover.close();
      closeWithEscape({
        isOpen: popover.isOpen,
        close() {
          // パネルの中にいたときは、押したボタンへ戻す。外にいたときは動かさない
          const inside = panel.contains(doc.activeElement);
          popover.close();
          if (inside) {
            toggle.focus();
          }
        },
      });
      toggle.addEventListener("click", (event) => {
        if (popover.isOpen()) {
          popover.close();
          return;
        }
        popover.open();
        // キーボードで開いたときは、Tab で中へ入れるよう、最初のボタンへ動かす
        if (event.detail === 0) {
          panel.querySelector<HTMLElement>("button:not([disabled])")?.focus();
        }
      });
      return popover;
    },
  };
}
