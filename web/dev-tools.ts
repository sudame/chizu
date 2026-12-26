// 開発用の UI（フィードバック、歩く人を出す道具）を出すかどうかを、ビルドの設定から決める。
// 出すのは開発サーバー（mise run dev と mise run play）と、test:wasm が使う e2e のモードのビルドだけである。
// 公開する本番のビルドには出さず、代わりに開発中であることの断りを出す。
//
// index.html では、開発用の部分を <!-- dev-only --> と <!-- /dev-only --> で、
// 本番だけの部分を <!-- prod-only --> と <!-- /prod-only --> で囲む。ビルドのときに、出さない側を外す。

/** test:wasm が開発用の UI を押して確かめるためのビルドのモード。 */
export const E2E_MODE = "e2e";

export function devToolsEnabled(command: "serve" | "build", mode: string): boolean {
  return command === "serve" || mode === E2E_MODE;
}

const DEV_ONLY = /[ \t]*<!-- dev-only -->[\s\S]*?<!-- \/dev-only -->\n?/g;
const PROD_ONLY = /[ \t]*<!-- prod-only -->[\s\S]*?<!-- \/prod-only -->\n?/g;
const MARKER = /[ \t]*<!-- \/?(dev|prod)-only -->\n?/g;

/** 出さない側の部分を外し、残す側の目印を消す。 */
export function selectHtml(html: string, devTools: boolean): string {
  return html.replace(devTools ? PROD_ONLY : DEV_ONLY, "").replace(MARKER, "");
}
