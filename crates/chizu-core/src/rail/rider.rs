//! 乗る人（設計 3.10 の 4）。
//!
//! 駅まで歩き終えた人は、歩く移動（`Trip`）を休ませて、駅の待ち行列に入る（[`Rider`]）。移動の ID は休ませた
//! あいだも持ち続け、駅から歩き出すときに同じ ID で歩く移動を作り直す。住民と移動の結び付きを変えずに済む。
//!
//! - 待ち行列は（駅、路線、向き）ごとに、着いた順の並びで持つ。
//! - 列車が駅に着いたら、降りる駅がここの人を降ろし、待ち行列の先頭から定員まで乗せる。駅を出るときも、
//!   着いたあとに並んだ人を定員まで乗せる。
//! - 乗り換える人は、最初の路線を降りた駅で、乗り換え先の路線の待ち行列に入る。近くの別の駅で乗り換える人は、
//!   いったん歩く移動に戻り、その駅に着いてから入る。乗り換え先の路線で行けなくなっていれば、いる駅から
//!   行き先まで歩く。
//! - 降りた人と、待ちきれない人と、路線や駅や列車がなくなって乗れなくなった人は、[`Exit`] として呼ぶ側
//!   （[`World`](crate::world::World)）に渡し、駅の出入口から行き先へ歩く移動に戻してもらう。
//!
//! 路線の向きは、往復する路線では、最初の駅から終点へ向かう側を 0、戻る側を 1 とする。進路の前半が 0、
//! 後半が 1 である。環状の路線は 0 だけである。

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use super::bus::{BUS_CAPACITY, capacity};
use super::choice::StopInfo;
use super::fare::journey_fare;
use super::line::{RailLine, Step, StepKind};
use super::train::{DWELL_TICKS, Train};
use super::{LineId, Rail, RiderId, StationId, TrainId};
use crate::day_window::DayWindow;
use crate::id::{BuildingId, TripId};
use crate::movement::SidewalkPos;
use crate::service::Facility;
use crate::state_hash::{StateHash, StateHasher};
use crate::units::{Money, Tick};

/// 列車の定員（人）。小さめの地下鉄の車両と同じ 1 両 100 人の 4 両である。1 万人ほどの街でも、本数が足りなければ
/// 朝の列車が混むようにする。
pub const TRAIN_CAPACITY: usize = 400;

/// 駅に止まる時間を延ばすときの、1 tick に乗り降りできる人数。
pub const BOARDINGS_PER_TICK: usize = 20;

/// 待ち行列の先頭でこれより長く待った人は、歩きに切り替える（tick）。
pub const RAIL_GIVE_UP: u64 = 600;

/// 街の運賃の初期値。
pub const INITIAL_FARE: u16 = 5;

/// 運賃の上限。
pub const MAX_FARE: u16 = 20;

/// 運賃 1 円を、手段を選ぶ費用の秒に直す基準の重み。世帯ごとの重さは、これに蓄えで決まる倍率
/// （[`fare_weight_permille`]）を掛ける（設計 3.10 の「釣り合いの決め直し（#342）」と「運賃の重さの決め直し（#421）」）。
pub const FARE_SECONDS: u64 = 12;

/// 蓄えのない世帯が運賃を感じる倍率（‰）。
pub const FARE_WEIGHT_POOR_PERMILLE: u64 = 2_000;

/// 蓄えが `SAVINGS_FOR_FULL_BONUS` に届いた世帯が運賃を感じる倍率（‰）。
pub const FARE_WEIGHT_RICH_PERMILLE: u64 = 500;

/// 蓄え `savings` の世帯が運賃を感じる倍率（‰）。蓄えの割合（蓄えを `SAVINGS_FOR_FULL_BONUS` で割った百分率、0〜100）に
/// 比例して、[`FARE_WEIGHT_POOR_PERMILLE`] から [`FARE_WEIGHT_RICH_PERMILLE`] まで下げる。共同の駐車場の料金の
/// 払える上限（`car_place::fee_cap`）と同じ割合を使う。
pub fn fare_weight_permille(savings: Money) -> u64 {
    let full = crate::happiness::SAVINGS_FOR_FULL_BONUS.0;
    let percent = savings.0.clamp(0, full) * 100 / full;
    let percent = u64::try_from(percent).expect("蓄えの割合は 0 以上");
    FARE_WEIGHT_POOR_PERMILLE
        - (FARE_WEIGHT_POOR_PERMILLE - FARE_WEIGHT_RICH_PERMILLE) * percent / 100
}

/// 額 `money`（運賃や駐車場の料金）を、蓄え `savings` の世帯が手段を選ぶ費用の秒に直す。
pub fn money_seconds(money: u64, savings: Money) -> u64 {
    money * FARE_SECONDS * fare_weight_permille(savings) / 1_000
}

/// 乗り換え。最初の路線を [`RidePlan::alight`] で降り、駅 `board` から路線 `line` に向き `dir` で乗り換えて、駅
/// `alight` で降りる。`board` が降りた駅と違えば、そこまで歩く。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transfer {
    pub board: StationId,
    pub line: LineId,
    pub dir: u8,
    pub alight: StationId,
}

/// 鉄道で向かう移動の計画。駅 `board` から路線 `line` に向き `dir` で乗り、駅 `alight` で降りて、`to` まで歩く。
/// 乗り換えるときは、`alight` で降りて `transfer` の路線に乗り換え、`transfer` の `alight` で降りて歩く。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RidePlan {
    pub board: StationId,
    pub line: LineId,
    pub dir: u8,
    pub alight: StationId,
    /// 乗り換え。乗り換えは 1 回までである。
    pub transfer: Option<Transfer>,
    /// 最後に歩いて向かう行き先の出入口。
    pub to: SidewalkPos,
    /// 乗る駅まで歩く時間の見積もり（移動の秒）。駅に着いたときに、実際に歩いた時間と比べて数えるだけで
    /// （[`StationWalks`]）、状態ハッシュには入れない。
    pub walk_estimate: u32,
    /// 出てきた建物と、行き先の建物。駅を通る人の流れを数えるだけで（[`super::StationFlows`]）、状態ハッシュには入れない。
    pub origin: BuildingId,
    pub goal: BuildingId,
}

/// 駅で待っているか、列車に乗っている人。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rider {
    /// 休ませている歩く移動。降りたら同じ ID で歩く移動を作り直す。
    pub trip: TripId,
    /// 最初の区切りの出発の tick。
    pub started: Tick,
    pub plan: RidePlan,
    /// 何回目の乗車か（0 から数える）。
    pub leg: u8,
    /// 歩いて着いた駅の出入口。1 回目の乗車を待つあいだに乗れなくなったときは、ここから歩く。乗り換える駅で
    /// 待つ人は、その駅の出入口から歩く（[`Rider::waiting_exit`]）。
    pub door: SidewalkPos,
    /// 待ち行列に入った tick。
    pub since: u64,
    /// 乗っている列車。待っているあいだは `None`。
    pub train: Option<TrainId>,
}

impl Rider {
    /// いまの乗車の（乗る駅、路線、向き、降りる駅）。2 回目の乗車は、乗り換える駅から乗り換え先の路線に乗る。
    pub fn leg_route(&self) -> (StationId, LineId, u8, StationId) {
        match (self.leg, self.plan.transfer) {
            (0, _) | (_, None) => (
                self.plan.board,
                self.plan.line,
                self.plan.dir,
                self.plan.alight,
            ),
            (_, Some(t)) => (t.board, t.line, t.dir, t.alight),
        }
    }

    /// いま並ぶか並んでいる待ち行列。
    pub fn queue_key(&self) -> QueueKey {
        let (s, l, d, _) = self.leg_route();
        (s, l, d)
    }

    /// 待っているあいだに乗れなくなったときに、どこから歩くか。乗り換える駅で待つ人は、その駅から歩く。
    pub fn waiting_exit(&self) -> ExitFrom {
        if self.leg == 0 {
            ExitFrom::Waiting(self.door, self.plan.board)
        } else {
            ExitFrom::Station(self.leg_route().0)
        }
    }
}

/// 歩きに戻る人が、どこから歩くか。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitFrom {
    /// この出入口から歩く。
    Door(SidewalkPos),
    /// この出入口から入って駅で待っていた人が、その駅の出入口のどれかから歩く。
    Waiting(SidewalkPos, StationId),
    /// この駅の出入口から歩く。
    Station(StationId),
    /// この敷地の駅の出入口から歩く。取り壊した駅で乗り換えを待っていた人に使う。
    Site(Facility),
    /// 歩き出せる駅がない。行き先に着いたことにする（3.6 の救済と同じ）。
    Nowhere,
}

/// 鉄道を離れて歩きに戻る人。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exit {
    pub trip: TripId,
    pub started: Tick,
    pub to: SidewalkPos,
    pub from: ExitFrom,
    /// 列車に乗ったか。待ちきれずに歩いた人と、乗る前に路線がなくなった人は偽である。乗り換える駅で待っていて
    /// 歩いた人は、1 本目に乗ったので真である。
    pub rode: bool,
    /// 計画のどの乗車も路線バスか。
    pub bus: bool,
    /// 別の駅まで歩いて乗り換える人の計画。`to` の代わりに、[`Transfer::board`] の出入口まで歩く。
    pub change: Option<RidePlan>,
}

/// 駅まで歩いた人の数と、実際に歩いた時間と見積もりの和。始まりからの積み上げである。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StationWalks {
    /// 家か出先から駅に歩いて着き、待ち行列に入った人の数。乗り換える人は数えない。
    pub walks: u64,
    /// 出発から駅の出入口に着くまでの tick の和。
    pub walked_ticks: u64,
    /// 手段を選んだときの、駅まで歩く時間の見積もり（移動の秒）の和。
    pub estimated_ticks: u64,
}

impl StationWalks {
    /// 実際に歩いた時間の平均（tick）。歩いて着いた人がいなければ `None`。
    pub fn average_walked(&self) -> Option<u64> {
        self.walked_ticks.checked_div(self.walks)
    }

    /// 実際に歩いた時間の平均から、見積もりの平均を引いた値（tick）。正なら見積もりより長く歩いた。
    pub fn average_gap(&self) -> Option<i64> {
        let n = i128::from(self.walks);
        let gap =
            (i128::from(self.walked_ticks) - i128::from(self.estimated_ticks)).checked_div(n)?;
        Some(i64::try_from(gap).expect("ずれがあふれた"))
    }
}

/// 乗る人の読み取り用の数。直近 24 時間と書いたもののほかは始まりからの積み上げである。状態ハッシュには入れない。
/// ただし、路線ごとの直近 24 時間に乗った回数は、街の目標（[`crate::world::goals`]）の判定に使う。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RideTally {
    /// 乗った回数。乗り換えも 1 回に数える。
    pub boarded: u64,
    /// 降りた回数。
    pub alighted: u64,
    /// 待ち行列の先頭で [`RAIL_GIVE_UP`] tick より長く待ち、歩きに切り替えた人。
    pub gave_up: u64,
    /// 路線、駅、列車がなくなって、乗る前か途中で歩きに戻った人。
    pub evicted: u64,
    /// 運賃の収入の合計。
    pub fares: i64,
    /// 路線ごとの乗った回数。
    pub line_boarded: BTreeMap<LineId, u64>,
    /// 路線ごとの、直近 24 時間に乗った回数と運賃の収入。なくなった路線の分は消す。
    pub line_day: BTreeMap<LineId, (DayWindow, DayWindow)>,
    /// 駅ごとの、乗った回数と降りた回数。
    pub station_counts: BTreeMap<StationId, (u64, u64)>,
    /// 駅ごとの、直近 24 時間に乗った回数と降りた回数。
    pub station_day: BTreeMap<StationId, (DayWindow, DayWindow)>,
    /// 駅で乗るまでに待った tick の合計と、その人数。
    pub wait_ticks: u64,
    /// 直近 24 時間の運賃の収入。
    pub fare_day: DayWindow,
    /// 乗り換えた回数。最初の路線を降りて、乗り換え先の路線の待ち行列に入った数である。
    pub transfers: u64,
    /// 駅ごとの、その駅で乗り換え先の路線の待ち行列に入った回数。
    pub station_transfers: BTreeMap<StationId, u64>,
    /// 路線ごとの、乗り換えてその路線の待ち行列に入った回数。
    pub line_transfers: BTreeMap<LineId, u64>,
    /// 駅ごとの、歩いて着いた人と、実際に歩いた時間と見積もり。
    pub station_walks: BTreeMap<StationId, StationWalks>,
    /// 直前の列車かバスに乗りきれずに人が残った待ち行列ごとの、その列車が出た tick と、残った人のうち
    /// 同じ tick に並んだ人の数。このとき並んでいた人が、乗り損ねた人である（[`Rail::missed_in`]）。
    left_at: BTreeMap<QueueKey, (u64, usize)>,
    /// 駅ごとの、直近 24 時間に 1 本でも乗り損ねた人の数。同じ人が続けて乗り損ねても 1 人と数える。
    pub station_missed: BTreeMap<StationId, DayWindow>,
}

impl RideTally {
    /// 駅 `id` の、tick `now` までの 24 時間に乗り損ねた人の数。
    pub fn missed_last_day(&self, id: StationId, now: Tick) -> u64 {
        self.station_missed.get(&id).map_or(0, |d| d.sum(now.0))
    }

    /// 駅 `id` の、tick `now` までの 24 時間に乗った回数と降りた回数。
    pub fn station_last_day(&self, id: StationId, now: Tick) -> (u64, u64) {
        self.station_day
            .get(&id)
            .map_or((0, 0), |(on, off)| (on.sum(now.0), off.sum(now.0)))
    }

    /// tick `now` までの 24 時間に、残っている路線の列車とバスに乗った回数。乗り換えも 1 回に数える。
    pub fn boarded_last_day(&self, now: Tick) -> u64 {
        self.line_day.values().map(|(on, _)| on.sum(now.0)).sum()
    }

    /// tick `now` までの 24 時間の運賃の収入。
    pub fn fares_last_day(&self, now: Tick) -> i64 {
        i64::try_from(self.fare_day.sum(now.0)).expect("運賃の収入があふれた")
    }

    /// 路線 `line` の、tick `now` までの 24 時間に乗った回数と運賃の収入。
    pub fn line_last_day(&self, line: LineId, now: Tick) -> (u64, i64) {
        self.line_day.get(&line).map_or((0, 0), |(on, fares)| {
            let fares = i64::try_from(fares.sum(now.0)).expect("運賃の収入があふれた");
            (on.sum(now.0), fares)
        })
    }

    /// 路線 `line` に 1 人が運賃 `fare` を払って乗った。
    fn add_boarding(&mut self, now: u64, line: LineId, fare: u16) {
        self.boarded += 1;
        *self.line_boarded.entry(line).or_default() += 1;
        let day = self.line_day.entry(line).or_default();
        day.0.add(now, 1);
        day.1.add(now, u64::from(fare));
        self.fare_day.add(now, u64::from(fare));
        self.fares += i64::from(fare);
    }
}

/// 待ち行列の鍵。（駅、路線、向き）。
pub type QueueKey = (StationId, LineId, u8);

impl RailLine {
    /// 進路の要素 `i` が、往復の行き（0）と帰り（1）のどちらにあるか。環状の路線は 0 である。
    pub(crate) fn half(&self, i: u32) -> u8 {
        if self.looped {
            0
        } else {
            u8::from(i >= self.len() / 2)
        }
    }

    /// 要素 `i` に着いた列車に乗る人の向き。終点では折り返した先の向きになる。
    pub(crate) fn board_dir_at_arrival(&self, i: u32) -> u8 {
        let h = self.half(i);
        if self.step(i).kind == StepKind::Terminal {
            1 - h
        } else {
            h
        }
    }

    /// 駅 `station` で向き `dir` に乗る人が待つホームに、列車が着く要素。
    pub fn boarding_step(&self, station: StationId, dir: u8) -> Option<&Step> {
        (0..self.len())
            .filter(|i| self.step(*i).is_stop() && self.step(*i).station == Some(station))
            .find(|i| self.board_dir_at_arrival(*i) == dir)
            .map(|i| self.step(i))
    }

    /// 止まる要素の番号を、進路の順に並べたもの。
    pub(crate) fn stops(&self) -> Vec<u32> {
        (0..self.len())
            .filter(|i| self.step(*i).is_stop())
            .collect()
    }

    /// 要素 `i` が、止まる要素の何番目か。
    pub(crate) fn stop_order(&self, i: u32) -> Option<usize> {
        if !self.step(i).is_stop() {
            return None;
        }
        Some((0..i).filter(|j| self.step(*j).is_stop()).count())
    }

    /// 駅 `from` で向き `dir` に乗り、駅 `to` で降りられるなら、乗る所と降りる所の、止まる要素の順の番号。
    pub(crate) fn direct(&self, from: StationId, to: StationId, dir: u8) -> Option<(usize, usize)> {
        if from == to {
            return None;
        }
        let stops = self.stops();
        let m = stops.len();
        let k = (0..m).find(|k| {
            let i = stops[*k];
            self.step(i).station == Some(from) && self.board_dir_at_arrival(i) == dir
        })?;
        for d in 1..m {
            let j = (k + d) % m;
            let s = self.step(stops[j]);
            if s.station == Some(to) {
                return Some((k, j));
            }
            if s.kind == StepKind::Terminal {
                return None;
            }
        }
        None
    }
}

/// 止まる要素ごとの、そこに着いてから次に止まる要素に着くまでの時間（tick）の見込み。止まる時間と減速と加速の遅れ、
/// 終点の折り返しの時間を含む（[`RailLine::round_trip_ticks`] を止まる要素ごとに分けたもの）。
pub(crate) fn estimate_segments(line: &RailLine) -> Vec<u32> {
    let stops = line.stops();
    let m = stops.len();
    let mut out = Vec::with_capacity(m);
    for k in 0..m {
        let (a, b) = (stops[k], stops[(k + 1) % m]);
        let mut t = line.stop_ticks(a);
        let mut i = a;
        loop {
            i = line.next(i);
            t += line.run_ticks(i);
            if i == b {
                break;
            }
        }
        out.push(u32::try_from(t).unwrap_or(u32::MAX));
    }
    out
}

impl Rail {
    /// 乗る人を ID の順に返す。
    pub fn riders(&self) -> impl Iterator<Item = (RiderId, &Rider)> {
        self.riders.iter()
    }

    pub fn rider(&self, id: RiderId) -> Option<&Rider> {
        self.riders.get(id)
    }

    /// 乗る人の数。
    pub fn rider_count(&self) -> usize {
        self.riders.iter().count()
    }

    /// 休ませている移動 `trip` の乗る人。
    pub fn rider_of(&self, trip: TripId) -> Option<RiderId> {
        self.by_trip.get(&trip).copied()
    }

    /// 駅の待ち行列。（駅、路線、向き）の順に返す。
    pub fn queues(&self) -> impl Iterator<Item = (&QueueKey, &VecDeque<RiderId>)> {
        self.queues.iter()
    }

    /// 列車 `id` に乗っている人。
    pub fn aboard(&self, id: TrainId) -> &[RiderId] {
        self.aboard.get(&id).map_or(&[], Vec::as_slice)
    }

    /// 直前に乗りきれずに人が残った（駅、路線、向き）。
    pub fn left_behind(&self) -> &BTreeSet<QueueKey> {
        &self.left_behind
    }

    /// 待ち行列 `key` で待っている人のうち、直前の列車かバスに乗り損ねた人の数。並びの先頭からこの数の人である。
    pub fn missed_in(&self, key: &QueueKey) -> usize {
        let Some(&(at, same_tick)) = self.ride_tally.left_at.get(key) else {
            return 0;
        };
        // 列車が出たあとの同じ tick に、別の列車から乗り換えて並ぶ人がいる。その人は数えない
        let before = self.queued_before(key, at);
        before + same_tick.min(self.queued_before(key, at + 1) - before)
    }

    /// 駅 `id` で待っている人のうち、直前の列車かバスに乗り損ねた人の数。
    pub fn missed_at(&self, id: StationId) -> usize {
        let keys = self.ride_tally.left_at.keys().filter(|k| k.0 == id);
        keys.map(|k| self.missed_in(k)).sum()
    }

    /// 待ち行列 `key` に、tick `at` より前に並んだ人の数。
    fn queued_before(&self, key: &QueueKey, at: u64) -> usize {
        self.queues.get(key).map_or(0, |q| {
            q.partition_point(|r| self.riders.get(*r).is_some_and(|x| x.since < at))
        })
    }

    /// 待ち行列 `key` の列車かバスが `now` に出た。乗りきれずに残った人がいるかを覚え、新しく乗り損ねた人を数える。
    pub(super) fn note_left_behind(&mut self, key: QueueKey, now: u64) {
        let left = self.queues.get(&key).map_or(0, VecDeque::len);
        if left == 0 {
            self.left_behind.remove(&key);
            self.ride_tally.left_at.remove(&key);
            return;
        }
        // 前の列車にも乗り損ねた人は、もう数えてある
        let again = self.missed_in(&key);
        self.left_behind.insert(key);
        let same_tick = left - self.queued_before(&key, now);
        self.ride_tally.left_at.insert(key, (now, same_tick));
        let day = self.ride_tally.station_missed.entry(key.0).or_default();
        day.add(now, (left - again) as u64);
    }

    /// 駅 `id` で待っている人の数。路線と向きによらない合計である。
    pub fn waiting_at(&self, id: StationId) -> usize {
        self.queues
            .iter()
            .filter(|((s, _, _), _)| *s == id)
            .map(|(_, q)| q.len())
            .sum()
    }

    /// 路線 `id` を走る列車のうち、いちばん混んだ列車の乗車率（‰）。画面の主題図と知らせ、chizu-cli が読む。
    /// 走る列車がなければ 0 である。
    pub fn line_load_permille(&self, id: LineId) -> u64 {
        let trains = self.trains().filter(|(_, t)| t.line == id).map(|(t, _)| t);
        let buses = self.buses().filter(|(_, b)| b.line == id).map(|(b, _)| b);
        trains
            .chain(buses)
            .map(|t| self.train_load_permille(t))
            .max()
            .unwrap_or(0)
    }

    /// 列車 `id` の乗車率（‰）。
    pub fn train_load_permille(&self, id: TrainId) -> u64 {
        let room = if id.is_bus() {
            BUS_CAPACITY
        } else {
            TRAIN_CAPACITY
        };
        (self.aboard(id).len() * 1000 / room) as u64
    }

    /// 列車 `id` が、いちばん後に駅に止まった tick。まだ止まっていなければ `None`。
    pub fn last_stop_at(&self, id: TrainId) -> Option<u64> {
        self.last_stop.get(&id).map(|(_, at)| *at)
    }

    /// 乗る人の読み取り用の数。
    pub fn ride_tally(&self) -> &RideTally {
        &self.ride_tally
    }

    /// 歩きに戻る人を取り出す。
    pub(crate) fn take_exits(&mut self) -> Vec<Exit> {
        std::mem::take(&mut self.exits)
    }

    /// この前に取り出してから集めた運賃を取り出す。
    pub(crate) fn take_fares(&mut self) -> Money {
        Money(std::mem::take(&mut self.fare_due))
    }

    /// 駅 `from` から路線 `line` に向き `dir` で乗り、駅 `to` で降りられるか。駅と路線があり、路線が止まっておらず、
    /// 同じ向きで 2 つの駅を結ぶときである。
    fn can_ride(&self, from: StationId, line: LineId, dir: u8, to: StationId) -> bool {
        self.stations.get(from).is_some()
            && self
                .lines
                .get(line)
                .is_some_and(|l| !l.stopped && l.direct(from, to, dir).is_some())
            || self.bus_direct(line, from, to, dir).is_some()
    }

    /// 乗り換え `t` を使えるか。
    fn can_transfer(&self, t: &Transfer) -> bool {
        self.can_ride(t.board, t.line, t.dir, t.alight)
    }

    /// 駅まで歩き終えた人を、`leg` 回目の乗車の待ち行列に入れる。乗れない計画（駅、路線がない、止まった路線、向きの合わない駅）
    /// なら、その場で歩きに戻す。乗り換える計画は、乗り換え先の路線にも乗れなければ歩きに戻す。
    pub(crate) fn add_rider(
        &mut self,
        trip: TripId,
        started: Tick,
        (plan, leg): (RidePlan, u8),
        door: SidewalkPos,
        now: u64,
    ) {
        let rider = Rider {
            trip,
            started,
            plan,
            leg,
            door,
            since: now,
            train: None,
        };
        let id = self.riders.insert(rider);
        self.by_trip.insert(trip, id);
        if leg > 0 {
            if plan.transfer.is_some_and(|t| self.can_transfer(&t)) {
                self.queue_transfer(id);
            } else {
                self.ride_tally.evicted += 1;
                self.evict(id, ExitFrom::Door(door), true);
            }
            return;
        }
        let w = self.ride_tally.station_walks.entry(plan.board).or_default();
        w.walks += 1;
        w.walked_ticks += now.saturating_sub(started.0);
        w.estimated_ticks += u64::from(plan.walk_estimate);
        let ok = self.can_ride(plan.board, plan.line, plan.dir, plan.alight)
            && plan.transfer.is_none_or(|t| self.can_transfer(&t));
        if ok {
            self.queues
                .entry((plan.board, plan.line, plan.dir))
                .or_default()
                .push_back(id);
        } else {
            self.ride_tally.evicted += 1;
            self.evict(id, ExitFrom::Door(door), false);
        }
    }

    /// 休ませている移動 `trip` の乗る人を、歩きに戻さずに消す。住民の移動を取りやめるときに使う。
    pub(crate) fn drop_rider(&mut self, trip: TripId) {
        let Some(id) = self.by_trip.remove(&trip) else {
            return;
        };
        let Some(r) = self.riders.remove(id) else {
            return;
        };
        match r.train {
            Some(t) => {
                if let Some(list) = self.aboard.get_mut(&t) {
                    list.retain(|x| *x != id);
                    if list.is_empty() {
                        self.aboard.remove(&t);
                    }
                }
            }
            None => {
                let key = r.queue_key();
                if let Some(q) = self.queues.get_mut(&key) {
                    q.retain(|x| *x != id);
                    if q.is_empty() {
                        self.queues.remove(&key);
                    }
                }
            }
        }
    }

    /// 乗る人 `id` を消して、`from` から歩きに戻す。待ち行列と列車の並びからは、呼ぶ側が外しておく。
    /// 読み取り用の数は呼ぶ側で数える。
    pub(super) fn evict(&mut self, id: RiderId, from: ExitFrom, rode: bool) {
        // バス停は、使う路線がなくなると人を歩きに戻す前に消えるので、位置に直しておく。
        let from = match from {
            ExitFrom::Station(s) if s.is_bus() => self.bus_stop_exit(s),
            other => other,
        };
        let r = self.riders.remove(id).expect("乗る人がいない");
        self.by_trip.remove(&r.trip);
        self.exits.push(Exit {
            trip: r.trip,
            started: r.started,
            to: r.plan.to,
            from,
            rode,
            bus: r.plan.line.is_bus() && r.plan.transfer.is_none_or(|t| t.line.is_bus()),
            change: None,
        });
    }

    /// 列車を消す。乗っていた人は、列車が止まっている駅か次に止まる駅（なければ列車のいる線路にいちばん近い駅）で
    /// 降りたことにする。
    pub(crate) fn drop_train(&mut self, id: TrainId) {
        self.drop_train_on(id, None);
    }

    /// [`Rail::drop_train`] と同じだが、`old` があれば、乗っていた人の降りる駅をその路線の進路で探す。進路を替えた
    /// 直後に新しい進路に置けずに消える列車は、位置が前の進路の番号のままなので、前の進路を渡す。
    pub(crate) fn drop_train_on(&mut self, id: TrainId, old: Option<&RailLine>) {
        let Some(t) = self.trains.get(id).copied() else {
            return;
        };
        self.last_stop.remove(&id);
        let riders = self.aboard.remove(&id).unwrap_or_default();
        if !riders.is_empty() {
            let from = self
                .drop_station(&t, old)
                .map_or(ExitFrom::Nowhere, ExitFrom::Station);
            for r in riders {
                self.ride_tally.evicted += 1;
                self.evict(r, from, true);
            }
        }
        self.trains.remove(id);
    }

    /// 消える列車の乗客が降りる駅。いま止まっている駅、次に止まる駅、列車のいる線路にいちばん近い駅の順に探す。
    /// 進路は `old` があればそれを、なければ列車の路線のいまの進路を使う。
    fn drop_station(&self, t: &Train, old: Option<&RailLine>) -> Option<StationId> {
        if let Some(line) = old.or_else(|| self.lines.get(t.line))
            && (t.pos as usize) < line.path.len()
        {
            let here = line.step(t.pos);
            let alive = |s: Option<StationId>| s.filter(|s| self.stations.get(*s).is_some());
            // 要素の先の端にいて駅があれば、その駅に止まっている。終点で折り返したあとの要素（`depart` の
            // `Pass`）も駅を持つ。
            if t.offset >= here.len
                && let Some(s) = alive(here.station)
            {
                return Some(s);
            }
            for i in stops_ahead(line, t) {
                if let Some(s) = alive(line.step(i).station) {
                    return Some(s);
                }
            }
        }
        let at = self
            .tracks
            .get(t.track)
            .and_then(|tr| self.nodes.get(tr.a))
            .map(|n| n.tile)?;
        self.stations
            .iter()
            .map(|(id, s)| {
                let c = s.area.min;
                let (dx, dy) = (i128::from(c.x - at.x), i128::from(c.y - at.y));
                (dx * dx + dy * dy, id)
            })
            .min()
            .map(|(_, id)| id)
    }

    /// 列車 `train` に、待ち行列 `key` の先頭から定員まで乗せ、乗せた人数を返す。
    pub(super) fn board(&mut self, train: TrainId, key: QueueKey, now: u64) -> usize {
        let Some(q) = self.queues.get_mut(&key) else {
            return 0;
        };
        let list = self.aboard.entry(train).or_default();
        let mut n = 0;
        let room = capacity(key.1);
        while list.len() < room {
            let Some(id) = q.pop_front() else {
                break;
            };
            let r = self.riders.get_mut(id).expect("乗る人がいない");
            r.train = Some(train);
            list.push(id);
            n += 1;
            // 乗り換えるときは、前の路線の運賃を払ってあるので、高くなる分だけを足す。
            let fare = self.fares.of(key.1);
            let paid = if r.leg == 0 {
                fare
            } else {
                let first = self.fares.of(r.plan.line);
                journey_fare(first, fare) - first
            };
            self.fare_due += i64::from(paid);
            self.ride_tally.add_boarding(now, key.1, paid);
            self.ride_tally.wait_ticks += now.saturating_sub(r.since);
            self.ride_tally.station_counts.entry(key.0).or_default().0 += 1;
            let day = self.ride_tally.station_day.entry(key.0).or_default();
            day.0.add(now, 1);
        }
        if list.is_empty() {
            self.aboard.remove(&train);
        }
        if q.is_empty() {
            self.queues.remove(&key);
        }
        n
    }

    /// 列車 `id` が止まる要素に着いたときの乗り降り。降りる駅がここの人を降ろし、待っている人を乗せ、
    /// 止まる時間（tick）を返す。乗り降りが多ければ、1 tick に [`BOARDINGS_PER_TICK`] 人ずつで延ばす。
    /// 終点では、乗っている人をみな降ろす。区間の時間も測る。
    pub(crate) fn serve_arrival(&mut self, id: TrainId, now: u64, board: bool) -> u16 {
        let t = *self.trains.get(id).expect("列車がない");
        let line = self.lines.get(t.line).expect("列車の路線がない");
        let step = *line.step(t.pos);
        let k = line.stop_order(t.pos);
        let board_dir = line.board_dir_at_arrival(t.pos);
        let stops = line.stops().len();
        // 前に止まった所から、ここまでの時間を 1/4 の重みで混ぜる。
        if let Some(k) = k {
            if let Some((prev, at)) = self.last_stop.get(&id).copied()
                && (prev + 1) % stops == k
            {
                let took = u32::try_from(now.saturating_sub(at)).unwrap_or(u32::MAX);
                let line = self.lines.get_mut(t.line).expect("列車の路線がない");
                if let Some(seg) = line.seg_ticks.get_mut(prev) {
                    *seg = mix(*seg, took);
                }
            }
            self.last_stop.insert(id, (k, now));
        }
        let Some(s) = step.station else {
            return DWELL_TICKS;
        };
        let call = StopInfo {
            station: s,
            board_dir,
            terminal: step.kind == StepKind::Terminal,
        };
        let moved = self.exchange_if(id, t.line, call, now, board);
        let busy = moved.div_ceil(BOARDINGS_PER_TICK);
        DWELL_TICKS.max(u16::try_from(busy).unwrap_or(u16::MAX))
    }

    /// 停留所に着いた列車かバス `id` の乗り降りをし、乗り降りした人数を返す。終点では、乗っている人をみな降ろす。`board` が
    /// 偽なら乗せない。
    pub(super) fn exchange_if(
        &mut self,
        id: TrainId,
        line: LineId,
        c: StopInfo,
        now: u64,
        board: bool,
    ) -> usize {
        let (s, terminal) = (c.station, c.terminal);
        let aboard = self.aboard.remove(&id).unwrap_or_default();
        let (out, stay): (Vec<RiderId>, Vec<RiderId>) = aboard
            .into_iter()
            .partition(|r| terminal || self.riders.get(*r).is_some_and(|x| x.leg_route().3 == s));
        let alighted = out.len();
        for r in out {
            self.ride_tally.alighted += 1;
            self.ride_tally.station_counts.entry(s).or_default().1 += 1;
            let day = self.ride_tally.station_day.entry(s).or_default();
            day.1.add(now, 1);
            let x = *self.riders.get(r).expect("乗る人がいない");
            match x.plan.transfer {
                Some(t) if x.leg == 0 && x.plan.alight == s => self.transfer(r, s, &t, now),
                _ => {
                    if x.leg_route().3 == s {
                        self.journeys.add(&x.plan, now);
                    }
                    self.evict(r, ExitFrom::Station(s), true);
                }
            }
        }
        if !stay.is_empty() {
            self.aboard.insert(id, stay);
        }
        let boarded = if board {
            self.board(id, (s, line, c.board_dir), now)
        } else {
            0
        };
        alighted + boarded
    }

    /// 駅 `at` で降りた人 `id` を、乗り換え `t` の路線の待ち行列に入れる。別の駅で乗り換えるなら、そこまで歩かせる。
    /// 乗り換え先の路線で行けなくなっていれば、`at` から行き先へ歩く。
    fn transfer(&mut self, id: RiderId, at: StationId, t: &Transfer, now: u64) {
        if !self.can_transfer(t) {
            self.ride_tally.evicted += 1;
            self.evict(id, ExitFrom::Station(at), true);
            return;
        }
        if t.board != at {
            let plan = self.riders.get(id).expect("乗る人がいない").plan;
            self.evict(id, ExitFrom::Station(at), true);
            self.exits.last_mut().expect("歩きに戻す人がいない").change = Some(plan);
            return;
        }
        let r = self.riders.get_mut(id).expect("乗る人がいない");
        r.leg = 1;
        r.train = None;
        r.since = now;
        self.queue_transfer(id);
    }

    /// 乗り換える人 `id` を、乗り換え先の路線の待ち行列に入れて数える。
    fn queue_transfer(&mut self, id: RiderId) {
        let key = self.riders.get(id).expect("乗る人がいない").queue_key();
        self.queues.entry(key).or_default().push_back(id);
        let tally = &mut self.ride_tally;
        tally.transfers += 1;
        *tally.station_transfers.entry(key.0).or_default() += 1;
        *tally.line_transfers.entry(key.1).or_default() += 1;
    }

    /// 取り壊す駅 `id`（敷地 `site`）で乗り換えを待っている人を、駅を消す前に、その敷地の出入口から歩かせる。
    /// 駅を消したあとでは、乗り換える駅の出入口を求められないためである。
    pub(crate) fn evict_transfer_waiters(&mut self, id: StationId, site: Facility) {
        let keys: Vec<QueueKey> = self.queues.keys().filter(|k| k.0 == id).copied().collect();
        for key in keys {
            let q = self.queues.remove(&key).unwrap_or_default();
            let (gone, keep): (VecDeque<RiderId>, VecDeque<RiderId>) = q
                .into_iter()
                .partition(|r| self.riders.get(*r).is_some_and(|x| x.leg > 0));
            for r in gone {
                // 乗り換えを待つ人だけなので、1 本目には乗った。
                self.ride_tally.evicted += 1;
                self.evict(r, ExitFrom::Site(site), true);
            }
            if !keep.is_empty() {
                self.queues.insert(key, keep);
            }
        }
    }

    /// 列車 `id` が駅を出るときに、着いたあとに並んだ人を定員まで乗せる。乗りきれずに人が残ったかを覚える。
    pub(crate) fn serve_departure(&mut self, id: TrainId, now: u64) {
        let t = *self.trains.get(id).expect("列車がない");
        let line = self.lines.get(t.line).expect("列車の路線がない");
        let Some(s) = line.step(t.pos).station else {
            return;
        };
        let key = (s, t.line, line.half(t.pos));
        self.board(id, key, now);
        if let Some((k, _)) = self.last_stop.get(&id) {
            let left = self.queues.get(&key).map_or(0, VecDeque::len);
            let people = self.aboard(id).len() + left;
            let running = self.trains.iter().filter(|(_, o)| o.line == t.line).count();
            if let Some(l) = self.lines.get_mut(t.line) {
                l.crowd.measure(*k, now, people, running);
            }
        }
        self.note_left_behind(key, now);
    }

    /// 待ち行列の先頭で [`RAIL_GIVE_UP`] tick より長く待った人を、歩きに切り替える。
    pub(crate) fn give_up(&mut self, now: u64) {
        let keys: Vec<QueueKey> = self.queues.keys().copied().collect();
        for key in keys {
            while let Some(q) = self.queues.get_mut(&key) {
                let Some(&head) = q.front() else {
                    self.queues.remove(&key);
                    break;
                };
                let r = self.riders.get(head).expect("乗る人がいない");
                if now.saturating_sub(r.since) <= RAIL_GIVE_UP {
                    break;
                }
                q.pop_front();
                let (from, rode) = (r.waiting_exit(), r.leg > 0);
                self.ride_tally.gave_up += 1;
                self.evict(head, from, rode);
            }
        }
    }

    /// 路線か線路が変わったあとに、乗れなくなった人を歩きに戻す。待っている人は、駅か路線がなくなったか、
    /// 路線が止まったか、乗る駅と降りる駅を同じ向きで結ばなくなったら、待っていた駅の出入口から歩く。
    /// 乗り換える計画の人は、最初の路線を待つあいだに乗り換え先の路線で行けなくなっても歩く。
    /// 乗っている人は、乗っている列車が降りる駅に着かなくなったら（降りる駅が路線になくなったか、終点より先になった）、
    /// 列車が止まっている駅か次に止まる駅で降りたことにする。乗り換え先の路線で行けなくなった人も、乗り換える駅に
    /// 着くなら乗り続け、乗り換える駅から歩く（[`Rail::transfer`]）。
    pub(crate) fn settle_riders(&mut self) {
        let keys: Vec<QueueKey> = self.queues.keys().copied().collect();
        for key in keys {
            let (s, l, d) = key;
            let q = self.queues.remove(&key).unwrap_or_default();
            let mut keep = VecDeque::new();
            let mut gone = Vec::new();
            for r in q {
                let x = self.riders.get(r).expect("乗る人がいない");
                let ok = self.can_ride(s, l, d, x.leg_route().3)
                    && (x.leg > 0 || x.plan.transfer.is_none_or(|t| self.can_transfer(&t)));
                if ok {
                    keep.push_back(r);
                } else {
                    gone.push(r);
                }
            }
            for r in gone {
                let x = self.riders.get(r).expect("乗る人がいない");
                let (from, rode) = (x.waiting_exit(), x.leg > 0);
                self.ride_tally.evicted += 1;
                self.evict(r, from, rode);
            }
            if !keep.is_empty() {
                self.queues.insert(key, keep);
            }
        }
        let trains: Vec<TrainId> = self.aboard.keys().copied().collect();
        for id in trains {
            let Some(t) = self.trains.get(id).copied() else {
                continue;
            };
            let Some(line) = self.lines.get(t.line) else {
                continue;
            };
            let list = self.aboard.remove(&id).unwrap_or_default();
            let (stay, out): (Vec<RiderId>, Vec<RiderId>) = list.into_iter().partition(|r| {
                let alight = self.riders.get(*r).expect("乗る人がいない").leg_route().3;
                reaches(line, &t, alight)
            });
            if !out.is_empty() {
                let from = self
                    .drop_station(&t, None)
                    .map_or(ExitFrom::Nowhere, ExitFrom::Station);
                for r in out {
                    self.ride_tally.evicted += 1;
                    self.evict(r, from, true);
                }
            }
            if !stay.is_empty() {
                self.aboard.insert(id, stay);
            }
        }
        let mut left = std::mem::take(&mut self.left_behind);
        left.retain(|(_, l, _)| self.has_line(*l));
        self.left_behind = left;
        let queues = &self.queues;
        self.ride_tally
            .left_at
            .retain(|k, _| queues.contains_key(k));
        let trains = &self.trains;
        self.last_stop.retain(|t, _| trains.get(*t).is_some());
    }
}

/// 列車 `t` がこの先に止まる要素の番号を、進路の順に 1 周まで返す。止まっている要素は含めず、走っていて
/// まだ先の端に着いていない要素は含める。
fn stops_ahead<'a>(line: &'a RailLine, t: &Train) -> impl Iterator<Item = u32> + 'a {
    let n = line.len();
    let start = if t.offset < line.step(t.pos).len {
        t.pos
    } else {
        line.next(t.pos)
    };
    (0..n)
        .map(move |k| (start + k) % n)
        .filter(move |i| line.step(*i).is_stop())
}

/// 列車 `t` に乗ったまま、駅 `to` で降りられるか。終点ではみな降りるので、終点の先の駅には着かない。
fn reaches(line: &RailLine, t: &Train, to: StationId) -> bool {
    if (t.pos as usize) >= line.path.len() {
        return false;
    }
    for i in stops_ahead(line, t) {
        let s = line.step(i);
        if s.station == Some(to) {
            return true;
        }
        if s.kind == StepKind::Terminal {
            return false;
        }
    }
    false
}

/// 前の値 `old` に、測った値 `new` を 1/4 の重みで混ぜる。端数は四捨五入する。
pub(super) fn mix(old: u32, new: u32) -> u32 {
    let v = (u64::from(old) * 3 + u64::from(new) + 2) / 4;
    u32::try_from(v).unwrap_or(u32::MAX)
}

impl StateHash for Transfer {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.board);
        h.write(&self.line);
        h.write(&self.dir);
        h.write(&self.alight);
    }
}

impl StateHash for RidePlan {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.board);
        h.write(&self.line);
        h.write(&self.dir);
        h.write(&self.alight);
        h.write(&self.transfer);
        h.write(&self.to);
    }
}

impl StateHash for Rider {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.trip);
        h.write(&self.started);
        h.write(&self.plan);
        h.write(&self.leg);
        h.write(&self.door);
        h.write(&self.since);
        h.write(&self.train);
    }
}

/// 待ち行列を状態ハッシュに書く。
pub(crate) fn write_queues(q: &BTreeMap<QueueKey, VecDeque<RiderId>>, h: &mut StateHasher) {
    h.write_len(q.len());
    for ((s, l, d), ids) in q {
        h.write(s);
        h.write(l);
        h.write(d);
        h.write_len(ids.len());
        for id in ids {
            h.write(id);
        }
    }
}
