//! 路肩の短い停車。
//!
//! 路肩に停まる車は、着いた所で車線を外れる。停まっているあいだは車線の上にいなく、後ろの車を止めない。出るときは、
//! 駐車場から出る車と同じ決まり（`car::place`）で車線に入る。横に空きがなければ、停まったまま待つ。
//! 停まれるのは、交差点の停止線と、交差点を抜けた直後の合流から離れた所だけである（[`curb_spot`]）。
//!
//! 停まっている移動は、行を休ませて [`CurbStop`] に置く。ID はそのまま持ち続ける。

use super::pos::{self, SidewalkPos};
use super::{
    CarPath, Finished, LaneMode, Mover, RailCrossings, Shoulder, Trip, TripId, Trips, VehicleKind,
    Via, car, crossing, flip, lane_shift, make_trip, parking, plan, stop_line,
};
use crate::network::{LinkId, Network, TILE_MM};
use crate::routing::AstarRouter;
use crate::state_hash::{StateHash, StateHasher};
use crate::units::{LaneOffset, Mm, Tick};
use serde::{Deserialize, Serialize};

/// 停止線の手前と、交差点を抜けきる所の先で、停まらない距離（mm）。車 2 台ぶんの間隔である。
/// 停止線で待つ車の列の先頭と、曲がってきたばかりの車の前には停まらない。
pub const CURB_CLEAR_MM: u32 = 2 * car::SPACING;

/// 行き先の前から、停まる所をずらしてよい距離（mm）。4 マスである。
const CURB_WALK_MM: u32 = 32_000;

/// 車線を外れてから路肩に寄せ終わるまでに進む距離（mm）。描くのに使う。
const PULL_IN_MM: u32 = 6_000;

/// 路肩に寄せ終わるまでの時間（tick）。描くのに使う。
const PULL_IN_TICKS: u64 = 4;

/// 路肩から出るときに、停まっている位置から後ろへ下がって車線に入ってよい距離（mm）。路肩の車は見えているので、
/// 駐車場から出る車のように、列の後ろまで下げて置くことはしない。
const LEAVE_BACK_MM: u32 = 3_000;

/// 路肩に停まる車の種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CurbUser {
    /// 宅配の車。
    Van,
    /// 子どもの送り迎えの車。
    School,
    /// 路線バス。
    Bus,
}

/// 路肩に停まっている移動。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurbStop {
    /// 停まっている位置。向きは車の進む向きである。
    pub at: SidewalkPos,
    /// 着いた tick。
    pub since: Tick,
    /// 停まっている車。停まっている車を持つ側の表と必ず合うので、状態ハッシュには入れない。
    pub user: CurbUser,
    /// 車線を外れた所から `at` までの距離。描画のためだけの値で、状態ハッシュには入れない。
    pulled: u32,
}

impl StateHash for CurbStop {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.at);
        h.write(&self.since);
    }
}

/// 路肩から出ようとした結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaveCurb {
    /// 車線に入って走り出した。
    Left,
    /// 車線に空きがなく、停まったままでいる。
    Blocked,
    /// 行き先までの経路がなく、停まったままでいる。
    NoRoute,
}

/// 車のリンク `link` の上で、停まってよい範囲（始まりからの距離）。短いリンクにはない。
fn curb_range(net: &Network, link: LinkId) -> Option<(u32, u32)> {
    let from = stop_line::clear_line(net, link).0 + CURB_CLEAR_MM;
    let to = stop_line::stop_line(net, link)
        .0
        .checked_sub(CURB_CLEAR_MM)?;
    (from <= to).then_some((from, to))
}

/// 出入口 `door` の前で、どちらの向きから来た車も路肩に停まれる位置。交差点に近ければ離れた所へずらし、
/// 4 マスより離れるか、リンクが短くて停まれる所がなければ `None`。
pub fn curb_spot(net: &Network, door: SidewalkPos) -> Option<SidewalkPos> {
    let (link, offset) = door.resolve_on(net, LaneMode::Car)?;
    let len = pos::link_geometry(net, link)?.2.0;
    let (mut from, mut to) = curb_range(net, link)?;
    // 一方通行の道路には、逆の向きから来る車がいない。
    if let Some((back, _)) = flip(net, (link, offset)) {
        let (b_from, b_to) = curb_range(net, back)?;
        from = from.max(len.checked_sub(b_to)?);
        to = to.min(len.checked_sub(b_from)?);
    }
    // 路肩に寄せるあいだに進む分も空ける。
    let (from, to) = (from + PULL_IN_MM, to.checked_sub(PULL_IN_MM)?);
    let at = (from <= to).then(|| offset.0.clamp(from, to))?;
    (at.abs_diff(offset.0) <= CURB_WALK_MM)
        .then(|| SidewalkPos::on_any_link(net, link, LaneOffset(at)))
        .flatten()
}

/// 位置 `at` が、いまの網でも停まってよい所か。停まったあとに道路が変わることがある。
pub fn may_stop(net: &Network, at: SidewalkPos) -> bool {
    at.resolve_on(net, LaneMode::Car)
        .and_then(|(link, offset)| Some((offset.0, curb_range(net, link)?)))
        .is_some_and(|(at, (from, to))| (from..=to).contains(&at))
}

/// リンク `link` の `offset` で車線を外れた車が、路肩に寄せ終わって止まる所。停まれる範囲に収める。
fn pull_in_end(net: &Network, link: LinkId, offset: u32) -> u32 {
    let limit = curb_range(net, link).map_or(offset, |(_, to)| to);
    (offset + PULL_IN_MM).min(limit)
}

impl Trip {
    /// いまのリンクの路肩に停まりに行く車の、寄せ終わって止まる所。描画のためだけに使う。
    pub(super) fn curb_end(&self, net: &Network) -> Option<LaneOffset> {
        use parking::Then;
        let stops = matches!(self.then, Then::Curb | Then::SchoolCurb | Then::Bus);
        let from = self.offset.0.max(self.dest_offset.0);
        (stops && self.last_leg())
            .then(|| LaneOffset(pull_in_end(net, self.link(), from).max(from)))
    }
}

impl Trips {
    /// 路肩に停まっている移動。ID の順に並ぶ。
    pub fn curb_stops(&self) -> impl Iterator<Item = (TripId, CurbStop)> + '_ {
        self.curb.iter().map(|(id, s)| (*id, *s))
    }

    /// 路肩の `at` に停まっているバスを作る。
    pub fn spawn_bus(&mut self, at: SidewalkPos, now: Tick) -> TripId {
        let ((index, generation), new) = self.slots.alloc();
        if new {
            self.rows.push(None);
        }
        let id = TripId { index, generation };
        let stop = CurbStop {
            at,
            since: now,
            user: CurbUser::Bus,
            pulled: 0,
        };
        self.curb.insert(id, stop);
        id
    }

    /// 移動 `id` が路肩に停まっているか。
    pub fn at_curb(&self, id: TripId) -> bool {
        self.curb.contains_key(&id)
    }

    /// 移動 `id` が停まっている路肩の位置。
    pub fn curb_at(&self, id: TripId) -> Option<SidewalkPos> {
        self.curb.get(&id).map(|s| s.at)
    }

    /// 路肩に着いた行 `i` を休ませて、停車に移す。
    pub(super) fn stop_at_curb(&mut self, net: &Network, i: usize, now: Tick) {
        let (index, generation) = self.slots.current(i).expect("着いた主体がない");
        let id = TripId { index, generation };
        let t = self.rows[i].take().expect("着いた主体がない");
        let user = if t.is_school_car() {
            CurbUser::School
        } else if t.is_bus() {
            CurbUser::Bus
        } else {
            CurbUser::Van
        };
        if !t.last_leg() || t.offset < t.dest_offset {
            // 詰まりの救済で着いたことになった車は、ほかの車と同じく行き先へ移す。
            let stop = CurbStop {
                at: t.dest,
                since: now,
                user,
                pulled: 0,
            };
            self.curb.insert(id, stop);
            return;
        }
        // 着いた位置から少し先まで寄せる。1 tick で行き先を通り越した車も、停まれる範囲に収める。
        let at = pull_in_end(net, t.link(), t.offset.0);
        let stop = CurbStop {
            at: SidewalkPos::along(t.start, t.step, LaneOffset(at)),
            since: now,
            user,
            pulled: at.saturating_sub(t.offset.0),
        };
        self.curb.insert(id, stop);
    }

    /// 路肩の移動 `id` を `to` へ走らせる。踏切のそばには停めないこと（車線に入る位置は踏切を避けない）。`stop_again` なら次も路肩に停まり、そうでなければ敷地に入って消える。
    pub fn leave_curb(
        &mut self,
        net: &Network,
        router: &mut AstarRouter,
        id: TripId,
        (to, stop_again): (SidewalkPos, bool),
        now: Tick,
    ) -> LeaveCurb {
        let Some(stop) = self.curb.get(&id).copied() else {
            return LeaveCurb::NoRoute;
        };
        router.sync(net);
        let ends = stop
            .at
            .resolve_on(net, LaneMode::Car)
            .zip(to.resolve_on(net, LaneMode::Car));
        // 停まっている車は、向きを変えずに出る。バスは、道の両側にあるバス停のどちらからも出られる。向きを変えられないと、
        // 折り返すたびに街区を回り、乗る人を遠回りさせる。
        let keeps = stop.user != CurbUser::Bus;
        let router = if keeps { router } else { router.for_buses() };
        let found = ends.and_then(|e| plan(router, net, LaneMode::Car, &[e], keeps).remove(0));
        let Some((route, e, jay)) = found else {
            return LeaveCurb::NoRoute;
        };
        let mut t = make_trip(net, route, e, to, now, jay);
        t.via = Via::Car;
        t.then = match (stop.user, stop_again) {
            (CurbUser::Van, true) => parking::Then::Curb,
            (CurbUser::Van, false) => parking::Then::Base,
            (CurbUser::School, true) => parking::Then::SchoolCurb,
            (CurbUser::School, false) => parking::Then::SchoolHome,
            (CurbUser::Bus, _) => parking::Then::Bus,
        };
        t.take_lane(net);
        // 停まっていた側の路肩から寄せながら描く。
        let parked = ends.map_or(t.link(), |((link, _), _)| link);
        // 一方通行の道路では、停まった位置の `step` が車の向きと違うことがあるので、リンクの向きで求める。
        let step = pos::link_geometry(net, parked).map_or(stop.at.step, |g| g.1);
        let (from, here) = (lane_shift::curb(net, parked, step), t.offset.0);
        if self.is_coarse() {
            // 粗い計算では車線の空きを見ない。
            t.waiting = false;
            self.rows[id.slot()] = Some(t);
            self.schedule(net, id.slot());
            self.curb.remove(&id);
            return LeaveCurb::Left;
        }
        let mut side = car::Curbside::of(&self.rows, net, router.connectors(), [t.link()]);
        let zones = crossing::jay_zones(net, &self.rows);
        self.rows[id.slot()] = Some(t);
        let placed = car::place(
            &mut self.rows,
            net,
            &mut side,
            id.slot(),
            &zones,
            &RailCrossings::default(),
        );
        match self.rows[id.slot()].as_mut() {
            Some(t) if placed && t.offset.0 + LEAVE_BACK_MM >= here => {
                t.blend = Some(lane_shift::Blend {
                    from,
                    start: t.offset.0,
                });
                self.curb.remove(&id);
                LeaveCurb::Left
            }
            _ => {
                self.rows[id.slot()] = None;
                LeaveCurb::Blocked
            }
        }
    }

    /// 路肩の移動 `id` を、行き先に着かずに終わらせる。
    pub fn drop_curb(&mut self, id: TripId) {
        if let Some(s) = self.curb.remove(&id) {
            self.finished.insert(
                id,
                Finished {
                    reached: false,
                    rescued: false,
                    departed: s.since,
                    via: Via::Car,
                },
            );
            self.remove(id);
        }
    }

    /// 停まっている道路がなくなった移動を終わらせ、その ID を返す。
    pub(super) fn drop_curbs_off_road(&mut self, net: &Network) -> Vec<TripId> {
        let gone: Vec<TripId> = self
            .curb
            .iter()
            .filter(|(_, s)| s.at.resolve_on(net, LaneMode::Car).is_none())
            .map(|(id, _)| *id)
            .collect();
        for id in &gone {
            self.drop_curb(*id);
        }
        gone
    }

    /// 路肩に停まっている車を、描く移動体にする。着いてすぐは、車線から路肩へ寄せながら描く。
    pub fn curb_movers(&self, net: &Network, now: Tick) -> Vec<Mover> {
        self.curb
            .iter()
            .filter_map(|(id, s)| {
                let (link, offset) = s.at.resolve_on(net, LaneMode::Car)?;
                let done = now.0.saturating_sub(s.since.0).min(PULL_IN_TICKS);
                let mix = |from: i64, to: i64| {
                    let (d, n) = (done as i64, PULL_IN_TICKS as i64);
                    // 止まる直前ほどゆっくりにする。
                    let left = (n - d) * (n - d);
                    (from * left + to * (n * n - left)) / (n * n)
                };
                let back = u32::try_from(mix(i64::from(s.pulled), 0)).ok()?;
                let along = LaneOffset(offset.0.saturating_sub(back));
                let at = SidewalkPos::on_any_link(net, link, along)?;
                let (_, step, len) = pos::link_geometry(net, link)?;
                let mm = |(x, y): (i64, i64)| (Mm(x), Mm(y));
                // 走ってきた車線は控えていないので、走れるいちばん端の車線とみなす。バス通りの端はバスだけが走る。
                let index = usize::from(net.has_bus_lane(link) && s.user != CurbUser::Bus);
                let lane = lane_shift::target(net, link, step, index);
                let curb = lane_shift::curb(net, link, step);
                Some(Mover {
                    id: *id,
                    pos: at.world(),
                    heading: step,
                    mode: LaneMode::Car,
                    vehicle: match s.user {
                        CurbUser::Van => VehicleKind::Van,
                        CurbUser::School => VehicleKind::Car,
                        CurbUser::Bus => VehicleKind::Bus,
                    },
                    stopped: true,
                    shift: (Mm(mix(lane.0, curb.0)), Mm(mix(lane.1, curb.1))),
                    path: Some(CarPath {
                        link,
                        along: i64::from(along.0),
                        len,
                        prev: None,
                        lane_shift: mm(lane),
                        merge: None,
                        curb: Some(Shoulder {
                            at: offset,
                            shift: mm(curb),
                        }),
                    }),
                })
            })
            .collect()
    }
}

const _: () = assert!(CURB_WALK_MM as i64 == 4 * TILE_MM);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::RoadKind;
    use crate::network::Line;
    use crate::tile::TilePos;

    fn at(x: i64) -> SidewalkPos {
        SidewalkPos {
            tile: TilePos::new(x, 0),
            step: (1, 0),
            along: LaneOffset(4_000),
        }
    }

    fn street() -> (Network, AstarRouter) {
        let mut n = Network::new();
        let line = Line::between(TilePos::new(0, 0), TilePos::new(60, 0)).unwrap();
        n.build_road(&line, RoadKind::Small).unwrap();
        let r = AstarRouter::new(&n);
        (n, r)
    }

    /// x = 30 の路肩に停まった車と、その世界。
    fn stopped() -> (Network, AstarRouter, Trips, TripId, Tick) {
        let (net, mut router) = street();
        let mut trips = Trips::default();
        let id = trips.spawn_vans(&net, &mut router, &[(at(5), at(30))], Tick(0))[0].unwrap();
        let mut now = Tick(0);
        while trips.curb_stops().next().is_none() {
            assert!(now.0 < 200, "着かない");
            assert!(trips.step(&net, &mut router, now).is_empty());
            now = now.next();
        }
        (net, router, trips, id, now)
    }

    #[test]
    fn a_stopped_van_leaves_its_lane_and_keeps_its_id() {
        let (net, mut router, mut trips, id, now) = stopped();
        let (_, s) = trips.curb_stops().next().unwrap();
        assert_eq!((s.at.tile.x - 30).abs(), 1, "{s:?}");
        assert!(trips.get(id).is_none());
        assert!(!trips.is_suspended(id));
        let left = trips.leave_curb(&net, &mut router, id, (at(50), false), now);
        assert_eq!(left, LeaveCurb::Left);
        assert_eq!(trips.curb_stops().count(), 0);
        let t = trips.get(id).unwrap();
        assert_eq!(t.position(), s.at);
        // 描く位置は、路肩から車線へ少しずつ移る。
        let edge = lane_shift::curb(&net, t.link(), (1, 0));
        assert_eq!(t.shift(&net), (Mm(edge.0), Mm(edge.1)));
        let mut ended = Vec::new();
        for k in 0..100 {
            ended.extend(trips.step(&net, &mut router, Tick(now.0 + k)));
        }
        assert_eq!(ended, [id]);
    }

    /// 走っているあいだに描く止まる所と、着いてから止まる所が合う。合わないと、着いたときに車が跳ぶ。
    #[test]
    fn a_van_heads_for_the_place_where_it_stops() {
        let (net, mut router) = street();
        let mut trips = Trips::default();
        let id = trips.spawn_vans(&net, &mut router, &[(at(5), at(30))], Tick(0))[0].unwrap();
        let mut aimed = None;
        for k in 0..200 {
            if let Some(t) = trips.get(id) {
                aimed = t.car_path(&net).unwrap().curb;
            }
            trips.step(&net, &mut router, Tick(k));
        }
        let stopped = trips.curb_movers(&net, Tick(200)).pop().unwrap();
        let path = stopped.path.unwrap();
        let (aimed, curb) = (aimed.unwrap(), path.curb.unwrap());
        // 最後の tick に行き先をわずかに通り越す分だけは、止まる所も先へずれる。
        assert!(curb.at.0.abs_diff(aimed.at.0) < 500, "{aimed:?} {curb:?}");
        assert_eq!(path.along, i64::from(curb.at.0));
        assert_eq!((curb.shift, stopped.shift), (aimed.shift, aimed.shift));
    }

    /// 横が車列で埋まっているあいだは、列の後ろへ回らずに、停まったまま待つ。
    #[test]
    fn a_van_beside_a_queue_waits_at_the_curb() {
        let (net, mut router, mut trips, id, now) = stopped();
        let (_, before) = trips.curb_stops().next().unwrap();
        // 停まっている所を真ん中に、間隔を詰めた車を並べる。
        let queue: Vec<_> = (0..6).map(|_| (at(33), at(55))).collect();
        trips.spawn_drives(&net, &mut router, &queue, now);
        let left = trips.leave_curb(&net, &mut router, id, (at(50), false), now);
        assert_eq!(left, LeaveCurb::Blocked);
        assert_eq!(trips.curb_stops().next().unwrap(), (id, before));
        for k in 0..60 {
            trips.step(&net, &mut router, Tick(now.0 + k));
        }
        let left = trips.leave_curb(&net, &mut router, id, (at(50), false), Tick(now.0 + 60));
        assert_eq!(left, LeaveCurb::Left);
    }

    #[test]
    fn curb_spots_keep_away_from_both_ends_of_a_junction_link() {
        let (mut net, _) = street();
        for x in [20, 26, 40] {
            let line = Line::between(TilePos::new(x, 0), TilePos::new(x, 10)).unwrap();
            net.build_road(&line, RoadKind::Small).unwrap();
        }
        // 6 マスの区間には、どちらの交差点からも離れた所がない。
        assert_eq!(curb_spot(&net, at(23)), None);
        for x in 27..39 {
            if let Some(p) = curb_spot(&net, at(x)) {
                assert!(may_stop(&net, p), "{x}");
                assert!((p.tile.x - x).abs() <= 4, "{x} {p:?}");
            }
        }
        assert_eq!(curb_spot(&net, at(33)), Some(at(33)));
    }
}
