import { expect, test } from "vitest";
import { countBytes } from "./count-bytes.ts";

const streamOf = (sizes: number[]) =>
  new ReadableStream<Uint8Array>({
    start(controller) {
      for (const size of sizes) {
        controller.enqueue(new Uint8Array(size));
      }
      controller.close();
    },
  });

test("届いた割合を知らせ、最後に 1 を知らせる", async () => {
  const seen: number[] = [];
  await countBytes(streamOf([250, 250, 500]), 1000, (r) => seen.push(r));
  expect(seen).toEqual([0.25, 0.5, 1, 1]);
});

test("細かく届いても、知らせるのはおおよそ 1% ごとにする", async () => {
  const seen: number[] = [];
  await countBytes(streamOf(Array(10_000).fill(1)), 10_000, (r) => seen.push(r));
  expect(seen.length).toBeGreaterThan(50);
  expect(seen.length).toBeLessThanOrEqual(101);
});
