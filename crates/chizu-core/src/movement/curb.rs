//! 路肩の短い停車。
//!
//! 路肩に停まる車は、着いた所で車線を外れる。停まっているあいだは車線の上にいなく、後ろの車を止めない。出るときは、
//! 駐車場から出る車と同じ決まり（`car::place`）で車線の空きに入り、空きがなければ停まったまま待つ。
//! 停まれるのは、交差点の停止線と、交差点を抜けた直後の合流から離れた所だけである（[`curb_spot`]）。
//!
//! 停まっている移動は、行を休ませて [`CurbStop`] に置く。ID はそのまま持ち続ける。

use super::pos::{self, SidewalkPos};
use super::{
    Finished, LaneMode, Mover, RailCrossings, TripId, Trips, VehicleKind, Via, car, crossing, flip,
    lane_shift, make_trip, parking, plan, stop_line,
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

/// 路肩に寄せ終わるまでの時間（tick）。
const PULL_IN_TICKS: u64 = 3;

/// 路肩に停まっている移動。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurbStop {
    /// 停まっている位置。向きは車の進む向きである。
    pub at: SidewalkPos,
    /// 着いた tick。
    pub since: Tick,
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
    let (back, _) = flip(net, (link, offset))?;
    let (from, to) = curb_range(net, link)?;
    let (b_from, b_to) = curb_range(net, back)?;
    let from = from.max(len.checked_sub(b_to)?);
    let to = to.min(len.checked_sub(b_from)?);
    // 路肩に寄せるあいだに進む分も空ける。
    let (from, to) = (from + PULL_IN_MM, to.checked_sub(PULL_IN_MM)?);
    let at = (from <= to).then(|| offset.0.clamp(from, to))?;
    (at.abs_diff(offset.0) <= CURB_WALK_MM)
        .then(|| SidewalkPos::on_any_link(net, link, LaneOffset(at)))
        .flatten()
}

impl Trips {
    /// 路肩に停まっている移動。ID の順に並ぶ。
    pub fn curb_stops(&self) -> impl Iterator<Item = (TripId, CurbStop)> + '_ {
        self.curb.iter().map(|(id, s)| (*id, *s))
    }

    /// 路肩に着いた行 `i` を休ませて、停車に移す。
    pub(super) fn stop_at_curb(&mut self, net: &Network, i: usize, now: Tick) {
        let (index, generation) = self.slots.current(i).expect("着いた主体がない");
        let t = self.rows[i].take().expect("着いた主体がない");
        // 着いた位置から少し先まで寄せる。1 tick で行き先を通り越した車も、停まれる範囲に収める。
        let limit = curb_range(net, t.link()).map_or(t.offset.0, |(_, to)| to);
        let at = (t.offset.0 + PULL_IN_MM).min(limit);
        let stop = CurbStop {
            at: SidewalkPos::along(t.start, t.step, LaneOffset(at)),
            since: now,
            pulled: at.saturating_sub(t.offset.0),
        };
        self.curb.insert(TripId { index, generation }, stop);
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
        // 停まっている車は、向きを変えずに出る。
        let found = ends.and_then(|e| plan(router, net, LaneMode::Car, &[e], true).remove(0));
        let Some((route, e, jay)) = found else {
            return LeaveCurb::NoRoute;
        };
        let mut t = make_trip(net, route, e, to, now, jay);
        t.via = Via::Car;
        t.then = if stop_again {
            parking::Then::Curb
        } else {
            parking::Then::Base
        };
        t.blend = Some(lane_shift::Blend {
            from: lane_shift::curb(net, t.link(), t.step),
            start: t.offset.0,
        });
        let mut ix = car::LaneIndex::of(&self.rows, net);
        let zones = crossing::jay_zones(net, &self.rows);
        let entering = car::Entering::of(&self.rows, net, router.connectors());
        self.rows[id.slot()] = Some(t);
        if car::place(
            &mut self.rows,
            net,
            &mut ix,
            id.slot(),
            &zones,
            &RailCrossings::default(),
            &entering,
        ) {
            self.curb.remove(&id);
            LeaveCurb::Left
        } else {
            self.rows[id.slot()] = None;
            LeaveCurb::Blocked
        }
    }

    /// 路肩の移動 `id` を、行き先に着かずに終わらせる。
    pub fn drop_curb(&mut self, id: TripId) {
        if let Some(s) = self.curb.remove(&id) {
            self.finished.insert(
                id,
                Finished {
                    reached: false,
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
                let at =
                    SidewalkPos::on_any_link(net, link, LaneOffset(offset.0.saturating_sub(back)))?;
                let lane = lane_shift::target(net, link, s.at.step, 0);
                let curb = lane_shift::curb(net, link, s.at.step);
                Some(Mover {
                    id: *id,
                    pos: at.world(),
                    heading: s.at.step,
                    mode: LaneMode::Car,
                    vehicle: VehicleKind::Van,
                    stopped: true,
                    shift: (Mm(mix(lane.0, curb.0)), Mm(mix(lane.1, curb.1))),
                    path: None,
                })
            })
            .collect()
    }
}

const _: () = assert!(CURB_WALK_MM as i64 == 4 * TILE_MM);
