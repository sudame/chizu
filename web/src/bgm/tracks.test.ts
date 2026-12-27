import { readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";
import { handoffSeconds, loopSeconds, TRACKS, trackUrl } from "./tracks.ts";

test("一覧の曲と、置いてある曲のファイルが同じ", () => {
  const files = readdirSync(fileURLToPath(new URL("../../public/bgm", import.meta.url)));
  expect(TRACKS.map((t) => trackUrl(t).replace("/bgm/", "")).sort()).toEqual(files.sort());
});

test("次の曲は、前の曲が消えきる前の、拍の頭で始まる", () => {
  for (const track of TRACKS) {
    const after = handoffSeconds(track) - loopSeconds(track);
    // 曲は、頭に戻ってから 7 秒で終わる
    expect(after, track.id).toBeGreaterThanOrEqual(4.5);
    expect(after, track.id).toBeLessThan(6);
    const beats = (after * track.bpm) / 60;
    expect(beats, track.id).toBeCloseTo(Math.round(beats), 6);
  }
});
