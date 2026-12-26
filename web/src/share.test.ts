import { expect, test } from "vitest";
import { composeUrl, SHARE_URL, shareText } from "./share.ts";

test("投稿の文に、人がいれば人口を入れる", () => {
  expect(shareText(12_345)).toContain("人口 12,345 人");
  expect(shareText(0)).not.toContain("人口");
});

test("投稿の画面の URL に、文とゲームへのリンクが入る", () => {
  const x = new URL(composeUrl("x", "人口 10 人の街 & 川"));
  expect(x.origin + x.pathname).toBe("https://x.com/intent/post");
  expect(x.searchParams.get("text")).toBe("人口 10 人の街 & 川");
  expect(x.searchParams.get("url")).toBe(SHARE_URL);

  const bluesky = new URL(composeUrl("bluesky", "街"));
  expect(bluesky.origin + bluesky.pathname).toBe("https://bsky.app/intent/compose");
  expect(bluesky.searchParams.get("text")).toBe(`街\n${SHARE_URL}`);
});
