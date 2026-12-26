// ブラウザのテストが、記録の再生を見比べるために chizu-cli を回す。

import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const REPO = fileURLToPath(new URL("../..", import.meta.url));

/**
 * chizu-cli を回して標準出力を返す。
 * CHIZU_CLI にビルドした実行ファイルのパスを入れておくと、それを使う。CI では別のジョブで 1 回だけビルドして渡す。
 */
export function chizuCli(args: string[], input = ""): string {
  const built = process.env.CHIZU_CLI;
  const [file, head] =
    built === undefined
      ? ["cargo", ["run", "--quiet", "--package", "chizu-cli", "--"]]
      : [built, []];
  return execFileSync(file, [...head, ...args], {
    cwd: REPO,
    encoding: "utf8",
    input,
    stdio: ["pipe", "pipe", "inherit"],
  });
}
