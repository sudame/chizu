// 上げるものと下げるものを、真ん中の線から左右に伸びる棒で見せる 1 行。需要の要因と、幸福度の理由に使う。

/** share は棒の長さ（-1〜1）。detail は棒の前に置く部品。 */
export function effectRow(
  label: string,
  share: number,
  value: string,
  detail: Node[] = [],
): HTMLLIElement {
  const row = document.createElement("li");
  row.className = "effect";
  row.dataset.sign = share < 0 ? "minus" : "plus";
  const name = document.createElement("span");
  name.className = "effect-label";
  name.textContent = label;
  const bar = document.createElement("span");
  bar.className = "effect-bar";
  bar.style.setProperty("--v", Math.min(1, Math.abs(share)).toFixed(3));
  const number = document.createElement("span");
  number.className = "effect-value";
  number.textContent = value;
  row.append(name, ...detail, bar, number);
  return row;
}

/** index.html の symbol を使う小さな絵。 */
export function smallIcon(name: string): SVGSVGElement {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("class", "icon small");
  svg.setAttribute("aria-hidden", "true");
  const use = document.createElementNS(ns, "use");
  use.setAttribute("href", `#i-${name}`);
  svg.append(use);
  return svg;
}
