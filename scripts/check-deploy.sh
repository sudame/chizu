#!/usr/bin/env bash
# ビルドした web/dist が、そのまま Cloudflare Workers に出せる形かを確かめる。
# _headers の /* の規則に COOP と COEP があるかを見てから、wrangler deploy --dry-run で設定とファイルを読ませる。
# --dry-run は Cloudflare に送らないので、認証なしで回る
set -euo pipefail

headers=web/dist/_headers

if [[ ! -f "$headers" ]]; then
  echo "${headers} がない。web/public/_headers が Vite で写されていない" >&2
  exit 1
fi

# /* の行から、次の規則（行頭が空白でない行）までを取り出す
all_paths=$(awk '
  /^[^[:space:]#]/ { in_rule = ($0 == "/*"); next }
  in_rule && /^[[:space:]]+[^[:space:]]/ { sub(/^[[:space:]]+/, ""); print }
' "$headers")

for expected in \
  "Cross-Origin-Opener-Policy: same-origin" \
  "Cross-Origin-Embedder-Policy: require-corp"; do
  if ! grep -qxF "$expected" <<<"$all_paths"; then
    echo "${headers} の /* に「${expected}」がない。SharedArrayBuffer が使えなくなる" >&2
    exit 1
  fi
done

# wrangler は設定の知らない欄（書き間違い）を警告に留めて 0 で終わるので、警告が出たら落とす。
# 版の案内などの見出しは WRANGLER_HIDE_BANNER で消してあるので、ふだんは警告が出ない。
# プロキシの環境変数があるという知らせは、設定の誤りではないので除く
output=$(WRANGLER_HIDE_BANNER=true wrangler deploy --dry-run 2>&1)
echo "$output"
if grep 'WARNING' <<<"$output" | grep -v 'Proxy environment variables detected' >/dev/null; then
  echo "wrangler deploy --dry-run が警告を出した" >&2
  exit 1
fi
