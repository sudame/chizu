// 指で施設を置くときの、仮に置いた敷地のそばのボタン（docs/map-style.md の「指で施設を置く」）。
// マウスは指すだけで仮の表示が出て R で回せるが、指にはどちらもないので、押すと仮に置き、ボタンで回し、決める。

type Point = { x: number; y: number };
type Size = { width: number; height: number };

/** 敷地とボタンのすき間（px）。 */
const GAP = 12;
/** 上の帯と道具の帯に重ねない、画面の上と下の余白（px）。 */
const INSET = { top: 112, bottom: 132 };

/**
 * ボタンの左上の位置。敷地の上に、真ん中をそろえて置き、画面からはみ出すぶんは内へ寄せる。
 * 敷地が画面の外にあれば null にする。
 */
export function ghostBarPlace(
  site: { min: Point; max: Point },
  size: Size,
  view: Size,
): Point | null {
  if (site.max.x < 0 || site.max.y < 0 || site.min.x > view.width || site.min.y > view.height) {
    return null;
  }
  const clamp = (v: number, min: number, max: number) =>
    Math.max(min, Math.min(Math.max(min, max), v));
  return {
    x: clamp((site.min.x + site.max.x - size.width) / 2, GAP, view.width - size.width - GAP),
    y: clamp(site.min.y - GAP - size.height, INSET.top, view.height - INSET.bottom - size.height),
  };
}

export type GhostBar = {
  /** 敷地の画面での範囲に合わせて動かす。仮に置いたものがなければ null。 */
  frame(site: { min: Point; max: Point } | null, placeable: boolean): void;
};

export function setupGhostBar(
  bar: HTMLElement,
  act: { cancel(): void; rotate(): void; place(): void },
): GhostBar {
  const button = (id: string) => bar.querySelector<HTMLButtonElement>(`#${id}`);
  const place = button("ghost-place");
  button("ghost-cancel")?.addEventListener("click", act.cancel);
  button("ghost-rotate")?.addEventListener("click", act.rotate);
  place?.addEventListener("click", act.place);
  return {
    frame(site, placeable) {
      if (bar.hidden !== (site === null)) {
        bar.hidden = site === null;
      }
      if (site === null) {
        return;
      }
      // 置けないあいだも押せる。理由は中核に答えさせ、札で見せる
      place?.classList.toggle("refused", !placeable);
      const at = ghostBarPlace(
        site,
        { width: bar.offsetWidth, height: bar.offsetHeight },
        { width: window.innerWidth, height: window.innerHeight },
      );
      bar.style.visibility = at === null ? "hidden" : "visible";
      if (at !== null) {
        bar.style.translate = `${at.x}px ${at.y}px`;
      }
    },
  };
}
