import { readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";
import { fadeLevel, handoff, loopSeconds, TRACKS, trackUrl } from "./tracks.ts";

test("一覧の曲と、置いてある曲のファイルが同じ", () => {
  const files = readdirSync(fileURLToPath(new URL("../../public/bgm", import.meta.url)));
  const listed = TRACKS.flatMap((t) => [trackUrl(t, "ogg"), trackUrl(t, "mp3")]);
  expect(listed.map((url) => url.replace("/bgm/", "")).sort()).toEqual(files.sort());
});

test("次の曲は、前の曲が消えきる前の、拍の頭で始まる", () => {
  for (const track of TRACKS) {
    const loop = loopSeconds(track);
    // 次の曲の読み込みが遅れたときも、いまの曲の拍にそろえる
    for (const earliest of [0, loop + 10.1]) {
      const { fade, next } = handoff(track, earliest);
      expect(fade, track.id).toBeGreaterThanOrEqual(Math.max(loop, earliest));
      expect(fadeLevel(next - fade), track.id).toBeLessThan(0.3);
      expect(fadeLevel(next - fade), track.id).toBeGreaterThan(0.05);
      const beats = ((next - loop) * track.bpm) / 60;
      expect(beats, track.id).toBeCloseTo(Math.round(beats), 6);
    }
  }
});
