import { expect, test } from "vitest";
import { BGM_CHOICE_KEY, BGM_VOLUME_KEY, DEFAULT_VOLUME, loadBgm, saveBgm } from "./settings.ts";

function fakeStorage(entries: Record<string, string> = {}) {
  const map = new Map(Object.entries(entries));
  return {
    getItem: (key: string) => map.get(key) ?? null,
    setItem: (key: string, value: string) => void map.set(key, value),
  };
}

test("覚えていないときと読めないときは、流さない", () => {
  const off = { choice: "off", volume: DEFAULT_VOLUME };
  expect(loadBgm(fakeStorage())).toEqual(off);
  expect(loadBgm(null)).toEqual(off);
  const blocked = {
    getItem: () => {
      throw new Error("読めない");
    },
  };
  expect(loadBgm(blocked)).toEqual(off);
});

test("知らない曲と、範囲の外の音量は使わない", () => {
  for (const volume of ["2", "-1", "x", ""]) {
    const stored = fakeStorage({ [BGM_CHOICE_KEY]: "gone", [BGM_VOLUME_KEY]: volume });
    expect(loadBgm(stored)).toEqual({ choice: "off", volume: DEFAULT_VOLUME });
  }
});

test("選んだものと音量を覚える。音量 0 も覚える", () => {
  const stored = fakeStorage();
  saveBgm(stored, { choice: "mix", volume: 0 });
  expect(loadBgm(stored)).toEqual({ choice: "mix", volume: 0 });
});
