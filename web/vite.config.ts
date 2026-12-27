import { statSync } from "node:fs";
import { defineConfig, type Plugin } from "vite";
import { devToolsEnabled, selectHtml } from "./dev-tools.ts";
import { feedbackPlugin } from "./feedback-plugin.ts";

// SharedArrayBuffer を使うには、ページが cross-origin isolated でなければならない
const crossOriginIsolation = {
  "Cross-Origin-Opener-Policy": "same-origin",
  "Cross-Origin-Embedder-Policy": "require-corp",
};

// scripts/play.sh が渡す、配信している版（コミットの短いハッシュと日時）を右下に小さく出す
function playVersionPlugin(version: string | undefined): Plugin {
  return {
    name: "chizu-play-version",
    transformIndexHtml() {
      if (version === undefined) {
        return [];
      }
      return [
        {
          tag: "div",
          attrs: {
            id: "play-version",
            style:
              "position:fixed;right:4px;bottom:2px;font:11px monospace;color:#aaa;pointer-events:none",
          },
          children: version,
          injectTo: "body",
        },
      ];
    },
  };
}

// index.html から、開発用の部分か本番だけの部分の片方を外す
function devToolsHtmlPlugin(devTools: boolean): Plugin {
  return {
    name: "chizu-dev-tools-html",
    transformIndexHtml: { order: "pre", handler: (html) => selectHtml(html, devTools) },
  };
}

// 読み込み画面のバーが、届いた割合を出すのに使う。WASM をビルドしていないとき（test:web など）は 0 になる
const wasmBytes =
  statSync(new URL("./wasm/chizu_wasm_bg.wasm", import.meta.url), { throwIfNoEntry: false })
    ?.size ?? 0;

export default defineConfig(({ command, mode }) => {
  const devTools = devToolsEnabled(command, mode);
  return {
    define: {
      __CHIZU_DEV_TOOLS__: JSON.stringify(devTools),
      __CHIZU_WASM_BYTES__: JSON.stringify(wasmBytes),
    },
    plugins: [
      devToolsHtmlPlugin(devTools),
      feedbackPlugin(),
      playVersionPlugin(process.env.CHIZU_PLAY_VERSION),
    ],
    server: { headers: crossOriginIsolation },
    preview: { headers: crossOriginIsolation },
    // wasm-bindgen-rayon は Worker の中からモジュールの Worker を起こすので、Worker も ES モジュールで出す
    worker: { format: "es" },
    build: { target: "es2022" },
  };
});
