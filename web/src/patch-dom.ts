// 作り直した中身を、いまの要素に写す。形の同じ要素は残して、変わった属性と文だけを書き換える。
// 数の動く欄を作り直すたびに要素を入れ替えると、押している途中のボタンや、流れている動きが途切れる。

function sameKind(a: Node, b: Node): boolean {
  return a.nodeType === b.nodeType && a.nodeName === b.nodeName;
}

function patchAttributes(from: Element, to: Element): void {
  for (const { name } of [...from.attributes]) {
    if (!to.hasAttribute(name)) {
      from.removeAttribute(name);
    }
  }
  for (const { name, value } of [...to.attributes]) {
    if (from.getAttribute(name) !== value) {
      from.setAttribute(name, value);
    }
  }
}

/** `target` の子を `source` の子と同じにする。`source` の要素は移されることがある。 */
export function patchChildren(target: Node, source: Node): void {
  const next = [...source.childNodes];
  next.forEach((to, i) => {
    const from = target.childNodes[i];
    if (from === undefined) {
      target.appendChild(to);
    } else if (!sameKind(from, to)) {
      target.replaceChild(to, from);
    } else if (from instanceof Element && to instanceof Element) {
      patchAttributes(from, to);
      patchChildren(from, to);
    } else if (from.nodeValue !== to.nodeValue) {
      from.nodeValue = to.nodeValue;
    }
  });
  while (target.childNodes.length > next.length) {
    target.lastChild?.remove();
  }
}

/** `target` の中身を HTML（SVG の中なら SVG）の文字列にそろえる。 */
export function patchMarkup(target: Element, markup: string): void {
  const source = target.cloneNode(false) as Element;
  source.innerHTML = markup;
  patchChildren(target, source);
}
