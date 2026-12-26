#!/usr/bin/env bash
# CI で、標準ライブラリのソースの更新日時を古くする。
#
# ツールチェーンはジョブのたびに入れ直すので、ソースの日時が、キャッシュから戻した target の成果物より新しくなる。
# cargo は日時で見比べるので、そのままだと build-std の標準ライブラリと、それに頼る依存を毎回ビルドし直す。
# 版が変わったときは cargo が rustc の版で見分けるので、日時を古くしても古い成果物は使われない。
set -euo pipefail

find "$(mise exec -- rustc --print sysroot)/lib/rustlib/src" -exec touch -h -d 2000-01-01 {} +
