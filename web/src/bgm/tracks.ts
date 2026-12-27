// BGM の曲の一覧。曲は web/public/bgm/ にある。
//
// 同じ曲を 2 つの形式で置く。
// - ogg は 1 周ちょうどの長さで、そのまま繰り返せば継ぎ目なくつながる。軽いので、ふだんはこちらを使う。
// - mp3 は 1 周のあと頭に戻り、7 秒かけて消える。ogg を展開できないブラウザでだけ使う。
//   戻ったあとの波形は曲の頭と同じなので、テンポと小節数から求めた 1 周の長さで繰り返せば、こちらもつながる。

export type TrackId =
  | "empty-land"
  | "first-road"
  | "morning-crowd"
  | "skyscraper"
  | "after-last-train"
  | "riverside-16bit"
  | "skyscraper-16bit"
  | "dot-zoning-8bit"
  | "after-last-train-8bit";

export type Track = {
  id: TrackId;
  title: string;
  /** 昔のゲーム機のような音色の曲に付ける札。 */
  chip?: "8bit" | "16bit";
  /** index.html の symbol の id。 */
  icon: string;
  /** 1 分あたりの拍の数。どの曲も 4 拍子である。 */
  bpm: number;
  /** 頭に戻るまでの小節の数。 */
  bars: number;
};

/** 順番に流すときも、この並びで流す。 */
export const TRACKS: readonly Track[] = [
  { id: "empty-land", title: "まっさらな土地", icon: "i-land", bpm: 70, bars: 24 },
  { id: "first-road", title: "はじめの一本道", icon: "i-road", bpm: 94, bars: 40 },
  { id: "morning-crowd", title: "朝の人波", icon: "i-people", bpm: 112, bars: 48 },
  { id: "skyscraper", title: "摩天楼の設計図", icon: "i-office", bpm: 102, bars: 40 },
  { id: "after-last-train", title: "終電のあと", icon: "i-moon", bpm: 74, bars: 32 },
  {
    id: "riverside-16bit",
    title: "川沿いの新市街",
    chip: "16bit",
    icon: "i-wave",
    bpm: 92,
    bars: 40,
  },
  {
    id: "skyscraper-16bit",
    title: "摩天楼の設計図",
    chip: "16bit",
    icon: "i-office",
    bpm: 102,
    bars: 40,
  },
  {
    id: "dot-zoning-8bit",
    title: "ドットの区画整理",
    chip: "8bit",
    icon: "i-zone",
    bpm: 116,
    bars: 40,
  },
  {
    id: "after-last-train-8bit",
    title: "終電のあと",
    chip: "8bit",
    icon: "i-moon",
    bpm: 74,
    bars: 32,
  },
];

const beatSeconds = (track: Track) => 60 / track.bpm;

/** 頭に戻るまでの長さ（秒）。 */
export function loopSeconds(track: Track): number {
  return track.bars * 4 * beatSeconds(track);
}

/** 順番に流すときに、1 周した曲を消す長さ（秒）。 */
export const FADE_SECONDS = 7;
/** 消し始めてから、十分に小さくなる（およそ −12 dB）までの長さ（秒）。 */
const FADE_QUIET_SECONDS = 4.5;

/** 消し始めてから seconds 秒たったときの音量（1〜0）。 */
export function fadeLevel(seconds: number): number {
  const t = Math.min(Math.max(seconds / FADE_SECONDS, 0), 1);
  return (1 + Math.cos(Math.PI * t)) / 2;
}

/**
 * 順番に流すときの、曲の始まりから数えた、消し始める時刻と次の曲を始める時刻（秒）。
 * ふだんは 1 周したところで消し始める。earliest がそれより遅ければ、その次の拍の頭まで待つ。
 * 次の曲は、前の曲が消えていく途中の拍の頭で始める。拍が途切れず、違う調の音もぶつかって聞こえない。
 */
export function handoff(track: Track, earliest = 0): { fade: number; next: number } {
  const beat = beatSeconds(track);
  const loop = loopSeconds(track);
  const fade = loop + Math.max(0, Math.ceil((earliest - loop) / beat)) * beat;
  return { fade, next: fade + Math.ceil(FADE_QUIET_SECONDS / beat) * beat };
}

export type TrackFormat = "ogg" | "mp3";

export function trackUrl(track: Track, format: TrackFormat): string {
  return `/bgm/${track.id}.${format}`;
}
