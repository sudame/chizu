# AGENTS.md

chizu は、本物の地図のような見た目で軽く動く、2D の都市建設シミュレーターである。
要件は `docs/requirements.md` にある。設計書ができたら `docs/design.md` に置く。

## 進め方

このリポジトリでは、マネージャー役の Claude がサブエージェントに作業を任せる。

- サブエージェントは、渡された範囲の作業だけを行う。範囲の外に手を広げたくなったら、作業はせずに報告で挙げる。
- 人間への質問はマネージャーがまとめて行う。サブエージェントは人間に直接質問しない。判断に迷った点は報告に書く。
- PR をマージするのはマネージャーだけである。サブエージェントは PR を作るところまでを行い、マージ、`gh pr review`、リポジトリ設定の変更はしない。
- 要件と食い違う変更をしたくなったら、変更はせずに理由を添えて報告する。

## 作業の手順

1. 作業は、マネージャーが用意した worktree の中で行う。すでに worktree の中にいるので、新しく worktree を作らず、本体のディレクトリにも移らない。`git worktree add` と `gwq` は使わない。
2. 手元では、変えたところに絞って確かめる。`mise run test` 全体は重いビルドとテストを何本も回すので手元では回さず、CI に任せる。PR を作る直前に、絞ったテストと lint を 1 回回して通ることを確かめる。lint は軽いので、`mise run lint` 全体でもよい。
   - Rust：`RAYON_NUM_THREADS=2 mise run cargo -- nextest run -p <クレート>`、`mise run cargo -- clippy -p <クレート> --all-targets -- -D warnings`。cargo を直接打つと sccache を通らないことがあるので、`mise run cargo` から呼ぶ。`RAYON_NUM_THREADS=2` は test:rust と同じく、rayon のスレッドが待つあいだに CPU を使い切らないようにする
   - 画面：`mise run test:web`、`mise run lint:web`
   - WASM の境目や描画を変えたときだけ：`mise run test:wasm`。CI でも回るが、画面の不具合は手元で見つけたいので、変えたときは PR を作る前に 1 回回す
   - ゴールデンを変えるときは、書き直しのために `mise run golden:update` を手元で回す（後の「ゴールデンの書き直しと main との衝突」）
   - PR を作ったら CI の結果を見る。落ちたら、担当がログを読んで直す。マネージャーには、直せなかったときと判断に迷ったときだけ報告する
3. コミットメッセージは日本語で書き、末尾に `Co-Authored-By:` の行を付ける。
4. `git push -u origin <branch>` のあと `gh pr create --base main` で PR を作る。本文は日本語で短く書く。

## マージの条件

マネージャーは、次をすべて満たした PR だけをマージする。

- CI の必須チェック（`test` と `lint`）が通っている。
- コードを変える PR は、`adversarial-reviewer` のレビューを受け、本物の指摘が直っている。
- 設計の判断は、要件と「手本のゲームに近づける」（いまの PC 向けの本格的な都市建設ゲームに近づける）という基準の範囲でマネージャーが行う。要件そのものを変える PR と、この基準では決められない判断を含む PR は、人間の了承を得ている。
- 1 つの PR は 1 つの目的に絞る。その PR だけを revert しても意味が通る単位にする。行数が多いことは分ける理由にしない。別の目的の変更（ついでの整理やバランスの調整など）が混ざったら、大きさにかかわらず分ける。

## コマンド

```sh
mise run test          # テストをすべて回す
mise run lint          # 静的検査をすべて回す
mise run cargo -- ...  # mise の環境（sccache を含む）で cargo を回す
mise run test:rust     # cargo nextest run --workspace。doctest は回さない
mise run lint:md       # markdown の検査（rumdl）
mise run lint:actions  # ワークフローの検査（arbitre）
mise run lint:rust     # cargo fmt --check、cargo clippy、chizu-core と chizu-scenario の浮動小数点の検査、doctest がないことの検査
mise run lint:wasm     # wasm32 のターゲットで chizu-wasm に cargo clippy
mise run lint:web      # Biome と tsc --noEmit
mise run test:web      # Vitest
mise run test:wasm     # ビルドしたページをヘッドレスの Chrome で開き、スレッドつきの WASM が動くかを確かめる
mise run build         # build:wasm と build:web をまとめて回す
mise run build:wasm    # chizu-wasm をスレッドつきでビルドし、wasm-bindgen で web/wasm につなぎのコードを作る
mise run build:web     # Vite で web/dist にビルドする
mise run build:wasm-test  # 手元の test:wasm と lint:web が使う WASM。LTO のない wasm-dev でビルドする。CI は build の結果（wasm-release）を使う
mise run build:web-test   # test:wasm が使う。build:wasm-test の WASM で、開発用の UI を残した e2e のモードで web/dist にビルドする
mise run dev           # WASM をビルドしてから Vite の開発サーバーを立てる
mise run deploy        # build:web のあと deploy:upload で本番に出す。ふだんは deploy.yml が出す
mise run deploy:upload # ビルドずみの web/dist を wrangler deploy で出す。deploy.yml はトークンをビルドに渡さないよう、これだけを secret つきで呼ぶ
mise run test:deploy   # build:web-test の web/dist で、_headers の COOP と COEP と wrangler deploy --dry-run を確かめる
mise run play          # 遊ぶ用の開発サーバーを立てっぱなしにし、origin の main が進んだら立て直す
mise run test:play     # scripts/play.sh の小さな関数を確かめる
mise run golden:update # ゴールデンと書き出しをまとめて書き直す。CI では回さない
mise run bench         # ネイティブのベンチマーク（criterion）。CI では回さない
mise run build:bench   # ベンチマークをビルドだけする。CI はこれでベンチが壊れていないかを見る
mise run bench:wasm    # スレッドつきの WASM をヘッドレスの Chrome で測り、ネイティブと並べた JSON を出す。CI では回さない
mise run bench:draw    # 段ごとに 1 フレームの描画の時間を測る。比べる dist を 名前=パス で並べると交互に測る。CI では回さない
```

`mise run play` は `~/.cache/chizu-play` に origin を clone し、60 秒ごとに main を見て、進んでいたらビルドし直して立て直す。開いているページは自動で読み直され、右下に配信している版が出る。
ビルドに失敗した版は飛ばし、前の版を配信し続ける。ポートは既定で 5173 で、`mise run play -- --port 5180` か `CHIZU_PLAY_PORT` で変える。フィードバックはリポジトリ本体の `feedback/` に書く。
1 つの置き場所で動かせるのは 1 つだけで、2 つ動かすときは `CHIZU_PLAY_DIR` とポートを変える。

フィードバックと「歩く人を出す」道具は開発用の UI で、開発サーバー（`mise run dev` と `mise run play`）と e2e のモードのビルドにだけ出す。
`mise run build:web` の本番のビルドでは、`web/dev-tools.ts` の決まりで部品とコードを外し、代わりに開発中であることの断りを左下に、GitHub の issue を書くページへのリンクを右上に出す。
リンクの先で選ぶ issue のテンプレートは `.github/ISSUE_TEMPLATE/` にある。
`index.html` の開発用の部品は `<!-- dev-only -->` で、本番だけの部品は `<!-- prod-only -->` で囲む。本番のビルドの形は test:wasm の `e2e/prod-build.e2e.ts` で確かめる。

`test` と `lint` は、`test:*` と `lint:*` のタスクを束ねたものである。CI はそれぞれを別のジョブで呼ぶ。
`test:wasm` は、`mise run test:wasm -- save.e2e.ts` のようにファイルの名前や `-g` を付けると、一部だけを回せる。CI では、Playwright の `--shard` で 6 つのジョブに分ける。
CI の WASM は `build` のジョブが 1 回だけビルドし、`lint-web` と `test-wasm` に渡す。一緒に渡す `web/dist` は e2e のモードでビルドし直したもので、本番には出せない。

ブラウザのテストは `web/e2e/` に Playwright Test で書く。

- 1 つのテストは 1 つのことを確かめ、ほかのテストの後に回ることを前提にしない。
- 始まりの街は `game.open(コマンドの列)` で作る。画面の操作で作るのは、その操作を確かめるテストだけにする。
- 時間で待たず、画面が `data-*` に出す値を `expect` で待つ。
- ブラウザがなくても確かめられることは、Vitest か Rust のテストに書く。

test:rust は nextest で回すので、doctest は回らない。`cargo test --workspace --doc` は cdylib と bin のクレートを外してビルドするので、依存まで別の成果物になり、ビルドし直しになる。
そのため、いまは doctest を置かず、lint:rust の `scripts/check-no-doctest.sh` で doctest になるコードのブロックを断る。doctest を足すときは、test:rust に `cargo test --workspace --doc` を足し、この検査を外す。

手元の cargo は、`mise.toml` の `RUSTC_WRAPPER` で sccache を通す。この設定は mise のタスクの中でだけ確実に効くので、cargo は `mise run cargo` から呼ぶ。worktree ごとに `target/` は分かれるが、依存のクレートと build-std の std はキャッシュから取り出す。
CI では `CI` が立っているので sccache を通さない。キャッシュの当たり具合は `sccache --show-stats` で見られる。

WASM のスレッドに要る rustflags は `.cargo/config.toml` で wasm32 のターゲットに限って効かせている。`build-std` は `build:wasm` タスクのコマンドで渡す。
`crates/chizu-wasm` の `wasm-bindgen` の版と、`mise.toml` の `wasm-bindgen` の版はそろえる。

決まった記録を再生した状態ハッシュは `crates/chizu-core/tests/golden/` に置いてある。
シミュレーションや記録の形式を意図して変えたときは、`CHIZU_UPDATE_GOLDEN=1 cargo test -p chizu-core --test golden` で書き直し、同じ PR に含める。

三重バッファの配置は `crates/chizu-wasm/src/snapshot.rs` で決め、`web/src/protocol/snapshot-layout.json` に書き出して画面の側で読む。
配置や書き方を変えたときは `CHIZU_UPDATE_LAYOUT=1 cargo test -p chizu-wasm` でこの JSON と、画面の側のテストが読む `snapshot-fixture.bin` を書き直し、同じ PR に含める。

街の数字（`city_stats`）の固定の並びの個数と、需要の要因と幸福度が下がる理由の番号の表は `crates/chizu-wasm/src/sim.rs` で決め、`web/src/protocol/city-stats-layout.json` に書き出して画面の側で読む。
変えたときは `CHIZU_UPDATE_LAYOUT=1 cargo test -p chizu-wasm` でこの JSON を書き直し、同じ PR に含める。

人口のマイルストーンで使えるようになるものの一覧は `crates/chizu-core/src/world/economy.rs` の `unlocks` で決め、`web/src/protocol/unlocks.json` に書き出して画面の側で読む。
変えたときは、同じコマンドでこの JSON を書き直す。

Rust のツールチェーンは `rust-toolchain.toml` で日付つきの nightly に固定している。
mise は `mise.toml` の `idiomatic_version_file_enable_tools` でこのファイルから版を読むので、`mise.toml` の `[tools]` には `rust` を書かない。

ツールを足すときは、`mise.toml` の `[tools]` に版を固定して書く。`npx` などで実行時に取ってこない。
タスクを足したり変えたりしたら、`.github/workflows/ci.yml` のジョブもそろえる。

## 公開

main に入ったコミットは、CI（`.github/workflows/ci.yml`）がすべて通ると、公開のワークフロー（`.github/workflows/deploy.yml`）が <https://chizu.sudame.net> に出す。Renovate が自動でマージした PR でも出る。

- Cloudflare Workers の静的アセットだけで配り、Worker のスクリプトは持たない。設定はルートの `wrangler.jsonc`、応答のヘッダーは `web/public/_headers` にある。ダッシュボードでは設定を変えない。
- SharedArrayBuffer を使うので、`_headers` で全パスに COOP と COEP を付ける。値は `web/vite.config.ts` の開発サーバーとそろえる。
- ゾーン `sudame.net` のルート `chizu.sudame.net/*` で受ける。DNS のレコードは別のリポジトリで持つので、ここでは作らない（`custom_domain` は使わない）。`workers.dev` とプレビューの URL は出さない。
- 公開のワークフローは、CI を通ったコミットから `mise run build:web` で本番の形をビルドし直す。CI の `build` ジョブが作る `web/dist` は e2e のモードなので使わない。`deploy:upload` は、本番のビルドでない `web/dist` を断る。
- 配る WASM に入るライブラリのライセンスの文は、`build:wasm` が `scripts/licenses.mjs` で `web/public/` に書き出し、<https://chizu.sudame.net/licenses.txt> で読める。Git には入れない。画面の絵、音、フォントなど、ほかから持ってきたものを足すときは、使ってよい条件を確かめ、文を添える必要があればここに足す。
- 応答のキャッシュは Cloudflare の既定（毎回 ETag で確かめる）に任せる。`_headers` の規則は 404 の応答にも付くので、`/assets/*` に長いキャッシュを付けると、版が入れ替わる途中の 404 をブラウザが覚えてしまう。
- main の CI は取り消さずに 1 本ずつ走る。CI を通ったコミットは、公開中の版より古くなければ、main の先頭でなくても出す。マージが続いても公開が止まらず、古い CI を再実行しても新しい版を上書きしない。
- 公開中のコミットは、`deploy:upload` が一緒に置く <https://chizu.sudame.net/version.txt> で分かる。前後の判定は `scripts/deploy-newer.sh` にある。main にないコミットを手元から出すと、次からの公開は比べられずに落ちる。main を取り出して `mise run deploy` で出し直せば直る。
- `deploy.yml` は `workflow_run` で起きるので、PR で変えても、main に入るまで動きは変わらない。
- GitHub の secret に `CLOUDFLARE_API_TOKEN` と `CLOUDFLARE_ACCOUNT_ID` が要る。アカウント ID はファイルに書かない。

## クラウド環境

Claude のクラウド環境では、環境のセットアップスクリプトから `scripts/cloud-setup.sh` を回し、ツールと依存を入れておく。
クラウド環境からは、ほかのリポジトリの GitHub Release を取れないので、`mise install` だけではツールがそろわない。このスクリプトは同じ版を conda-forge、crates.io、npm、PyPI から入れる。

- `mise` がないとき、ツールがないと言われたとき、main を取り込んで `mise.toml` の版が変わったときは、`scripts/cloud-setup.sh` を回し直す。何度回してもよい。
- `mise.toml` にツールを足したら、このスクリプトにも入れ方を足す。
- 画面を目で確かめるときは、`mise run dev` を裏で立て、入っている Playwright の Chromium で `http://localhost:5173` を開く。

## フィードバック

`mise run dev` のページで右上の「フィードバック」を押すと、ゲームが止まり、気づいたことを書く欄が出る。
送ると、開発サーバーが `feedback/<日時>-<番号>/` に次の 4 つを書く。`feedback/` は Git に入れない。

- `note.md`：書いた文
- `screenshot.png`：そのときの地図
- `state.json`：種、tick、所持金、状態ハッシュ、カメラの位置
- `commands.rec`：それまでの操作の記録

人間が見た状態は、記録を再生すれば手元で作り直せる。
`state.json` の `seed` と `tick` を渡して再生し、出たハッシュが `stateHash` と同じことを確かめる。

```sh
cargo run -p chizu-cli -- feedback/<日時>-<番号>/commands.rec <seed> <tick>
```

## 画面なしで遊ぶ

`chizu-cli agent` を使うと、AI が Bash から 1 回ずつコマンドを打って、画面なしで街を作れる。
セッションはディレクトリで持ち、中身はフィードバックと同じ `state.json` と `commands.rec` である。
毎回、種から作った街に記録を再生して作り直す。再生が長くならないよう、セッションには途中の街を `replay-cache.bin` に置き、そこから続きを再生する。
このキャッシュは chizu-cli だけが使い、chizu-cli を作り直したときや、記録の先頭と合わないときは捨てて先頭から再生する。正しい記録は `state.json` と `commands.rec` のままである。

- 人間のフィードバックは書き換えない。続きを遊ぶときは `agent new <dir> --from <フィードバックのディレクトリ>` で種、tick、記録を写す。写すときに再生したハッシュが元と一致したかを出力に入れる。
- act と advance が書くのは、`agent new` で作った（`state.json` に `agentSession` がある）ディレクトリだけである。
- act と advance は、記録を再生したハッシュが `stateHash` と食い違えば、何も書かずに止まる。書き込みが途中で止まったときに気づくためである。止まったら `agent new <新しいディレクトリ> --from <dir>` で写し直せば、記録から作り直して続けられる。
- 同じセッションに同時に打ってもよい。`session.lock` のロックで 1 つずつ動く。

```sh
cargo run -p chizu-cli -- agent new <dir>                 # 画面の新しい街と同じ種でセッションを作る
cargo run -p chizu-cli -- agent new <dir> <seed>          # 種を決めてセッションを作る
cargo run -p chizu-cli -- agent new <dir> --from <fb>     # フィードバックを写してセッションを作る
cargo run -p chizu-cli -- agent act <dir> <commands.json> [--verbose]  # いまの tick でコマンドを適用する
cargo run -p chizu-cli -- agent advance <dir> <ticks>     # 時間を進める
cargo run -p chizu-cli -- agent observe <dir>             # 街の様子を JSON で出す
cargo run -p chizu-cli -- agent export <dir>              # 再現の手順を、Issue に貼れる markdown で出す
cargo run -p chizu-cli -- agent map <dir> <x0> <y0> <x1> <y1> [--scale N] [--layer traffic|parking|rail|noise|pollution|park|land|health|garbage|education|fire|police|walkers]  # 範囲の地図を文字のマス目で出す（traffic は道路を混み具合で、rail は線路を路線の色の番号で、noise と pollution と park と land は騒音と汚染と公園の緑の強さと地価で、health、garbage、education、fire、police は住宅への医療、ゴミ処理、教育、消防、警察の届き方で、walkers は渡るのを待つ歩く人の溜まり場を人数の段階で出す）
```

map は observe と同じく何も書かず、フィードバックのディレクトリにも打てる。1 マスを 1 文字にして、先頭に凡例、上に x、行頭に y の目盛りを付ける。
座標は act と同じである。出力の上限は 9216 文字で、超える範囲は断り、必要な `--scale` を案内する。`--scale N` は N×N マスを 1 文字にまとめる。
買った土地の範囲は observe の `land.ownedBounds` にあるので、まずそこを `--scale` を上げて眺め、置きたい所を拡大するとよい。
重なったときの優先順位と、文字の意味は `--help` に書いてある。

observe の `population.happinessCauses` は、幸福度が満点から下がっている理由ごとの点と人数である（中核の `World::happiness_causes`）。前の observe からの動きは `sinceLastObserve` に出る。

observe は、人と車の動きも出す（`citizenPlaces`、`traffic`、`migration`）。「その日に着いた移動の数」などの集計は、中核の `World::traffic()` が
移動の結果から数える。この集計は読み取り用で、状態ハッシュには入れない。止まっている車は、記録を `STOPPED_TICKS` 手前まで再生した時点の
車の位置と見比べて決める。欄の意味は `--help` に書いてある。

act の結果は、コマンドごとの `outcome` と理由だけを返す。記録に入った形のコマンドは `--verbose` を付けたときだけ添える。
`NotOwned` で断ったときは、`notOwned` に買っていないマスと、そのマスを含むチャンク（いま買える `chunks` と、辺で接していない `chunksNotAdjacent`）を付ける（中核の `DenyReason` は変えず、chizu-cli が買った土地と照らして求める）。

施設を `Occupied` で断ったときは `blockedBy` に、当たったものの種類（道路、線路、踏切、施設、駅）とマスを付ける。
施設を置いて敷地の建物が消えたときは `demolished` に、棟の数と家をなくした世帯の数を付ける。どちらも中核の `World::site_preview` で求める。

`CrossingNearJunction` と `CrossingTooClose` で断ったときは `crossingNear`（`crossing` 踏切になるはずだったマス、`near` 近い交差点か曲がり角か踏切のマス、`nearKind`）、
`LineStarvesOther` で断ったときは `starvedLine`（上限が 0 になる路線の id）を付ける。どちらも中核の読み取り用の関数（`World::crossing_denial`、`Rail::starved_by_command`）で求める。
消えた列車は `removedTrains` の数に加えて、路線ごとの内訳を `removedTrainsByLine` に付ける。上限が 0 の理由（`capReason`）には、待てる所になれない短い線路 `shortSpans` を付ける。

observe は、前の observe からの増減を `sinceLastObserve` に出す。前の値は、`agent new` で作ったセッションの `last-observe.json` に残す。
フィードバックのディレクトリには書かないので、そこでは `null` になる。observe が書くので、observe は排他のロックを取る。

`--layer rail` は、線路を通る路線の色の番号の文字（A B J K M N Q U）にし、止まっている路線の線路を `x`、乗りきれず人が残った駅を `!`、駅の出入口（裏にも道路があれば両側）から 64 マス以内の空きマスを `:` で出す。凡例の下に路線ごとの本数と乗車率が付く。observe の `rail.stations` には、徒歩圏の世帯（`households`、`carless`）と出入口（`doors`。駅舎の側、線路をはさんだ反対側の順）がある。
バス停は、どの層でも `@` で出し、`--layer rail` ではバス停から 40 マス以内の空きマスも `:` にする。バスの停留所、路線、走っているバスは observe の `bus` に出る。

map は、電気か水が届いていない建物を、区画の文字の代わりに `*`（電気）、`^`（水）、`%`（両方）で示す。燃えている建物は、それより先に `&` で示す。

`agent export <dir>` は、種、tick、`stateHash`、ビルドしたコミット（`crates/chizu-cli/build.rs` が埋め込む）、`commands.rec` の base64 を、
Issue にそのまま貼れる markdown で出す。何も書かないので、フィードバックのディレクトリにも打てる。
出力の手順を貼って実行すると、`commands.rec` と `state.json` を作って `agent new --from` に渡せる。AI が問題を見つけて起票するときに使う。

コマンドの JSON の形と座標の意味は `cargo run -p chizu-cli -- agent --help` で出る。

コマンドや、遊ぶ人が見て判断する状態（お金、需要、サービスなど）を足したり変えたりしたら、同じ PR で `chizu-cli agent` の act と observe を追従させる。
地図に出すもの（マスの種類、建物、施設、道路の種類）を足したら、`agent/map.rs` の凡例と文字も足す。
コマンドと JSON を行き来する match はワイルドカードなしで書いてあるので、`Command` の種類や欄を足すと chizu-cli がコンパイルで止まる。

## 音楽

曲は `web/public/bgm/` にあり、右上の音符のボタンで選ぶ。はじめは流さず、選ばれるまで曲を読み込まない。再生のしくみは `web/src/bgm/` にある。

- 曲は、作った人の了解を得て載せている。作った人の名前とリンクは、画面の左下と音楽の欄に出す。
- 同じ曲を 2 つの形式で置く。ふだんは 1 周ちょうどの長さの ogg を使い、ogg を展開できないブラウザでは mp3 を使う。mp3 は 1 周のあと頭に戻って 7 秒かけて消える形なので、`tracks.ts` のテンポと小節数から求めた 1 周ぶんを繰り返す。
- Mix は、`tracks.ts` の並びの順に 1 回ずつ流す。前の曲が消えていく途中の拍の頭で、次の曲を始める。

## 地形

水辺は `crates/chizu-core/src/terrain.rs` が種と座標だけから作る。作り方は 2 つあり、種のいちばん上のビットで分ける。

- 立っている種（2 の 63 乗以上）は、川が海まで流れる作り方（`terrain/natural.rs`）になる。画面の新しい街は `NEW_GAME_SEED` で始める。
- 立っていない種は、はじめの作り方のままにする。前からある街の保存データを、同じ地形で開くためである。
- どちらも変えない。変えると、前からある街の建物が水に沈みうる。作り方を変えるときは、種の別のビットで分ける。

## 保存

ブラウザの中の保存は、種、tick、コマンドの記録と、街の状態を IndexedDB（`chizu` の `saves`）に書く。
読み込むときは、街の状態から開く。前の版で保存した状態も、いまの形に読み替えてそのまま開く。
状態がない古い保存データと、状態を読み戻せない保存データだけは、種から作った街に記録を再生して作り直す。
再生は日数に比例して待たせるうえ、規則が変わっていれば別の街になるので、遊んでいる街がこちらに落ちないように保つ。記録は、フィードバックの再現とこの作り直しのために残す。

- 枠は自動保存 1 つと手動保存 3 つである。自動保存は、ゲーム内の日が変わったときと、実時間で 1 分たって何か変わっていたときに走る。
- 保存データには、保存したときに見ていた所（真ん中のマスと拡大率）、街の絵、人口も書く。開いたときに同じ所を見せ、街を選ぶ画面と保存の画面には、街の絵の札を並べる（`web/src/save/picture.ts`）。覚えていない古い保存データは、街全体が収まる所で開く。
- 自動保存があるときに新しく始めると、前の自動保存を「自動保存（前の街）」の枠に退避する。
- 街は `.chizu` のファイルにしてダウンロードし、あとで開ける。中身は枠の保存データと同じで、形式は `web/src/save/file.ts` の先頭にある。ファイルは長く手元に残るので、形を変えるときは版を上げ、前の版も読めるようにする。前の版で保存したファイルの状態も、枠の保存データと同じく読み替えて開く。
- ファイルの街を開けたら、前の自動保存を「自動保存（前の街）」の枠に退避し、開いた街を自動保存に書く。遊んでいる途中で開くときは、いまの街を自動保存に書き、ファイルの街を IndexedDB に預けてから、ページを読み直して開く。何も操作していない街と、ファイルから開いただけの街は退避せず、前からある「自動保存（前の街）」を残す。
- 自動保存の枠に書けるのは、Web Locks の `chizu-auto-save` を取れた 1 つのタブだけである。
- 保存データを作るのと再生するのは `crates/chizu-wasm/src/save.rs`、画面の側は `web/src/save/` にある。IndexedDB に書くのはメインスレッドで、再生は Worker の中で少しずつ回す。
- 記録の形式の版が違う保存データは読めないものとして断る。版の運用は `crates/chizu-core/src/record.rs` の先頭にある。
- 街の状態は `World::to_snapshot` で書き出す。欄の名前と型も一緒に書くので、`World` の形が変わっても、前の形のバイト列を名前で突き合わせて読める。形式の決まりは `crates/chizu-core/src/snapshot.rs` の先頭にある。
- `World` の中の型に欄を足すときは、`#[serde(default)]` を付け、前からある街でその値から始めて困らないことを確かめる。名前や型を変えるときのやり方も、`snapshot.rs` の先頭にある。形を変えただけなら `SNAPSHOT_VERSION` は上げない。上げるのは、前の値のままでは意味が合わず、読んだあとに直す処理を足すときだけである。
- 形を変えたら `mise run golden:update` を回す。いまの形が `crates/chizu-core/tests/snapshot-shapes/` に足され、`tests/golden/snapshot.hash` が書き直される。`tests/snapshot_compat.rs` は、main に入ったことのある形と、`tests/old-cities/` の前の版の街を、記録から作り直さずに開けることを確かめる。落ちたら前の形も読めるように直し、main にある形の記録と街は消さない。
- 読み戻すときは、検査の値と形に加えて、表のあいだの参照（住民の家と職場、移動の経路と車線、列車の路線など）が食い違っていないかを `crates/chizu-core/src/world/consistency.rs` で確かめ、食い違えば断る。表のあいだの参照を足したら、ここにも足す。所持金や時刻のような数の大きさは見ない。
- 保存データには状態ハッシュを添えてあり、記録を再生して作り直した街のハッシュと食い違えば画面に示す。街の状態から開くときは比べない。

## 取り消しとやり直し

取り消しは中核のコマンドではなく、`crates/chizu-wasm/src/undo.rs` が操作の直前の街（`World::to_snapshot`）を控えておき、街をまるごとその時点へ戻す。
建物、お金、時刻が戻り、記録からもその操作が消える。残る記録は「はじめからその操作をしなかった街」の記録なので、保存、フィードバック、再生はそのまま使える。

- 控えは、前の控えから 50 tick と 64 件までなら使い回し、足りない分は記録を再生して作る。
- 戻せるのは、効いた操作の新しいほうから 50 回、遊んだ時間で 3 分、ゲーム内で 3 日までである。控えの合計は 64MB までで、超えたら古いほうから捨てる。やり直しも同じ上限で区切り、新しい操作をすると捨てる。
- 街を差し替えると、中核の版（道路網、環境など）は前に使った値に戻りうる。画面に渡す版には `Sim::screen_version` で差し替えた回数を混ぜる。中核の版を画面に渡す所を足したら、ここにも通す。
- 記録に入らない操作（開発用の道具）をしたら、控えを捨てる。

## ゴールデンの書き直しと main との衝突

並行した PR がそれぞれゴールデンを書き直すので、後から入る PR は main と衝突しやすい。衝突は次の手順で機械的に解く。

1. `git fetch origin` のあと `git merge origin/main` で取り込む。
2. `crates/chizu-core/tests/golden/` の `*.hash` と `*.rec`、`web/src/protocol/` の `snapshot-layout.json`、`city-stats-layout.json`、`unlocks.json`、`snapshot-fixture.bin` の衝突は、どちらの側でもよいので解く。中身は次で書き直す。
3. `SNAPSHOT_VERSION`（`crates/chizu-core/src/snapshot.rs` の 1 行）が衝突したら、main の値の次にし、自分の PR の直す処理もその版に合わせる。自分の PR で版を上げていないなら、main の値のままにする。
4. `mise run golden:update` を回す。街の状態の形が変わっていれば、合わせた形が `tests/snapshot-shapes/` に足される。main に入っていない途中の形は消してよい。chizu-core のゴールデン（`snapshot.hash` を含む）を書き直してから、chizu-wasm の書き出しを書き直す。
5. 書き直したものをコミットする。そのうえで、変えたクレートに絞ったテストを回し、push する。

`golden:update` は意図した変更を取り込むための道具である。ゴールデンが意図しない形で変わったときは、書き直さずに原因を直す。ゴールデンが変わる理由は、これまでどおり PR の本文に書く。

## 依存の更新

依存は Renovate で上げる。設定は `renovate.json` にある。

- 毎朝 9 時前（Asia/Tokyo）に動く。脆弱性は OSV で見つけ、待たずに PR を作る。
- メジャー以外は 1 つの PR にまとめ、出てから 3 日たった版だけを使い、CI が通ったら自動でマージする。メジャーは依存ごとの PR になり、人が見てマージする。
- wasm-bindgen のクレートと mise の CLI は、別の 1 つの PR でそろえて上げる。
- `rust-toolchain.toml` の nightly の日付も、メジャー以外の更新に含めて自動で上げる。新しい clippy の指摘などで CI が落ちたら、直す PR を先に main に入れる。

メジャー以外は人が見ずにマージされるので、壊れたら test か lint が落ちるようにテストを保つ。

## 書き方

- コメント、ドキュメント、コミットメッセージ、PR の本文、画面の文言は日本語で書く。
- コメントには、コードを見れば分かることや、すぐ古くなる情報（日付、作業の番号など）を書かない。
- markdown のドキュメントは常体（だ・である）で書く。
- 他社のゲームやサービスの名前は、画面、ドキュメント、コード、コミットメッセージ、PR、issue のどれにも書かない。比べるときは「手本のゲーム」「地図アプリ」のように書き、「〜の軽量版」のような書き方もしない。共有の行き先の X や Bluesky と、使っているライブラリや開発ツールの名前は書いてよい。

## 守ること

### シミュレーションの中核は決定論的にする

同じ初期状態と同じ操作の列からは、どこで動かしても同じ結果にならなければならない。

- 座標や速度などの状態は固定小数点の整数で持つ。浮動小数点は描画側でだけ使う。
- 整数の桁あふれは、リリースビルドでも panic させる（`overflow-checks = true`）。
- 乱数は種を固定した生成器だけを使う。時刻やアドレスに依存する値を状態に混ぜない。
- 並列に計算するときも、結果が実行順に左右されないようにする。`HashMap` のように反復順が決まらない型は、反復した結果を状態に反映させる箇所では使わない。
- 状態を変える PR では、決定論のテスト（同じ種と操作列から同じ状態のハッシュになるか）が通ることを確かめる。

### 中核は描画と通信に依存しない

シミュレーションの中核のクレートは、WASM の API、DOM、ネットワークに依存しない。
同じクレートをネイティブにビルドしてテストやベンチマークを回せるように保つ。
