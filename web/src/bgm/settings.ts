// どの BGM を流すかと音量を、localStorage に覚える。
// localStorage は使えないことがあるので、読み書きは握りつぶして動き続ける。

import { TRACKS, type TrackId } from "./tracks.ts";

/** 流さない、順番に流す、1 曲を繰り返す、のどれか。 */
export type BgmChoice = "off" | "mix" | TrackId;

export const BGM_CHOICE_KEY = "chizu.bgm";
export const BGM_VOLUME_KEY = "chizu.bgm.volume";
/** つまみの位置（0〜1）。 */
export const DEFAULT_VOLUME = 0.7;

export type BgmSettings = { choice: BgmChoice; volume: number };

const isChoice = (v: unknown): v is BgmChoice =>
  v === "off" || v === "mix" || TRACKS.some((t) => t.id === v);

/** 覚えているものを読む。覚えていない、読めない、知らない値のときは、流さない。 */
export function loadBgm(storage: Pick<Storage, "getItem"> | null): BgmSettings {
  const read = (key: string) => {
    try {
      return storage?.getItem(key) ?? null;
    } catch {
      return null;
    }
  };
  const choice = read(BGM_CHOICE_KEY);
  const saved = read(BGM_VOLUME_KEY);
  const volume = saved === null || saved === "" ? Number.NaN : Number(saved);
  return {
    choice: isChoice(choice) ? choice : "off",
    volume: volume >= 0 && volume <= 1 ? volume : DEFAULT_VOLUME,
  };
}

export function saveBgm(storage: Pick<Storage, "setItem"> | null, settings: BgmSettings): void {
  try {
    storage?.setItem(BGM_CHOICE_KEY, settings.choice);
    storage?.setItem(BGM_VOLUME_KEY, String(settings.volume));
  } catch {
    // 覚えられないだけで、いまの曲は流す
  }
}
