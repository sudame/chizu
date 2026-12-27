import { gunzipSync, gzipSync } from "node:zlib";
import { describe, expect, it } from "vitest";
import { cityFileName, decodeCityFile, encodeCityFile } from "./file.ts";
import type { SaveContent } from "./protocol.ts";

const content: SaveContent = {
  savedAt: new Date(2026, 10, 1, 9, 5, 7).getTime(),
  meta: {
    formatVersion: 1,
    seed: "9223372036854775850",
    tick: 7_500,
    commandCount: 3,
    day: 1,
    secondOfDay: 60,
    money: "-1234567",
    stateHash: "00000000000000ff",
  },
  commands: new Uint8Array([1, 2, 3]).buffer,
  state: new Uint8Array([9, 8, 7, 6]).buffer,
  view: { x: 1.5, y: 2, zoom: 4 },
  picture: "data:image/webp;base64,AAAA",
  population: 120,
};

const bytesOf = async (blob: Blob) => new Uint8Array(await blob.arrayBuffer());

describe("街のファイル", () => {
  it("書いたファイルを読むと、同じ保存データに戻る", async () => {
    expect(await decodeCityFile(await encodeCityFile(content))).toEqual(content);
  });

  it("街の状態のない保存データも読み書きできる", async () => {
    const { state: _, ...old } = content;
    expect(await decodeCityFile(await encodeCityFile(old))).toEqual(old);
  });

  it("ほかの種類のファイルは断る", async () => {
    for (const other of ["", "メモ", gzipSync("ほかのプログラムが縮めた、長めのファイル")]) {
      await expect(decodeCityFile(new Blob([other]))).rejects.toThrow("街のファイルではない");
    }
  });

  it("途中で切れたファイルと、1 バイト壊れたファイルは断る", async () => {
    const bytes = await bytesOf(await encodeCityFile(content));
    const flipped = bytes.slice();
    const middle = flipped.length >> 1;
    flipped[middle] = (flipped[middle] ?? 0) ^ 0x10;
    for (const broken of [bytes.slice(0, -20), flipped]) {
      await expect(decodeCityFile(new Blob([broken]))).rejects.toThrow("壊れている");
    }
  });

  it("新しい形のファイルは、版を示して断る", async () => {
    const plain = new Uint8Array(gunzipSync(await bytesOf(await encodeCityFile(content))));
    plain[8] = 2;
    await expect(decodeCityFile(new Blob([gzipSync(plain)]))).rejects.toThrow("版 2 は読めない");
  });

  it("値の壊れたファイルは断る", async () => {
    const broken = { ...content, meta: { ...content.meta, money: "abc" } };
    await expect(decodeCityFile(await encodeCityFile(broken))).rejects.toThrow("壊れている");
  });

  it("名前に、街の日数と保存した日時を入れる", () => {
    expect(cityFileName(content)).toBe("chizu-day2-20261101-090507.chizu");
  });
});
