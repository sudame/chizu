//! 住民の予定と、通勤とほかの用の移動のつなぎ。
//!
//! 出発の時刻が来た住民は、居場所をすぐには切り替えず、家と職場のあいだの移動を始める。
//! 移動が終わったら居場所を切り替え、次の出発を積む。移動を作れなかった住民は、その場で着いたものとする。
//! 網が変わって行けなくなり、移動が途中で消えた住民も、行き先に着いたものとする。
//! 移動のあいだに職場や家が変わって予定が立て直されていたら、着いても予定は変えない。
//! 家から職場に着いた移動は、かかった時間を住民の通勤の時間に入れ、幸福度の通勤の点に使う。

use super::World;
use super::{ApplyOutcome, DenyReason};
use crate::car_place::{CarPlace, CarPlaces, SHARED_LOT_RADIUS, fee_cap, owns_car};
use crate::citizens::Activity;
use crate::id::{CitizenId, HouseholdId, TripId};
use crate::movement::{CommuteRequest, Commuter, LotId, Place};
use crate::network::TILE_MM;
use crate::rail::choice::walk_seconds;
use crate::rail::money_seconds;
use crate::tile::TilePos;
use crate::units::{Money, Tick};

/// 最高速で、これからの移動の経路を先にまとめて探す間隔（tick）。
const LOOK_AHEAD: u64 = 20;

impl World {
    /// 最高速で、次の [`LOOK_AHEAD`] tick のあいだに始まる移動と区切りの経路を、まとめて探して覚えておく。
    /// 1 tick に始まる移動は数件なので、その場で探すとスレッドに分けられない。覚えるだけなので、見込みが外れても
    /// 結果は変わらない。
    pub(super) fn look_ahead(&mut self) {
        if !self.tick.0.is_multiple_of(LOOK_AHEAD) {
            return;
        }
        let until = Tick(self.tick.0.saturating_add(LOOK_AHEAD));
        let requests: Vec<CommuteRequest> = self
            .population
            .departures()
            .before(until)
            .filter_map(|id| self.commute_request(id))
            .collect();
        let trucks = self.hauls_before(until);
        let buses = self.bus_legs_before(until);
        let sites = (&self.buildings, self.facilities.as_slice());
        self.trips.look_ahead(
            &self.network,
            &mut self.router.router,
            sites,
            &requests,
            [&trucks, &buses],
            until,
        );
    }

    /// 住民 `id` の、予定にある次の移動の依頼。行き先がなければ `None`。
    fn commute_request(&self, id: CitizenId) -> Option<CommuteRequest> {
        let row = self.population.citizen(id)?;
        let home = self.population.home(row.household).flatten();
        let here = self.errands.here(id);
        let at_home = home.map(Place::Building);
        let work = row.workplace.map(Place::Building);
        let (from, to) = match row.schedule.next {
            Activity::Work => at_home.zip(work),
            Activity::Home => here.or(work).zip(at_home),
            Activity::Resume => here.zip(work),
            Activity::Out => {
                let base = if self.errands.leaves_home(id) {
                    at_home
                } else {
                    work.or(at_home)
                };
                here.or(base).zip(self.errands.next(id))
            }
        }?;
        let place = self.car_places.get(row.household);
        Some(CommuteRequest {
            who: Commuter {
                citizen: id,
                household: row.household,
                to: row.schedule.next,
            },
            from,
            to,
            home,
            place,
            owns_car: self.owns_car(row.household),
            leaves_errand: here.is_some(),
            savings: self
                .population
                .household_money(row.household)
                .unwrap_or(Money::ZERO),
            parking_fee: match place {
                Some(CarPlace::Shared(c)) => self.lot_fees.of(c),
                _ => 0,
            },
        })
    }

    /// 住民 `due` の移動を始める。移動を作れなかった住民を ID の順に返す。
    pub(super) fn start_commutes(&mut self, due: Vec<CitizenId>) -> Vec<CitizenId> {
        let mut stuck = Vec::new();
        let mut stranded = Vec::new();
        let mut requests = Vec::new();
        for id in due {
            let Some(row) = self.population.citizen(id) else {
                continue;
            };
            if let Some(old) = row.trip {
                self.cancel_trip(old);
                self.population.set_trip(id, None);
            }
            if row.schedule.next == Activity::Work {
                self.errands.forget(id);
            }
            match self.commute_request(id) {
                Some(r) => requests.push(r),
                None => stuck.push(id),
            }
        }
        let trips = self.with_rides(|w, rides| {
            let (net, router) = (&w.network, &mut w.router.router);
            let sites = (&w.buildings, w.facilities.as_slice());
            w.trips
                .start_commutes_with_rides(net, router, sites, &requests, w.tick, rides)
        });
        let mut no_route = 0;
        for (r, trip) in requests.iter().zip(trips) {
            match trip {
                Some(t) => self.population.set_trip(r.who.citizen, Some(t)),
                None => {
                    no_route += 1;
                    stuck.push(r.who.citizen);
                    if matches!(r.who.to, Activity::Home | Activity::Resume) {
                        stranded.push(r.who.citizen);
                    }
                }
            }
        }
        self.tally_no_route(no_route);
        for id in stranded {
            self.return_stranded_car(id);
        }
        stuck.sort_unstable();
        stuck
    }

    /// 世帯 `h` が車を持つか（[`owns_car`]）。
    pub fn owns_car(&self, h: HouseholdId) -> bool {
        owns_car(self.seed, h)
    }

    /// 世帯を街から出す。移動している住民の移動をやめさせ、停めてある車も駐車場から外す。
    pub(super) fn remove_household(&mut self, h: HouseholdId) {
        let members = self.population.members(h).unwrap_or_default().to_vec();
        for id in members {
            self.errands.forget(id);
            if let Some(t) = self.population.citizen(id).and_then(|r| r.trip) {
                self.cancel_trip(t);
            }
        }
        self.trips.forget_car(h);
        if let Some(CarPlace::Shared(_)) = self.car_places.remove(h) {
            self.sync_rented();
        }
        self.population.remove_household(h);
    }

    /// 世帯 `h` の枠のある駐車場。
    pub(super) fn own_lot(&self, h: HouseholdId) -> Option<LotId> {
        CarPlace::lot(self.car_places.get(h), self.population.home(h).flatten())
    }

    /// 共同の駐車場ごとの貸した枠の数を、世帯の枠に合わせる。世帯の枠を変えたあとに呼ぶ。
    pub(super) fn sync_rented(&mut self) {
        self.trips.set_rented(&self.car_places.rented_counts());
    }

    /// 世帯ごとの、車を置く枠。
    pub fn car_places(&self) -> &CarPlaces {
        &self.car_places
    }

    /// 自宅の枠を、いまの家と建物の台数に合わせて配り直し（[`CarPlaces::assign_homes`]）、
    /// 自宅の枠のない世帯に共同の駐車場の枠を貸す（[`World::rent_shared_lots`]）。
    /// 世帯が越してきたり、家をなくしたり、住宅の段階が上がったりしたあとに呼ぶ。
    /// 枠をなくした世帯と、借りた枠から自宅の枠に移った世帯の停めてある車は、駐車場から外す。
    pub(super) fn assign_car_places(&mut self) {
        let p = &self.population;
        let homes: Vec<_> = p
            .household_ids()
            .map(|h| (h, p.home(h).flatten()))
            .collect();
        let buildings = &self.buildings;
        let moved = self.car_places.assign_homes(homes, |b| {
            let spaces = buildings.parking_spaces(b);
            home_spaces_limit().map_or(spaces, |limit| spaces.min(limit))
        });
        for h in moved.lost {
            self.trips.forget_car(h);
        }
        let mut gained = moved.gained;
        gained.extend(self.rent_shared_lots());
        gained.sort_unstable();
        self.sync_rented();
        self.place_new_cars(&gained);
    }

    /// 住民 `citizen` が、車に乗らずに家か職場に着くとき、自分が停めた車が置き去りになるなら、
    /// 車を外して世帯の枠に戻す（[`Self::place_new_cars`] と同じ形）。置き去りとは、家でも職場でもない所に
    /// 停めてあり、どちらからも歩いて取りに行けない遠さにあることである（[`crate::movement::Trips::return_stranded_car`]）。
    /// 用から家か職場に戻ったときと、家や職場へ向かう経路を作れなかったときに呼ぶ。用の行き先を続けて回るときに、
    /// 次の行き先のまわりに停める所がなければ、車を前の行き先に残して歩くので、歩いて戻った住民の車が残りうる。
    pub(super) fn return_stranded_car(&mut self, citizen: CitizenId) {
        let Some(row) = self.population.citizen(citizen) else {
            return;
        };
        let h = row.household;
        let home = self.population.home(h).flatten();
        let own = self.own_lot(h);
        let sites = (&self.buildings, self.facilities.as_slice());
        if !self
            .trips
            .return_stranded_car(h, citizen, own, sites, [home, row.workplace])
        {
            return;
        }
        if let Some(lot) = own
            && self.owns_car(h)
            && self.trips.with_dropped_drive(&[h]).is_empty()
        {
            self.trips.place_car(h, citizen, lot);
        }
    }

    /// 枠の変わった世帯 `gained`（枠を得たか、借りた枠から自宅の枠に移った世帯）のうち、車を持つ世帯
    /// （[`owns_car`]）の車を、その枠に停めた状態にする。車がもうどこかにある世帯はそのままにする。
    /// 停めた住民は、世帯の住民で ID のいちばん小さい人とする。車をなくしたまま走っている世帯には置かない。車を持たない世帯は、今までどおり車で出るときに
    /// 出発の建物から車が現れる。世帯の枠を変えて [`Self::sync_rented`] を呼んだあとに呼ぶ。
    pub(super) fn place_new_cars(&mut self, gained: &[HouseholdId]) {
        if gained.is_empty() {
            return;
        }
        // 車をなくしたまま走っている世帯には置かない。走っている車は着いたら消えるので、いま置くと 2 台になる。
        // この世帯の車は、次に車で出るときに出発の建物から現れる。
        let absent: Vec<HouseholdId> = gained
            .iter()
            .copied()
            .filter(|h| self.owns_car(*h) && self.trips.household_car(*h).is_none())
            .collect();
        let driving = self.trips.with_dropped_drive(&absent);
        let p = &self.population;
        let placing: Vec<(HouseholdId, CitizenId, LotId)> = absent
            .into_iter()
            .filter(|h| !driving.contains(h))
            .filter_map(|h| {
                let by = p.members(h)?.iter().min().copied()?;
                Some((h, by, self.own_lot(h)?))
            })
            .collect();
        for (h, by, lot) in placing {
            self.trips.place_car(h, by, lot);
        }
    }

    /// 車を持つ世帯のうち、自宅の枠のない、家のある世帯に、共同の駐車場の枠を世帯の ID の順に貸す。家の出入口のマスから
    /// [`SHARED_LOT_RADIUS`] マスの中の、空きがあって料金が払える上限（[`fee_cap`]）以下の駐車場のうち、
    /// 費用（[`lot_cost`]）の小さいもの（同じなら直線の距離の近いもの、角のマスの順）を借りる。どこも借りられなければ枠を持たない。
    /// 面した道路のない駐車場は貸さない。車を持たない世帯には、使う場面がほとんどないので貸さない。
    fn rent_shared_lots(&mut self) -> Vec<HouseholdId> {
        let lots = self.shared_lot_sites();
        if lots.is_empty() {
            return Vec::new();
        }
        let mut rented = self.car_places.rented_counts();
        let p = &self.population;
        let mut renting = Vec::new();
        for h in p.household_ids() {
            if self.car_places.get(h).is_some() || !self.owns_car(h) {
                continue;
            }
            let Some(home) = p.home(h).flatten().and_then(|b| self.buildings.get(b)) else {
                continue;
            };
            let savings = p.household_money(h).unwrap_or(Money::ZERO);
            let found = lots_in_range(&lots, home.front)
                .into_iter()
                .filter(|(_, c, spaces)| {
                    let mut lot = self.trips.shared_lot(*c);
                    lot.rented = rented.get(c).copied().unwrap_or(0);
                    self.affords_lot(*c, savings) && lot.has_room(*spaces)
                })
                .min_by_key(|(d, c, _)| (lot_cost(*d, self.lot_fees.of(*c), savings), *d, *c));
            if let Some((_, c, _)) = found {
                let n = rented.entry(c).or_insert(0);
                *n = n.checked_add(1).expect("貸した枠の数があふれた");
                renting.push((h, c));
            }
        }
        for (h, c) in &renting {
            self.car_places.rent(*h, *c);
        }
        renting.into_iter().map(|(h, _)| h).collect()
    }

    /// 貸せる共同の駐車場。駐車場ごとに、角のマス、正面のマス、台数を施設を置いた順に並べる。
    /// 面した道路のない駐車場は貸さない。
    pub(super) fn shared_lot_sites(&self) -> Vec<SharedLotSite> {
        self.facilities
            .iter()
            .filter(|f| f.kind.is_parking() && f.entrance.is_some())
            .map(|f| (f.area.min, f.front, f.kind.parking_spaces()))
            .collect()
    }

    /// 道路に面していない共同の駐車場。貸せないが、範囲の中にあるかを理由の判定に使う。並びは [`Self::shared_lot_sites`] と同じ。
    pub(super) fn unconnected_lot_sites(&self) -> Vec<SharedLotSite> {
        self.facilities
            .iter()
            .filter(|f| f.kind.is_parking() && f.entrance.is_none())
            .map(|f| (f.area.min, f.front, f.kind.parking_spaces()))
            .collect()
    }

    /// ゲーム内の 1 日に 1 回、料金が払える上限を超えた世帯と、車を持たない世帯（古い版の
    /// 保存データで借りている）に、借りた枠を返させ、枠のない世帯に貸し直す。
    /// 借りている世帯は、より近い駐車場ができても移らない。共同の駐車場がなければ何もしない。
    pub(super) fn review_shared_lots(&mut self) {
        if !self.facilities.iter().any(|f| f.kind.is_parking()) {
            return;
        }
        let p = &self.population;
        let over: Vec<HouseholdId> = self
            .car_places
            .iter()
            .filter(|(h, place)| {
                let savings = p.household_money(*h).unwrap_or(Money::ZERO);
                matches!(place, CarPlace::Shared(c)
                    if !self.affords_lot(*c, savings) || !self.owns_car(*h))
            })
            .map(|(h, _)| h)
            .collect();
        for h in over {
            self.trips.forget_car(h);
            self.car_places.remove(h);
        }
        let gained = self.rent_shared_lots();
        self.sync_rented();
        self.place_new_cars(&gained);
    }

    /// 蓄え `savings` の世帯が、共同の駐車場 `corner` の料金を払えるか。
    pub(super) fn affords_lot(&self, corner: TilePos, savings: Money) -> bool {
        i64::from(self.lot_fees.of(corner)) <= fee_cap(savings)
    }

    /// マス `at` を敷地に含む共同の駐車場の料金を決める。上限を超えた世帯が枠を返すのは、1 日 1 回の見直しのときである。
    pub(super) fn set_lot_fee(&mut self, at: TilePos, fee: Option<u16>) -> ApplyOutcome {
        let lot = self.facilities.iter().find(|f| {
            let a = f.area;
            f.kind.is_parking()
                && (a.min.x..=a.max.x).contains(&at.x)
                && (a.min.y..=a.max.y).contains(&at.y)
        });
        let Some(lot) = lot else {
            return ApplyOutcome::Denied(DenyReason::NoSharedLot);
        };
        self.lot_fees.set(lot.area.min, fee);
        ApplyOutcome::Applied
    }

    /// 取り壊した共同の駐車場 `corner` を借りていた世帯の枠をなくし、停まっていた車も消す。
    /// 枠をなくした世帯は、次の決め直しでほかの駐車場を探す。
    pub(super) fn forget_shared_lot(&mut self, corner: TilePos) {
        let renters: Vec<HouseholdId> = self
            .car_places
            .iter()
            .filter(|(_, place)| *place == CarPlace::Shared(corner))
            .map(|(h, _)| h)
            .collect();
        for h in renters {
            self.trips.forget_car(h);
            self.car_places.remove(h);
        }
        self.lot_fees.set(corner, None);
        self.trips.forget_shared_lot(corner);
        self.sync_rented();
    }

    /// 終わった移動 `ended` の住民の居場所を切り替える。
    pub(super) fn end_commutes(&mut self, ended: Vec<TripId>) {
        let mut arrived = Vec::new();
        for trip in ended {
            if self.end_haul(trip)
                || self.end_round(trip)
                || self.end_school_car(trip)
                || self.end_bus(trip)
            {
                continue;
            }
            let Some(c) = self.trips.end_commute(trip, self.tick) else {
                continue;
            };
            let finished = self.trips.finished(trip);
            if let Some(f) = finished {
                self.tally_finished(f, c.to);
            }
            let Some(row) = self.population.citizen(c.citizen) else {
                continue;
            };
            if row.trip != Some(trip) {
                continue;
            }
            self.population.set_trip(c.citizen, None);
            if row.schedule.next == c.to && row.schedule.depart_at.is_none() {
                // 職場へは家から向かうので、着いた移動の時間が、家を出てから職場に着くまでの時間になる。
                // 向かっているあいだに職場が別の建物に変わったら、予定が立て直されて上の条件で外れる。
                // 職をなくしただけなら予定は残るので、職のない住民には記録しない。
                if c.to == Activity::Work
                    && row.workplace.is_some()
                    && let Some(f) = finished.filter(|f| f.reached)
                {
                    let took = self.tick.0.saturating_sub(f.departed.0);
                    self.population.record_commute(c.citizen, took);
                }
                arrived.push(c.citizen);
            } else {
                // 向かっているあいだに職場が変わるかなくなり、着いても予定どおりの居場所にならない。
                // 着いた所に停めた車は、本人がもうそこから出ないので、どこにもないものに戻す。
                let own = self.own_lot(row.household);
                self.trips.return_car(row.household, c.citizen, own);
                // 用から戻る途中だったなら、用はもう終わっている。残すと、出てきた所にいるように見える。
                if row.schedule.next != Activity::Out {
                    self.errands.forget(c.citizen);
                }
            }
        }
        arrived.sort_unstable();
        self.switch_places(arrived);
    }
}

#[cfg(all(test, feature = "parallel"))]
mod tests {
    use crate::clock::TICKS_PER_DAY;
    use crate::command::ZoneKind;
    use crate::world::economy::TICKS_PER_HOUR;
    use crate::world::people::Shift;
    use crate::world::people::tests::{city, run_days};

    /// 朝の通勤のさなかまで回した街の状態ハッシュと、移動している住民の数。
    fn morning(threads: usize) -> (u64, usize) {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| {
            let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
            run_days(&mut w, 1);
            let peak = Shift::of(ZoneKind::Industrial).leave_home;
            while w.tick().0 < TICKS_PER_DAY + peak + TICKS_PER_HOUR / 2 {
                w.step();
            }
            let p = w.population();
            let moving = p
                .citizen_ids()
                .filter(|id| p.citizen(*id).unwrap().trip.is_some())
                .count();
            (w.state_hash(), moving)
        })
    }

    #[test]
    fn commuting_does_not_depend_on_the_thread_count() {
        let (one, moving) = morning(1);
        assert!(moving > 0, "朝に誰も移動していない");
        assert_eq!(morning(4).0, one);
        assert_eq!(morning(8).0, one);
    }
}

/// 貸せる共同の駐車場 1 つ。角のマス、正面のマス、台数。
pub(super) type SharedLotSite = (TilePos, TilePos, u32);

/// 直線の距離の 2 乗（マス）が `dist2` で、1 日の料金が `fee` の共同の駐車場を、蓄え `savings` の世帯が借りる費用
/// （移動の秒）。家と駐車場のあいだを歩く時間に、料金の半分（行きと帰りで割る）を秒に直して足す。
/// 車で行く費用に足す分（[`crate::movement::Trips`] の `parking_seconds`）と同じ重さである。
/// 料金の同じ駐車場どうしなら、近いほうが選ばれる。
fn lot_cost(dist2: i128, fee: u16, savings: Money) -> u64 {
    let tile = i128::from(TILE_MM);
    let mm = u64::try_from((dist2 * tile * tile).isqrt()).expect("範囲の中の距離があふれた");
    walk_seconds(mm) + money_seconds(u64::from(fee), savings) / 2
}

/// 家の正面のマス `from` から [`SHARED_LOT_RADIUS`] マスの中にある駐車場を、直線の距離の近い順（同じなら角のマスの順）に並べる。
/// 距離は 2 乗で、駐車場の台数が空いているかは見ない。
pub(super) fn lots_in_range(lots: &[SharedLotSite], from: TilePos) -> Vec<(i128, TilePos, u32)> {
    let radius = i128::from(SHARED_LOT_RADIUS);
    let dist2 = |a: TilePos, b: TilePos| {
        let d = |p: i64, q: i64| i128::from(p) - i128::from(q);
        let (dx, dy) = (d(a.x, b.x), d(a.y, b.y));
        dx * dx + dy * dy
    };
    let mut near: Vec<(i128, TilePos, u32)> = lots
        .iter()
        .map(|(c, front, spaces)| (dist2(from, *front), *c, *spaces))
        .filter(|(d, _, _)| *d <= radius * radius)
        .collect();
    near.sort_unstable();
    near
}

/// 建物の自宅の枠の数の上限。テストで自宅の枠が足りない街を作るのに使い、ふつうは `None` である。
#[cfg(not(any(test, feature = "test-util")))]
fn home_spaces_limit() -> Option<u64> {
    None
}

#[cfg(any(test, feature = "test-util"))]
fn home_spaces_limit() -> Option<u64> {
    crate::car_place::testing::HOME_SPACES_LIMIT.with(std::cell::Cell::get)
}

#[cfg(test)]
mod car_tests {
    use crate::car_place::CAR_OWNERSHIP_PERCENT;
    use crate::command::ZoneKind;
    use crate::world::people::tests::{city, run_days};

    #[test]
    fn about_the_set_share_of_households_own_a_car() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 3);
        let ids: Vec<_> = w.population().household_ids().collect();
        assert!(ids.len() > 20, "世帯が少なすぎる: {}", ids.len());
        let owners = ids.iter().filter(|h| w.owns_car(**h)).count() as u64;
        let percent = owners * 100 / ids.len() as u64;
        assert!(
            percent.abs_diff(CAR_OWNERSHIP_PERCENT) <= 20,
            "車を持つ世帯が {percent}%"
        );
    }

    /// 停めてある世帯の車は、停めた駐車場から出る。出発の建物の前へ移って出ることはない。
    /// 車が車線に入った位置は、停めてあった駐車場の建物の正面のマスの近くにある。
    #[test]
    fn cars_leave_from_the_lot_they_are_parked_in() {
        use crate::id::{BuildingId, HouseholdId, TripId};
        use crate::movement::{HouseholdCar, LotId};
        use crate::network::{LaneMode, TILE_MM};
        use std::collections::BTreeMap;

        let mut w = city(&[
            ZoneKind::Residential,
            ZoneKind::Industrial,
            ZoneKind::Commercial,
        ]);
        run_days(&mut w, 1);
        let mut prev: BTreeMap<HouseholdId, Option<HouseholdCar>> = BTreeMap::new();
        // 建物の駐車場から出した車の移動と、その建物。車線に入るまで覚える。
        let mut leaving: BTreeMap<TripId, BuildingId> = BTreeMap::new();
        let (mut checked, mut walked_to_car) = (0, 0);
        for _ in 0..2 * crate::clock::TICKS_PER_DAY {
            w.step();
            let p = w.population();
            let mut next = BTreeMap::new();
            for h in p.household_ids() {
                let car = w.trips().household_car(h);
                if let (
                    Some(Some(HouseholdCar::Parked {
                        lot: LotId::Building(b),
                        ..
                    })),
                    Some(HouseholdCar::InUse(t)),
                ) = (prev.get(&h), car)
                {
                    leaving.insert(t, *b);
                }
                next.insert(h, car);
            }
            prev = next;
            leaving.retain(|t, b| {
                let Some(trip) = w.trips().get(*t) else {
                    return false;
                };
                let Some(lot) = w.buildings().get(*b) else {
                    return false;
                };
                let at = trip.position().world();
                let tile = |v: i64| v.div_euclid(TILE_MM);
                let d = |x: i64, y: i64| {
                    (tile(x) - lot.front.x)
                        .abs()
                        .max((tile(y) - lot.front.y).abs())
                };
                if trip.mode() != LaneMode::Car {
                    if d(at.x.0, at.y.0) > 8 {
                        walked_to_car += 1;
                    }
                    return true;
                }
                checked += 1;
                assert!(
                    d(at.x.0, at.y.0) <= 8,
                    "建物 {b:?} に停めてあった車が、離れた所から車線に入った"
                );
                false
            });
        }
        assert!(checked > 50, "確かめた車が少ない: {checked}");
        assert!(walked_to_car > 0, "車まで歩いて乗った住民がいない");
    }

    /// 車で店に寄った住民は、店から家が近くても車で帰る。夜に家にいる住民の車が、店の駐車場に残らない。
    #[test]
    fn shoppers_drive_their_car_home() {
        use crate::citizens::Activity;
        use crate::movement::{HouseholdCar, LotId};

        let mut w = city(&[
            ZoneKind::Residential,
            ZoneKind::Industrial,
            ZoneKind::Commercial,
        ]);
        let (mut nights, mut left, mut driven_home) = (0, 0, 0);
        let before = w.trips().parking_tally().drives;
        while w.tick().0 < 4 * crate::clock::TICKS_PER_DAY {
            w.step();
            if w.tick().0 % crate::clock::TICKS_PER_DAY != 600 {
                continue;
            }
            nights += 1;
            let p = w.population();
            for h in p.household_ids() {
                let Some(HouseholdCar::Parked {
                    lot: LotId::Building(b),
                    by,
                }) = w.trips().household_car(h)
                else {
                    continue;
                };
                let shop = w
                    .buildings()
                    .get(b)
                    .is_some_and(|b| b.zone.kind() == ZoneKind::Commercial);
                // 停めた人が亡くなっていても、車は店に残らない。
                let stays = p.citizen(by).is_none_or(|row| {
                    let home = row.schedule.next == Activity::Work && row.trip.is_none();
                    home && row.workplace != Some(b)
                });
                if shop && stays {
                    left += 1;
                }
                driven_home += u32::from(p.home(h).flatten() == Some(b));
            }
        }
        assert_eq!(nights, 4);
        assert!(w.trips().parking_tally().drives > before);
        assert!(driven_home > 20, "家に停めてある車が少ない: {driven_home}");
        assert_eq!(left, 0, "家にいる住民の車が店に残っている");
    }
}

#[cfg(test)]
mod car_place_tests {
    use crate::DenyReason;
    use crate::units::Money;
    use std::collections::BTreeMap;

    use crate::CarlessReason;
    use crate::car_place::{CarPlace, SHARED_LOT_RADIUS};
    use crate::clock::TICKS_PER_DAY;
    use crate::command::ServiceKind;
    use crate::command::{Command, ZoneKind};
    use crate::id::BuildingId;
    use crate::movement::HouseholdCar;
    use crate::movement::{LotId, SharedLot, shared_facility};
    use crate::tile::TilePos;
    use crate::world::ApplyOutcome;
    use crate::world::World;
    use crate::world::economy::TICKS_PER_HOUR;
    use crate::world::people::tests::city;

    /// 建物ごとの、自宅の枠を持つ世帯の数。
    fn holders(w: &World) -> BTreeMap<BuildingId, u64> {
        let mut out = BTreeMap::new();
        for (h, place) in w.car_places().iter() {
            assert_eq!(place, CarPlace::Home);
            let home = w
                .population()
                .home(h)
                .flatten()
                .expect("家のない世帯が枠を持つ");
            *out.entry(home).or_insert(0) += 1;
        }
        out
    }

    /// 建物ごとの、世帯が車をなくしたまま向かっている移動の数（[`crate::movement::Trips::car_dropped`]）。
    /// この移動は着いても停めずに、押さえた空きを返す。
    fn dropped(w: &World) -> BTreeMap<BuildingId, u64> {
        let mut out = BTreeMap::new();
        for (id, t) in w.trips().iter() {
            if let Some(b) = t.parking_lot().and_then(LotId::building)
                && w.trips().car_dropped(id)
            {
                *out.entry(b).or_insert(0) += 1;
            }
        }
        out
    }

    /// 枠は家のある世帯だけが持ち、建物の台数を超えない。台数が世帯の数に足りる建物では、どの世帯も枠を持つ。
    /// 住宅の駐車場に停めてある台数と押さえた台数は、枠を持つ世帯の数を超えない。ただし、枠をなくした世帯の
    /// 向かっている車が押さえた空きは、着くまで残る。
    fn check(w: &World) {
        let dropped = dropped(w);
        let held = holders(w);
        let p = w.population();
        let mut living: BTreeMap<BuildingId, u64> = BTreeMap::new();
        for h in p.household_ids() {
            if let Some(home) = p.home(h).flatten() {
                *living.entry(home).or_insert(0) += 1;
            }
        }
        for (id, n) in &living {
            let spaces = w
                .buildings()
                .parking_spaces(*id)
                .min(super::home_spaces_limit().unwrap_or(u64::MAX));
            let got = held.get(id).copied().unwrap_or(0);
            let all = (*n).min(spaces);
            // 1 時間ごとの転出と死去は枠を配るあとに来るので、空いた枠は次に配るまで空いたままになる。
            let left_just_now =
                w.tick.0 % TICKS_PER_HOUR <= crate::world::people::MIGRATION_INTERVAL;
            assert!(
                got == all || left_just_now && got < all,
                "建物 {id:?} の枠の数が {got}（{all} のはず）"
            );
        }
        for (id, b) in w.buildings().iter() {
            if b.zone.kind() != ZoneKind::Residential {
                continue;
            }
            let lot = w.trips().lot(id);
            let used = u64::from(lot.parked) + u64::from(lot.reserved)
                - dropped.get(&id).copied().unwrap_or(0);
            assert!(
                used <= held.get(&id).copied().unwrap_or(0),
                "建物 {id:?} に枠より多く停まっている: {lot:?}"
            );
        }
    }

    /// 越してきた世帯、段階の上がった住宅、取り壊した住宅の、どの場面でも枠を配り直す。
    #[test]
    fn home_places_follow_moves_level_ups_and_removals() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        let mut leveled = false;
        while w.tick.0 < 3 * TICKS_PER_DAY {
            w.step();
            if w.tick.0 % 60 == 1 {
                check(&w);
                leveled |= w
                    .buildings()
                    .iter()
                    .any(|(_, b)| b.zone.kind() == ZoneKind::Residential && b.level > 1);
            }
        }
        assert!(leveled, "段階の上がった住宅がない");
        assert!(
            holders(&w).values().sum::<u64>() > 20,
            "枠を持つ世帯が少ない"
        );
        // 自宅の駐車場を持たない戸建ての世帯は枠を持たないが、そのほかの世帯はみな枠を持つ（`check`）。
        // 世帯の住む住宅を 1 つ取り壊すと、その世帯は枠をなくし、家でない所（職場など）に停めてあった車も
        // その駐車場から外れる。家の駐車場は建物ごと消える。
        let away = |w: &World| {
            let p = w.population();
            w.car_places().iter().find_map(|(h, _)| {
                let home = p.home(h).flatten()?;
                match w.trips().household_car(h) {
                    Some(HouseholdCar::Parked { lot, .. })
                        if lot != crate::movement::LotId::Building(home) =>
                    {
                        Some(home)
                    }
                    _ => None,
                }
            })
        };
        for _ in 0..TICKS_PER_DAY {
            if away(&w).is_some() {
                break;
            }
            w.step();
        }
        let gone = away(&w).expect("家でない所に停めた車がない");
        let b = *w.buildings().get(gone).unwrap();
        let lost: Vec<_> = w
            .car_places()
            .iter()
            .map(|(h, _)| h)
            .filter(|h| w.population().home(*h).flatten() == Some(gone))
            .collect();
        // 取り壊す家の世帯が、家でない所に停めている車の、駐車場ごとの台数。
        let mut parked_away: BTreeMap<BuildingId, u32> = BTreeMap::new();
        for h in &lost {
            if let Some(HouseholdCar::Parked { lot, .. }) = w.trips().household_car(*h)
                && let Some(lot) = lot.building()
                && lot != gone
            {
                *parked_away.entry(lot).or_insert(0) += 1;
            }
        }
        assert!(!parked_away.is_empty());
        let before: BTreeMap<BuildingId, u32> = parked_away
            .keys()
            .map(|lot| (*lot, w.trips().lot(*lot).parked))
            .collect();
        assert_eq!(
            w.apply(&Command::Bulldoze { area: b.area }),
            crate::world::ApplyOutcome::Applied
        );
        for h in lost {
            assert_eq!(w.car_places().get(h), None);
            assert!(
                !matches!(
                    w.trips().household_car(h),
                    Some(HouseholdCar::Parked { .. })
                ),
                "枠をなくした世帯の車が残っている"
            );
        }
        for (lot, n) in parked_away {
            assert_eq!(
                w.trips().lot(lot).parked,
                before[&lot] - n,
                "駐車場 {lot:?} の台数が減っていない"
            );
        }
        check(&w);
    }

    /// 自宅の枠が減ると、ID の大きい世帯から枠を返す。返した世帯の車は、停めてあれば駐車場から外し、
    /// 家へ向かっていれば着いても停めずに、押さえた空きを返す。
    /// 枠が減る場面は、古い版（`SNAPSHOT_VERSION` 16）の保存データを読んだときに起きる（高密度の段階 1〜2 の枠が
    /// 世帯の数から × 0.5 に減る）。ここでは、テスト用のつまみ（`HOME_SPACES_LIMIT`）で途中から枠を減らして通す。
    #[test]
    fn shrinking_home_places_are_taken_back() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        // 減らしたあとの枠の数より多く停めてあるか押さえてある住宅で、枠を返す世帯の車が、その建物へ向かっている
        // もの。枠を返すのは、自宅の枠を持つ世帯のうち、ID の順で減らしたあとの枠の数を超える分である。
        const LIMIT: u64 = 2;
        let pick = |w: &World| {
            w.buildings().iter().find_map(|(id, b)| {
                let spaces = w.buildings().parking_spaces(id).min(LIMIT);
                let lot = w.trips().lot(id);
                if !(b.zone == crate::command::Zone::Residential
                    && u64::from(lot.parked + lot.reserved) > spaces)
                {
                    return None;
                }
                let mut holders: Vec<_> = w
                    .car_places()
                    .iter()
                    .filter(|(h, place)| {
                        *place == CarPlace::Home && w.population().home(*h).flatten() == Some(id)
                    })
                    .map(|(h, _)| h)
                    .collect();
                holders.sort_unstable();
                let skip = usize::try_from(spaces).unwrap_or(usize::MAX);
                let heading = holders.into_iter().skip(skip).any(|h| {
                    matches!(
                        w.trips().household_car(h),
                        Some(HouseholdCar::InUse(t))
                            if w.trips().iter().any(|(tid, trip)| {
                                tid == t && trip.parking_lot() == Some(LotId::Building(id))
                            })
                    )
                });
                heading.then_some(id)
            })
        };
        let mut found = None;
        while w.tick.0 < 14 * TICKS_PER_DAY && found.is_none() {
            w.step();
            found = pick(&w);
        }
        let id = found.expect("枠を返す世帯の車が家へ向かっている住宅がない");
        HOME_SPACES_LIMIT.with(|l| l.set(Some(LIMIT)));
        w.assign_car_places();
        let spaces = w.buildings().parking_spaces(id).min(LIMIT);
        assert_eq!(holders(&w).get(&id).copied().unwrap_or(0), spaces);
        assert!(
            dropped(&w).contains_key(&id),
            "家へ向かう車をなくした世帯がない"
        );
        check(&w);
        // 枠を返した世帯の車は、着いても停めない。向かっている車がみな着けば、台数に収まる。
        let living = |w: &World, h| w.population().home(h).flatten() == Some(id);
        for _ in 0..TICKS_PER_DAY {
            w.step();
            check(&w);
            let p = w.population();
            for h in p.household_ids().filter(|h| living(&w, *h)) {
                if let Some(HouseholdCar::Parked { lot, .. }) = w.trips().household_car(h) {
                    assert!(
                        w.car_places().get(h).is_some(),
                        "枠のない世帯の車が {lot:?} に停まっている"
                    );
                }
            }
        }
        let lot = w.trips().lot(id);
        assert!(u64::from(lot.parked + lot.reserved) <= spaces);
        HOME_SPACES_LIMIT.with(|l| l.set(None));
    }

    use crate::car_place::testing::HOME_SPACES_LIMIT;

    /// 共同の駐車場の枠を借りた世帯を、駐車場の角のマスごとに数える。どの世帯も家から範囲の中の駐車場を借り、
    /// 貸した枠と外来の台数の和は台数を超えず、駐車場の台数の表と世帯の枠が合う。
    /// 借りた世帯の車が停まっている台数は、貸した枠の数を超えない。
    fn check_rented(w: &World) -> BTreeMap<TilePos, u32> {
        let counts = w.car_places().rented_counts();
        for (h, place) in w.car_places().iter() {
            let CarPlace::Shared(c) = place else {
                continue;
            };
            let f = shared_facility(w.facilities(), c).expect("ない駐車場を借りている");
            let home = w
                .population()
                .home(h)
                .flatten()
                .expect("家のない世帯が借りている");
            let home = w.buildings().get(home).unwrap();
            let (dx, dy) = (home.front.x - f.front.x, home.front.y - f.front.y);
            let r = SHARED_LOT_RADIUS as i64;
            assert!(dx * dx + dy * dy <= r * r, "遠い駐車場を借りている");
        }
        for f in w.facilities().iter().filter(|f| f.kind.is_parking()) {
            let c = f.area.min;
            let lot = w.trips().shared_lot(c);
            assert_eq!(lot.rented, counts.get(&c).copied().unwrap_or(0), "{c:?}");
            assert!(lot.rented_parked <= lot.rented, "{c:?}: {lot:?}");
            assert!(
                lot.rented + lot.visitors.parked + lot.visitors.reserved <= f.kind.parking_spaces(),
                "{c:?}: {lot:?}"
            );
        }
        counts
    }

    fn place(w: &mut World, kind: ServiceKind, at: (i64, i64)) {
        let command = Command::PlaceBuilding {
            kind,
            at: TilePos::new(at.0, at.1),
            rotation: 2,
        };
        assert_eq!(w.apply(&command), ApplyOutcome::Applied);
    }

    /// 自宅の枠が足りない街では、枠のない世帯が近くの共同の駐車場を借り、車で出入りする。
    /// 取り壊すと、借りていた世帯は枠をなくし、停まっていた車も消える。次の決め直しで、ほかの駐車場を借りる。
    #[test]
    fn households_without_home_places_rent_shared_lots() {
        HOME_SPACES_LIMIT.with(|l| l.set(Some(0)));
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        // 住宅の帯（y が 4〜9）の南の道路に面して、平面の駐車場を置く。
        place(&mut w, ServiceKind::ParkingLot, (-20, 9));
        let corner = w.facilities().last().unwrap().area.min;
        let (mut parked, mut driving) = (false, false);
        while w.tick.0 < 2 * TICKS_PER_DAY {
            w.step();
            if w.tick.0 % 30 == 0 {
                let counts = check_rented(&w);
                assert!(counts.get(&corner).copied().unwrap_or(0) <= 12);
                for (h, _) in w.car_places().iter() {
                    match w.trips().household_car(h) {
                        Some(HouseholdCar::Parked { lot, .. }) => {
                            parked |= lot == LotId::Rented(corner);
                        }
                        Some(HouseholdCar::InUse(_)) => driving = true,
                        None => {}
                    }
                }
            }
        }
        let counts = check_rented(&w);
        assert_eq!(counts.get(&corner), Some(&12), "枠がすべて借りられていない");
        assert!(
            w.car_places().iter().all(|(_, p)| p != CarPlace::Home),
            "自宅の枠を持つ世帯がいる"
        );
        assert!(
            w.car_places().iter().all(|(h, _)| w.owns_car(h)),
            "車を持たない世帯が借りている"
        );
        assert!(parked, "借りた枠に停まった車がない");
        assert!(driving, "借りた世帯の車が走っていない");
        assert!(
            w.trips().parking_tally().no_place > 0,
            "枠のない世帯が出ない"
        );
        // 状態の書き出しと読み戻しで、借りた枠と駐車場の台数が残る。
        let back = World::from_snapshot(&w.to_snapshot()).unwrap();
        assert_eq!(back.state_hash(), w.state_hash());
        assert_eq!(back.car_places(), w.car_places());
        // 取り壊すと、借りていた世帯は枠をなくし、停まっていた車も消える。
        let renters: Vec<_> = w.car_places().iter().map(|(h, _)| h).collect();
        let area = w.facilities().last().unwrap().area;
        assert_eq!(w.apply(&Command::Bulldoze { area }), ApplyOutcome::Applied);
        assert!(w.car_places().iter().next().is_none());
        assert_eq!(w.trips().shared_lot(corner), SharedLot::default());
        for h in renters {
            assert!(
                !matches!(
                    w.trips().household_car(h),
                    Some(HouseholdCar::Parked { lot, .. }) if lot.shared_corner() == Some(corner)
                ),
                "取り壊した駐車場に車が残っている"
            );
        }
        // 駐車場ビルを置くと、次の決め直しで借りる。
        place(&mut w, ServiceKind::ParkingGarage, (-20, 9));
        let garage = w.facilities().last().unwrap().area.min;
        for _ in 0..TICKS_PER_DAY {
            w.step();
        }
        let counts = check_rented(&w);
        assert!(
            counts.get(&garage).copied().unwrap_or(0) > 12,
            "駐車場ビルを借りた世帯が少ない: {counts:?}"
        );
        HOME_SPACES_LIMIT.with(|l| l.set(None));
    }

    /// 車を持たない世帯が借りている枠（古い版の保存データ）は、1 日 1 回の見直しで返し、車を持つ世帯が借りる。
    #[test]
    fn households_without_a_car_give_back_rented_places() {
        HOME_SPACES_LIMIT.with(|l| l.set(Some(0)));
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        crate::world::people::tests::run_days(&mut w, 1);
        place(&mut w, ServiceKind::ParkingLot, (-20, 9));
        let corner = w.facilities().last().unwrap().area.min;
        let renter = w.car_places().iter().map(|(h, _)| h).next().unwrap();
        let other = w
            .population()
            .household_ids()
            .find(|h| !w.owns_car(*h) && w.population().home(*h).flatten().is_some())
            .expect("車を持たない世帯がいない");
        w.trips.forget_car(renter);
        w.car_places.remove(renter);
        w.car_places.rent(other, corner);
        w.sync_rented();
        w.review_shared_lots();
        assert_eq!(w.car_places().get(other), None);
        assert_eq!(w.car_places().rented_counts().get(&corner), Some(&12));
        assert!(w.car_places().iter().all(|(h, _)| w.owns_car(h)));
        HOME_SPACES_LIMIT.with(|l| l.set(None));
    }

    /// 駐車場ごとに料金を決めると、払えない世帯は安いほうを借り、収入は借りた駐車場の料金で数える。
    /// 上限を超える料金の駐車場は、見直しで空く。街の料金に戻すことも、取り壊して料金をなくすこともできる。
    #[test]
    fn each_lot_charges_its_own_fee() {
        HOME_SPACES_LIMIT.with(|l| l.set(Some(0)));
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        crate::world::people::tests::run_days(&mut w, 1);
        for x in [-20, -12] {
            place(&mut w, ServiceKind::ParkingLot, (x, 9));
        }
        let lots: Vec<_> = w
            .facilities()
            .iter()
            .rev()
            .take(2)
            .map(|f| f.area)
            .collect();
        let (dear, cheap) = (lots[1].min, lots[0].min);
        let fee = |at, fee| Command::SetLotFee { at, fee };
        let before = w.state_hash();
        // 敷地のどのマスでも指せる。
        assert_eq!(w.apply(&fee(lots[1].max, Some(50))), ApplyOutcome::Applied);
        assert_ne!(w.state_hash(), before);
        assert_eq!((w.lot_fees().of(dear), w.lot_fees().of(cheap)), (50, 10));
        assert_eq!(
            w.apply(&fee(TilePos::new(0, 0), Some(5))),
            ApplyOutcome::Denied(DenyReason::NoSharedLot)
        );

        // 蓄えが少しだけの世帯は、高いほうを払えない。
        rent_again(&mut w);
        let counts = w.car_places().rented_counts();
        let p = w.population();
        for (h, place) in w.car_places().iter() {
            let CarPlace::Shared(c) = place else {
                panic!("自宅の枠を持つ世帯がいる");
            };
            assert!(w.affords_lot(c, p.household_money(h).unwrap()));
        }
        assert_eq!(counts.get(&cheap), Some(&12), "{counts:?}");
        // 安いほうは満車でも、高いほうに空きがあるので、理由は「料金が高い」になる。
        assert!(counts.get(&dear).copied().unwrap_or(0) < 12);
        let sites = w.shared_lot_sites();
        let near_both: Vec<_> = w
            .carless_households()
            .into_iter()
            .filter(|c| super::lots_in_range(&sites, c.front).len() == 2)
            .collect();
        assert!(!near_both.is_empty());
        assert!(
            near_both
                .iter()
                .all(|c| c.reason == CarlessReason::FeeTooHigh)
        );
        let expected: i64 = counts
            .iter()
            .map(|(c, n)| i64::from(*n) * i64::from(w.lot_fees().of(*c)))
            .sum();
        assert_eq!(w.finances().parking_fees, Money(expected));

        let back = World::from_snapshot(&w.to_snapshot()).unwrap();
        assert_eq!(back.state_hash(), w.state_hash());
        assert_eq!(back.lot_fees(), w.lot_fees());

        // 街の料金に戻すと、街の料金の変更に従う。自分の料金は、街の料金を変えても変わらない。
        assert_eq!(w.apply(&fee(cheap, Some(3))), ApplyOutcome::Applied);
        assert_eq!(w.apply(&fee(dear, None)), ApplyOutcome::Applied);
        let city_fee = Command::SetParkingFee { fee: 20 };
        assert_eq!(w.apply(&city_fee), ApplyOutcome::Applied);
        assert_eq!((w.lot_fees().of(dear), w.lot_fees().of(cheap)), (20, 3));

        // 取り壊すと料金も消える。同じ場所に置き直した駐車場は、街の料金に従う。
        let area = lots[0];
        assert_eq!(w.apply(&Command::Bulldoze { area }), ApplyOutcome::Applied);
        assert_eq!(w.lot_fees().own(cheap), None);
        // ない駐車場に付いた料金は、読み戻すときに断る。
        w.lot_fees.set(cheap, Some(3));
        assert!(World::from_snapshot(&w.to_snapshot()).is_err());
        HOME_SPACES_LIMIT.with(|l| l.set(None));
    }

    /// 借りている枠をすべて返させ、借り直させる。
    fn rent_again(w: &mut World) {
        for (h, _) in w.car_places.iter().collect::<Vec<_>>() {
            w.car_places.remove(h);
            w.trips.forget_car(h);
        }
        w.sync_rented();
        w.review_shared_lots();
    }

    /// どちらも払えて空きもあるとき、料金が同じなら近いほうを、片方が安ければ、少し遠くてもそちらを借りる。
    /// 幸福度と車の費用は、街の料金でなく、借りた駐車場の料金で決まる。
    #[test]
    fn households_weigh_the_fee_of_each_lot() {
        HOME_SPACES_LIMIT.with(|l| l.set(Some(0)));
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        crate::world::people::tests::run_days(&mut w, 1);
        // 台数の多い駐車場ビルなので、どちらも満車にならない。
        for x in [-20, -10] {
            place(&mut w, ServiceKind::ParkingGarage, (x, 9));
        }
        let sites = w.shared_lot_sites();
        let (first, second) = (sites[0].0, sites[1].0);
        // 借りた世帯のうち、いちばん近い所と違う駐車場を借りている数。
        let farther = |w: &World| {
            let mut n = 0;
            for (h, place) in w.car_places().iter() {
                let home = w.population().home(h).flatten().unwrap();
                let front = w.buildings().get(home).unwrap().front;
                let near = super::lots_in_range(&sites, front);
                if place != CarPlace::Shared(near[0].1) {
                    assert_eq!(place, CarPlace::Shared(first), "高いほうへ遠回りしている");
                    n += 1;
                }
            }
            n
        };
        rent_again(&mut w);
        assert_eq!(farther(&w), 0);
        let counts = w.car_places().rented_counts();
        assert!(counts[&first] > 0 && counts[&second] > 0, "{counts:?}");
        let fee = |at, fee| Command::SetLotFee { at, fee };
        assert_eq!(w.apply(&fee(first, Some(0))), ApplyOutcome::Applied);
        rent_again(&mut w);
        assert!(farther(&w) > 0, "安いほうへ回った世帯がいない");

        // 街の料金が 50 でも、自分の料金が 0 なら、街の料金が 0 のときと同じになる。
        let seen = |w: &World| {
            let ids: Vec<_> = w.population().citizen_ids().collect();
            let fees: Vec<_> = ids
                .iter()
                .filter_map(|id| w.commute_request(*id))
                .map(|r| r.parking_fee)
                .collect();
            let losses = w
                .happiness_causes()
                .of(crate::world::happiness_causes::HappinessCause::ParkingFee);
            (w.newcomer_parking(), fees, losses.centi)
        };
        let city_fee = |fee| Command::SetParkingFee { fee };
        assert_eq!(w.apply(&fee(second, Some(0))), ApplyOutcome::Applied);
        assert_eq!(w.apply(&city_fee(50)), ApplyOutcome::Applied);
        let own_free = seen(&w);
        for at in [first, second] {
            assert_eq!(w.apply(&fee(at, None)), ApplyOutcome::Applied);
        }
        let city_dear = seen(&w);
        assert_eq!(w.apply(&city_fee(0)), ApplyOutcome::Applied);
        assert_eq!(seen(&w), own_free);
        assert!(city_dear.0 < own_free.0);
        assert!(city_dear.1.contains(&50));
        assert_eq!(own_free.2, 0);
        assert!(city_dear.2 > 0);
        HOME_SPACES_LIMIT.with(|l| l.set(None));
    }

    /// 駐車場を借りる費用は、料金が同じなら近いほうが、近さが同じなら安いほうが小さい。蓄えの少ない世帯ほど、料金を重く見る。
    #[test]
    fn lot_cost_weighs_the_walk_against_the_fee() {
        let cost = |tiles: i128, fee, savings| super::lot_cost(tiles * tiles, fee, Money(savings));
        assert!(cost(4, 10, 1_000) < cost(5, 10, 1_000));
        assert!(cost(4, 10, 1_000) < cost(4, 11, 1_000));
        let extra = |savings| cost(4, 50, savings) - cost(4, 0, savings);
        assert!(extra(0) > extra(1_000_000));
    }

    /// 借りた枠から自宅の枠に移る tick に家族が車で走っていても、同じ世帯の車が 2 台にならない。
    /// 走っている車は着いたら消えるので、その世帯には新しい車を置かず、次に車で出るときに現れる。
    #[test]
    fn a_driving_renter_moving_home_gets_no_second_car() {
        HOME_SPACES_LIMIT.with(|l| l.set(Some(0)));
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        place(&mut w, ServiceKind::ParkingGarage, (-20, 9));
        let driving = |w: &World| -> Vec<_> {
            w.car_places()
                .iter()
                .filter(|(h, p)| {
                    matches!(p, CarPlace::Shared(_))
                        && matches!(w.trips().household_car(*h), Some(HouseholdCar::InUse(_)))
                })
                .map(|(h, _)| h)
                .collect()
        };
        // 自宅の枠は世帯の数に足りないことがあるので、何世帯かが走っているときを選ぶ。
        while w.tick.0 < 3 * TICKS_PER_DAY && driving(&w).len() < 5 {
            w.step();
        }
        let moving = driving(&w);
        assert!(!moving.is_empty(), "借りた枠の世帯が走っていない");
        // 自宅の枠が増えて、借りていた世帯が自宅の枠に移る。
        HOME_SPACES_LIMIT.with(|l| l.set(None));
        w.assign_car_places();
        let mut moved = 0;
        for h in moving {
            if w.car_places().get(h) != Some(CarPlace::Home) {
                continue;
            }
            moved += 1;
            assert_eq!(w.trips().household_car(h), None, "{h:?} の車が 2 台になる");
        }
        assert!(moved > 0, "自宅の枠に移った世帯がない");
        HOME_SPACES_LIMIT.with(|l| l.set(None));
    }

    /// 家からも職場からも遠い建物に停めて置き去りになった車は、外して世帯の枠に戻す。
    #[test]
    fn a_stranded_car_goes_back_to_the_place() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        crate::world::people::tests::run_days(&mut w, 2);
        let far = |a: BuildingId, b: BuildingId| {
            let (a, b) = (
                w.buildings().get(a).unwrap().front,
                w.buildings().get(b).unwrap().front,
            );
            a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) > crate::movement::PARK_RADIUS
        };
        let found = w.population().citizen_ids().find_map(|id| {
            let row = w.population().citizen(id)?;
            let home = w.population().home(row.household).flatten()?;
            let work = row.workplace?;
            let lot =
                w.buildings().iter().map(|(b, _)| b).find(|b| {
                    w.buildings().parking_spaces(*b) > 0 && far(*b, home) && far(*b, work)
                })?;
            (w.owns_car(row.household) && w.own_lot(row.household).is_some()).then_some((
                id,
                row.household,
                lot,
            ))
        });
        let (id, h, lot) = found.expect("置き去りにできる住民がいない");
        w.trips.forget_car(h);
        w.trips.place_car(h, id, LotId::Building(lot));
        let before = w.trips().lot(lot).parked;
        w.return_stranded_car(id);
        assert_eq!(
            w.trips().household_car(h),
            Some(HouseholdCar::Parked {
                lot: w.own_lot(h).unwrap(),
                by: id
            })
        );
        assert_eq!(w.trips().lot(lot).parked, before - 1);
    }

    /// 車を持つ世帯の車は、自宅の枠か借りた枠を得た tick から、その枠に停まっている。同じ tick に乗って出ていれば、
    /// 乗っている。車を持たない世帯の車は、枠を得ても現れない。
    #[test]
    fn cars_are_parked_in_the_place_from_the_start() {
        HOME_SPACES_LIMIT.with(|l| l.set(Some(1)));
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        place(&mut w, ServiceKind::ParkingGarage, (-20, 9));
        let mut prev = w.car_places().clone();
        let (mut home, mut rented, mut carless) = (0, 0, 0);
        while w.tick.0 < 2 * TICKS_PER_DAY {
            w.step();
            for (h, place) in w.car_places().iter() {
                if prev.get(h) == Some(place) {
                    continue;
                }
                let car = w.trips().household_car(h);
                if !w.owns_car(h) {
                    // 車を持たない世帯の車は、500m 以上の移動で車で出るときに現れる。枠を得る前は車で出られない。
                    assert_eq!(car, None, "{h:?}");
                    carless += 1;
                    continue;
                }
                match car {
                    Some(HouseholdCar::Parked { lot, .. }) => {
                        assert_eq!(Some(lot), w.own_lot(h), "{h:?}");
                    }
                    Some(HouseholdCar::InUse(_)) => {}
                    None => panic!("枠を得た世帯 {h:?} の車がどこにもない"),
                }
                match place {
                    CarPlace::Home => home += 1,
                    CarPlace::Shared(_) => rented += 1,
                }
            }
            if w.tick.0 % 60 == 1 {
                check_rented(&w);
            }
            prev = w.car_places().clone();
        }
        assert!(home > 10, "自宅の枠を得た世帯が少ない: {home}");
        assert!(rented > 10, "借りた枠を得た世帯が少ない: {rented}");
        assert!(carless > 0, "車を持たない世帯が枠を得ていない");
        // 借りた枠に停まっている台数と、世帯の車の表が合う。
        for f in w.facilities().iter().filter(|f| f.kind.is_parking()) {
            let c = f.area.min;
            let parked = w
                .car_places()
                .iter()
                .filter(|(h, _)| {
                    matches!(
                        w.trips().household_car(*h),
                        Some(HouseholdCar::Parked { lot, .. }) if lot == LotId::Rented(c)
                    )
                })
                .count();
            assert_eq!(w.trips().shared_lot(c).rented_parked as usize, parked);
        }
        HOME_SPACES_LIMIT.with(|l| l.set(None));
    }
}

#[cfg(test)]
mod commute_time_tests {
    use crate::command::ZoneKind;
    use crate::happiness::{self, CitizenContext, commute_score};
    use crate::world::people::tests::{city, run_days};

    /// 職場に着いた住民は通勤の時間を持ち、通勤の点はその時間から決まる。
    #[test]
    fn the_commute_score_follows_the_measured_commute() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 3);
        let ctx = CitizenContext {
            seed: w.seed,
            tick: w.tick,
            population: &w.population,
            buildings: &w.buildings,
            tax_permille: w.tax_permille,
            car_places: &w.car_places,
            facilities: &w.facilities,
            lot_fees: &w.lot_fees,
            environment: &w.environment,
            public_need: w.public.need,
            policies: w.policies,
        };
        let p = &w.population;
        let mut measured = 0;
        for id in p.citizen_ids() {
            let row = p.citizen(id).unwrap();
            if row.workplace.is_none() {
                assert_eq!(row.commute, None, "{id:?}");
                continue;
            }
            if let Some(t) = row.commute {
                measured += 1;
                assert!(t > 0, "{id:?}");
                let parts = happiness::parts_of(&ctx, &row);
                assert_eq!(parts.commute, commute_score(u64::from(t)), "{id:?}");
            }
        }
        assert!(measured > 20, "通勤の時間を測った住民が少ない: {measured}");
    }

    /// 通勤の時間は、職場に着いた移動の、出発から着くまでの tick 数で書き換わり、ほかでは変わらない。
    /// 朝の通勤のさなかに道路を壊し、途中で消える移動と、経路がなく始められない住民を出して確かめる。
    #[test]
    fn only_arrivals_at_work_record_the_commute() {
        use crate::citizens::{Activity, COMMUTE_SMOOTHING};
        use crate::clock::TICKS_PER_DAY;
        use crate::command::Command;
        use crate::id::{CitizenId, TripId};
        use crate::tile::{TilePos, TileRect};
        use crate::units::Tick;
        use crate::world::people::Shift;
        use std::collections::BTreeMap;

        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 1);
        let cut = TICKS_PER_DAY + Shift::of(ZoneKind::Industrial).leave_home + 150;
        let (mut arrived, mut lost) = (0, 0);
        let mut cut_done = false;
        while w.tick.0 < 2 * TICKS_PER_DAY {
            let to_work: BTreeMap<TripId, (CitizenId, Tick)> = w
                .trips
                .iter()
                .filter_map(|(id, t)| {
                    let c = w.trips.commuter(id).filter(|c| c.to == Activity::Work)?;
                    Some((id, (c.citizen, t.departed())))
                })
                .collect();
            let before: BTreeMap<CitizenId, Option<u32>> = w
                .population
                .citizen_ids()
                .map(|id| (id, w.population.citizen(id).unwrap().commute))
                .collect();
            // 着いたかは step の中で、その tick（進める前の tick）で決まる。前の日の集計と同じ数え方である。
            let now = w.tick.0;
            if now == cut && !cut_done {
                // 住宅の帯と工業の帯をつなぐ、西の縦の道路を壊す。通れなくなった移動は、次の step の初めに
                // 探し直して消える。その結果は step の中で消されるので、ここで探し直して確かめる。
                cut_done = true;
                let area = TileRect::from_corners(TilePos::new(-60, 20), TilePos::new(-60, 30));
                assert_eq!(
                    w.apply(&Command::Bulldoze { area }),
                    crate::world::ApplyOutcome::Applied
                );
                w.sync_router();
            } else {
                w.step();
            }
            let mut expected = before.clone();
            for (trip, (citizen, departed)) in &to_work {
                if w.trips.get(*trip).is_some() {
                    continue;
                }
                // 取りやめた移動（家を失った世帯など）は結果を残さない。通勤の時間も変わらない。
                let Some(f) = w.trips.finished(*trip) else {
                    continue;
                };
                assert_eq!(f.departed, *departed, "出発の tick が引き継がれていない");
                if !f.reached {
                    lost += 1;
                    continue;
                }
                arrived += 1;
                let took = u32::try_from(now - departed.0).unwrap();
                let old = before[citizen];
                let n = COMMUTE_SMOOTHING as u32;
                let mixed = old.map_or(took, |o| (o * (n - 1) + took + n / 2) / n);
                expected.insert(*citizen, Some(mixed));
            }
            for (id, want) in expected {
                let Some(row) = w.population.citizen(id) else {
                    continue;
                };
                // 職場か家が変われば捨てる。それ以外は、職場に着いた住民だけが書き換わる。
                if row.commute.is_some() || want.is_none() {
                    assert_eq!(row.commute, want, "{id:?} tick {now}");
                }
            }
        }
        let t = w.traffic();
        let today = t.yesterday.expect("前の日の集計がない");
        assert!(arrived > 50, "職場に着いた移動が少ない: {arrived}");
        assert!(lost > 0, "途中で消えた通勤がない");
        assert!(
            today.no_route > 0,
            "経路がなく始められなかった移動がない: {today:?}"
        );
    }
}
