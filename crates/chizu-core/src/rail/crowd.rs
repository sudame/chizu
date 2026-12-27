//! 路線の区間ごとの、ふだんの混み具合。
//!
//! 列車が駅を出るたびに、乗っている人と乗りきれずに残った人の和を、駅を出た時間帯ごとに測る。日が変わったら
//! 1 日ぶんを平均して、前の値と半分ずつ混ぜる。住民は、駅に着くころの時間帯の値を見込みに使う
//! （[`super::choice::RideChoice`]）。混んだ区間は乗る時間を長く感じるので（[`felt_extra`]）、混むほど鉄道は
//! 選ばれにくくなり、車か歩きか、空いた路線に移る。
//!
//! 値は「1 本あたりの人数」ではなく「1 本あたりの人数 × 走っている本数」で持つ。使うときにいまの本数で割るので、
//! 本数を増やすと、測り直すのを待たずに見込みがすぐ下がる。
//!
//! 選び方に使うので、状態に入れ、状態ハッシュにも入れる。整数だけで計算する。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::choice::line_stops;
use super::rider::TRAIN_CAPACITY;
use super::{LineId, Rail, StationId, TrackId};
use crate::clock::TICKS_PER_DAY;
use crate::state_hash::{StateHash, StateHasher};
use crate::units::Tick;

/// 見込みを分ける時間帯の数。1 時間ごとである。
pub const CROWD_SLOTS: usize = 24;

/// 1 つの時間帯の tick 数。
pub const CROWD_SLOT_TICKS: u64 = TICKS_PER_DAY / CROWD_SLOTS as u64;

/// ここまでの乗車率（‰）なら座れるので、混んでいると感じない。
pub const SEATED_PERMILLE: u64 = 350;

/// 乗車率が 100% の区間で、乗る時間に足す割合（‰）。立って詰め合う時間は 2 倍に感じるとみなす。
pub const FULL_EXTRA_PERMILLE: u64 = 1_000;

/// 乗車率を数える上限（‰）。乗りきれない人は 100% を超えて数えるが、限りなく避けられないようにする。
pub const MAX_LOAD_PERMILLE: u64 = 2_000;

/// tick `t` の時間帯。
pub fn crowd_slot(t: u64) -> usize {
    usize::try_from(t % TICKS_PER_DAY / CROWD_SLOT_TICKS).expect("時間帯があふれた")
}

/// 乗車率 `permille` の区間に `ticks` 乗るときに、混んでいるために長く感じる分（tick）。座れるうちは 0 で、
/// 乗車率に比例して増える。
pub fn felt_extra(ticks: u64, permille: u64) -> u64 {
    let over = permille
        .min(MAX_LOAD_PERMILLE)
        .saturating_sub(SEATED_PERMILLE);
    ticks * over * FULL_EXTRA_PERMILLE / ((1_000 - SEATED_PERMILLE) * 1_000)
}

/// 1 つの区間の 1 つの時間帯に測った値。混み具合では、1 本あたりの人数 × 走っている本数である。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Cell {
    /// 見込み。まだ測っていなければ `None`。
    expected: Option<u32>,
    /// その日に測った値の和と、測った列車の数。
    sum: u32,
    trains: u32,
}

impl Cell {
    fn add(&mut self, value: u32) {
        self.sum = self.sum.saturating_add(value);
        self.trains += 1;
    }

    /// 1 日ぶんを見込みに混ぜる。測らなかった時間帯の見込みは変えない。
    fn end_day(&mut self) {
        if let Some(mean) = self.sum.checked_div(self.trains) {
            self.expected = Some(self.expected.map_or(mean, |before| before.midpoint(mean)));
        }
        (self.sum, self.trains) = (0, 0);
    }
}

/// 道路を走る路線の、区間と時間帯ごとのふだんの所要時間（tick）。直前に走った車の時間だけで選ぶと、朝の渋滞の前に家を
/// 出る人が、渋滞する区間を空いたつもりで選んでしまう。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotTicks {
    cells: Vec<[Cell; CROWD_SLOTS]>,
}

impl SlotTicks {
    pub(super) fn new(stops: usize) -> SlotTicks {
        SlotTicks {
            cells: vec![Default::default(); stops],
        }
    }

    pub(super) fn len(&self) -> usize {
        self.cells.len()
    }

    /// `left` に区間 `k` へ向かった車が、次に着くまで `ticks` かかった。
    pub(super) fn measure(&mut self, k: usize, left: u64, ticks: u32) {
        if let Some(r) = self.cells.get_mut(k) {
            r[crowd_slot(left)].add(ticks);
        }
    }

    pub(super) fn end_day(&mut self) {
        self.cells.iter_mut().flatten().for_each(Cell::end_day);
    }

    /// 区間 `k` に時間帯 `slot` に入るときの見込み。まだ測った日がなければ `None`。
    pub fn expected(&self, k: usize, slot: usize) -> Option<u32> {
        self.cells.get(k)?[slot].expected
    }
}

impl StateHash for SlotTicks {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.cells);
    }
}

impl StateHash for Cell {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.expected);
        h.write(&self.sum);
        h.write(&self.trains);
    }
}

/// 路線の混み具合。区間は、止まる要素の順の番号で、そこから次に止まる要素までである。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineCrowd {
    cells: Vec<[Cell; CROWD_SLOTS]>,
}

impl LineCrowd {
    /// 止まる要素が `stops` 個の、まだ測っていない路線。
    pub fn new(stops: usize) -> LineCrowd {
        LineCrowd {
            cells: vec![Default::default(); stops],
        }
    }

    /// 区間の数。
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// `now` に区間 `k` へ出た列車に、乗りきれずに残った人も含めて `people` 人が乗ろうとし、路線には `running` 本が
    /// 走っていた。
    pub(super) fn measure(&mut self, k: usize, now: u64, people: usize, running: usize) {
        if let Some(c) = self.cells.get_mut(k).map(|r| &mut r[crowd_slot(now)]) {
            c.add(u32::try_from(people * running).unwrap_or(u32::MAX));
        }
    }

    /// 1 日ぶんを見込みに混ぜる。列車が出なかった時間帯は、人がいなかったとは言えないので、見込みを変えない。
    pub(super) fn end_day(&mut self) {
        self.cells.iter_mut().flatten().for_each(Cell::end_day);
    }

    /// `running` 本を走らせたときの、区間 `k` の時間帯 `slot` の乗車率の見込み（‰）。乗りきれない人がいれば
    /// 1,000 を超える。
    pub fn load_permille(&self, k: usize, slot: usize, running: u32) -> u64 {
        let expected = self.cells.get(k).and_then(|r| r[slot].expected);
        let people = u64::from(expected.unwrap_or(0));
        permille(people, running)
    }

    /// 画面と chizu-cli に見せる、区間 `k` の時間帯 `slot` の乗車率（‰）。見込みがまだなければ、その日に測った分の平均を返す。
    /// 開けたばかりの路線でも、最初の日から混み具合が見えるようにする。選び方には使わない。
    fn shown_permille(&self, k: usize, slot: usize, running: u32) -> u64 {
        let c = self.cells.get(k).map_or(Cell::default(), |r| r[slot]);
        let today = || c.sum.checked_div(c.trains).unwrap_or(0);
        permille(u64::from(c.expected.unwrap_or_else(today)), running)
    }
}

/// 1 本あたりの人数 × 走っている本数が `people` のときの、`running` 本を走らせたときの乗車率（‰）。
fn permille(people: u64, running: u32) -> u64 {
    people * 1_000 / (u64::from(running.max(1)) * TRAIN_CAPACITY as u64)
}

/// 路線の 1 つの区間の、見せるための混み具合。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentCrowd {
    /// 区間の始まりと終わりの駅。
    pub from: StationId,
    pub to: StationId,
    /// いまの時間帯の乗車率（‰）。乗りきれない人がいれば 1,000 を超える。
    pub permille: u64,
    /// 1 日のうちいちばん混む時間帯（時）と、その乗車率（‰）。
    pub peak_hour: usize,
    pub peak_permille: u64,
}

impl Rail {
    fn running(&self, id: LineId) -> u32 {
        let trains = self.trains().filter(|(_, t)| t.line == id).count();
        let n = trains + self.buses_on(id);
        u32::try_from(n).expect("列車が多すぎる")
    }

    /// 路線 `id` の区間ごとの混み具合。止まる要素の順に並べる。走る列車がなければ、1 本あたりの人数が決まらないので
    /// 空にする。読み取り用で、走らせ方と選び方には使わない。
    pub fn segment_crowds(&self, id: LineId, now: Tick) -> Vec<SegmentCrowd> {
        let (stops, crowd) = if let Some(line) = self.line(id) {
            (line_stops(line), line.crowd())
        } else if let Some(line) = self.bus_line(id) {
            (line.calls(), line.crowd())
        } else {
            return Vec::new();
        };
        let running = self.running(id);
        if running == 0 {
            return Vec::new();
        }
        let shown = |k, slot| crowd.shown_permille(k, slot, running);
        (0..stops.len())
            .map(|k| {
                // 同じ混み具合なら、早い時間帯を選ぶ。
                let (peak_permille, hour) = (0..CROWD_SLOTS)
                    .map(|s| (shown(k, s), std::cmp::Reverse(s)))
                    .max()
                    .expect("時間帯がない");
                SegmentCrowd {
                    from: stops[k].station,
                    to: stops[(k + 1) % stops.len()].station,
                    permille: shown(k, crowd_slot(now.0)),
                    peak_hour: hour.0,
                    peak_permille,
                }
            })
            .collect()
    }

    /// 路線 `id` の通る線路ごとの、いまの時間帯の乗車率（‰）。上りと下りで同じ線路を通るなら、混んだほうを取る。
    /// 線路は、進路に最初に出てきた順に、重ならないように並べる。走る列車がなければ、どの線路も 0 にする。
    /// 読み取り用である。
    pub fn track_crowds(&self, id: LineId, now: Tick) -> Vec<(TrackId, u64)> {
        let Some(line) = self.line(id) else {
            return Vec::new();
        };
        let running = self.running(id);
        let slot = crowd_slot(now.0);
        let stops = line.stops();
        let mut out: Vec<(TrackId, u64)> = Vec::new();
        let mut at = BTreeMap::new();
        for (i, step) in (0_u32..).zip(&line.path) {
            if self.track_line(step.track).is_none() {
                continue;
            }
            // 列車は止まる要素の先の端に止まるので、止まる要素は、そこへ着く区間に入る。最初の止まる要素までは、
            // 1 周した最後の区間の続きである。
            let k = match stops.partition_point(|s| *s < i) {
                0 => stops.len().saturating_sub(1),
                n => n - 1,
            };
            let load = match running {
                0 => 0,
                n => line.crowd().shown_permille(k, slot, n),
            };
            let j = *at.entry(step.track).or_insert_with(|| {
                out.push((step.track, 0));
                out.len() - 1
            });
            out[j].1 = out[j].1.max(load);
        }
        out
    }
}

impl StateHash for LineCrowd {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.cells);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEVEN: u64 = 7 * CROWD_SLOT_TICKS;

    #[test]
    fn a_seated_ride_feels_no_longer_and_a_full_one_feels_twice_as_long() {
        assert_eq!(felt_extra(200, 0), 0);
        assert_eq!(felt_extra(200, SEATED_PERMILLE), 0);
        assert_eq!(felt_extra(200, 1_000), 200);
        assert!(felt_extra(200, 700) < felt_extra(200, 900));
        assert_eq!(felt_extra(200, 5_000), felt_extra(200, MAX_LOAD_PERMILLE));
    }

    #[test]
    fn the_expectation_changes_only_after_the_day_ends() {
        let mut c = LineCrowd::new(2);
        c.measure(0, SEVEN, TRAIN_CAPACITY, 2);
        c.measure(0, SEVEN + 9, 0, 2);
        assert_eq!(c.load_permille(0, 7, 2), 0);
        c.end_day();
        // 初めての日は、2 本の平均（定員の半分）をそのまま見込みにする。
        assert_eq!(c.load_permille(0, 7, 2), 500);
        assert_eq!(c.load_permille(1, 7, 2), 0);
        assert_eq!(c.load_permille(0, 8, 2), 0);
        // 列車が出なかった日は、見込みを変えない。
        c.end_day();
        assert_eq!(c.load_permille(0, 7, 2), 500);
        // 次に測った日からは、前の見込みと半分ずつ混ぜる。
        c.measure(0, SEVEN, 0, 2);
        c.end_day();
        assert_eq!(c.load_permille(0, 7, 2), 250);
    }

    #[test]
    fn more_trains_lower_the_load_at_once() {
        let mut c = LineCrowd::new(1);
        for d in 0..8 {
            c.measure(0, d * TICKS_PER_DAY + SEVEN, TRAIN_CAPACITY, 1);
            c.end_day();
        }
        assert!(c.load_permille(0, 7, 1) >= 980);
        assert!(c.load_permille(0, 7, 2) <= 500);
    }
}
