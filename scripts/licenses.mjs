#!/usr/bin/env node
// 配る WASM に入るクレートと Rust の標準ライブラリのライセンスの文を、サイトに置く形で書き出す。
// MIT や Apache-2.0 は、バイナリを配るときにもライセンスの文を添えることを求める。

import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const outDir = process.argv[2];
if (outDir === undefined) {
  console.error("使い方：licenses.mjs <書き出し先のディレクトリ>");
  process.exit(2);
}

const TARGET = "wasm32-unknown-unknown";
const STD_FILE = "licenses-rust-std.html";
const LICENSE_FILE = /^(licen[sc]e|copying|copyright|notice|unlicense)/i;
const run = (command, args) =>
  execFileSync(command, args, { encoding: "utf8", maxBuffer: 1 << 28 });

/** ディレクトリの直下にある、ライセンスの文のファイル。 */
function licenseTexts(dir) {
  return readdirSync(dir, { withFileTypes: true })
    .filter((entry) => entry.isFile() && LICENSE_FILE.test(entry.name))
    .map((entry) => entry.name)
    .sort()
    .map((name) => readFileSync(join(dir, name), "utf8").replaceAll("\r\n", "\n").trim());
}

const metadata = JSON.parse(
  run("cargo", ["metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET]),
);
const packages = new Map(metadata.packages.map((p) => [p.id, p]));
const nodes = new Map(metadata.resolve.nodes.map((n) => [n.id, n]));

// chizu-wasm から、ふつうの依存だけをたどる。テストとビルドのときだけの依存は配らない
const root = metadata.packages.find((p) => p.name === "chizu-wasm");
const reached = new Set();
const queue = [root.id];
while (queue.length > 0) {
  const id = queue.pop();
  if (reached.has(id)) {
    continue;
  }
  reached.add(id);
  for (const dep of nodes.get(id).deps) {
    if (dep.dep_kinds.some((k) => k.kind === null)) {
      queue.push(dep.pkg);
    }
  }
}

const entries = [...reached]
  .map((id) => packages.get(id))
  .filter((p) => p.source !== null)
  .map((p) => {
    const texts = licenseTexts(dirname(p.manifest_path));
    if (texts.length === 0) {
      // 文のファイルを入れずに配っているクレートがある。どの条件で配られているかと、元の場所を書く
      if (!p.license || !p.repository) {
        throw new Error(`${p.name} ${p.version} のライセンスが分からない`);
      }
      texts.push(`License: ${p.license}\nSource: ${p.repository}\n（配布物にライセンスの文のファイルがない）`);
    }
    return { title: `${p.name} ${p.version}`, license: p.license ?? "", texts };
  });

entries.sort((a, b) => (a.title < b.title ? -1 : 1));

// 同じ文は 1 回だけ書き、使っているものの名前を並べる
const users = new Map();
for (const { title, texts } of entries) {
  for (const text of texts) {
    users.set(text, [...(users.get(text) ?? []), title]);
  }
}

const rule = "=".repeat(80);
const parts = [
  "chizu で使っているソフトウェアのライセンス\nThird-party software licenses",
  `- The Rust Standard Library（MIT OR Apache-2.0 など。/${STD_FILE} に全文がある）`,
  entries.map((e) => `- ${e.title}（${e.license}）`).join("\n"),
  ...[...users].map(([text, titles]) => `${rule}\n${titles.join("\n")}\n${rule}\n\n${text}`),
];
mkdirSync(outDir, { recursive: true });
writeFileSync(join(outDir, "licenses.txt"), `${parts.join("\n\n")}\n`);
// 標準ライブラリも WASM に入る。まとめた文は、rustup の配るツールチェーンの中にある
copyFileSync(
  join(run("rustc", ["--print", "sysroot"]).trim(), "share/doc/rust/COPYRIGHT-library.html"),
  join(outDir, STD_FILE),
);
console.log(`${outDir} に ${entries.length} 件のクレートと標準ライブラリのライセンスを書いた`);
