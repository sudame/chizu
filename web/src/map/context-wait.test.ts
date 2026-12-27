import { expect, test } from "vitest";
import { CONTEXT_WAIT_MS, ContextWait, environmentText } from "./context-wait.ts";

function memoryStore() {
  const values = new Map<string, string>();
  return {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => void values.set(key, value),
    removeItem: (key: string) => void values.delete(key),
  };
}

/** 待ちが終わるまで枠を進め、終わり方を返す。 */
function waitOut(wait: ContextWait): string {
  for (let t = 0; t < CONTEXT_WAIT_MS * 2; t += 100) {
    const next = wait.step(100);
    if (next !== "wait") {
      return next;
    }
  }
  return "wait";
}

test("戻るのを待ち、戻らなければ 1 度だけ読み直して、次はあきらめる", () => {
  const store = memoryStore();
  const first = new ContextWait(store);
  expect(first.step(100)).toBe("wait");
  expect(waitOut(first)).toBe("reload");
  expect(waitOut(new ContextWait(store))).toBe("give-up");
});

test("戻ったあとにまた失われたら、はじめから待つ", () => {
  const wait = new ContextWait(memoryStore());
  for (let t = 0; t < CONTEXT_WAIT_MS - 100; t += 100) {
    wait.step(100);
  }
  wait.restart();
  expect(wait.step(100)).toBe("wait");
});

test("地図を描けたら、また読み直せる", () => {
  const store = memoryStore();
  expect(waitOut(new ContextWait(store))).toBe("reload");
  new ContextWait(store).drawn();
  expect(waitOut(new ContextWait(store))).toBe("reload");
});

test("裏に回っていた長い間は、待った時間に数えない", () => {
  expect(new ContextWait(memoryStore()).step(60_000)).toBe("wait");
});

test("覚える所を使えなければ、読み直しを繰り返さないようにあきらめる", () => {
  expect(waitOut(new ContextWait(null))).toBe("give-up");
  const broken = () => {
    throw new Error("使えない");
  };
  const store = { getItem: broken, setItem: broken, removeItem: broken };
  expect(waitOut(new ContextWait(store))).toBe("give-up");
  expect(() => new ContextWait(store).drawn()).not.toThrow();
});

test("機種とブラウザの版を短く残す", () => {
  const ua =
    "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.7 Mobile/15E148 Safari/604.1";
  expect(environmentText(ua, { width: 390, height: 844, dpr: 3 })).toBe(
    "(iPhone; CPU iPhone OS 18_7 like Mac OS X) Version/18.7 Mobile/15E148 Safari/604.1 390×844@3",
  );
});
