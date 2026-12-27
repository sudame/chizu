//! 最高速で使う、一括の計算。予定で動く主体の扱いは、中速の区間の計算（`queue`）と共有する。
//!
//! 移動の主体を車線や歩道の上で動かさず、区切り（歩く、車で走る）を始めたときに、経路のリンクの所要時間
//! （`link_stats`）を足して、リンクごとの抜ける tick と着く tick を決める。1 tick の仕事は、その tick に着く主体を
//! 次の区切りへ進めることだけなので、費用は動いている主体の数によらない。駐車場、世帯の車、鉄道の待ち行列は、
//! 細かい計算と同じ処理（`parking`、`commute`）を通る。
//!
//! 主体のいまの位置は状態に持たず、要るとき（画面に描くとき、網を変えるとき、細かい計算へ戻すとき）に、
//! リンクを抜ける tick から按分して求める。

#[cfg(feature = "parallel")]
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::congestion::QUEUE_MS_PER_CAR;
use super::link_stats::{HOUR_TICKS, MS_PER_TICK};
use super::queue::Track;
use super::{SidewalkPos, Trip, Trips, crossing, pos};
use crate::command::Detail;
use crate::network::{LaneMode, LinkId, Network};
use crate::routing::{AstarRouter, Delays, WALK_SPEED};
use crate::state_hash::{StateHash, StateHasher};
use crate::units::{LaneOffset, MmPerTick, Tick};

/// 一括の計算での、いまの区切りの予定。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Schedule {
    /// 主体の `leg` と `offset` にいた tick。
    since: Tick,
    /// `leg` から先のリンクを抜ける tick。最後は、着く tick である。
    ends: Vec<Tick>,
    /// 区間の計算の車なら、入っている列、そこが着くリンクか、車の行。`ends` は、そのリンクを抜けるか着く tick だけになる。
    queue: Option<(Track, bool, u32)>,
}

impl StateHash for Schedule {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.since);
        h.write_len(self.ends.len());
        for t in &self.ends {
            h.write(t);
        }
    }
}

impl Schedule {
    fn arrival(&self) -> Tick {
        *self.ends.last().expect("予定にリンクがない")
    }

    /// tick `now` までに抜けたリンクの数。最後のリンクは抜けない。
    fn passed(&self, now: Tick) -> usize {
        self.ends[..self.ends.len() - 1].partition_point(|t| *t <= now)
    }

    /// 車の、入っている列と場所。
    fn place(&self) -> Option<(Track, Option<(Tick, u32)>)> {
        let (link, last, row) = self.queue?;
        Some((link, (!last).then(|| (self.arrival(), row))))
    }
}

/// 台数の見込みを数える先の長さの上限。1 日ぶんの時間帯を使い回しているので、1 周する手前までにする。
const EXPECT_TICKS: u64 = 23 * HOUR_TICKS;

impl Trip {
    #[cfg(test)]
    pub(super) fn forget_ends(&mut self) {
        self.schedule.as_mut().expect("予定がない").ends.clear();
    }

    /// 区間の計算の列に入れた。
    pub(super) fn queued(
        &mut self,
        now: Tick,
        (exit, row): (Tick, u32),
        track: Track,
        last: bool,
        speed: u64,
    ) {
        self.speed = MmPerTick(i32::try_from(speed).expect("速さがあふれた"));
        self.schedule = Some(Schedule {
            since: now,
            ends: vec![exit],
            queue: Some((track, last, row)),
        });
    }

    /// 区間の計算の車の、入っている列と、そこを抜ける tick と行。
    pub(super) fn queue_place(&self) -> Option<(Track, (Tick, u32))> {
        let s = self.schedule.as_ref()?;
        let (link, _, row) = s.queue?;
        Some((link, (s.arrival(), row)))
    }

    /// tick `now` にいるリンク。
    pub(super) fn spot_link(&self, now: Tick) -> LinkId {
        let passed = self.schedule.as_ref().map_or(0, |s| s.passed(now));
        self.route.links[self.leg as usize + passed]
    }

    /// 予定のうち、台数の見込みに数えるリンクと抜ける tick。細かい計算で測るのと同じく、途中から入ったリンクと
    /// 着くリンクは数えない。歩く人は数えない。
    fn counted(&self) -> impl Iterator<Item = (LinkId, Tick)> + '_ {
        let car = self.schedule.iter().filter(|_| self.mode == LaneMode::Car);
        car.flat_map(|s| {
            let links = self.route.links[self.leg as usize..].iter().copied();
            links
                .zip(s.ends.iter().copied())
                .take(s.ends.len() - 1)
                .skip(usize::from(self.entered.is_none()))
                .filter(|(_, at)| at.0 < s.since.0 + EXPECT_TICKS)
        })
    }

    /// tick `now` にいるリンクの、経路の中での番号と、その始まりからの距離。リンクの長さが分からなければ `None`。
    fn spot_at(&self, net: &Network, now: Tick) -> Option<(usize, LaneOffset)> {
        let Some(s) = &self.schedule else {
            return Some((self.leg as usize, self.offset));
        };
        let k = s.passed(now);
        let leg = self.leg as usize + k;
        let (from, since) = if k == 0 {
            (self.offset.0, s.since)
        } else {
            (0, s.ends[k - 1])
        };
        let to = if leg + 1 == self.route.links.len() {
            self.dest_offset.0
        } else if k == 0 {
            self.link_len.0
        } else {
            pos::link_geometry(net, self.route.links[leg])?.2.0
        };
        let whole = s.ends[k].0.saturating_sub(since.0).max(1);
        let gone = now.0.saturating_sub(since.0).min(whole);
        let step = u64::from(to.saturating_sub(from)) * gone / whole;
        Some((
            leg,
            LaneOffset(from + u32::try_from(step).expect("リンクの長さを超えた")),
        ))
    }

    /// 一括の計算の主体を、tick `now` にいるリンクと位置まで進める。着く tick は変えない。
    pub(super) fn catch_up(&mut self, net: &Network, now: Tick) {
        let Some((leg, offset)) = self.spot_at(net, now) else {
            return;
        };
        let Some(mut s) = self.schedule.take() else {
            return;
        };
        let k = s.passed(now);
        if now > s.since && self.walk.jay.take().is_some() {
            // 歩き出す前の横切りは、すぐに済ませたものとする。
            self.walk.far = !self.walk.far;
        }
        while (self.leg as usize) < leg {
            // 歩く人は、交差点ごとに、細かい計算と同じ決まりで歩道の側を変える。
            let far = (self.mode == LaneMode::Sidewalk).then(|| self.departure(net).0);
            self.across = None;
            self.leg += 1;
            self.enter(net, LaneOffset::START, None);
            self.blend = None;
            if let Some(far) = far {
                self.walk.far = far;
            }
        }
        if k > 0 {
            self.entered = Some(s.ends[k - 1]);
            s.ends.drain(..k);
        }
        self.offset = offset;
        s.since = now;
        self.schedule = Some(s);
    }
}

impl Trips {
    /// 車がリンク `link` を `ticks` で抜けたことを、所要時間の表に入れる。専用の車線を走ったバス（`bus`）は、台数だけを
    /// 数えて時間は見込みのままにする。ほかの車の時間の見込みを、列に並ばないバスで短くしないためである。
    pub(super) fn note_passed(&mut self, net: &Network, link: LinkId, ticks: u64, bus: bool) {
        let own = bus && net.has_bus_lane(link);
        let usual = self.stats.estimate(link, self.clock).filter(|_| own);
        let ticks = usual.map_or(ticks, |(free, delay)| (free + delay).div_ceil(MS_PER_TICK));
        self.stats.passed(link, ticks, self.clock);
    }

    /// 粗い計算（区間の計算か一括の計算）で動かしているか。
    pub fn is_coarse(&self) -> bool {
        self.detail != Detail::Fine
    }

    /// いまの時間帯に各リンクを抜けた車の台数。通った車のないリンクは載せない。一括の計算では、
    /// この時間帯に抜ける見込みの台数である。
    pub fn link_volumes(&self) -> Vec<(LinkId, u32)> {
        self.stats.volumes(self.clock)
    }

    /// tick `now` の頭で呼ぶ。計算を `detail` に合わせて切り替え、所要時間の表の時間帯を進める。
    /// 粗い計算で、経路の費用に足す遅れが変わったら、その遅れを返す。
    pub(crate) fn begin_tick(
        &mut self,
        net: &Network,
        now: Tick,
        detail: Detail,
    ) -> Option<Delays> {
        self.stats.sync(net);
        let new_hour = now.0.is_multiple_of(HOUR_TICKS) && now > Tick::ZERO;
        if new_hour {
            if self.switched_at.0 <= now.0 - HOUR_TICKS {
                self.stats.close_hour(now, !self.is_coarse());
            } else {
                self.stats.drop_hour(now);
            }
        }
        let switched = detail != self.detail;
        if switched {
            self.stats.forget_counts();
            (self.clock, self.switched_at) = (now, now);
            if self.is_coarse() {
                self.leave_coarse(net, detail);
            }
            self.detail = detail;
            if self.is_coarse() {
                self.enter_coarse(net);
            }
        }
        self.clock = now;
        (self.is_coarse() && (switched || new_hour)).then(|| self.stats.delays(now))
    }

    /// 主体を、いまの位置から先の予定に置き換える。
    fn enter_coarse(&mut self, net: &Network) {
        for i in 0..self.rows.len() {
            let Some(t) = self.rows[i].as_mut() else {
                continue;
            };
            (t.waiting, t.rejoining, t.bound, t.across) = (false, false, None, None);
            (t.waited, t.yielded, t.stalled) = (0, 0, 0);
            t.walk.hold = false;
            t.offset = t.offset.min(t.link_len);
            self.schedule(net, i);
        }
    }

    /// 予定で動いていた主体を、いまの位置に置く。細かい計算に移るなら、車は、道路の途中で車線に戻るのを待つ車として置き、
    /// 空いた車線に順に入れる。
    fn leave_coarse(&mut self, net: &Network, to: Detail) {
        self.catch_up(net);
        self.due.clear();
        self.queues.clear();
        self.exits.clear();
        self.bus_exits.clear();
        (self.counted_since, self.counted_version) = (self.clock, net.version());
        for t in self.rows.iter_mut().flatten() {
            t.schedule = None;
            if t.mode == LaneMode::Car && to == Detail::Fine {
                t.waited = 0;
                (t.speed, t.waiting, t.rejoining) = (MmPerTick::ZERO, true, true);
            }
        }
    }

    /// 網を変える前に呼ぶ。粗い計算の主体を、いまの位置まで進めておく。網が変わったあとでは、
    /// 通ってきたリンクが消えていて位置を求められないことがあるためである。
    pub(crate) fn catch_up(&mut self, net: &Network) {
        // 列で待つ車の位置は前の車の車線で決まるので、行を動かす前に求めておく。列の車は、進めてもリンクと車線が
        // 変わらないので、先に求めても同じである。そのあとは主体ごとに決まるので、並列に進められる。
        let limits: Vec<(usize, LaneOffset)> = self
            .iter()
            .filter(|(_, t)| t.queue_place().is_some())
            .map(|(id, t)| (id.slot(), self.behind_queue(t, LaneOffset(u32::MAX))))
            .collect();
        let now = self.clock;
        #[cfg(feature = "parallel")]
        self.rows
            .par_iter_mut()
            .with_min_len(256)
            .flatten()
            .for_each(|t| t.catch_up(net, now));
        #[cfg(not(feature = "parallel"))]
        for t in self.rows.iter_mut().flatten() {
            t.catch_up(net, now);
        }
        for (i, limit) in limits {
            let t = self.rows[i].as_mut().expect("列の車がいない");
            t.offset = t.offset.min(limit);
        }
    }

    /// 行 `i` の主体の、いまの位置から先のリンクを抜ける tick を決め、着く tick に積む。
    pub(super) fn schedule(&mut self, net: &Network, i: usize) {
        self.unschedule(i);
        let car = self.rows[i].as_ref().map(|t| t.mode) == Some(LaneMode::Car);
        if self.detail == Detail::Links && car {
            return self.enqueue(net, i);
        }
        let now = self.clock;
        let t = self.rows[i].as_mut().expect("予定を立てる主体がない");
        let n = t.route.links.len();
        let mut ms = now.0 * MS_PER_TICK;
        if t.walk.jay.is_some() {
            let width = u64::from(crossing::width(net, t.link().segment));
            ms += width * MS_PER_TICK / u64::from(WALK_SPEED.0.unsigned_abs());
        }
        let mut ends = Vec::with_capacity(n - t.leg as usize);
        let mut far = 0_u64;
        for k in t.leg as usize..n {
            let link = t.route.links[k];
            let len = pos::link_geometry(net, link)
                .expect("経路のリンクがない")
                .2
                .0;
            let from = if k == t.leg as usize { t.offset.0 } else { 0 };
            let last = k + 1 == n;
            let to = if last { t.dest_offset.0 } else { len };
            let part = u64::from(to.saturating_sub(from));
            let (free, delay) = self
                .stats
                .estimate(link, Tick(ms / MS_PER_TICK))
                .expect("所要時間の表にリンクがない");
            let delay = own_lane_delay(net, link, t.is_bus(), delay);
            // 待ちはリンクの終わりで起きるので、途中から入っても全部かかり、途中で着くならかからない。
            ms += free * part / u64::from(len.max(1)) + if last { 0 } else { delay };
            far += part;
            ends.push(Tick(ms.div_ceil(MS_PER_TICK).max(now.0 + 1)));
        }
        let s = Schedule {
            since: now,
            ends,
            queue: None,
        };
        let arrival = s.arrival();
        let speed = far / (arrival.0 - now.0);
        t.speed = MmPerTick(i32::try_from(speed).expect("速さがあふれた"));
        t.blend = None;
        t.schedule = Some(s);
        for (link, at) in t.counted() {
            self.stats.expect(link, at);
        }
        self.due.insert((arrival, row_id(i)));
    }

    /// 行 `i` の主体の、着く tick を外す。これから抜けるはずだったリンクの台数の見込みも取り消す。
    pub(super) fn unschedule(&mut self, i: usize) {
        let Some(t) = &self.rows[i] else {
            return;
        };
        if let Some(s) = &t.schedule {
            self.due.remove(&(s.arrival(), row_id(i)));
            if let Some((link, place)) = s.place() {
                self.queues.leave(link, place);
            }
        }
        for (link, at) in t.counted().filter(|(_, at)| *at > self.clock) {
            self.stats.unexpect(link, at);
        }
    }

    /// tick `now` までに区切りの終わりに着く主体の行を、番号の順に取り出す。
    pub(super) fn take_due(&mut self, net: &Network, now: Tick) -> Vec<usize> {
        let mut out = Vec::new();
        while let Some(&(at, i)) = self.due.first() {
            if at > now {
                break;
            }
            self.due.pop_first();
            let i = i as usize;
            let queued = self.rows[i]
                .as_ref()
                .and_then(|t| t.schedule.as_ref()?.place());
            if let Some((link, place)) = queued {
                self.queues.leave(link, place);
            }
            let t = self.rows[i].as_mut().expect("着いた主体がない");
            t.schedule = None;
            t.leg = u32::try_from(t.route.links.len() - 1).expect("経路が長すぎる");
            t.enter(net, t.dest_offset, None);
            t.blend = None;
            t.walk.jay = None;
            out.push(i);
        }
        out.sort_unstable();
        out
    }

    /// tick `until` より前に区切りの終わりに着く主体の行。
    pub(super) fn due_before(&self, until: Tick) -> Vec<usize> {
        self.due
            .iter()
            .take_while(|(at, _)| *at < until)
            .map(|(_, i)| *i as usize)
            .collect()
    }

    /// 移動 `id` が、いまの区切りの終わりに `until` より前に着く予定か。
    pub(crate) fn arrives_before(&self, id: super::TripId, until: Tick) -> bool {
        let schedule = self.get(id).and_then(|t| t.schedule.as_ref());
        schedule.is_some_and(|s| s.queue.is_none_or(|q| q.1) && s.arrival() < until)
    }

    /// 読み戻した主体が、粗い計算のときだけ予定を持ち、予定が残りのリンクと、列がその車と合うか。
    pub(super) fn schedules_are_consistent(&self, net: &Network) -> bool {
        let good = |(i, t): (usize, &Trip)| match &t.schedule {
            None => !self.is_coarse(),
            Some(s) if self.detail == Detail::Links && t.mode == LaneMode::Car => {
                let last = t.leg as usize + 1 == t.route.links.len();
                s.ends.len() == 1 && s.queue == Some((Track::of(net, t), last, row_id(i)))
            }
            Some(s) => {
                self.is_coarse()
                    && s.queue.is_none()
                    && s.ends.len() == t.route.links.len().saturating_sub(t.leg as usize)
                    && s.ends.is_sorted()
                    && s.ends.last().is_some_and(|end| *end > s.since)
            }
        };
        let rows = || self.rows.iter().enumerate();
        // 列の場所は予定から求めるので、予定が合うことを先に確かめる。
        rows().all(|(i, t)| t.as_ref().is_none_or(|t| good((i, t))))
            && self
                .queues
                .holds(rows().filter_map(|(_, t)| t.as_ref()?.schedule.as_ref()?.place()))
    }

    /// 着く tick の並びと列の先頭を、主体の予定から作り直す。読み戻した街に使う。
    pub(crate) fn restore_due(&mut self) {
        self.queues.restore_heads();
        self.due = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let s = t.as_ref()?.schedule.as_ref()?;
                // 列で待つ車は、着く tick がまだ決まっていない。
                (s.queue.is_none_or(|q| q.1)).then(|| (s.arrival(), row_id(i)))
            })
            .collect();
    }

    /// 主体 `t` を、いまの位置に進めた写し。細かい計算の主体は、そのままの写しになる。
    pub(crate) fn placed(&self, net: &Network, t: &Trip) -> Trip {
        let mut t = t.clone();
        self.place(net, &mut t);
        t
    }

    /// 粗い計算の主体 `t` を、いまの位置まで進める。
    fn place(&self, net: &Network, t: &mut Trip) {
        t.catch_up(net, self.clock);
        t.offset = self.behind_queue(t, t.offset);
    }

    /// 主体 `t` の、いまの位置。
    pub(crate) fn position_of(&self, net: &Network, t: &Trip) -> SidewalkPos {
        let placed = || {
            t.schedule.as_ref()?;
            let (leg, offset) = t.spot_at(net, self.clock)?;
            let (start, step, _) = pos::link_geometry(net, t.route.links[leg])?;
            Some(SidewalkPos::along(
                start,
                step,
                self.behind_queue(t, offset),
            ))
        };
        placed().unwrap_or_else(|| t.position())
    }

    /// 1 tick 進め、区切りの終わりに着いた行を返す。
    pub(super) fn advance_coarse(&mut self, net: &Network, router: &AstarRouter) -> Vec<usize> {
        debug_assert_eq!(
            router.version(),
            net.version(),
            "経路探索が古い網のままである"
        );
        self.lights = super::signal::Lights {
            now: self.clock,
            ..Default::default()
        };
        let done = self.take_due(net, self.clock);
        self.advance_queues(net);
        done
    }
}

/// 路線バスだけの車線を走るバス（`bus`）の、リンクを抜けるまでの遅れ（ms）。経路の費用
/// （`Delay::on_own_lane`）と同じ上限までにする。ほかの車と、専用の車線のないリンクでは `delay` のままにする。
pub(super) fn own_lane_delay(net: &Network, link: LinkId, bus: bool, delay: u64) -> u64 {
    if bus && net.has_bus_lane(link) {
        delay.min(QUEUE_MS_PER_CAR)
    } else {
        delay
    }
}

pub(super) fn row_id(i: usize) -> u32 {
    u32::try_from(i).expect("行の番号が u32 に収まらない")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Detail, RoadKind};
    use crate::network::Line;
    use crate::tile::TilePos;

    /// 取りやめた車の見込みは残らず、探し直した車は 2 回数えない。
    #[test]
    fn cancelled_cars_leave_no_expected_traffic() {
        let mut net = Network::new();
        for x in [0, 20, 40] {
            let line = Line::between(TilePos::new(x, 0), TilePos::new(x + 20, 0)).unwrap();
            net.build_road(&line, RoadKind::Small).unwrap();
            let side = Line::between(TilePos::new(x + 20, 0), TilePos::new(x + 20, 5)).unwrap();
            net.build_road(&side, RoadKind::Small).unwrap();
        }
        let mut router = AstarRouter::new(&net);
        let mut trips = Trips::default();
        let at = |x| SidewalkPos {
            tile: TilePos::new(x, 0),
            step: (1, 0),
            along: LaneOffset(1),
        };
        trips.begin_tick(&net, Tick(0), Detail::Whole);
        let id = trips.spawn_drives(&net, &mut router, &[(at(2), at(58))], Tick(0))[0].unwrap();
        let total = |t: &Trips| t.link_volumes().iter().map(|v| v.1).sum::<u32>();
        // 途中から入った最初のリンクと、着くリンクは数えない。
        assert_eq!(total(&trips), 1);
        trips.schedule(&net, id.slot());
        assert_eq!(total(&trips), 1);
        trips.remove(id);
        assert_eq!(total(&trips), 0);
        assert!(trips.due.is_empty());
    }

    /// 走り始めた道路、通り抜けた道路、着いた道路のどれでも、車を 1 回ずつ数える。
    #[test]
    fn every_road_on_the_way_counts_the_car_once() {
        for detail in [Detail::Fine, Detail::Links, Detail::Whole] {
            let mut net = Network::new();
            for x in [0, 20, 40] {
                let line = Line::between(TilePos::new(x, 0), TilePos::new(x + 20, 0)).unwrap();
                net.build_road(&line, RoadKind::Small).unwrap();
                let side = Line::between(TilePos::new(x + 20, 0), TilePos::new(x + 20, 5)).unwrap();
                net.build_road(&side, RoadKind::Small).unwrap();
            }
            let mut router = AstarRouter::new(&net);
            let mut trips = Trips::default();
            let at = |x| SidewalkPos {
                tile: TilePos::new(x, 0),
                step: (1, 0),
                along: LaneOffset(1),
            };
            trips.begin_tick(&net, Tick(0), detail);
            let drives = [(at(2), at(58)), (at(22), at(38))];
            trips.spawn_drives(&net, &mut router, &drives, Tick(0));
            for t in 0..=2 * HOUR_TICKS {
                trips.begin_tick(&net, Tick(t), detail);
                trips.step(&net, &mut router, Tick(t));
            }
            assert!(trips.is_empty());
            for (x, want) in [(10, 1), (30, 2), (50, 1)] {
                let id = net.segments_through(TilePos::new(x, 0))[0];
                let cars: u64 = trips.road_hours(id).cars.iter().sum();
                assert_eq!(cars, want, "{detail:?} x={x}");
            }
        }
    }
}
