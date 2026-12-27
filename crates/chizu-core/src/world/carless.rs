//! 車を持てない世帯の読み取り。画面の知らせと置く道具、observe が、どこで何世帯が車を持てないかを知るために使う。
//!
//! 車を持てない理由は状態に持たない。読み出すときに、共同の駐車場を借りる決まり
//! （[`World::rent_shared_lots`](super::World) と同じ探し方）を読み取りだけで回して求める。
//! 状態は変えず、状態ハッシュにも入れない。

use std::collections::BTreeMap;

use super::World;
use super::commute::lots_in_range;
use crate::id::{BuildingId, HouseholdId};
use crate::tile::TilePos;
use crate::units::Money;

/// 車を持てない理由。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CarlessReason {
    /// 家から [`SHARED_LOT_RADIUS`](crate::car_place::SHARED_LOT_RADIUS) マスの中に、共同の駐車場が 1 つもない。
    NoLotInRange,
    /// 範囲の中に料金を払える共同の駐車場はあるが、範囲の中のどの駐車場にも空きがない。
    Full,
    /// 範囲の中の、空きのある共同の駐車場（どこにも空きがなければすべての駐車場）の料金が、どれも世帯の払える
    /// 上限を超える。
    FeeTooHigh,
    /// 範囲の中に空きのある共同の駐車場があり、料金も払える。次の決め直し（移住を見る間隔ごと）で借りる。
    Waiting,
    /// 範囲の中の共同の駐車場が、どれも道路に面していない（前の道路が消えた）。道路に面していない駐車場は貸さない。
    LotNotOnRoad,
}

impl CarlessReason {
    pub const ALL: [CarlessReason; 5] = [
        CarlessReason::NoLotInRange,
        CarlessReason::Full,
        CarlessReason::FeeTooHigh,
        CarlessReason::Waiting,
        CarlessReason::LotNotOnRoad,
    ];

    /// `ALL` の中での位置。
    pub fn index(self) -> usize {
        self as usize
    }
}

/// 車を持てない世帯 1 つ。家のある、車を持つ世帯のうち、車を置く枠（自宅の枠も共同の駐車場の枠も）がない世帯である。
/// 初めから車を持たない世帯（[`crate::car_place::owns_car`]）は数えない。
/// 家のない世帯は、車を持てない世帯に数えない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Carless {
    pub household: HouseholdId,
    pub home: BuildingId,
    /// 家の正面のマス。共同の駐車場を探す範囲は、このマスから測る。
    pub front: TilePos,
    pub reason: CarlessReason,
}

/// 車を持てない世帯を数える区切りの 1 辺（マス）。
pub const CARLESS_AREA_SIDE: i64 = 8;

/// 区切り 1 つの、車を持てない世帯の数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CarlessArea {
    /// 区切りの最小の角のマス。座標は [`CARLESS_AREA_SIDE`] の倍数である。
    pub min: TilePos,
    /// 車を持てない世帯の数。
    pub households: u32,
    /// 理由ごとの数。並びは [`CarlessReason::ALL`] である。
    pub by_reason: [u32; 5],
}

impl CarlessArea {
    /// 区切りの真ん中のマス。画面がカメラを寄せる先にする。
    pub fn center(&self) -> TilePos {
        TilePos::new(
            self.min.x + CARLESS_AREA_SIDE / 2,
            self.min.y + CARLESS_AREA_SIDE / 2,
        )
    }
}

/// 車を持てない世帯を 8×8 マスの区切りで数え、多い順に上位 `limit` 件を返す。同じ数なら区切りの座標（x、y の順）が小さいほうが先である。
pub fn carless_areas(carless: &[Carless], limit: usize) -> Vec<CarlessArea> {
    let mut cells: BTreeMap<(i64, i64), CarlessArea> = BTreeMap::new();
    for c in carless {
        let key = (
            c.front.x.div_euclid(CARLESS_AREA_SIDE),
            c.front.y.div_euclid(CARLESS_AREA_SIDE),
        );
        let area = cells.entry(key).or_insert(CarlessArea {
            min: TilePos::new(key.0 * CARLESS_AREA_SIDE, key.1 * CARLESS_AREA_SIDE),
            households: 0,
            by_reason: [0; 5],
        });
        area.households += 1;
        area.by_reason[c.reason.index()] += 1;
    }
    let mut out: Vec<CarlessArea> = cells.into_values().collect();
    out.sort_by(|a, b| {
        b.households
            .cmp(&a.households)
            .then((a.min.x, a.min.y).cmp(&(b.min.x, b.min.y)))
    });
    out.truncate(limit);
    out
}

impl World {
    /// 車を持てない世帯を、世帯の ID の順に返す。理由は共同の駐車場の探し方から求める。状態は変えない。
    /// 空きがあるかは世帯ごとに見るので、同じ空きを待つ世帯が何世帯いても、どれも `Waiting` になる。
    pub fn carless_households(&self) -> Vec<Carless> {
        let p = &self.population;
        let lots = self.shared_lot_sites();
        let unconnected = self.unconnected_lot_sites();
        let rented = self.car_places.rented_counts();
        let mut out = Vec::new();
        for h in p.household_ids() {
            if self.car_places.get(h).is_some() || !self.owns_car(h) {
                continue;
            }
            let Some((home, b)) = p
                .home(h)
                .flatten()
                .and_then(|id| self.buildings.get(id).map(|b| (id, b)))
            else {
                continue;
            };
            let near = lots_in_range(&lots, b.front);
            let savings = p.household_money(h).unwrap_or(Money::ZERO);
            let reason = if near.is_empty() {
                if lots_in_range(&unconnected, b.front).is_empty() {
                    CarlessReason::NoLotInRange
                } else {
                    CarlessReason::LotNotOnRoad
                }
            } else {
                let affords = |(_, c, _): &(i128, TilePos, u32)| self.affords_lot(*c, savings);
                let open: Vec<_> = near
                    .iter()
                    .filter(|(_, c, spaces)| {
                        let mut lot = self.trips.shared_lot(*c);
                        lot.rented = rented.get(c).copied().unwrap_or(0);
                        lot.has_room(*spaces)
                    })
                    .copied()
                    .collect();
                if open.iter().any(affords) {
                    CarlessReason::Waiting
                } else if open.is_empty() && near.iter().any(affords) {
                    CarlessReason::Full
                } else {
                    CarlessReason::FeeTooHigh
                }
            };
            out.push(Carless {
                household: h,
                home,
                front: b.front,
                reason,
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::car_place::testing::set_home_spaces_limit;
    use crate::car_place::{CarPlace, fee_cap};
    use crate::clock::TICKS_PER_DAY;
    use crate::command::{Command, ServiceKind, ZoneKind};
    use crate::world::ApplyOutcome;
    use crate::world::people::tests::city;

    /// 家のある、車を持つ世帯の数。
    fn housed(w: &World) -> usize {
        let p = w.population();
        p.household_ids()
            .filter(|h| w.owns_car(*h))
            .filter(|h| {
                p.home(*h)
                    .flatten()
                    .is_some_and(|b| w.buildings().get(b).is_some())
            })
            .count()
    }

    fn run(w: &mut World, ticks: u64) {
        for _ in 0..ticks {
            w.step();
        }
    }

    fn renters(w: &World) -> usize {
        w.car_places()
            .rented_counts()
            .values()
            .map(|n| *n as usize)
            .sum()
    }

    fn count(carless: &[Carless], reason: CarlessReason) -> usize {
        carless.iter().filter(|c| c.reason == reason).count()
    }

    /// 自宅の枠がなく共同の駐車場もない街では、家のある、車を持つ世帯がすべて、範囲に駐車場がない理由で車を持てない。
    /// 駐車場を置いて借りる世帯が出ても、車を持てない世帯と枠を持つ世帯で、家のある、車を持つ世帯が過不足なく分かれる。
    /// 満車になれば、範囲の中の世帯は満車、外の世帯は範囲に駐車場がない理由になる。読み取りは状態を変えない。
    #[test]
    fn carless_households_are_found_with_their_reasons() {
        set_home_spaces_limit(Some(0));
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run(&mut w, TICKS_PER_DAY);
        let carless = w.carless_households();
        let total = housed(&w);
        assert!(total > 12, "世帯が足りない: {total}");
        assert_eq!(carless.len(), total);
        assert_eq!(count(&carless, CarlessReason::NoLotInRange), total);
        assert!(carless.windows(2).all(|p| p[0].household < p[1].household));
        let p = w.population();
        assert!(
            carless
                .iter()
                .all(|c| p.home(c.household).flatten() == Some(c.home))
        );

        let command = Command::PlaceBuilding {
            kind: ServiceKind::ParkingLot,
            at: TilePos::new(-20, 9),
            rotation: 2,
        };
        assert_eq!(w.apply(&command), ApplyOutcome::Applied);
        let lot = *w.facilities().last().unwrap();
        let hash = w.state_hash();
        let after = w.carless_households();
        assert_eq!(w.state_hash(), hash, "読み取りが状態を変えた");
        // 駐車場の下の建物は取り壊されるので、家をなくした世帯は数えない
        assert!(after.len() < total);
        assert_eq!(renters(&w), 12, "枠がすべて借りられていない");
        assert_eq!(
            after.len() + renters(&w),
            housed(&w),
            "世帯の分かれ方が合わない"
        );
        // 範囲の中の世帯は満車、外の世帯は範囲に駐車場がない
        let within = |c: &Carless| {
            let (dx, dy) = (c.front.x - lot.front.x, c.front.y - lot.front.y);
            dx * dx + dy * dy <= 32 * 32
        };
        assert!(
            after.iter().any(within) && after.iter().any(|c| !within(c)),
            "範囲の内と外の世帯がそろっていない"
        );
        for c in &after {
            let want = if within(c) {
                CarlessReason::Full
            } else {
                CarlessReason::NoLotInRange
            };
            assert_eq!(c.reason, want, "{c:?}");
        }

        // 借りていた世帯が出て枠が空くと、次の決め直しまでは、範囲の中の世帯は借りるのを待っている
        let renter = w
            .car_places()
            .iter()
            .map(|(h, _)| h)
            .next()
            .expect("借りた世帯がいない");
        w.car_places.remove(renter);
        w.sync_rented();
        let waiting = w.carless_households();
        assert_eq!(count(&waiting, CarlessReason::Full), 0);
        assert!(count(&waiting, CarlessReason::Waiting) > 0);
        for c in &waiting {
            let want = if within(c) {
                CarlessReason::Waiting
            } else {
                CarlessReason::NoLotInRange
            };
            assert_eq!(c.reason, want, "{c:?}");
        }
        // 日が進むと、空いた枠は借りる世帯に埋まる
        run(&mut w, TICKS_PER_DAY);
        assert_eq!(renters(&w), 12);
        assert_eq!(count(&w.carless_households(), CarlessReason::Waiting), 0);
        set_home_spaces_limit(None);
    }

    /// 料金の収入は、借りられた枠の数 × 料金である。料金を上限より高くすると、すぐには枠を返さないが、
    /// 範囲の中の車を持てない世帯の理由は「料金が上限を超える」になる。1 日 1 回の見直しで、借りていた世帯も枠を返す。
    /// 料金を下げれば、次の見直しでまた借りる。
    #[test]
    fn a_fee_over_the_cap_makes_households_give_up_their_places() {
        set_home_spaces_limit(Some(0));
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run(&mut w, TICKS_PER_DAY);
        let command = Command::PlaceBuilding {
            kind: ServiceKind::ParkingLot,
            at: TilePos::new(-20, 9),
            rotation: 2,
        };
        assert_eq!(w.apply(&command), ApplyOutcome::Applied);
        let lot = *w.facilities().last().unwrap();
        let within = |c: &Carless| {
            let (dx, dy) = (c.front.x - lot.front.x, c.front.y - lot.front.y);
            dx * dx + dy * dy <= 32 * 32
        };
        assert_eq!(renters(&w), 12);
        let fee = i64::from(crate::world::INITIAL_PARKING_FEE);
        assert_eq!(w.finances().parking_fees, Money(12 * fee));
        assert_eq!(count(&w.carless_households(), CarlessReason::FeeTooHigh), 0);

        let max = crate::command::MAX_PARKING_FEE;
        assert_eq!(
            w.apply(&Command::SetParkingFee { fee: max }),
            ApplyOutcome::Applied
        );
        // 範囲の上限の料金を払えるのは、蓄えが SAVINGS_FOR_FULL_BONUS に届いた世帯だけである。借りている世帯は、まだ誰も届いていない
        assert_eq!(renters(&w), 12, "見直しを待たずに枠を返した");
        // 上限を超えた世帯は、枠を返すまでも料金を払わない
        assert_eq!(w.finances().parking_fees, Money::ZERO);
        let over = w.carless_households();
        assert!(over.iter().any(within));
        for c in over.iter().filter(|c| within(c)) {
            let savings = w.population().household_money(c.household).unwrap();
            let affords = fee_cap(savings) >= i64::from(max);
            assert_eq!(c.reason != CarlessReason::FeeTooHigh, affords, "{c:?}");
        }
        run(&mut w, TICKS_PER_DAY);
        // 見直しのあとも借りているのは、蓄えが増えて料金を払えるようになった世帯だけである
        let rich = renters(&w);
        assert!(rich < 12, "見直しで枠を返していない");
        for h in w.population().household_ids() {
            if matches!(w.car_places.get(h), Some(CarPlace::Shared(_))) {
                let savings = w.population().household_money(h).unwrap();
                assert!(fee_cap(savings) >= i64::from(max), "{savings:?}");
            }
        }
        let paid = i64::try_from(rich).unwrap() * i64::from(max);
        assert_eq!(w.finances().parking_fees, Money(paid));
        let gave_up = w.carless_households();
        assert!(count(&gave_up, CarlessReason::FeeTooHigh) > 12);

        assert_eq!(
            w.apply(&Command::SetParkingFee { fee: 0 }),
            ApplyOutcome::Applied
        );
        run(&mut w, TICKS_PER_DAY);
        assert_eq!(renters(&w), 12);
        assert_eq!(w.finances().parking_fees, Money::ZERO);
        assert_eq!(count(&w.carless_households(), CarlessReason::FeeTooHigh), 0);
        set_home_spaces_limit(None);
    }

    /// 見直しの直後に料金を上限より上げ、次の見直しの直前に戻しても、そのあいだは枠を返していない世帯の分の
    /// 料金が収入に入らない。料金を戻した時点で、借りている世帯の分がまた入る。
    #[test]
    fn households_over_the_cap_pay_no_fee_until_they_give_up_their_places() {
        use crate::world::people::SHARED_LOT_REVIEW_TICK;
        set_home_spaces_limit(Some(0));
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run(&mut w, TICKS_PER_DAY);
        let command = Command::PlaceBuilding {
            kind: ServiceKind::ParkingLot,
            at: TilePos::new(-20, 9),
            rotation: 2,
        };
        assert_eq!(w.apply(&command), ApplyOutcome::Applied);
        while w.tick().0 % TICKS_PER_DAY != SHARED_LOT_REVIEW_TICK + 5 {
            w.step();
        }
        let rented = renters(&w);
        assert_eq!(rented, 12);
        let fee = i64::from(crate::world::INITIAL_PARKING_FEE);
        assert_eq!(w.finances().parking_fees, Money(12 * fee));

        let max = crate::command::MAX_PARKING_FEE;
        assert_eq!(
            w.apply(&Command::SetParkingFee { fee: max }),
            ApplyOutcome::Applied
        );
        while w.tick().0 % TICKS_PER_DAY != SHARED_LOT_REVIEW_TICK - 5 {
            w.step();
            assert_eq!(w.finances().parking_fees, Money::ZERO);
        }
        assert_eq!(renters(&w), rented, "見直しの前に枠を返した");
        assert_eq!(
            w.apply(&Command::SetParkingFee {
                fee: crate::world::INITIAL_PARKING_FEE
            }),
            ApplyOutcome::Applied
        );
        assert_eq!(w.finances().parking_fees, Money(12 * fee));
        set_home_spaces_limit(None);
    }

    /// 前の道路が消えて道路に面さなくなった駐車場は、貸さないので世帯は車を持てないが、
    /// 範囲の中にあるので理由は「範囲に駐車場がない」ではなく「道路に面していない」になる。範囲の外の世帯は今までどおりである。
    /// 道路を引き直すと、駐車場を借りる世帯が出て、理由は満車か待ちに戻る。
    #[test]
    fn a_lot_cut_off_from_the_road_is_told_apart_from_no_lot() {
        set_home_spaces_limit(Some(0));
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run(&mut w, TICKS_PER_DAY);
        let place = Command::PlaceBuilding {
            kind: ServiceKind::ParkingLot,
            at: TilePos::new(-20, 9),
            rotation: 2,
        };
        assert_eq!(w.apply(&place), ApplyOutcome::Applied);
        let corner = w.facilities().last().unwrap().area.min;
        let lot_of = |w: &World| {
            *w.facilities()
                .iter()
                .find(|f| f.area.min == corner)
                .unwrap()
        };
        assert!(lot_of(&w).entrance.is_some());
        let (a, b) = (TilePos::new(-30, 10), TilePos::new(-10, 10));
        let cut = Command::Bulldoze {
            area: crate::tile::TileRect::from_corners(a, b),
        };
        assert_eq!(w.apply(&cut), ApplyOutcome::Applied);
        let lot = lot_of(&w);
        assert!(lot.entrance.is_none(), "駐車場の入口が残っている");
        // 取り壊しと違い、道路が消えても借りていた世帯の枠は残る。新しく借りる世帯は出ない
        let kept = renters(&w);
        run(&mut w, TICKS_PER_DAY);
        assert_eq!(renters(&w), kept, "道路に面さない駐車場を新しく借りた");
        let hash = w.state_hash();
        let carless = w.carless_households();
        assert_eq!(w.state_hash(), hash, "読み取りが状態を変えた");
        assert_eq!(carless.len() + renters(&w), housed(&w));
        let within = |c: &Carless| {
            let (dx, dy) = (c.front.x - lot.front.x, c.front.y - lot.front.y);
            dx * dx + dy * dy <= 32 * 32
        };
        assert!(
            carless.iter().any(within) && carless.iter().any(|c| !within(c)),
            "範囲の内と外の世帯がそろっていない"
        );
        for c in &carless {
            let want = if within(c) {
                CarlessReason::LotNotOnRoad
            } else {
                CarlessReason::NoLotInRange
            };
            assert_eq!(c.reason, want, "{c:?}");
        }

        // 道路を引き直すと入口が戻り、範囲の中の世帯は借りるか、満車か待ちになる
        let road = Command::BuildRoad {
            from: a,
            to: b,
            kind: crate::command::RoadKind::Small,
        };
        assert_eq!(w.apply(&road), ApplyOutcome::Applied);
        assert!(lot_of(&w).entrance.is_some(), "入口が戻らない");
        run(&mut w, TICKS_PER_DAY);
        assert!(renters(&w) > kept, "引き直しても借りる世帯が増えない");
        let back = w.carless_households();
        assert_eq!(count(&back, CarlessReason::LotNotOnRoad), 0);
        assert!(
            back.iter()
                .filter(|c| within(c))
                .all(|c| matches!(c.reason, CarlessReason::Full | CarlessReason::Waiting)),
            "範囲の中の理由が満車か待ちに戻っていない"
        );
        set_home_spaces_limit(None);
    }

    fn at(x: i64, y: i64, reason: CarlessReason) -> Carless {
        Carless {
            household: crate::id::HouseholdId {
                index: 0,
                generation: 0,
            },
            home: crate::id::BuildingId {
                index: 0,
                generation: 0,
            },
            front: TilePos::new(x, y),
            reason,
        }
    }

    #[test]
    fn areas_count_per_eight_by_eight_cell_and_rank_by_count() {
        use CarlessReason::{Full, NoLotInRange};
        let carless = [
            at(0, 0, NoLotInRange),
            at(7, 7, Full),
            at(8, 0, Full),
            at(-1, -1, NoLotInRange),
            at(-8, -8, NoLotInRange),
            at(-9, -9, NoLotInRange),
            at(3, 3, NoLotInRange),
        ];
        let areas = carless_areas(&carless, 10);
        // 区切りの境は負の座標でも 8 の倍数で、(-1, -1) と (-8, -8) は同じ区切りに入る
        let cells: Vec<_> = areas
            .iter()
            .map(|a| (a.min.x, a.min.y, a.households))
            .collect();
        assert_eq!(cells, [(0, 0, 3), (-8, -8, 2), (-16, -16, 1), (8, 0, 1)]);
        assert_eq!(areas[0].by_reason, [2, 1, 0, 0, 0]);
        assert_eq!(areas[0].center(), TilePos::new(4, 4));
        assert_eq!(carless_areas(&carless, 2).len(), 2);
        assert!(carless_areas(&[], 10).is_empty());
    }

    /// 自宅の枠を持たない、家のある住民ごとの、借りているかと駐車場の点数。点数はいまの状態から求める。
    fn parking_scores(w: &World) -> BTreeMap<crate::id::CitizenId, (bool, u8)> {
        let ctx = crate::happiness::CitizenContext {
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
        let p = w.population();
        p.citizen_ids()
            .filter_map(|id| {
                let row = p.citizen(id)?;
                w.buildings().get(p.home(row.household).flatten()?)?;
                let renting = match w.car_places().get(row.household) {
                    Some(crate::car_place::CarPlace::Shared(_)) => true,
                    None => false,
                    Some(crate::car_place::CarPlace::Home) => return None,
                };
                let score = crate::happiness::parts_of(&ctx, &row).parking;
                Some((id, (renting, score)))
            })
            .collect()
    }

    /// 車を持てない世帯の住民は駐車場の点が 30 で、共同の駐車場を借りると上がる。料金を初期値の 10 から 0 に
    /// 下げると、借りている住民の点が上がる。20 に上げると、どの住民の点も 10 のときより上がらず、少なくとも
    /// 1 人は下がる（蓄えのない世帯は 10 ですでに下げ幅が最大なので、10 と 20 で同じ点になる）。0 から 20 に
    /// 上げると、どの住民の点も下がる。
    #[test]
    fn the_parking_score_follows_the_place_and_the_fee() {
        use crate::happiness::PARKING_CARLESS;
        set_home_spaces_limit(Some(0));
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run(&mut w, TICKS_PER_DAY);
        let before = parking_scores(&w);
        assert!(!before.is_empty());
        // 枠のない世帯の点は、車を持つ世帯なら 30、車を持たない世帯なら満点である
        let without_place = |w: &World, id: crate::id::CitizenId| {
            if w.owns_car(w.population().citizen(id).unwrap().household) {
                PARKING_CARLESS
            } else {
                crate::citizens::HAPPINESS_MAX
            }
        };
        assert!(
            before
                .iter()
                .all(|(id, (r, s))| !r && *s == without_place(&w, *id))
        );
        for owns in [PARKING_CARLESS, crate::citizens::HAPPINESS_MAX] {
            assert!(
                before.values().any(|(_, s)| *s == owns),
                "点が {owns} の住民がいない"
            );
        }

        let command = Command::PlaceBuilding {
            kind: ServiceKind::ParkingLot,
            at: TilePos::new(-20, 9),
            rotation: 2,
        };
        assert_eq!(w.apply(&command), ApplyOutcome::Applied);
        let rented = parking_scores(&w);
        let renting: Vec<u8> = rented
            .values()
            .filter(|(r, _)| *r)
            .map(|(_, s)| *s)
            .collect();
        assert!(!renting.is_empty(), "借りた世帯の住民がいない");
        assert!(
            renting.iter().all(|s| *s > PARKING_CARLESS && *s <= 100),
            "{renting:?}"
        );
        assert!(
            rented
                .iter()
                .filter(|(_, (r, _))| !r)
                .all(|(id, (_, s))| *s == without_place(&w, *id)),
            "枠のない住民の点が違う"
        );

        // 料金 0 なら高さで下げないので、借りている住民の点は初期値の料金のときより上がる
        assert_eq!(
            w.apply(&Command::SetParkingFee { fee: 0 }),
            ApplyOutcome::Applied
        );
        let free = parking_scores(&w);
        for (id, (r, was)) in rented.iter().filter(|(_, (r, _))| *r) {
            let (still, now) = free[id];
            assert!(still && *r);
            assert!(
                now > *was,
                "料金を 0 にしても {id:?} の点が {was} から {now}"
            );
        }

        // 料金を上げても見直しまでは枠を返さないので、同じ住民が借りたまま点だけが下がる
        assert_eq!(
            w.apply(&Command::SetParkingFee { fee: 20 }),
            ApplyOutcome::Applied
        );
        let raised = parking_scores(&w);
        for (id, (r, was)) in free.iter().filter(|(_, (r, _))| *r) {
            let (still, now) = raised[id];
            assert!(still && *r);
            assert!(now < *was, "料金を上げても {id:?} の点が {was} から {now}");
        }
        // 初期値の 10 から 20 に上げても、点の上がる住民はおらず、下がる住民がいる
        let mut lowered = 0;
        for (id, (_, was)) in rented.iter().filter(|(_, (r, _))| *r) {
            let (_, now) = raised[id];
            assert!(
                now <= *was,
                "料金を 10 から 20 に上げて {id:?} の点が {was} から {now}"
            );
            if now < *was {
                lowered += 1;
            }
        }
        assert!(
            lowered > 0,
            "料金を 10 から 20 に上げても、点の下がる住民がいない"
        );
        set_home_spaces_limit(None);
    }

    /// 越してくる人が見込む駐車場の点は、家のある世帯の点の世帯ごとの平均である。家のある世帯がいなければ満点で、
    /// 車を持つ世帯がみな車を持てなければ下がり（車を持たない世帯は満点のままである）、共同の駐車場を置くと上がる。見込みの幸福度は、この点と税率、通勤と環境の
    /// 見込みから決まる。
    #[test]
    fn newcomers_expect_the_parking_of_the_households_in_town() {
        use crate::happiness::PARKING_CARLESS;
        set_home_spaces_limit(Some(0));
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        assert_eq!(w.newcomer_parking(), 100, "世帯のいない街で満点でない");
        let empty = w.newcomer_happiness();
        run(&mut w, TICKS_PER_DAY);
        assert!(housed(&w) > 0);
        let before = w.newcomer_parking();
        assert!(before > PARKING_CARLESS && before < 70, "{before}");
        let carless = w.newcomer_happiness();
        assert!(carless < empty, "{carless} は {empty} より低くない");

        let command = Command::PlaceBuilding {
            kind: ServiceKind::ParkingLot,
            at: TilePos::new(-20, 9),
            rotation: 2,
        };
        assert_eq!(w.apply(&command), ApplyOutcome::Applied);
        assert!(renters(&w) > 0);
        // 世帯ごとに、住民の点（世帯の全員が同じ）を 1 つずつ数えて平均する
        let scores = parking_scores(&w);
        let p = w.population();
        let mut by_household: BTreeMap<crate::id::HouseholdId, u64> = BTreeMap::new();
        for (id, (_, score)) in &scores {
            let h = p.citizen(*id).unwrap().household;
            let was = by_household.insert(h, u64::from(*score));
            assert!(
                was.is_none_or(|v| v == u64::from(*score)),
                "世帯の中で点が違う"
            );
        }
        let want = by_household.values().sum::<u64>() / by_household.len() as u64;
        assert_eq!(u64::from(w.newcomer_parking()), want);
        assert!(w.newcomer_parking() > before);
        // 見込みの幸福度は 12 点で 1 点しか動かないので、少し借りただけでは同じこともある
        let tax = w.tax_permille[ZoneKind::Residential.index()];
        let with = |parking| {
            crate::happiness::newcomer_happiness(
                tax,
                w.newcomer_savings(),
                w.newcomer_commute(),
                parking,
                w.newcomer_environment(),
                w.newcomer_public(),
                w.newcomer_rent(),
            )
        };
        assert_eq!(w.newcomer_happiness(), with(w.newcomer_parking()));
        // 駐車場を置いて消えた家の分だけ蓄えなどの平均も動くので、駐車場の点だけを変えて比べる
        assert!(w.newcomer_happiness() >= with(before));
        set_home_spaces_limit(None);
    }
}
