// BGM を流すしくみ。曲は選ばれてから読み込み、使い終わったら手放す。
// 展開した曲は 1 曲で 40 MB 近くあるので、手元に置くのは、流している曲と、次に流す曲だけにする。

import type { BgmChoice } from "./settings.ts";
import { handoffSeconds, loopSeconds, TRACKS, type Track, type TrackId } from "./tracks.ts";

/**
 * `waiting` は、ブラウザが音を許すのを待っている。ページを開いてから一度も操作していないと、音を出せない。
 */
export type BgmStatus = "off" | "waiting" | "loading" | "playing" | "error";
export type BgmState = { choice: BgmChoice; status: BgmStatus; playing: TrackId | null };

export type BgmDeps = {
  createContext: () => AudioContext;
  fetchTrack: (track: Track, signal: AbortSignal) => Promise<ArrayBuffer>;
  onChange: (state: BgmState) => void;
};

export type BgmPlayer = {
  /** 流すものを選ぶ。画面の操作の中で呼ぶ。同じものを選び直すと、失敗していたときだけやり直す。 */
  select(choice: BgmChoice): void;
  /** 前に選んだものを覚えていたとき、操作を待って流す。 */
  restore(choice: BgmChoice): void;
  /** 画面の操作があるたびに呼ぶ。音を許されていなければ、ここで流し始める。 */
  unlock(): void;
  /** つまみの位置（0〜1）。 */
  setVolume(volume: number): void;
  /** ページが隠れているあいだは止める。 */
  setHidden(hidden: boolean): void;
  /** 次の曲の支度と入れ替え。流しているあいだ、ときどき呼ぶ。 */
  tick(): void;
};

/** 繰り返しで戻る先（秒）。曲の頭のすぐあとで、消え際の音量がまだ下がっていない所にする。 */
const LOOP_START = 0.1;
/** 別のものを選んだときに、前の曲を消す長さ（秒）。 */
const SWITCH_FADE = 0.6;
/** 順番に流すときに、次の曲に重なった前の曲を消す長さ（秒）。 */
const HANDOFF_FADE = 1.5;
/** 順番に流すときに、次の曲を読み込み始める、入れ替えまでの残り（秒）。 */
const PRELOAD_SECONDS = 30;
/** 音を出す予定は、少し先に入れる（秒）。 */
const SCHEDULE_AHEAD = 0.05;

type Voice = {
  track: Track;
  source: AudioBufferSourceNode;
  gain: GainNode;
  /** 流れ始める時刻（AudioContext の時計）。 */
  start: number;
};

const nextOf = (track: Track): Track =>
  TRACKS[(TRACKS.indexOf(track) + 1) % TRACKS.length] as Track;

export function createBgmPlayer(deps: BgmDeps): BgmPlayer {
  let context: AudioContext | null = null;
  let master: GainNode | null = null;
  let volume = 1;
  let hidden = false;
  let state: BgmState = { choice: "off", status: "off", playing: null };
  let current: Voice | null = null;
  /** 順番に流すときの、始まる時刻を決めた次の曲。 */
  let upcoming: Voice | null = null;
  /** 読み込み中のもの。選び直したら取り消す。 */
  let loading: AbortController | null = null;

  const update = (change: Partial<BgmState>) => {
    const next = { ...state, ...change };
    if (
      next.choice !== state.choice ||
      next.status !== state.status ||
      next.playing !== state.playing
    ) {
      state = next;
      deps.onChange(state);
    }
  };

  // 耳には音の強さの比で大きさが聞こえるので、つまみの真ん中が半分に聞こえるよう 2 乗する
  const gainOf = (v: number) => v * v;

  const ready = (): { ctx: AudioContext; out: GainNode } => {
    if (context === null || master === null) {
      context = deps.createContext();
      master = context.createGain();
      master.gain.value = gainOf(volume);
      master.connect(context.destination);
    }
    return { ctx: context, out: master };
  };

  const stopVoice = (voice: Voice | null, at: number, fade: number) => {
    if (voice === null) {
      return;
    }
    voice.gain.gain.setValueAtTime(1, at);
    voice.gain.gain.linearRampToValueAtTime(0, at + fade);
    voice.source.stop(at + fade);
  };

  const startVoice = (track: Track, buffer: AudioBuffer, at: number, loop: boolean): Voice => {
    const { ctx, out } = ready();
    const source = ctx.createBufferSource();
    source.buffer = buffer;
    if (loop) {
      source.loop = true;
      source.loopStart = LOOP_START;
      source.loopEnd = LOOP_START + loopSeconds(track);
    }
    const gain = ctx.createGain();
    source.connect(gain);
    gain.connect(out);
    source.addEventListener("ended", () => gain.disconnect());
    source.start(at);
    return { track, source, gain, start: at };
  };

  const load = async (track: Track, signal: AbortSignal): Promise<AudioBuffer> => {
    const bytes = await deps.fetchTrack(track, signal);
    signal.throwIfAborted();
    const buffer = await ready().ctx.decodeAudioData(bytes);
    signal.throwIfAborted();
    return buffer;
  };

  /** 始めから読み込んで流す。前の曲は、読み込めるまで流しておく。順番に流すときは、読めない曲を飛ばす。 */
  const begin = async (choice: "mix" | TrackId): Promise<void> => {
    loading?.abort();
    const mine = new AbortController();
    loading = mine;
    const { ctx } = ready();
    promote(ctx.currentTime);
    // 前に選んでいた曲の、次の曲の予定は取り消す
    dropUpcoming(ctx.currentTime);
    update({ choice, status: "loading" });
    const queue = choice === "mix" ? TRACKS : TRACKS.filter((t) => t.id === choice);
    for (const track of queue) {
      try {
        const buffer = await load(track, mine.signal);
        const at = ctx.currentTime + SCHEDULE_AHEAD;
        stopVoice(current, at, SWITCH_FADE);
        current = startVoice(track, buffer, at, choice !== "mix");
        loading = null;
        update({ status: "playing", playing: track.id });
        return;
      } catch {
        if (mine.signal.aborted) {
          return;
        }
      }
    }
    loading = null;
    stopVoice(current, ctx.currentTime, SWITCH_FADE);
    current = null;
    update({ status: "error", playing: null });
  };

  /** 次の曲が始まる時刻を過ぎていたら、いまの曲を入れ替える。 */
  const promote = (now: number) => {
    if (upcoming !== null && now >= upcoming.start) {
      current = upcoming;
      upcoming = null;
      update({ playing: current.track.id });
    }
  };

  /** 決めてあった次の曲をやめる。前の曲を消す予定も取り消し、いまの曲の音量に戻す。 */
  const dropUpcoming = (now: number) => {
    if (upcoming === null) {
      return;
    }
    upcoming.source.stop();
    upcoming = null;
    if (current !== null) {
      current.gain.gain.cancelScheduledValues(now);
      current.gain.gain.setValueAtTime(1, now);
    }
  };

  /** 順番に流すときの、次の曲を読み込んで、始まる時刻を決める。 */
  const prepareNext = async (from: Voice): Promise<void> => {
    const mine = new AbortController();
    loading = mine;
    // いまの曲しか読めないときは、いまの曲をもう一度流す
    let track = from.track;
    for (let i = 0; i < TRACKS.length; i++) {
      track = nextOf(track);
      try {
        const buffer = await load(track, mine.signal);
        const { ctx } = ready();
        // 読み込みが間に合わなければ、読み込めしだい始める
        const at = Math.max(
          from.start + handoffSeconds(from.track),
          ctx.currentTime + SCHEDULE_AHEAD,
        );
        upcoming = startVoice(track, buffer, at, false);
        stopVoice(from, at, HANDOFF_FADE);
        loading = null;
        return;
      } catch {
        if (mine.signal.aborted) {
          return;
        }
      }
    }
    // いまの曲は終わりまで流し、選び直せばやり直せるようにする
    loading = null;
    update({ status: "error", playing: null });
  };

  const syncRunning = () => {
    if (context === null) {
      return;
    }
    if (hidden || state.choice === "off") {
      void context.suspend();
    } else if (context.state !== "running") {
      // 許されなければ、次の操作でもう一度試す
      context.resume().catch(() => {});
    }
  };

  return {
    select(choice) {
      if (choice === state.choice && state.status !== "error" && state.status !== "waiting") {
        return;
      }
      if (choice !== "off") {
        void begin(choice);
        syncRunning();
        return;
      }
      loading?.abort();
      loading = null;
      if (context !== null) {
        const now = context.currentTime;
        promote(now);
        dropUpcoming(now);
        stopVoice(current, now, SWITCH_FADE);
        // 消え終わったら、音の出口も止める
        current?.source.addEventListener("ended", syncRunning);
      }
      current = null;
      update({ choice, status: "off", playing: null });
    },
    restore(choice) {
      if (choice !== "off") {
        update({ choice, status: "waiting" });
      }
    },
    unlock() {
      if (state.choice === "off") {
        return;
      }
      if (state.status === "waiting") {
        void begin(state.choice);
      }
      syncRunning();
    },
    setVolume(v) {
      volume = v;
      if (context !== null && master !== null) {
        // つまみを動かしているあいだに、ぷつぷつ鳴らないよう、なめらかに変える
        master.gain.setTargetAtTime(gainOf(v), context.currentTime, 0.02);
      }
    },
    setHidden(value) {
      hidden = value;
      syncRunning();
    },
    tick() {
      if (context === null || state.choice !== "mix" || current === null) {
        return;
      }
      const now = context.currentTime;
      promote(now);
      if (
        state.status === "playing" &&
        upcoming === null &&
        loading === null &&
        now >= current.start + handoffSeconds(current.track) - PRELOAD_SECONDS
      ) {
        void prepareNext(current);
      }
    },
  };
}
