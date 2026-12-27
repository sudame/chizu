// 街を 1 つのファイルにして手元に残し、あとで開けるようにする。
//
// 中身は、IndexedDB の 1 枠と同じ保存データから枠の名前を除いたものである。並びは、印（8 バイト）、
// ファイルの形の版（u32）、見出しの JSON の長さ（u32）、見出し、記録、街の状態で、数はリトルエンディアンで書く。
// 全体を gzip で縮める。gzip は検査の値を持つので、途中で切れたファイルや壊れたファイルは、伸ばすときに断れる。

import { isSaveContent, type SaveContent } from "./protocol.ts";

const MAGIC = new TextEncoder().encode("CHIZUSAV");
const FILE_VERSION = 1;
const HEAD_BYTES = MAGIC.length + 8;

/** 開けないファイル。message は画面に出す理由である。 */
export class CityFileError extends Error {}

type Header = Omit<SaveContent, "commands" | "state"> & {
  commandsBytes: number;
  /** 街の状態のない保存データでは null。 */
  stateBytes: number | null;
};

export async function encodeCityFile(content: SaveContent): Promise<Blob> {
  const { commands, state, ...rest } = content;
  const header: Header = {
    ...rest,
    commandsBytes: commands.byteLength,
    stateBytes: state?.byteLength ?? null,
  };
  const json = new TextEncoder().encode(JSON.stringify(header));
  const head = new Uint8Array(HEAD_BYTES);
  head.set(MAGIC);
  const view = new DataView(head.buffer);
  view.setUint32(MAGIC.length, FILE_VERSION, true);
  view.setUint32(MAGIC.length + 4, json.length, true);
  const plain = new Blob([head, json, commands, ...(state === undefined ? [] : [state])]);
  const packed = await new Response(
    plain.stream().pipeThrough(new CompressionStream("gzip")),
  ).arrayBuffer();
  return new Blob([packed], { type: "application/octet-stream" });
}

/** ファイルを読み、値まで確かめて返す。開けないときは CityFileError を投げる。 */
export async function decodeCityFile(file: Blob): Promise<SaveContent> {
  const signature = new Uint8Array(await file.slice(0, 2).arrayBuffer());
  if (signature[0] !== 0x1f || signature[1] !== 0x8b) {
    throw new CityFileError("chizu の街のファイルではない");
  }
  let bytes: ArrayBuffer;
  try {
    bytes = await new Response(
      file.stream().pipeThrough(new DecompressionStream("gzip")),
    ).arrayBuffer();
  } catch {
    throw new CityFileError("ファイルが壊れている");
  }
  if (
    bytes.byteLength < HEAD_BYTES ||
    !MAGIC.every((b, i) => new Uint8Array(bytes, 0, MAGIC.length)[i] === b)
  ) {
    throw new CityFileError("chizu の街のファイルではない");
  }
  const view = new DataView(bytes);
  const version = view.getUint32(MAGIC.length, true);
  if (version !== FILE_VERSION) {
    throw new CityFileError(`ファイルの形の版 ${version} は読めない（読めるのは ${FILE_VERSION}）`);
  }
  const jsonEnd = HEAD_BYTES + view.getUint32(MAGIC.length + 4, true);
  let header: Partial<Header> | null;
  try {
    header = JSON.parse(new TextDecoder().decode(bytes.slice(HEAD_BYTES, jsonEnd)));
  } catch {
    throw new CityFileError("ファイルが壊れている");
  }
  const { commandsBytes, stateBytes, ...rest } = header ?? {};
  const commandsEnd = jsonEnd + Number(commandsBytes);
  if (commandsEnd + Number(stateBytes) !== bytes.byteLength) {
    throw new CityFileError("ファイルが壊れている");
  }
  const content: unknown = {
    ...rest,
    commands: bytes.slice(jsonEnd, commandsEnd),
    ...(stateBytes === null ? {} : { state: bytes.slice(commandsEnd) }),
  };
  if (!isSaveContent(content)) {
    throw new CityFileError("ファイルが壊れている");
  }
  return content;
}

const pad = (n: number) => String(n).padStart(2, "0");

/** ダウンロードするファイルの名前。並べたときに、街の日数と保存した日時で見分けられるようにする。 */
export function cityFileName(content: SaveContent): string {
  const at = new Date(content.savedAt);
  const date = `${at.getFullYear()}${pad(at.getMonth() + 1)}${pad(at.getDate())}`;
  const time = `${pad(at.getHours())}${pad(at.getMinutes())}${pad(at.getSeconds())}`;
  return `chizu-day${content.meta.day + 1}-${date}-${time}.chizu`;
}
