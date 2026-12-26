//! 子どもの通学と、送り迎えの車。
//!
//! 朝は家から学校へ、昼すぎは学校から家へ向かう。学校は、教育の受け持ち（[`crate::public_service::allot`]）で
//! その家をいちばん近くから受け持つ所である。家が遠く、世帯が車を持つ子どもの一部は、家の人が車で送り迎えする。
//! 車は学校の前の路肩に短く停まり（[`crate::movement::curb`]）、子どもを降ろすか乗せて家へ帰る。ほかの子どもは歩く。
//! 粗い計算では、歩く人はほかの移動に影響せず、目で追える速さでもないので、歩く子どもの移動は作らない。
//!
//! 走らせるのは移動だけで、住民の予定や居場所は変えない。送り迎えの車は、世帯の停めてある車とは別に、家の前から現れて
//! 家の前で消える。短い用事なので、駐車場の枠は空けない。

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use super::World;
use super::economy::TICKS_PER_HOUR;
use crate::clock::TICKS_PER_DAY;
use crate::id::{BuildingId, HouseholdId, TripId};
use crate::movement::curb::{CurbUser, LeaveCurb, curb_spot, may_stop};
use crate::movement::{SidewalkPos, building_spot, facility_spot};
use crate::network::TILE_MM;
use crate::public_service::PublicService;
use crate::rng::{RngPurpose, rng};
use crate::service::Facility;
use crate::state_hash::{StateHash, StateHasher};
use crate::tile::TilePos;
use crate::units::Tick;

/// 学校に通う年齢の範囲（歳）。
pub const SCHOOL_AGES: core::ops::RangeInclusive<u8> = 6..=17;

/// 登校の移動を決める時刻（時）。このあとの 1 時間に散らして家を出る。
const TO_SCHOOL_HOUR: u64 = 7;

/// 下校の移動を決める時刻（時）。
const TO_HOME_HOUR: u64 = 15;

/// 学校までの道のりがこのマス数より遠い家では、車で送り迎えすることがある。
const FAR_TILES: u64 = 64;

/// 遠い家で車を持つ世帯のうち、この数に 1 つが車で送り迎えする。ほかの子どもは歩く。
const DRIVEN_ONE_IN: u32 = 8;

/// 同時に走れる送り迎えの車の数。朝の通勤の車に重なるので、少なく抑える。
pub const MAX_CARS: usize = 30;

/// 路肩に停まる時間（tick）。1 分から 2 分である。
const STOP_MIN: u64 = 5;
const STOP_SPREAD: u32 = 6;

/// 車線に空きがないか、学校の前が空いたかを確かめ直す間隔（tick）。
const RETRY_TICKS: u64 = 5;

/// 停まる時間が過ぎてから、車線の空きを待つ長さの上限（tick）。過ぎた車は消す。宅配の車と同じ長さである。
const GIVE_UP_TICKS: u64 = 300;

/// 学校の前が空くのを家で待つ長さの上限（tick）。過ぎたら、子どもは歩く。
const WAIT_TICKS: u64 = 150;

/// 学校の前で車が並ぶ所。正面から左右へずらすマス数である。
const SLOT_TILES: [i64; 7] = [0, 1, -1, 2, -2, 3, -3];

/// これから始まる 1 件の移動。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outing {
    home: BuildingId,
    /// 学校の敷地の角のマス。
    school: TilePos,
    /// 登校か。
    to_school: bool,
    /// 車で送り迎えするか。
    driven: bool,
    /// はじめに決めた、家を出る時刻。
    planned: Tick,
}

impl StateHash for Outing {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.home);
        h.write(&self.school);
        h.write(&self.to_school);
        h.write(&self.driven);
        h.write(&self.planned);
    }
}

/// 送り迎えの車 1 台。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Ride {
    home: BuildingId,
    /// 学校の前の、停まる位置。
    slot: SidewalkPos,
    /// 家へ帰っているか。
    returning: bool,
}

impl StateHash for Ride {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.home);
        h.write(&self.slot);
        h.write(&self.returning);
    }
}

/// 通学の、これから始まる移動と、走っている送り迎えの車。歩く子どもは、移動だけを作って覚えない。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct SchoolRun {
    /// 出発の時刻の順に並ぶ。同じ時刻の移動は、決めた順の番号で分ける。
    waiting: BTreeMap<(Tick, u32), Outing>,
    cars: BTreeMap<TripId, Ride>,
}

impl StateHash for SchoolRun {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.waiting);
        h.write(&self.cars);
    }
}

impl SchoolRun {
    pub(super) fn is_empty(&self) -> bool {
        self.waiting.is_empty() && self.cars.is_empty()
    }
}

/// 送り迎えの車の台数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SchoolCarCounts {
    pub driving: u64,
    /// 学校の前の路肩に停まっている台数。
    pub stopped: u64,
}

impl World {
    /// 送り迎えから家へ帰る車と、その家。
    pub(super) fn school_cars_going_home(&self) -> impl Iterator<Item = (TripId, BuildingId)> + '_ {
        let cars = self.school_run.cars.iter();
        cars.filter(|(_, r)| r.returning).map(|(t, r)| (*t, r.home))
    }

    /// 送り迎えの車の台数。状態は変えない。
    pub fn school_cars(&self) -> SchoolCarCounts {
        let stopped = self
            .trips
            .curb_stops()
            .filter(|(_, s)| s.user == CurbUser::School)
            .count() as u64;
        SchoolCarCounts {
            driving: self.school_run.cars.len() as u64 - stopped,
            stopped,
        }
    }

    /// 走っているか停まっている、送り迎えの車の移動。ID の順に並ぶ。
    pub(super) fn school_car_trips(&self) -> impl Iterator<Item = TripId> + '_ {
        self.school_run.cars.keys().copied()
    }

    /// 1 tick ぶんの通学の処理。朝と昼すぎに移動を決め、時刻の来た移動を始め、用の済んだ車を路肩から出す。
    pub(super) fn update_school_run(&mut self) {
        let in_day = self.tick.0 % TICKS_PER_DAY;
        for (hour, to_school) in [(TO_SCHOOL_HOUR, true), (TO_HOME_HOUR, false)] {
            if in_day == hour * TICKS_PER_HOUR {
                self.plan_school(to_school);
            }
        }
        self.start_outings();
        self.leave_school();
    }

    /// これからの 1 時間に始まる通学の移動を決める。
    fn plan_school(&mut self, to_school: bool) {
        let near = self.nearest_sites(PublicService::Education);
        if near.is_empty() {
            return;
        }
        let spread = u32::try_from(TICKS_PER_HOUR).expect("1 時間があふれた");
        let mut n = 0;
        for h in self.population.household_ids().collect::<Vec<_>>() {
            let Some(home) = self.population.home(h).flatten() else {
                continue;
            };
            let Ok(k) = near.binary_search_by_key(&home, |s| s.home) else {
                continue;
            };
            let pupils = self.pupils(h);
            if pupils == 0 {
                continue;
            }
            let site = near[k];
            let far = site.distance > FAR_TILES * TILE_MM.unsigned_abs();
            // 送り迎えするかは世帯ごとに決まり、日によって変わらない。
            let mut fixed = rng(self.seed, RngPurpose::School, u64::from(h.index), Tick(0));
            let driven = far && self.owns_car(h) && fixed.below(DRIVEN_ONE_IN) == 0;
            let mut r = rng(self.seed, RngPurpose::School, u64::from(h.index), self.tick);
            // 兄弟は 1 台の車に乗る。
            for _ in 0..if driven { 1 } else { pupils } {
                let planned = self.tick + u64::from(r.below(spread));
                let outing = Outing {
                    home,
                    school: self.facilities[site.site].area.min,
                    to_school,
                    driven,
                    planned,
                };
                self.school_run.waiting.insert((planned, n), outing);
                n += 1;
            }
        }
    }

    /// 世帯の、学校に通う年齢の人の数。
    fn pupils(&self, h: HouseholdId) -> usize {
        let p = &self.population;
        let ages = p.members(h).unwrap_or_default().iter();
        ages.filter(|id| {
            p.citizen(**id)
                .is_some_and(|c| SCHOOL_AGES.contains(&c.age))
        })
        .count()
    }

    /// 時刻の来た移動を始める。学校の前が空いていない車は、少し待つ。
    fn start_outings(&mut self) {
        let mut due = Vec::new();
        while let Some(e) = self.school_run.waiting.first_entry()
            && e.key().0 <= self.tick
        {
            due.push((e.key().1, e.remove()));
        }
        if due.is_empty() {
            return;
        }
        let mut taken: BTreeSet<(TilePos, u32)> = self
            .school_run
            .cars
            .values()
            .filter(|c| !c.returning)
            .map(|c| place(c.slot))
            .collect();
        let mut walks = Vec::new();
        let mut rides = Vec::new();
        // 学校の正面の位置ごとに、停まれる所を 1 度だけ求める。
        let mut slots_of: BTreeMap<(TilePos, u32), Vec<SidewalkPos>> = BTreeMap::new();
        let walkers = !self.trips.is_coarse();
        for (n, o) in due {
            if !o.driven && !walkers {
                continue;
            }
            let Some((home, school)) = self.outing_ends(&o) else {
                continue;
            };
            if o.driven {
                let slots = slots_of
                    .entry(place(school))
                    .or_insert_with(|| self.school_slots(school));
                let free = slots.iter().find(|s| !taken.contains(&place(**s)));
                let room = self.school_run.cars.len() + rides.len() < MAX_CARS;
                if let Some(slot) = free.filter(|_| room) {
                    taken.insert(place(*slot));
                    rides.push((home, *slot, o.home));
                    continue;
                }
                if !slots.is_empty() && self.tick.0 < o.planned.0 + WAIT_TICKS {
                    let again = self.tick + RETRY_TICKS;
                    self.school_run.waiting.insert((again, n), o);
                    continue;
                }
            }
            walks.push(if o.to_school {
                (home, school)
            } else {
                (school, home)
            });
        }
        let (net, router) = (&self.network, &mut self.router.router);
        if walkers {
            self.trips.spawn_many(net, router, &walks, self.tick);
        }
        let drives: Vec<_> = rides.iter().map(|(from, to, _)| (*from, *to)).collect();
        let trips = self
            .trips
            .spawn_school_cars(net, router, &drives, self.tick);
        for ((_, slot, home), trip) in rides.into_iter().zip(trips) {
            if let Some(t) = trip {
                let ride = Ride {
                    home,
                    slot,
                    returning: false,
                };
                self.school_run.cars.insert(t, ride);
            }
        }
    }

    /// 移動の、家の側と学校の側の位置。どちらかが消えたか、道路に面していなければ `None`。
    fn outing_ends(&self, o: &Outing) -> Option<(SidewalkPos, SidewalkPos)> {
        let home = self.home_spot(o.home)?;
        let school = self
            .facilities
            .iter()
            .find(|f: &&Facility| f.area.min == o.school && f.kind.is_school())?;
        Some((home, facility_spot(&self.network, school)?))
    }

    fn home_spot(&self, home: BuildingId) -> Option<SidewalkPos> {
        building_spot(&self.network, self.buildings.get(home)?)
    }

    /// 学校の前の、車が並んで停まれる位置。正面に近い順に並ぶ。
    fn school_slots(&self, door: SidewalkPos) -> Vec<SidewalkPos> {
        let mut out: Vec<SidewalkPos> = Vec::new();
        for k in SLOT_TILES {
            let moved = SidewalkPos {
                tile: TilePos::new(
                    door.tile.x + k * i64::from(door.step.0),
                    door.tile.y + k * i64::from(door.step.1),
                ),
                ..door
            };
            if let Some(at) = curb_spot(&self.network, moved)
                && self.clear_of_crossings(at)
                && !out.iter().any(|o| place(*o) == place(at))
            {
                out.push(at);
            }
        }
        out
    }

    /// 停まる時間が過ぎた車を、家へ走らせる。家のなくなった車と、長く出られない車は消す。
    fn leave_school(&mut self) {
        let ready: Vec<_> = self
            .trips
            .curb_stops()
            .filter(|(_, s)| s.user == CurbUser::School)
            .filter_map(|(id, s)| {
                let key = (1 << 32) | u64::from(id.index);
                let mut r = rng(self.seed, RngPurpose::School, key, s.since);
                let stay = STOP_MIN + u64::from(r.below(STOP_SPREAD));
                let over = self.tick.0.saturating_sub(s.since.0).checked_sub(stay)?;
                over.is_multiple_of(RETRY_TICKS).then_some((id, s.at, over))
            })
            .collect();
        for (id, here, over) in ready {
            let safe = may_stop(&self.network, here) && self.clear_of_crossings(here);
            let home = self.home_spot(self.school_run.cars[&id].home);
            let left = match home.filter(|_| safe && over <= GIVE_UP_TICKS) {
                Some(to) => {
                    let router = &mut self.router.router;
                    self.trips
                        .leave_curb(&self.network, router, id, (to, false), self.tick)
                }
                None => LeaveCurb::NoRoute,
            };
            match left {
                LeaveCurb::Left => {
                    let ride = self.school_run.cars.get_mut(&id).expect("車の行がない");
                    ride.returning = true;
                }
                LeaveCurb::Blocked => {}
                LeaveCurb::NoRoute => {
                    self.trips.drop_curb(id);
                    self.school_run.cars.remove(&id);
                }
            }
        }
    }

    /// 移動 `trip` が送り迎えの車なら、覚えていた分を消して `true` を返す。
    pub(super) fn end_school_car(&mut self, trip: TripId) -> bool {
        self.school_run.cars.remove(&trip).is_some()
    }
}

/// 停まる所を見分ける値。通りの向きによらない。
fn place(at: SidewalkPos) -> (TilePos, u32) {
    (at.tile, at.along.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Command, ServiceKind, SimSpeed, ZoneKind};
    use crate::movement::VehicleKind;
    use crate::tile::TileRect;
    use crate::world::ApplyOutcome;
    use crate::world::people::tests::{city, run_days};

    const SCHOOL: TilePos = TilePos { x: -59, y: -24 };

    /// 2 日育て、通りの端に学校を置いた街。通りの東の家は、学校から遠い。
    fn town(speed: SimSpeed) -> World {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        w.apply(&Command::SetSimSpeed { speed });
        run_days(&mut w, 2);
        let placed = w.apply(&Command::PlaceBuilding {
            kind: ServiceKind::LargeSchool,
            at: SCHOOL,
            rotation: 3,
        });
        assert_eq!(placed, ApplyOutcome::Applied);
        w
    }

    fn hour(w: &World) -> u64 {
        w.tick().0 % TICKS_PER_DAY / TICKS_PER_HOUR
    }

    /// 学校の前に停まっている車。
    fn stopped(w: &World) -> Vec<(TripId, SidewalkPos)> {
        w.trips()
            .curb_stops()
            .filter(|(_, s)| s.user == CurbUser::School)
            .map(|(id, s)| (id, s.at))
            .collect()
    }

    fn reopens(w: &World) -> bool {
        World::from_snapshot(&w.to_snapshot()).expect("読み戻せない") == *w
    }

    #[test]
    fn a_town_without_a_school_has_no_school_run() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        for _ in 0..2 * TICKS_PER_DAY {
            w.step();
            assert!(w.school_run.is_empty());
        }
    }

    /// 朝と昼すぎに、車が学校の前に短く停まって家へ帰る。1 か所に 2 台は停まらず、ふつうの車として描く。
    #[test]
    fn cars_stop_at_the_school_twice_a_day() {
        let mut w = town(SimSpeed::NORMAL);
        let everywhere = TileRect::from_corners(TilePos::new(-500, -500), TilePos::new(500, 500));
        let mut seen: BTreeMap<u64, BTreeSet<TripId>> = BTreeMap::new();
        for _ in 0..TICKS_PER_DAY {
            w.step();
            let stops = stopped(&w);
            if stops.is_empty() {
                continue;
            }
            let places: BTreeSet<_> = stops.iter().map(|(_, at)| at.tile).collect();
            assert_eq!(places.len(), stops.len(), "同じ所に停まっている");
            let movers = w.movers_in(everywhere);
            for (id, at) in stops {
                assert!(at.tile.y.abs_diff(SCHOOL.y) < 24, "{at:?}");
                let m = movers.iter().find(|m| m.id == id).expect("描かれない");
                assert!(m.stopped && m.vehicle == VehicleKind::Car);
                seen.entry(hour(&w) / 12).or_default().insert(id);
            }
        }
        assert_eq!(seen.len(), 2, "朝と昼すぎのどちらかに停まらない：{seen:?}");
        assert!(w.school_run.is_empty(), "夜まで残っている");
    }

    /// 車で送らない子どもは、家と学校のあいだを歩く。
    #[test]
    fn other_pupils_walk() {
        let mut w = town(SimSpeed::NORMAL);
        while hour(&w) != TO_SCHOOL_HOUR || w.school_run.is_empty() {
            w.step();
        }
        let walking = w.school_run.waiting.values().filter(|o| !o.driven);
        let homes: BTreeSet<BuildingId> = walking.map(|o| o.home).collect();
        assert!(homes.len() > 3, "歩く子どもの家 {}", homes.len());
        let school = w
            .facilities()
            .iter()
            .find(|f| f.kind.is_school())
            .and_then(|f| facility_spot(w.network(), f))
            .unwrap();
        let mut arriving = 0;
        for _ in 0..TICKS_PER_HOUR {
            w.step();
            arriving = arriving.max(
                w.trips()
                    .iter()
                    .filter(|(_, t)| t.destination() == school && !t.is_school_car())
                    .count(),
            );
        }
        assert!(arriving > 0, "学校へ歩く子どもがいない");
    }

    /// 送り迎えのさなかに学校を壊しても、車は残らず片づき、書き出した街も読み戻せる。
    #[test]
    fn bulldozing_the_school_leaves_no_car_behind() {
        let mut w = town(SimSpeed::NORMAL);
        while stopped(&w).is_empty() {
            w.step();
        }
        assert!(reopens(&w));
        w.apply(&Command::Bulldoze {
            area: TileRect::from_corners(SCHOOL, SCHOOL),
        });
        assert!(!w.facilities().iter().any(|f| f.kind.is_school()));
        w.step();
        assert!(reopens(&w));
        for _ in 0..4 * TICKS_PER_HOUR {
            w.step();
        }
        assert!(w.school_run.is_empty());
    }

    /// 停まっている車と覚えている車の、片方だけがない街は、開く前に断る。
    #[test]
    fn a_state_whose_car_and_ride_do_not_match_is_refused() {
        let mut w = town(SimSpeed::NORMAL);
        while stopped(&w).is_empty() {
            w.step();
        }
        let id = stopped(&w)[0].0;
        let mut no_ride = w.clone();
        no_ride.school_run.cars.remove(&id);
        w.trips.drop_curb(id);
        for broken in [no_ride, w] {
            assert_eq!(
                World::from_snapshot(&broken.to_snapshot()),
                Err(crate::snapshot::SnapshotError::Inconsistent("送り迎えの車"))
            );
        }
    }

    /// 中速と最高速の粗い計算でも停まって帰り、途中で速さを変えても食い違わない。
    #[test]
    fn the_school_run_survives_switching_speeds() {
        for high in [SimSpeed::new(48).unwrap(), SimSpeed::MAX] {
            let mut w = town(high);
            let mut stops = 0;
            for k in 0..TICKS_PER_DAY {
                w.step();
                stops += stopped(&w).len();
                if k % 100 == 0 && (7..18).contains(&hour(&w)) {
                    let speed = if k % 200 == 0 { SimSpeed::NORMAL } else { high };
                    w.apply(&Command::SetSimSpeed { speed });
                    assert!(reopens(&w));
                }
            }
            assert!(stops > 0, "停まらない");
            assert!(w.school_run.is_empty(), "夜まで残っている");
        }
    }
}
