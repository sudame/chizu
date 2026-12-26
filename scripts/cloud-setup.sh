#!/usr/bin/env bash
# Claude のクラウド環境に、mise.toml の版のツールと依存を入れる。何度回してもよい。
#
# クラウド環境からは、ほかのリポジトリの GitHub Release を取れず、`mise install` だけではそろわない。
# そこで、同じ版を conda-forge、crates.io、npm、PyPI から入れ、`mise link` で mise.toml のツールとしてつなぐ。
#
# 1 つ入らなくても残りを続け、最後に入らなかったものを並べて 1 で終わる。
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

# mise 自身も GitHub からは取れないので npm から入れる
mise_version=2026.12.18
tools="$HOME/.local/share/chizu-tools"
failed=()

# mise.toml に書いてある版
version_of() {
  sed -nE "s|^\"?$1\"? = \"([^\"]+)\".*|\1|p" mise.toml | head -1
}

# 実行ファイル 1 つだけを置いたディレクトリを作り、mise.toml のツールとしてつなぐ。
# 入れた先をそのままつなぐと、sccache は mise が sh の中継スクリプトで包む。sh は CARGO_BIN_EXE_chizu-cli のような
# ハイフンの入った環境変数を落とすので、chizu-cli のテストがビルドできなくなる。
link_tool() { # mise.toml の名前、版、実行ファイル
  local dir="$tools/link/${3##*/}-$2"
  [ -x "$3" ] || return 1
  mkdir -p "$dir/bin" && ln -sfn "$3" "$dir/bin/${3##*/}" && mise link -f "$1@$2" "$dir"
}

# conda-forge にまだ版がなければ、crates.io からビルドする
from_conda_or_cargo() { # mise.toml の名前、パッケージの名前、実行ファイルの名前
  local v root
  v=$(version_of "$1")
  if (cd / && mise install "conda:$2@$v"); then
    root=$(cd / && mise where "conda:$2@$v")
  else
    root="$tools/$2-$v"
    (cd / && RUSTC_WRAPPER='' cargo install --locked --root "$root" "$2@$v") || return 1
  fi
  link_tool "$1" "$v" "$root/bin/$3"
}

# crates.io からビルドすると 5 分ほどかかる。手元のキャッシュに使うだけで、版が違ってもビルドの結果は変わらないので、
# conda-forge にまだ版がなければ、conda-forge にある最新の版で代える
sccache_from_conda() {
  local v tool
  v=$(version_of sccache)
  for tool in "conda:sccache@$v" conda:sccache@latest; do
    (cd / && mise install "$tool") && link_tool sccache "$v" "$(cd / && mise where "$tool")/bin/sccache" && return
  done
  return 1
}

from_npm() { # mise.toml の名前、パッケージの名前
  local v name root
  v=$(version_of "$1")
  name="${1#npm:}"
  root="$tools/$name-$v"
  npm install -g --silent --prefix "$root" "$2@$v" && link_tool "$1" "$v" "$root/bin/$name"
}

from_pypi() { # mise.toml の名前（パッケージと実行ファイルも同じ名前）
  local v root
  v=$(version_of "$1")
  root="$tools/$1-$v"
  python3 -m venv "$root" &&
    "$root/bin/pip" install -q --disable-pip-version-check "$1==$v" &&
    link_tool "$1" "$v" "$root/bin/$1"
}

# 実行ファイルを同梱した wheel が PyPI にあり、conda-forge より早く新しい版が出る。版の末尾には wheel の番号が付く。
# wheel がないときは GitHub から取ろうとするので、wheel だけを使う
shellcheck_from_pypi() {
  local v root
  v=$(version_of shellcheck)
  root="$tools/shellcheck-$v"
  python3 -m venv "$root" &&
    "$root/bin/pip" install -q --disable-pip-version-check --only-binary :all: "shellcheck-py==$v.*" &&
    link_tool shellcheck "$v" "$root/bin/shellcheck"
}

step() {
  echo "== $*"
  "$@" || failed+=("$*")
}

[ "$(mise --version 2>/dev/null | cut -d' ' -f1)" = "$mise_version" ] ||
  step npm install -g --silent "@jdxcode/mise@$mise_version"
step mise trust --quiet
# つないだツールの版を GitHub に問い合わせにいくと、失敗したツールが mise run の PATH から抜ける
step mise settings prefer_offline true
# 1 つ欠けただけで、それを使わないタスクまで mise run が止まらないように、CI と同じく自動では入れない
step mise settings auto_install false

step from_npm pnpm pnpm
step from_npm biome @biomejs/biome
step from_npm npm:wrangler wrangler
step from_pypi rumdl
step from_pypi arbitre
step from_conda_or_cargo aqua:nextest-rs/nextest/cargo-nextest cargo-nextest cargo-nextest
step from_conda_or_cargo ripgrep ripgrep rg
step sccache_from_conda
step shellcheck_from_pypi
step from_conda_or_cargo github:wasm-bindgen/wasm-bindgen wasm-bindgen-cli wasm-bindgen
# node、rust、chrome-headless-shell は配布元から直接取れる
step mise install

step mise run install:web
step mise run cargo -- fetch --locked

if [ ${#failed[@]} -gt 0 ]; then
  printf '入らなかったもの: %s\n' "${failed[@]}" >&2
  exit 1
fi
echo "クラウド環境の用意ができた"
