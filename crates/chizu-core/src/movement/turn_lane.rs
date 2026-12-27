//! 右折レーン。
//!
//! 交差点の停止線の手前 [`TURN_LANE_MM`] にだけある、右へ曲がる車だけの車線である。対向の直進を待つ右折の車が
//! ここで待つので、後ろの直進と左折の車はふさがれない。
//!
//! 右折の車は、リンクに入るときは中央寄りの車線に入り、右折レーンの始まりを過ぎた所で右折レーンへ移る。
//! 右折レーンが埋まっていれば、その最後尾の車の後ろに、元の車線の上で並ぶ。そのあいだは後ろの車をふさぐので、
//! 右折の車が多すぎる腕では、右折レーンを足しても列があふれる。
//! 路線バスは、バスだけの車線からは移らない。

use std::collections::BTreeMap;

use super::car::SPACING;
use super::stop_line::{clear_line, stop_line};
use super::{LaneMode, Trip, Trips, car, junction, lane_shift};
use crate::network::{LaneId, LinkId, Network, TURN_LANE_MM};
use crate::units::LaneOffset;

/// リンク `link` の終わりの交差点で、右折レーンが占める所の始まりと終わり。短いリンクでは、始まりの側の
/// 右折レーンと重ならないよう、リンクの半分までにする。
pub fn turn_zone(net: &Network, link: LinkId) -> (LaneOffset, LaneOffset) {
    let len = super::pos::link_geometry(net, link).map_or(0, |g| g.2.0);
    let end = stop_line(net, link);
    let start = end
        .0
        .saturating_sub(TURN_LANE_MM)
        .max(len / 2)
        .max(clear_line(net, link).0);
    (LaneOffset(start.min(end.0)), end)
}

/// リンク `from` から `to` へ、対向の車線をまたいで曲がるか。
pub(crate) fn is_right(net: &Network, from: LinkId, to: LinkId) -> bool {
    matches!(junction::Move::new(net, from, to).bend(), 5..=7)
}

/// 主体 `t` がいる車線の、リンクの中の番号。右折レーンの車は、移る前にいた中央寄りの車線にいるとみなす。
pub(super) fn index_of(net: &Network, t: &Trip) -> Option<usize> {
    let mut lanes = net.link_lanes(t.link());
    if t.mode == LaneMode::Car && net.turn_lane(t.link()) == Some(t.lane) {
        return lanes.count().checked_sub(1);
    }
    lanes.position(|l| l == t.lane)
}

/// 車 `t` が、いまのリンクの右折レーンへ移ろうとしているなら、その車線。
pub(super) fn wanted(net: &Network, t: &Trip) -> Option<LaneId> {
    if t.mode != LaneMode::Car || t.bound.is_some() {
        return None;
    }
    let lane = net.turn_lane(t.link()).filter(|l| *l != t.lane)?;
    let own = t.is_bus() && net.has_bus_lane(t.link());
    (!own && is_right(net, t.link(), t.next_link()?)).then_some(lane)
}

/// 右折レーンの始まりを過ぎた右折の車を、前後の車と車間を空けて入れるなら右折レーンへ移す。
pub(super) fn shift(rows: &mut [Option<Trip>], net: &Network) {
    let mut movers: Vec<(LaneId, core::cmp::Reverse<LaneOffset>, usize)> = Vec::new();
    for (i, t) in rows.iter().enumerate() {
        let Some(t) = t.as_ref().filter(|t| car::on_road(t)) else {
            continue;
        };
        if let Some(lane) = wanted(net, t)
            && t.offset >= turn_zone(net, t.link()).0
        {
            movers.push((lane, core::cmp::Reverse(t.offset), i));
        }
    }
    if movers.is_empty() {
        return;
    }
    movers.sort_unstable();
    let mut on: BTreeMap<LaneId, Vec<(LaneOffset, i64)>> =
        movers.iter().map(|m| (m.0, Vec::new())).collect();
    for t in rows.iter().flatten().filter(|t| car::on_road(t)) {
        if let Some(l) = on.get_mut(&t.lane) {
            l.push((t.offset, i64::from(t.speed.0)));
        }
    }
    for (lane, at, i) in movers {
        let at = at.0;
        let cars = on.get_mut(&lane).expect("右折レーンを集めていない");
        // 後ろから来る車が、減速の上限の内で止まれるだけの間も空ける。
        let blocks = |&(c, v): &(LaneOffset, i64)| {
            let behind = if c < at {
                u32::try_from(car::braking_distance(v)).expect("止まる距離が u32 に収まらない")
            } else {
                0
            };
            c.0.abs_diff(at.0) < SPACING + behind
        };
        if cars.iter().any(blocks) {
            continue;
        }
        let t = rows[i].as_mut().expect("車の主体がない");
        cars.push((at, i64::from(t.speed.0)));
        let from = t.shift_at(net, at);
        t.lane = lane;
        t.blend = Some(lane_shift::Blend { from, start: at.0 });
    }
}

impl Trips {
    /// 網の右折レーンがなくなりうる変更のあとに呼ぶ。そこにいた車を、中央寄りの車線へ戻す。
    pub(crate) fn leave_turn_lanes(&mut self, net: &Network) {
        let left: Vec<usize> = (0..self.rows.len())
            .filter(|i| {
                self.rows[*i].as_ref().is_some_and(|t| {
                    t.mode == LaneMode::Car
                        && net.lane(t.lane).is_none()
                        && net.segment(t.link().segment).is_some()
                })
            })
            .collect();
        if left.is_empty() {
            return;
        }
        let mut ix = (!self.is_coarse()).then(|| car::LaneIndex::of(&self.rows, net));
        for i in left {
            let t = self.rows[i].as_mut().expect("車の主体がない");
            let Some(ix) = ix.as_mut().filter(|_| !t.waiting) else {
                t.take_lane(net);
                continue;
            };
            let from = t.shift_on_leg(net, t.leg as usize);
            t.blend = Some(lane_shift::Blend {
                from,
                start: t.offset.0,
            });
            car::keep_lane(&mut self.rows, net, ix, i, usize::MAX);
            ix.add(net, self.rows[i].as_ref().expect("置いた車がない"));
        }
    }
}
