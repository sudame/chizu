#!/usr/bin/env bash
# deploy のワークフローが、渡されたコミットを公開してよいかを決め、GITHUB_OUTPUT に newer=true か false を書く。
# 公開中のコミットの子孫か、同じコミットのときだけ出す。main の先頭かどうかは見ない。
# 先頭のときだけにすると、CI が終わる前に次のコミットが入り続けるあいだ、何も公開されないからである。
# 公開中のコミットは、mise run deploy:upload が一緒に置く version.txt から読む。前後は GitHub の API で比べる。
set -euo pipefail

url=${CHIZU_VERSION_URL:-https://chizu.sudame.net/version.txt}
repo=${GITHUB_REPOSITORY:-sudame/chizu}
sha=${1:?公開したいコミットを渡す}
body=$(mktemp)
trap 'rm -f "$body"' EXIT

decide() {
  echo "newer=$1" >>"${GITHUB_OUTPUT:-/dev/stdout}"
}

status=$(curl -sS --retry 3 --max-time 20 -o "$body" -w '%{http_code}' "$url")
if [[ "$status" == 404 ]]; then
  echo "公開中の版に version.txt がまだないので、出す"
  decide true
  exit 0
fi
if [[ "$status" != 200 ]]; then
  echo "公開中の版を確かめられない（${url} が ${status} を返した）" >&2
  exit 1
fi
live=$(tr -d '[:space:]' <"$body")
if ! [[ "$live" =~ ^[0-9a-f]{40}$ ]]; then
  echo "${url} の中身がコミットではない" >&2
  exit 1
fi

hint="main を取り出して mise run deploy で出し直すと、次からまた自動で出る"
if ! relation=$(gh api "repos/${repo}/compare/${live}...${sha}" --jq .status); then
  echo "公開中の ${live} と ${sha} を比べられない。${live} が GitHub にないなら、${hint}" >&2
  exit 1
fi
case "$relation" in
ahead | identical)
  echo "公開中の ${live} より古くないので、${sha} を出す"
  decide true
  ;;
behind)
  echo "::notice::公開中の ${live} のほうが新しいので、${sha} は出さない"
  decide false
  ;;
*)
  # 履歴を書き換えたか、main にないコミットを手元から出している。黙って止まり続けないように落とす
  echo "公開中の ${live} と ${sha} は、前後の関係にない（${relation}）。${hint}" >&2
  exit 1
  ;;
esac
