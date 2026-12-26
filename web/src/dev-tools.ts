// vite.config.ts が ../dev-tools.ts の devToolsEnabled で決めて埋め込む。index.html から部品を外すかと同じ値になる
declare const __CHIZU_DEV_TOOLS__: boolean;

/** 開発用の UI を出すか。ビルドのときに定数になるので、本番のビルドでは開発用のコードが落ちる。 */
export const DEV_TOOLS: boolean = __CHIZU_DEV_TOOLS__;
