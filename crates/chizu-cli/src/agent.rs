//! 画面なしで遊ぶための `agent` サブコマンド。
//!
//! 遊んでいる街はセッションのディレクトリに、種と tick を書いた `state.json` と、
//! 操作の記録の `commands.rec` で持つ。フィードバックの `feedback/<日時>-<番号>/` と同じ形である。
//! 呼び出しのたびに、記録を再生していまの tick の街を作り直す。`agent new` で作ったセッションでは、
//! 再生の途中の街を [`cache`] に置き、次の呼び出しはそこから続きを再生する。

mod cache;
mod command_json;
mod export;
mod map;
#[cfg(test)]
mod test_world;

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use cache::Cache;
use chizu_core::building::MAX_LEVEL;
use chizu_core::building::{
    Building, CityStats, demand, demand_factors, jobs_kept_permille, residential_tax_pull,
    zone_demand,
};
use chizu_core::policy::Policy;
use chizu_core::service::{
    HeadroomTrend, MIN_TREND_TICKS, demand_trend, facility_people, headroom_people,
    interpolate_demand, supply_balance,
};
use chizu_core::world::economy::{
    Finances, Unlock, milestone_population, milestone_rewards, unlocks,
};
use chizu_core::world::goals::GoalField;
use chizu_core::world::growth::{GrowthBlock, StalledNetwork};
use chizu_core::world::happiness_causes::{CauseEffect, HappinessCause, HappinessCauses};
use chizu_core::world::highway_line;
use chizu_core::world::public::PublicSummary;
use chizu_core::{
    ApplyOutcome, BuildingId, CHUNK_SIDE, CarPlace, CarSample, Carless, CarlessReason, ChunkCoord,
    CitizenPlaces, Command, CommandLog, CommuteDistances, CommuteTimes, DailyLotMisses, DayTraffic,
    DenyReason, Dir, GameTime, HappinessParts, Heading, Layer, Line, LotMisses, MigrationOutlook,
    MigrationTotals, Node, NodeControl, NodeId, ParkingTally, PublicService, Reading, Rescues,
    RouteBlock, ServiceKind, SharedLot, SiteBlock, SitePreview, TICKS_PER_DAY, TILE_MM, TilePos,
    TileRect, TileUse, Traffic, World, Zone, ZoneKind, carless_areas, replay,
};
use serde_json::{Map, Value, json};

pub const USAGE: &str = r#"使い方:
  chizu-cli agent new <dir>                  画面で新しく始めるのと同じ街のセッションを作る（tick 0、空の記録）
  chizu-cli agent new <dir> <種>             種を決めてセッションを作る。9223372036854775808（2 の 63 乗）以上の種は、
                                             画面の新しい街と同じ作り方の地形になる。小さい種は、前の作り方の地形になる
  chizu-cli agent new <dir> --from <fb>      フィードバックのディレクトリ <fb> の種、tick、記録を写してセッションを作る
  chizu-cli agent act <dir> <commands.json> [--verbose]
                                             いまの tick でコマンドを順に適用し、記録に足す
  chizu-cli agent advance <dir> <tick 数>    時間を進める（1 tick はゲーム内の 12 秒、1 日は 7200 tick）
  chizu-cli agent observe <dir>              街の様子を JSON で出す（前の observe からの増減つき）
  chizu-cli agent map <dir> <x0> <y0> <x1> <y1> [--scale N] [--layer traffic|parking|rail|noise|pollution|park|land|health|garbage|education|fire|police|walkers]
                                             範囲の地図を、1 マス 1 文字のマス目のテキストで出す
  chizu-cli agent export <dir>               セッションの再現手順を、Issue にそのまま貼れる markdown で出す

<dir> は state.json と commands.rec を置くディレクトリである。act と advance は agent new で作ったディレクトリにだけ書く。
feedback/<日時>-<番号>/ は observe ではそのまま見られ、続きを遊ぶときは new --from で写してから遊ぶ。
act と advance は、記録を再生したハッシュが state.json の stateHash と食い違うときは何も書かずに止まる。
agent new で作ったセッションには、再生の途中の街を replay-cache.bin に置き、次の呼び出しはそこから続きを再生する。
正しい記録は state.json と commands.rec で、キャッシュは消してもよい。chizu-cli を作り直したときや、
記録の先頭と合わないとき、壊れているときは、捨てて種から再生し直す。
observe は、駅の直近の乗る人のために、3 日前の街を replay-cache-past.bin に置く（これも消してよい）。
<commands.json> に - を渡すと標準入力から読む。中身はコマンドの配列か、コマンド 1 つである。
map と export のほかのサブコマンドは、結果を 1 行の JSON で標準出力に書く。observe の time.day は画面と同じく 1 から数える。

observe の sinceLastObserve（前の observe からの増減）:
  agent new で作ったセッションでは、observe を打つたびに主な数をセッションの last-observe.json に残し、
  次の observe で fromTick（前に見た tick）と toTick のあいだに変わった数を changes に出す。
  changes は {"money": {"from": a, "to": b, "delta": b-a}, ...} の形で、変わっていない数は出さない。
  見る数は、お金、収支、人口、就業、幸福度とその点と理由、車、転入、需要、建物の数、電気と水道の余裕、施設の数、買ったチャンクの数、
  線路のマスの数、駅の数、鉄道の維持費である。
  new の直後の observe は、new が見た街との増減になる。前の observe がないとき（フィードバックのディレクトリなど）は null で、何も書かない。

observe の buildings.lanes: 行き止まりの私道の脇に一軒家を並べた住宅。低密度の住宅の、間口 2 マスで奥行き 3 マス以上の敷地はすべてこれになる。
  高密度の住宅には私道の敷地は建たない（古い保存データに残る高密度の私道の敷地は、通りに面した建物として振る舞う）。
  lots その建物の数、houses その家の数（世帯の数と同じ）。私道は map で = になる。住民と車は私道の入口から出入りする。
observe の buildings.byZone は区画の大きな種類ごとの建物の数で、Residential は低密度と高密度の和である。
observe の buildings.residentialByDensity: 住宅を密度で分けた数。high は高密度（PaintZone の Residential）、low は低密度（ResidentialLow）。
  buildings 建物の数、households 住める世帯の数の上限、housedHouseholds 住んでいる世帯の数。
observe の buildings.byLevel は区画の大きな種類ごとの、段階 1〜5 の建物の数。段階が上がるほど、同じ敷地に住む世帯か働く人が増える。
  住宅が段階 2、3、4、5 に上がるには、住む人の幸福度の平均が 52、64、68、72 以上でなければならない。一度上がった段階は下がらない。
  heldByHappiness は、住む人がいて、まだ上の段階があるのに、幸福度が足りずに上がれない住宅の数。多ければ、幸福度の低い理由（population.happinessCauses）を直す。
observe の zoneTiles: 塗る区画（Residential は高密度、ResidentialLow は低密度）ごとの、painted 塗ったマスの数と、
  empty そのうち建物の建っていないマスの数。低密度は間口 1 の深い敷地を作らないので、塗った間口の端数が 1 マスの列の奥は空きのまま残る。
observe の shortages: 主の網の余りが 0 以下で、街の成長が止まっている種類（"power"、"water"）の一覧。余りがあるときは空。lowHeadroom は余りが負だと偽になるので、止まっていることはここか main.shortage で読む。
  余りが供給量の 1 割を切る（lowHeadroom）と、新築と段階の上昇が、余りが減るほど間を空けて鈍る。余りを使い切ると止まる。余りが 24 未満なら、入る大きさの建物がなくて止まることもある。
observe の facilityLevels: 発電所と浄水場の 1 つずつの、kind、at（敷地の隅のマス。UpgradeFacility の at に書ける）、level（段）、capacity、upkeep、
  next（次の段の level、cost、capacity、upkeep、emissionPercent（騒音と汚染の、段 1 に対する割合）、
  milestone（要る人口の段階）、unlocked（もう上げられるか。所持金は見ない）。上げきっていれば null）。
observe の land.nextMilestone: 次の人口のマイルストーンの population（届く人口）と reward（届いたときに 1 度だけ所持金に入る祝い金）。
observe の land.goals: 街の目標の、分野（commute 通勤の点、environment 環境の点、public 公共サービスの点、transit 直近 24 時間に鉄道とバスに乗った回数）ごとの、
  grade（達成した段。5 まで）、value（いまの値）、next（次に目指す段の grade、population（要る人口）、value（要る値）、reward（1 度だけ受け取る祝い金）、
  slots（増える土地の枠）、heldHours（満たし続けている時間。24 で達成）。すべて達成していれば null）。
observe の unlocks: 人口のマイルストーンで使えるようになるものの一覧。milestone（段階）、population（その段階の人口）、what、unlocked。
  what の FacilityLevel は、発電所と浄水場をその level に上げられることを、Policy は、政策 policy を入れられることを、Landmark は、名所 kind を建てられることを表す。いまの段階は land.milestone にある。
observe の policies: 街の政策（SetPolicy）ごとの、policy、on（入れているか）、unlocked（入れられるか）、milestone（要る人口の段階）、
  costPerDay（入れたときの、いまの街での 1 日の費用。切っていても出す）。入れている政策の費用の合計は financesPerDay.policies にある。
observe の population.ages: 年齢の区分ごとの住民の数。children は 18 歳より下、adults は働く年齢（18〜64 歳）、elders はそれより上。
  住民は 1 日に 1 歳ずつ年を取る。同じ時期に育てた住宅地は、35 日ほどあとに一斉に高齢になって働き手が減る。住宅を建て続けると若い世帯が越してきて和らぐ。
  医療が求められているのに届かない家では、高齢の人が最大で 2 倍亡くなりやすい。
observe の financesPerDay.schooledTaxes: taxes.Residential のうち、学校で増えた分。教育（publicServices.education）が満足に届く家の人は、まったく届かない家の人の 1.5 倍を稼ぐ。
observe の financesPerDay.loan: 街の借り入れ（SetLoan）。amount 借りている額、limit 借りられる上限。1 日の利子は financesPerDay.loanInterest で、
  expenses に含まれる。
observe の financesPerDay.lateLoss: 荷の遅れで、店と工場の税収が減った額。taxes は減ったあとの額である。
observe の traffic.deliveries: 店と工場に荷が着くまでの時間（トラックが出てから着くまで。時計の分）。measured 測った建物の数、
  medianMinutes 中央値、p90Minutes 長いほうから 1 割の境目、late 売り上げの減っている建物の数、
  slowest 長いほうから 10 棟の at（道路に面したマス）、zone、minutes、lossPercent（減っている売り上げの割合）。
  60 分までは減らず、240 分で 60% 減る。渋滞をほどくか、店と工場を高速道路の近くに置くと戻る。オフィスは減らない。
observe の fires（火事。人口が 8,000 を超えると起き始める）:
  burning 燃えている建物の、at（道路に面したマス）、zone、ticksLeft（燃え終わるまでの tick）、cover（消防の届き方。消し止める割合（%）でもある）。
  saved24h と burnt24h 直近の 1 日に、消し止めた建物と焼け落ちた建物のあったマス。焼け落ちると空き地に戻り、需要があればまた建つ。
  減らすには、burnt24h の近くに消防分署か消防署を置く。届き方は map --layer fire で見える（住宅だけ）。
observe の utilities（power と water）:
  sold 街の外へ売っている量（水道はいつも 0）。街の外につながった道路網の余りを、その網の需要と同じ量まで、
  何もしなくても 1 あたり 1 日 0.5 で売る。収入は financesPerDay.soldPower に出る。
  余りは街の発電所の分だけで、BuyPower で買える量は含めない。
  bought 街の外から買っている量（BuyPower。買っていなければ 0 で、水道はいつも 0）。capacity には、買える量も入る。
  capacity と demand 道路網をまたいだ供給量と需要の合計。この合計から余りは出さない。つながっていない施設の分まで足されて、
  主の網が足りないのに余っているように見えるからである。余りは次の 2 つに分けて読む。
  main 主の網（需要がいちばん大きい網。どの網にも需要がなければ null）の capacity、demand、headroom（その差。負なら足りない）、
  headroomPermille（供給量に対する余りの千分率。供給量 0 なら null）、
  headroomPeople（余りが住民の何人分か。足りないときは足りない人数が負の値で出る。人口か需要の合計が 0 なら null。式は下）、lowHeadroom（余りが 0 以上 1 割未満。画面の前もっての知らせと同じ。足りない、つまり headroom < 0 のときは偽）、
  perFacilityCapacity（その種類の施設 1 基の供給量。電気は発電所、水道は浄水場）、
  perFacilityPeople（施設 1 基で増える人数。perFacilityCapacity × housedCitizens ÷ 街の需要の合計を整数で求め、小数は切り捨てる。headroomPeople と同じ 1 人あたりの需要で割る。人口か需要の合計が 0 なら null）、
  trend（余りの減り方。下）、
  shortage（需要があって headroom <= 0。新築と段階の上昇が止まる）、shortBy（足りない量。足りているときは 0）、
  at（網の中で需要が最も大きい建物の道路に面したマス）。
  others 主の網以外で、施設か建物のある道路網の networks（数）と capacity、demand、headroom（その差）、headroomPeople、
    each（その網ごとの capacity、demand、headroom、headroomPeople、lowHeadroom、shortage、代表のマス at。意味は main と同じ）。
  trend の見方: 需要の伸びから、余りが尽きるまでを見積もる。余り（供給量 − 需要）の差ではなく、1 日前の同じ時刻からの主の網の需要の伸びを使うので、
    施設を足した直後でも見積もれ、朝の建設の波を 1 日の伸びと取り違えない。
    1 日前の需要は、セッションの last-observe.json に observe のたびに足す控え（約 1 日分）から、1 日前の tick をはさむ 2 つの控えを直線でつないで求める。
    basis は "demandSameTimeYesterday"、見積もれないときは null で、reason に理由を書く（state は "unknown"）。
    1 日前の控えがないときは、前の observe との差には戻らず、unknown を出す。差だと朝の伸びを 1 日の伸びと取り違えるからである。
    見積もれないのは、控えがない（フィードバックのディレクトリなど、セッションではない）、街がまだ 1 日たっていない、1 日前をはさむ控えがない、
    はさむ 2 つの控えが 1800 tick（ゲーム内の 6 時間）より離れている、1 日前から主の網が替わった、headroomPeople が決まらない、のとき。
    主の網が替わったかは main.networkMark（網のいちばん小さい区間の ID から作った印）で見分け、控えの印と違えば unknown にする（網が替わると需要が飛ぶので、伸びとして使えない）。
    近すぎる observe（前の控えから 60 tick 未満）の控えは足さず、古いほうを残す。同じ tick の observe だけ置き換える。
    1 日に数回 observe しておく（たとえば 6 時間ごと、または advance 7200 のたびに 1 回）と、2 日目から見積もれる。
    state は "shrinking"（需要が伸びて、余りが減っている）、"notShrinking"（需要が伸びていない）、"short"（すでに足りない）、"unknown"（見積もれない）。
    targetTick は 1 日前の tick、demandBefore はその tick の主の網の需要（控えを直線でつないだ値）、demandNow はいまの需要、
    demandGrowthPerDay は 1 日の需要の伸び（demandNow − demandBefore）。changePerDay は 1 日あたりの headroomPeople の増減（負なら減っている）で、
    -demandGrowthPerDay を headroomPeople と同じ式で人数にしたもの（小数は負の向きに切り捨てる）。
    ticksUntilOut は state が "shrinking" のときだけ、同じ伸びが続くとして余りが 0 を割るまでの tick（headroom × 7200 ÷ demandGrowthPerDay を切り捨て）。
    hoursUntilOut はそれを 300 tick = 1 時間で割った、時計の時間（ゲーム内）。小数 1 桁。先で伸びが変われば当たらない。
  headroomPeople の式: headroom × population.housedCitizens ÷ 街の需要の合計（utilities.*.demand）を整数で求め、小数は切り捨てる。
    住民 1 人あたりの需要を、住宅だけでなく商業・工業・オフィスの職場の需要も含めた街全体の「需要の合計 ÷ 家に住んでいる人（housedCitizens）」とみなした人数である。
    空き家や、外とつながっていない建物の需要も含むので、少なめに出ることがある。
  shortNetworks 足りない道路網の数、shortAt 足りない網ごとの capacity、demand と、代表のマス at。at を map で見れば、どの網かが分かる。
  isolatedFacilities 孤立した施設の at の一覧。電気は発電所、水道は浄水場について数える。次のどちらかに当たる施設である。
    入口がない（面した道路が消えた）。
    主の網ではない網にあり、その網の余りが正で、主の網の余りが少ないか足りない（main の lowHeadroom か headroom が負）。
  この施設は主の網に届かないので、余りに数えてはならない。道路でつなぐか、置き直す。
  主の網に十分な余りがあるあいだは、ほかの網に施設があっても数えない（別の町を作る遊び方で、誤った知らせを出さないため）。
  切れた道路に区画を塗って家が建っても、主の網が足りないあいだは数える。

observe の growth（新築が電気か水道の余裕で止まっている間口）:
  区画の種類ごとに fronts 候補の間口、blocked 止まっている数、noPower と noWater そのうち電気、水道の余裕がない数。
  noFreeLot 需要が正なのに、建てる候補の間口（fronts）が 1 つもない。塗った区画が建ち尽くしたときだけ真で、塗ったことのない種類は偽。電気や水道の余裕とは関係がない。
    画面は、これが半日（ゲーム内）続くと「○○の空いた区画がない」と知らせる。区画を塗り足すと偽になる。
  stalledAt 止まっている道路網ごとの at（止まっている間口のうち座標が最小のマス）と、noPower、noWater（その網に足りないもの）。
  画面の知らせを押したときに映る場所と同じ。止まっている網がなければ空の配列。at を map で見れば、どの網かが分かる。

observe の人と車の欄（原因が交通にあるかを見分けるためのもの）:
  citizenPlaces  住民のいまの居場所ごとの人数。atHome 家、atWork 職場か学校、atErrand 店、公園、用事先、仕事の相手の所、会う人の家など、通勤でない用の行き先、
                 walking 歩いて移動中（車を降りて歩く区切りと、駅まで歩く区切り、駅から歩く区切りを含む）、driving 車で移動中、
                 riding 駅で待っているか列車に乗っている、homeless 家のない世帯の住民。
  traffic.cars   車の台数。total は moving、stopped、waitingAtCurb の和で、この 3 つは重ならない。queued だけは別の物差しで、
                 moving や stopped と重なるので足さない（moving + queued が total を超えることがある）。
                 total 全部、stopped 道路の上で、直前の 100 tick（ゲーム内の約 20 分）のあいだ同じ位置にいる車
                 （道路の種類を下げて車線を外れ、車線に戻るのを待つ車も含む）、
                 waitingAtCurb 建物の駐車場の中（外の世界から来るトラックは高速道路の端）で、車線に出る順番を待っている車、moving それ以外。
                 着く車は駐車場の出入りの位置で車線から外れ、車線の上では止まらない。
                 queued 道路の上で、いまこの tick に速さ 0 の車。地図の混み具合の `X` が「止まっている」とみなす物差しと同じで、
                 信号や交差点で止まっては進む列も入る（moving などとは重なる。合計には足さない）。
                 stopped は 100 tick 動いていない、動けなくなった車だけを数え、止まっては進む列は入らない。
                 地図の詰まりと見比べるときは queued を見る。stopped が多いまま増える街は、詰まって動かなくなっているおそれがある。waitingAtCurb が多いのは、
                 建物の前の車線が埋まって出られない車が多いということである。
                 curbWaits waitingAtCurb の車を、待っている点ごとに数えた上位 10 件。待っている台数（waiting）の多い順で、
                 同じなら点の位置（x、y の順）。at 車が待っている点のマスの座標。点は道路の中心線の上にあるので、道路をはさんで
                 向かい合う建物は同じ点になり、どちらの建物の前で待つ車か見分けられない。そこで buildings に、その点を出入口か
                 出入りの位置にする建物を全部並べる（at 建物が占めるマスの最小の座標、zone 区画の種類、level 段階）。
                 waiting いま待っている台数、long そのうち 100 tick 以上待っている台数。300 tick を越えると歩きに切り替わり、
                 トラックは便をやめる。
                 全部の点の合計は waitingAtCurb 以下で、上位 10 件の waiting の和はさらに小さくなりうる。
  traffic.trucks 工場と店への搬入と、工場からの出荷のトラック。夜に多い。driving 走っている台数（traffic.cars にも入る）、
                 unloading 工場か店の敷地で荷を扱っている台数。外の世界への道路がなければ、街の中の工場と店のあいだだけを走る。
  traffic.vans   家を何軒か回る宅配の車。昼に多い。driving 走っている台数（traffic.cars にも入る）、stopped 家の前の
                 路肩に停まっている台数。停まっている車は車線の外にいて、後ろの車を止めないので、traffic.cars には入らない。
  traffic.schoolCars 遠い家の子どもを学校へ送り迎えする車。7 時台の登校と 15 時台の下校に走る。driving 走っている台数
                 （traffic.cars にも入る）、stopped 学校の前の路肩に停まっている台数（traffic.cars には入らない）。
  traffic.walkers 車道を渡るところの歩く人。atCrosswalks 交差点の横断歩道を渡っているか渡るのを待っている人、
                 midblock 区間の途中で道路を横切っているか横切るのを待っている人。横断歩道は 3 本以上の道路が集まる
                 交差点の、高速道路でないどの腕にも自動で置かれ、人が渡っているあいだ、その腕から入る車と出る車は止まる。
                 区間の途中を横切る人の手前でも車は止まる。歩く人は、近くの横断歩道までの遠回りが 100m より
                 短ければ横切らない。信号のある交差点では、歩く人も信号に従う。
                 横断歩道は SetCrosswalk で腕ごとに外せる。外した腕は渡らずに交差点のまわりを回り、
                 どちらに回っても越えるときだけ、横断歩道があるときと同じく車を止めて渡る。
                 waiting 渡り始めるのを待っている人と、閉じた踏切の手前で待っている人の合計。渡っている途中の人は入らない。
                 crowds waiting の人を、待っている所ごとに数えた上位 10 件。人数の多い順で、同じなら位置（x、y の順）。
                 at 待っているマス。交差点の横断歩道で待つ人は、どの腕を渡るかによらず交差点のマスに数える。
                 people 待っている人数。地図では map の --layer walkers で見る。
                 最高速（288 倍）では、待つ所を 1 人ずつ決めないので、waiting はいつも 0 になる。
  traffic.busiestRoads  直近 24 時間に通った車の多い道路の区間の上位 10 件。from と to 区間の両端のマス、cars24h 通った車の数、
                 peakHour いちばん多い時間帯（0〜23）、peakCars その 1 時間の台数、peakPermille その時間帯の、混んでいるほうの
                 向きの、流せる台数に対する千分率（500 で混み、800 で詰まる目安）。
                 終わった時間帯だけを数える。引いたばかりか種類を変えたばかりの道路は、そのときからの数になる。
  traffic.trips  通勤や用の外出の移動。inProgress 移動中の住民の数（歩く人と鉄道の人も含む。
                 子どもの通学は入らない）。today と yesterday は
                 ゲーム内の日ごとの結果で、arrived 着いた数、abandoned 道路が変わるなどして途中で着けなくなった数、
                 noRoute 出発のときに経路がなく始められなかった数、avgTravelTicks と avgTravelMinutes 着いた移動の平均の移動時間
                 （1 tick は 12 秒）。着いた移動がなければ null。yesterday は始まって 1 日たつまでは null。
                 byMode 着いた移動の手段ごとの数。walk 歩いて向かった、car 車で走り始めた（駐車場で待ちきれず歩きに
                 切り替えたものも含む）、rail 鉄道に乗った（駅まで歩き、駅から歩く区切りを含む。
                 バスと乗り継いだものも入れる）、bus バスだけに乗った。
                 byPurpose 着いた移動の目的ごとの数。toWork 家から職場へ、errand 通勤でない用（買い物、食事、用事、
                 人に会う、外回り）の行き先へ、back 家か、外回りや昼食から職場へ戻る。
  parking        建物の駐車場。byZone 区画の種類ごとに、spaces 停められる台数の合計（surface 敷地を切り欠いた平面の駐車場、
                 indoor 建物の中の駐車場の内訳）、parked 停めてある台数、reserved 向かっている車のために押さえた台数、
                 occupiedPermille 停めてある台数と押さえた台数の和の、台数に対する千分率（台数 0 なら null）、
                 parkedPermille 停めてある台数だけの千分率（押さえた分を含まない）、
                 fullLots 満車の駐車場の数。
                 台数は建物の種類、大きさ、段階、密度から決まる。住宅は自宅の枠の数で、戸建て（低密度）は世帯の数
                 （1〜2 マスの家の 3 軒に 1 軒は 0）、集合住宅（高密度。段階を問わない）は世帯の数の 0.5 倍。商業と工業は職場の数、
                 オフィスは職場の数の 0.5 倍（端数は切り上げ）。平面に入らない分は建物の中に持つ。
                 住宅の駐車場は、その建物の自宅の枠を持つ世帯の車だけが使う。
                 車を持つ世帯（7 割）の車は、自宅の枠か借りた枠を得たときから、その枠に停まっている。車を持たない世帯の車は、
                 500m 以上の行き先へ初めて車で出るまでどこにもないので、枠があっても停まらない。住宅の parked が自宅の枠の数より
                 少ないのはこの車のためで、昼は通勤で出払ってさらに減る。
                 redirectedCars いま移動中の車のうち、16 マスの中のほかの建物の駐車場か、共同の駐車場の外来の枠へ停めに
                 向かっている車。行き先の建物の駐車場が満車のときのほか、そこへ車か歩きで届かないときも、近くのほかの駐車場に
                 回る。距離が同じなら建物の駐車場を先にする。家に帰って世帯が借りた枠に停める車は、行き先の
                 駐車場に停められなかったのではないので数えない（職場などが満車で借りた枠に回る車は数える）。
                 取り壊された駐車場へ向かう車も数えない。
                 次の 4 つは始まりからの積み上げで、日ごとの数は 2 つの observe の差で求める。
                 drives 車で走り始めた移動の数、parkedElsewhere そのうちほかの建物の駐車場に回った数（redirectedCars と同じ決まり）、
                 lotsFull 行き先の近くの駐車場がどこも満車で、車で向かうのをやめた数（やめた移動は、歩けるなら歩く）、
                 noCar 車は世帯に 1 台で、ほかの住民が乗っているか、出発の建物から 16 マスより離れた所に停めてあって、車で向かえなかった数（歩けるなら歩く）。
                 本人が停めた車も、16 マスの中になければ使えない。家に帰る住民は、16 マスの中に自分が停めた車があれば、近くても車で帰る。
                 車を使えずに鉄道を選んだ移動は数えない（鉄道で通う人の車は家の枠に残るので、帰りは車を使えない）。
                 drives、noCar、lotsFull は別々の数で、足すと車で行こうとした移動の数になる（noCar は drives に含まれない）。
                 ただし、道路網が分かれていて車で届かないなど、3 つのどれも増やさずに歩きへ回る場合は数えない。
                 noCarBreakdown noCar の内訳で、4 つの和が noCar に等しい。inUse 世帯の車を家族が乗っている、
                 parkedAway 家族か本人が家でない所（職場など）に停めている（停めた車が本人のいる建物にあっても、
                 同じ職場で働く家族が停めた車なら、ここに入る）、carAtHome 車は世帯の枠（自宅か借りた枠）にあるが、出発する本人が家にいない、
                 other そのほか（家のない住民の通勤で、車が停めてあった場合）。
                 noPlace 車を持つ世帯が車を置く枠を持たず、車で向かわなかった移動の数。車で向かうほど遠い移動だけを数える
                 （始まりからの積み上げ。noCar とは別に数える）。
                 households 家のある世帯を、車を置く枠で分けた数。home 自宅の枠（住んでいる建物の駐車場）を持つ世帯、
                 shared 共同の駐車場の枠を借りた世帯、none 車を持つ世帯のうち枠のない世帯（車を持てない世帯）、notOwning 初めから車を
                 持たない世帯（3 割）のうち枠のない世帯。車を持たない世帯は共同の駐車場を借りない。枠のない世帯は、どの移動も車を使わない。
                 家のない世帯は、どれにも数えない。
                 noneReasons none の理由ごとの数で、5 つの和が none に等しい。noLotInRange 家の正面のマスから 32 マスの中に共同の駐車場が 1 つもない、
                 full 範囲の中に料金を払える共同の駐車場はあるが、範囲のどこにも空きがない、
                 feeTooHigh 範囲の中の空きのある共同の駐車場（どこにも空きがなければすべて）の料金が、どれも世帯の払える上限を超える、
                 waiting 範囲の中に空きがあって料金も払えるので、次の決め直し（移住を見る間隔ごと）で借りる、
                 lotNotOnRoad 範囲の中に共同の駐車場はあるが、どれも道路に面していない（前の道路が消えた）ので貸せない。駐車場の前に道路を引く。
                 範囲の中に貸せるほかの駐車場がある世帯は full などが先に選ばれるので、道路に面していない駐車場そのものは parking.lotsNotOnRoad で探す。
                 理由は状態に持たず、読み出すときに借りる決まりと同じ探し方で求める。
                 自宅の枠は住宅の駐車場の台数だけあり、建物に住む世帯に ID の順に配る（枠を持つ世帯からは取り上げない）。
                 車を持つ世帯のうち自宅の枠のない世帯は、家の正面のマスから直線で 32 マスの中の、空きがあって料金を払える共同の駐車場のうち、
                 歩く時間に料金の半分を時間に直して足した費用（運賃と同じ重さ）のいちばん小さい所の枠を借りる。料金が同じなら近い所になる。
                 借りた枠は、車がいないあいだも空かない（月極）。家と借りた枠のあいだは歩く。借りる世帯を決め直すのは、
                 世帯が越してきたときと、自宅の枠を配り直すときと、ゲーム内の 1 日に 1 回である。
                 fee 共同の駐車場の街の料金（借りた枠 1 つあたりの 1 日の額）。SetParkingFee で決める。始めは 10。
                 駐車場ごとの料金は SetLotFee で決め、sharedLots の fee に出る。外来の車からは取らない。
                 世帯の払える上限は 10 ＋ 40 × 蓄えの割合 ÷ 100 で、蓄えに応じて 10〜50 である。料金が上限を超える世帯は
                 借りず、借りている世帯も 1 日 1 回の決め直しで枠を返す。料金を変えてもすぐには返さない。
                 料金の収入は financesPerDay.parkingFees（借りられた枠のうち、払える上限以下の世帯の分の、駐車場ごとの料金の和）で、街の所持金に入る。
                 料金が高いほど、借りている世帯の幸福度の駐車場の点が下がる（population.happinessParts）。料金 0 なら下がらない。
                 共同の駐車場を取り壊すと、借りていた世帯は枠をなくし、停まっていた車も消える。
                 carlessAreas 車を持てない世帯の多い所の上位 10 件。家の正面のマスを 8×8 マスの区切りで数え、世帯の多い順
                 （同じなら区切りの座標の x、y の順）に並べる。at 区切りの最小の座標、center 真ん中のマス、households 世帯の数、
                 reasons 理由ごとの数（noneReasons と同じ）。共同の駐車場を置く所を決める目安にする。
                 lotsNotOnRoad 前の道路がなくなって、道路に面していない共同の駐車場。count 数、lots それぞれの at（sharedLots と同じ角のマス）、
                 kind、spaces。貸せない駐車場で、近くの世帯の理由は、範囲の中にほかの駐車場があると満車や範囲外が先に選ばれ、
                 noneReasons.lotNotOnRoad に出ないことがある。この数が 0 でなければ、at の駐車場の前に道路を引く。
                 sharedLots 共同の駐車場を置いた順に並べる。at 駐車場が占めるマスの最小の座標（世帯が借りた枠はこの角で指す）、
                 kind 種類（ParkingLot か ParkingGarage）、spaces 台数、fee いまの料金、
                 ownFee SetLotFee で決めた自分の料金（街の料金に従うなら null）、rented 世帯に貸した枠の数、parked 停まっている台数で、
                 そのうち rentedParked 借りた世帯の車、visitorParked 借りていない車（外来）の台数、visitorReserved 外来の車の
                 ために押さえた台数。外来の空きは spaces − rented − visitorParked − visitorReserved である。
                 rentedParked は、借りた世帯の車のうち、いま借りた枠に停まっている台数である。車で出ているあいだは
                 停まらないので、昼は rented より少ないのがふつうである。
                 fullLots、redirectedCars、lotsFull が多いのは、駐車場が足りないということである。
                 shortages 行き先にした車が満車で車をやめた建物の上位 10 件。満車で車をやめた数（今日と前の日の和）の多い順で、
                 同じなら位置（x、y の順）。at 建物が占めるマスの最小の座標、zone 区画の種類、level 段階、spaces 台数、
                 parked 停めてある台数、reserved 押さえた台数、today と yesterday ゲーム内の今日と前の日の、
                 その建物を行き先にした移動の lotsFull（近くがどこも満車で車をやめた数）と
                 parkedElsewhere（行き先の駐車場に停められず、ほかの建物の駐車場に回った数）。
                 画面の知らせは、同じ数え方で満車で車をやめた数が SHORTAGE_LOTS_FULL（3）以上の建物を挙げる。
  traffic.rescues 詰まりをほどく救済の、始まりからの積み上げ。teleported 止まったままの車を行き先に着いたことにした数、
                 walkedInstead 車線に出られないまま待ち続けた車を、歩く移動に切り替えた数、
                 passedStuck 交差点の中で止まった車を無視して入った数。
  commute        通勤の距離の分布。職のある住民の、家から職場までの出入口の直線距離（道のりではない）で数える。
                 commuters 数えた住民、medianMeters 中央値（m）、under500m 500m 未満、from500mTo1km 500m 以上 1km 未満、
                 from1km 1km 以上の人数。職のない住民は数えない。住民は職のない間、家から近い空きのある職場を選ぶので、
                 職住を近づける区画の置き方は、この分布が短いほうへ寄ることで確かめられる。
                 time 幸福度の通勤の点に使う通勤の時間の分布。家を出てから職場に着くまでの時間を、歩きも車も、待ちや渋滞を
                 含めて測り、住民ごとに直近の数日で均した値である（新しい 1 回を 1/4 の重みで混ぜる）。いまの家と職場でまだ
                 着いたことのない住民は、直線距離からの見積もりで数える。commuters 数えた住民、measured そのうち測った住民、
                 medianMinutes 中央値、p90Minutes 長いほうから 1 割の境目（どちらも時計の分。通勤する住民がいなければ null）、
                 overHour 時計で 60 分を超え、通勤の点が下がっている住民の数。
                 通勤の点は時計で 60 分までは満点で、2 時間で 50 点、3 時間で 0 点になるまで一様に下がる。渋滞を直すと数日かけて上がる。
  migration      転入と転出。arrivedHouseholds と arrivedCitizens は始まりからの転入の積み上げ（外から越してきた世帯と住民の数）、
                 leftHouseholds と leftCitizens は始まりからの転出の積み上げ（街を出た世帯と住民の数）で、そのうち
                 leftUnhappy…は幸福度が低くて出た数、leftHomeless…は家のないまま 1 日たって出た数である。どれも drives と同じく
                 始まりからの積み上げで、日ごとの数は 2 つの時点の差で求める。sinceLastObserve の changes にも
                 arrivedHouseholds、leftHouseholds などの増減が出る。幸福度を下げたあとに何世帯が出ていったかは、leftUnhappyHouseholds の増減で追える。
                 born は街で生まれた人、died は亡くなった人、leftOrphans は大人がいなくなって街を出た子どもの積み上げである
                 （leftOrphans は leftCitizens にも入る）。formedHouseholds は大人になった子どもが家を出て作った世帯、
                 endedHouseholds は大人がみな亡くなってなくなった世帯で、どちらも転入と転出の世帯には入れない。
                 wantingHouseholds 移住の処理（60 tick ごと）1 回で外から来ようとする世帯の数、
                 vacantHomes 外の世界と道路でつながった住宅の空き戸数、homelessHouseholds と homelessCitizens 家がなく空き家を待つ世帯と住民、
                 blockedHouseholds 来ようとしても空き家が足りず入れない世帯の数。
                 newcomerHappiness 越してくる人の見込みの幸福度。職があり、電気と水道が届く人として、
                 住宅の税率、newcomerSavings、newcomerCommute、newcomerParking、newcomerEnvironment、newcomerPublic、newcomerRent から決まり、出ていく境目（52）に近いほど wantingHouseholds が減る。
                 newcomerSavings 見込みの世帯の蓄え。家のある世帯の蓄えを 100000 で抑えた平均で、働く人の職場の段階が高いほど上がる。
                 newcomerCommute 見込みの通勤の点。家と職のある住民の通勤の点（population.happinessParts.commute と同じ式）の平均で、
                 渋滞で通勤が長いほど下がる。職のない住民の満点を含めないので、happinessParts.commute より低く出る。
                 newcomerParking 見込みの駐車場の点。家のある世帯の駐車場の点（population.happinessParts.parking と同じ式）を
                 世帯ごとに平均した値で、車を持てない世帯が多いほど下がる。共同の駐車場を置くと上がる。
                 newcomerEnvironment 見込みの環境の点。家のある世帯の環境の点（population.happinessParts.environment）を世帯ごとに平均した値である。
                 newcomerRent 見込みの、家賃で下がる暮らし向きの点。家のある世帯の平均である。
                 newcomerPublic 見込みの公共サービスの点。同じく世帯ごとの平均である。
                 vacantHomes が 0 なのに wantingHouseholds があるときは、住宅が足りないか、外の世界とつながっていない。

observe の population.happinessParts（幸福度の内訳）:
  家のある住民の、幸福度の 6 つの要素の点数（0〜100）の平均。commute 通勤（commute.time の時間から決まる）、
  services 電気と水道、parking 駐車場、wealth 職、世帯の蓄え、住宅の税率、environment 家の環境、
  public 公共サービス。happiness は
  commute:services:parking:wealth:environment を 3:1:1:6:1 の重みで足した値の平均で、電気と水道が欠けると上限で抑えられる。
  環境の点が 35 を下回る家では、そこから 1 点ごとに 0.4 点（最大 14 点）を引く。工業や発電所のすぐ近くの家が当たり、車がとくに多い道路の脇の家も少し当たる。
  そこから、public が 100 に足りない分を最大 6 点引く。小さい街では public は 100 である（下の publicServices）。
  parking は世帯の全員が同じ点で、自宅の枠があるか、車を持たない世帯なら 100、車を持てない（parking.households.none）なら 30、
  共同の駐車場を借りていれば 100 から遠さと高さを引く。遠さは家の正面のマスから駐車場の正面のマスまでの直線が
  8 マスまでは 0 で、32 マスで 40 になるまで一様に増える。高さは料金が 0 なら 0 で、世帯の払える上限で 30 になるまで
  一様に増える。上げるには、車を持てない世帯の多い所（parking.carlessAreas）の近くに共同の駐車場を置くか、料金を下げる。
  environment は世帯の全員が同じ点で、下の「環境」の score である。

observe の population.happinessCauses（幸福度が満点から下がっている理由）:
  理由ごとに、happiness 街の幸福度の平均を動かしている点（負なら下げ、正なら上げている）と、citizens 当てはまる家のある住民の数。家のある住民がいなければ null。
  すべての happiness の和は、端数を除いて「幸福度の平均 − 100」になる。いまの状態から求めるので、上の happiness と少しずれることがある。
  前の observe からの動きは sinceLastObserve に出るので、幸福度が下がったら、いちばん大きく減った理由を見る。
  commute の点: longCommute 通勤が 60 分より長い。services の点: noPower 電気がない、noWater 水道がない（上限で抑えられた分を含む）。
  parking の点: carless 車を持てない、farParking 借りた共同の駐車場が遠い、parkingFee 料金が高い。
  wealth の点: jobless 働く年齢で職がない、notWorkingAge 子どもか高齢者、lowSavings 世帯の蓄えが 100000 より少ない
    （蓄えは 1 時間ごとに暮らしに見合った額へ近づく。働く人の職場の段階が高いほど増え、住宅の税率が 10% を超えると減る）、
  tax 住宅の税率が 100‰ より高い（低ければ正）、crampedHome 子どものいる世帯が集合住宅（Residential）に住んでいる（家賃の重くない ResidentialLow の空き家があれば、少しずつ移る）、
  highRent 家が店、オフィス、駅に近く、家賃が重い（ResidentialLow は Residential の 4 倍重い。蓄えのある世帯ほど軽い）。
  environment の点: littleGreen 公園の緑が足りない、noise 騒音、pollution 汚染。
  public の点: littleHealthcare 求められている医療が十分に届いていない、littleGarbage 求められているゴミ処理が十分に届いていない、littleEducation 求められている教育が十分に届いていない、
  littleFire 求められている消防が十分に届いていない、littlePolice 求められている警察が十分に届いていない。

observe の publicServices（公共サービス。health 医療、garbage ゴミ処理、education 教育、fire 消防、police 警察）:
  need 求められている割合（%。医療は人口 1500 までは 0 で、5000 で 100 になるまで一様に上がる。ゴミ処理は 6000 から 15000 まで、教育は 4000 から 10000 まで、消防は 8000 から 18000 まで、警察は 12000 から 24000 まで）、quality 届き方の質の住民ごとの平均（0〜100）、
  citizens 家のある住民の数、served 施設が受け持っている住民の数、capacity 受け持てる人数の合計、
  sites 施設ごとの kind、at、served、capacity、reach（届く範囲。道のりのマス）。
  施設は道のりの近い家から順に受け持ち、埋まると次に近い施設が受け持つ。届き方は reach の半分までは満額で、reach で 0 になるまで弱まる。
  need × (100 − quality) の分だけ幸福度が下がり、街全体に届かなければ医療は 6 点、ゴミ処理と教育は 5 点ずつ、消防と警察は 4 点ずつ下がる。上げるには、map の --layer health、garbage、education、fire、police で
  届いていない家（! と -）を見つけ、医療なら Clinic か Hospital、ゴミ処理なら Landfill か Incinerator、教育なら SmallSchool か LargeSchool、消防なら FireHouse か FireStation、警察なら PoliceBox か PoliceStation を、道のりの届く所に置く。300 tick ごとと、施設を置くか壊したときに求め直す。

observe の publicFunding: 公共サービスの施設が動く割合（%）。所持金が負でなければ 100 で、借金が住民 1 人あたり 10 になると 20 まで一様に下がる。
  届き方の質 quality にこの割合がかかる。上げるには、税を上げるか、維持費のかかる施設を減らすか、SetLoan で借りて、所持金を 0 以上に戻す。

observe の environment（環境。騒音、汚染、公園）:
  score は 60 ＋ 緑 × 0.4 − 騒音 × 0.35 − 汚染 × 0.5 を 0〜100 に収めた点で、騒音、汚染、緑はどれも 0〜100 である。
  騒音は、工業の建物と発電所と、車の多く通る道路から出て、12 マス先でなくなる。道路の分は 1 日に通る車の数で決まる。
  汚染は、工業の建物と発電所から出て、24 マス先でなくなる。どちらも、近くにいくつもあると重なって強くなる。
  緑は公園から出て、小さな公園は 16 マス、大きな公園は 32 マス、植物園は 80 マス先でなくなる。300 tick ごとと、施設を置くか、施設か建物を壊すか、土地を買ったときに求め直す。
  average は家のある世帯ごとの平均、worstHomes は score の低い住宅の上位 10 件（at 建物が占めるマスの最小の座標、households 世帯の数）。
  上げるには、工業や発電所を住宅から離す、車の多い道路から住宅を離すか車を減らす、住宅の近くに公園を置く。
  どこがうるさいかは map の --layer noise、--layer pollution、公園の届く範囲は --layer park で見る。

observe の environment.parkVisitors（いま公園にいる住民。昼に多く、夜は 0 になる）: now 街全体の人数、busiest いちばん混んだ公園の人数、
parksInUse 1 人でもいる公園の数。住民は近くの公園へ歩いて行く。小さい公園は 32 マス、大きい公園は 64 マス、植物園は 96 マス以内に住む人が来る。

observe の environment.land（地価。0〜100）: 住宅、商業、オフィスの建物のある所の average、min、max。
  25 ＋ にぎわい × 0.5 ＋ 緑 × 0.3 − 騒音 × 0.15 − 汚染 × 0.5 である。にぎわいは、店、オフィス、路線の通る駅、バス停の近くほど高く、32 マス先でなくなる。
  地価の高い所の住宅、店、オフィスほどよく稼ぎ、税収が増える（稼ぎは 70 ＋ 地価 %）。工業の稼ぎは地価によらないので、安い所に置いてよい。
  代わりに、店、オフィス、駅の近くは家賃が重く、幸福度を下げる（happinessCauses の highRent。公園と汚染では変わらない）。ResidentialLow は離れた所に、Residential は近くに向く。
  上げるには、オフィスを工業から離して店や駅のそばに塗る、住宅やオフィスの中に公園を置く。どこが高いかは map の --layer land で見る。

observe の demandFactors（demand の内訳）:
  区画の種類ごとに、demand を足し引きしている要因を [{factor, value}] で並べる。value を足し合わせると demand になる。値が 0 の要因も省かない。
  Residential  base いつもある需要、vacantJobs 空いている職場（多いほど正）、happiness 幸福度、tax 税率（基準より高いと負、低いと正）、
               vacantHomes 空き家（多いほど負）、jobless 職のない住民（多いほど負。人数の 1/4 を引く。税率を上げて減った職場の分は、人数でなく割合の 2 乗で引く）。
  Commercial   shoppers 住民の買い物に要る職場、tax 税率で必要な職場が変わる分（基準より高いと負、低いと正）、existing いまの商業の職場の数（負）。
  Industrial   base いつもある需要、workers 商業で働かない働き手のうち工業に回る分に要る職場、tax 税率で変わる分（高いと負、低いと正）、existing いまの工業の職場の数（負）。
  Office       workers 同じくオフィスに回る分に要る職場（学校が足りている街の値）、schooling 学校が足りないためにオフィスに勤められない分（負）、tax 税率で変わる分（高いと負、低いと正）、existing いまのオフィスの職場の数（負）。
  demand には、住宅を低密度と高密度に分けた ResidentialLow と ResidentialHigh も出る。Residential に、子どものいる世帯（population.families）の割合と、
               低密度の家（population.lowDensityHomes）の割合の差 × 80 を、低密度には足し、高密度からは引いたものである（引くのは Residential の半分まで）。
               住宅を塗るときは大きいほうを選ぶ。正の側の区画にだけ建物が建ち、段階が上がる。
  職場の区画の demand は「要る職場 − いまの職場」なので、existing が要る職場（shoppers か workers）を上回ると負になる。失業者の数では決まらない。
  負のときの案内（種類ごと）:
  Residential  vacantHomes が大きく負なら、空き家が埋まるのを待つ（住宅を塗り足さない）。jobless が負なら職場を増やす。
               tax が負なら住宅の税を下げる。happiness が負なら幸福度を上げる。
  Commercial   shoppers は住民全体の 1/4 で、働く年齢の人の数ではない。existing が上回るなら、住民を増やす（住宅を建てる）か、商業の職場が減るのを待つ。
               tax が負なら商業の税を下げると、要る職場が増える。
  Industrial   workers は、働く年齢の住民から商業の分を引いた残りのうち工業へ回る分。工業とオフィスの割合が 6 対 4 から偏っていると、少しずつ（最大 100。税率が違えば、その差の分だけ多く）寄せる。existing が上回るなら、住民を増やす。商業を塗ると工業に回る分はさらに減る。
  Office       workers は同じ残りのうちオフィスへ回る分（釣り合えば 4 割）。学校が足りないと、足りない分だけ工業に回り、まったく届かなければ 1 割になる。学校の足り方は jobs.schooled（0〜100）で、
               人口 4000 から求められ始め、10000 で満額になる。上げるには SmallSchool か LargeSchool を家の近くに置く（publicServices.education）。工業かオフィスをまだ塗っていなくても、塗ったときに出る需要がそのまま出る。existing が上回るなら、住民を増やす。
               働き手といまの職場が釣り合うと、demand は 0 の近くで揺れる。偏りを寄せているあいだは、多いほうが小さな負（-100 ほどまで）になる。これは行き詰まりではなく釣り合いの印で、
               空き間口があれば、正になったときに建つ。
               工業とオフィスの税が負なら、その区画の税を下げる。

observe の税の影響:
  基準の 10% より上げると収入が増え、需要、転入、幸福度が下がる。基準より下げると収入が減り、需要と幸福度が上がる。
  15% ほどまでは収入の増えるほうが大きく、20% からは人と職が大きく減って、10% のときより収入が減る。
  jobs.keptPermille  区画の種類ごとの、職場のうち雇える割合（‰）。10% までは 1000 で、上げるほど急に減る（13% で約 956、15% で約 886、20% で約 662、24% で半分）。住宅は職場を持たないので出さない。
                     jobs.slots が雇える職場の数で、workplaces（建物の上限）より少なければ、税で人を雇えなくなっている。
                     雇えない分だけ職のない住民が増え、税収と幸福度が下がる。商業・工業・オフィスの demand は、
                     この割合とは別に、要る職場が基準との差 1‰ ごとに 1‰ 動く（高いと減り、低いと増える）。
                     observe の収支の見込みは、税率を変えた直後から、雇えなくなる人の分を引いて出す。
  taxEffect.residentialDemandShift  住宅の demand に足される税率の分。基準より 2‰ 高いごとに 1 減り、2‰ 低いごとに 1 増える。
  幸福度が低い世帯は街を出ていき、越してくる世帯も減る（migration.wantingHouseholds が減る）。

observe の signals:
  信号のある交差点ごとに、at マス、node ノードの ID、arms 腕ごとの toward（交差点から出ていく 1 歩の向き）と
  light（Green、Yellow、Red。直前の tick に効いた灯火）。

observe の rail（線路と駅）:
  tiles 駅の外の線路のマスの数、tracks 駅の外の線路の区間（ノードからノードまで）の数、
  deadEnds 線路が 1 本だけつながるノード（線路の端。外へつないでいない駅の線路の端も入る）のマス、branches 分岐（3 本がつながる）のノードのマス、
  stations 駅ごとの id、at（置いたときの at）、area 敷地の角、ends 駅の線路の両端のマス（ここから外へ線路を引く）、
  facesRoad 面した道路があるか、doors 出入口のマス（駅舎の側、線路をはさんだ反対側の順。反対側は、敷地の裏の縁に沿う道路があれば
    自動で付く。乗り降りする人は近いほうを使う）、door その 1 つ目。financesPerDay.railUpkeep は線路と駅と列車の 1 日の維持費である。
  lines 路線ごとの id、stations 止まる駅の id の順、looped 環状か、
  trains 遊ぶ人が決めた本数（SetLineTrains の値。cap が下がって列車が消えても変わらない）、cap 行き詰まりを防ぐ本数の上限
    （共有の区画を通る路線は、区画の枠のうち自分の分で運べる本数までにする。それより多く走らせても、区画の手前で待つだけである。
    区画の枠は本数 1 以上の路線で分け、路線の分は turnCap までにして、余りをほかの路線に回す。
    本数 0 の路線の cap は、本数を 1 以上にしたら配られる分から決めた値である）、
  turnCap 終点の駅で折り返せる本数。終点の駅では、列車は着いたホームで折り返して同じホームから出るので、
    1 周の見込みの時間のうちに通せる本数には限りがある。駅の線路をほかの路線が通らない終点は、ホーム 2 つに列車が
    入れるので 2 倍通せる。同じホームに着いて折り返す路線どうしと、そのホームを通り抜ける路線（止まるか通る路線）は、
    これを本数 1 以上の路線で分ける。turnCap は路線ごとの値で、分け合う路線の合計ではない（その路線が走らせられる本数。
    分け合う路線の列車が同じホームに使う時間の和が、ホームの時間に収まるように、本数 1 以上の路線へ ID の順に 1 本ずつ配る）。
    これより多く走らせても、終点の手前に並んで 1 周が延びるだけなので、走らせる本数はこれまでに抑える。
    環状の路線は 16。乗り換えの駅を終点にせず、通して走る路線にすると増える。
  turnZone turnCap が cap より小さく、区画の分け直しで路線の分が下がっているとき、その分け前（そうでなければ null）。
    room 区画の枠、share 区画の枠のうちこの路線の分（turnCap はこの分で運べる本数までに抑えられる）、
    sharedWith 同じ枠を分ける、本数 1 以上のほかの路線の id。turnLimit も出るときは、どちらも turnCap を抑えている。
  turnLimit turnCap が cap より小さいとき、turnCap を決めている終点（そうでなければ null）。station 終点の駅の id
    （ほかの路線が折り返すホームを通り抜けて抑えられている路線では、そのホームの駅）、
    platforms 列車が折り返せるホームの数（駅の線路をほかの路線も通る終点は 1、通らない終点は 2）、
    sharedWith 同じホームを使う（着いて折り返すか、通り抜ける）、本数 1 以上のほかの路線の id（このホームの時間を分け合っている）。
  capReason cap が 0 のとき、または cap が 16 に届かず何かに抑えられているときの理由（それ以外は null）。
    limit cap を決めているもの（null なら 16）。kind が waitPlaces なら待てる所の数、zone なら共有の区画の枠のうちこの路線の分で、
    zone には room 区画の枠、share この路線の分（本数 0 の路線は、本数を 1 以上にしたら配られる分）、
    sharedWith 同じ枠を分ける、本数 1 以上のほかの路線の id が付く。
    waitPlaces 待てる所の数（2 つ未満だと cap は 0）、
    sharedWith 進路の線路を同じ向きに使うほかの路線の id（共有の区画の枠を、これらの路線と分けている）。
    shortSpans 進路にある、待てる所になれない短い線路（from と to が線路の両端のノードのマス、lengthMm が長さ）。
    列車の押さえる長さ minWaitLengthMm（72m）より短い線路は待てる所にならない。線路を分岐で割ると、割れた短い線路がここに出る
    （先頭の 16 本まで。shortSpanCount が全部の数）。
  running いま走っている列車の本数。走らせるのは trains と cap と turnCap のいちばん小さいものまでである。
  toStart 走らせる本数（trains と cap と turnCap のいちばん小さいもの）に running が足りない分。本数を増やしたときや、路線を消すなどで
    cap が戻ったときに出る。足りない分は、最初の駅のホームが空きしだい、1 tick に 1 本ずつ現れる（ふつうは数十〜百数十 tick で戻る）。
  roundTripTicks 1 周の見込みの時間（tick）、headwayTicks 運転間隔の見込み（tick、列車がなければ null）、
  stopped 線路が変わって進路を選べず止まっているか（止まった路線の列車は消え、新しい列車も現れない）。
  trains 列車ごとの id、line 路線の id、at 先頭のマス、heading 進む向き（E、SE、S、SW、W、NW、N、NE）、
  state（Running 走っているか先の閉塞を待っている、Dwell 駅に止まっている、Turnback 終点で折り返している、
  Ready 駅を出るのを待っている）、speed 速さ（mm/tick、25000 が時速 90km）、nextStation 次に止まる駅の id。
  trainCount 列車の数、deadlock 列車が互いを待って止まる輪を見つけ、輪の中の列車を 1 本消した回数（ふつうは 0）。
  乗る人：住民は、歩きと車をこれまでの距離の決まりで選んだうえで、鉄道の費用が小さければ鉄道に乗る。費用は移動の秒で、
    鉄道は、駅まで歩く時間（建物の出入口から駅の出入口まで、歩道を秒速 1.389m で歩く経路の時間）、待ち（運転間隔の
    半分。いま並んでいる人を運びきるまでに見送る列車の数だけ、運転間隔を足す。直前に乗りきれずに人が残った駅と
    向きでは、少なくとも 1 つ足す）、乗る時間（混んだ区間は長く感じる。乗車率 35% までは座れるのでそのまま、
    100% で 2 倍）、駅から歩く時間（同じく歩道の
    経路）に、運賃を秒に直した額を足したもの。運賃 1 は、蓄えのない世帯で 24 秒、蓄えが 100,000 に届いた世帯で 6 秒で、
    あいだは蓄えに比例する。歩きは直線 × 1.3 ÷ 秒速 1.389m。車は直線 × 出発の時間帯（1 時間ごと）の見込みで、
    見込みは車で出た通勤の移動が車に乗って走った時間を時間帯ごとに測り、日が変わるたびに前の見込みと半分ずつ
    混ぜる（測る前は秒速 2.8m。混む朝は長くなり、測る移動のない時間帯は測る前の値へ戻る）。見込みは、出発と行き先の
    地区（96 マス四方）の組ごとにも持つので、混んだ道を通る組では車が選ばれにくく、空いた道で着く組では選ばれやすい。
    これに停める手間 60 秒と、
    行き先の駐車場が満車か駐車場がないときに近くの駐車場から歩く分（約 60 秒）を足す。共同の駐車場の枠を借りた
    世帯が家から出るか家に帰るときは、家と駐車場のあいだを歩く時間と、1 日の料金の半分を運賃と同じ重さで秒に
    直した分も足す。駅は出発と行き先の
    建物の正面のマスから 64 マス以内の、出入口のある駅を、歩く時間の短い順に 3 つずつ試す（バス停は 40 マス以内を、駅と別に
    3 つずつ試す）。それより遠い駅とバス停も、止まる路線のどれかにとっていちばん近ければ試す。歩道で着けない駅と、
    歩く経路が 768m より長い駅は試さない。駅の出入口から歩道の網へ出る道が遠回りだと、徒歩圏の中でも鉄道は選ばれない。
    走っている列車が 1 本以上あり、止まっていない路線だけを使う。乗り換えは 1 回までで、乗り換える駅での待ち
    （乗り換え先の路線の運転間隔の半分）と、乗り換えの手間 60 秒を足す。直接行ける路線より安いときだけ乗り換える。
    乗り換える人は、最初の路線を降りた駅か、そこから 25 マス以内の駅かバス停まで歩いて、乗り換え先の路線の列に
    並ぶ。歩く時間も費用に足す。乗り換え先の路線がなくなると、その駅から歩く。
    150m 未満の移動（車を
    持つかによらない）と、家の枠でない駐車場に停めた車で出る移動（停めた車を取りに帰る移動を含む）は鉄道と比べない。列車の定員は 400 人で、駅に着いたときと駅を出るときに、
    待っている人を着いた順に乗せる。駅に止まる時間は、着いたときの乗り降りの人数 ÷ 20（切り上げ）tick と 20 tick の
    長いほうで、乗り降りが 400 人を超えると延びる。
    待ち行列の先頭で 600 tick より長く待った人は、歩いて行き先へ向かう。
  stations の waiting 待っている人（乗り換えを待つ人も含む）、missed そのうち直前の列車が満員で乗り損ねた人、boarded と alighted 始まりからの乗った数と降りた数
    （乗り換えも 1 回ずつ数える）、last24h 直近 24 時間に乗った数と降りた数と、1 本でも乗り損ねた人の数、transfers 始まりからこの駅で乗り換えた数、transferWaiting この駅で乗り換えを待つ人、
    households と carless 駅の徒歩圏（出入口のどれかのマスから 64 マス以内に、家の正面のマスがある）の世帯の数と、そのうち
    車を持てない世帯の数（出入口がない駅は null）、sharedHouseholds そのうち、ほかの駅の徒歩圏にも入る世帯の数、
    workers 同じ徒歩圏に職場のある住民の数（職場の建物の正面のマスで数える。働き口の空きは含まない）。households が 0 の職場側の
    駅が、降りる側として役に立つかを見る（出入口がない駅は null）、overlapPermille その千分率（世帯がいなければ null。大きいと、遠いほうの駅は使われにくい）、
    recentBoarded 直近 recentDays（3）日に乗った人の数（0 が続く駅は使われていない。街がまだ 3 日たっていないか、
    その駅が 3 日前になかったときは null。observe のたびに 3 日前まで記録を再生して求める）、door 出入口のマス（道路に面していない駅は null）、
    walkedIn 始まりからこの駅まで歩いて着き、列に並んだ人（乗り換えは数えない）、avgWalkTicks その人たちが出発から
    駅に着くまでに歩いた平均の tick、walkGapTicks 歩いた平均から、手段を選んだときの駅まで歩く見積もりの平均を引いた
    tick（正なら見積もりより長く歩いた。横断歩道や信号で待った分が入る。どちらも歩いて着いた人がいなければ null）、
    flows24h 直近 24 時間に駅を使って着いた人の流れ。boarded この駅で乗った人の people 人数、changed そのうちここか、歩いて行ける別の駅で乗り換えた人、places 出てきた建物の区画ごとの人数、
    stations 最後に降りた駅ごとの人数（多い順に 10 まで。index と generation は stations の id と同じで、駅に停まるバスで直接行った人ではバス停）、
    alighted この駅で降りた人の同じ欄（places は行き先の区画、stations は最初に乗った駅）。
    最後の駅に着いた人だけを数えるので、いま乗っている人は入らない。
  lines の measuredRoundTripTicks 測った時間を混ぜた 1 周の時間（tick）、boarded 始まりからの乗った数、waiting 待っている人、
    transfersIn 始まりから乗り換えてこの路線の列に並んだ数、
    fare この路線の運賃、ownFare SetLineFare で決めた自分の運賃（街の運賃に従うなら null）、boarded24h 直近 24 時間に乗った数、
    fares24h 直近 24 時間の運賃の収入（乗り換えで高いほうとの差を払った分は、乗り換え先に入る）、
    upkeepPerDay 1 日の維持費（走っている列車と、使う路線で等しく分けた駅と線路の分）、netPerDay fares24h − upkeepPerDay、
    leftBehindStops 直前に出た列車に乗りきれず人が残った（駅、向き）の数、loadPermille いちばん混んだ列車の乗車率（‰）、
    crowds 区間（from の駅から、次に止まる to の駅まで）ごとの、ふだんの混み具合。permille いまの時間帯の乗車率（‰。
    乗りきれずに残る人も数えるので 1,000 を超える）、peakHour と peakPermille 1 日でいちばん混む時間帯（時）とその乗車率。
    前の日までに測った値で、住民が手段を選ぶときの見込みと同じ。まだ見込みのない時間帯（開けた日など）は、
    その日に測った値を出す。走る列車がなければ空にする。
    本数を増やすとすぐ下がる。
  trains の riders 乗っている人。
  fare 街の運賃（1 回の乗車の額。SetFare で決める。始めは 5）。SetLineFare で自分の運賃を決めた路線には効かず、その路線の
    運賃は lines の fare に出る。乗り換えるときは、2 本の路線の高いほうの運賃を 1 回だけ払う。運賃は乗ったときに所持金に入り、
    世帯の蓄えからは引かない。financesPerDay.fares は直近 24 時間の運賃の収入。
  riders 乗る人の数。waiting 駅で待っている人、aboard 列車に乗っている人、boarded と alighted 始まりからの乗った数と
    降りた数、gaveUp 待ちきれず歩いた人、evicted 路線、駅、列車がなくなって途中で歩きに戻った人、fares 始まりからの
    運賃の収入、avgWaitTicks 乗った人が駅で待った平均の tick（乗った人がいなければ null）、transfers 始まりからの
    乗り換えた数、transferWaiting 乗り換える駅で待っている人。
  crossings 踏切。count 数、list 踏切ごとの at マス、closed いま閉じているか、closedTicks 閉じてからの tick
  （開いていれば null）。踏切は、走っている列車が押さえた範囲の中で踏切を抜けきれ、16 tick 以内に着く見込みのときと、
  列車の体がかかっているあいだだけ閉じる。駅に止まっている列車では閉じない。車は閉じた踏切の手前で止まり、開いていても
  踏切の先に抜けきる空きがなければ入らない。歩く人も閉じた踏切の手前で待つ。中に車か人がいる踏切の手前では、
  止まりきれる列車が止まる。closedTicks（集計）閉じていた延べ tick（踏切ごと）、closures 閉じた回数、
  longestClosed 1 回に続けて閉じていたいちばん長い tick、carWaitTicks 閉じた踏切の手前で止まった車の延べ tick、
  overrun 列車の体と車か人が同じ踏切にいた tick の数（ふつうは 0）。

observe の bus（路線バス）:
  stops バス停ごとの id、at バスの停まるマス、waiting 待っている人、boarded と alighted 始まりからの乗った数と降りた数、
    missed 待っている人のうち直前のバスに乗り損ねた人、missed24h 直近 24 時間に乗り損ねた人、flows24h 駅の同じ欄。
    駅に停まる路線の駅は rail.stations に出て、ここには出ない。
  lines 路線ごとの id、stops 停まるバス停か駅の id の順、looped 環状か、buses 遊ぶ人が決めた台数（SetLineTrains の値）、
    running いま走っている台数、roundTripTicks 測った時間を混ぜた 1 周の時間（tick。道が混むと延びる）、
    headwayTicks 運転間隔の見込み（tick。台数が 0 なら null）、fare、ownFare、boarded24h、fares24h、upkeepPerDay、netPerDay
    （rail.lines と同じ。upkeepPerDay は走っているバスと、使う路線で等しく分けたバス停の分）、boarded 始まりからの乗った数、transfersIn 乗り換えて列に並んだ数、
    waiting 待っている人、leftBehindStops 直前に出たバスに乗りきれず人が残った（停留所、向き）の数、
    loadPermille いちばん混んだバスの乗車率（‰。定員は 80 人）、crowds 区間ごとのふだんの混み具合（rail.lines と同じ形）。
  buses バスごとの id、line 路線の id、at いまのマス、state（Driving 走っている、Stopped 停留所に停まっている）、
    nextStop 向かっているか停まっている停留所の id、riders 乗っている人。
  バスは道路を車と一緒に走り、渋滞に巻き込まれる。住民はバス停まで直線で 40 マスまで歩き、鉄道と同じ物差し（歩く時間、待ち、
  乗る時間、混み具合、運賃）で、歩きと車と比べて選ぶ。運賃は鉄道と同じ決まりで、乗り継ぐと高いほうを 1 回だけ払う。
  バスの運賃と乗る人の数は financesPerDay.fares と rail.riders に、維持費（バス停 1 日 5、バス 1 台 1 日 300）は
  financesPerDay.railUpkeep に、鉄道の分と合わせて出る。

observe の removedCrosswalks:
  横断歩道を外した腕のある交差点ごとに、at マス、node ノードの ID、arms 外した腕の向き（SetCrosswalk の arm と同じ名前）。

observe の turnLanes:
  右折レーンのある交差点ごとに、at マス、node ノードの ID、arms 右折レーンのある腕の向き（SetTurnLane の arm と同じ名前）。

observe の oneWayRoads:
  一方通行の道路の区間ごとに、from 車が入る端のマス、to 車が出る端のマス。

地図（map）:
  observe と同じく何も書かず、フィードバックのディレクトリにも打てる。角 (x0,y0)〜(x1,y1) は両端を含み、順番は問わない。
  1 文字が 1 マスで、先頭に凡例、上に x、行頭に y の目盛りが付く。座標は act のコマンドと同じである。
  --scale N を付けると、N×N マスを 1 文字にまとめる（既定は 1）。まとめた文字は、
  公共施設、駅（E）、踏切（F）、信号のある交差点（S s）、信号のない交差点（Z Y）、道路、線路（T）、駐車場（p）、建物、区画、水辺、買っていない土地、空きマスの順で、
  最初に当てはまるものにする。ただし --layer traffic では、道路の混み具合を交差点の文字より先に出す。
  --layer walkers では、歩く人の溜まり場の文字を、ほかのどれよりも先に出す。
  建物は、電気か水が届いていないものが 1 つでもあれば * ^ % にする（まとめた文字では、セルの中の建物のうち 1 つでも届いていなければ印が付く）。
  どの網の電気や水が足りないかは observe の utilities の shortAt を見て、その at を map で眺める。
  同じ種類が混ざるときは数の多いほう（道路は大きいほう）にする。水辺と買った土地は、セルの中の見本のマスの多数決である。
  出力は 9216 文字（96×96 など）までで、超える範囲は、必要な --scale を添えて断る。
  いまの買った土地の範囲は observe の land.ownedBounds にある。
  --layer traffic を付けると、道路の文字を種類の代わりに混み具合の段階にする（画面の「交通」のレイヤーと同じ計算）。
  --layer parking を付けると、車を持てない世帯のいる住宅を ! にし、共同の駐車場の文字を埋まり具合の段階
  （- 半分に満たない、+ 半分以上、# 8 割以上、X 満車。画面の「駐車場」のレイヤーと同じ計算）にする。
  --layer rail を付けると、線路のマスを、通る路線の色の番号の文字（A B J K M N Q U が色の番号 0〜7、青 緑 橙 紫 桃 水 茶 黄緑の順）にする。
  止まっている路線の線路は x、どの路線も通らない線路は T のままである。同じ線路を通る路線は、止まっていない路線の若い番号を出す。
  乗りきれず人が残った駅か、待っている人が 100 人以上の駅は、E の代わりに ! を出し、駅の出入口から駅まで歩く範囲（64 マス）の中の、
  ほかに何も載らない空きマスは : にする（画面の「公共交通」の主題図と同じ物差し）。凡例の下に、路線ごとの本数、走っている本数、
  いちばん混んだ列車の乗車率、待っている人、止まっているか走れないかを 1 行ずつ付ける。
  --layer noise、pollution、park、land を付けると、騒音、汚染、公園の緑の強さ、地価を、- + # X の 4 段階で、建物や空きマスの文字の代わりに出す。
  --layer health、garbage、education、fire、police を付けると、住民のいる家を医療、ゴミ処理、教育、消防、警察の届き方の質（0〜100）で出す（! は 0、- は 40 未満、+ は 80 未満、# は 80 以上）。
  --layer walkers を付けると、渡るのを待っている歩く人の溜まり場を、待っている人数の段階（- + # X。人数は凡例に出る）にする
  （画面の「歩く人」のレイヤーと同じ数え方。画面は人数の多い所ほど大きい丸で塗るが、map は待っているマスだけを文字にする）。
  --layer traffic の文字は、「-」空いている、「+」やや混んでいる、「#」混んでいる、「X」詰まっている（車が多く、半分以上が止まっている）。
  区間の上の車の台数を、その区間に並べる台数（車線ごとに長さを 7m で割った台数の合計。最低 1 台）で割った占有率で決め、向きの違う 2 方向のうち混んでいるほうを取る。
  車が 1 台以下の区間は空いている（1 台しか並べない短い区間で、その 1 台が止まっているときを除く）。高速道路は H のままである。

座標:
  マスの座標 [x, y] は整数で、x は右へ、y は下へ増える。
  土地はチャンク（64×64 マス）ごとに買う。チャンク [cx, cy] はマス x が cx*64〜cx*64+63、y も同様の範囲である。
  始めはチャンク [-1,-1]〜[1,1] の 9 つ（マス -64〜127）を買ってある。外とつなぐ高速道路の内側の端は
  observe の highway.end にあり、そこへ道路をつながないと人が来ない。
  長方形 area は 2 つの角 [[x0, y0], [x1, y1]] で書き、両端のマスを含む。角の順番は問わない。

コマンド（type で種類を選ぶ）:
  {"type":"BuildRoad","from":[x,y],"to":[x,y],"kind":"Small"|"Medium"|"Large"|"Bus"}
      道路を引く。縦か横か 45 度の斜めの直線だけで、1 マスあたり Small 250、Medium 450、Large 750、Bus 550 かかる。
      車線は片側 1、2、3、2 本。Bus（バス通り）は道路の端の車線を路線バスだけが走るので、混んでもバスは車の列に並ばない。
      ほかの車の車線は Small と同じ片側 1 本なので、Small から上げれば車の車線は減らず、Medium から変えると 1 本減る。
      既存の道路に重ねると Denied（Overlap）になる。種類を変えるときは UpgradeRoad を使う。
      始点か終点が道路のないマスで、引く向きの 1 歩外に道路（高速道路は内側の端だけ）があれば、そのマスまで 1 マス
      延ばして交差点でつなぐ（延ばした 1 マスも費用がかかる）。延ばしたときは結果の joined に実際の from と to が出る。
      平行に隣り合う道路や、1 マス離れた道路にはつながない。所持金が延ばしたぶんに足りないときも延ばさない。
      "join":false を足すと延ばさない（道路の 1 マス手前で止める行き止まりを引くときに使う。省くと true）。引いた時点でつながらなくても、同じ配列のあとのコマンドで、act の前からあった道路（高速道路を含む）へたどって届けば出ない（配列の最後でも届かない道路にだけ、結果に warning が出る。同じ配列の道路どうしでだけつながる塊にも出る）。
  {"type":"UpgradeRoad","from":[x,y],"to":[x,y],"kind":"Small"|"Medium"|"Large"|"Bus"}
      直線と同じ 1 歩を通る既存の道路の区間を、区間ごと kind に変える（上げるのにも下げるのにも使う）。
      直線の形は BuildRoad と同じ決まりで、直線が区間の一部しか通らなくても、ノードからノードまでの区間全体が変わる。
      形、ノード、信号、区画、建物はそのままで、走っている車と歩く人は、いまの位置から経路を探し直す。
      費用は区間ごとの建設費の差額で、上げるときだけかかり、下げても払い戻さない。高速道路は変えない。
      変える道路がなければ Denied（NoRoadToChange）、どれもすでに kind なら Denied（RoadKindUnchanged）。
  {"type":"SetOneWay","from":[x,y],"to":[x,y],"on":true|false}
      直線と同じ 1 歩を通る既存の道路の区間を、区間ごと、from から to への一方通行にする（on が true）か、
      両方の向きに通れるように戻す（on が false。from と to の順は問わない）。費用はかからない。
      道幅も車線の合計の本数も変わらず、一方通行では車の車線がすべて同じ向きになる（Medium なら片側 2 本の 2 方向が、
      1 方向の 4 本になる）。歩道は両側に残り、歩く人はどちらへも歩ける。Bus のバス専用の車線は進む向きの左端の 1 本だけになる。
      種類を変えても、途中に交差点を足して分けても、向きは残る。高速道路は変えない。
      変える道路がなければ Denied（NoRoadToChange）、変わらなければ Denied（OneWayUnchanged）、車が出られないか
      入れない所ができるなら Denied（OneWayTraps。行き止まりや、街の外へ出るただ 1 本の道など）。
      1 本ずつ変える途中で OneWayTraps になるときは、並行する通りと組にして、環になる順に変える。
      一方通行の道路は observe の oneWayRoads で分かる。
  {"type":"Bulldoze","area":[[x,y],[x,y]]}
      範囲の道路、線路、施設、駅、建物を取り壊す。道路は、範囲にかかった区間（交差点から交差点まで）ごと消える。
      線路も、範囲にかかった区間（ノードからノードまで）ごと消える。駅は、範囲にかかれば駅の中の線路ごと消え、
      駅の端につないだ外の線路は残る。
      踏切のマス（道路の区間を線路が横切るマス）を範囲に含めると、道路の区間と線路が両方消え、その線路を使う路線も止まる。
      線路を残して道路だけを消したいときは、同じ区間の踏切でない別のマスに打つ（線路は残る）。
      範囲が 1 マスでも、その区間の全体が消え、沿道の建物（住んでいた世帯は家をなくす）も消える。
      施設と建物は、範囲にかかったものが消える。Applied のときの結果に、消えた数が bulldozed で付く（下の「act の結果」）。
  {"type":"PaintZone","area":[[x,y],[x,y]],"zone":"Residential"|"ResidentialLow"|"Commercial"|"Industrial"|"Office"|null}
      区画を塗る。null は消す。Residential は高密度の住宅で、段階 5 まで上がり、集合住宅になる。
      ResidentialLow は低密度の住宅で、段階 2 で止まり、一軒家だけが建つ（縦横の道路沿いでは、間口 2、奥行き 3〜6 の私道の敷地か、
      奥行き 1〜2 の通りに面した家）。住宅の需要と税率は、低密度と高密度で 1 つである。
      低密度と高密度は別の区画で、1 つの建物は両方にまたがらない。建物の建ったマスは塗り替えられないので、密度を変えるには取り壊してから塗る。塗れるのは、建物が建つマス（道路に面した空きマスと、そこから道路と反対へ
      6 マスまで、塗れるマスが途切れず続く空きマス）だけである。道路の脇を空けて奥だけを塗る、道路の端の外や
      空きを挟んだ先を塗る、といった塗れないマスが混ざると、塗れるマスだけを塗って AppliedPartly を返す。
      塗れなかったマスが 1 つでもあれば、理由を問わず AppliedPartly である（奥行き 6 マスを超えた、買っていない、
      道路に面していない、建物のマス、水辺のマスなど）。道路のマスは数えない。
      塗れるマスが 1 つもなければ Denied で、塗れなかったマスの理由が建物か施設のマスのほうが多ければ Occupied、
      そうでなければ NoZonableTile である。すでに同じ区画が載っているマスは、空きでも建物が建っていても、塗れたものとして数える。
      新しく塗れたマスがなく、塗れなかったマス（道路を除く）もないときは Denied（ZoneUnchanged）である。
      AppliedPartly と、この 2 つの理由と ZoneUnchanged の Denied には、結果に paint が付く（下の「act の結果」）。1 辺は 256 マスまで。
  {"type":"PlaceBuilding","kind":"PowerPlant"|"WaterPump"|"ParkingLot"|"ParkingGarage"|"Station"|"SmallPark"|"LargePark"|"Clinic"|"Hospital"|"Landfill"|"Incinerator"|"SmallSchool"|"LargeSchool"|"FireHouse"|"FireStation"|"PoliceBox"|"PoliceStation"|"BotanicalGarden"|"ObservationTower"|"University"|"ExhibitionHall","at":[x,y],"rotation":0..3}
      施設を置く。発電所は 4×4 で 60000、浄水場は 2×2 で 25000。
      ParkingLot は平面の共同の駐車場で 2×2、12 台、3000（維持費 1 日 96）。ParkingGarage は駐車場ビルで 4×4、240 台、
      72000（維持費 1 日 2400。料金 10 で満車なら収支が合う）。共同の駐車場は電気も水道も供給しない。車を持つ世帯のうち自宅の枠のない世帯が枠を借り（月極）、
      借りられていない枠には近くへ来た車が停める（observe の parking.sharedLots）。at は間口の角のマスで、
      rotation 0、1、2、3 のとき、at から y-1、x+1、y+1、x-1 の向きに 1 歩のマスが道路でなければならない。
      敷地は at から道路と反対へ延び、間口は at から道路に沿って延びる。浄水場（2×2）の図で、A が at、# が敷地、= が道路である。
        rotation 0（道路は上）   rotation 1（道路は右）   rotation 2（道路は下）   rotation 3（道路は左）
            ==                       #A=                      ##                       =##
            A#                       ##=                      #A                       =A#
            ##                                                ==
      敷地は、rotation 0 では at から x+ と y+ へ、1 では x- と y+ へ、2 では x- と y- へ、3 では x+ と y- へ延びる。
      発電所（4×4）も同じ向きで、間口が 4 マスになる。間口のすべてのマスの 1 歩先が道路でなければならない。
      SmallPark は小さな公園で 2×2、6000（維持費 1 日 150）、LargePark は大きな公園で 6×6、80000（維持費 1 日 2000）。
      まわりの住宅の環境の点を上げる（observe の environment）。電気も水道も使わない。
      Clinic は診療所で 3×3、25000（維持費 1 日 1800）、1500 人を受け持ち、道のりで 64 マスまで届く。
      Hospital は病院で 6×6、250000（維持費 1 日 8800）、8000 人を受け持ち、192 マスまで届く（observe の publicServices）。
      Landfill はゴミの埋立地で 8×8、40000（維持費 1 日 3200）、4000 人を受け持つ。汚染を出すので、家から離す。
      Incinerator は清掃工場で 5×5、300000（維持費 1 日 12600）、14000 人を受け持つ。汚染は少ない。どちらも 320 マスまで届く。
      SmallSchool は小さな学校で 4×4、45000（維持費 1 日 3200）、住民 4000 人の街を受け持ち、道のりで 96 マスまで届く。
      LargeSchool は大きな学校で幅 8×奥行き 6、280000（維持費 1 日 12000）、住民 16000 人の街を受け持ち、256 マスまで届く。
      FireHouse は消防分署で 3×3、35000（維持費 1 日 2400）、住民 3000 人を受け持ち、道のりで 96 マスまで届く。
      FireStation は消防署で幅 6×奥行き 5、240000（維持費 1 日 9000）、住民 12000 人を受け持ち、224 マスまで届く。
      PoliceBox は交番で 2×2、15000（維持費 1 日 1300）、住民 1500 人を受け持ち、道のりで 48 マスまで届く。
      PoliceStation は警察署で幅 6×奥行き 5、260000（維持費 1 日 9800）、住民 14000 人を受け持ち、256 マスまで届く。
      名所は、人口のマイルストーンに届くと街に 1 つだけ建てられる。届いていなければ Denied（NotUnlocked）、もう建っていれば Denied（AlreadyBuilt）。
      BotanicalGarden は植物園で幅 10×奥行き 8、600000（維持費 1 日 10000）、人口 1 万人から。緑が 80 マス先まで届く。
      ObservationTower は展望タワーで 4×4、1000000（維持費 1 日 10000）、人口 2 万人から。街にあるあいだ、見物の客で店の売り上げが 2 倍になり、商業の税収が 2 倍になる。
      University は大学で幅 10×奥行き 8、2000000（維持費 1 日 20000）、人口 4 万人から。街にあるあいだ、オフィスの税収が 3 倍になる。
      ExhibitionHall は見本市会場で幅 12×奥行き 8、3000000（維持費 1 日 30000）、人口 7 万人から。街にあるあいだ、工業の税収が 2 倍になる。
      Station は鉄道の駅で、間口 10 × 奥行き 3、25000（維持費 1 日 400）。道路の側から、駅舎とホーム、複線の線路、
      ホームの 3 列で、真ん中の列に駅の線路が道路と平行に通る。駅の線路の両端のマス（observe の rail.stations の ends）
      から BuildRail で外へ線路を引いてつなぐ。線路の上には置けない（Occupied）ので、駅を先に置いてから線路をつなぐ。
      駅は facilities には入らず、observe の rail.stations に出る。列車は路線（CreateLine）を作ると走る。
  {"type":"SetSignal","at":[x,y],"on":true|false}
      マス at の交差点（3 本以上の道路が集まるノード）に信号を置くか、外す。費用はかからない。
      at の代わりに "node":{"index":n,"generation":g} でノードを指してもよい（記録に入るのはこの形）。
      マスにノードがなければ Invalid、交差点でなければ Denied（NotJunction）、変わらなければ Denied（SignalUnchanged）。
      信号は交差点の腕を向き（東西、南北、2 つの斜め）ごとにまとめ、順に青（30 tick まで）、黄 3 tick、全方向の赤 2 tick にする。
      感応式で、青の向きに交差点の手前まで来た車がいなければ、車の来ている向きへ早めに青を渡す。
      ほかの向きに車が来ていなければ、青の向きの車と人のために青を続ける。車の来ていない交差点で、
      青の向きの腕を渡ろうと待つ人がいれば、ほかの向きを青にして渡らせる。
      黄と赤の腕の車は、止まれるかぎり交差点の手前で止まる。いまの灯火は observe の signals にある。
  {"type":"SetCrosswalk","at":[x,y],"arm":"E"|"SE"|"S"|"SW"|"W"|"NW"|"N"|"NE","on":true|false}
      マス at の交差点の、向き arm の腕の横断歩道を外す（on が false）か、戻す（on が true）。費用はかからない。
      arm は交差点から出ていく 1 歩の向きで、E は x+1、S は y+1、W は x-1、N は y-1、SE は x+1 と y+1 である。
      at の代わりに "node":{"index":n,"generation":g} でノードを指してもよい（記録に入るのはこの形）。
      マスにノードがなければ Invalid、交差点でなければ Denied（NotJunction）、その向きに高速道路でない腕がなければ
      Denied（NoCrosswalkArm）、変わらなければ Denied（CrosswalkUnchanged）。
      外した腕では、歩く人のために車が止まらなくなる。歩く人はその腕を渡らずに交差点のまわりを回るので、遠回りになる。
      どちらに回っても越えるとき（向かい合う 2 本の腕を外して、その間を抜けるときなど）だけ、横断歩道があるときと
      同じく車を止めて渡る。経路を選ぶときは、そうして越える腕 1 本ごとに 100m 歩くぶんの時間を足すので、ほかの交差点を
      回る遠回りがそれより短ければ、その交差点を避ける。外した腕は、区間を分けても種類を変えても外したまま残り、
      腕を取り壊すと印も消える。外した腕は observe の removedCrosswalks と、map の Y と s で分かる。
  {"type":"SetTurnLane","at":[x,y],"arm":"E"|"SE"|"S"|"SW"|"W"|"NW"|"N"|"NE","on":true|false}
      マス at の交差点の、向き arm の腕から入る車のために、停止線の手前に右折レーンを足す（on が true）か、なくす（on が false）。
      足す費用は 1 本 1500 で、維持費はかからない。なくしても戻らない。道幅は変わらず、まわりの建物にも当たらない。
      arm と at の代わりの node は SetCrosswalk と同じである。マスにノードがなければ Invalid、交差点でなければ
      Denied（NotJunction）、右へ曲がれる道がないか、手前が 5 マスより短いか、高速道路の腕なら Denied（NoTurnLaneArm）、
      変わらなければ Denied（TurnLaneUnchanged）。
      右折の車が対向の直進を待つあいだ、後ろの直進と左折の車がふさがれなくなる。右折レーンに並ぶのは 4 台までで、
      信号のある交差点では、右折の車が溜まると、青の終わりに右折の矢印（observe の signals の Arrow）が出る。
      片側 1 車線の道の、信号のある交差点でよく効く。信号のない交差点では、横の道の車の待ちが延びることもある。
      道路の種類を変えても残り、腕を取り壊すと消える。observe の turnLanes と、map の > で分かる。
  {"type":"BuildRail","from":[x,y],"to":[x,y]}
      複線の線路を引く。直線の形と長さの上限（1024 マス）は道路と同じで、1 マスあたり 500（斜めは長さに比例）、
      維持費は 1 日に建設費の 1%。端が既存の線路のノードに当たればつなぎ、途中のマスで既存の線路に当たれば、
      そこで分けて分岐にする。ノードで向きを変えられるのは 45 度までで、超えると Denied（RailTooSharp）。
      1 つのノードに集まる線路は 3 本（分岐 1 つ）までで、超えると Denied（RailTooManyBranches）。十字に交わる線路も
      これになる。分岐は、根元の線路から残りの 2 本のどちらへも 45 度までの曲がりで抜けられる形だけを置ける。
      既存の線路に重ねると Denied（Overlap）、斜めの線路や道路とマスの角で交わると Denied（CornerCrossing）。
      道路の区間の途中のマスを横切る所は踏切になる（act の結果の crossings にマスが出る）。踏切にできないときは断る。
      道路に沿う（平行な）線路は Denied（Occupied）、道路のノード（交差点、曲がり角、端、つなぎ目）のマスか、線路の端を
      道路のマスに置くと Denied（NodeOnCrossing）、高速道路は Denied（HighwayCrossing）、まわりの 8 マスにほかの
      踏切があると Denied（CrossingTooClose）、道路に沿って隣のマスに交差点か曲がり角があると
      Denied（CrossingNearJunction）。交差点とのあいだに 1 マス挟めば置けるので、道路に平行な駅の線路を延ばして、
      駅の端のすぐ先で交わる道路を渡れる。道路を引いて線路を横切るときも同じ決まりで、線路の端、分岐、曲がりのノードの
      マスと、既にある踏切のマスを通る道路は Denied（NodeOnCrossing）、既にある踏切から道路に沿って隣のマスに
      交差点か曲がり角を作る道路も Denied（CrossingNearJunction）。踏切の両隣（線路に沿って）には線路のノードが置かれる。
      施設と駅のマスは通れない。ただし駅の線路の両端のマスでは、線路を始めても終えてもよい。建物のマスを通ると、
      その建物は取り壊される。
      ノードのあいだが 50 マス（斜めは 35 マス）を超える線路には、中核が等しい間隔で区切りのノードを置く。
  {"type":"BuildElevatedRail","from":[x,y],"to":[x,y]}
      複線の線路を高架で引く。建設費と維持費は地上の 3 倍で、曲がり、分岐、長さの決まりは BuildRail と同じである。
      道路（高速道路と交差点も）、地上の線路、水辺の上を、踏切を作らずに越える。買っていない土地の上は通れない。
      真下の道路に沿うと Denied（Occupied）、地上の線路に沿うと Denied（Overlap）、施設と駅の上も Denied（Occupied）。
      建物は地上の線路と同じく取り壊す。高架の下には、道路と地上の線路は通せるが、建物と施設は建たず、区画も塗れない。
      端を地上の線路の端か駅の線路の端に重ねると、その端が坂になってつながる。坂は縦横で 9 マス、斜めで 7 マスで、
      建設費は高架と同じである。線が坂より短いと Denied（RampTooShort）、坂の途中に道路か線路がかかると
      Denied（RampBlocked）。できた坂の途中は、道路も線路も、上も下も通れない（同じく RampBlocked）。
      BuildRail の端を高架の線路の端に重ねても、同じように坂ができる。端が線路に重なっても、45 度までの曲がりで
      つながらない向きなら、坂を作らずに上か下を通る。駅は地上にしか置けない。高架は map の |、坂は / で分かる。
  {"type":"CreateLine","from":{"index":n,"generation":g},"to":{"index":n,"generation":g}}
      駅 from から駅 to への路線を作る。駅は observe の rail.stations の id で指す。列車の本数は 0 で始まる。
      進路は線路の上の最短の道のりで選び、ノードで 45 度より大きく曲がる所と、途中で向きを変える所は通らない。
      そうしないと届かなければ Denied（RailNoRoute）。路線は往復し、両端の駅で折り返す。途中の駅は通り過ぎてよい。
      駅がなければ Denied（NoSuchStation）、同じ駅なら Denied（StationInLine）、路線が 64 本あれば Denied（LineLimit）。
      作るとほかの路線（本数 1 以上の路線）の cap が 0 になる（共有の区画の枠を分けきれず、走れなくなる）なら Denied（LineStarvesOther）。
      作った路線は本数 0 なので、共有の区画の枠を使わない。
      作る路線そのものの cap が 0 で（区画の枠が回ってこず、走れない）、ほかの路線の cap を下げるなら
      Denied（LineStarvesSelf）。走らない路線のために、ほかの路線の列車が消えるだけだからである。
      作る路線の cap が 0 でも、ほかの路線の cap が変わらないなら受け付ける。
      cap が下がるが 0 にはならないなら受け付け、超えた分と、先を押さえ直せない列車はすぐに消える（act の結果の removedTrains）。
      作った路線の id は observe の rail.lines にある（作った順に、空いた番号から使う）。
  {"type":"ExtendLine","line":{"index":n,"generation":g},"station":{"index":n,"generation":g}}
      路線の終点の先に駅を足す。最初の駅を指すと環状の路線になり、列車は折り返さずに回る。終点から向きを変えずに
      届かなければ Denied（RailNoRoute）。駅がもう路線にあれば Denied（StationInLine）、路線の駅が 32 あるか
      環状にした路線なら Denied（LineLimit）、路線がなければ Denied（NoSuchLine）。ほかの路線の cap を 0 にするなら
      Denied（LineStarvesOther）、延ばした路線の cap が 0 で、ほかの路線の cap を下げるなら Denied（LineStarvesSelf）。
  {"type":"InsertLineStation","line":{"index":n,"generation":g},"after_index":i,"station":{"index":n,"generation":g}}
      路線の途中に駅を挿す。路線の駅の並び（observe の rail.lines の stations）の i 番目（0 始まり）の次に station を入れる。
      取り壊した駅を建て直したあとに、元の位置へ戻すのに使う。環状の路線にも挿せる。
      断る理由は ExtendLine と同じ（RailNoRoute、StationInLine、LineLimit、NoSuchLine、NoSuchStation、LineStarvesOther、
      LineStarvesSelf）。
      i が駅の並びの外（駅の数以上）なら Denied（NoSuchStation）。
  {"type":"CreateBusLine","from":[x,y],"to":[x,y]}
      道路のマス from と to のそばにバス停を置き、そのあいだを往復するバスの路線を作る。バス 2 台で走り始める。
      バス停 1 つに 200 かかる。4 マス以内にバス停か駅があれば、新しく置かずにそれに停まる（駅では列車と乗り換えられる）。
      駅のマスを指してもよい。交差点に近い所を指すと、停まれる所まで 4 マスまでずらす。決まった所は結果の busLine に出る。
      歩道のある道路のマスでなければ Denied（NoBusRoad）、交差点か踏切に近くて停まれなければ Denied（NoBusStopSpace）、
      2 つが近すぎれば Denied（StationInLine）、バスが走れる道がなければ Denied（NoBusRoute）、
      バスの路線が 64 本あれば Denied（LineLimit）。
  {"type":"ExtendBusLine","line":{"index":n,"generation":g},"at":[x,y]}
      バスの路線の終点の先に停留所を足す。路線は observe の bus.lines の id で指す。最初の停留所のそばを指すと環状にする
      （停留所が 3 つ以上の路線だけ）。停留所がもう路線にあれば Denied（StationInLine）、停留所が 32 あるか
      環状にした路線なら Denied（LineLimit）、路線がなければ Denied（NoSuchLine）。ほかの断る理由は CreateBusLine と同じ。
      道路か踏切が変わってバスが停まれなくなった停留所は、路線から外れる。残りが 1 つになった路線は消える
      （結果の shortenedBusLines と removedBusLines に路線の id が出る）。
  {"type":"MoveBusStop","stop":{"index":n,"generation":g},"at":[x,y]}
      停留所を at のそばへ動かす。停留所は observe の bus.stops の id で指す。停まる路線はみな新しい所に停まり、
      待っている人も一緒に移る。結果の busLine には、停まる路線のうち 1 本が出る。バス停を 1 つ置くのと同じ費用がかかる。at の近くにほかのバス停か駅があれば、そこに
      まとめて費用はかからない。鉄道の駅を指すと、バスだけが移る。いまと同じ所か、路線がもう停まる所なら
      Denied（StationInLine）、バスの停まらない停留所なら Denied（NoSuchStation）。ほかの断る理由は CreateBusLine と同じ。
  {"type":"InsertBusStop","line":{"index":n,"generation":g},"after_index":i,"at":[x,y]}
      バスの路線の i 番目（0 始まり）の停留所の次に停留所を挿す。環状の路線にも挿せる。i が停留所の並びの外なら
      Denied（NoSuchStation）。ほかの断る理由は ExtendBusLine と同じ。
  {"type":"RemoveBusStop","stop":{"index":n,"generation":g}}
      停留所を、停まるすべてのバスの路線から抜く。停留所が 1 つになる路線があれば Denied（TooFewStops）。
      抜いた路線の id は結果の shortenedBusLines に出る。
  {"type":"RemoveLine","line":{"index":n,"generation":g}}
      路線をなくす。走っている列車も消える。バスの路線も指せて、どの路線も使わなくなったバス停は消える。
  {"type":"SetLineTrains","line":{"index":n,"generation":g},"trains":0..16}
      路線を走らせる列車の本数を決める。バスの路線では走らせるバスの台数で、下の上限はなく、減らした分は終点で消える。
      列車 1 本の維持費は 1 日 300。走るのは、行き詰まりを防ぐ上限（observe の
      rail.lines の cap）までである。待てる所は、ノードとノードのあいだの線路の向きごとで、72m 以上あり、終点の
      折り返す前のホームでないもの（終点の駅は 1 つに数え、駅の線路をほかの路線が通らない終点はホーム 2 つに
      列車が入れるので 2 つに数える）である。ほかの路線と使う待てる所は共有の
      待てる所で、続けて押さえて移る向きをたどって互いに行き来できる（輪でつながる）ものどうしが 1 つの共有の区画になる。ほかの路線と待てる所を共有しない路線の
      cap は、待てる所の数 − 1。共有する路線は、自分だけの待てる所の続き（区間）が 1 つならその数、2 つ以上なら数の
      和 − 1。自分だけの待てる所がない路線（区間運転、同じ駅を並べた路線など）は、区画の枠（区画の中だけを通る
      待てる所の輪のうち短いものの長さ − 1）を区画を使う路線で分けた数である。列車は待てる所から次の待てる所までを
      まとめて押さえて進み、区画に入るのは自分の路線の分の枠が空いているときだけである。待てる所が 1 つ以下の路線と、
      区画の枠の分け前がない路線は cap が 0 で、列車は走らない。
      区画の枠は、区画を使う路線のうち本数 1 以上の路線で等しく分ける（本数 0 の路線の分は 0）。そのため、本数を 0 から
      1 以上にすると、区画を一緒に使うほかの路線の cap が下がることがある（act の結果の loweredLines）。0 にすると上がる。
      1 以上どうしで変えても、ほかの路線は変わらない。ほかの路線（本数 1 以上）の cap を 0 にするなら Denied（LineStarvesOther、
      starvedLine 付き）、この路線の cap が 0 なのにほかの路線の cap を下げるなら Denied（LineStarvesSelf）。
      本数を変えて区画の分が変わったときは、超えた列車をすぐに消す（removedTrains）。
      列車は 4 両 80m、時速 90km で、最初の駅に 1 本ずつ現れる。駅に 20 tick 止まり、終点では 30 tick かけて折り返す。
      同じ駅から前の列車が出てから、運転間隔（1 周の見込みの時間 ÷ 本数）の半分を空けて出る。先の閉塞を押さえてから
      入るので、2 本が同じ閉塞に入ることはない。本数を減らすと、終点で折り返す列車から消える。消える列車に乗っていた人は、
      その駅で降りて歩く。
      線路を取り壊して進路を選べなくなった路線は止まり（stopped）、その路線の列車は消える。
      線路を引くか取り壊して cap が下がった路線は、超えた分と、先を押さえ直せない列車がすぐに消える。cap が 0 になった路線は走れなくなる
      （BuildRail と Bulldoze は断らない。act の結果の haltedLines に出る）。進路が変わった直後に、先を押さえ直せない
      列車も消える。
  {"type":"BuyChunk","chunk":[cx,cy]}
      買った土地に辺を接するチャンクを買う。値段は observe の land.nextChunkPrice。
  {"type":"SetTaxRate","zone":"Residential"|"Commercial"|"Industrial"|"Office","permille":0..300}
      税率を千分率で決める。住宅の税率は低密度と高密度で 1 つで、Residential で決める（ResidentialLow は断る）。
      範囲の外の値（permille、fee、speed、rotation）と選べない区画は、どれも Invalid で、「… は a から b の外にある」の形の文で断る。
  {"type":"SetParkingFee","fee":0..50}
      共同の駐車場の街の料金（借りた枠 1 つあたりの 1 日の額）を決める。始めは 10。範囲の外は Invalid。
      SetLotFee で自分の料金を決めた駐車場には効かない。
      料金が世帯の払える上限（蓄えに応じて 10〜50）を超えると、その世帯は借りない。借りている世帯は、
      ゲーム内の 1 日に 1 回の決め直しで枠を返す。いまの料金は observe の parking.fee にある。
  {"type":"SetLotFee","at":[x,y],"fee":0..50|null}
      マス at を敷地に含む共同の駐車場だけの料金を決める。null なら街の料金（SetParkingFee）に従わせる。
      そこに共同の駐車場がなければ Denied（NoSharedLot）。払えない世帯が枠を返すのは SetParkingFee と同じである。
      借りている世帯は、ほかに安い所があっても、払えるあいだは移らない。いまの料金は observe の parking.sharedLots の fee にある。
  {"type":"SetFare","fare":0..20}
      鉄道とバスの街の運賃（1 回の乗車の額）を決める。始めは 5。範囲の外は Invalid。SetLineFare で自分の運賃を決めた
      路線には効かない。運賃 1 は、手段を選ぶ費用の
      6〜24 秒にあたる（蓄えの少ない世帯ほど重い）。いまの運賃は observe の rail.fare にある。
  {"type":"SetLineFare","line":{"index":n,"generation":g},"fare":0..20|null}
      鉄道かバスの路線だけの運賃を決める。null なら街の運賃（SetFare）に従わせる。路線がなければ Denied（NoSuchLine）。
      住民は路線ごとの運賃を比べて乗る路線を選ぶ。いまの運賃と収支は observe の rail.lines と bus.lines にある。
  {"type":"SetLoan","amount":0..}
      街が借りている額を amount にする。いまより多ければ借りて所持金が増え、少なければ所持金から返す。
      上限（observe の financesPerDay.loan.limit。人口のマイルストーンに届くと増える）を超えると Denied（LoanLimit）、
      返すお金が足りなければ Denied（NotEnoughMoney）。利率は 1 日 3% から、上限まで借りると 10% まで上がる。
  {"type":"UpgradeFacility","at":[x,y],"level":2|3}
      マス at を敷地に含む発電所か浄水場を、同じ敷地のまま段 level に上げる。level はいまの段の 1 つ上で書く。
      供給量が増え、維持費も上がる。発電所の段 3 は騒音と汚染も減る。1 回に要るお金は足すより大きいが、
      供給量あたりの費用は高くならず（段 3 では少し安い）、土地も汚染の出どころも増えない。
      段ごとの値と、いま上げられるかは observe の facilityLevels の next にある。人口のマイルストーンに届いていなければ Denied（NotUnlocked）、
      改良できる施設がないか段が 1 つ上でなければ Denied（NoFacilityToUpgrade）。
  {"type":"SetPolicy","policy":"ParkCare"|"QuietRoads"|"CleanIndustry"|"BuyPower"|"HousingAid","on":true|false}
      街の政策を入れるか切る。入れているあいだ、家のある住民 1 人あたり 1 日に、順に 1、2、1 の費用がかかる（HousingAid は 1）。
      ParkCare（公園の手入れ）は公園から届く緑を 1.5 倍に、QuietRoads（静かな舗装）は道路の騒音を 4 割に、
      CleanIndustry（工場の公害対策）は工業の建物と発電所の騒音と汚染を半分にする。環境はすぐに変わる。
      HousingAid（住まいの支援）は、happinessCauses の highRent と crampedHome を半分にする。
      BuyPower（電気の買い足し）は、街の外につながった道路網で、発電所の供給量と同じ量まで、足りない電気を外から買う。
      費用は住民の数でなく買った量で決まり、供給量 1 あたり 1 日に 4 である。足りていれば 0 で、発電所のない網には届かない。
      人口のマイルストーンに届いていなければ、入れるのは Denied（NotUnlocked）。切るのはいつでもできる。
  {"type":"SetSimSpeed","speed":1..288}
      画面での速さの倍率。1 倍は実時間の 1 秒に 5 tick で、288 倍は 1 日を 5 秒で回す。advance の進み方は変わらない。

act の結果:
  results に、コマンドごとに outcome を返す。
    Applied        受け付けた
    AppliedPartly  一部だけ受け付けた。PaintZone で、塗れないマスを塗らなかった。reason は NoZonableTile
    Denied         いまの状態では受け付けなかった。reason に理由（NotOwned、NotEnoughMoney など）がある
    NotImplemented 中核にまだ中身がない
    Invalid        形か値が正しくない。message に理由がある。記録には足さない
  Applied、AppliedPartly、Denied、NotImplemented は記録に足す。画面で遊んだときと同じ扱いである。
  PaintZone の AppliedPartly と、reason が NoZonableTile、Occupied、ZoneUnchanged の Denied には paint が付く。
    painted その区画が載っているマスの数（もとから載っていたマスを含む）、
    unpainted 載っていないマスの数 total と、その理由ごとの内訳（道路のマスは、塗る所ではないので数えない）。
      理由は次の順に当てはめ、最初に当たったものに数える。
      notOwned 買っていない土地、water 水辺、building 建物か施設のマス、
      beyondDepth 道路から 6 マスを超えた奥（道路のない所を含む）、notFronted 道路から 6 マス以内だが、間口から続かない空き
      （道路の端の外、間口との間に塗れないマスを挟んだ、別の種類の区画の奥など）。
  コマンドで走れなくなった（stopped になったか cap が 0 になった）路線があれば haltedLines が付く。
    路線ごとの id、stopped、cap と capAfter（コマンドの前と後の cap）、capReason（observe の rail.lines と同じ）。
  走れるまま cap が下がった路線があれば loweredLines が付く（道路のコマンドで踏切ができ、線路が割れて待てる所が減ったときなど）。
    路線ごとの line（id）、cap（前の cap）、capAfter（後の cap）、waitPlaces（待てる所の数）、shortSpanCount（待てる所になれない短い線路の数）。
    LineStarvesSelf で断ったときの loweredLines と同じ形である。
    haltedLines と loweredLines に出るのは、コマンドの前に本数（trains）が 1 以上だった路線だけである。本数 0 の路線の
    cap は走らせたときの見込みなので比べない。本数を 0 にした路線も出さない。
    BuildRoad と UpgradeRoad の結果にも付く。できた踏切は crossings に出る。
  走らせる本数を、終点の駅で折り返せる本数（turnCap）で抑えている路線があれば turnCappedLines が付く。コマンドで
    本数（trains）か turnCap か走らせる本数が変わった路線だけを出す（本数を決めた路線のほか、同じホームで折り返す
    路線を走らせて、ほかの路線の turnCap が下がったときなど）。cap の変化は loweredLines に出る。
    路線ごとの line（id）、trains、cap、allowed（走らせる本数）、turnCap と turnCapBefore（コマンドの前の turnCap。
    コマンドで作った路線は null）、turnLimit と turnZone（observe の rail.lines と同じ）。
  決めた本数（trains）を、行き詰まりを防ぐ上限（cap）で抑えている路線があれば cappedLines が付く。コマンドで本数か cap が
    変わった路線だけを出す。路線ごとの line（id）、trains、cap、capBefore（コマンドの前の cap。コマンドで作った路線は null）、
    allowed（走らせる本数）、capReason（cap を決めているもの。observe の rail.lines と同じ）。
  コマンドで路線そのものが消えたら（駅の取り壊しなど。RemoveLine も含む）、removedLines にその id の並びが付く。
  コマンドで列車が消えたら removedTrains にその数が付く（上限が下がった、路線が止まった、進路が変わって先を押さえ直せないなど）。
    removedTrainsByLine は路線ごとの内訳（line と removed の並び）。
  Bulldoze の Applied には bulldozed が付く。
    roadTiles 消えた道路のマスの数、railTiles 消えた線路のマスの数（駅の中を含む）、facilities 消えた施設の数、
    stations 消えた駅の数、buildings 消えた建物の数、
    displacedHouseholds 住んでいた建物が消えて家をなくした世帯の数。
  PlaceBuilding の Applied で、敷地にあった建物が消えたときは demolished が付く。
    buildings 消えた建物の数、displacedHouseholds 家をなくした世帯の数。
  PlaceBuilding の reason が Occupied のときは blockedBy も付き、敷地で当たったものを種類ごとに示す。
    kind 種類（road、rail、crossing、facility、station）、count 当たったマスの数、tiles そのマス（先頭の 16 個まで）。
  reason が CrossingNearJunction か CrossingTooClose のときは crossingNear も付く。
    crossing 踏切になるはずだったマス、near 近い交差点か曲がり角のマス（nearKind が junction）か、
    近いほかの踏切のマス（nearKind が crossing）。BuildRoad で既にある踏切の近くに交差点を作る場合の crossing は、既にある踏切のマスである。
  reason が RailNoRoute のときは、線路が途切れていれば railGaps（つなげば届く所の from と to のマス。出発の駅の側から順）、
    つながっていても途中で向きを変えないと通れなければ railTurns（その所のマス）が付く。
  reason が LineStarvesOther のときは starvedLine も付き、上限が 0 になって走れなくなる路線の id を示す
    （複数あれば id のいちばん小さいもの）。
  reason が LineStarvesSelf のときは loweredLines も付き、受け付けたら cap が下がるはずだったほかの路線ごとに
    line（id）、cap（いまの cap）、capAfter（下がったあとの cap）を示す。
  reason が NotOwned のときは notOwned も付き、買っていない土地のマスを示す。
    count 買っていないマスの数、tiles そのマス（先頭の 16 個まで）、
    chunks そのマスを含むチャンクのうち、いま BuyChunk で買えるもの（買った土地と辺で接する。先頭の 16 個まで）、
    chunksNotAdjacent 含むが、いまは辺で接していないので買えないもの（手前のチャンクを先に買うと買えるようになる）。
  結果は短く、index、type、outcome（と reason、message）だけを返す。--verbose を付けると、
  角の順番などをそろえて記録に入れた形のコマンドを command に添える。

export:
  種、tick、stateHash、ビルドしたコミット、commands.rec の base64 を、Issue にそのまま貼れる markdown で出す（JSON ではない）。
  貼った手順を実行すると、base64 -d で記録に戻し、再現に要る欄だけの state.json を作り、agent new --from で続きを遊べる。
  何も書かないので、フィードバックのディレクトリにも打てる。
"#;

/// 車が止まっているとみなす時間（tick）。この長さのあいだ車線の同じ位置にいた車を止まっている車と数える。
/// 1 tick は 12 秒なので、約 20 分である。交差点で譲って待つ程度では超えない長さにしてある。
const STOPPED_TICKS: u64 = 100;

const STATE_FILE: &str = "state.json";
const RECORD_FILE: &str = "commands.rec";
const LOCK_FILE: &str = "session.lock";
/// `agent new` で作ったセッションの `state.json` に入れる印。人間のフィードバックを書き換えないよう、
/// 書き込むのは印のあるディレクトリだけにする。
const SESSION_KEY: &str = "agentSession";

/// 読み込んだセッション。
struct Session {
    dir: PathBuf,
    /// `state.json` の中身。知らないキー（カメラの位置など）も書き戻すときに残す。
    state: Map<String, Value>,
    seed: u64,
    tick: u64,
    log: CommandLog,
    /// 再生の途中の街を置くキャッシュ。実行ファイルを読めなければ `None`。
    cache: Option<Cache>,
    /// [`Session::save`] でキャッシュに書くバイト列。
    checkpoint: Option<Vec<u8>>,
    /// ロックを外さないよう、書き終えるまで持つ。
    _lock: Option<File>,
}

/// `state.json` と `commands.rec` の中身。
struct Saved {
    state: Map<String, Value>,
    seed: u64,
    tick: u64,
    log: CommandLog,
}

fn read_u64(state: &Map<String, Value>, key: &str) -> Result<u64, String> {
    let v = state
        .get(key)
        .ok_or_else(|| format!("{STATE_FILE} に {key} がない"))?;
    // 画面の側は種を文字列で書く。JavaScript の数では u64 を表せないためである。
    match v {
        Value::String(s) => s.parse().ok(),
        v => v.as_u64(),
    }
    .ok_or_else(|| format!("{STATE_FILE} の {key} {v} を読めない"))
}

fn read_saved(dir: &Path) -> Result<Saved, String> {
    let path = dir.join(STATE_FILE);
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("{} を読めない: {e}", path.display()))?;
    let state: Map<String, Value> =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let seed = read_u64(&state, "seed")?;
    let tick = read_u64(&state, "tick")?;
    let path = dir.join(RECORD_FILE);
    let bytes = std::fs::read(&path).map_err(|e| format!("{} を読めない: {e}", path.display()))?;
    let log = CommandLog::decode(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(last) = log.entries().last()
        && last.tick.0 > tick
    {
        return Err(format!(
            "記録に tick {} のコマンドがあり、{STATE_FILE} の tick {tick} より先にある",
            last.tick.0
        ));
    }
    Ok(Saved {
        state,
        seed,
        tick,
        log,
    })
}

/// tick `tick` の街を作るときに、止まっている車の見本とキャッシュに置く街を取る tick。
fn mark_of(tick: u64, window: u64) -> u64 {
    tick - window.min(tick)
}

/// 作り直した街。
struct Rebuilt {
    world: World,
    /// 止まっている車を見分けるための、[`STOPPED_TICKS`] tick 前の車の位置。
    before: CarSample,
    /// 次の呼び出しのために書くキャッシュ。書かなくてよいときは `None`。
    checkpoint: Option<Vec<u8>>,
}

impl Saved {
    /// いまの tick の街を作る。`read` のキャッシュが使えればそこから、使えなければ種から作った街に記録を再生する。
    /// `keep` を渡すと、[`STOPPED_TICKS`] tick 前の街をそのキャッシュに書くバイト列にして返す。
    fn rebuild(&self, read: Option<&Cache>, keep: Option<&Cache>) -> Rebuilt {
        self.rebuild_over(STOPPED_TICKS, read, keep)
    }

    fn rebuild_over(&self, window: u64, read: Option<&Cache>, keep: Option<&Cache>) -> Rebuilt {
        let mark = mark_of(self.tick, window);
        let loaded = read.and_then(|c| c.load(self.seed, &self.log, mark));
        let from_cache = loaded.as_ref().map(|w| (w.tick(), w.next_seq()));
        let mut world = loaded.unwrap_or_else(|| World::new(self.seed));
        let start = world.tick().0;
        replay(&mut world, &self.log, mark - start);
        let before = world.car_sample();
        // 読んだキャッシュと同じ街を、同じファイルに書き直すことはしない。
        let unchanged = from_cache == Some((world.tick(), world.next_seq()))
            && read.zip(keep).is_some_and(|(r, k)| r.path() == k.path());
        let checkpoint = keep
            .filter(|_| !unchanged)
            .map(|c| c.encode(&world, &self.log));
        replay(&mut world, &self.log, self.tick - mark);
        Rebuilt {
            world,
            before,
            checkpoint,
        }
    }

    /// `agent new` で作ったセッションか。ロックのファイルがあるかは `locked` で受け取る。
    fn is_session(&self, locked: bool) -> bool {
        locked && self.state.contains_key(SESSION_KEY)
    }

    fn saved_hash(&self) -> Option<&str> {
        self.state.get("stateHash").and_then(Value::as_str)
    }
}

/// セッションのディレクトリのロックを取る。書くときは排他、読むだけのときは共有にする。
/// ロックのファイルは `agent new` だけが作る。人間のフィードバックのディレクトリには何も足さないよう、
/// ほかでは作らず、なければ `None` を返す。
fn lock(dir: &Path, exclusive: bool, create: bool) -> Result<Option<File>, String> {
    let path = dir.join(LOCK_FILE);
    let file = match File::options()
        .create(create)
        .truncate(false)
        .write(true)
        .open(&path)
    {
        Ok(f) => f,
        Err(e) if !create && e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{} を開けない: {e}", path.display())),
    };
    if exclusive {
        file.lock()
    } else {
        file.lock_shared()
    }
    .map_err(|e| format!("{} をロックできない: {e}", path.display()))?;
    Ok(Some(file))
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().expect("ファイル名がない").to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

impl Session {
    /// 空のディレクトリに、新しいセッションを作る。
    fn create(dir: &Path, saved: Saved, checkpoint: Option<Vec<u8>>) -> Result<Session, String> {
        let taken = || {
            if dir.join(STATE_FILE).exists() || dir.join(RECORD_FILE).exists() {
                Err(format!("{} にはもうセッションがある", dir.display()))
            } else {
                Ok(())
            }
        };
        // ロックのファイルを作る前に断り、フィードバックなどのディレクトリに何も足さない。
        taken()?;
        std::fs::create_dir_all(dir).map_err(|e| format!("{} を作れない: {e}", dir.display()))?;
        let lock = lock(dir, true, true)?;
        // 確かめてからロックを取るまでのあいだに、ほかの new が作ったかもしれない。
        taken()?;
        let mut state = saved.state;
        // 画面の側だけで変えた操作の数で、作り直した街には当てはまらない。
        state.remove("unrecordedOps");
        state.insert(SESSION_KEY.into(), json!(1));
        Ok(Session {
            dir: dir.to_path_buf(),
            state,
            seed: saved.seed,
            tick: saved.tick,
            log: saved.log,
            cache: Cache::here(dir),
            checkpoint,
            _lock: lock,
        })
    }

    /// 書き込むために読み込み、いまの tick の街を作る。`agent new` で作ったセッションで、
    /// 記録を再生したハッシュが `stateHash` と一致するときだけ受け付ける。
    fn open_for_write(dir: &Path) -> Result<(Session, World), String> {
        let lock = lock(dir, true, false)?;
        let saved = read_saved(dir)?;
        if lock.is_none() || saved.state.get(SESSION_KEY).is_none() {
            return Err(format!(
                "{} は agent new で作ったセッションではないので書き込まない。\
                 フィードバックなどから続けるときは chizu-cli agent new <新しいディレクトリ> --from {} を使う",
                dir.display(),
                dir.display()
            ));
        }
        let cache = Cache::here(dir);
        let Rebuilt {
            world, checkpoint, ..
        } = saved.rebuild(cache.as_ref(), cache.as_ref());
        let hash = hash_text(&world);
        if saved.saved_hash() != Some(hash.as_str()) {
            return Err(format!(
                "{STATE_FILE} の stateHash {:?} と、記録を tick {} まで再生したハッシュ {hash} が食い違うので書き込まない。\
                 前の書き込みが途中で止まったか、シミュレーションの規則が変わったおそれがある。\
                 中身は chizu-cli agent observe {} で見られる。\
                 chizu-cli agent new <新しいディレクトリ> --from {} で写し直せば、記録から作り直して続けられる",
                saved.saved_hash().unwrap_or(""),
                saved.tick,
                dir.display(),
                dir.display()
            ));
        }
        let session = Session {
            dir: dir.to_path_buf(),
            state: saved.state,
            seed: saved.seed,
            tick: saved.tick,
            log: saved.log,
            cache,
            checkpoint,
            _lock: lock,
        };
        Ok((session, world))
    }

    /// `world` を、このセッションのいまの街として書き出す。
    ///
    /// 2 つのファイルを一時ファイルに書き終えてから、記録、`state.json` の順に置き換える。
    /// 置き換えのあいだで止まると記録と `stateHash` が食い違うので、次の書き込みで気づける。
    fn save(&mut self, world: &World) -> Result<(), String> {
        debug_assert_eq!(world.tick().0, self.tick);
        let s = &mut self.state;
        s.insert("seed".into(), Value::String(self.seed.to_string()));
        s.insert("tick".into(), json!(self.tick));
        s.insert("money".into(), Value::String(world.money().0.to_string()));
        s.insert("stateHash".into(), json!(hash_text(world)));
        let mut text = serde_json::to_string_pretty(&self.state).expect("JSON に書けない");
        text.push('\n');
        let files = [
            (self.dir.join(RECORD_FILE), self.log.encode()),
            (self.dir.join(STATE_FILE), text.into_bytes()),
        ];
        for (path, bytes) in &files {
            let tmp = tmp_path(path);
            std::fs::write(&tmp, bytes)
                .map_err(|e| format!("{} に書けない: {e}", tmp.display()))?;
        }
        for (path, _) in &files {
            std::fs::rename(tmp_path(path), path)
                .map_err(|e| format!("{} に書けない: {e}", path.display()))?;
        }
        // キャッシュは記録の先頭と突き合わせて使うので、記録より先に書いても後に書いてもよい。
        if let (Some(cache), Some(bytes)) = (&self.cache, self.checkpoint.take()) {
            cache.store(&bytes);
        }
        Ok(())
    }
}

fn hash_text(world: &World) -> String {
    format!("{:016x}", world.state_hash())
}

/// コマンドを 1 つずつ記録してから、記録の番号で適用する。`replay` と同じ経路なので、
/// あとで記録を再生しても同じ街になる。
///
/// 結果は短く、`verbose` のときだけ記録に入った形のコマンドを添える。
fn act(world: &mut World, log: &mut CommandLog, commands: &[Value], verbose: bool) -> Vec<Value> {
    // 引いた時点でどの道路にもつながらなかった道路。配列の最後に、あとのコマンドでつながったかを判定し直す。
    let mut isolated_roads: Vec<(usize, TilePos, TilePos)> = Vec::new();
    // act の前からあった網のノード。最後の判定は、ここへ道路をたどって届くかで決める。
    // 世代つきの ID で控えるので、Bulldoze で消えた端に新しく引いたノードは、元のノードとみなさない。
    let original_nodes: std::collections::BTreeSet<NodeId> =
        world.network().nodes().map(|(id, _)| id).collect();
    let mut results: Vec<Value> = commands
        .iter()
        .enumerate()
        .map(|(i, value)| {
            let kind = value.get("type").cloned().unwrap_or(Value::Null);
            let invalid = |message: String| json!({"index": i, "type": kind, "outcome": "Invalid", "message": message});
            // join は CLI だけが読む欄で、記録には入らない。
            let (value, join) = match take_join(value) {
                Ok(v) => v,
                Err(e) => return invalid(e),
            };
            let value = match command_json::resolve_node_at(&value, |t| world.network().node_at(t)) {
                Ok(v) => v,
                Err(e) => return invalid(e),
            };
            let mut command = match command_json::parse(&value) {
                Ok(c) => c,
                Err(e) => return invalid(e),
            };
            // 端のすぐ外に道路があれば、そこまで延ばしてつなぐ。記録に入るのも延ばした形である。
            let mut joined = None;
            let mut isolated = false;
            if let Command::BuildRoad { from, to, kind } = command {
                let (f, t) = if join {
                    world.joined_road(from, to, kind)
                } else {
                    (from, to)
                };
                if (f, t) != (from, to) {
                    joined = Some(json!({"from": [f.x, f.y], "to": [t.x, t.y]}));
                    command = Command::BuildRoad { from: f, to: t, kind };
                }
                isolated = !is_joined_to_network(world, f, t);
            }
            let seq = match log.record(world.tick(), command) {
                Ok(seq) => seq,
                Err(e) => return invalid(e.to_string()),
            };
            let mut out = json!({"index": i, "type": kind});
            if let Some(joined) = joined {
                out["joined"] = joined;
            }
            if verbose {
                // 角の順番などをそろえたあとの、記録に入った形を返す。
                out["command"] = command_json::to_json(command);
            }
            let before_bulldoze = matches!(command, Command::Bulldoze { .. })
                .then(|| BulldozeSnapshot::take(world));
            let site = if let Command::PlaceBuilding { kind, at, rotation } = command {
                Some(world.site_preview(kind, at, rotation))
            } else {
                None
            };
            let before_lines = line_states(world);
            let before_buses = bus_line_stops(world);
            let before_crossings: Option<std::collections::BTreeSet<TilePos>> = matches!(
                command,
                Command::BuildRoad { .. } | Command::BuildRail { .. }
            )
            .then(|| world.rail().crossings().collect());
            // 結果の種類が増えたら、ここで JSON の名前を決めさせる。
            #[deny(clippy::wildcard_enum_match_arm)]
            let outcome = match world.apply_recorded(seq, &command) {
                ApplyOutcome::Applied => {
                    if let Some(before) = &before_bulldoze {
                        out["bulldozed"] = before.removed(world);
                    }
                    if let Some(site) = site.as_ref().filter(|s| !s.buildings.is_empty()) {
                        out["demolished"] = json!({
                            "buildings": site.buildings.len(),
                            "displacedHouseholds": site.displaced_households,
                        });
                    }
                    if let Some(before) = &before_crossings {
                        let made: Vec<Value> = world
                            .rail()
                            .crossings()
                            .filter(|t| !before.contains(t))
                            .map(|t| json!([t.x, t.y]))
                            .collect();
                        if !made.is_empty() {
                            out["crossings"] = json!(made);
                        }
                    }
                    "Applied"
                }
                ApplyOutcome::AppliedPartly(reason) => {
                    out["reason"] = json!(format!("{reason:?}"));
                    if let Some(paint) = paint_breakdown(world, &command) {
                        out["paint"] = paint;
                    }
                    "AppliedPartly"
                }
                ApplyOutcome::NotImplemented => "NotImplemented",
                ApplyOutcome::Rejected => "Rejected",
                ApplyOutcome::Denied(reason) => {
                    out["reason"] = json!(format!("{reason:?}"));
                    if reason == DenyReason::NotOwned {
                        out["notOwned"] = not_owned(world, &command);
                    }
                    if reason == DenyReason::Occupied
                        && let Some(site) = &site
                    {
                        out["blockedBy"] = blocked_by(site);
                    }
                    if let Some(near) = crossing_near(world, &command, reason) {
                        out["crossingNear"] = near;
                    }
                    if reason == DenyReason::RailNoRoute {
                        match world.rail().route_block(&command) {
                            Some(RouteBlock::Gaps(gaps)) => {
                                out["railGaps"] = gaps
                                    .iter()
                                    .map(|(a, b)| json!({"from": [a.x, a.y], "to": [b.x, b.y]}))
                                    .collect();
                            }
                            Some(RouteBlock::Turns(turns)) => {
                                out["railTurns"] =
                                    turns.iter().map(|t| json!([t.x, t.y])).collect();
                            }
                            None => {}
                        }
                    }
                    if reason == DenyReason::LineStarvesOther
                        && let Some(line) = world.rail().starved_by_command(&command)
                    {
                        out["starvedLine"] = id_json(line.index, line.generation);
                    }
                    if reason == DenyReason::LineStarvesSelf {
                        let lowered: Vec<Value> = world
                            .rail()
                            .lowered_by_command(&command)
                            .into_iter()
                            .map(|(line, cap, after)| {
                                json!({
                                    "line": id_json(line.index, line.generation),
                                    "cap": cap,
                                    "capAfter": after,
                                })
                            })
                            .collect();
                        out["loweredLines"] = json!(lowered);
                    }
                    if matches!(
                        reason,
                        DenyReason::NoZonableTile | DenyReason::Occupied | DenyReason::ZoneUnchanged
                    )
                        && let Some(paint) = paint_breakdown(world, &command)
                    {
                        out["paint"] = paint;
                    }
                    "Denied"
                }
            };
            out["outcome"] = json!(outcome);
            note_line_changes(&mut out, world, &before_lines);
            note_bus_changes(&mut out, world, &before_buses);
            if isolated
                && outcome == "Applied"
                && let Command::BuildRoad { from, to, .. } = command
            {
                isolated_roads.push((i, from, to));
            }
            out
        })
        .collect();
    let reached = reached_from_original(world, &original_nodes);
    for (i, from, to) in isolated_roads {
        if !is_joined_after(world, &reached, from, to) {
            results[i]["warning"] = json!(ISOLATED_ROAD_WARNING);
        }
    }
    results
}

/// Bulldoze の前の街の控え。適用のあとの街と比べて、何が消えたかを求める。
struct BulldozeSnapshot {
    road_tiles: usize,
    rail_tiles: usize,
    stations: usize,
    facilities: usize,
    buildings: Vec<BuildingId>,
    /// 家のある世帯の、住んでいる建物。
    homes: Vec<BuildingId>,
}

impl BulldozeSnapshot {
    fn take(world: &World) -> Self {
        let p = world.population();
        Self {
            road_tiles: world.network().road_tile_count(),
            rail_tiles: world.rail().rail_tile_count(),
            stations: world.rail().stations().count(),
            facilities: world.facilities().len(),
            buildings: world.buildings().iter().map(|(id, _)| id).collect(),
            homes: p
                .household_ids()
                .filter_map(|h| p.home(h).flatten())
                .collect(),
        }
    }

    /// 取り壊しで消えた道路と線路のマス、施設、駅、建物の数と、家をなくした世帯の数。
    fn removed(&self, world: &World) -> Value {
        let gone = |id: &BuildingId| world.buildings().get(*id).is_none();
        json!({
            "roadTiles": self.road_tiles.saturating_sub(world.network().road_tile_count()),
            "railTiles": self.rail_tiles.saturating_sub(world.rail().rail_tile_count()),
            "stations": self.stations.saturating_sub(world.rail().stations().count()),
            "facilities": self.facilities.saturating_sub(world.facilities().len()),
            "buildings": self.buildings.iter().filter(|id| gone(id)).count(),
            "displacedHouseholds": self.homes.iter().filter(|id| gone(id)).count(),
        })
    }
}

/// 引いたあとの網で、act の前からあったノード（まだ残っているもの）から道路をたどって届くノード。
fn reached_from_original(
    world: &World,
    original_nodes: &std::collections::BTreeSet<NodeId>,
) -> std::collections::BTreeSet<NodeId> {
    let net = world.network();
    let mut reached: std::collections::BTreeSet<NodeId> = original_nodes
        .iter()
        .copied()
        .filter(|id| net.node(*id).is_some())
        .collect();
    loop {
        let before = reached.len();
        for (_, seg) in net.segments() {
            if reached.contains(&seg.a) || reached.contains(&seg.b) {
                reached.insert(seg.a);
                reached.insert(seg.b);
            }
        }
        if reached.len() == before {
            return reached;
        }
    }
}

/// 道路 `from` → `to` が、`reached`（act の前からあった網、高速道路を含む）へ道路をたどって届くか。
/// 同じ配列の道路どうしでだけつながる塊は、届かないので真にならない。
fn is_joined_after(
    world: &World,
    reached: &std::collections::BTreeSet<NodeId>,
    from: TilePos,
    to: TilePos,
) -> bool {
    let net = world.network();
    let Ok(line) = Line::between(from, to) else {
        return true;
    };
    line.tiles().any(|t| {
        net.segments_through(t).into_iter().any(|id| {
            net.segment(id)
                .is_some_and(|seg| reached.contains(&seg.a) || reached.contains(&seg.b))
        })
    })
}

/// BuildRoad の `"join"`（延ばさない指定）を取り除いて返す。省くと true である。BuildRoad 以外には書けない。
fn take_join(value: &Value) -> Result<(Value, bool), String> {
    let mut out = value.clone();
    let Some(join) = out.as_object_mut().and_then(|o| o.remove("join")) else {
        return Ok((out, true));
    };
    if value.get("type").and_then(Value::as_str) != Some("BuildRoad") {
        return Err("join は BuildRoad にだけ書ける".into());
    }
    join.as_bool()
        .map(|b| (out, b))
        .ok_or_else(|| "join は true か false で書く".into())
}

/// 配列の最後になっても、引いた道路が act の前からあった道路につながらなかったときの知らせ。
const ISOLATED_ROAD_WARNING: &str = "既存の道路につながっていない。電気と水道が届かず、区画が建たない（端を既存の道路や高速道路の端に合わせるとつながる）";

/// 道路 `from` → `to` が、引く前の網のどこかにつながるか。道路が 1 本もない網では比べるものがないので真にする。
fn is_joined_to_network(world: &World, from: TilePos, to: TilePos) -> bool {
    let net = world.network();
    if net.segments().count() == 0 {
        return true;
    }
    Line::between(from, to).is_ok_and(|line| line.tiles().any(|t| net.is_joinable(t)))
}

/// `notOwned` に載せるマスとチャンクの数の上限。
const NOT_OWNED_LIST: usize = 16;

/// 施設の敷地のマス。`at` が間口の角で、敷地は道路（`rotation` が指す向き）と反対へ延びる。
/// 中核の敷地の求め方と同じで、テストで置いた施設の範囲と突き合わせている。
fn facility_tiles(kind: ServiceKind, at: TilePos, rotation: u8) -> Vec<TilePos> {
    let (tx, ty) = [(0, -1), (1, 0), (0, 1), (-1, 0)][usize::from(rotation & 3)];
    let (along, back) = ((-ty, tx), (-tx, -ty));
    let (w, k) = kind.size();
    let (w, k) = (w as i64, k as i64);
    (0..k)
        .flat_map(|j| {
            (0..w).map(move |i| {
                TilePos::new(
                    at.x + along.0 * i + back.0 * j,
                    at.y + along.1 * i + back.1 * j,
                )
            })
        })
        .collect()
}

/// `NotOwned` で断られたコマンドが通ろうとした、買っていない土地のマス。
/// 断られても土地の持ち主は変わらないので、断られたあとの街で調べてよい。
fn not_owned(world: &World, command: &Command) -> Value {
    let tiles: Vec<TilePos> = if let Command::BuildRoad { from, to, .. }
    | Command::BuildRail { from, to }
    | Command::BuildElevatedRail { from, to } = command
    {
        Line::between(*from, *to)
            .map(|line| line.tiles().collect())
            .unwrap_or_default()
    } else if let Command::PlaceBuilding { kind, at, rotation } = command {
        facility_tiles(*kind, *at, *rotation)
    } else {
        Vec::new()
    };
    let missing: Vec<TilePos> = tiles
        .into_iter()
        .filter(|t| t.chunk().is_none_or(|c| !world.is_owned(c)))
        .collect();
    let mut coords: Vec<ChunkCoord> = missing.iter().filter_map(|t| t.chunk()).collect();
    coords.sort_unstable_by_key(|c| (c.cx, c.cy));
    coords.dedup();
    // いま買えるもの（買った土地と辺で接する）と、手前を買わないと買えないもの。
    let (buyable, later): (Vec<ChunkCoord>, Vec<ChunkCoord>) =
        coords.into_iter().partition(|c| world.can_buy_chunk(*c));
    let list = |v: Vec<ChunkCoord>| -> Vec<[i64; 2]> {
        v.into_iter()
            .take(NOT_OWNED_LIST)
            .map(|c| [i64::from(c.cx), i64::from(c.cy)])
            .collect()
    };
    json!({
        "count": missing.len(),
        "tiles": missing.iter().take(NOT_OWNED_LIST).map(|t| json!([t.x, t.y])).collect::<Vec<_>>(),
        "chunks": list(buyable),
        "chunksNotAdjacent": list(later),
    })
}

/// `Occupied` で断られた施設の敷地で、当たったものの種類ごとのマス。
fn blocked_by(site: &SitePreview) -> Value {
    let mut by_kind = std::collections::BTreeMap::<SiteBlock, Vec<TilePos>>::new();
    for (t, block) in &site.blocked {
        by_kind.entry(*block).or_default().push(*t);
    }
    by_kind
        .into_iter()
        .map(|(block, tiles)| {
            let kind = match block {
                SiteBlock::NotOwned => "notOwned",
                SiteBlock::Water => "water",
                SiteBlock::Road => "road",
                SiteBlock::Rail => "rail",
                SiteBlock::Crossing => "crossing",
                SiteBlock::Facility => "facility",
                SiteBlock::Station => "station",
                SiteBlock::Viaduct => "viaduct",
            };
            json!({
                "kind": kind,
                "count": tiles.len(),
                "tiles": tiles.iter().take(NOT_OWNED_LIST).map(|t| json!([t.x, t.y])).collect::<Vec<_>>(),
            })
        })
        .collect()
}

/// `CrossingNearJunction` と `CrossingTooClose` で断られたコマンドの、踏切になるはずだったマスと、近い交差点（曲がり角）か踏切のマス。
/// 断られても街は変わらないので、断られたあとの街で調べてよい。中核の `DenyReason` は変えず、中核の読み取り用の関数で求める。
fn crossing_near(world: &World, command: &Command, reason: DenyReason) -> Option<Value> {
    let kind = match reason {
        DenyReason::CrossingNearJunction => "junction",
        DenyReason::CrossingTooClose => "crossing",
        _ => return None,
    };
    let d = world
        .crossing_denial(command)
        .filter(|d| d.reason == reason)?;
    let (crossing, near) = (d.crossing?, d.near?);
    Some(json!({
        "crossing": [crossing.x, crossing.y],
        "near": [near.x, near.y],
        "nearKind": kind,
    }))
}

/// `PaintZone` で区画を塗ったあとの、長方形のマスの内訳。塗ったあとの街で調べる。
/// 塗る種類が `null`（消す）のコマンドと、`PaintZone` 以外は `None` を返す。
///
/// `painted` はその区画が載っているマスの数（もとから載っていたマスを含む）で、`unpainted` は載っていないマスを理由ごとに数える。
/// 道路、線路、踏切のマスは、どちらにも数えない。
/// 理由は上から順に当てはめ、最初に当たったものに数える。中核の `DenyReason` は増やさず、買った土地や道路、建物と照らして求める。
fn paint_breakdown(world: &World, command: &Command) -> Option<Value> {
    let Command::PaintZone {
        area,
        zone: Some(zone),
    } = command
    else {
        return None;
    };
    let near = chizu_core::zone::near_road(world.network(), *area);
    let mut painted = 0_u64;
    let (mut not_owned, mut water, mut building, mut beyond_depth, mut not_fronted) =
        (0_u64, 0_u64, 0_u64, 0_u64, 0_u64);
    for (i, t) in chizu_core::zone::tiles_of(*area).enumerate() {
        if world.zone_at(t) == Some(*zone) {
            painted += 1;
            continue;
        }
        let chunk = t.chunk().and_then(|c| world.chunk(c)).filter(|c| c.owned());
        let Some(chunk) = chunk else {
            not_owned += 1;
            continue;
        };
        let (lx, ly) = t.local();
        let use_ = chunk
            .layer(chizu_core::Layer::Ground)
            .map(|l| l.occupancy[chizu_core::tile::local_index(lx, ly)]);
        if chunk.terrain().is_water(lx, ly) {
            water += 1;
        } else if matches!(
            use_,
            Some(
                chizu_core::TileUse::Road
                    | chizu_core::TileUse::Rail
                    | chizu_core::TileUse::Crossing
                    | chizu_core::TileUse::Viaduct
            )
        ) {
            // 道路、線路、踏切、高架の下のマスは区画を載せる所ではないので、塗れなかったマスに数えない。
        } else if matches!(
            use_,
            Some(
                chizu_core::TileUse::Building
                    | chizu_core::TileUse::Facility
                    | chizu_core::TileUse::Station
            )
        ) {
            building += 1;
        } else if !near[i] {
            beyond_depth += 1;
        } else {
            not_fronted += 1;
        }
    }
    let total = not_owned + water + building + beyond_depth + not_fronted;
    Some(json!({
        "painted": painted,
        "unpainted": {
            "total": total,
            "beyondDepth": beyond_depth,
            "notOwned": not_owned,
            "water": water,
            "building": building,
            "notFronted": not_fronted,
        },
    }))
}

fn read_commands(path: &str) -> Result<Vec<Value>, String> {
    let text = if path == "-" {
        std::io::read_to_string(std::io::stdin()).map_err(|e| format!("標準入力を読めない: {e}"))?
    } else {
        std::fs::read_to_string(path).map_err(|e| format!("{path} を読めない: {e}"))?
    };
    match serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))? {
        Value::Array(items) => Ok(items),
        one => Ok(vec![one]),
    }
}

fn by_zone<T: Into<Value>>(f: impl Fn(ZoneKind) -> T) -> Value {
    let map: Map<String, Value> = ZoneKind::ALL
        .into_iter()
        .map(|z| (format!("{z:?}"), f(z).into()))
        .collect();
    Value::Object(map)
}

/// 区画の種類ごとの需要。住宅は、低密度（`ResidentialLow`）と高密度（`ResidentialHigh`）に分けた需要も添える。
fn zone_demands(stats: &CityStats) -> Value {
    let demand = demand(stats);
    let mut out = by_zone(|z| demand[z.index()]);
    out["ResidentialLow"] = json!(zone_demand(stats, Zone::ResidentialLow));
    out["ResidentialHigh"] = json!(zone_demand(stats, Zone::Residential));
    out
}

/// 塗る区画（[`Zone`]）ごとの値。住宅は高密度が `Residential`、低密度が `ResidentialLow` である。
fn by_paint_zone<T: Into<Value>>(f: impl Fn(Zone) -> T) -> Value {
    let map: Map<String, Value> = Zone::ALL
        .into_iter()
        .map(|z| (format!("{z:?}"), f(z).into()))
        .collect();
    Value::Object(map)
}

/// 住む人の幸福度が足りないために、次の段階に上がれない住宅の数。
fn held_by_happiness(world: &World) -> usize {
    let happiness = world.happiness_by_home(|_| true);
    world
        .buildings()
        .iter()
        .filter(|(id, b)| {
            let now = happiness.get(id.slot()).copied().flatten();
            matches!((now, b.next_level_happiness()), (Some(h), Some(need)) if h < need)
        })
        .count()
}

/// 住宅の密度ごとの、建物の数、世帯の数の上限、住んでいる世帯の数。
fn residential_by_density(world: &World) -> Value {
    let p = world.population();
    let mut housed = BTreeMap::<BuildingId, u64>::new();
    for h in p.household_ids() {
        if let Some(home) = p.home(h).flatten() {
            *housed.entry(home).or_insert(0) += 1;
        }
    }
    let of = |zone: Zone| {
        let (mut count, mut households, mut living) = (0_u64, 0_u64, 0_u64);
        for (id, b) in world.buildings().iter() {
            if b.zone == zone {
                count += 1;
                households += b.households();
                living += housed.get(&id).copied().unwrap_or(0);
            }
        }
        json!({"buildings": count, "households": households, "housedHouseholds": living})
    };
    json!({"high": of(Zone::Residential), "low": of(Zone::ResidentialLow)})
}

/// 塗る区画ごとの、塗ったマスの数と、そのうち建物の建っていない空きマスの数。
fn zone_tiles(world: &World) -> Value {
    let mut painted = [0_u64; Zone::ALL.len()];
    let mut empty = [0_u64; Zone::ALL.len()];
    for c in world.chunks() {
        let Some(tiles) = c.layer(Layer::Ground) else {
            continue;
        };
        for (z, u) in tiles.zone.iter().zip(&tiles.occupancy) {
            if let Some(z) = z {
                let i = usize::from(*z as u8 - 1);
                painted[i] += 1;
                empty[i] += u64::from(*u == TileUse::Empty);
            }
        }
    }
    by_paint_zone(|z| {
        let i = usize::from(z as u8 - 1);
        json!({"painted": painted[i], "empty": empty[i]})
    })
}

/// 職場を持つ区画だけの、雇える割合（‰）。住宅は職場を持たないので出さない。
fn jobs_kept_by_zone(tax_permille: &[u16; 4]) -> Value {
    let map: Map<String, Value> = ZoneKind::ALL
        .into_iter()
        .filter(|z| *z != ZoneKind::Residential)
        .map(|z| {
            (
                format!("{z:?}"),
                jobs_kept_permille(tax_permille[z.index()]).into(),
            )
        })
        .collect();
    Value::Object(map)
}

fn by_service<T: Into<Value>>(f: impl Fn(ServiceKind) -> T) -> Value {
    let map: Map<String, Value> = ServiceKind::ALL
        .into_iter()
        .map(|k| (format!("{k:?}"), f(k).into()))
        .collect();
    Value::Object(map)
}

/// 画面の時計と同じ書き方。日は 1 から数える。
fn clock_text(time: GameTime) -> String {
    format!(
        "{} 日目 {:02}:{:02}",
        time.day + 1,
        time.hour(),
        time.minute()
    )
}

/// 車の台数。`before` の時点から車線の同じ位置にいる車を止まっている車と数え、路肩で待つ車は別に数える。
fn cars(world: &World, before: &CarSample) -> Value {
    let now = world.car_sample();
    let stopped = now.stopped_on_road_since(before);
    let waiting = now.waiting_at_curb();
    json!({
        "total": now.len(),
        "moving": now.len() - stopped - waiting,
        "stopped": stopped,
        "queued": now.queued_on_road(),
        "waitingAtCurb": waiting,
        "curbWaits": rank_curb_waits(
            world
                .curb_waits(CURB_WAIT_LONG_TICKS)
                .into_iter()
                .map(|w| CurbWaitRow {
                    at: (w.at.x.0, w.at.y.0),
                    buildings: w
                        .buildings
                        .iter()
                        .filter_map(|id| {
                            let b = world.buildings().get(*id)?;
                            Some(CurbBuilding {
                                at: (b.area.min.x, b.area.min.y),
                                zone: b.zone,
                                level: b.level,
                            })
                        })
                        .collect(),
                    waiting: w.waiting,
                    long: w.long,
                })
                .collect(),
        ),
        "stoppedAfterTicks": STOPPED_TICKS,
    })
}

/// observe の `traffic.deliveries.slowest` に出す建物の数の上限。
const DELIVERY_SITES: usize = 10;

/// observe の `traffic.cars.curbWaits` に出す点の数の上限。
const CURB_WAIT_LIMIT: usize = 10;

/// `curbWaits` で「待ちが長い」とみなす tick 数。
const CURB_WAIT_LONG_TICKS: u32 = 100;

/// 車線に出るのを待つ車を、待っている点ごとに数えた 1 行。
struct CurbWaitRow {
    /// 待っている点のワールド座標（mm）。
    at: (i64, i64),
    /// その点を出入口か出入りの位置にする建物。
    buildings: Vec<CurbBuilding>,
    waiting: u32,
    long: u32,
}

struct CurbBuilding {
    /// 建物が占めるマスのうち、座標が最小のマス。
    at: (i64, i64),
    zone: Zone,
    level: u8,
}

/// 待っている台数の多い順に、同じなら点の位置（x、y の順）で並べ、上位だけを JSON にする。
/// 点の `at` は、マスの座標にして出す（点は道路の中心線の上にある）。
fn rank_curb_waits(mut rows: Vec<CurbWaitRow>) -> Vec<Value> {
    rows.sort_by(|a, b| b.waiting.cmp(&a.waiting).then(a.at.cmp(&b.at)));
    rows.into_iter()
        .take(CURB_WAIT_LIMIT)
        .map(|r| {
            let buildings: Vec<Value> = r
                .buildings
                .iter()
                .map(|b| {
                    json!({
                        "at": [b.at.0, b.at.1],
                        "zone": format!("{:?}", b.zone),
                        "level": b.level,
                    })
                })
                .collect();
            json!({
                "at": [r.at.0.div_euclid(TILE_MM), r.at.1.div_euclid(TILE_MM)],
                "buildings": buildings,
                "waiting": r.waiting,
                "long": r.long,
            })
        })
        .collect()
}

/// 1 日ぶんの移動の結果。
fn day_traffic(d: Option<DayTraffic>) -> Value {
    let Some(d) = d else {
        return Value::Null;
    };
    // 中核に欄が足されたらここで止まり、observe に出すかを決められるよう、`..` なしで分解する。
    let DayTraffic {
        day,
        arrived,
        abandoned,
        no_route,
        travel_ticks,
        walked,
        drove,
        rode,
        bused,
        to_work,
        to_errand,
    } = d;
    let avg = (arrived > 0).then_some(travel_ticks as f64 / arrived as f64);
    json!({
        "day": day + 1,
        "arrived": arrived,
        "abandoned": abandoned,
        "noRoute": no_route,
        "byMode": {"walk": walked, "car": drove, "rail": rode, "bus": bused},
        "byPurpose": {
            "toWork": to_work,
            "errand": to_errand,
            "back": arrived.saturating_sub(to_work + to_errand),
        },
        "avgTravelTicks": avg.map(|t| (t * 10.0).round() / 10.0),
        // 1 tick は 12 秒である。
        "avgTravelMinutes": avg.map(|t| (t * 12.0 / 60.0 * 10.0).round() / 10.0),
    })
}

/// observe の `traffic.walkers.crowds` に出す所の数の上限。
const CROWD_LIMIT: usize = 10;

/// 待っている人の多い順に、同じなら位置（x、y の順）で並べ、上位だけを JSON にする。
fn rank_crowds(crowds: &BTreeMap<TilePos, u32>) -> Vec<Value> {
    let mut rows: Vec<_> = crowds.iter().map(|(t, n)| (*n, t.x, t.y)).collect();
    rows.sort_by_key(|(n, x, y)| (std::cmp::Reverse(*n), *x, *y));
    rows.into_iter()
        .take(CROWD_LIMIT)
        .map(|(n, x, y)| json!({"at": [x, y], "people": n}))
        .collect()
}

/// 直近 24 時間に通った車の多い道路の区間を並べる数の上限。
const BUSY_ROAD_LIMIT: usize = 10;

fn busiest_roads(world: &World) -> Vec<Value> {
    let net = world.network();
    let mut roads: Vec<_> = net
        .segments()
        .filter_map(|(id, _)| {
            let hours = world.road_hours(id)?;
            let (peak, cars) = chizu_core::peak_hour(&hours)?;
            let day: u64 = hours.cars.iter().sum();
            Some((std::cmp::Reverse(day), id, peak, cars, hours.busy[peak]))
        })
        .collect();
    roads.sort_unstable();
    roads
        .into_iter()
        .take(BUSY_ROAD_LIMIT)
        .filter_map(|(day, id, peak, cars, busy)| {
            let line = net.segment_line(id)?;
            Some(json!({
                "from": [line.start.x, line.start.y],
                "to": [line.end().x, line.end().y],
                "cars24h": day.0,
                "peakHour": peak,
                "peakCars": cars,
                "peakPermille": busy,
            }))
        })
        .collect()
}

fn traffic(world: &World, before: &CarSample) -> Value {
    let Traffic { today, yesterday } = world.traffic();
    let (mut crosswalks, mut midblock) = (0, 0);
    for (_, t) in world.trips().iter() {
        match t.crossing() {
            Some(true) => midblock += 1,
            Some(false) => crosswalks += 1,
            None => {}
        }
    }
    let crowds = world.walker_crowds();
    let Rescues {
        passed_stuck,
        teleported,
        walked_instead,
    } = world.trips().rescues();
    let trucks = world.trucks();
    let vans = world.vans();
    let school = world.school_cars();
    let places = world.citizen_places();
    json!({
        "cars": cars(world, before),
        "busiestRoads": busiest_roads(world),
        "rescues": {
            "teleported": teleported,
            "walkedInstead": walked_instead,
            "passedStuck": passed_stuck,
        },
        "deliveries": deliveries(world),
        "trucks": {"driving": trucks.driving, "unloading": trucks.unloading},
        "vans": {"driving": vans.driving, "stopped": vans.stopped},
        "schoolCars": {"driving": school.driving, "stopped": school.stopped},
        "walkers": {
            "atCrosswalks": crosswalks,
            "midblock": midblock,
            "waiting": crowds.values().map(|n| u64::from(*n)).sum::<u64>(),
            "crowds": rank_crowds(&crowds),
        },
        "trips": {
            // 住民の側から数える。トラック、宅配の車、通学の移動は、住民の予定とつながないので入らない。
            "inProgress": places.walking + places.driving + places.riding,
            "today": day_traffic(Some(today)),
            "yesterday": day_traffic(yesterday),
        },
    })
}

fn citizen_places(p: CitizenPlaces) -> Value {
    let CitizenPlaces {
        at_home,
        at_work,
        at_errand,
        walking,
        driving,
        riding,
        homeless,
    } = p;
    json!({
        "atHome": at_home,
        "atWork": at_work,
        "atErrand": at_errand,
        "walking": walking,
        "driving": driving,
        "riding": riding,
        "homeless": homeless,
    })
}

fn commute(c: CommuteDistances, t: CommuteTimes) -> Value {
    let CommuteDistances {
        commuters,
        median_m,
        under_500m,
        under_1km,
        from_1km,
    } = c;
    let CommuteTimes {
        commuters: timed,
        measured,
        median_seconds,
        p90_seconds,
        over_full,
    } = t;
    // 1 tick は移動の 1 秒で、時計の 12 秒である。
    let minutes = |s: Option<u64>| s.map(|s| s * 12 / 60);
    json!({
        "commuters": commuters,
        "medianMeters": median_m,
        "under500m": under_500m,
        "from500mTo1km": under_1km,
        "from1km": from_1km,
        "time": {
            "commuters": timed,
            "measured": measured,
            "medianMinutes": minutes(median_seconds),
            "p90Minutes": minutes(p90_seconds),
            "overHour": over_full,
        },
    })
}

fn happiness_parts(h: HappinessParts) -> Value {
    let HappinessParts {
        commute,
        services,
        parking,
        wealth,
        environment,
        public,
    } = h;
    json!({
        "commute": commute,
        "services": services,
        "parking": parking,
        "wealth": wealth,
        "environment": environment,
        "public": public,
    })
}

/// 幸福度が満点から下がっている理由。当てはまる住民のいない理由も、0 のまま出す（増減を比べられるようにするため）。
/// 家のある住民がいなければ `null` で、住民のいない街の 0 とは比べない。
fn happiness_causes(causes: &HappinessCauses) -> Value {
    if causes.housed == 0 {
        return Value::Null;
    }
    HappinessCause::ALL
        .into_iter()
        .map(|c| {
            let CauseEffect { centi, citizens } = causes.of(c);
            let value = json!({"happiness": -centi as f64 / 100.0, "citizens": citizens});
            (c.name().to_owned(), value)
        })
        .collect::<Map<_, _>>()
        .into()
}

/// 公共サービスの種類ごとの、求められ方と、施設ごとの受け持ち。
fn public_services(world: &World) -> Value {
    let one = |s: PublicService| {
        let PublicSummary {
            need,
            citizens,
            served,
            capacity,
            quality,
        } = world.public_summary(s);
        let sites: Vec<Value> = world
            .public_loads(s)
            .into_iter()
            .map(|(i, served)| {
                let f = &world.facilities()[i];
                let p = f.kind.public().expect("公共サービスの施設でない");
                json!({
                    "kind": format!("{:?}", f.kind),
                    "at": [f.area.min.x, f.area.min.y],
                    "served": served,
                    "capacity": p.capacity,
                    "reach": p.reach,
                })
            })
            .collect();
        json!({
            "need": need,
            "quality": quality,
            "citizens": citizens,
            "served": served,
            "capacity": capacity,
            "sites": sites,
        })
    };
    let map: Map<String, Value> = PublicService::ALL
        .into_iter()
        .map(|s| {
            let name = match s {
                PublicService::Health => "health",
                PublicService::Garbage => "garbage",
                PublicService::Education => "education",
                PublicService::Fire => "fire",
                PublicService::Police => "police",
            };
            (name.to_owned(), one(s))
        })
        .collect();
    Value::Object(map)
}

/// observe の `environment.worstHomes` に並べる住宅の数の上限。
const WORST_HOMES: usize = 10;

/// 家のまわりの騒音、汚染、公園の緑。平均は世帯ごとに数える。
fn environment(world: &World) -> Value {
    let reading_json = |r: Reading| {
        json!({
            "score": r.score(),
            "noise": r.noise,
            "pollution": r.pollution,
            "green": r.green,
        })
    };
    let mut households = std::collections::BTreeMap::<BuildingId, u64>::new();
    let p = world.population();
    for home in p.household_ids().filter_map(|h| p.home(h).flatten()) {
        *households.entry(home).or_default() += 1;
    }
    let mut sums = [0_u64; 4];
    let mut homes = Vec::new();
    for (id, n) in &households {
        let Some(b) = world.buildings().get(*id) else {
            continue;
        };
        let r = world.environment().at(b.front);
        for (sum, v) in sums
            .iter_mut()
            .zip([r.score(), r.noise, r.pollution, r.green])
        {
            *sum += u64::from(v) * n;
        }
        homes.push((r.score(), b.area.min.x, b.area.min.y, *n, r));
    }
    homes.sort_by_key(|&(score, x, y, ..)| (score, x, y));
    let total: u64 = homes.iter().map(|h| h.3).sum();
    let average = (total > 0).then(|| {
        let [score, noise, pollution, green] = sums.map(|s| s / total);
        json!({"score": score, "noise": noise, "pollution": pollution, "green": green})
    });
    let worst: Vec<Value> = homes
        .iter()
        .take(WORST_HOMES)
        .map(|&(_, x, y, n, r)| {
            let mut v = reading_json(r);
            v["at"] = json!([x, y]);
            v["households"] = json!(n);
            v
        })
        .collect();
    let visitors = world.park_visitors();
    json!({
        "average": average,
        "worstHomes": worst,
        "land": land_value_json(world),
        "parkVisitors": {
            "now": visitors.values().sum::<u64>(),
            "busiest": visitors.values().max().unwrap_or(&0),
            "parksInUse": visitors.len(),
        },
    })
}

/// 買った土地と、枠を増やす節目と目標。
fn land_json(world: &World) -> Value {
    let owned: Vec<Value> = world
        .chunks()
        .filter(|c| c.owned())
        .map(|c| json!([c.coord().cx, c.coord().cy]))
        .collect();
    // 買ったチャンクをすべて含む、マスの長方形。map の範囲を決める目安にする。
    let side = CHUNK_SIDE as i64;
    let owned_bounds = world
        .chunks()
        .filter(|c| c.owned())
        .map(|c| c.coord().origin())
        .fold(None, |b: Option<[i64; 4]>, o| {
            let [x0, y0, x1, y1] = b.unwrap_or([o.x, o.y, o.x + side - 1, o.y + side - 1]);
            Some([
                x0.min(o.x),
                y0.min(o.y),
                x1.max(o.x + side - 1),
                y1.max(o.y + side - 1),
            ])
        })
        .map(|[x0, y0, x1, y1]| json!([[x0, y0], [x1, y1]]));
    json!({
        "chunkSide": CHUNK_SIDE,
        "ownedChunks": owned,
        "ownedBounds": owned_bounds,
        "nextChunkPrice": world.next_chunk_price().0,
        "chunkSlots": world.chunk_slots(),
        "goals": goals_json(world),
        "milestone": world.milestone(),
        "nextMilestone": {
            "population": milestone_population(world.milestone() + 1),
            "reward": milestone_rewards(world.milestone() + 1) - milestone_rewards(world.milestone()),
        },
    })
}

/// 街の目標の様子。
fn goals_json(world: &World) -> Value {
    world
        .goals()
        .iter()
        .map(|g| {
            let next = g.next.map(|n| {
                json!({
                    "grade": n.grade,
                    "population": n.goal.population,
                    "value": n.goal.value,
                    "reward": n.reward.0,
                    "slots": n.slots,
                    "heldHours": n.held,
                })
            });
            let name = match g.field {
                GoalField::Commute => "commute",
                GoalField::Environment => "environment",
                GoalField::Public => "public",
                GoalField::Transit => "transit",
            };
            let v = json!({"grade": g.grade, "value": g.value, "next": next});
            (name.to_owned(), v)
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

fn migration(m: MigrationOutlook, totals: MigrationTotals) -> Value {
    let MigrationOutlook {
        wanting_households,
        vacant_homes,
        homeless_households,
        homeless_citizens,
        blocked_households,
        newcomer_happiness,
        newcomer_savings,
        newcomer_commute,
        newcomer_parking,
        newcomer_environment,
        newcomer_rent,
        newcomer_public,
    } = m;
    // 中核に欄が足されたらここで止まり、observe に出すかを決められるよう、`..` なしで分解する。
    let MigrationTotals {
        arrived_households,
        arrived_citizens,
        left_unhappy_households,
        left_unhappy_citizens,
        left_homeless_households,
        left_homeless_citizens,
        born,
        died,
        formed_households,
        ended_households,
        left_orphans,
    } = totals;
    json!({
        "arrivedHouseholds": arrived_households,
        "arrivedCitizens": arrived_citizens,
        "leftHouseholds": left_unhappy_households + left_homeless_households,
        "leftCitizens": left_unhappy_citizens + left_homeless_citizens + left_orphans,
        "leftUnhappyHouseholds": left_unhappy_households,
        "leftUnhappyCitizens": left_unhappy_citizens,
        "leftHomelessHouseholds": left_homeless_households,
        "leftHomelessCitizens": left_homeless_citizens,
        "born": born,
        "died": died,
        "formedHouseholds": formed_households,
        "endedHouseholds": ended_households,
        "leftOrphans": left_orphans,
        "wantingHouseholds": wanting_households,
        "vacantHomes": vacant_homes,
        "homelessHouseholds": homeless_households,
        "homelessCitizens": homeless_citizens,
        "blockedHouseholds": blocked_households,
        "newcomerHappiness": newcomer_happiness,
        "newcomerSavings": newcomer_savings.0,
        "newcomerCommute": newcomer_commute,
        "newcomerParking": newcomer_parking,
        "newcomerEnvironment": newcomer_environment,
        "newcomerRent": newcomer_rent,
        "newcomerPublic": newcomer_public,
    })
}

/// 建物の駐車場の埋まり具合。区画の種類ごとの台数と停めてある台数、満車の駐車場の数と、
/// いま近くのほかの建物の駐車場へ回されている車の数。
fn parking(world: &World) -> Value {
    #[derive(Default)]
    struct Zone {
        spaces: u64,
        surface: u64,
        indoor: u64,
        parked: u64,
        reserved: u64,
        full: u64,
    }
    let mut zones: [Zone; 4] = Default::default();
    for (id, b) in world.buildings().iter() {
        let layout = b.parking_layout(world.seed());
        let lot = world.trips().lot(id);
        let z = &mut zones[b.zone.kind().index()];
        let used = u64::from(lot.parked) + u64::from(lot.reserved);
        z.spaces += layout.total();
        z.surface += layout.surface;
        z.indoor += layout.indoor;
        z.parked += u64::from(lot.parked);
        z.reserved += u64::from(lot.reserved);
        z.full += u64::from(layout.total() > 0 && used >= layout.total());
    }
    let day = world.tick().0 / TICKS_PER_DAY;
    let shortages = rank_shortages(
        world
            .trips()
            .lot_misses(day)
            .filter_map(|(id, m)| {
                let b = world.buildings().get(id)?;
                let lot = world.trips().lot(id);
                Some(ShortageRow {
                    at: (b.area.min.x, b.area.min.y),
                    zone: b.zone,
                    level: b.level,
                    spaces: b.parking_spaces(world.seed()),
                    parked: lot.parked,
                    reserved: lot.reserved,
                    today: m.today,
                    yesterday: m.yesterday,
                })
            })
            .collect(),
    );
    // 中核に欄が足されたらここで止まり、observe に出すかを決められるよう、`..` なしで分解する。
    let tally @ ParkingTally {
        drives: _,
        parked_elsewhere: _,
        lots_full: _,
        no_car: _,
        no_car_in_use: _,
        no_car_parked_away: _,
        no_car_at_home: _,
        no_car_other: _,
        no_place: _,
    } = world.trips().parking_tally();
    // 車を持てない世帯は、家のある、車を持つ世帯のうち枠のない世帯で、理由は共同の駐車場を借りる決まりを読み取りだけで回して求める。
    let carless = world.carless_households();
    let not_owning = world
        .population()
        .household_ids()
        .filter(|h| {
            let home = world.population().home(*h).flatten();
            home.is_some_and(|b| world.buildings().get(b).is_some())
                && world.car_places().get(*h).is_none()
                && !world.owns_car(*h)
        })
        .count();
    let mut reasons = [0_u64; CarlessReason::ALL.len()];
    for c in &carless {
        reasons[c.reason.index()] += 1;
    }
    let with_home_place = world
        .car_places()
        .iter()
        .filter(|(_, place)| *place == CarPlace::Home)
        .count();
    let with_shared_place = world
        .car_places()
        .iter()
        .filter(|(_, place)| matches!(place, CarPlace::Shared(_)))
        .count();
    let redirected = world
        .trips()
        .iter()
        .filter(|(id, t)| {
            // 借りた枠に停める車が家に帰る車かを、運転する人の世帯の家から求める。
            let home = world
                .trips()
                .commuter(*id)
                .and_then(|c| world.population().home(c.household))
                .flatten();
            t.parks_elsewhere(world.network(), world.buildings(), world.facilities(), home)
        })
        .count();
    json!({
        "byZone": by_zone(|k| {
            let z = &zones[k.index()];
            json!({
                "spaces": z.spaces,
                "surface": z.surface,
                "indoor": z.indoor,
                "parked": z.parked,
                "reserved": z.reserved,
                "occupiedPermille": (z.spaces > 0).then(|| (z.parked + z.reserved) * 1000 / z.spaces),
                "parkedPermille": (z.spaces > 0).then(|| z.parked * 1000 / z.spaces),
                "fullLots": z.full,
            })
        }),
        "shortages": shortages,
        "redirectedCars": redirected,
        "drives": tally.drives,
        "parkedElsewhere": tally.parked_elsewhere,
        "lotsFull": tally.lots_full,
        "noCar": tally.no_car,
        "noCarBreakdown": {
            "inUse": tally.no_car_in_use,
            "parkedAway": tally.no_car_parked_away,
            "carAtHome": tally.no_car_at_home,
            "other": tally.no_car_other,
        },
        "noPlace": tally.no_place,
        "fee": world.parking_fee(),
        "households": {
            "home": with_home_place,
            "shared": with_shared_place,
            "none": carless.len(),
            "notOwning": not_owning,
            "noneReasons": {
                "noLotInRange": reasons[CarlessReason::NoLotInRange.index()],
                "full": reasons[CarlessReason::Full.index()],
                "feeTooHigh": reasons[CarlessReason::FeeTooHigh.index()],
                "waiting": reasons[CarlessReason::Waiting.index()],
                "lotNotOnRoad": reasons[CarlessReason::LotNotOnRoad.index()],
            },
        },
        "carlessAreas": carless_areas_json(&carless),
        "lotsNotOnRoad": lots_not_on_road(world),
        "sharedLots": shared_lots(world),
    })
}

/// observe の `parking.carlessAreas` に出す区切りの数の上限。
const CARLESS_AREA_LIMIT: usize = 10;

/// observe の `parking.carlessAreas`。車を持てない世帯を 8×8 マスの区切りで数え、多い順に上位だけを出す。
fn carless_areas_json(carless: &[Carless]) -> Vec<Value> {
    carless_areas(carless, CARLESS_AREA_LIMIT)
        .into_iter()
        .map(|a| {
            let c = a.center();
            json!({
                "at": [a.min.x, a.min.y],
                "center": [c.x, c.y],
                "households": a.households,
                "reasons": {
                    "noLotInRange": a.by_reason[CarlessReason::NoLotInRange.index()],
                    "full": a.by_reason[CarlessReason::Full.index()],
                    "feeTooHigh": a.by_reason[CarlessReason::FeeTooHigh.index()],
                    "waiting": a.by_reason[CarlessReason::Waiting.index()],
                    "lotNotOnRoad": a.by_reason[CarlessReason::LotNotOnRoad.index()],
                },
            })
        })
        .collect()
}

/// observe の `parking.lotsNotOnRoad`。前の道路がなくなり、道路に面していない共同の駐車場の数と場所。
/// 世帯の理由（`noneReasons`）は、範囲の中に貸せる駐車場があるとそちらを先に選ぶので、これは別に数える。
fn lots_not_on_road(world: &World) -> Value {
    let lots: Vec<Value> = world
        .facilities()
        .iter()
        .filter(|f| f.kind.is_parking() && f.entrance.is_none())
        .map(|f| {
            let c = f.area.min;
            json!({
                "at": [c.x, c.y],
                "kind": format!("{:?}", f.kind),
                "spaces": f.kind.parking_spaces(),
            })
        })
        .collect();
    json!({"count": lots.len(), "lots": lots})
}

/// observe の `parking.sharedLots`。共同の駐車場を置いた順に並べる。
fn shared_lots(world: &World) -> Vec<Value> {
    world
        .facilities()
        .iter()
        .filter(|f| f.kind.is_parking())
        .map(|f| {
            let c = f.area.min;
            let SharedLot {
                rented,
                rented_parked,
                visitors,
            } = world.trips().shared_lot(c);
            json!({
                "at": [c.x, c.y],
                "kind": format!("{:?}", f.kind),
                "spaces": f.kind.parking_spaces(),
                "fee": world.lot_fees().of(c),
                "ownFee": world.lot_fees().own(c),
                "rented": rented,
                "parked": u64::from(rented_parked) + u64::from(visitors.parked),
                "rentedParked": rented_parked,
                "visitorParked": visitors.parked,
                "visitorReserved": visitors.reserved,
            })
        })
        .collect()
}

/// observe の `parking.shortages` に出す建物の数の上限。
const SHORTAGE_LIMIT: usize = 10;

/// 駐車場で困った車が行き先にした建物 1 つ。
struct ShortageRow {
    /// 建物が占めるマスのうち、座標が最小のマス。
    at: (i64, i64),
    zone: Zone,
    level: u8,
    spaces: u64,
    parked: u32,
    reserved: u32,
    today: LotMisses,
    yesterday: LotMisses,
}

impl ShortageRow {
    /// 満車で車をやめた数の、今日と前の日の和。
    fn full(&self) -> u32 {
        DailyLotMisses {
            today: self.today,
            yesterday: self.yesterday,
        }
        .lots_full()
    }
}

/// 満車で車をやめた数（今日と前の日の和）の多い順に、同じなら位置（x、y の順）で並べ、上位だけを JSON にする。
/// 満車で車をやめたことのない建物は出さない。
fn rank_shortages(mut rows: Vec<ShortageRow>) -> Vec<Value> {
    rows.retain(|r| r.full() > 0);
    rows.sort_by(|a, b| b.full().cmp(&a.full()).then(a.at.cmp(&b.at)));
    let misses =
        |m: LotMisses| json!({"lotsFull": m.lots_full, "parkedElsewhere": m.parked_elsewhere});
    rows.into_iter()
        .take(SHORTAGE_LIMIT)
        .map(|r| {
            json!({
                "at": [r.at.0, r.at.1],
                "zone": format!("{:?}", r.zone),
                "level": r.level,
                "spaces": r.spaces,
                "parked": r.parked,
                "reserved": r.reserved,
                "today": misses(r.today),
                "yesterday": misses(r.yesterday),
            })
        })
        .collect()
}

/// 区画の種類ごとの止まっている間口の数に、止まっている道路網の一覧 `stalledAt` を添える。
fn growth_json(
    growth: &[GrowthBlock; 4],
    stalled: &[StalledNetwork],
    no_free_lot: &[bool; 4],
) -> Value {
    let mut out = by_zone(|z| {
        let g = growth[z.index()];
        json!({
            "fronts": g.fronts,
            "noFreeLot": no_free_lot[z.index()],
            "blocked": g.blocked,
            "noPower": g.no_power,
            "noWater": g.no_water,
        })
    });
    let stalled_at: Vec<Value> = stalled
        .iter()
        .map(|n| {
            json!({
                "at": [n.at.x, n.at.y],
                "noPower": n.no_power,
                "noWater": n.no_water,
            })
        })
        .collect();
    if let Value::Object(map) = &mut out {
        map.insert("stalledAt".to_string(), Value::Array(stalled_at));
    }
    out
}

/// 発電所と浄水場の 1 つずつの段と、次の段の値。
fn facility_levels(world: &World) -> Vec<Value> {
    world
        .facilities()
        .iter()
        .filter(|f| f.kind.level(2).is_some())
        .map(|f| {
            let now = f.stats();
            json!({
                "kind": format!("{:?}", f.kind),
                "at": [f.area.min.x, f.area.min.y],
                "level": f.level,
                "capacity": now.capacity,
                "upkeep": now.upkeep.0,
                "next": f.next_level().map(|(level, next)| json!({
                    "level": level,
                    "cost": next.cost.0,
                    "capacity": next.capacity,
                    "upkeep": next.upkeep.0,
                    "emissionPercent": next.emission_percent,
                    "milestone": next.milestone,
                    "unlocked": world.milestone() >= next.milestone,
                })),
            })
        })
        .collect()
}

/// 子ども、働く年齢、それより上の住民の数。
fn ages_json(world: &World) -> Value {
    let [children, adults, elders] = world.age_groups();
    json!({ "children": children, "adults": adults, "elders": elders })
}

/// 区画の種類ごとの、建物のある所の地価の平均、最小、最大。稼ぎに効かない工業は入れない。
fn land_value_json(world: &World) -> Value {
    let kinds = [
        ZoneKind::Residential,
        ZoneKind::Commercial,
        ZoneKind::Office,
    ];
    let of = |kind: ZoneKind| {
        let values: Vec<u64> = world
            .buildings()
            .iter()
            .filter(|(_, b)| b.zone.kind() == kind)
            .map(|(_, b)| u64::from(world.environment().at(b.front).land_value()))
            .collect();
        let sum: u64 = values.iter().sum();
        let average = sum.checked_div(values.len() as u64);
        json!({
            "average": average,
            "min": values.iter().min(),
            "max": values.iter().max(),
        })
    };
    let map: serde_json::Map<String, Value> = kinds
        .into_iter()
        .map(|k| (format!("{k:?}"), of(k)))
        .collect();
    Value::Object(map)
}

/// 燃えている建物と、直近の 1 日に終わった火事。
fn fires_json(world: &World) -> Value {
    let fires = world.fires();
    let burning: Vec<Value> = fires
        .burning()
        .filter_map(|(id, until)| {
            let b = world.buildings().get(id)?;
            Some(json!({
                "at": [b.front.x, b.front.y],
                "zone": format!("{:?}", b.zone),
                "ticksLeft": until.0.saturating_sub(world.tick().0),
                "cover": world.fire_cover(id),
            }))
        })
        .collect();
    let ended = |saved: bool| -> Vec<Value> {
        fires
            .ended()
            .iter()
            .filter(|e| e.saved == saved)
            .map(|e| json!([e.front.x, e.front.y]))
            .collect()
    };
    json!({ "burning": burning, "saved24h": ended(true), "burnt24h": ended(false) })
}

/// 街の政策ごとの、入れているか、入れられるか、入れたときの 1 日の費用。
fn policies_json(world: &World) -> Vec<Value> {
    let costs = world.policy_costs();
    Policy::ALL
        .into_iter()
        .map(|p| {
            json!({
                "policy": format!("{p:?}"),
                "on": world.policies().is_on(p),
                "unlocked": world.milestone() >= p.milestone(),
                "milestone": p.milestone(),
                "costPerDay": costs[p.index()].0,
            })
        })
        .collect()
}

/// 人口のマイルストーンで使えるようになるものの一覧。
fn unlocks_json(world: &World) -> Vec<Value> {
    unlocks()
        .into_iter()
        .map(|(milestone, unlock)| {
            let what = match unlock {
                Unlock::FacilityLevel(level) => json!({"type": "FacilityLevel", "level": level}),
                Unlock::Policy(p) => json!({"type": "Policy", "policy": format!("{p:?}")}),
                Unlock::Landmark(k) => json!({"type": "Landmark", "kind": format!("{k:?}")}),
            };
            json!({
                "milestone": milestone,
                "population": milestone_population(milestone),
                "what": what,
                "unlocked": world.milestone() >= milestone,
            })
        })
        .collect()
}

/// 工場と店に荷が着くまでの時間のまとめと、売り上げの減り方の大きい建物。
fn deliveries(world: &World) -> Value {
    let mut sites: Vec<(u32, BuildingId, &Building)> = world
        .buildings()
        .iter()
        .filter_map(|(id, b)| Some((world.haul_time(id)?, id, b)))
        .collect();
    // 同じ時間なら、建物の ID の順のままにする。
    sites.sort_by_key(|(ticks, ..)| std::cmp::Reverse(*ticks));
    let minutes = |ticks: u32| u64::from(ticks) * 24 * 60 / TICKS_PER_DAY;
    let late = sites.iter().filter(|(_, id, _)| world.late_loss(*id) > 0);
    let slowest: Vec<Value> = sites
        .iter()
        .take(DELIVERY_SITES)
        .map(|(ticks, id, b)| {
            json!({
                "at": [b.front.x, b.front.y],
                "zone": format!("{:?}", b.zone),
                "minutes": minutes(*ticks),
                "lossPercent": world.late_loss(*id),
            })
        })
        .collect();
    json!({
        "measured": sites.len(),
        "medianMinutes": sites.get(sites.len() / 2).map(|s| minutes(s.0)),
        "p90Minutes": sites.get(sites.len() / 10).map(|s| minutes(s.0)),
        "late": late.count(),
        "slowest": slowest,
    })
}

/// 街の様子。`World` の公開の読み出し口から取れるものをそのまま並べる。
/// `before` は、止まっている車を見分けるための、少し前の車の位置である。
fn observe(world: &World, before: &CarSample) -> Value {
    let tick = world.tick();
    let time = GameTime::at(tick);
    let stats = world.city_stats();
    let factors = demand_factors(&stats);
    // 中核に欄が足されたらここで止まり、observe に出すかを決められるよう、`..` なしで分解する。
    let CityStats {
        citizens,
        households,
        working_age,
        employed,
        families,
        homes,
        low_homes,
        workplaces,
        job_slots,
        tax_permille,
        filled,
        zoned,
        happiness,
        schooled,
    } = stats;
    let buildings = world.buildings();
    let count = |f: &dyn Fn(&Building) -> bool| buildings.iter().filter(|(_, b)| f(b)).count();
    let balance = supply_balance(
        world.network(),
        world.facilities(),
        buildings,
        world.buys_power(),
    );
    let isolated = world.isolated_facilities();
    let housed = world.housed_citizens();
    let utility = |slot: usize| {
        let (mut capacity, mut need, mut bare) = (0_u64, 0_u64, 0_u64);
        let mut short = Vec::new();
        for (i, c) in balance.components.iter().enumerate() {
            capacity += c[slot].capacity;
            need += c[slot].demand;
            bare += u64::from(c[slot].demand > 0 && c[slot].capacity == 0);
            if c[slot].demand > 0 && !c[slot].enough() {
                let at = balance.spots[i].map(|p| json!([p.x, p.y]));
                short.push(json!({
                    "capacity": c[slot].capacity,
                    "demand": c[slot].demand,
                    "at": at,
                }));
            }
        }
        // 余りは供給量から需要を引いた値で、負なら足りない。網をまたいだ合計の余りは出さない。
        // つながっていない施設の分まで足されて、足りない網があるのに余っているように見えるからである。
        // 余りは、主の網（需要がいちばん大きい網）と、それ以外の網に分けて出す。
        let main_idx = balance.main_network(slot);
        let kind = ServiceKind::UTILITIES[slot];
        let main = main_idx.map(|i| {
            let b = balance.components[i][slot];
            let headroom = i128::from(b.capacity) - i128::from(b.demand);
            // 割合は供給量に対する千分率で、供給量が 0 なら null。余りが 1 割を切ったら lowHeadroom を立てる（画面の知らせと同じ基準）。
            let permille = (b.capacity > 0).then(|| headroom * 1000 / i128::from(b.capacity));
            json!({
                "capacity": b.capacity,
                "demand": b.demand,
                "headroom": headroom,
                "headroomPermille": permille,
                "headroomPeople": headroom_people(headroom, need, housed),
                "perFacilityCapacity": kind.capacity(),
                "perFacilityPeople": facility_people(kind, need, housed),
                "lowHeadroom": b.demand > 0 && headroom >= 0 && permille.is_some_and(|p| p < 100),
                // 余りがなく、成長が止まっている。lowHeadroom は余りが負だと偽になるので、止まっていることはこちらで読む。
                "shortage": b.demand > 0 && headroom <= 0,
                "shortBy": (-headroom).max(0),
                "at": balance.spots[i].map(|p| json!([p.x, p.y])),
                "networkMark": balance.network_mark(i),
            })
        });
        let (mut o_networks, mut o_capacity, mut o_demand) = (0_u64, 0_u64, 0_u64);
        let mut o_each = Vec::new();
        for (i, c) in balance.components.iter().enumerate() {
            if Some(i) != main_idx && (c[slot].capacity > 0 || c[slot].demand > 0) {
                o_networks += 1;
                o_capacity += c[slot].capacity;
                o_demand += c[slot].demand;
                let headroom = i128::from(c[slot].capacity) - i128::from(c[slot].demand);
                o_each.push(json!({
                    "capacity": c[slot].capacity,
                    "demand": c[slot].demand,
                    "headroom": headroom,
                    "headroomPeople": headroom_people(headroom, need, housed),
                    "lowHeadroom": headroom >= 0 && c[slot].is_tight(),
                    "shortage": c[slot].demand > 0 && headroom <= 0,
                    "at": balance.spots[i].map(|p| json!([p.x, p.y])),
                }));
            }
        }
        let isolated: Vec<Value> = isolated
            .iter()
            .filter(|f| f.kind == kind)
            .map(|f| json!({"at": [f.front.x, f.front.y]}))
            .collect();
        json!({
            "sold": if slot == 0 { world.sold_power() } else { 0 },
            "bought": if slot == 0 && world.buys_power() { world.bought_power() } else { 0 },
            "capacity": capacity,
            "demand": need,
            "main": main,
            "others": {
                "networks": o_networks,
                "capacity": o_capacity,
                "demand": o_demand,
                "headroom": i128::from(o_capacity) - i128::from(o_demand),
                "headroomPeople": headroom_people(
                    i128::from(o_capacity) - i128::from(o_demand),
                    need,
                    housed,
                ),
                "each": o_each,
            },
            "shortNetworks": short.len(),
            "networksWithoutFacility": bare,
            "shortAt": short,
            "isolatedFacilities": isolated,
        })
    };
    let utilities = json!({"power": utility(0), "water": utility(1)});
    // 主の網の余りが 0 以下の種類（power、water）。lowHeadroom は余りが負だと偽になるので、止まっていることは shortage と shortages で知らせる。
    let shortages: Vec<&str> = ["power", "water"]
        .into_iter()
        .filter(|k| utilities[k]["main"]["shortage"] == true)
        .collect();
    let (growth, stalled) = world.growth_report();
    let facilities = by_service(|k| world.facilities().iter().filter(|f| f.kind == k).count());
    let finances = world.finances();
    let Finances {
        taxes,
        schooled_taxes,
        late_loss,
        parking_fees,
        road_upkeep,
        facility_upkeep,
        // 共同の駐車場の維持費は、facilityUpkeep の駐車場の種類ごとの額の和である。
        parking_upkeep: _,
        // 公園の維持費も同じく、facilityUpkeep の公園の種類ごとの額の和である。
        park_upkeep: _,
        // 公共サービスの施設の維持費も同じである。
        public_upkeep: _,
        rail_upkeep,
        fares,
        policies: policy_costs,
        loan_interest,
        sold_power,
    } = finances;
    let upkeep_of = |k: ServiceKind| match k.utility_slot() {
        Some(slot) => facility_upkeep[slot].0,
        None => {
            let n = world.facilities().iter().filter(|f| f.kind == k).count();
            k.upkeep_per_day().0 * n as i64
        }
    };
    let highway = highway_line(world.seed());
    json!({
        "seed": world.seed().to_string(),
        "tick": tick.0,
        "time": {
            "day": time.day + 1,
            "hour": time.hour(),
            "minute": time.minute(),
            "text": clock_text(time),
        },
        "stateHash": hash_text(world),
        "money": world.money().0,
        "financesPerDay": {
            "income": finances.income().0,
            "expenses": finances.expenses().0,
            "net": finances.net().0,
            "taxes": by_zone(|z| taxes[z.index()].0),
            "schooledTaxes": schooled_taxes.0,
            "lateLoss": late_loss.0,
            "parkingFees": parking_fees.0,
            "fares": fares.0,
            "soldPower": sold_power.0,
            "roadUpkeep": road_upkeep.0,
            "facilityUpkeep": by_service(upkeep_of),
            "railUpkeep": rail_upkeep.0,
            "policies": policy_costs.iter().map(|m| m.0).sum::<i64>(),
            "loanInterest": loan_interest.0,
            "loan": {"amount": world.loan(), "limit": world.loan_limit()},
        },
        "taxPermille": by_zone(|z| world.tax_permille(z)),
        "population": {
            "citizens": citizens,
            "housedCitizens": world.housed_citizens(),
            "households": households,
            "homes": homes,
            "families": families,
            "lowDensityHomes": low_homes,
            "workingAge": working_age,
            "ages": ages_json(world),
            "employed": employed,
            "happiness": happiness,
            "happinessParts": happiness_parts(world.happiness_summary().1),
            "happinessCauses": happiness_causes(&world.happiness_causes()),
        },
        "environment": environment(world),
        "publicServices": public_services(world),
        "publicFunding": world.public_funding(),
        "citizenPlaces": citizen_places(world.citizen_places()),
        "traffic": traffic(world, before),
        "parking": parking(world),
        "commute": commute(world.commute_distances(), world.commute_times()),
        "migration": migration(world.migration_outlook(), world.migration_totals()),
        "demand": zone_demands(&stats),
        "demandFactors": by_zone(|z| {
            factors.zone(z.index())
                .iter()
                .map(|f| json!({"factor": f.kind.name(), "value": f.value}))
                .collect::<Vec<Value>>()
        }),
        "zoned": by_zone(|z| zoned[z.index()]),
        "zoneTiles": zone_tiles(world),
        "jobs": {
            "workplaces": by_zone(|z| workplaces[z.index()]),
            "filled": by_zone(|z| filled[z.index()]),
            "slots": by_zone(|z| job_slots[z.index()]),
            "schooled": schooled,
            "keptPermille": jobs_kept_by_zone(&tax_permille),
        },
        "taxEffect": {
            "residentialDemandShift": residential_tax_pull(tax_permille[ZoneKind::Residential.index()]),
        },
        "buildings": {
            "total": buildings.len(),
            "byZone": by_zone(|z| count(&|b| b.zone.kind() == z)),
            "residentialByDensity": residential_by_density(world),
            "byLevel": by_zone(|z| {
                (1..=MAX_LEVEL)
                    .map(|l| count(&|b| b.zone.kind() == z && b.level == l))
                    .collect::<Vec<_>>()
            }),
            "heldByHappiness": held_by_happiness(world),
            "powered": count(&|b| b.supply.power),
            "watered": count(&|b| b.supply.water),
            "lanes": {
                "lots": count(&|b| b.lane_plan().is_some()),
                "houses": buildings
                    .iter()
                    .filter_map(|(_, b)| b.lane_plan())
                    .map(|p| p.houses)
                    .sum::<u64>(),
            },
        },
        "facilities": facilities,
        "facilityLevels": facility_levels(world),
        "unlocks": unlocks_json(world),
        "policies": policies_json(world),
        "utilities": utilities,
        "fires": fires_json(world),
        "shortages": shortages,
        // 需要があるのに建たないとき、新築の候補の間口のうち、電気か水道の余裕がなくて建たないものの数。
        // その網の電気か水道の余裕が足りない。区画の需要が 0 以下なら、余裕の有無にかかわらず数えない。施設を足すか、施設のある網へ道路でつなぐ。
        // 施設のない網（道路が 1 マス離れているなど）かどうかは、utilities の networksWithoutFacility で見分ける。
        // stalledAt は、新築が止まっている道路網ごとの、止まっている間口のうち座標が最小のマス at と、足りないもの。
        // 画面の「建たない理由」の知らせを押したときに映る場所と同じ。at を map で見れば、どの網かが分かる。
        "growth": growth_json(&growth, &stalled, &world.lot_shortage()),
        "land": land_json(world),
        "highway": {
            "end": [highway.start.x, highway.start.y],
            "outward": [highway.step.0, highway.step.1],
        },
        "signals": signals(world),
        "removedCrosswalks": removed_crosswalks(world),
        "oneWayRoads": one_way_roads(world),
        "turnLanes": turn_lanes(world),
        "rail": rail(world),
        "bus": bus(world),
    })
}

/// 駅を使った人が、どこから来てどこへ行ったか。
fn station_flows(world: &World, id: chizu_core::StationId) -> Value {
    let flows = world.rail().station_flows(id, world.tick());
    let one = |f: &chizu_core::StationFlow| {
        let mut places = std::collections::BTreeMap::<String, u64>::new();
        for (b, n) in &f.places {
            let zone = world.buildings().get(*b);
            let name = zone.map_or("Gone".into(), |b| format!("{:?}", b.zone));
            *places.entry(name).or_default() += n;
        }
        let mut stations: Vec<_> = f.stations.iter().collect();
        stations.sort_by_key(|(id, n)| (std::cmp::Reverse(**n), **id));
        let stations: Vec<Value> = stations
            .into_iter()
            .take(10)
            .map(|(s, n)| json!({"index": s.index, "generation": s.generation, "people": n}))
            .collect();
        json!({"people": f.people, "changed": f.changed, "places": places, "stations": stations})
    };
    json!({
        "boarded": one(&flows.boarded),
        "alighted": one(&flows.alighted),
    })
}

/// 線路と駅。
fn rail(world: &World) -> Value {
    let rail = world.rail();
    let tile = |t: TilePos| json!([t.x, t.y]);
    let mut dead_ends = Vec::new();
    let mut branches = Vec::new();
    for (_, n) in rail.nodes() {
        match n.tracks.len() {
            1 => dead_ends.push(tile(n.tile)),
            3 => branches.push(tile(n.tile)),
            _ => {}
        }
    }
    let rides = rail.ride_tally();
    let mut waiting_at = std::collections::BTreeMap::<chizu_core::StationId, usize>::new();
    for ((s, _, _), q) in rail.queues() {
        *waiting_at.entry(*s).or_default() += q.len();
    }
    // 乗り換える駅で待っている人。
    let mut transfer_waiting_at = std::collections::BTreeMap::<chizu_core::StationId, usize>::new();
    for (_, r) in rail.riders() {
        if r.leg > 0 && r.train.is_none() {
            *transfer_waiting_at.entry(r.leg_route().0).or_default() += 1;
        }
    }
    // 駅の徒歩圏の世帯。出入口のない駅は数えない
    let doors: Vec<Vec<TilePos>> = rail
        .stations()
        .map(|(id, _)| world.station_doors(id))
        .collect();
    let catchments: Vec<Option<chizu_core::world::Catchment>> = world
        .catchments(&doors)
        .into_iter()
        .zip(&doors)
        .map(|(c, d)| (!d.is_empty()).then_some(c))
        .collect();
    let stations: Vec<Value> = rail
        .stations()
        .zip(catchments.iter().zip(&doors))
        .map(|((id, s), (near, doors))| {
            let ends = rail.track_line(s.track).map(|l| {
                let (a, b) = (l.start.min(l.end()), l.start.max(l.end()));
                json!([tile(a), tile(b)])
            });
            let (boarded, alighted) = rides.station_counts.get(&id).copied().unwrap_or((0, 0));
            let last_day = rides.station_last_day(id, world.tick());
            let walks = rides.station_walks.get(&id).copied().unwrap_or_default();
            json!({
                "id": {"index": id.index, "generation": id.generation},
                "at": tile(s.front),
                "area": [tile(s.area.min), tile(s.area.max)],
                "ends": ends,
                "facesRoad": !doors.is_empty(),
                "waiting": waiting_at.get(&id).copied().unwrap_or(0),
                "missed": rail.missed_at(id),
                "boarded": boarded,
                "alighted": alighted,
                "last24h": {
                    "boarded": last_day.0,
                    "alighted": last_day.1,
                    "missed": rides.missed_last_day(id, world.tick()),
                },
                "transfers": rides.station_transfers.get(&id).copied().unwrap_or(0),
                "transferWaiting": transfer_waiting_at.get(&id).copied().unwrap_or(0),
                "door": doors.first().copied().map(tile),
                "doors": doors.iter().copied().map(tile).collect::<Vec<_>>(),
                "households": near.map(|c| c.households),
                "carless": near.map(|c| c.carless),
                "workers": near.map(|c| c.workers),
                "sharedHouseholds": near.map(|c| c.shared),
                "overlapPermille": near.and_then(|c| overlap_permille(c.shared, c.households)),
                "walkedIn": walks.walks,
                "avgWalkTicks": walks.average_walked(),
                "walkGapTicks": walks.average_gap(),
                "flows24h": station_flows(world, id),
            })
        })
        .collect();
    let waiting: usize = waiting_at.values().sum();
    let aboard: usize = rail.trains().map(|(id, _)| rail.aboard(id).len()).sum();
    // 駅の端のノードのマスは駅の中なので数えない。
    let tiles = rail
        .tracks()
        .filter(|(_, tr)| tr.station.is_none())
        .filter_map(|(id, _)| rail.track_line(id))
        .flat_map(|l| l.tiles().collect::<Vec<_>>())
        .filter(|t| rail.station_at(*t).is_none())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let elevated = rail
        .tracks()
        .filter(|(_, tr)| tr.layer == Layer::Elevated)
        .filter_map(|(id, _)| rail.track_line(id))
        .flat_map(|l| l.tiles().collect::<Vec<_>>())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    json!({
        "tiles": tiles,
        "tracks": rail.tracks().filter(|(_, tr)| tr.station.is_none()).count(),
        "elevatedTiles": elevated,
        "deadEnds": dead_ends,
        "branches": branches,
        "stations": stations,
        "lines": lines(world),
        "trains": trains(world),
        "trainCount": rail.train_count(),
        "deadlock": rail.tally().deadlock,
        "crossings": crossings(world),
        "fare": rail.fares().city(),
        "riders": {
            "waiting": waiting,
            "aboard": aboard,
            "boarded": rides.boarded,
            "alighted": rides.alighted,
            "gaveUp": rides.gave_up,
            "evicted": rides.evicted,
            "fares": rides.fares,
            "avgWaitTicks": (rides.boarded > 0)
                .then(|| (rides.wait_ticks as f64 / rides.boarded as f64 * 10.0).round() / 10.0),
            "transfers": rides.transfers,
            "transferWaiting": transfer_waiting_at.values().sum::<usize>(),
        },
    })
}

/// バス停、バスの路線、バス。
fn bus(world: &World) -> Value {
    let rail = world.rail();
    let rides = rail.ride_tally();
    let id = |s: chizu_core::StationId| id_json(s.index, s.generation);
    let waiting = |f: &dyn Fn(chizu_core::StationId, chizu_core::LineId) -> bool| -> usize {
        let mine = rail.queues().filter(|((s, l, _), _)| f(*s, *l));
        mine.map(|(_, q)| q.len()).sum()
    };
    let stops: Vec<Value> = rail
        .bus_stops()
        .map(|(s, at)| {
            let (boarded, alighted) = rides.station_counts.get(&s).copied().unwrap_or((0, 0));
            json!({
                "id": id(s),
                "at": [at.tile.x, at.tile.y],
                "waiting": waiting(&|x, _| x == s),
                "boarded": boarded,
                "alighted": alighted,
                "missed": rail.missed_at(s),
                "missed24h": rides.missed_last_day(s, world.tick()),
                "flows24h": station_flows(world, s),
            })
        })
        .collect();
    let finances = rail.line_finances(world.tick());
    let lines: Vec<Value> = rail
        .bus_lines()
        .map(|(line, l)| {
            let left_behind = rail.left_behind().iter();
            let left_behind = left_behind.filter(|(_, x, _)| *x == line).count();
            let mut out = json!({
                "id": id_json(line.index, line.generation),
                "stops": l.stops.iter().map(|s| id(*s)).collect::<Vec<_>>(),
                "looped": l.looped,
                "buses": l.buses,
                "running": rail.buses_on(line),
                "roundTripTicks": l.round_trip_ticks(),
                "headwayTicks": l.headway_ticks(),
                "boarded": rides.line_boarded.get(&line).copied().unwrap_or(0),
                "transfersIn": rides.line_transfers.get(&line).copied().unwrap_or(0),
                "waiting": waiting(&|_, x| x == line),
                "leftBehindStops": left_behind,
                "loadPermille": rail.line_load_permille(line),
                "crowds": segment_crowds(world, line),
            });
            add_line_money(&mut out, world, &finances, line);
            out
        })
        .collect();
    let buses: Vec<Value> = rail
        .buses()
        .map(|(b, x)| {
            let state = match x.state {
                chizu_core::rail::BusState::Driving => "Driving",
                chizu_core::rail::BusState::Stopped { .. } => "Stopped",
            };
            let trips = world.trips();
            let stopped = trips.curb_at(x.trip).map(|at| at.tile);
            let at = stopped.or_else(|| Some(trips.get(x.trip)?.position().tile));
            json!({
                "id": id_json(b.index, b.generation),
                "line": id_json(x.line.index, x.line.generation),
                "at": at.map(|t| [t.x, t.y]),
                "state": state,
                "nextStop": rail.bus_target(b).map(id),
                "riders": rail.aboard(b).len(),
            })
        })
        .collect();
    json!({"stops": stops, "lines": lines, "buses": buses})
}

/// 路線の JSON `out` に、運賃と収支を足す。
fn add_line_money(
    out: &mut Value,
    world: &World,
    finances: &[chizu_core::LineFinance],
    line: chizu_core::LineId,
) {
    let rail = world.rail();
    out["fare"] = json!(rail.fares().of(line));
    out["ownFare"] = json!(rail.fares().own(line));
    out["boarded24h"] = json!(rail.ride_tally().line_last_day(line, world.tick()).0);
    if let Some(f) = finances.iter().find(|f| f.line == line) {
        out["fares24h"] = json!(f.fares.0);
        out["upkeepPerDay"] = json!(f.upkeep.0);
        out["netPerDay"] = json!(f.net().0);
    }
}

/// 路線の区間ごとの、ふだんの混み具合。
fn segment_crowds(world: &World, line: chizu_core::LineId) -> Vec<Value> {
    let crowds = world.rail().segment_crowds(line, world.tick());
    crowds
        .iter()
        .map(|c| {
            json!({
                "from": id_json(c.from.index, c.from.generation),
                "to": id_json(c.to.index, c.to.generation),
                "permille": c.permille,
                "peakHour": c.peak_hour,
                "peakPermille": c.peak_permille,
            })
        })
        .collect()
}

/// 踏切。
fn crossings(world: &World) -> Value {
    let rail = world.rail();
    let closed = rail.closed_crossings();
    let now = world.tick().0;
    let list: Vec<Value> = rail
        .crossings()
        .map(|t| {
            let shut = closed.contains(&t);
            let ticks = rail
                .closed_since(t)
                .filter(|_| shut)
                .map(|since| now.saturating_sub(since));
            json!({"at": [t.x, t.y], "closed": shut, "closedTicks": ticks})
        })
        .collect();
    let tally = rail.crossing_tally();
    json!({
        "count": rail.crossing_count(),
        "list": list,
        "closedTicks": tally.closed_ticks,
        "closures": tally.closures,
        "longestClosed": tally.longest_closed,
        "carWaitTicks": tally.wait,
        "overrun": tally.overrun,
    })
}

fn id_json(index: u32, generation: u16) -> Value {
    json!({"index": index, "generation": generation})
}

/// 路線。
fn lines(world: &World) -> Value {
    let rail = world.rail();
    let rides = rail.ride_tally();
    let finances = rail.line_finances(world.tick());
    let out: Vec<Value> = rail
        .lines()
        .map(|(id, l)| {
            let running = rail.trains().filter(|(_, t)| t.line == id).count();
            let stations: Vec<Value> = l
                .stations
                .iter()
                .map(|s| id_json(s.index, s.generation))
                .collect();
            let waiting: usize = rail
                .queues()
                .filter(|((_, line, _), _)| *line == id)
                .map(|(_, q)| q.len())
                .sum();
            let left_behind = rail
                .left_behind()
                .iter()
                .filter(|(_, line, _)| *line == id)
                .count();
            let mut out = json!({
                "id": id_json(id.index, id.generation),
                "stations": stations,
                "looped": l.looped,
                "trains": l.trains,
                "cap": l.cap(),
                "turnCap": l.turn_cap(),
                "turnLimit": turn_limit(rail, id),
                "turnZone": turn_zone(rail, id),
                "capReason": cap_reason(rail, id),
                "running": running,
                "toStart": usize::from(l.allowed()).saturating_sub(running),
                "roundTripTicks": l.round_trip_ticks(),
                "headwayTicks": l.headway_ticks(),
                "measuredRoundTripTicks": l.measured_round_trip_ticks(),
                "stopped": l.stopped,
                "boarded": rides.line_boarded.get(&id).copied().unwrap_or(0),
                "transfersIn": rides.line_transfers.get(&id).copied().unwrap_or(0),
                "waiting": waiting,
                "leftBehindStops": left_behind,
                "loadPermille": rail.line_load_permille(id),
                "crowds": segment_crowds(world, id),
            });
            add_line_money(&mut out, world, &finances, id);
            out
        })
        .collect();
    json!(out)
}

/// 終点の駅で折り返せる本数（turnCap）が上限（cap）より小さいとき、その本数を決めている終点。そうでなければ null である。
fn turn_limit(rail: &chizu_core::Rail, id: chizu_core::LineId) -> Value {
    let Some(t) = rail.line_capacity(id).and_then(|c| c.turn_limit) else {
        return Value::Null;
    };
    let shared: Vec<Value> = t
        .shared_with
        .iter()
        .map(|l| id_json(l.index, l.generation))
        .collect();
    json!({
        "station": id_json(t.station.index, t.station.generation),
        "platforms": t.platforms,
        "sharedWith": shared,
    })
}

/// 区画の枠と路線の分け前。
fn zone_share_json(z: &chizu_core::ZoneShare) -> Value {
    let shared: Vec<Value> = z
        .shared_with
        .iter()
        .map(|l| id_json(l.index, l.generation))
        .collect();
    json!({"room": z.room, "share": z.share, "sharedWith": shared})
}

/// 終点で折り返せる本数（turnCap）が上限（cap）より小さく、区画の分け直しで路線の分が下がっているとき、その分け前。
/// そうでなければ null である。
fn turn_zone(rail: &chizu_core::Rail, id: chizu_core::LineId) -> Value {
    rail.line_capacity(id)
        .and_then(|c| c.turn_zone)
        .map_or(Value::Null, |z| zone_share_json(&z))
}

/// 上限の理由。上限が 0 のときと、上限が 16 に届かず何かに抑えられているときに出す。16 なら null である。
fn cap_reason(rail: &chizu_core::Rail, id: chizu_core::LineId) -> Value {
    let Some(c) = rail
        .line_capacity(id)
        .filter(|c| c.cap == 0 || c.cap_limit.is_some())
    else {
        return Value::Null;
    };
    let limit = match &c.cap_limit {
        None => Value::Null,
        Some(chizu_core::CapLimit::WaitPlaces) => json!({"kind": "waitPlaces"}),
        Some(chizu_core::CapLimit::Zone(z)) => {
            let mut v = zone_share_json(z);
            v["kind"] = json!("zone");
            v
        }
    };
    let shared: Vec<Value> = c
        .shared_with
        .iter()
        .map(|l| id_json(l.index, l.generation))
        .collect();
    let short: Vec<Value> = c
        .short_spans
        .iter()
        .take(SHORT_SPAN_LIST)
        .map(|sp| {
            json!({
                "from": [sp.from.x, sp.from.y],
                "to": [sp.to.x, sp.to.y],
                "lengthMm": sp.len_mm,
            })
        })
        .collect();
    json!({
        "waitPlaces": c.wait_places,
        "sharedWith": shared,
        "minWaitLengthMm": chizu_core::TRAIN_BLOCK_LEN_MM,
        "shortSpans": short,
        "shortSpanCount": c.short_spans.len(),
        "limit": limit,
    })
}

/// 徒歩圏の世帯のうち、ほかの駅の徒歩圏にも入る世帯の千分率。世帯がいなければ `None`。
/// 画面の知らせ（web/src/rail-notice.ts の `OVERLAP_PERMILLE`）と同じ物差しである。
fn overlap_permille(shared: u32, households: u32) -> Option<u64> {
    (u64::from(shared) * 1000).checked_div(u64::from(households))
}

/// 駅の「直近の乗る人」を数える長さ（日）。画面の知らせ（web/src/rail-notice.ts の `UNUSED_DAYS`）と同じである。
const RECENT_RIDE_DAYS: u64 = 3;

/// observe の駅に `recentBoarded`（直近 [`RECENT_RIDE_DAYS`] 日に乗った人の数）と `recentDays` を足す。
/// 中核が持つのは始まりからの積み上げと直近 24 時間の数だけなので、その日数前の街との差を取る。
/// セッションでは、その日数前（日の変わり目）の街を `replay-cache-past.bin` に置き、次からはそこから続きを再生する。
/// 再生の長さは前の observe からの間隔で決まり、記録の長さには比例しない。セッションでない（人間のフィードバックなど）ときは何も書かず、先頭から再生する。
/// 街がまだその日数たっていないか、その駅がまだなかったときは `recentBoarded` が null になる。駅がなければ再生しない。
fn attach_recent_riders(seen: &mut Value, saved: &Saved, dir: &Path, keep: bool) {
    let window = RECENT_RIDE_DAYS * TICKS_PER_DAY;
    let Some(stations) = seen
        .pointer_mut("/rail/stations")
        .and_then(Value::as_array_mut)
        .filter(|a| !a.is_empty())
    else {
        return;
    };
    let past = saved
        .tick
        .checked_sub(window)
        .map(|target| world_at_past(saved, dir, target, keep));
    for st in stations {
        let index = st.pointer("/id/index").and_then(Value::as_u64);
        let generation = st.pointer("/id/generation").and_then(Value::as_u64);
        let boarded = st.get("boarded").and_then(Value::as_u64);
        let recent = past.as_ref().and_then(|w| {
            let id = chizu_core::StationId {
                index: u32::try_from(index?).ok()?,
                generation: u16::try_from(generation?).ok()?,
            };
            w.rail().station(id)?;
            let was = w
                .rail()
                .ride_tally()
                .station_counts
                .get(&id)
                .map_or(0, |c| c.0);
            Some(boarded?.saturating_sub(was))
        });
        st["recentBoarded"] = json!(recent);
        st["recentDays"] = json!(RECENT_RIDE_DAYS);
    }
}

/// tick `target` の街を作る。`keep` のときは、過去の街のキャッシュを使い、日の変わり目の街に置き直す。
fn world_at_past(saved: &Saved, dir: &Path, target: u64, keep: bool) -> World {
    let cache = cache::build_key()
        .map(|key| Cache::named(dir, key, cache::PAST_CACHE_FILE))
        .filter(|_| keep);
    let loaded = cache
        .as_ref()
        .and_then(|c| c.load(saved.seed, &saved.log, target));
    let from = loaded.as_ref().map(|w| w.tick().0);
    let mut world = loaded.unwrap_or_else(|| World::new(saved.seed));
    if let Some(cache) = &cache {
        let day = target - target % TICKS_PER_DAY;
        let start = world.tick().0;
        if from.is_none_or(|f| day > f) {
            replay(&mut world, &saved.log, day - start);
            cache.store(&cache.encode(&world, &saved.log));
        }
    }
    let start = world.tick().0;
    replay(&mut world, &saved.log, target - start);
    world
}

/// `capReason` の `shortSpans` に載せる線路の数の上限。
const SHORT_SPAN_LIST: usize = 16;

/// コマンドの前後で比べる、路線ごとの状態。
#[derive(Clone, Copy, Debug)]
struct LineState {
    /// 遊ぶ人が決めた本数。
    set: u8,
    stopped: bool,
    cap: u8,
    /// 終点の駅で折り返せる本数。
    turn_cap: u8,
    /// 走らせる本数。
    allowed: u8,
    /// 走っている列車の数。
    running: usize,
}

impl LineState {
    /// 走らせている路線か。止まっておらず、本数が 1 以上で、上限が 0 でない。中核がほかの路線のコマンドから守る
    /// 路線（本数 0 の路線を除く）と同じに数える。本数 0 の路線は、上限が見込みの値なので比べない。
    fn runs(&self) -> bool {
        !self.stopped && self.set > 0 && self.cap > 0
    }
}

type LineStates = std::collections::BTreeMap<chizu_core::LineId, LineState>;

fn line_states(world: &World) -> LineStates {
    let rail = world.rail();
    rail.lines()
        .map(|(id, l)| {
            let running = rail.trains().filter(|(_, t)| t.line == id).count();
            let s = LineState {
                set: l.trains,
                stopped: l.stopped,
                cap: l.cap(),
                turn_cap: l.turn_cap(),
                allowed: l.allowed(),
                running,
            };
            (id, s)
        })
        .collect()
}

/// コマンドの前後の路線を比べ、走れなくなった路線（haltedLines）と、走れるまま本数の上限が下がった路線（loweredLines）と、なくなった路線（removedLines）と、消えた列車の数（removedTrains）を `out` に足す。
/// どちらもなければ何も足さない。
fn note_line_changes(out: &mut Value, world: &World, before: &LineStates) {
    compare_lines(out, world, before, &line_states(world));
}

type BusLineStops = std::collections::BTreeMap<chizu_core::LineId, Vec<Option<[i64; 2]>>>;

/// バスの路線ごとの、停留所のマスの並び。
fn bus_line_stops(world: &World) -> BusLineStops {
    let lines = world.rail().bus_lines();
    let tile = |s: &chizu_core::StationId| world.bus_spot(*s).map(|p| [p.tile.x, p.tile.y]);
    lines
        .map(|(id, l)| (id, l.stops.iter().map(tile).collect()))
        .collect()
}

/// コマンドでできたか、停留所が増えたか動いたバスの路線と、停留所の決まった所（busLine）、道路の取り壊しなどでなくなった路線（removedBusLines）、
/// 停留所が減った路線（shortenedBusLines）を `out` に足す。
fn note_bus_changes(out: &mut Value, world: &World, before: &BusLineStops) {
    let after = bus_line_stops(world);
    let id = |l: &chizu_core::LineId| id_json(l.index, l.generation);
    let grown = after
        .iter()
        .find(|(l, n)| before.get(*l).is_none_or(|b| b.len() <= n.len() && b != *n));
    if let Some((line, tiles)) = grown {
        out["busLine"] = json!({
            "line": id(line),
            "stops": tiles.iter().flatten().collect::<Vec<_>>(),
        });
    }
    let lost = |keep: &dyn Fn(Option<usize>, usize) -> bool| -> Vec<Value> {
        let hit = before
            .iter()
            .filter(|(l, n)| keep(after.get(*l).map(Vec::len), n.len()));
        hit.map(|(l, _)| id(l)).collect()
    };
    for (name, list) in [
        ("removedBusLines", lost(&|a, _| a.is_none())),
        ("shortenedBusLines", lost(&|a, n| a.is_some_and(|a| a < n))),
    ] {
        if !list.is_empty() {
            out[name] = json!(list);
        }
    }
}

/// [`note_line_changes`] の比べ。走れなくなった路線は、前に走らせていて、あとも本数が 1 以上の路線である。
/// 本数を 0 にした路線は、走らせるのをやめただけなので出さない。
fn compare_lines(out: &mut Value, world: &World, before: &LineStates, after: &LineStates) {
    let rail = world.rail();
    let halted: Vec<Value> = before
        .iter()
        .filter(|(id, b)| b.runs() && after.get(*id).is_some_and(|a| a.set > 0 && !a.runs()))
        .map(|(id, b)| {
            let l = rail.line(*id).expect("路線がない");
            json!({
                "id": id_json(id.index, id.generation),
                "stopped": l.stopped,
                "cap": b.cap,
                "capAfter": l.cap(),
                "capReason": cap_reason(rail, *id),
            })
        })
        .collect();
    // 走れるまま本数の上限が下がった路線。踏切で線路が割れたときなどに起きる。
    let lowered: Vec<Value> = before
        .iter()
        .filter_map(|(id, b)| {
            let a = after.get(id)?;
            (b.runs() && a.runs() && a.cap < b.cap).then(|| {
                let c = rail.line_capacity(*id);
                json!({
                    "line": id_json(id.index, id.generation),
                    "cap": b.cap,
                    "capAfter": a.cap,
                    "waitPlaces": c.as_ref().map(|c| c.wait_places),
                    "shortSpanCount": c.as_ref().map(|c| c.short_spans.len()),
                })
            })
        })
        .collect();
    // 走らせる本数を、終点の駅で折り返せる本数で抑えている路線。コマンドで本数か抑えが変わったものだけを出す。
    let turn_capped: Vec<Value> = after
        .iter()
        .filter(|(id, a)| {
            let b = before.get(*id);
            a.runs()
                && a.allowed < a.set.min(a.cap)
                && b.is_none_or(|b| {
                    b.set != a.set || b.turn_cap != a.turn_cap || b.allowed != a.allowed
                })
        })
        .map(|(id, a)| {
            json!({
                "line": id_json(id.index, id.generation),
                "trains": a.set,
                "cap": a.cap,
                "allowed": a.allowed,
                "turnCap": a.turn_cap,
                "turnCapBefore": before.get(id).map(|b| b.turn_cap),
                "turnLimit": turn_limit(rail, *id),
                "turnZone": turn_zone(rail, *id),
            })
        })
        .collect();
    // 決めた本数を、上限（cap）で抑えている路線。コマンドで本数か上限が変わったものだけを出す。
    let capped: Vec<Value> = after
        .iter()
        .filter(|(id, a)| {
            let b = before.get(*id);
            a.runs() && a.set > a.cap && b.is_none_or(|b| b.set != a.set || b.cap != a.cap)
        })
        .map(|(id, a)| {
            json!({
                "line": id_json(id.index, id.generation),
                "trains": a.set,
                "cap": a.cap,
                "capBefore": before.get(id).map(|b| b.cap),
                "allowed": a.allowed,
                "capReason": cap_reason(rail, *id),
            })
        })
        .collect();
    let by_line: Vec<(chizu_core::LineId, usize)> = before
        .iter()
        .map(|(id, b)| {
            (
                *id,
                b.running
                    .saturating_sub(after.get(id).map_or(0, |a| a.running)),
            )
        })
        .filter(|(_, n)| *n > 0)
        .collect();
    let removed: usize = by_line.iter().map(|(_, n)| n).sum();
    let gone: Vec<Value> = before
        .keys()
        .filter(|id| !after.contains_key(*id))
        .map(|id| id_json(id.index, id.generation))
        .collect();
    if !halted.is_empty() {
        out["haltedLines"] = json!(halted);
    }
    if !lowered.is_empty() {
        out["loweredLines"] = json!(lowered);
    }
    if !turn_capped.is_empty() {
        out["turnCappedLines"] = json!(turn_capped);
    }
    if !capped.is_empty() {
        out["cappedLines"] = json!(capped);
    }
    if !gone.is_empty() {
        out["removedLines"] = json!(gone);
    }
    if removed > 0 {
        out["removedTrains"] = json!(removed);
        out["removedTrainsByLine"] = by_line
            .iter()
            .map(|(id, n)| json!({"line": id_json(id.index, id.generation), "removed": n}))
            .collect::<Vec<_>>()
            .into();
    }
}

/// 列車。
fn trains(world: &World) -> Value {
    let rail = world.rail();
    let out: Vec<Value> = rail
        .trains()
        .map(|(id, t)| {
            let line = rail.line(t.line).expect("列車の路線がない");
            let track = rail.track_line(t.track).expect("列車の線路がない");
            let step_mm = if track.is_diagonal() {
                chizu_core::network::DIAGONAL_TILE_MM
            } else {
                chizu_core::TILE_MM
            };
            let total = track.length().0;
            let (from_start, step) = match t.dir {
                chizu_core::Dir::Forward => (t.offset, track.step),
                chizu_core::Dir::Backward => (total - t.offset, (-track.step.0, -track.step.1)),
            };
            let k = u64::try_from(from_start / step_mm)
                .unwrap_or(0)
                .min(track.len);
            let head = track.tile(k);
            let heading = Heading::of_step(step).map(|h| format!("{h:?}"));
            let state = match t.state {
                chizu_core::TrainState::Running => "Running",
                chizu_core::TrainState::Dwell { .. } => "Dwell",
                chizu_core::TrainState::Turnback { .. } => "Turnback",
                chizu_core::TrainState::Ready => "Ready",
            };
            // 走って駅に向かっている列車は、いまいる要素の駅も次の駅に入れる。駅に止まっている列車は入れない。
            let pos = t.pos as usize;
            let approaching =
                t.state == chizu_core::TrainState::Running && t.offset < line.path[pos].len;
            let next = line
                .path
                .iter()
                .cycle()
                .skip(if approaching { pos } else { pos + 1 })
                .take(line.path.len())
                .find(|s| s.kind != chizu_core::StepKind::Pass)
                .and_then(|s| s.station);
            json!({
                "id": id_json(id.index, id.generation),
                "line": id_json(t.line.index, t.line.generation),
                "at": [head.x, head.y],
                "heading": heading,
                "state": state,
                "speed": t.speed,
                "nextStation": next.map(|s| id_json(s.index, s.generation)),
                "riders": rail.aboard(id).len(),
            })
        })
        .collect();
    json!(out)
}

/// 一方通行の道路の、車が入る端と出る端のマス。
fn one_way_roads(world: &World) -> Value {
    let net = world.network();
    let out = net
        .segments()
        .filter_map(|(id, _)| {
            let dir = net.one_way(id)?;
            let line = net.segment_line(id)?;
            let (a, b) = (line.start, line.end());
            let (from, to) = match dir {
                Dir::Forward => (a, b),
                Dir::Backward => (b, a),
            };
            Some(json!({"from": [from.x, from.y], "to": [to.x, to.y]}))
        })
        .collect::<Vec<_>>();
    json!(out)
}

/// 横断歩道を外した腕のある交差点と、外した腕の向き。
fn removed_crosswalks(world: &World) -> Value {
    marked_arms(world, |n| n.no_crosswalk)
}

/// 右折レーンのある交差点と、その腕の向き。
fn turn_lanes(world: &World) -> Value {
    marked_arms(world, |n| n.turn_lanes)
}

/// ノードの腕の印 `bits` の立っている交差点と、その腕の向き。
fn marked_arms(world: &World, bits: impl Fn(&Node) -> u8) -> Value {
    let net = world.network();
    let out = net
        .nodes()
        .filter(|(_, n)| bits(n) != 0)
        .map(|(id, n)| {
            let t = n.tile();
            let arms: Vec<Value> = Heading::ALL
                .into_iter()
                .filter(|h| bits(n) & (1 << *h as u8) != 0)
                .map(|h| json!(format!("{h:?}")))
                .collect();
            json!({
                "at": [t.x, t.y],
                "node": {"index": id.index, "generation": id.generation},
                "arms": arms,
            })
        })
        .collect();
    Value::Array(out)
}

/// 信号のある交差点と、腕ごとのいまの灯火。
fn signals(world: &World) -> Value {
    let net = world.network();
    let lights = world.trips().lights();
    let lit =
        net.nodes()
            .filter(|(_, n)| n.control == NodeControl::Signal)
            .map(|(id, n)| {
                let t = n.tile();
                let arms: Vec<Value> = lights.arm_lights(net, id)
                .into_iter()
                .map(|((dx, dy), light)| json!({"toward": [dx, dy], "light": format!("{light:?}")}))
                .collect();
                json!({
                    "at": [t.x, t.y],
                    "node": {"index": id.index, "generation": id.generation},
                    "arms": arms,
                })
            })
            .collect();
    Value::Array(lit)
}

/// 前の observe とくらべる数。observe の JSON の中の位置で指す。
const WATCHED: &[&str] = &[
    "/money",
    "/financesPerDay/income",
    "/financesPerDay/expenses",
    "/financesPerDay/net",
    "/financesPerDay/parkingFees",
    "/financesPerDay/fares",
    "/financesPerDay/soldPower",
    "/financesPerDay/loan/amount",
    "/parking/fee",
    "/parking/lotsNotOnRoad/count",
    "/population/citizens",
    "/population/housedCitizens",
    "/population/households",
    "/population/homes",
    "/population/employed",
    "/population/happiness",
    "/population/happinessParts/commute",
    "/population/happinessParts/services",
    "/population/happinessParts/parking",
    "/population/happinessParts/wealth",
    "/population/happinessParts/environment",
    "/population/happinessParts/public",
    "/population/happinessCauses/longCommute/happiness",
    "/population/happinessCauses/noPower/happiness",
    "/population/happinessCauses/noWater/happiness",
    "/population/happinessCauses/carless/happiness",
    "/population/happinessCauses/farParking/happiness",
    "/population/happinessCauses/parkingFee/happiness",
    "/population/happinessCauses/jobless/happiness",
    "/population/happinessCauses/notWorkingAge/happiness",
    "/population/happinessCauses/lowSavings/happiness",
    "/population/happinessCauses/tax/happiness",
    "/population/happinessCauses/littleGreen/happiness",
    "/population/happinessCauses/noise/happiness",
    "/population/happinessCauses/pollution/happiness",
    "/population/happinessCauses/littleHealthcare/happiness",
    "/population/happinessCauses/littleGarbage/happiness",
    "/population/happinessCauses/littleEducation/happiness",
    "/population/happinessCauses/littleFire/happiness",
    "/population/happinessCauses/littlePolice/happiness",
    "/population/happinessCauses/crampedHome/happiness",
    "/population/happinessCauses/highRent/happiness",
    "/publicServices/health/quality",
    "/publicServices/health/served",
    "/publicServices/health/capacity",
    "/publicServices/garbage/quality",
    "/publicServices/garbage/served",
    "/publicServices/garbage/capacity",
    "/publicServices/education/quality",
    "/publicServices/education/served",
    "/publicServices/education/capacity",
    "/publicServices/fire/quality",
    "/publicServices/fire/served",
    "/publicServices/fire/capacity",
    "/publicServices/police/quality",
    "/publicServices/police/served",
    "/publicServices/police/capacity",
    "/environment/land/Residential/average",
    "/environment/land/Commercial/average",
    "/environment/land/Office/average",
    "/environment/average/noise",
    "/environment/average/pollution",
    "/environment/average/green",
    "/commute/time/medianMinutes",
    "/citizenPlaces/homeless",
    "/citizenPlaces/riding",
    "/traffic/cars/total",
    "/traffic/cars/stopped",
    "/traffic/cars/queued",
    "/traffic/cars/waitingAtCurb",
    "/traffic/walkers/waiting",
    "/parking/redirectedCars",
    "/parking/households/home",
    "/parking/households/shared",
    "/parking/households/none",
    "/migration/arrivedHouseholds",
    "/migration/arrivedCitizens",
    "/migration/leftHouseholds",
    "/migration/leftCitizens",
    "/migration/leftUnhappyHouseholds",
    "/migration/leftHomelessHouseholds",
    "/migration/born",
    "/migration/died",
    "/migration/wantingHouseholds",
    "/migration/vacantHomes",
    "/migration/homelessHouseholds",
    "/migration/blockedHouseholds",
    "/migration/newcomerHappiness",
    "/migration/newcomerSavings",
    "/migration/newcomerCommute",
    "/migration/newcomerParking",
    "/migration/newcomerEnvironment",
    "/migration/newcomerRent",
    "/demand/Residential",
    "/demand/Commercial",
    "/demand/Industrial",
    "/demand/Office",
    "/buildings/total",
    "/buildings/byZone/Residential",
    "/buildings/byZone/Commercial",
    "/buildings/byZone/Industrial",
    "/buildings/byZone/Office",
    "/buildings/powered",
    "/buildings/watered",
    "/facilities/PowerPlant",
    "/facilities/WaterPump",
    "/facilities/ParkingLot",
    "/facilities/ParkingGarage",
    "/facilities/SmallPark",
    "/facilities/LargePark",
    "/utilities/power/main/headroom",
    "/utilities/power/main/headroomPeople",
    "/utilities/power/others/headroom",
    "/utilities/power/shortNetworks",
    "/utilities/water/main/headroom",
    "/utilities/water/main/headroomPeople",
    "/utilities/water/others/headroom",
    "/utilities/water/shortNetworks",
    "/land/milestone",
    "/land/goals/commute/grade",
    "/land/goals/environment/grade",
    "/land/goals/public/grade",
    "/land/goals/transit/grade",
    "/financesPerDay/railUpkeep",
    "/financesPerDay/policies",
    "/rail/tiles",
    "/rail/trainCount",
    "/rail/deadlock",
    "/rail/crossings/count",
    "/rail/crossings/carWaitTicks",
    "/rail/crossings/overrun",
    "/rail/fare",
    "/rail/riders/waiting",
    "/rail/riders/aboard",
    "/rail/riders/boarded",
    "/rail/riders/gaveUp",
    "/rail/riders/evicted",
    "/rail/riders/fares",
    "/rail/riders/transfers",
];

/// 前の observe と比べる数を、`/money` を `money`、`/demand/Office` を `demand.Office` と読み替えた名前で集める。
fn watched_values(seen: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    for path in WATCHED {
        if let Some(v) = seen.pointer(path).filter(|v| v.is_number()) {
            out.insert(path[1..].replace('/', "."), v.clone());
        }
    }
    if let Some(chunks) = seen.pointer("/land/ownedChunks").and_then(Value::as_array) {
        out.insert("land.ownedChunks".into(), json!(chunks.len()));
    }
    if let Some(stations) = seen.pointer("/rail/stations").and_then(Value::as_array) {
        out.insert("rail.stations".into(), json!(stations.len()));
    }
    for name in ["stops", "buses"] {
        let list = seen.pointer(&format!("/bus/{name}"));
        if let Some(list) = list.and_then(Value::as_array) {
            out.insert(format!("bus.{name}"), json!(list.len()));
        }
    }
    out
}

/// 値が数なら、`to` から `from` を引いた差。
fn delta(from: &Value, to: &Value) -> Value {
    if let (Some(a), Some(b)) = (from.as_i64(), to.as_i64()) {
        // 差は i64 に収まらないことがあるので、飽和させる。
        let d = (i128::from(b) - i128::from(a)).clamp(i128::from(i64::MIN), i128::from(i64::MAX));
        return json!(d as i64);
    }
    match (from.as_f64(), to.as_f64()) {
        (Some(a), Some(b)) => json!(((b - a) * 1000.0).round() / 1000.0),
        _ => Value::Null,
    }
}

/// 前に見た数（`last`）と、いまの数の増減。
fn changes_since(last: &Value, now: &Map<String, Value>, to_tick: &Value) -> Value {
    let before = last.get("values").and_then(Value::as_object);
    let mut changes = Map::new();
    for (key, to) in now {
        // 数でない値は、前の値がなかったものとして扱う。
        let from = before.and_then(|b| b.get(key)).filter(|v| v.is_number());
        match from {
            Some(from) if from == to => {}
            Some(from) => {
                changes.insert(
                    key.clone(),
                    json!({"from": from, "to": to, "delta": delta(from, to)}),
                );
            }
            None => {
                changes.insert(key.clone(), json!({"from": null, "to": to, "delta": null}));
            }
        }
    }
    json!({
        "fromTick": last.get("tick"),
        "toTick": to_tick,
        "changes": changes,
    })
}

const LAST_OBSERVE_FILE: &str = "last-observe.json";

/// 前の observe が残した `last-observe.json`。セッションでなければ、読めない、形が違うときは `None`。
fn read_last_observe(dir: &Path, is_session: bool) -> Option<Value> {
    if !is_session {
        return None;
    }
    std::fs::read_to_string(dir.join(LAST_OBSERVE_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(|v| {
            v.get("tick").is_some_and(Value::is_u64)
                && v.get("values").is_some_and(Value::is_object)
        })
}

/// 前の observe（`last`）から、いまの observe までの増減を返し、いまの数を次のために残す。
/// 書くのは `agent new` で作ったセッションだけで、そうでなければ何も書かず `Null` を返す。
fn since_last_observe(
    dir: &Path,
    seen: &Value,
    last: Option<Value>,
    is_session: bool,
    history: &[DemandSample],
) -> Result<Value, String> {
    if !is_session {
        return Ok(Value::Null);
    }
    let now = watched_values(seen);
    let tick = seen.get("tick").cloned().unwrap_or(Value::Null);
    let diff = last.map(|last| changes_since(&last, &now, &tick));
    write_last_observe(dir, &tick, now, history)?;
    Ok(diff.unwrap_or(Value::Null))
}

/// 需要の控えの 1 つ。`tick` の時点の、主の網の電気と水道の需要。主の網がないときは `None`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DemandSample {
    tick: u64,
    power: Option<NetDemand>,
    water: Option<NetDemand>,
}

/// 主の網の需要と、その網を見分ける印（[`chizu_core::service::SupplyBalance::network_mark`]）。
/// 主の網が別の網に替わると需要が飛ぶので、印が違う控えは比べない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NetDemand {
    demand: u64,
    net: u64,
}

impl DemandSample {
    fn of(self, kind: &str) -> Option<Past> {
        let d = if kind == "power" {
            self.power
        } else {
            self.water
        };
        d.map(|d| Past {
            tick: self.tick,
            demand: d.demand,
            net: d.net,
        })
    }

    /// observe の出力から、いまの控えを取る。
    fn seen(seen: &Value) -> Self {
        let main_demand = |kind: &str| {
            let main = seen.pointer(&format!("/utilities/{kind}/main"))?;
            Some(NetDemand {
                demand: main.get("demand")?.as_u64()?,
                net: main.get("networkMark")?.as_u64()?,
            })
        };
        Self {
            tick: seen.get("tick").and_then(Value::as_u64).unwrap_or(0),
            power: main_demand("power"),
            water: main_demand("water"),
        }
    }

    fn to_json(self) -> Value {
        let part = |d: Option<NetDemand>| d.map(|d| json!({"demand": d.demand, "net": d.net}));
        json!({"tick": self.tick, "power": part(self.power), "water": part(self.water)})
    }

    fn from_json(v: &Value) -> Option<Self> {
        // 印のない古い形の控えは、どの網のものか分からないので読み飛ばす。
        let part = |k: &str| {
            let d = v.get(k)?;
            Some(NetDemand {
                demand: d.get("demand")?.as_u64()?,
                net: d.get("net")?.as_u64()?,
            })
        };
        Some(Self {
            tick: v.get("tick")?.as_u64()?,
            power: part("power"),
            water: part("water"),
        })
    }
}

/// 1 日前の需要を、その tick をはさむ 2 つの控えから求めるとき、はさむ 2 つの控えの最大の間隔（tick）。ゲーム内の 6 時間。
/// これより離れていると、間の建設の波を直線でならしてしまう。
const MAX_BRACKET_TICKS: u64 = TICKS_PER_DAY / 4;

/// 控えを足す最短の間隔。これより近い observe の控えは足さず、古いほうを残す
/// （1 日後の observe が、ちょうど 1 日前の控えを見つけられるように）。同じ tick のときだけ置き換える。
const MIN_SAMPLE_GAP_TICKS: u64 = 60;

/// last-observe.json の控えの列。形が違う行は読み飛ばす。
fn read_demand_history(last: Option<&Value>) -> Vec<DemandSample> {
    let mut out: Vec<DemandSample> = last
        .and_then(|l| l.get("demandHistory"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(DemandSample::from_json).collect())
        .unwrap_or_default();
    out.sort_by_key(|s| s.tick);
    out
}

/// いまの控えを足した列を返す。1 日前をはさむのに要る分（はさむ間隔を含めて 1 日強）だけ残し、いまより先の控えは捨てる。
fn push_demand_sample(mut history: Vec<DemandSample>, now: DemandSample) -> Vec<DemandSample> {
    history.retain(|s| s.tick <= now.tick);
    match history.last() {
        Some(prev) if prev.tick == now.tick => {
            history.pop();
            history.push(now);
        }
        Some(prev) if now.tick - prev.tick < MIN_SAMPLE_GAP_TICKS => {}
        _ => history.push(now),
    }
    let keep_from = now.tick.saturating_sub(TICKS_PER_DAY + MAX_BRACKET_TICKS);
    history.retain(|s| s.tick >= keep_from);
    history
}

/// 主の網の需要の伸びから、余りが尽きるまでを `utilities.*.main.trend` に足す。
/// 1 日前の需要は、セッションの控え（`last` の `demandHistory`）から求める。
/// 次の observe のために、いまの控えを足した列を返す。
fn attach_utility_trends(seen: &mut Value, last: Option<&Value>) -> Vec<DemandSample> {
    let tick = seen.get("tick").and_then(Value::as_u64);
    let housed = seen
        .pointer("/population/housedCitizens")
        .and_then(Value::as_u64);
    let sample = DemandSample::seen(seen);
    let history = read_demand_history(last);
    for kind in ["power", "water"] {
        let need = seen
            .pointer(&format!("/utilities/{kind}/demand"))
            .and_then(Value::as_u64);
        let Some(main) = seen.pointer_mut(&format!("/utilities/{kind}/main")) else {
            continue;
        };
        if !main.is_object() {
            continue;
        }
        let now = main
            .get("demand")
            .and_then(Value::as_u64)
            .zip(main.get("headroom").and_then(Value::as_i64).map(i128::from))
            .zip(main.get("networkMark").and_then(Value::as_u64))
            .map(|((demand, headroom), net)| (demand, headroom, net));
        let has_people = main.get("headroomPeople").is_some_and(Value::is_i64);
        let people = need.zip(housed).filter(|_| has_people);
        let past: Vec<Past> = history.iter().filter_map(|s| s.of(kind)).collect();
        main["trend"] = utility_trend(tick.zip(now), people, &past, last.is_some());
    }
    if tick.is_some() {
        push_demand_sample(history, sample)
    } else {
        history
    }
}

/// 控え 1 つ。ある種類の、主の網の需要と、その網の印。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Past {
    tick: u64,
    demand: u64,
    net: u64,
}

/// `tick` の 1 日前の需要を、控え `past`（tick の昇順）から求める。戻り値は `(1 日前の tick, 需要)`。
/// 1 日前をはさむ 2 つの控え（ちょうど同じ tick の控えがあればそれ）を直線でつなぐ。はさめなければ理由を返す。
/// はさむ控えの網の印が `net`（いまの主の網）と違えば、主の網が替わって需要が飛んでいるので求めない。
fn demand_a_day_ago(past: &[Past], tick: u64, net: u64) -> Result<(u64, u64), String> {
    let Some(target) = tick.checked_sub(TICKS_PER_DAY) else {
        return Err(format!(
            "街がまだ 1 日たっていない（{tick} tick < {TICKS_PER_DAY} tick）ので、1 日前の需要がない"
        ));
    };
    let lo = past.iter().rev().find(|p| p.tick <= target);
    let hi = past.iter().find(|p| p.tick >= target);
    let (Some(&lo), Some(&hi)) = (lo, hi) else {
        return Err(format!(
            "1 日前（tick {target}）をはさむ需要の控えがない。セッションで 1 日に数回 observe すると控えが貯まる"
        ));
    };
    if lo.net != net || hi.net != net {
        return Err(format!(
            "1 日前（tick {target}）から主の網が替わった（networkMark が違う）ので、需要の伸びを比べられない"
        ));
    }
    if hi.tick - lo.tick > MAX_BRACKET_TICKS {
        return Err(format!(
            "1 日前（tick {target}）をはさむ控え（tick {} と {}）が {MAX_BRACKET_TICKS} tick（ゲーム内の 6 時間）より離れていて、間の建設の波をならしてしまう。もっと短い間隔で observe する",
            lo.tick, hi.tick
        ));
    }
    let before = interpolate_demand((lo.tick, lo.demand), (hi.tick, hi.demand), target)
        .ok_or_else(|| {
            format!(
                "1 日前（tick {target}）の需要を、控え（tick {} と {}）から決められない",
                lo.tick, hi.tick
            )
        })?;
    Ok((target, before))
}

/// `now` は `(tick, (主の網の需要, 余り, 主の網の印))`。`people` は `(街の需要の合計, 家に住む人)` で、人数にできないときは `None`。
/// `has_last` は、セッションで前の observe があるか（理由の言い分けに使う）。
fn utility_trend(
    now: Option<(u64, (u64, i128, u64))>,
    people: Option<(u64, u64)>,
    past: &[Past],
    has_last: bool,
) -> Value {
    let none = |reason: String| {
        json!({
            "basis": null, "reason": reason, "state": "unknown", "targetTick": null,
            "demandBefore": null, "demandNow": null, "demandGrowthPerDay": null,
            "changePerDay": null, "ticksUntilOut": null, "hoursUntilOut": null,
        })
    };
    let Some((tick, (demand, headroom, net))) = now else {
        return none("主の網がない、または tick が決まらないので、減り方は見積もれない".into());
    };
    let Some((need, housed)) = people else {
        return none(
            "headroomPeople が null（人口か需要の合計が 0）なので、減り方は見積もれない".into(),
        );
    };
    if !has_last {
        return none("需要の控えがない（セッションではないか、new の直後でない最初の observe）ので、減り方は見積もれない。控えは agent new で作ったセッションで observe するたびに貯まる".into());
    }
    let (target, before) = match demand_a_day_ago(past, tick, net) {
        Ok(v) => v,
        Err(reason) => return none(reason),
    };
    let growth = i128::from(demand) - i128::from(before);
    let (state, until) = match demand_trend(headroom, growth) {
        HeadroomTrend::Short => ("short", None),
        HeadroomTrend::NotShrinking { .. } => ("notShrinking", None),
        HeadroomTrend::Shrinking {
            ticks_until_out, ..
        } => ("shrinking", Some(ticks_until_out)),
    };
    // 余りの人数と同じ式で人数にする。減る向き（負）は、足りない人数と同じく多めに数える。
    let per_day = headroom_people(-growth, need, housed);
    // 時計の時間（ゲーム内の時間）。1 時間は TICKS_PER_DAY ÷ 24 tick で、小数 1 桁に丸める。
    let hours = until.map(|t| (t as f64 / MIN_TREND_TICKS as f64 * 10.0).round() / 10.0);
    json!({
        "basis": "demandSameTimeYesterday",
        "reason": "1 日前の同じ時刻の主の網の需要（控えを直線でつないだ値）からの伸びで、余りが尽きるまでを見積もった",
        "state": state, "targetTick": target,
        "demandBefore": before, "demandNow": demand, "demandGrowthPerDay": growth,
        "changePerDay": per_day, "ticksUntilOut": until, "hoursUntilOut": hours,
    })
}

fn write_last_observe(
    dir: &Path,
    tick: &Value,
    values: Map<String, Value>,
    history: &[DemandSample],
) -> Result<(), String> {
    let path = dir.join(LAST_OBSERVE_FILE);
    let tmp = tmp_path(&path);
    let history: Vec<Value> = history.iter().map(|s| s.to_json()).collect();
    let text = print(&json!({"tick": tick, "values": values, "demandHistory": history}));
    std::fs::write(&tmp, text).map_err(|e| format!("{} に書けない: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{} に書けない: {e}", path.display()))
}

fn parse_u64(text: &str, what: &str) -> Result<u64, String> {
    text.parse()
        .map_err(|e| format!("{what} {text:?} を読めない: {e}"))
}

fn print(value: &Value) -> String {
    serde_json::to_string(value).expect("JSON に書けない")
}

/// 新しいセッションを作り、街の様子を返す。`from` があれば、そのディレクトリの種、tick、記録を写す。
///
/// 写すときは写し元のキャッシュを使わず、記録を先頭から再生する。写し直すのは、食い違ったセッションから
/// 記録だけで立ち直るための手段だからである。写し先には、その再生の結果でキャッシュを書く。
fn new_session(dir: &str, from: Saved, from_dir: Option<&str>) -> Result<Value, String> {
    let keep = Cache::here(Path::new(dir));
    let Rebuilt {
        world,
        before,
        checkpoint,
    } = from.rebuild(None, keep.as_ref());
    let copied = from_dir.map(|d| {
        let hash = hash_text(&world);
        let recorded = from.saved_hash().map(str::to_string);
        let mut c = json!({
            "dir": d,
            "recordedStateHash": recorded,
            "replayedStateHash": hash,
            "matches": recorded.as_deref() == Some(hash.as_str()),
        });
        let unrecorded = match from.state.get("unrecordedOps") {
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_u64() != Some(0),
            _ => false,
        };
        if unrecorded {
            c["note"] = json!(
                "記録に残らない操作（unrecordedOps）があるので、ハッシュは食い違うのが当然である"
            );
        }
        c
    });
    let mut s = Session::create(Path::new(dir), from, checkpoint)?;
    s.save(&world)?;
    let mut out = observe(&world, &before);
    // new が見せた街を、次の observe の増減の起点にする。
    let first = [DemandSample::seen(&out)];
    write_last_observe(Path::new(dir), &out["tick"], watched_values(&out), &first)?;
    if let Some(c) = copied {
        out["copiedFrom"] = c;
    }
    Ok(out)
}

/// 読むだけで開く。人間のフィードバックも見られるよう、セッションでなくても読む。ロックは返り値が持つ。
/// 最後の欄は、`agent new` で作ったセッションかどうか。
/// `exclusive` はロックを排他にする（observe が増減の記録を書くため）。
/// セッションならキャッシュから作り直し、排他のロックを取ったときだけキャッシュを書き直す。
fn open_for_read(
    dir: &Path,
    exclusive: bool,
) -> Result<(Option<File>, World, CarSample, bool), String> {
    let lock = lock(dir, exclusive, false)?;
    let saved = read_saved(dir)?;
    let is_session = saved.is_session(lock.is_some());
    let cache = Cache::here(dir).filter(|_| is_session);
    let keep = cache.as_ref().filter(|_| exclusive);
    let Rebuilt {
        world,
        before,
        checkpoint,
    } = saved.rebuild(cache.as_ref(), keep);
    if let (Some(c), Some(bytes)) = (keep, checkpoint) {
        c.store(&bytes);
    }
    let hash = hash_text(&world);
    if let Some(recorded) = saved.saved_hash()
        && recorded != hash
    {
        eprintln!(
            "{STATE_FILE} の stateHash {recorded} と、再生した街のハッシュ {hash} が食い違う"
        );
    }
    Ok((lock, world, before, is_session))
}

/// 再現の手順を markdown にする。何も書かない。
fn export_markdown(dir: &Path) -> Result<String, String> {
    let lock = lock(dir, false, false)?;
    let saved = read_saved(dir)?;
    let cache = Cache::here(dir).filter(|_| saved.is_session(lock.is_some()));
    let world = saved.rebuild(cache.as_ref(), None).world;
    let hash = hash_text(&world);
    let record = saved.log.encode();
    let state_json = export::repro_state(
        &saved.state,
        saved.seed,
        saved.tick,
        saved.saved_hash().unwrap_or(&hash),
    );
    Ok(export::markdown(&export::Export {
        seed: saved.seed,
        tick: saved.tick,
        recorded_hash: saved.saved_hash(),
        replayed_hash: &hash,
        commands: saved.log.len(),
        record: &record,
        state_json: &state_json,
    }))
}

/// キャッシュの鍵（実行ファイルの xxh3）をいまの実行ファイルで決める。`main` の先頭で、ロックを待つ前に呼ぶ。
pub fn fix_build_key() {
    cache::build_key();
}

/// `agent` のあとの引数を受けて、標準出力に書く文字列を返す。
pub fn run(args: &[String]) -> Result<String, String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] | ["help" | "--help" | "-h"] => Ok(USAGE.trim_end().to_string()),
        ["new", dir, "--from", from] => {
            // 写し元がセッションなら、observe と同じく共有ロックを取ってから読む。
            let _from_lock = lock(Path::new(from), false, false)?;
            let saved = read_saved(Path::new(from))?;
            Ok(print(&new_session(dir, saved, Some(from))?))
        }
        ["new", dir, seed @ ..] if seed.len() <= 1 => {
            let seed = match seed {
                [seed] => parse_u64(seed, "種")?,
                _ => chizu_core::NEW_GAME_SEED,
            };
            let saved = Saved {
                state: Map::new(),
                seed,
                tick: 0,
                log: CommandLog::new(),
            };
            Ok(print(&new_session(dir, saved, None)?))
        }
        ["act", dir, commands, rest @ ..] => {
            let verbose = match rest {
                [] => false,
                ["--verbose"] => true,
                _ => return Err(USAGE.trim_end().to_string()),
            };
            let commands = read_commands(commands)?;
            let (mut s, mut world) = Session::open_for_write(Path::new(dir))?;
            let results = act(&mut world, &mut s.log, &commands, verbose);
            s.save(&world)?;
            Ok(print(&json!({
                "tick": s.tick,
                "results": results,
                "money": world.money().0,
                "stateHash": hash_text(&world),
            })))
        }
        ["advance", dir, ticks] => {
            let ticks = parse_u64(ticks, "tick 数")?;
            let (mut s, mut world) = Session::open_for_write(Path::new(dir))?;
            s.tick = s
                .tick
                .checked_add(ticks)
                .ok_or_else(|| "tick があふれる".to_string())?;
            // 読み込んだときに tick まで適用してあるので、続きを回す。キャッシュは進めた先の手前で取り直す。
            let mark = mark_of(s.tick, STOPPED_TICKS);
            let start = world.tick().0;
            if mark > start {
                replay(&mut world, &s.log, mark - start);
                s.checkpoint = s.cache.as_ref().map(|c| c.encode(&world, &s.log));
            }
            let now = world.tick().0;
            replay(&mut world, &s.log, s.tick - now);
            s.save(&world)?;
            Ok(print(&json!({
                "tick": s.tick,
                "time": clock_text(GameTime::at(world.tick())),
                "money": world.money().0,
                "stateHash": hash_text(&world),
            })))
        }
        ["observe", dir] => {
            let (_lock, world, before, is_session) = open_for_read(Path::new(dir), true)?;
            let mut seen = observe(&world, &before);
            attach_recent_riders(
                &mut seen,
                &read_saved(Path::new(dir))?,
                Path::new(dir),
                is_session,
            );
            let last = read_last_observe(Path::new(dir), is_session);
            let history = attach_utility_trends(&mut seen, last.as_ref());
            seen["sinceLastObserve"] =
                since_last_observe(Path::new(dir), &seen, last, is_session, &history)?;
            Ok(print(&seen))
        }
        ["export", dir] => export_markdown(Path::new(dir)),
        ["map", dir, x0, y0, x1, y1, rest @ ..] => {
            let coord = |s: &str, what: &str| {
                s.parse::<i64>()
                    .map_err(|e| format!("{what} {s:?} を読めない: {e}"))
            };
            let a = TilePos::new(coord(x0, "x0")?, coord(y0, "y0")?);
            let b = TilePos::new(coord(x1, "x1")?, coord(y1, "y1")?);
            let (mut scale, mut layer) = (1, map::MapLayer::Terrain);
            let mut options = rest.iter();
            while let Some(&option) = options.next() {
                match (option, options.next()) {
                    ("--scale", Some(&n)) => scale = parse_u64(n, "--scale")?,
                    ("--layer", Some(&name)) => layer = map::MapLayer::parse(name)?,
                    _ => return Err(USAGE.trim_end().to_string()),
                }
            }
            let (_lock, world, _, _) = open_for_read(Path::new(dir), false)?;
            map::render(&world, TileRect::from_corners(a, b), scale, layer)
        }
        _ => Err(USAGE.trim_end().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICKS_PER_DAY_FOR_TEST: u64 = chizu_core::TICKS_PER_DAY;

    const DAY: u64 = TICKS_PER_DAY_FOR_TEST;

    /// 車を持てない世帯の数と理由、多い所が、中核の読み取りと合う。共同の駐車場を置くと、範囲の中の世帯が借りて減る。
    #[test]
    fn observe_shows_carless_households_with_reasons_and_areas() {
        use crate::agent::test_world::{carless_world, place, run};
        let (mut w, _guard) = carless_world(2);
        let none = |o: &Value| o["households"]["none"].as_u64().unwrap();
        let o = parking(&w);
        let total = none(&o);
        assert!(total > 12, "世帯が足りない: {total}");
        assert_eq!(total, w.carless_households().len() as u64);
        // 家のある世帯は、枠の持ち方で過不足なく分かれる。車を持たない世帯は、車を持てない世帯に入らない
        let not_owning = o["households"]["notOwning"].as_u64().unwrap();
        assert!(not_owning > 0, "車を持たない世帯がいない");
        let p = w.population();
        let housed = p
            .household_ids()
            .filter(|h| p.home(*h).flatten().is_some())
            .count() as u64;
        assert_eq!(total + not_owning, housed);
        // 駐車場がないので、理由は範囲に駐車場がないだけ
        let reasons = &o["households"]["noneReasons"];
        assert_eq!(reasons["noLotInRange"], total);
        assert_eq!(reasons["full"], 0);
        assert_eq!(reasons["feeTooHigh"], 0);
        assert_eq!(reasons["waiting"], 0);
        let areas = o["carlessAreas"].as_array().unwrap();
        assert!(!areas.is_empty() && areas.len() <= CARLESS_AREA_LIMIT);
        // 世帯の多い順に並び、区切りは 8 の倍数で始まり、真ん中のマスは区切りの中にある
        let counts: Vec<u64> = areas
            .iter()
            .map(|a| a["households"].as_u64().unwrap())
            .collect();
        assert!(counts.windows(2).all(|c| c[0] >= c[1]), "{counts:?}");
        assert!(counts.iter().sum::<u64>() <= total);
        for a in areas {
            let (at, center) = (&a["at"], &a["center"]);
            assert_eq!(at[0].as_i64().unwrap() % 8, 0);
            assert_eq!(at[1].as_i64().unwrap() % 8, 0);
            assert_eq!(center[0].as_i64().unwrap(), at[0].as_i64().unwrap() + 4);
            assert_eq!(center[1].as_i64().unwrap(), at[1].as_i64().unwrap() + 4);
            assert_eq!(a["reasons"]["noLotInRange"], a["households"]);
        }
        // 平面の駐車場を置いて決め直しを待つと、12 世帯が借りて、残りは満車になる
        place(&mut w, ServiceKind::ParkingLot, 24);
        run(&mut w, 120);
        let o = parking(&w);
        assert_eq!(o["households"]["shared"], 12);
        let reasons = &o["households"]["noneReasons"];
        let sum: u64 = [
            "noLotInRange",
            "full",
            "feeTooHigh",
            "waiting",
            "lotNotOnRoad",
        ]
        .iter()
        .map(|k| reasons[k].as_u64().unwrap())
        .sum();
        assert_eq!(sum, none(&o), "理由の和が車を持てない世帯の数と違う");
        assert!(reasons["full"].as_u64().unwrap() > 0, "満車の世帯がいない");
        assert_eq!(reasons["waiting"], 0);
        let areas = o["carlessAreas"].as_array().unwrap();
        assert!(
            areas
                .iter()
                .any(|a| a["reasons"]["full"].as_u64().unwrap() > 0),
            "{areas:?}"
        );
    }

    /// 駅 a–b の区間運転を 4 本作った街。共有の区画の枠は 3 で、本数 1 以上の路線で分ける。
    fn four_short_turns() -> (World, Vec<chizu_core::LineId>) {
        use chizu_core::{Money, RoadKind, ServiceKind, StationId};
        let mut w = World::new_with_money(0, Money(100_000_000));
        let mut apply = |c: Command| assert_eq!(w.apply(&c), ApplyOutcome::Applied, "{c:?}");
        let t = |x, y| TilePos::new(x, y);
        apply(Command::BuildRoad {
            from: t(0, 10),
            to: t(100, 10),
            kind: RoadKind::Small,
        });
        for x in [12, 62, 92] {
            apply(Command::PlaceBuilding {
                kind: ServiceKind::Station,
                at: t(x, 9),
                rotation: 2,
            });
        }
        apply(Command::BuildRail {
            from: t(12, 8),
            to: t(53, 8),
        });
        apply(Command::BuildRail {
            from: t(62, 8),
            to: t(83, 8),
        });
        let st = |index| StationId {
            index,
            generation: 0,
        };
        for _ in 0..4 {
            apply(Command::CreateLine {
                from: st(0),
                to: st(1),
            });
        }
        let lines: Vec<_> = w.rail().lines().map(|(id, _)| id).collect();
        assert_eq!(lines.len(), 4);
        (w, lines)
    }

    fn set_trains(w: &mut World, line: chizu_core::LineId, trains: u8) {
        let c = Command::SetLineTrains { line, trains };
        assert_eq!(w.apply(&c), ApplyOutcome::Applied, "{c:?}");
    }

    /// 上限が 0 になった路線は、止まっていなくても haltedLines に理由つきで出る。
    /// 前の 3 本を走らせると、共有の区画の枠 3 を前の 3 本が使い、4 本目の上限が 0 になる。
    /// コマンドの前後で 4 本目が本数 1 で走っていたことにして、比べを確かめる。
    #[test]
    fn halted_lines_show_a_line_whose_cap_became_zero() {
        let (mut w, lines) = four_short_turns();
        for line in &lines[..3] {
            set_trains(&mut w, *line, 1);
        }
        let running = LineState {
            set: 1,
            stopped: false,
            cap: 3,
            turn_cap: 3,
            allowed: 1,
            running: 0,
        };
        let mut before = line_states(&w);
        before.insert(lines[3], running);
        let mut after = line_states(&w);
        after.get_mut(&lines[3]).unwrap().set = 1;
        let mut out = json!({});
        compare_lines(&mut out, &w, &before, &after);
        let halted = out["haltedLines"].as_array().unwrap();
        assert_eq!(halted.len(), 1, "{out}");
        assert_eq!(
            halted[0]["id"],
            id_json(lines[3].index, lines[3].generation)
        );
        assert_eq!(halted[0]["stopped"], false);
        assert_eq!(
            halted[0]["capReason"]["sharedWith"],
            json!(
                lines[..3]
                    .iter()
                    .map(|l| id_json(l.index, l.generation))
                    .collect::<Vec<_>>()
            )
        );
        assert!(out.get("removedTrains").is_none() && out.get("removedLines").is_none());
        assert_eq!(halted[0]["cap"], 3);
        assert_eq!(halted[0]["capAfter"], 0);
        assert!(out.get("loweredLines").is_none());
        // 走れるまま上限が下がった路線は loweredLines に出る
        let mut before = line_states(&w);
        let cap = before[&lines[0]].cap;
        before.get_mut(&lines[0]).unwrap().cap = cap + 2;
        let mut out = json!({});
        note_line_changes(&mut out, &w, &before);
        let lowered = out["loweredLines"].as_array().unwrap();
        assert_eq!(lowered.len(), 1, "{out}");
        assert_eq!(
            lowered[0]["line"],
            id_json(lines[0].index, lines[0].generation)
        );
        assert_eq!(lowered[0]["cap"], cap + 2);
        assert_eq!(lowered[0]["capAfter"], cap);
        assert!(out.get("haltedLines").is_none());
    }

    /// 本数 0 の路線は、見込みの上限が下がっても 0 になっても、haltedLines と loweredLines に出ない。
    /// 中核が `SetLineTrains` を断るときと同じく、走らせている路線だけを比べる。
    /// 2 本を走らせたところで 3 本目を走らせると、走っている 2 本の上限は下がり、本数 0 の 4 本目の見込みの上限は
    /// 0 になる。
    #[test]
    fn lines_without_trains_are_not_reported_halted_or_lowered() {
        let (mut w, lines) = four_short_turns();
        for line in &lines[..2] {
            set_trains(&mut w, *line, 1);
        }
        let before = line_states(&w);
        assert!(before[&lines[3]].cap > 0);
        set_trains(&mut w, lines[2], 1);
        assert_eq!(w.rail().line(lines[3]).unwrap().cap(), 0);
        let mut out = json!({});
        note_line_changes(&mut out, &w, &before);
        assert!(out.get("haltedLines").is_none(), "{out}");
        let lowered: Vec<&Value> = out["loweredLines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| &l["line"])
            .collect();
        let expected: Vec<Value> = lines[..2]
            .iter()
            .filter(|l| before[*l].cap > w.rail().line(**l).unwrap().cap())
            .map(|l| id_json(l.index, l.generation))
            .collect();
        assert!(!expected.is_empty());
        assert_eq!(lowered, expected.iter().collect::<Vec<_>>(), "{out}");
        // 走らせていた路線を 0 にしても、走らせるのをやめただけなので haltedLines に出ない。
        let before = line_states(&w);
        set_trains(&mut w, lines[0], 0);
        let mut out = json!({});
        note_line_changes(&mut out, &w, &before);
        assert!(out.get("haltedLines").is_none(), "{out}");
    }

    /// 1 日前（tick 0）の需要が 1,000 の控えで、いま tick 7200 の主の網を見る。
    fn trend_at(demand: u64, headroom: i128, past: &[(u64, u64)], tick: u64) -> Value {
        utility_trend(
            Some((tick, (demand, headroom, NET))),
            Some((2300, 1000)),
            &pasts(past, NET),
            true,
        )
    }

    /// 主の網の印。
    const NET: u64 = 7;

    fn pasts(past: &[(u64, u64)], net: u64) -> Vec<Past> {
        past.iter()
            .map(|&(tick, demand)| Past { tick, demand, net })
            .collect()
    }

    #[test]
    fn trend_of_growing_demand_gives_time_until_out() {
        // 1 日で需要が 1,000 から 1,500 へ。余りが 1,000 なら、あと 2 日 = 48 時間。
        let t = trend_at(1500, 1000, &[(0, 1000)], DAY);
        assert_eq!(t["state"], "shrinking");
        assert_eq!(t["basis"], "demandSameTimeYesterday");
        assert_eq!(t["demandBefore"], 1000);
        assert_eq!(t["demandGrowthPerDay"], 500);
        assert_eq!(t["ticksUntilOut"], 14_400);
        assert_eq!(t["hoursUntilOut"], 48.0);
        // 伸び 500 を人数にすると 500 × 1000 ÷ 2300 = 217.4 で、減る向きは切り下げて -218。
        assert_eq!(t["changePerDay"], -218);
    }

    #[test]
    fn trend_does_not_depend_on_supply_added_in_between() {
        // 余りは施設を足すと増えるが、見積もりに使うのは需要の伸びだけ。尽きるまでは余りに比例して延びる。
        let before = trend_at(1500, 1000, &[(0, 1000)], DAY);
        let after = trend_at(1500, 1000 + 3600, &[(0, 1000)], DAY);
        assert_eq!(before["demandGrowthPerDay"], after["demandGrowthPerDay"]);
        assert_eq!(after["state"], "shrinking");
        assert_eq!(after["ticksUntilOut"], 4600 * DAY / 500);
    }

    #[test]
    fn trend_ignores_a_short_burst_in_the_morning() {
        // 1 日前の同じ時刻と比べるので、直前 1 時間に需要が急に伸びても、1 日の伸びは小さいまま。
        // 直前の控え（朝 1 時間前の需要 900 → いま 1,010）を使うと、1 日に引き伸ばして 2,640 の伸びに見えてしまう。
        let past = [(0, 1000), (DAY - 300, 900)];
        let t = trend_at(1010, 5000, &past, DAY);
        assert_eq!(t["demandGrowthPerDay"], 10);
        assert_eq!(t["ticksUntilOut"], 5000 * DAY / 10);
    }

    #[test]
    fn trend_interpolates_between_samples_around_the_same_time_yesterday() {
        // 1 日前（tick 600）は、tick 0 の 1,000 と tick 1200 の 1,200 のあいだで、1,100。
        let t = trend_at(1600, 800, &[(0, 1000), (1200, 1200)], DAY + 600);
        assert_eq!(t["targetTick"], 600);
        assert_eq!(t["demandBefore"], 1100);
        assert_eq!(t["demandGrowthPerDay"], 500);
    }

    #[test]
    fn trend_of_flat_demand_does_not_run_out() {
        let t = trend_at(1000, 800, &[(0, 1000)], DAY);
        assert_eq!(t["state"], "notShrinking");
        assert!(t["ticksUntilOut"].is_null() && t["hoursUntilOut"].is_null());
        let t = trend_at(900, 800, &[(0, 1000)], DAY);
        assert_eq!(t["state"], "notShrinking");
        assert_eq!(t["demandGrowthPerDay"], -100);
    }

    #[test]
    fn trend_of_a_shortage_is_short() {
        let t = trend_at(1500, -40, &[(0, 1000)], DAY);
        assert_eq!(t["state"], "short");
        assert!(t["ticksUntilOut"].is_null());
    }

    #[test]
    fn trend_says_why_it_cannot_be_estimated() {
        let reason = |t: Value| {
            assert_eq!(t["state"], "unknown");
            assert!(t["basis"].is_null() && t["changePerDay"].is_null());
            t["reason"].as_str().unwrap().to_string()
        };
        // 控えを持たない（セッションではない）
        assert!(
            reason(utility_trend(
                Some((DAY, (1500, 1000, NET))),
                Some((2300, 1000)),
                &[],
                false
            ))
            .contains("控えがない")
        );
        // 街がまだ 1 日たっていない
        assert!(
            reason(trend_at(1500, 1000, &[(0, 1000)], DAY - 1)).contains("まだ 1 日たっていない")
        );
        // 1 日前をはさむ控えがない（いちばん古い控えが 1 日前より新しい、いちばん新しい控えが 1 日前より古い）
        assert!(
            reason(trend_at(1500, 1000, &[(100, 1000)], DAY)).contains("はさむ需要の控えがない")
        );
        assert!(
            reason(trend_at(1500, 1000, &[(0, 1000)], DAY + 5)).contains("はさむ需要の控えがない")
        );
        // はさむ控えが離れすぎている
        assert!(
            reason(trend_at(
                1500,
                1000,
                &[(0, 1000), (DAY / 2, 1100)],
                DAY / 4 + DAY
            ))
            .contains("離れていて")
        );
        // 1 日前の控えが別の網のもの（主の網が替わって、需要が飛んでいる）
        assert!(
            reason(utility_trend(
                Some((DAY, (1500, 1000, NET))),
                Some((2300, 1000)),
                &pasts(&[(0, 100)], NET + 1),
                true
            ))
            .contains("主の網が替わった")
        );
        // 人数が決まらない
        assert!(
            reason(utility_trend(
                Some((DAY, (1500, 1000, NET))),
                None,
                &pasts(&[(0, 1000)], NET),
                true
            ))
            .contains("headroomPeople が null")
        );
        // 主の網がない
        assert!(
            reason(utility_trend(
                None,
                Some((2300, 1000)),
                &pasts(&[(0, 1000)], NET),
                true
            ))
            .contains("主の網")
        );
    }

    #[test]
    fn demand_history_keeps_a_day_and_drops_the_future() {
        let s = |tick| DemandSample {
            tick,
            power: Some(NetDemand {
                demand: tick,
                net: NET,
            }),
            water: None,
        };
        let h = push_demand_sample(vec![s(0), s(1000), s(10_000)], s(9000));
        // 先の控え（tick 10,000）は捨てる。tick 0 は 9000 - 9000 = 0 で、まだ残る
        assert_eq!(h, vec![s(0), s(1000), s(9000)]);
        let h = push_demand_sample(h, s(9010));
        // 60 tick より近い控えは足さず、古いほうを残す（窓は 9010 まで進むので、tick 0 は捨てる）
        assert_eq!(h, vec![s(1000), s(9000)]);
        let h = push_demand_sample(h, s(9400));
        // 9400 - 9000 = 400 より古い控えは捨てる
        assert_eq!(h, vec![s(1000), s(9000), s(9400)]);
        // 同じ tick の控えは置き換える
        let mut again = s(9400);
        again.power = Some(NetDemand {
            demand: 1,
            net: NET,
        });
        let h = push_demand_sample(h, again);
        assert_eq!(h, vec![s(1000), s(9000), again]);
    }

    #[test]
    fn a_close_second_observe_keeps_the_sample_a_day_back() {
        // tick 14400 の 30 tick 後にもう一度 observe しても、14400 の控えは残り、
        // ちょうど 1 日後の tick 21600 で 1 日前（14400）の需要を見つけられる。
        let s = |tick, demand| DemandSample {
            tick,
            power: Some(NetDemand { demand, net: NET }),
            water: None,
        };
        let h = push_demand_sample(vec![], s(14_400, 1000));
        let h = push_demand_sample(h, s(14_430, 1001));
        let h = push_demand_sample(h, s(21_600, 1500));
        let past: Vec<Past> = h.iter().filter_map(|x| x.of("power")).collect();
        let t = utility_trend(
            Some((21_600, (1500, 1000, NET))),
            Some((2300, 1000)),
            &past,
            true,
        );
        assert_eq!(t["state"], "shrinking", "{t}");
        assert_eq!(t["targetTick"], 14_400);
        assert_eq!(t["demandBefore"], 1000);
    }

    fn shortage(at: (i64, i64), today: u32, yesterday: u32) -> ShortageRow {
        let full = |lots_full| LotMisses {
            lots_full,
            parked_elsewhere: 0,
        };
        ShortageRow {
            at,
            zone: Zone::Commercial,
            level: 1,
            spaces: 4,
            parked: 2,
            reserved: 1,
            today: full(today),
            yesterday: full(yesterday),
        }
    }

    /// 満車で車をやめた数の多い順で、同じなら位置の順。0 の建物は出さず、上位だけを出す。
    #[test]
    fn shortages_are_ranked_by_lots_full_then_position() {
        let rows = vec![
            shortage((9, 1), 1, 1),
            shortage((3, 8), 5, 0),
            shortage((3, 2), 0, 5),
            shortage((0, 0), 0, 0),
            shortage((7, 7), 9, 0),
        ];
        let out = rank_shortages(rows);
        let at: Vec<_> = out.iter().map(|v| v["at"].clone()).collect();
        assert_eq!(
            at,
            [json!([7, 7]), json!([3, 2]), json!([3, 8]), json!([9, 1])]
        );
        assert_eq!(out[0]["today"]["lotsFull"], 9);
        assert_eq!(out[1]["yesterday"]["lotsFull"], 5);
        let many: Vec<_> = (0..30).map(|i| shortage((i, 0), 1, 0)).collect();
        assert_eq!(rank_shortages(many).len(), SHORTAGE_LIMIT);
    }

    fn curb_wait(at: (i64, i64), waiting: u32, long: u32) -> CurbWaitRow {
        let b = |at| CurbBuilding {
            at,
            zone: Zone::Industrial,
            level: 2,
        };
        CurbWaitRow {
            at: (at.0 * TILE_MM, at.1 * TILE_MM),
            buildings: vec![b((at.0, at.1 - 1)), b((at.0, at.1 + 1))],
            waiting,
            long,
        }
    }

    /// 待っている人の多い順で、同じなら位置の順。上位 10 件だけを出す。
    #[test]
    fn crowds_are_ranked_by_people_then_position() {
        let mut crowds = BTreeMap::from([
            (TilePos::new(9, 1), 3),
            (TilePos::new(3, 8), 5),
            (TilePos::new(3, 2), 3),
        ]);
        assert_eq!(
            rank_crowds(&crowds),
            [
                json!({"at": [3, 8], "people": 5}),
                json!({"at": [3, 2], "people": 3}),
                json!({"at": [9, 1], "people": 3}),
            ]
        );
        crowds.extend((0..20).map(|x| (TilePos::new(x, 50), 1)));
        assert_eq!(rank_crowds(&crowds).len(), CROWD_LIMIT);
    }

    /// 待っている台数の多い順で、同じなら点の位置の順。上位だけを出し、台数の和は元の和を超えない。
    /// 向かい合う建物は、1 つの点の `buildings` に並ぶ。
    #[test]
    fn curb_waits_are_ranked_by_waiting_then_position() {
        let rows = vec![
            curb_wait((9, 1), 3, 1),
            curb_wait((3, 8), 5, 2),
            curb_wait((3, 2), 3, 0),
            curb_wait((7, 7), 9, 9),
        ];
        let total: u64 = rows.iter().map(|r| u64::from(r.waiting)).sum();
        let out = rank_curb_waits(rows);
        let at: Vec<_> = out.iter().map(|v| v["at"].clone()).collect();
        assert_eq!(
            at,
            [json!([7, 7]), json!([3, 8]), json!([3, 2]), json!([9, 1])]
        );
        assert_eq!(out[1]["waiting"], 5);
        assert_eq!(out[1]["long"], 2);
        assert_eq!(out[1]["buildings"].as_array().unwrap().len(), 2);
        assert_eq!(out[1]["buildings"][0]["zone"], "Industrial");
        assert_eq!(out[1]["buildings"][1]["at"], json!([3, 9]));
        let shown: u64 = out.iter().map(|v| v["waiting"].as_u64().unwrap()).sum();
        assert!(shown <= total);
        let many: Vec<_> = (0..30).map(|i| curb_wait((i, 0), 1, 0)).collect();
        let top = rank_curb_waits(many);
        assert_eq!(top.len(), CURB_WAIT_LIMIT);
        // 同じ台数なら、位置の小さい点が残る。
        assert_eq!(top[CURB_WAIT_LIMIT - 1]["at"], json!([9, 0]));
    }

    fn commands() -> Vec<Value> {
        serde_json::from_value(json!([
            {"type":"BuildRoad","from":[0,10],"to":[30,10],"kind":"Small"},
            {"type":"PaintZone","area":[[0,11],[30,16]],"zone":"Residential"},
            {"type":"BuyChunk","chunk":[5,5]},
            {"type":"SetTaxRate","zone":"Office","permille":999},
            {"type":"Fly"},
            {"type":"SetTaxRate","zone":"Office","permille":150},
        ]))
        .unwrap()
    }

    /// act で適用した街と、記録を種から再生し直した街が同じになる。
    #[test]
    fn act_matches_replay() {
        let seed = 7;
        let mut log = CommandLog::new();
        let mut world = World::new(seed);
        let results = act(&mut world, &mut log, &commands(), false);
        let outcomes: Vec<&str> = results
            .iter()
            .map(|r| r["outcome"].as_str().unwrap())
            .collect();
        assert_eq!(
            outcomes,
            [
                "Applied", "Applied", "Denied", "Invalid", "Invalid", "Applied"
            ]
        );
        assert_eq!(log.len(), 4);

        // 時間を進めてから、もう一度 act する。
        replay(&mut world, &log, 300);
        let more = [
            json!({"type":"BuildRoad","from":[30,10],"to":[30,40],"kind":"Medium"}),
            json!({"type":"UpgradeRoad","from":[0,10],"to":[30,10],"kind":"Large"}),
            json!({"type":"UpgradeRoad","from":[0,10],"to":[30,10],"kind":"Large"}),
        ];
        let results = act(&mut world, &mut log, &more, false);
        let outcomes: Vec<(&str, Option<&str>)> = results
            .iter()
            .map(|r| (r["outcome"].as_str().unwrap(), r["reason"].as_str()))
            .collect();
        assert_eq!(
            outcomes,
            [
                ("Applied", None),
                ("Applied", None),
                ("Denied", Some("RoadKindUnchanged"))
            ]
        );
        replay(&mut world, &log, 200);

        let log = CommandLog::decode(&log.encode()).unwrap();
        let mut again = World::new(seed);
        replay(&mut again, &log, 500);
        assert_eq!(again, world);
        assert_eq!(again.state_hash(), world.state_hash());
    }

    /// ヘルプの図と NotOwned のマスに使う敷地の求め方が、中核が置いた施設の範囲と同じになる。
    #[test]
    fn facility_tiles_match_the_core_site() {
        // 名所は始まりの街では建てられないので除く。
        for kind in ServiceKind::ALL
            .into_iter()
            .filter(|k| k.landmark().is_none())
        {
            for rotation in 0..4_u8 {
                let mut world = World::new(1);
                let mut log = CommandLog::new();
                // 道路に面するよう、向きごとに at から 1 歩先に、間口より長い道路を引く。
                let at = TilePos::new(20, 20);
                let (dx, dy) = [(0, -1), (1, 0), (0, 1), (-1, 0)][usize::from(rotation)];
                let (from, to) = if dx == 0 {
                    (TilePos::new(10, 20 + dy), TilePos::new(40, 20 + dy))
                } else {
                    (TilePos::new(20 + dx, 10), TilePos::new(20 + dx, 40))
                };
                let road = [
                    json!({"type":"BuildRoad","from":[from.x,from.y],"to":[to.x,to.y],"kind":"Small"}),
                ];
                act(&mut world, &mut log, &road, false);
                let place = [
                    json!({"type":"PlaceBuilding","kind":format!("{kind:?}"),"at":[at.x,at.y],"rotation":rotation}),
                ];
                let out = act(&mut world, &mut log, &place, false);
                assert_eq!(out[0]["outcome"], "Applied", "{kind:?} {rotation}: {out:?}");
                let area = world.facilities().last().unwrap().area;
                let mut expected: Vec<TilePos> = facility_tiles(kind, at, rotation);
                expected.sort_by_key(|t| (t.y, t.x));
                let mut actual: Vec<TilePos> = chizu_core::zone::tiles_of(area).collect();
                actual.sort_by_key(|t| (t.y, t.x));
                assert_eq!(expected, actual, "{kind:?} {rotation}");
            }
        }
    }

    /// 家と職場を車で行くほど（500m）離して置いた、長い 1 本道の街を、車が走っている朝のどこかまで進める。
    fn commuting_town(seed: u64) -> (World, CommandLog) {
        let line = chizu_core::world::highway_line(seed);
        let (x, y) = (line.start.x, line.start.y);
        let inward = -line.step.0 as i64;
        let at = |d: i64| x + inward * d;
        let mut log = CommandLog::new();
        let mut world = World::new(seed);
        let cmds: Vec<Value> = serde_json::from_value(json!([
            {"type":"BuildRoad","from":[x,y],"to":[at(185),y],"kind":"Medium"},
            {"type":"PaintZone","area":[[at(2),y+1],[at(20),y+6]],"zone":"Residential"},
            {"type":"PaintZone","area":[[at(150),y-6],[at(185),y-1]],"zone":"Industrial"},
            {"type":"PlaceBuilding","kind":"PowerPlant","at":[at(100),y+1],"rotation":0},
            {"type":"PlaceBuilding","kind":"WaterPump","at":[at(110),y+1],"rotation":0},
        ]))
        .unwrap();
        act(&mut world, &mut log, &cmds, false);
        let mut tick = 0;
        while tick < 5 * TICKS_PER_DAY_FOR_TEST {
            replay(&mut world, &log, 25);
            tick += 25;
            let day_tick = tick % TICKS_PER_DAY_FOR_TEST;
            if tick > 3 * TICKS_PER_DAY_FOR_TEST
                && day_tick > 2000
                && !world.car_sample().is_empty()
            {
                return (world, log);
            }
        }
        panic!("車が走らなかった");
    }

    fn saved_at(seed: u64, tick: u64, log: &CommandLog) -> Saved {
        Saved {
            state: Map::new(),
            seed,
            tick,
            log: log.clone(),
        }
    }

    /// キャッシュから作り直した街と車の見本は、種から再生したものと同じになる。
    /// キャッシュを書いたあとにコマンドを足し、時間を進めても同じである。
    #[test]
    fn rebuild_from_cache_matches_full_replay() {
        let seed = 42;
        let dir = std::env::temp_dir().join(format!("chizu-agent-cache-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cache = Cache::new(&dir, 1);
        let (mut world, mut log) = commuting_town(seed);
        let first = world.tick().0;
        let built = saved_at(seed, first, &log).rebuild(None, Some(&cache));
        assert_eq!(built.world, world);
        cache.store(&built.checkpoint.expect("キャッシュに書くものがない"));
        let cached = saved_at(seed, first, &log).rebuild(Some(&cache), Some(&cache));
        assert_eq!(cached.world, world);
        assert_eq!(cached.before, built.before);
        assert!(!built.before.is_empty(), "車が走っていない");
        // 書いたキャッシュと同じ街なら、書き直すものはない。
        assert!(cached.checkpoint.is_none());

        // キャッシュを書いた tick より後に、コマンドを足して進める。
        let more = [json!({"type":"SetTaxRate","zone":"Residential","permille":130})];
        act(&mut world, &mut log, &more, false);
        replay(&mut world, &log, 200 - STOPPED_TICKS);
        let before = world.car_sample();
        replay(&mut world, &log, STOPPED_TICKS);
        let second = world.tick().0;
        let cached = saved_at(seed, second, &log).rebuild(Some(&cache), Some(&cache));
        assert_eq!(cached.world, world);
        assert_eq!(cached.world.state_hash(), world.state_hash());
        assert_eq!(cached.before, before);
        assert!(cached.checkpoint.is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 過去の街のキャッシュを使って作った街は、種から再生した街と同じになる。
    /// キャッシュは日の変わり目に置かれ、tick が進んでコマンドが足されても使える。
    #[test]
    fn past_world_from_cache_matches_full_replay() {
        let seed = 7;
        let dir = std::env::temp_dir().join(format!("chizu-agent-past-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut log = CommandLog::new();
        log.record(
            chizu_core::Tick(0),
            chizu_core::Command::BuildRoad {
                from: TilePos::new(0, 10),
                to: TilePos::new(20, 10),
                kind: chizu_core::RoadKind::Small,
            },
        )
        .unwrap();
        let day = TICKS_PER_DAY;
        let mut tick = 0;
        for target in [day + 123, day * 2 + 5, day * 2 + 400] {
            tick = tick.max(target + 100);
            let saved = saved_at(seed, tick, &log);
            let got = world_at_past(&saved, &dir, target, true);
            let mut fresh = World::new(seed);
            replay(&mut fresh, &log, target);
            assert_eq!(got, fresh, "target {target}");
            log.record(
                chizu_core::Tick(tick),
                chizu_core::Command::SetTaxRate {
                    zone: chizu_core::ZoneKind::Residential,
                    permille: 120,
                },
            )
            .unwrap();
        }
        let key = cache::build_key().unwrap();
        let past = Cache::named(&dir, key, cache::PAST_CACHE_FILE);
        let w = past
            .load(seed, &log, day * 2 + 400)
            .expect("キャッシュがない");
        assert_eq!(w.tick().0, day * 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// new --from は写し元のキャッシュを使わず、記録を先頭から再生する。
    /// 写し元に、検査は通るが別の街の入ったキャッシュがあっても、写した街は記録の再生と同じになる。
    #[test]
    fn new_from_ignores_the_source_cache() {
        let seed = 42;
        let base = std::env::temp_dir().join(format!("chizu-agent-from-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (src, dst) = (base.join("src"), base.join("dst"));
        std::fs::create_dir_all(&src).unwrap();
        // 件数の同じ 2 つの記録。道路の長さだけが違う。
        let town = |len: i64| {
            let mut log = CommandLog::new();
            let mut world = World::new(seed);
            let cmds = [
                json!({"type":"BuildRoad","from":[0,0],"to":[len,0],"kind":"Medium"}),
                json!({"type":"PaintZone","area":[[0,1],[24,6]],"zone":"Residential"}),
            ];
            act(&mut world, &mut log, &cmds, false);
            replay(&mut world, &log, 300);
            (world, log)
        };
        let (real, log) = town(20);
        let (other, _) = town(30);
        assert_ne!(real.state_hash(), other.state_hash());
        // 別の街を、写し元の記録の先頭に合わせた見出しで書く。
        let cache = Cache::here(&src).expect("実行ファイルを読めない");
        cache.store(&cache.encode(&other, &log));
        let from = saved_at(seed, 400, &log);
        // 写し元のキャッシュを読めば、別の街から続けてしまう。
        let fooled = from.rebuild(Some(&cache), None).world;
        assert_ne!(fooled.state_hash(), {
            let mut w = World::new(seed);
            replay(&mut w, &log, 400);
            w.state_hash()
        });

        let made = new_session(dst.to_str().unwrap(), from, Some(src.to_str().unwrap())).unwrap();
        let mut fresh = World::new(seed);
        replay(&mut fresh, &log, 400);
        assert_eq!(made["stateHash"], hash_text(&fresh));
        // 写し先のキャッシュは、記録の再生と同じ街になる。
        let copied = saved_at(seed, 400, &log)
            .rebuild(Cache::here(&dst).as_ref(), None)
            .world;
        assert_eq!(copied, fresh);
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// 止まっている車を見分ける見本は、いまでなく `window` tick 前の車の位置である。
    #[test]
    fn sample_is_taken_a_window_before_now() {
        let seed = 42;
        let (world, log) = commuting_town(seed);
        let tick = world.tick().0;
        let saved = saved_at(seed, tick, &log);
        let Rebuilt {
            world: replayed,
            before,
            ..
        } = saved.rebuild_over(50, None, None);
        assert_eq!(replayed.state_hash(), world.state_hash());
        // 見本は 50 tick 前の車の位置で、別に 50 tick 手前まで再生した街の位置と一致する。
        let mut earlier = World::new(seed);
        replay(&mut earlier, &log, tick - 50);
        assert_eq!(before, earlier.car_sample());
        // 走っている車は 50 tick のあいだに動いているので、止まっているとは数えない。
        let now = replayed.car_sample();
        assert!(now.unmoved_since(&before) < now.len(), "車が動いていない");
    }
}
