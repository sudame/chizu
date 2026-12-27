//! 走っている車が、混んだ道を避けて残りの経路を選び直す（設計 5.3）。
//!
//! 出発のあとに先の道が混み始めても、列に加わる前に空いている道へ回れるようにする。どの車も時間帯（[`BAND_TICKS`]）に
//! 1 回だけ見直す。見直す tick は主体の番号で散らすので、同じ列へ向かう車が同じ tick にそろって同じ道へ移ることがなく、
//! 1 tick に探す経路の数も小さい。

use std::sync::Arc;

use super::{Ends, Trip, Trips, car, driven_ms, plan};
use crate::network::{LaneMode, Network};
use crate::routing::{AstarRouter, BAND_TICKS, Delays, Route};
use crate::units::Tick;

/// 選び直した経路の費用が、いまの経路の残りの費用よりこの時間（ms）以上小さくなければ、経路を変えない。
/// 遅れは時間帯ごとの見積もりなので、わずかな差で行ったり来たりしないようにする。先の道の遅れの和が
/// これに満たない車は、変えても得にならないので探さない。
const MIN_GAIN_MS: u64 = 30_000;

/// 同じく、いまの経路の残りの費用に対する割合（百分率）の下限。
const MIN_GAIN_PERCENT: u64 = 10;

/// 残りの費用が `was` の経路から `will` の経路へ変える値打ちがあるか。
fn worth_it(was: u64, will: u64) -> bool {
    let gain = MIN_GAIN_MS.max(was / 100 * MIN_GAIN_PERCENT);
    will.saturating_add(gain) <= was
}

/// 車 `t` が経路を見直すなら、いまの位置と行き先の位置。次のノードの通り抜けの区間に入った車は、もう曲がる向きを
/// 決めているので見直さない。
fn spots(net: &Network, delays: &Delays, t: &Trip) -> Option<Ends> {
    if !car::on_road(t) || t.bound.is_some() || t.last_leg() || t.stale_ahead(net) {
        return None;
    }
    let ahead = t.route.links[t.leg as usize + 1..]
        .iter()
        .fold(0_u64, |sum, l| sum.saturating_add(delays.get(*l)));
    if ahead < MIN_GAIN_MS {
        return None;
    }
    let to = t.dest.resolve_on(net, LaneMode::Car)?;
    Some(((t.link(), t.offset), to))
}

impl Trip {
    /// 残りの経路に、網から消えた区間があるか。
    fn stale_ahead(&self, net: &Network) -> bool {
        self.route.links[self.leg as usize..]
            .iter()
            .any(|l| net.segment(l.segment).is_none())
    }
}

impl Trips {
    /// tick `now` に見直す番の車について、遅れ `delays` を入れた費用で残りの経路を探し直し、十分に早く着くなら
    /// その経路に変える。`router` は `net` と `delays` に合わせてあること。
    ///
    /// 通ってきたリンクと、いまの位置、速さ、車線、行き先は変えない。いまの車線から次のリンクへ進めない経路には
    /// 変えない。列の途中で車線をまたいで曲がらないようにするためである。
    /// 停止線で止まりきれない車も、次のリンクは変えない。ほかの車や歩く人が前の向きを見て決めたあとに、譲り合いを
    /// 確かめていない向きへ入らないようにするためである。
    pub fn divert(&mut self, net: &Network, router: &mut AstarRouter, delays: &Delays, now: Tick) {
        if delays.is_empty() {
            return;
        }
        if router.has_bus_lanes() {
            let router = router.for_buses();
            let delays = router.delays().clone();
            self.divert_some(net, router, &delays, now, |t| t.is_bus());
            // 残りはほかの車だけである。
        }
        let split = router.has_bus_lanes();
        self.divert_some(net, router, delays, now, |t| !(split && t.is_bus()));
    }

    /// [`Trips::divert`] を、`mine` の車だけに行う。
    fn divert_some(
        &mut self,
        net: &Network,
        router: &mut AstarRouter,
        delays: &Delays,
        now: Tick,
        mine: impl Fn(&Trip) -> bool,
    ) {
        let picked: Vec<(usize, Ends)> = (0..self.rows.len())
            .skip((now.0 % BAND_TICKS) as usize)
            .step_by(BAND_TICKS as usize)
            .filter_map(|i| {
                let t = self.rows[i].as_ref().filter(|t| mine(t))?;
                Some((i, spots(net, delays, t)?))
            })
            .collect();
        if picked.is_empty() {
            return;
        }
        let ends: Vec<Ends> = picked.iter().map(|p| p.1).collect();
        let found = plan(router, net, LaneMode::Car, &ends, true);
        let g = router.graph(LaneMode::Car);
        for ((i, (here, _)), new) in picked.into_iter().zip(found) {
            let Some((route, ends, walk)) = new else {
                continue;
            };
            let t = self.rows[i].as_mut().expect("見直す車がない");
            let (done, rest) = t.route.links.split_at(t.leg as usize);
            let &[_, next, ..] = &route.links[..] else {
                continue;
            };
            if route.links == rest {
                continue;
            }
            let old = Route {
                links: rest.to_vec(),
                cost: 0,
            };
            let last = *rest.last().expect("経路にリンクがない");
            let (Some(was), Some(will)) = (
                driven_ms(g, &old, (here, (last, t.dest_offset))),
                driven_ms(g, &route, ends),
            ) else {
                continue;
            };
            let node = car::end_node(net, t.link());
            let reachable = next == rest[1]
                || (!car::committed(net, t)
                    && car::leads_to(net, router.connectors(), t.lane, node, next));
            if !reachable || !worth_it(was, will) {
                continue;
            }
            t.route = Arc::new(Route {
                links: done.iter().chain(&route.links).copied().collect(),
                cost: route.cost,
            });
            t.note_near();
            t.dest_offset = ends.1.1;
            t.walk.far_end = walk.far_end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SidewalkPos;
    use crate::command::RoadKind;
    use crate::network::{Line, LinkId};
    use crate::tile::TilePos;
    use crate::units::LaneOffset;

    /// 西の (0, 0) から東の (60, 0) へのまっすぐな道と、x=20 から x=40 まで南の y=6 を通る回り道。
    fn town() -> Network {
        let mut n = Network::new();
        for (a, b) in [
            ((0, 0), (60, 0)),
            ((20, 0), (20, 6)),
            ((20, 6), (40, 6)),
            ((40, 6), (40, 0)),
        ] {
            let line = Line::between(TilePos::new(a.0, a.1), TilePos::new(b.0, b.1)).unwrap();
            n.build_road(&line, RoadKind::Small).unwrap();
        }
        n
    }

    fn at(x: i64) -> SidewalkPos {
        SidewalkPos {
            tile: TilePos::new(x, 0),
            step: (1, 0),
            along: LaneOffset(1),
        }
    }

    /// `(x, 0)` を東へ向かう車のリンク。
    fn east(n: &Network, x: i64) -> LinkId {
        at(x).resolve_on(n, LaneMode::Car).unwrap().0
    }

    /// 西の端の近くから東の端の近くへ車を 1 台出し、`ticks` 進める。まっすぐな道の真ん中の遅れを `ms` にして
    /// 時間帯 1 つぶん見直しだけを回し、真ん中を通る経路のままかを返す。
    fn stays(ticks: u64, ms: u64) -> (bool, Trips, Network, AstarRouter) {
        let n = town();
        let mut router = AstarRouter::new(&n);
        let mut trips = Trips::default();
        let id = trips.spawn_drives(&n, &mut router, &[(at(2), at(58))], Tick::ZERO)[0]
            .expect("車を出せない");
        for k in 0..ticks {
            trips.step(&n, &mut router, Tick(k));
        }
        let middle = east(&n, 30);
        assert!(trips.get(id).unwrap().route().links.contains(&middle));
        let delays = Delays::from_sorted([(middle, ms)]);
        router.set_delays(&delays);
        for k in 0..BAND_TICKS {
            trips.divert(&n, &mut router, &delays, Tick(ticks + k));
        }
        let on = trips.get(id).unwrap().route().links.contains(&middle);
        (on, trips, n, router)
    }

    #[test]
    fn a_driving_car_turns_off_before_a_queue_and_still_arrives() {
        let (on, mut trips, n, mut router) = stays(4, 200_000);
        assert!(!on, "混んだ道へ進んだまま");
        let (id, t) = trips.iter().next().unwrap();
        // 走っている所と、そこまでに通ったリンクは変わらない。
        assert_eq!(t.link(), east(&n, 2));
        assert!(t.speed().0 > 0);
        let (mut k, mut last) = (4, t.link());
        while let Some(t) = trips.get(id) {
            last = t.link();
            trips.step(&n, &mut router, Tick(k));
            k += 1;
            assert!(k < 2_000, "着かない");
        }
        assert_eq!(last, east(&n, 58));
    }

    #[test]
    fn a_small_gain_or_a_passed_junction_keeps_the_route() {
        // 回り道は 12 マス長いので、遅れが小さければ変えない。
        assert!(stays(4, 1_000).0);
        assert!(stays(4, MIN_GAIN_MS).0);
        // 分かれ道を過ぎて混んだ道に入った車は、そのまま進む。
        assert!(stays(20, 200_000).0);
    }

    #[test]
    fn a_route_changes_only_for_a_clear_gain() {
        assert!(!worth_it(100_000, 100_000));
        assert!(!worth_it(100_000, 70_001));
        assert!(worth_it(100_000, 70_000));
        // 長い経路では、費用の割合で決める。
        assert!(!worth_it(1_000_000, 900_001));
        assert!(worth_it(1_000_000, 900_000));
    }
}
