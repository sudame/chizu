// WASM を読み込みながら、届いた割合を知らせる。

import init, { type InitOutput } from "../wasm/chizu_wasm.js";
import wasmUrl from "../wasm/chizu_wasm_bg.wasm?url";
import { countBytes } from "./count-bytes.ts";

// vite.config.ts が埋め込む、圧縮していない WASM のバイト数。
// 圧縮して配られると、Content-Length は圧縮後の大きさで、読み取れる中身の大きさと合わない
declare const __CHIZU_WASM_BYTES__: number;

export async function loadWasm(report: (ratio: number) => void): Promise<InitOutput> {
  const response = await fetch(wasmUrl);
  // 数えるのは写しの側にし、元の応答をそのまま渡す。作り直した応答を渡すと、
  // ブラウザが覚えているコンパイルずみのコードを使えず、2 回目からの読み込みが遅くなる
  const copy = response.ok ? response.clone().body : null;
  if (copy !== null) {
    // 途中で切れたことは、元の応答を読む init が知らせる
    countBytes(copy, __CHIZU_WASM_BYTES__, report).catch(() => {});
  }
  return init({ module_or_path: response });
}
