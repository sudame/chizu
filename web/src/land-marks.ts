// 土地を買う道具を持っているあいだ、買える土地の真ん中に出す値札。どこを押せるかと、いくらかを、指す前に見せる。

import type { Tile } from "./map/roads.ts";

export type LandPrice = {
  price: number;
  /** 所持金が足りないか。 */
  short: boolean;
  /** 買える土地の枠がないとき、次に枠が増える人口。枠があれば null。 */
  waitsFor: number | null;
};

const icon = (id: string) => `<svg class="icon"><use href="#${id}" /></svg>`;

/** 縮めた数。1 万以上は「12.5万」の形にする。 */
const brief = (v: number) =>
  v < 1e4
    ? v.toLocaleString("ja-JP")
    : `${(v / 1e4).toLocaleString("ja-JP", { maximumFractionDigits: 1 })}万`;

/** 値札の数を縮める幅と、絵だけにする幅。土地 1 つの画面での幅（ピクセル）で決め、隣の値札と重ならないようにする。 */
const SHORT_PX = 100;
const ICON_PX = 62;

/** `root` に値札を並べる。`marks` は土地の真ん中の座標である。 */
export function setupLandMarks(root: HTMLElement) {
  let shown = "";
  let placed = "";
  let at: readonly Tile[] = [];
  return {
    /** 値札を `marks` に合わせる。道具を置いたら空の並びを渡す。 */
    update(marks: readonly Tile[], land: LandPrice): void {
      const key = JSON.stringify([marks, land]);
      if (key === shown) {
        return;
      }
      shown = key;
      placed = "";
      at = marks;
      const { price, short, waitsFor } = land;
      const value = waitsFor ?? price;
      const text =
        icon(waitsFor === null ? "i-coin" : "i-flag") +
        `<span class="full">${value.toLocaleString("ja-JP")}</span>` +
        `<span class="brief">${brief(value)}</span>`;
      const tone = waitsFor !== null ? "wait" : short ? "short" : "ok";
      root.innerHTML = marks
        .map(() => `<div class="land-mark" data-tone="${tone}">${text}</div>`)
        .join("");
      // test:wasm が読む
      root.dataset.marks = `${tone},${marks.length}`;
    },
    /** カメラが動いたか、値札が変わったときだけ、位置と大きさを合わせる。`width` は土地 1 つの画面での幅である。 */
    frame(
      cameraKey: string,
      width: number,
      toScreen: (at: Tile) => { x: number; y: number },
    ): void {
      if (cameraKey === placed) {
        return;
      }
      placed = cameraKey;
      root.dataset.size = width < ICON_PX ? "icon" : width < SHORT_PX ? "brief" : "full";
      at.forEach((t, i) => {
        const p = toScreen(t);
        const el = root.children[i];
        if (el instanceof HTMLElement) {
          el.style.translate = `calc(${p.x}px - 50%) calc(${p.y}px - 50%)`;
        }
      });
    },
  };
}
