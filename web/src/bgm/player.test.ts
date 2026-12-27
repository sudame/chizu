import { expect, test } from "vitest";
import { type BgmState, createBgmPlayer } from "./player.ts";
import { handoff, loopSeconds, TRACKS, type Track } from "./tracks.ts";

const handoffSeconds = (track: Track) => handoff(track).next;

type FakeSource = {
  track: string;
  startAt: number;
  stopAt: number;
  loop: boolean;
  loopStart: number;
  loopEnd: number;
};

/** 時計を手で進める AudioContext の代わり。曲の中身は、曲の id で見分ける。 */
function setup(broken: (track: Track) => boolean = () => false, ogg = true) {
  const sources: FakeSource[] = [];
  const fetched: string[] = [];
  const states: BgmState[] = [];
  const param = () => ({
    value: 1,
    setValueAtTime() {},
    linearRampToValueAtTime() {},
    setValueCurveAtTime() {},
    setTargetAtTime() {},
    cancelScheduledValues() {},
  });
  const context = {
    currentTime: 0,
    state: "suspended",
    destination: {},
    resume: async () => {
      context.state = "running";
    },
    suspend: async () => {
      context.state = "suspended";
    },
    createGain: () => ({ gain: param(), connect() {}, disconnect() {} }),
    decodeAudioData: async (bytes: ArrayBuffer) => {
      const [id, format] = new TextDecoder().decode(bytes).split(".");
      if (format === "ogg" && !ogg) {
        throw new Error("展開できない");
      }
      const loop = loopSeconds(TRACKS.find((x) => x.id === id) as Track);
      return { track: id, duration: format === "ogg" ? loop : loop + 7 };
    },
    createBufferSource: () => {
      const source = {
        buffer: { track: "" },
        startAt: Number.NaN,
        stopAt: Number.POSITIVE_INFINITY,
        loop: false,
        loopStart: 0,
        loopEnd: 0,
        get track() {
          return source.buffer.track;
        },
        connect() {},
        addEventListener() {},
        start(at: number) {
          source.startAt = at;
        },
        stop(at = context.currentTime) {
          source.stopAt = at;
        },
      };
      sources.push(source);
      return source;
    },
  };
  const player = createBgmPlayer({
    createContext: () => context as unknown as AudioContext,
    fetchTrack: async (track, format) => {
      fetched.push(track.id);
      if (broken(track)) {
        throw new Error("読めない");
      }
      return new TextEncoder().encode(`${track.id}.${format}`).buffer as ArrayBuffer;
    },
    onChange: (state) => states.push(state),
  });
  const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
  return {
    player,
    context,
    sources,
    fetched,
    settle,
    last: () => states.at(-1),
    /** 時計を進め、曲の入れ替えを見張る処理を回す。 */
    async advanceTo(time: number) {
      context.currentTime = time;
      player.tick();
      await settle();
    },
  };
}

const [first, second, third] = TRACKS as readonly [Track, Track, Track];

test("1 曲を選ぶと、その曲だけを読み込み、丸ごと繰り返す", async () => {
  const t = setup();
  t.player.select("after-last-train");
  await t.settle();
  expect(t.fetched).toEqual(["after-last-train"]);
  expect(t.last()).toEqual({
    choice: "after-last-train",
    status: "playing",
    playing: "after-last-train",
  });
  expect(t.sources).toMatchObject([{ loop: true, loopStart: 0, loopEnd: 0 }]);
});

test("ogg を展開できないブラウザでは、mp3 の 1 周ぶんを繰り返す", async () => {
  const t = setup(() => false, false);
  t.player.select("first-road");
  await t.settle();
  const [source] = t.sources;
  expect(source?.loop).toBe(true);
  expect((source?.loopEnd ?? 0) - (source?.loopStart ?? 0)).toBeCloseTo(loopSeconds(second), 9);
  // 次からは、はじめから mp3 を読む
  t.fetched.length = 0;
  t.player.select("skyscraper");
  await t.settle();
  expect(t.fetched).toEqual(["skyscraper"]);
});

test("順番に流すと、次の曲を前もって読み込み、決めた時刻に始める", async () => {
  const t = setup();
  t.player.select("mix");
  await t.settle();
  const start = t.sources[0]?.startAt ?? 0;
  await t.advanceTo(30);
  expect(t.fetched).toEqual([first.id]);
  const handoff = start + handoffSeconds(first);
  await t.advanceTo(handoff - 20);
  expect(t.fetched).toEqual([first.id, second.id]);
  expect(t.sources[1]?.startAt).toBeCloseTo(handoff, 9);
  // 始まるまでは、前の曲を流れている曲として見せる
  expect(t.last()?.playing).toBe(first.id);
  await t.advanceTo(handoff + 0.1);
  expect(t.last()?.playing).toBe(second.id);
  expect(t.sources).toHaveLength(2);
});

test("最後の曲のあとは、最初の曲に戻る", async () => {
  const t = setup();
  t.player.select("mix");
  await t.settle();
  for (let i = 0; i < TRACKS.length; i++) {
    const end = (t.sources[i]?.startAt ?? 0) + handoffSeconds(TRACKS[i] as Track);
    await t.advanceTo(end - 10);
    await t.advanceTo(end);
  }
  expect(t.sources.map((s) => s.track)).toEqual([...TRACKS.map((x) => x.id), first.id]);
});

test("順番に流しているときに読めない曲があれば、飛ばして次を流す", async () => {
  const t = setup((track) => track === second);
  t.player.select("mix");
  await t.settle();
  await t.advanceTo(handoffSeconds(first) - 10);
  expect(t.sources[1]?.track).toBe(third.id);
});

test("次の曲を決めたあとに 1 曲を選ぶと、次の曲はやめる", async () => {
  const t = setup();
  t.player.select("mix");
  await t.settle();
  await t.advanceTo(handoffSeconds(first) - 10);
  t.player.select("skyscraper");
  await t.settle();
  expect(t.sources[1]?.stopAt).toBe(t.context.currentTime);
  expect(t.last()?.playing).toBe("skyscraper");
  await t.advanceTo(1000);
  expect(t.sources).toHaveLength(3);
});

test("続けて選び直すと、最後に選んだ曲だけが流れる", async () => {
  const t = setup();
  t.player.select("first-road");
  t.player.select("riverside-16bit");
  await t.settle();
  expect(t.sources.map((s) => s.track)).toEqual(["riverside-16bit"]);
});

test("読み込んでいる途中でやめると、流れない", async () => {
  const t = setup();
  t.player.select("first-road");
  t.player.select("off");
  await t.settle();
  expect(t.sources).toEqual([]);
  expect(t.last()).toEqual({ choice: "off", status: "off", playing: null });
});

test("読み込んでいる途中でやめても、音の出口を止める", async () => {
  const t = setup();
  t.player.select("first-road");
  expect(t.context.state).toBe("running");
  t.player.select("off");
  expect(t.context.state).toBe("suspended");
});

test("次の曲を読めなくても、いまの曲が流れているあいだはやり直す", async () => {
  let broken = false;
  const t = setup(() => broken);
  t.player.select("mix");
  await t.settle();
  const end = handoffSeconds(first);
  broken = true;
  await t.advanceTo(end - 25);
  await t.settle();
  expect(t.last()?.status).toBe("playing");
  const tried = t.fetched.length;
  await t.advanceTo(end - 24);
  expect(t.fetched).toHaveLength(tried);
  broken = false;
  // 1 周を過ぎてから読めたら、いまの曲の拍に合わせて替わる
  const late = loopSeconds(first) + 20;
  await t.advanceTo(late);
  expect(t.sources[1]?.track).toBe(second.id);
  expect(t.sources[1]?.startAt).toBeGreaterThan(late);
});

test("読めなければ失敗を知らせ、同じ曲を選び直すとやり直す", async () => {
  let broken = true;
  const t = setup(() => broken);
  t.player.select("first-road");
  await t.settle();
  expect(t.last()?.status).toBe("error");
  broken = false;
  t.player.select("first-road");
  await t.settle();
  expect(t.last()?.status).toBe("playing");
});

test("覚えていた曲は、画面を操作するまで読み込まない", async () => {
  const t = setup();
  t.player.restore("first-road");
  await t.settle();
  expect(t.last()?.status).toBe("waiting");
  expect(t.fetched).toEqual([]);
  t.player.unlock();
  await t.settle();
  expect(t.last()?.status).toBe("playing");
  t.player.unlock();
  await t.settle();
  expect(t.fetched).toEqual(["first-road"]);
});

test("ページが隠れているあいだは止め、戻ると続ける", async () => {
  const t = setup();
  t.player.select("first-road");
  await t.settle();
  t.player.setHidden(true);
  expect(t.context.state).toBe("suspended");
  t.player.setHidden(false);
  expect(t.context.state).toBe("running");
});
