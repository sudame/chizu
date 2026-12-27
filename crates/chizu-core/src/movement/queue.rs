//! 中速で使う、区間の計算。
//!
//! 車を車線の上で動かさず、リンクの待ち行列に入れる（MATSim の手法。`docs/design.md` の 3.1）。リンクに入った車は、
//! 所要時間（`link_stats`）が過ぎたら次のリンクへ移る。リンクから出る台数には 1 tick あたりの上限があり、次のリンクに
//! 溜められる台数が埋まっていれば、空くまで手前のリンクで待つ。これで、詰まりが手前へ伸びる。
//!
//! 1 tick の仕事は、その tick に列の先頭が動くリンクだけにかかる。歩く人は混み合いで遅れないので、一括の計算
//! （`coarse`）と同じ予定で動かす。
//!
//! 車のいまの位置は状態に持たず、要るときにリンクを抜ける tick から按分し、列の順に下げて求める。

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::congestion::{QUEUE_MS_PER_CAR, SPACING_MM, capacity_cars};
use super::link_stats::MS_PER_TICK;
use super::{LaneMode, Trips};
use crate::network::{LinkId, Network};
use crate::state_hash::{StateHash, StateHasher};
use crate::units::{LaneOffset, Tick};

/// 列の先頭でこれより長く待った車は、次のリンクが埋まっていても入れる。埋まったリンクの輪で誰も動けなくなるのを防ぐ。
const STUCK: u32 = super::junction::RESCUE;

/// 列に並ぶ車を決めるもの。リンクを抜ける tick と行で、小さいほうが先に出る。
type Place = (Tick, u32);

/// 1 本の列になって並ぶ所。路線バスだけの車線のあるリンクでは、バスとほかの車が別の列に並ぶ。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(super) struct Track {
    link: LinkId,
    /// 路線バスだけの車線の列か。
    bus: bool,
}

impl Track {
    /// 車 `t` が、いまのリンクで並ぶ列。
    pub(super) fn of(net: &Network, t: &super::Trip) -> Track {
        Track::on(net, t.link(), t.is_bus())
    }

    /// 路線バスか（`bus`）ほかの車が、リンク `link` で並ぶ列。
    fn on(net: &Network, link: LinkId, bus: bool) -> Track {
        let bus = bus && net.has_bus_lane(link);
        Track { link, bus }
    }
}

/// 列 1 本。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Queue {
    /// 次のリンクへ移る車。出る順に並べる。
    cars: Vec<Place>,
    /// このリンクの途中に着く車の台数。
    ending: u32,
    /// 次の車が出てよい、いちばん早い時刻（ms）。3 車線の道路のように、出る間が tick で割り切れないことがある。
    ready: u64,
}

impl Queue {
    fn len(&self) -> u64 {
        self.cars.len() as u64 + u64::from(self.ending)
    }

    /// 列の先頭が、次に出ようとする tick。
    fn next(&self) -> Option<Tick> {
        let ready = Tick(self.ready.div_ceil(MS_PER_TICK));
        Some(self.cars.first()?.0.max(ready))
    }

    /// 時刻 `at`（ms）に 1 台出たので、次の車が出てよい時刻を `gap`（ms）だけ後にする。
    fn sent(&mut self, at: u64, gap: u64) {
        // 続けて出るときは、tick に切り上げた端数を持ち越す。
        let going = at < self.ready + MS_PER_TICK;
        self.ready = if going { self.ready } else { at } + gap;
    }
}

/// 車のいる待ち行列。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Queues {
    links: BTreeMap<Track, Queue>,
    /// 列の先頭が次に出ようとする tick と、その列。`links` から作り直せるので、書き出さない。
    #[serde(skip)]
    heads: BTreeSet<(Tick, Track)>,
}

impl StateHash for Queues {
    fn write_state(&self, h: &mut StateHasher) {
        h.write_len(self.links.len());
        for (l, q) in &self.links {
            h.write(&l.link.segment);
            h.write(&(l.link.dir as u8 | u8::from(l.bus) << 1));
            h.write_len(q.cars.len());
            for (at, row) in &q.cars {
                h.write(at);
                h.write(row);
            }
            h.write(&q.ending);
            h.write(&q.ready);
        }
    }
}

impl Queues {
    /// 列 `track` を `f` で変え、先頭の車が出ようとする tick を直す。車のいなくなった列は消す。
    fn change<R>(&mut self, track: Track, f: impl FnOnce(&mut Queue) -> R) -> R {
        let q = self.links.entry(track).or_default();
        let before = q.next();
        let out = f(q);
        let (after, empty) = (q.next(), q.len() == 0);
        if before != after {
            if let Some(at) = before {
                self.heads.remove(&(at, track));
            }
            if let Some(at) = after {
                self.heads.insert((at, track));
            }
        }
        if empty {
            self.links.remove(&track);
        }
        out
    }

    /// 車を入れる。`place` が `None` なら、リンクの途中に着く車である。
    fn join(&mut self, track: Track, place: Option<Place>) {
        self.change(track, |q| match place {
            None => q.ending += 1,
            Some(p) => {
                let k = q.cars.partition_point(|c| *c < p);
                q.cars.insert(k, p);
            }
        });
    }

    /// [`Queues::join`] で入れた車を出す。
    pub(super) fn leave(&mut self, track: Track, place: Option<Place>) {
        self.change(track, |q| match place {
            None => q.ending -= 1,
            Some(p) => {
                let k = q.cars.binary_search(&p).expect("列に車がいない");
                q.cars.remove(k);
            }
        });
    }

    fn count(&self, track: Track) -> u64 {
        self.links.get(&track).map_or(0, Queue::len)
    }

    /// 列 `track` で、場所 `place` より前にいる車の行。
    fn ahead(&self, track: Track, place: Place) -> impl Iterator<Item = usize> + '_ {
        let cars = self.links.get(&track).map_or(&[][..], |q| &q.cars[..]);
        let n = cars.partition_point(|c| *c < place);
        cars[..n].iter().map(|c| c.1 as usize)
    }

    pub(super) fn clear(&mut self) {
        (self.links, self.heads) = Default::default();
    }

    /// `heads` を作り直す。読み戻した街に使う。
    pub(super) fn restore_heads(&mut self) {
        let heads = self.links.iter().filter_map(|(l, q)| Some((q.next()?, *l)));
        self.heads = heads.collect();
    }

    /// 列が、車 `cars`（いる列、列での場所）とちょうど合うか。
    pub(super) fn holds(&self, cars: impl Iterator<Item = (Track, Option<Place>)>) -> bool {
        let mut expected = Queues::default();
        for (link, place) in cars {
            expected.links.entry(link).or_default().ending += u32::from(place.is_none());
            if let Some(p) = place {
                expected.links.entry(link).or_default().cars.push(p);
            }
        }
        for q in expected.links.values_mut() {
            q.cars.sort_unstable();
        }
        self.links.len() == expected.links.len()
            && self
                .links
                .iter()
                .zip(&expected.links)
                .all(|((l, q), (m, e))| l == m && q.cars == e.cars && q.ending == e.ending)
    }
}

/// 列から車が 1 台出てから、次の車が出られるまでの間（ms）。
fn headway(net: &Network, track: Track) -> u64 {
    let lanes = net.lanes_for(track.link, track.bus).count().max(1) as u64;
    QUEUE_MS_PER_CAR / lanes
}

impl Trips {
    /// 行 `i` の車を、いまのリンクの列に、いまの位置から入れる。
    pub(super) fn enqueue(&mut self, net: &Network, i: usize) {
        let now = self.clock;
        let t = self.rows[i].as_mut().expect("列に入れる車がない");
        let link = t.link();
        let last = t.leg as usize + 1 == t.route.links.len();
        let to = if last { t.dest_offset } else { t.link_len };
        let part = u64::from(to.0.saturating_sub(t.offset.0));
        let (free, delay) = self
            .stats
            .estimate(link, now)
            .expect("所要時間の表にリンクがない");
        let delay = super::coarse::own_lane_delay(net, link, t.is_bus(), delay);
        // 待ちはリンクの終わりで起きるので、途中から入っても全部かかり、途中で着くならかからない。
        let ms = free * part / u64::from(t.link_len.0.max(1)) + if last { 0 } else { delay };
        // 切り上げると、リンクの数だけ遅れが積もるので、四捨五入する。
        let ticks = ((ms + MS_PER_TICK / 2) / MS_PER_TICK).max(1);
        let exit = Tick(now.0 + ticks);
        let place = (exit, super::coarse::row_id(i));
        let track = Track::of(net, t);
        t.queued(now, place, track, last, part / ticks);
        self.queues.join(track, (!last).then_some(place));
        if last {
            self.due.insert(place);
        }
    }

    /// tick `clock` に列の先頭から出られる車を、次のリンクへ移す。
    pub(super) fn advance_queues(&mut self, net: &Network) {
        let now = self.clock;
        let heads = self.queues.heads.iter().take_while(|h| h.0 <= now);
        let mut turns: Vec<_> = heads
            .map(|&(_, track)| {
                let (_, i) = self.queues.links[&track].cars[0];
                let t = self.rows[i as usize].as_ref().expect("列の車がない");
                (core::cmp::Reverse(t.waited), i, track)
            })
            .collect();
        // 1 台ぶんの空きを何本ものリンクが取り合うときは、長く待った車から入れる。
        turns.sort_unstable();
        // この tick に空いた場所には、次の tick から入れる。すぐに入れると、先に確かめて待たされた車より、
        // あとで確かめる車が先に入る。
        let mut freed = BTreeMap::<Track, u64>::new();
        for (_, i, track) in turns {
            let row = i as usize;
            let t = self.rows[row].as_mut().expect("列の車がない");
            let bus = t.is_bus();
            let next = Track::on(net, t.route.links[t.leg as usize + 1], bus);
            let free = freed.get(&next).copied().unwrap_or(0);
            let full = self.queues.count(next) + free >= capacity_cars(net, next.link, next.bus);
            if full && t.waited < STUCK {
                // 先頭が出る tick は過ぎたままなので、次の tick にも確かめる。
                t.waited += 1;
                continue;
            }
            self.unschedule(row);
            *freed.entry(track).or_default() += 1;
            if self.queues.count(track) > 0 {
                let (at, gap) = (now.0 * MS_PER_TICK, headway(net, track));
                self.queues.change(track, |q| q.sent(at, gap));
            }
            let t = self.rows[row].as_mut().expect("列の車がない");
            if let Some(from) = t.entered.replace(now) {
                self.note_passed(net, track.link, now.0 - from.0, bus);
            }
            let t = self.rows[row].as_mut().expect("列の車がない");
            t.waited = 0;
            t.leg += 1;
            let lanes = net.lanes_for(next.link, bus).count().max(1);
            let lane = net.lanes_for(next.link, bus).nth(row % lanes);
            t.enter(net, LaneOffset::START, lane);
            t.blend = None;
            self.enqueue(net, row);
        }
    }

    /// 列の車が、同じ車線で前に並ぶ車の後ろに収まるように下げた位置。
    pub(super) fn behind_queue(&self, t: &super::Trip, at: LaneOffset) -> LaneOffset {
        let Some((track, place)) = t.queue_place() else {
            return at;
        };
        let rows = self.queues.ahead(track, place);
        let same = rows.filter(|i| self.rows[*i].as_ref().is_some_and(|c| c.lane == t.lane));
        let back = same.count() as u64 * SPACING_MM;
        let end = u64::from(t.link_len.0).saturating_sub(back);
        LaneOffset(at.0.min(u32::try_from(end).expect("リンクが長すぎる")))
    }

    /// 車 `t` が、リンクを抜ける tick を過ぎても列で待っているか。
    pub(crate) fn is_held(&self, t: &super::Trip) -> bool {
        t.mode == LaneMode::Car
            && t.queue_place()
                .is_some_and(|(_, (exit, _))| exit <= self.clock)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{SidewalkPos, congestion::Congestion};
    use super::*;
    use crate::command::{Detail, RoadKind};
    use crate::network::Line;
    use crate::routing::AstarRouter;
    use crate::tile::TilePos;

    /// 横の通り。2 車線の道路が 1 車線に狭まり、その先の 1 車線へ続く。
    fn narrowing() -> Network {
        let mut net = Network::new();
        for (x, kind) in [
            (0, RoadKind::Medium),
            (20, RoadKind::Small),
            (40, RoadKind::Small),
        ] {
            let line = Line::between(TilePos::new(x, 0), TilePos::new(x + 20, 0)).unwrap();
            net.build_road(&line, kind).unwrap();
            let side = Line::between(TilePos::new(x + 20, 0), TilePos::new(x + 20, 5)).unwrap();
            net.build_road(&side, RoadKind::Small).unwrap();
        }
        net
    }

    /// 通りの左の端から右の端へ、`n` 台が一度に出る。
    fn rush(net: &Network, router: &mut AstarRouter, n: usize) -> Trips {
        let at = |x| SidewalkPos {
            tile: TilePos::new(x, 0),
            step: (1, 0),
            along: LaneOffset(1),
        };
        let mut trips = Trips::default();
        trips.begin_tick(net, Tick(0), Detail::Links);
        let ids = trips.spawn_drives(net, router, &vec![(at(2), at(58)); n], Tick(0));
        assert!(ids.iter().all(Option::is_some));
        trips
    }

    /// 狭い道路が埋まると、手前の広い道路で車が待つ。埋まったリンクには入らず、どの車も着く。
    #[test]
    fn a_full_link_holds_cars_on_the_link_before_it() {
        let net = narrowing();
        let mut router = AstarRouter::new(&net);
        let mut trips = rush(&net, &mut router, 80);
        let route = trips.rows[0].as_ref().unwrap().route.links.clone();
        assert_eq!(route.len(), 3);
        let room = capacity_cars(&net, route[1], false);
        let (mut fullest, mut jammed) = (0, false);
        let mut last = 0;
        for tick in 0..2_000 {
            trips.begin_tick(&net, Tick(tick), Detail::Links);
            trips.step(&net, &mut router, Tick(tick));
            assert!(trips.is_consistent(&net, true));
            let n = trips.queues.count(Track::on(&net, route[1], false));
            assert!(n <= room, "{room} 台のリンクに {n} 台いる");
            fullest = fullest.max(n);
            jammed |= trips.congestion(&net).get(&route[0].segment) == Some(&Congestion::Jammed);
            if trips.rows.iter().flatten().any(|t| t.mode == LaneMode::Car) {
                last = tick;
            }
        }
        assert_eq!(fullest, room);
        assert!(jammed, "手前の道路が詰まって見えない");
        // 1 車線の道路から出る間は 4 tick なので、80 台が出るには 316 tick かかる。
        assert!((316..600).contains(&last), "最後の車が {last} に着いた");
        assert!(trips.queues.links.is_empty());
    }

    /// 列で待つ車は、重ならずに並んで見える。
    #[test]
    fn queued_cars_are_drawn_one_behind_another() {
        let net = narrowing();
        let mut router = AstarRouter::new(&net);
        let mut trips = rush(&net, &mut router, 80);
        for tick in 0..100 {
            trips.begin_tick(&net, Tick(tick), Detail::Links);
            trips.step(&net, &mut router, Tick(tick));
        }
        // 1 本目のリンクには、同じ tick に出た車が並ぶ。
        for leg in [0, 1] {
            let held = trips.rows.iter().flatten();
            let mut held: Vec<_> = held
                .filter(|t| t.leg == leg && trips.is_held(t))
                .map(|t| (t.lane, trips.placed(&net, t).offset.0))
                .collect();
            held.sort_unstable();
            assert!(held.len() > 3, "待つ車が {} 台しかいない", held.len());
            // 列がリンクより長いと、はみ出す車はリンクの始まりに重なる。
            let apart = |w: &[(crate::network::LaneId, u32)]| {
                w[0].0 != w[1].0 || w[0].1 == 0 || u64::from(w[1].1 - w[0].1) >= SPACING_MM
            };
            assert!(held.windows(2).all(apart), "重なっている: {held:?}");
        }
    }

    /// 出る先が埋まったまま動かない列でも、先頭の車はいつか入る。
    #[test]
    fn a_car_stuck_at_the_head_is_let_in_at_last() {
        let net = narrowing();
        let mut router = AstarRouter::new(&net);
        let mut trips = rush(&net, &mut router, 1);
        let next = trips.rows[0].as_ref().unwrap().route.links[1];
        for _ in 0..capacity_cars(&net, next, false) {
            trips.queues.join(Track::on(&net, next, false), None);
        }
        let entered = (0..1_000).find(|tick| {
            trips.begin_tick(&net, Tick(*tick), Detail::Links);
            trips.step(&net, &mut router, Tick(*tick));
            trips.rows[0].as_ref().unwrap().leg == 1
        });
        assert!(entered.is_some_and(|t| t > u64::from(STUCK)), "{entered:?}");
    }

    /// 詰まったリンクへ 2 本のリンクから入るときは、どの順に来ても、ほぼ同じ台数ずつ入る。
    #[test]
    fn two_roads_into_a_full_link_take_turns() {
        let mut net = Network::new();
        for (from, to) in [
            ((0, 0), (20, 0)),
            ((20, 20), (20, 0)),
            ((20, 0), (40, 0)),
            ((40, 0), (60, 0)),
            ((40, 0), (40, 5)),
        ] {
            let line = Line::between(TilePos::new(from.0, from.1), TilePos::new(to.0, to.1));
            net.build_road(&line.unwrap(), RoadKind::Small).unwrap();
        }
        let fresh = AstarRouter::new(&net);
        let spot = |x, y, step| SidewalkPos {
            tile: TilePos::new(x, y),
            step,
            along: LaneOffset(1),
        };
        let from = [spot(2, 0, (1, 0)), spot(20, 18, (0, -1))];
        for delay in 0..6 {
            let (mut trips, mut router) = (Trips::default(), fresh.clone());
            let mut group = Vec::new();
            for tick in 0..600 {
                trips.begin_tick(&net, Tick(tick), Detail::Links);
                for (k, from) in from.iter().enumerate() {
                    if tick == k as u64 * delay {
                        let legs = vec![(*from, spot(58, 0, (1, 0))); 200];
                        let ids = trips.spawn_drives(&net, &mut router, &legs, Tick(tick));
                        group.extend(ids.into_iter().map(|id| (id.unwrap().slot(), k)));
                    }
                }
                trips.step(&net, &mut router, Tick(tick));
            }
            let mut passed = [0_u32; 2];
            for (row, k) in group {
                let t = trips.rows[row].as_ref();
                passed[k] += u32::from(t.is_none_or(|t| t.mode != LaneMode::Car || t.leg > 0));
            }
            assert!(passed[0] + passed[1] > 100, "{delay}: {passed:?}");
            assert!(passed[0].abs_diff(passed[1]) < 20, "{delay}: {passed:?}");
        }
    }

    /// 続けて出る台数は、車線の数に比例する。
    #[test]
    fn the_flow_grows_with_the_number_of_lanes() {
        for (gap, cars) in [(4_000, 25), (2_000, 50), (4_000 / 3, 75)] {
            let mut q = Queue {
                cars: vec![(Tick(0), 0)],
                ..Queue::default()
            };
            let (mut now, mut n) = (0, 0);
            while now < 100 {
                q.sent(now * MS_PER_TICK, gap);
                n += 1;
                now = q.next().unwrap().0;
            }
            assert_eq!(n, cars, "{gap}");
        }
    }

    /// 列と車の予定が食い違う表は、読み戻すときに断る。
    #[test]
    fn broken_queues_are_found() {
        let net = narrowing();
        let mut router = AstarRouter::new(&net);
        let good = rush(&net, &mut router, 3);
        assert!(good.is_consistent(&net, true));
        let track = Track::of(&net, good.rows[0].as_ref().unwrap());
        let place = good.rows[0].as_ref().unwrap().queue_place().unwrap().1;
        type Case<'a> = (&'a str, &'a dyn Fn(&mut Trips));
        let cases: [Case; 6] = [
            ("列にいない車", &|t| {
                t.queues.leave(track, Some(place))
            }),
            ("列にだけいる車", &|t| {
                t.queues.join(track, Some((Tick(9), 99)));
            }),
            ("多く数えた着く車", &|t| t.queues.join(track, None)),
            ("空の列", &|t| t.queues.clear()),
            ("別の計算に残った列", &|t| t.detail = Detail::Whole),
            ("抜ける tick のない予定", &|t| {
                t.rows[0].as_mut().unwrap().forget_ends();
            }),
        ];
        for (what, edit) in cases {
            let mut t = good.clone();
            edit(&mut t);
            assert!(!t.is_consistent(&net, true), "{what}");
        }
    }
}
