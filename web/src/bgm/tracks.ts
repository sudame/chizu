// BGM の曲の一覧。曲は web/public/bgm/ にある。
//
// どの曲も、頭から切れのよい小節数だけ進んだところで頭に戻り、そこから 7 秒かけて消える形で書き出されている。
// 戻ったあとの波形は曲の頭と同じなので、テンポと小節数から求めた長さで繰り返せば、継ぎ目なく流し続けられる。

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

/** 頭に戻ってから、曲に入っている消え際が十分に小さくなる（およそ −12 dB）までの長さ（秒）。 */
const TAIL_QUIET_SECONDS = 4.5;

/**
 * 順番に流すときに、曲の始まりから次の曲を始めるまでの長さ（秒）。
 * 前の曲が消えていく途中の、拍の頭にそろえる。拍が途切れず、違う調の音もぶつかって聞こえない。
 */
export function handoffSeconds(track: Track): number {
  const beat = beatSeconds(track);
  return loopSeconds(track) + Math.ceil(TAIL_QUIET_SECONDS / beat) * beat;
}

export function trackUrl(track: Track): string {
  return `/bgm/${track.id}.mp3`;
}
