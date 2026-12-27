//! リンクごとの所要時間の表。
//!
//! 細かい計算で、リンクの始まりから終わりのノードを抜けるまでにかかった時間を、1 時間ごとの時間帯に分けて測り、
//! 一括の計算（`coarse`）がその値から到着の tick を見積もる（設計 3.4）。交差点や信号の待ち、横断歩道を渡る時間も、
//! 測った時間に含まれる。
//!
//! 一括の計算では測らない。街が育って車が増えれば所要時間も延びるよう、測ったときの交通量といまの交通量から、
//! BPR 関数の比で補正する。どちらも直前の時間帯の交通量を見るので、交通量が変わらない街では測った値がそのまま出る。

use serde::{Deserialize, Serialize};

use super::congestion::flow_permille;
use super::pos;
use crate::clock::TICKS_PER_DAY;
use crate::network::{Dir, LaneMode, LinkId, Network, SegmentId};
use crate::routing::{BAND_TICKS, Delays, WALK_SPEED, speed_limit};
use crate::state_hash::{StateHash, StateHasher};
use crate::units::Tick;

/// 1 日を分ける時間帯の数。
pub(super) const HOURS: usize = 24;

/// 1 つの時間帯の tick 数。
pub(super) const HOUR_TICKS: u64 = TICKS_PER_DAY / HOURS as u64;

/// 1 tick にあたる移動の時間（ms）。
pub(super) const MS_PER_TICK: u64 = 1_000;

/// 見積もりの上限が、自由に進めたときの時間の何倍か。
const CAP_TIMES: u64 = 10;

/// 1 日ぶんの値を、前の値に混ぜる重みの逆数。
const BLEND: u64 = 4;

/// 車線 1 本が 1 つの時間帯に流せる台数。交差する流れのある交差点では、車線の先頭から 4 tick に 1 台ほど抜ける。
const LANE_CAPACITY: u64 = HOUR_TICKS / 4;

/// 一度も測っていないリンクで、終わりのノードを抜けるのに足す時間（ms）。
const UNMEASURED_WAIT_MS: u64 = 4_000;

/// 区間の、直近 24 時間の車の交通量。添え字は 0 時台からの時間である。
///
/// どの時間帯も、いちばん新しく終わったときの台数を持つ。日付が変わっても 0 に戻らず、和は直近の 24 時間に通った台数になる。
/// できてから 24 時間たっていない道路では、まだ来ていない時間帯は 0 である。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoadHours {
    /// 両方の向きを合わせた、1 時間に通った車の台数。この道路で走り始めた車と着いた車も数える。
    pub cars: [u64; HOURS],
    /// 混んでいるほうの向きの、流せる台数に対する割合（千分率）。流せる台数より多く向かってくれば 1,000 を超える。
    pub busy: [u64; HOURS],
}

/// リンク 1 本の行。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Row {
    link: LinkId,
    /// 自由に進めたときに、リンクの始まりから終わりまでかかる時間（ms）。
    free: u64,
    /// 1 つの時間帯に流せる台数。歩道は 0 で、交通量による補正をしない。
    capacity: u64,
    /// 時間帯ごとの、測った所要時間の平均（ms）。測っていなければ 0。
    took: [u32; HOURS],
    /// 時間帯ごとの、測ったときの交通量。
    volume: [u32; HOURS],
    /// いまの時間帯に測った時間の和（tick）。
    sum: u64,
    /// 時間帯ごとの、いまから 1 日のうちにリンクを抜ける台数。一括の計算では、出発のときに先の時間帯まで数える。
    entering: [u32; HOURS],
    /// 直前の時間帯の交通量。
    last: u32,
    /// 時間帯ごとの、ふだんの交通量。細かい計算でも一括の計算でも数え、1 日ごとに混ぜる。
    usual: [u32; HOURS],
    /// 時間帯ごとの、いちばん新しく終わったときに、リンクを使った車の台数。`usual` は均すときに切り上げるので、車が来なくなっても
    /// 数台が残る。画面に出すのはこちらである。計算には使わず、状態ハッシュには入れない。歩道では空にして、保存を小さくする。
    day: Vec<u32>,
    /// いまの時間帯に着いた車が、走り始めたか着いたリンクとして数えた台数。リンクの途中から途中までしか走らないので、
    /// 所要時間と `entering` には数えないが、道路を使った車なので `day` には足す。状態ハッシュには入れない。
    partial: u32,
    /// 直前の時間帯の交通量から求めた、測った時間に掛ける補正（千分率）。
    scale: u64,
}

/// 交通量 `v` と流せる台数 `c` での、所要時間の延び（千分率）。1 + 0.15 × (v / c)^4 である。
fn bpr(v: u64, c: u64) -> u64 {
    let x = v.saturating_mul(1_000).div_ceil(c.max(1)).min(4_000);
    let x2 = x * x / 1_000;
    1_000 + x2 * x2 / 1_000 * 15 / 100
}

impl Row {
    fn new(net: &Network, link: LinkId) -> Option<Row> {
        let len = u64::from(pos::link_geometry(net, link)?.2.0);
        let kind = net.segment(link.segment)?.kind;
        let (speed, flow) = match link.mode {
            LaneMode::Car => (speed_limit(kind), flow_permille(net, link, false)),
            LaneMode::Sidewalk => (WALK_SPEED, 0),
        };
        Some(Row {
            link,
            free: (len * 1_000).div_ceil(u64::from(speed.0.unsigned_abs())),
            capacity: flow * LANE_CAPACITY / 1_000,
            took: [0; HOURS],
            volume: [0; HOURS],
            sum: 0,
            entering: [0; HOURS],
            last: 0,
            usual: [0; HOURS],
            day: vec![0; if flow == 0 { 0 } else { HOURS }],
            partial: 0,
            scale: 1_000,
        })
    }

    /// 流せる台数を `capacity` に変える。区間がそのままで変わるのは、右折レーンを足したか外したときだけである。
    /// 早送りではふだんの待ちを測り直さないので、測った待ちを、流せる台数の比の 2 乗で直しておく。
    /// 交差点 1 つを細かい計算で測ると、待ちはこれより大きく縮む。
    fn resize(&mut self, capacity: u64) {
        let old = core::mem::replace(&mut self.capacity, capacity);
        if old == capacity {
            return;
        }
        let ratio = u128::from(old * old) * 1_000 / u128::from((capacity * capacity).max(1));
        let ratio = u64::try_from(ratio).expect("流せる台数の比があふれた");
        let cap = self.free * CAP_TIMES;
        for took in &mut self.took {
            let wait = u64::from(*took).saturating_sub(self.free);
            if wait > 0 {
                let new = (self.free + wait * ratio / 1_000).min(cap.max(u64::from(*took)));
                *took = u32::try_from(new).unwrap_or(u32::MAX);
            }
        }
    }

    /// 時間帯 `hour` の、自由に進めたときより余計にかかる時間（ms）。
    fn delay(&self, hour: usize) -> u64 {
        self.delay_scaled(hour, self.scale)
    }

    /// 時間帯 `hour` に、ふだんの交通量が流れるときの、余計にかかる時間（ms）。
    fn usual_delay(&self, hour: usize) -> u64 {
        self.delay_scaled(hour, self.scale_at(hour, u64::from(self.usual[hour])))
    }

    /// 時間帯 `hour` に測った、ふだんの交通量での余計にかかる時間（ms）。測っていなければ 0 である。
    /// 経路の計算と違って上限を掛けないので、短い道でも、実際に待たされた長さになる。
    fn measured_wait(&self, hour: usize) -> u64 {
        let scale = self.scale_at(hour, u64::from(self.usual[hour]));
        (u64::from(self.took[hour]) * scale / 1_000).saturating_sub(self.free)
    }

    /// 時間帯 `hour` に `n` 台が流れるときの、測った時間に掛ける補正（千分率）。
    fn scale_at(&self, hour: usize, n: u64) -> u64 {
        if self.capacity == 0 {
            1_000
        } else {
            bpr(n, self.capacity) * 1_000 / bpr(u64::from(self.volume[hour]), self.capacity)
        }
    }

    fn delay_scaled(&self, hour: usize, scale: u64) -> u64 {
        // その時間帯に測っていなければ、測った時間帯の平均を使う。
        let base = match u64::from(self.took[hour]) {
            0 => {
                let n = self.took.iter().filter(|t| **t > 0).count() as u64;
                let sum: u64 = self.took.iter().map(|t| u64::from(*t)).sum();
                sum.checked_div(n).unwrap_or(self.free + UNMEASURED_WAIT_MS)
            }
            t => t,
        };
        (base * scale / 1_000)
            .min(self.free * CAP_TIMES)
            .saturating_sub(self.free)
    }

    /// 時間帯 `hour` が終わった。`measured` なら、測った値を 1 日ぶんとして混ぜる。
    fn close(&mut self, hour: usize, measured: bool) {
        self.last = core::mem::take(&mut self.entering[hour]);
        let partial = core::mem::take(&mut self.partial);
        if let Some(n) = self.day.get_mut(hour) {
            *n = self.last.saturating_add(partial);
        }
        let n = u64::from(self.last);
        let sum = core::mem::take(&mut self.sum);
        let to_u32 = |v: u64| u32::try_from(v).unwrap_or(u32::MAX);
        let blend = |old: u32, n: u64| to_u32((u64::from(old) * (BLEND - 1) + n).div_ceil(BLEND));
        self.usual[hour] = match self.usual[hour] {
            0 => self.last,
            old => blend(old, n),
        };
        if measured {
            // 初めて測る時間帯の交通量は、所要時間と同じく、混ぜずにそのまま入れる。
            self.volume[hour] = match self.took[hour] {
                0 => self.last,
                _ => blend(self.volume[hour], n),
            };
            if let Some(mean) = (sum * MS_PER_TICK).checked_div(n) {
                let old = u64::from(self.took[hour]);
                let new = match old {
                    0 => mean.max(1),
                    _ => (old * (BLEND - 1) + mean.max(1)) / BLEND,
                };
                self.took[hour] = to_u32(new);
            }
        }
        self.scale = self.scale_at(hour, n);
    }
}

/// リンクごとの所要時間の表。リンクの区間の番号、向き、使うものから決まる位置に行を置く。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct LinkStats {
    rows: Vec<Option<Box<Row>>>,
    /// 行をそろえたときの網の版。
    version: Option<u64>,
}

fn index(link: LinkId) -> usize {
    link.segment.index as usize * 4 + link.dir as usize * 2 + link.mode as usize
}

/// tick `t` の時間帯。
pub(super) fn hour_of(t: Tick) -> usize {
    usize::try_from(t.0 % TICKS_PER_DAY / HOUR_TICKS).expect("時間帯があふれた")
}

impl LinkStats {
    /// 網にあるリンクだけの行を持つようにする。残ったリンクの測った値はそのままにする。
    pub(super) fn sync(&mut self, net: &Network) {
        if self.version == Some(net.version()) {
            return;
        }
        self.version = Some(net.version());
        let mut old = core::mem::take(&mut self.rows);
        for link in net.links() {
            let i = index(link);
            if self.rows.len() <= i {
                self.rows.resize(i + 1, None);
            }
            let Some(fresh) = Row::new(net, link) else {
                continue;
            };
            let kept = old
                .get_mut(i)
                .and_then(Option::take)
                .filter(|r| r.link == link && r.free == fresh.free);
            self.rows[i] = Some(match kept {
                Some(mut r) => {
                    r.resize(fresh.capacity);
                    r
                }
                None => Box::new(fresh),
            });
        }
    }

    /// 読み戻した表に、網 `net` のリンクの行がそろっているか。そろえたときより網が新しければ、次の tick に
    /// そろえ直すので見ない。
    pub(super) fn covers(&self, net: &Network) -> bool {
        self.version != Some(net.version()) || net.links().all(|l| self.row(l).is_some())
    }

    #[cfg(test)]
    pub(super) fn forget_rows(&mut self) {
        self.rows.clear();
    }

    fn row(&self, link: LinkId) -> Option<&Row> {
        let row = self.rows.get(index(link))?.as_deref()?;
        (row.link == link).then_some(row)
    }

    fn row_mut(&mut self, link: LinkId) -> Option<&mut Row> {
        let row = self.rows.get_mut(index(link))?.as_deref_mut()?;
        (row.link == link).then_some(row)
    }

    /// `now` に、リンク `link` を `ticks` かけて抜けた。
    pub(super) fn passed(&mut self, link: LinkId, ticks: u64, now: Tick) {
        if let Some(r) = self.row_mut(link) {
            r.sum = r.sum.saturating_add(ticks);
            let n = &mut r.entering[hour_of(now)];
            *n = n.saturating_add(1);
        }
    }

    /// リンク `link` の途中から走り始めた車か、途中に着いた車を、いまの時間帯に数える。
    pub(super) fn passed_partly(&mut self, link: LinkId) {
        if let Some(r) = self.row_mut(link) {
            r.partial = r.partial.saturating_add(1);
        }
    }

    /// 一括の計算の車が、時刻 `at` にリンク `link` を抜ける見込みである。
    pub(super) fn expect(&mut self, link: LinkId, at: Tick) {
        if let Some(r) = self.row_mut(link) {
            let n = &mut r.entering[hour_of(at)];
            *n = n.saturating_add(1);
        }
    }

    /// [`LinkStats::expect`] の見込みを取り消す。
    pub(super) fn unexpect(&mut self, link: LinkId, at: Tick) {
        if let Some(r) = self.row_mut(link) {
            let n = &mut r.entering[hour_of(at)];
            *n = n.saturating_sub(1);
        }
    }

    /// リンク `link` を時刻 `at` に通るときの、自由に進む時間と、余計にかかる時間（ms）。
    pub(super) fn estimate(&self, link: LinkId, at: Tick) -> Option<(u64, u64)> {
        let r = self.row(link)?;
        Some((r.free, r.delay(hour_of(at))))
    }

    /// 時刻 `now` の時間帯に、車のリンクを抜ける台数。0 台のリンクは載せない。
    pub(super) fn volumes(&self, now: Tick) -> Vec<(LinkId, u32)> {
        let hour = hour_of(now);
        self.rows
            .iter()
            .flatten()
            .filter(|r| r.link.mode == LaneMode::Car && r.entering[hour] > 0)
            .map(|r| (r.link, r.entering[hour]))
            .collect()
    }

    /// 直前の時間帯に車のリンクを抜けた台数を、1 時間に入る [`BAND_TICKS`] の数に分けた、`now` の番のぶん。
    /// 端数は番のあいだで散らし、すべての番の和が元の台数になるようにする。
    pub(super) fn last_volumes(&self, now: Tick) -> Vec<(LinkId, u32)> {
        const PARTS: u32 = (HOUR_TICKS / BAND_TICKS) as u32;
        let part = (now.0 % HOUR_TICKS / BAND_TICKS) as u32;
        self.rows
            .iter()
            .flatten()
            .filter(|r| r.link.mode == LaneMode::Car)
            .map(|r| (r.link, (r.last + part) / PARTS))
            .filter(|(_, n)| *n > 0)
            .collect()
    }

    /// `now` に始まる時間帯の、直前の時間帯を閉じる。`measured` は、その時間帯を細かい計算だけで回したかである。
    pub(super) fn close_hour(&mut self, now: Tick, measured: bool) {
        let hour = (hour_of(now) + HOURS - 1) % HOURS;
        for r in self.rows.iter_mut().flatten() {
            r.close(hour, measured);
        }
    }

    /// `now` に始まる時間帯の、直前の時間帯に数えた値を捨てる。途中で計算を切り替えた時間帯は、一部の台数しか
    /// 数えていないので、交通量には前の値を使い続ける。
    pub(super) fn drop_hour(&mut self, now: Tick) {
        let hour = (hour_of(now) + HOURS - 1) % HOURS;
        for r in self.rows.iter_mut().flatten() {
            (r.sum, r.partial) = (0, 0);
            r.entering[hour] = 0;
        }
    }

    /// 測りかけの値と、先の時間帯まで数えた台数を捨てる。計算を切り替えるときに使う。
    pub(super) fn forget_counts(&mut self) {
        for r in self.rows.iter_mut().flatten() {
            (r.sum, r.partial) = (0, 0);
            r.entering = [0; HOURS];
        }
    }

    /// 時刻 `now` の時間帯の、車のリンクごとの遅れと忙しさ。経路の費用に足す。
    ///
    /// 細かい計算と同じく、並んでいる台数 × 1 台が抜けるのにかかる時間を遅れとする（`Trips::queue_delays`）。
    /// 並んでいる台数は、流れる台数 × 1 台の待つ時間で見積もり、台数に丸める。待つ時間を
    /// そのまま足すと、空いた道の一時停止まで避けて、車が細かい計算より多くの道に散る。
    ///
    /// 交通量は、直前の時間帯のものではなく、その時間帯のふだんのものを使う。直前の時間帯のものを使うと、
    /// 混んだ道を全員が避け、次の時間帯に全員が戻ることを繰り返す。
    pub(super) fn delays(&self, now: Tick) -> Delays {
        let hour = hour_of(now);
        let mut cars: Vec<&Row> = (self.rows.iter().flatten())
            .map(|r| &**r)
            .filter(|r| r.link.mode == LaneMode::Car)
            .collect();
        cars.sort_unstable_by_key(|r| r.link);
        let busy = |r: &Row| (u64::from(r.usual[hour]) * 1_000 / r.capacity.max(1)).min(1_000);
        let delays = cars.iter().map(|r| {
            // 流れる台数 × 待つ時間 ÷ 時間帯の長さを、四捨五入した台数。
            let waits = u64::from(r.usual[hour]) * r.usual_delay(hour);
            let queue = (waits + HOUR_TICKS * MS_PER_TICK / 2) / (HOUR_TICKS * MS_PER_TICK);
            (r.link, queue * HOUR_TICKS * MS_PER_TICK / r.capacity.max(1))
        });
        let busy = cars.iter().map(|r| (r.link, busy(r)));
        Delays::from_sorted(delays).with_busy(busy)
    }

    /// 区間 `segment` の、直近 24 時間の車の交通量。
    pub(super) fn road_hours(&self, segment: SegmentId) -> RoadHours {
        let mut out = RoadHours::default();
        for dir in [Dir::Forward, Dir::Backward] {
            let link = LinkId {
                segment,
                dir,
                mode: LaneMode::Car,
            };
            let Some(r) = self.row(link) else { continue };
            for (hour, n) in r.day.iter().take(HOURS).enumerate() {
                let n = u64::from(*n);
                out.cars[hour] += n;
                out.busy[hour] = out.busy[hour].max(n * 1_000 / r.capacity.max(1));
            }
        }
        out
    }

    /// 区間 `segment` の時間帯ごとの、ふだんの交通量で車が余計に待たされる時間（ms）。長いほうの向きを返す。
    /// 車を測っていない時間帯は 0 である。
    pub(super) fn road_waits(&self, segment: SegmentId) -> [u64; HOURS] {
        let mut out = [0; HOURS];
        for dir in [Dir::Forward, Dir::Backward] {
            let link = LinkId {
                segment,
                dir,
                mode: LaneMode::Car,
            };
            for (wait, one) in out.iter_mut().zip(self.link_waits(link)) {
                *wait = one.max(*wait);
            }
        }
        out
    }

    /// [`LinkStats::road_waits`] の、向きが `link` のものだけの値。
    pub(super) fn link_waits(&self, link: LinkId) -> [u64; HOURS] {
        self.row(link).map_or([0; HOURS], |r| {
            core::array::from_fn(|hour| r.measured_wait(hour))
        })
    }

    /// 車のリンクが、時刻 `now` に詰まっているとみなせるか。自由に進む時間の 3 倍以上かかるときである。
    pub(super) fn is_slow(&self, segment: SegmentId, dir: Dir, now: Tick) -> bool {
        let link = LinkId {
            segment,
            dir,
            mode: LaneMode::Car,
        };
        self.estimate(link, now)
            .is_some_and(|(free, delay)| delay >= free * 2)
    }
}

impl StateHash for LinkStats {
    fn write_state(&self, h: &mut StateHasher) {
        for r in self.rows.iter().flatten() {
            h.write(&r.link.segment);
            h.write(&(r.link.dir as u8));
            h.write(&(r.link.mode as u8));
            h.write(&r.took);
            h.write(&r.volume);
            h.write(&r.sum);
            h.write(&r.entering);
            h.write(&r.last);
            h.write(&r.usual);
            h.write(&r.scale);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::RoadKind;
    use crate::network::Line;
    use crate::tile::TilePos;

    fn one_road() -> (LinkStats, LinkId) {
        let mut n = Network::new();
        let line = Line::between(TilePos::new(0, 0), TilePos::new(20, 0)).unwrap();
        n.build_road(&line, RoadKind::Small).unwrap();
        let link = n.links().find(|l| l.mode == LaneMode::Car).unwrap();
        let mut s = LinkStats::default();
        s.sync(&n);
        (s, link)
    }

    /// 0 時台に `n` 台が `ticks` ずつかけて抜けたとして、時間帯を閉じる。
    fn hour(s: &mut LinkStats, link: LinkId, n: u32, ticks: u64, measured: bool) {
        for _ in 0..n {
            s.passed(link, ticks, Tick(0));
        }
        s.close_hour(Tick(HOUR_TICKS), measured);
    }

    fn total(s: &LinkStats, link: LinkId) -> u64 {
        let (free, delay) = s.estimate(link, Tick(0)).unwrap();
        free + delay
    }

    #[test]
    fn road_hours_add_both_directions_and_keep_the_busier_one() {
        let (mut s, link) = one_road();
        let back = LinkId {
            dir: Dir::Backward,
            ..link
        };
        for _ in 0..30 {
            s.passed(link, 10, Tick(0));
        }
        for _ in 0..15 {
            s.passed(back, 10, Tick(0));
        }
        // この道路で走り始めた車と着いた車も、通った車に数える。
        s.passed_partly(back);
        s.close_hour(Tick(HOUR_TICKS), true);
        let h = s.road_hours(link.segment);
        assert_eq!(h.cars[0], 46);
        assert_eq!(h.busy[0], 30 * 1_000 / LANE_CAPACITY);
        assert!(h.cars[1..].iter().all(|n| *n == 0));
        // 日付が変わっても、次に同じ時間帯が終わるまで値が残り、終わると新しい台数に入れ替わる。
        for hour in 2..=24 {
            s.close_hour(Tick(hour * HOUR_TICKS), true);
        }
        assert_eq!(s.road_hours(link.segment).cars[0], 46);
        s.close_hour(Tick(25 * HOUR_TICKS), true);
        assert_eq!(s.road_hours(link.segment).cars[0], 0);
    }

    #[test]
    fn road_waits_keep_the_slower_direction() {
        let (mut s, link) = one_road();
        let back = LinkId {
            dir: Dir::Backward,
            ..link
        };
        s.passed(link, 10, Tick(0));
        s.passed(back, 100, Tick(0));
        s.close_hour(Tick(HOUR_TICKS), true);
        let free = s.row(back).expect("リンクの行がない").free;
        let waits = s.road_waits(link.segment);
        assert_eq!(waits[0], 100 * MS_PER_TICK - free);
        // 測っていない時間帯を、測った時間帯の値で埋めない
        assert!(waits[1..].iter().all(|w| *w == 0));
    }

    #[test]
    fn bpr_grows_with_the_fourth_power() {
        assert_eq!(bpr(0, 75), 1_000);
        assert_eq!(bpr(75, 75), 1_150);
        assert_eq!(bpr(150, 75), 3_400);
        // 流せる台数の 4 倍で頭打ちにする。
        assert_eq!(bpr(300, 75), bpr(10_000, 75));
    }

    #[test]
    fn the_same_traffic_gives_the_measured_time() {
        let (mut s, link) = one_road();
        hour(&mut s, link, 60, 30, true);
        assert_eq!(total(&s, link), 30_000);
        // 次の日の値は 1/4 だけ混ぜる。
        hour(&mut s, link, 60, 50, true);
        assert_eq!(total(&s, link), 35_000);
    }

    #[test]
    fn every_hour_keeps_its_first_measured_traffic() {
        let (mut s, link) = one_road();
        // 1 日ぶんの時間帯を、`at` から始まる日に、同じ 120 台で閉じる。
        let day = |s: &mut LinkStats, at: u64, measured| {
            for h in 0..HOURS as u64 {
                let start = at + h * HOUR_TICKS;
                for _ in 0..120 {
                    s.passed(link, 30, Tick(start));
                }
                s.close_hour(Tick(start + HOUR_TICKS), measured);
                let (free, delay) = s.estimate(link, Tick(start)).unwrap();
                assert_eq!(free + delay, 30_000, "{h} 時台");
            }
        };
        day(&mut s, 0, true);
        day(&mut s, TICKS_PER_DAY, false);
    }

    #[test]
    fn a_dropped_hour_keeps_the_usual_traffic() {
        let (mut s, link) = one_road();
        hour(&mut s, link, 120, 30, true);
        for _ in 0..10 {
            s.passed(link, 30, Tick(TICKS_PER_DAY));
        }
        s.drop_hour(Tick(TICKS_PER_DAY + HOUR_TICKS));
        assert_eq!(total(&s, link), 30_000);
        assert!(s.volumes(Tick(0)).is_empty());
    }

    #[test]
    fn more_traffic_than_measured_takes_longer_up_to_the_cap() {
        let (mut s, link) = one_road();
        hour(&mut s, link, 30, 20, true);
        hour(&mut s, link, 30, 0, false);
        assert_eq!(total(&s, link), 20_000, "交通量が同じなら測った値のまま");
        hour(&mut s, link, 120, 0, false);
        let busy = total(&s, link);
        assert!(busy > 25_000, "{busy}");
        hour(&mut s, link, 100_000, 0, false);
        let free = s.estimate(link, Tick(0)).unwrap().0;
        assert_eq!(total(&s, link), free * CAP_TIMES);
    }
}
