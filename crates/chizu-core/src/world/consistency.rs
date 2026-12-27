//! 読み戻した街の表のあいだの参照が食い違っていないかの確かめ。
//!
//! 書き出しは検査の値と形だけでは守りきれず、参照が食い違ったまま読めると、開いたあとの `step` で止まる。
//! ここで断れば、呼び出し側は操作の記録から街を作り直せる。
//! 見るのは表のあいだの参照だけで、所持金や時刻のような数の大きさまでは見ない。

use super::World;
use crate::chunk::Layer;
use crate::command::ZoneKind;
use crate::id::TripId;
use crate::movement::curb::CurbUser;
use crate::movement::{Place, Trip, park_facility};
use crate::rail::BusState;
use crate::routing;
use crate::snapshot::SnapshotError;
use crate::tile::{TilePos, TileRect};
use std::collections::BTreeSet;

fn rect_contains(r: TileRect, t: TilePos) -> bool {
    (r.min.x..=r.max.x).contains(&t.x) && (r.min.y..=r.max.y).contains(&t.y)
}

impl World {
    pub(crate) fn check_refs(&self) -> Result<(), SnapshotError> {
        // 道路網の線は、端のノードがあることを前提に求めるので、先に確かめる。
        routing::check(&self.network).map_err(SnapshotError::Network)?;
        let synced = self.router.router.version() == self.network.version();
        // 後の確かめは前の確かめを前提にするので、順に見て、最初に食い違ったところで止める。
        let checks: [(&'static str, &dyn Fn() -> bool); 16] = [
            ("道路網", &|| self.network.is_consistent()),
            ("鉄道", &|| self.rail.is_consistent()),
            ("土地", &|| self.land_is_consistent()),
            ("建物と施設", &|| self.buildings_are_consistent()),
            ("火事", &|| self.fires_are_consistent()),
            ("公共サービス", &|| self.public_is_consistent()),
            ("街の目標", &|| self.goals.is_consistent()),
            ("住民", &|| self.population.is_consistent()),
            ("車の枠", &|| {
                self.car_places
                    .is_consistent(self.population.household_slots())
            }),
            ("移動", &|| {
                self.trips.is_consistent(&self.network, synced)
            }),
            ("住民の行き先と移動", &|| {
                self.citizens_are_consistent()
            }),
            ("物流のトラック", &|| self.trucks_are_consistent()),
            ("宅配の車", &|| self.vans_are_consistent()),
            ("送り迎えの車", &|| self.school_cars_are_consistent()),
            ("バス", &|| self.bus_trips_are_consistent()),
            ("鉄道に乗る人の移動", &|| {
                // 駅を離れた人は同じ tick のうちに歩く移動へ戻すので、休ませた移動には必ず乗る人がいる。
                self.trips.suspended_count() == self.rail.rider_count()
                    && self
                        .rail
                        .riders()
                        .all(|(_, r)| self.trips.is_suspended(r.trip))
            }),
        ];
        checks
            .iter()
            .find(|(_, ok)| !ok())
            .map_or(Ok(()), |(what, _)| Err(SnapshotError::Inconsistent(what)))
    }

    fn on_land(&self, t: TilePos) -> bool {
        t.chunk().is_some_and(|c| self.chunks.contains_key(&c))
    }

    fn land_is_consistent(&self) -> bool {
        self.chunks
            .iter()
            .all(|(c, chunk)| chunk.coord() == *c && chunk.layer(Layer::Ground).is_some())
            && self.lots.is_consistent(|t| self.on_land(t))
    }

    fn buildings_are_consistent(&self) -> bool {
        // 敷地の辺は短いので、四隅が土地の上にあれば、途中のチャンクも土地の上にある。
        let on_land = |a: TileRect| {
            a.min.x <= a.max.x
                && a.min.y <= a.max.y
                && [
                    a.min,
                    a.max,
                    TilePos::new(a.min.x, a.max.y),
                    TilePos::new(a.max.x, a.min.y),
                ]
                .into_iter()
                .all(|t| self.on_land(t))
        };
        self.buildings.is_consistent()
            && self
                .buildings
                .iter()
                .all(|(_, b)| rect_contains(b.area, b.front) && on_land(b.area))
            // 表にない段の施設は、供給量も維持費も引けない。
            && self
                .facilities
                .iter()
                .all(|f| on_land(f.area) && f.kind.level(f.level).is_some())
            // 料金は、ある共同の駐車場にだけ付く。
            && self.lot_fees.overrides().keys().all(|c| {
                self.facilities
                    .iter()
                    .any(|f| f.kind.is_parking() && f.area.min == *c)
            })
    }

    /// 走っているトラックの移動は、便と 1 つずつ組になる。便の行き先の建物は、消えていてよい。
    fn trucks_are_consistent(&self) -> bool {
        let is_truck = |id| self.trips.get(id).is_some_and(Trip::is_truck);
        self.truck_trips().all(|(id, _)| is_truck(id))
            && self.truck_trips().count() == self.trips.iter().filter(|(_, t)| t.is_truck()).count()
            && self.haul_times_are_consistent()
    }

    /// 荷の時間は、工場と店だけが持つ。消えた建物の分は、次に便を決めるまで残っていてよい。
    fn haul_times_are_consistent(&self) -> bool {
        self.freight.timed().all(|id| {
            let zone = self.buildings.get(id).map(|b| b.zone.kind());
            !matches!(zone, Some(ZoneKind::Residential | ZoneKind::Office))
        })
    }

    /// 宅配の車の移動は、走っているものも路肩に停まっているものも、回る予定と 1 つずつ組になる。
    fn vans_are_consistent(&self) -> bool {
        let stopped: BTreeSet<TripId> = self.stopped_cars(CurbUser::Van);
        let driving = self.trips.iter().filter(|(_, t)| t.is_van()).count();
        self.van_rounds()
            .all(|(id, _)| stopped.contains(&id) || self.trips.get(id).is_some_and(Trip::is_van))
            && self.van_rounds().count() == driving + stopped.len()
    }

    fn stopped_cars(&self, user: CurbUser) -> BTreeSet<TripId> {
        let stops = self.trips.curb_stops();
        stops
            .filter(|(_, s)| s.user == user)
            .map(|(id, _)| id)
            .collect()
    }

    /// バスの移動も、宅配の車と同じく、バスと 1 つずつ組になる。停まっているバスは路肩に、走っているバスは道路にいる。
    fn bus_trips_are_consistent(&self) -> bool {
        let stopped = self.stopped_cars(CurbUser::Bus);
        let driving = self.trips.iter().filter(|(_, t)| t.is_bus()).count();
        self.rail.buses().all(|(_, b)| match b.state {
            BusState::Stopped { .. } => stopped.contains(&b.trip),
            BusState::Driving => self.trips.get(b.trip).is_some_and(Trip::is_bus),
        }) && self.rail.buses().count() == driving + stopped.len()
    }

    /// 送り迎えの車も、宅配の車と同じく、覚えている車と 1 つずつ組になる。
    fn school_cars_are_consistent(&self) -> bool {
        let stopped = self.stopped_cars(CurbUser::School);
        let driving = self.trips.iter().filter(|(_, t)| t.is_school_car()).count();
        self.school_car_trips()
            .all(|id| stopped.contains(&id) || self.trips.get(id).is_some_and(Trip::is_school_car))
            && self.school_car_trips().count() == driving + stopped.len()
    }

    fn citizens_are_consistent(&self) -> bool {
        let p = &self.population;
        let exists = |b| self.buildings.get(b).is_some();
        let park = |at: &TilePos| park_facility(&self.facilities, *at).is_some();
        let mut moving = 0;
        let citizens = p.citizen_ids().all(|id| {
            p.citizen(id).is_some_and(|row| {
                moving += usize::from(row.trip.is_some());
                row.workplace.is_none_or(exists)
                    && row.trip.is_none_or(|t| {
                        self.trips
                            .commuter(t)
                            .is_some_and(|c| c.citizen == id && c.household == row.household)
                    })
            })
        });
        citizens
            && moving == self.trips.commuter_count()
            && p.household_ids()
                .all(|h| p.home(h).flatten().is_none_or(exists))
            // いなくなった住民の用は、次に掃除するまで残ることがある。
            && self
                .errands()
                .all(|(id, to)| {
                    p.citizen(id).is_none()
                        || match to {
                            Place::Building(b) => exists(b),
                            Place::Park(c) => park(&c),
                        }
                })
            && self.park_visitors().keys().all(park)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rail::rider_tests::busy_rail_town;
    use crate::units::{Mm, WorldPos};

    /// 断る表の名前と、食い違いを作る書き換え。
    type Case<'a> = (&'static str, &'a dyn Fn(&mut World));

    /// 表の片方だけを変えた街は、検査の値を通っても、開く前に断る。
    #[test]
    fn a_state_with_broken_references_is_refused() {
        let w = busy_rail_town();
        assert!(World::from_snapshot(&w.to_snapshot()).unwrap() == w);
        let p = &w.population;
        let home = p.home(p.household_ids().next().unwrap()).flatten().unwrap();
        let mover = p
            .citizen_ids()
            .find(|id| p.citizen(*id).unwrap().trip.is_some())
            .unwrap();
        let walker = p.citizen(mover).unwrap().trip.unwrap();
        let rider = w.rail.riders().next().unwrap().1.trip;
        let truck = w.truck_trips().next().expect("トラックが走っていない").0;
        let segment = w.network.segments().next().unwrap().0;
        let cases: [Case; 12] = [
            ("土地", &|w| {
                drop(
                    w.chunks
                        .pop_first()
                        .map(|(_, c)| w.chunks.insert(crate::tile::ChunkCoord::new(99, 99), c)),
                )
            }),
            ("道路網", &|w| w.network.forget_lanes(segment)),
            ("道路網", &|w| {
                // 向きは変えずに、端を遠くへ動かす。
                let s = w.network.segment(segment).unwrap();
                let (a, step) = (s.a, w.network.segment_line(segment).unwrap().step);
                let far = 1_000_000_000_000_000 * crate::network::TILE_MM;
                let at = w.network.node(a).unwrap().pos;
                w.network.node_mut(a).unwrap().pos =
                    WorldPos::new(Mm(at.x.0 - step.0 * far), Mm(at.y.0 - step.1 * far));
            }),
            ("建物と施設", &|w| {
                let area = &mut w.facilities[0].area;
                (area.min.x, area.max.x) = (1 << 20, (1 << 20) + 1);
            }),
            ("建物と施設", &|w| w.facilities[0].level = 9),
            ("車の枠", &|w| {
                let index = w.population.household_slots() as u32;
                let gone = crate::id::HouseholdId {
                    index,
                    generation: 0,
                };
                w.car_places.rent(gone, TilePos::new(0, 0));
            }),
            ("住民の行き先と移動", &|w| {
                _ = w.buildings.remove(home)
            }),
            ("住民の行き先と移動", &|w| {
                w.population.set_trip(mover, None)
            }),
            ("物流のトラック", &|w| {
                _ = w.freight.forget_driving(truck)
            }),
            ("物流のトラック", &|w| {
                let haul = w.freight.forget_driving(truck).unwrap();
                w.freight.set_driving(walker, haul);
            }),
            ("物流のトラック", &|w| w.freight.record_time(home, 1)),
            ("鉄道に乗る人の移動", &|w| w.rail.drop_rider(rider)),
        ];
        for (what, edit) in cases {
            let mut broken = w.clone();
            edit(&mut broken);
            assert_eq!(
                World::from_snapshot(&broken.to_snapshot()),
                Err(SnapshotError::Inconsistent(what))
            );
        }
    }
}
