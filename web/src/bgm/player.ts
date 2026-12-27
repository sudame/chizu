// BGM を流すしくみ。曲は選ばれてから読み込み、使い終わったら手放す。
// 展開した曲は 1 曲で 40 MB 近くあるので、手元に置くのは、流している曲と、次に流す曲だけにする。

import type { BgmChoice } from "./settings.ts";
import {
  FADE_SECONDS,
  fadeLevel,
  handoff,
  loopSeconds,
  TRACKS,
  type Track,
  type TrackFormat,
  type TrackId,
} from "./tracks.ts";

/**
 * `waiting` は、ブラウザが音を許すのを待っている。ページを開いてから一度も操作していないと、音を出せない。
 */
export type BgmStatus = "off" | "waiting" | "loading" | "playing" | "error";
export type BgmState = { choice: BgmChoice; status: BgmStatus; playing: TrackId | null };

export type BgmDeps = {
  createContext: () => AudioContext;
  fetchTrack: (track: Track, format: TrackFormat, signal: AbortSignal) => Promise<ArrayBuffer>;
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

/** mp3 を繰り返すときに戻る先（秒）。曲の頭のすぐあとで、消え際の音量がまだ下がっていない所にする。 */
const MP3_LOOP_START = 0.1;
/** 別のものを選んだときに、前の曲を消す長さ（秒）。 */
const SWITCH_FADE = 0.6;
/** 順番に流すときに、次の曲を読み込み始める、消し始めるまでの残り（秒）。 */
const PRELOAD_SECONDS = 30;
/** 次の曲をどれも読めなかったときに、やり直すまでの長さ（秒）。 */
const RETRY_SECONDS = 5;
/** 音を出す予定は、少し先に入れる（秒）。 */
const SCHEDULE_AHEAD = 0.05;

type Voice = {
  track: Track;
  source: AudioBufferSourceNode;
  gain: GainNode;
  /** 流れ始める時刻（AudioContext の時計）。 */
  start: number;
  /** 次の曲へ替わるために消し始める時刻。まだ決めていなければ null。 */
  fadeAt: number | null;
  /** 消すのをやめたときの音量。ふだんは 1。 */
  level: number;
};

/** 消していく音量の曲線。 */
const FADE_CURVE = Float32Array.from({ length: 65 }, (_, i) => fadeLevel((i / 64) * FADE_SECONDS));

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
  /** 次の曲を読めなかったときに、やり直す時刻。 */
  let retryAt = 0;
  /** ogg を展開できないブラウザでは、一度失敗したら、あとは mp3 を使う。 */
  let format: TrackFormat = "ogg";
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
    voice.gain.gain.setValueAtTime(voice.level, at);
    voice.gain.gain.linearRampToValueAtTime(0, at + fade);
    voice.source.stop(at + fade);
  };

  const startVoice = (track: Track, buffer: AudioBuffer, at: number): Voice => {
    const { ctx, out } = ready();
    const source = ctx.createBufferSource();
    source.buffer = buffer;
    source.loop = true;
    // 1 周より長ければ、消え際の付いた mp3 である
    const loop = loopSeconds(track);
    if (buffer.duration > loop + 1) {
      source.loopStart = MP3_LOOP_START;
      source.loopEnd = MP3_LOOP_START + loop;
    }
    const gain = ctx.createGain();
    source.connect(gain);
    gain.connect(out);
    source.addEventListener("ended", () => gain.disconnect());
    source.start(at);
    return { track, source, gain, start: at, fadeAt: null, level: 1 };
  };

  const load = async (track: Track, signal: AbortSignal): Promise<AudioBuffer> => {
    const used = format;
    const bytes = await deps.fetchTrack(track, used, signal);
    signal.throwIfAborted();
    try {
      const buffer = await ready().ctx.decodeAudioData(bytes);
      signal.throwIfAborted();
      return buffer;
    } catch (error) {
      if (signal.aborted || used === "mp3") {
        throw error;
      }
      format = "mp3";
      return load(track, signal);
    }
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
        current = startVoice(track, buffer, at);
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
      if (current !== null) {
        current.source.stop((current.fadeAt ?? now) + FADE_SECONDS);
      }
      current = upcoming;
      upcoming = null;
      update({ playing: current.track.id });
    }
  };

  /** 決めてあった次の曲をやめる。いまの曲を消し始めていたら、そこまでの音量で止める。 */
  const dropUpcoming = (now: number) => {
    if (upcoming === null) {
      return;
    }
    upcoming.source.stop();
    upcoming = null;
    if (current !== null && current.fadeAt !== null) {
      current.level = fadeLevel(now - current.fadeAt);
      current.fadeAt = null;
      current.gain.gain.cancelScheduledValues(0);
      current.gain.gain.setValueAtTime(current.level, now);
    }
  };

  /** 順番に流すときの、次の曲を読み込んで、始まる時刻を決める。 */
  const prepareNext = async (from: Voice): Promise<void> => {
    const mine = new AbortController();
    loading = mine;
    let track = from.track;
    // どの曲も読めなければ、いまの曲を繰り返したまま、間をおいてやり直す
    for (let i = 1; i < TRACKS.length; i++) {
      track = nextOf(track);
      try {
        const buffer = await load(track, mine.signal);
        const { fade, next } = handoff(
          from.track,
          ready().ctx.currentTime + SCHEDULE_AHEAD - from.start,
        );
        upcoming = startVoice(track, buffer, from.start + next);
        from.fadeAt = from.start + fade;
        from.gain.gain.setValueCurveAtTime(FADE_CURVE, from.fadeAt, FADE_SECONDS);
        loading = null;
        return;
      } catch {
        if (mine.signal.aborted) {
          return;
        }
      }
    }
    loading = null;
    retryAt = ready().ctx.currentTime + RETRY_SECONDS;
  };

  const syncRunning = () => {
    if (context === null) {
      return;
    }
    if (hidden || state.choice === "off") {
      void context.suspend();
    } else {
      // 止めている途中は state がまだ running のことがあるので、見ずに呼ぶ。許されなければ、次の操作でもう一度試す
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
      const silent = current === null;
      current = null;
      update({ choice, status: "off", playing: null });
      if (silent) {
        syncRunning();
      }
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
        now >= retryAt &&
        now >= current.start + loopSeconds(current.track) - PRELOAD_SECONDS
      ) {
        void prepareNext(current);
      }
    },
  };
}
