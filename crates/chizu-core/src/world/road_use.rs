//! 道路の区間ひとつの使われ方。時間帯ごとの交通量と、いま通る移動の手段、行き先、道筋を求める。
//!
//! 時間帯ごとの交通量は、移動がいつも数えている直近 24 時間の値（`movement::link_stats`）を読む。手段と行き先は、いま移動している
//! 主体のうち、経路がその区間を通るものから集める。どちらも状態は変えず、状態ハッシュにも入れない。

use std::collections::BTreeMap;

use super::World;
use super::freight::Depot;
use crate::citizens::Activity;
use crate::id::{BuildingId, TripId};
use crate::movement::{RoadHours, Trip, Via};
use crate::network::{LaneMode, SegmentId};
use crate::tile::TilePos;

/// 区間を通る移動の種類。値は [`RoadUse::movers`] の添え字である。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum RoadMover {
    /// 家、職場、店まで歩く人。車を停めてから歩く人も含む。
    Walk = 0,
    /// 駅かバス停まで歩く人と、駅かバス停から歩く人。
    RailWalk = 1,
    Car = 2,
    /// 物流のトラック。
    Truck = 3,
    /// 宅配の車。
    Van = 4,
    /// 路線バス。
    Bus = 5,
}

impl RoadMover {
    pub const COUNT: usize = 6;

    fn of(trip: &Trip) -> RoadMover {
        if trip.is_truck() {
            RoadMover::Truck
        } else if trip.is_van() {
            RoadMover::Van
        } else if trip.is_bus() {
            RoadMover::Bus
        } else if trip.mode() == LaneMode::Car {
            RoadMover::Car
        } else if matches!(trip.via(), Via::Rail | Via::Bus) || trip.ride_plan().is_some() {
            RoadMover::RailWalk
        } else {
            RoadMover::Walk
        }
    }
}

/// 移動の行き先。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RoadEnd {
    Building(BuildingId),
    /// 街の外。値は、街の外へ出る高速道路の、街の側の端のマスである。
    Outside(TilePos),
    /// 宅配の車が次に回る家の前のマス。
    Delivery(TilePos),
    /// 行き先の建物が分からない（通学や、取り壊されたなど）移動の、経路の終わりのマス。
    Roadside(TilePos),
}

/// 道筋に使われている区間と、そこを通る移動の数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoadFlow {
    /// 調べた区間に着くまでに通る移動。
    pub coming: u64,
    /// 調べた区間を抜けてから通る移動。
    pub onward: u64,
}

/// 道路の区間ひとつの使われ方。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadUse {
    pub hours: RoadHours,
    /// いま移動していて、経路がこの区間を通る主体の数。通り過ぎたものも、これから通るものも入る。添え字は [`RoadMover`]。
    pub movers: [u64; RoadMover::COUNT],
    /// その移動の行き先ごとの数。
    pub ends: BTreeMap<RoadEnd, u64>,
    /// その移動の、この区間のほかの道筋。
    pub flows: BTreeMap<SegmentId, RoadFlow>,
}

impl World {
    /// 区間 `id` の、時間帯ごとの交通量。区間がなければ `None`。
    pub fn road_hours(&self, id: SegmentId) -> Option<RoadHours> {
        self.network.segment(id)?;
        Some(self.trips.road_hours(id))
    }

    /// 区間 `id` の使われ方。区間がなければ `None`。
    pub fn road_use(&self, id: SegmentId) -> Option<RoadUse> {
        let hours = self.road_hours(id)?;
        let mut out = RoadUse {
            hours,
            movers: [0; RoadMover::COUNT],
            ends: BTreeMap::new(),
            flows: BTreeMap::new(),
        };
        let mut passing = BTreeMap::new();
        for (trip_id, trip) in self.trips.iter() {
            let links = &trip.route().links;
            let Some(here) = links.iter().position(|l| l.segment == id) else {
                continue;
            };
            out.movers[RoadMover::of(trip) as usize] += 1;
            for l in &links[..here] {
                out.flows.entry(l.segment).or_default().coming += 1;
            }
            for l in links[here + 1..].iter().filter(|l| l.segment != id) {
                out.flows.entry(l.segment).or_default().onward += 1;
            }
            passing.insert(trip_id, trip);
        }
        let named = self.named_ends(&passing);
        for (trip_id, trip) in &passing {
            let end = named
                .get(trip_id)
                .copied()
                .unwrap_or_else(|| self.route_end(trip));
            *out.ends.entry(end).or_default() += 1;
        }
        Some(out)
    }

    /// 移動のうち、行き先の建物が分かるもの。駅まで歩く人の行き先は、駅ではなく、その先の家か職場か用の行き先にする。
    fn named_ends(&self, passing: &BTreeMap<TripId, &Trip>) -> BTreeMap<TripId, RoadEnd> {
        let p = &self.population;
        let mut out_now = BTreeMap::new();
        let mut found = Vec::new();
        for trip in passing.keys() {
            let Some(c) = self.trips.commuter(*trip) else {
                continue;
            };
            let to = match c.to {
                Activity::Home => p.home(c.household).flatten(),
                Activity::Work | Activity::Resume => {
                    p.citizen(c.citizen).and_then(|row| row.workplace)
                }
                Activity::Out => {
                    out_now.insert(c.citizen, *trip);
                    None
                }
            };
            found.extend(to.map(|b| (*trip, b)));
        }
        if !out_now.is_empty() {
            let errands = self.errands();
            found.extend(errands.filter_map(|(c, to)| Some((*out_now.get(&c)?, to.building()?))));
        }
        found.extend(self.truck_trips().filter_map(|(trip, haul)| match haul.to {
            Depot::Building(b) => Some((trip, b)),
            Depot::Outside => None,
        }));
        found.extend(
            self.van_rounds()
                .filter(|(_, r)| r.returning)
                .filter_map(|(trip, r)| match r.base {
                    Depot::Building(b) => Some((trip, b)),
                    Depot::Outside => None,
                }),
        );
        found.extend(self.school_cars_going_home());
        found
            .into_iter()
            .filter(|(trip, b)| passing.contains_key(trip) && self.buildings.get(*b).is_some())
            .map(|(trip, b)| (trip, RoadEnd::Building(b)))
            .collect()
    }

    /// 経路の終わりから決めた行き先。
    fn route_end(&self, trip: &Trip) -> RoadEnd {
        let gate = trip.route().links.last().and_then(|l| {
            let s = self.network.segment(l.segment)?;
            let (a, b) = (self.network.node(s.a)?, self.network.node(s.b)?);
            match (a.outside, b.outside) {
                (true, _) => Some(b.tile()),
                (_, true) => Some(a.tile()),
                _ => None,
            }
        });
        let at = trip.destination().tile;
        match gate {
            Some(gate) => RoadEnd::Outside(gate),
            None if trip.is_van() => RoadEnd::Delivery(at),
            None => RoadEnd::Roadside(at),
        }
    }
}

/// 交通量のいちばん多い時間帯の番号と、その 1 時間の台数。1 台も通らない道路では `None`。
pub fn peak_hour(hours: &RoadHours) -> Option<(usize, u64)> {
    let cars = hours.cars.iter().copied().enumerate();
    cars.filter(|(_, n)| *n > 0)
        .max_by_key(|(h, n)| (*n, std::cmp::Reverse(*h)))
}
