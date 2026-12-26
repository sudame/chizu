// 地図の画素の色を、色の表（docs/map-style.md）の値と見比べる。

export type Rgba = [number, number, number, number];

/** 買った土地の地面の色。 */
export const GROUND = "#f4f2ec";

/** 色の表の値（`#rrggbb`）の、赤、緑、青の成分。 */
export const rgb = (hex: string) =>
  [1, 3, 5].map((at) => Number.parseInt(hex.slice(at, at + 2), 16)) as [number, number, number];

/** 色の表の 2 つの値（`#rrggbb`）を、b を t の割合で重ねた色にする。 */
export function mixHex(a: string, b: string, t: number): string {
  const [from, to] = [rgb(a), rgb(b)];
  return `#${from
    .map((v, i) =>
      Math.round(v * (1 - t) + (to[i] ?? 0) * t)
        .toString(16)
        .padStart(2, "0"),
    )
    .join("")}`;
}

/**
 * 画素の色と色の表の値の、差がいちばん大きい成分の差（0〜255）。
 * キャンバスのアルファが 1 を切ると、ページの背景と混ざって白く飛ぶので、そのときは無限大にする。
 */
export function colorDistance(color: Rgba, hex: string): number {
  if (color[3] !== 255) {
    return Number.POSITIVE_INFINITY;
  }
  return Math.max(...rgb(hex).map((v, i) => Math.abs((color[i] ?? 0) - v)));
}
