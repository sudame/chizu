// 音楽を選ぶ欄。右上の音符のボタンで開く。
// 選んだものはボタンの `aria-pressed`、流れている曲は札の `data-playing` に出す。

import type { Popovers } from "../popover.ts";
import { createBgmPlayer } from "./player.ts";
import { type BgmChoice, loadBgm, saveBgm } from "./settings.ts";
import { TRACKS, type Track, type TrackFormat, trackUrl } from "./tracks.ts";

/** 曲のサンプリング周波数。そろえておくと、変換が要らず、展開した曲も小さい。 */
const SAMPLE_RATE = 44_100;
const TICK_MS = 500;

function find<T extends HTMLElement>(selector: string): T {
  const found = document.querySelector<T>(selector);
  if (found === null) {
    throw new Error(`${selector} が見つからない`);
  }
  return found;
}

function storage(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

async function fetchTrack(
  track: Track,
  format: TrackFormat,
  signal: AbortSignal,
): Promise<ArrayBuffer> {
  const response = await fetch(trackUrl(track, format), { signal });
  if (!response.ok) {
    throw new Error(`曲を読み込めない（${response.status}）`);
  }
  return response.arrayBuffer();
}

function icon(id: string): SVGSVGElement {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("class", "icon");
  const use = document.createElementNS("http://www.w3.org/2000/svg", "use");
  use.setAttribute("href", `#${id}`);
  svg.append(use);
  return svg;
}

/** 絵の下に名前を書いた札。 */
function card(choice: BgmChoice, label: string, iconId: string, chip?: string): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "bgm-card";
  button.dataset.bgm = choice;
  const dot = document.createElement("span");
  dot.className = "bgm-dot";
  dot.setAttribute("aria-hidden", "true");
  if (chip !== undefined) {
    dot.dataset.chip = chip;
    button.setAttribute("aria-label", `${label}（${chip}）`);
  }
  const bars = document.createElement("span");
  bars.className = "bgm-bars";
  bars.append(...[0, 1, 2].map(() => document.createElement("i")));
  dot.append(icon(iconId), bars);
  const text = document.createElement("span");
  text.textContent = label;
  button.append(dot, text);
  return button;
}

export function setupBgm(popovers: Popovers): void {
  const open = find<HTMLButtonElement>("#bgm-open");
  const panel = find<HTMLElement>("#bgm-panel");
  const error = find<HTMLElement>("#bgm-error");
  const slider = find<HTMLInputElement>("#bgm-volume > input");
  const settings = loadBgm(storage());

  const modes = [card("off", "なし", "i-close"), card("mix", "Mix", "i-music-mix")];
  const tracks = TRACKS.map((t) => card(t.id, t.title, t.icon, t.chip));
  const cards = [...modes, ...tracks];
  find("#bgm-modes").replaceChildren(...modes);
  find("#bgm-tracks").replaceChildren(...tracks);
  popovers.add(open, panel);

  let timer: ReturnType<typeof setInterval> | undefined;
  const player = createBgmPlayer({
    createContext: () => new AudioContext({ sampleRate: SAMPLE_RATE, latencyHint: "playback" }),
    fetchTrack,
    onChange: (state) => {
      open.dataset.state = state.status;
      panel.dataset.state = state.status;
      error.hidden = state.status !== "error";
      for (const c of cards) {
        c.setAttribute("aria-pressed", String(c.dataset.bgm === state.choice));
        c.toggleAttribute("data-playing", c.dataset.bgm === state.playing);
      }
      const title = TRACKS.find((t) => t.id === state.playing)?.title;
      open.title = title === undefined ? "音楽" : `音楽（${title}）`;
      // 順番に流しているあいだだけ、曲の入れ替えを見張る
      clearInterval(timer);
      if (state.choice === "mix" && state.status === "playing") {
        timer = setInterval(() => player.tick(), TICK_MS);
      }
    },
  });

  for (const c of cards) {
    c.setAttribute("aria-pressed", String(c.dataset.bgm === "off"));
    c.addEventListener("click", () => {
      settings.choice = c.dataset.bgm as BgmChoice;
      player.select(settings.choice);
      saveBgm(storage(), settings);
    });
  }

  slider.value = String(settings.volume);
  player.setVolume(settings.volume);
  slider.addEventListener("input", () => {
    settings.volume = Number(slider.value);
    player.setVolume(settings.volume);
  });
  slider.addEventListener("change", () => saveBgm(storage(), settings));
  // つまみを選んだままにすると、地図を動かすキーが効かない
  slider.addEventListener("pointerup", () => slider.blur());

  player.restore(settings.choice);
  // ブラウザは、ページを操作するまで音を出させない。端末が音を止めたあとも、次の操作で戻す
  for (const type of ["pointerup", "keydown", "click"] as const) {
    document.addEventListener(
      type,
      (event) => {
        // 音楽を選ぶ操作は、選んだものだけを流す
        if (!(event.target instanceof Node && panel.contains(event.target))) {
          player.unlock();
        }
      },
      { capture: true },
    );
  }
  document.addEventListener("visibilitychange", () => player.setHidden(document.hidden));
}
