//! 住民の一生。
//!
//! 住民は、ゲーム内の 1 日に 1 歳ずつ年を取る。誕生日の時刻は住民ごとに散らす。誕生日には次のことが起きる。
//!
//! - [`PARENT_AGES`] の大人の世帯に、子どもが生まれることがある。
//! - 大人になった子どもは、空き家があれば親の家を出て、新しい世帯を作る。同じ時に家を出た 2 人は、
//!   1 つの世帯になることがある。
//! - 働く年齢を過ぎると、仕事をやめる。
//! - [`FRAIL_FROM`] を過ぎると、年とともに亡くなりやすくなる。医療が足りない家では、さらに亡くなりやすい。

use smallvec::SmallVec;

use super::World;
use super::economy::TICKS_PER_HOUR;
use crate::citizens::{MAX_HOUSEHOLD_SIZE, ScheduleState, WORKING_AGES};
use crate::clock::TICKS_PER_DAY;
use crate::command::Density;
use crate::id::{CitizenId, HouseholdId};
use crate::public_service::{PublicService, QUALITY_MAX, shortfall};
use crate::rng::{Pcg32, RngPurpose, mix_words, rng};
use crate::units::Money;

/// 子どもが生まれる世帯の、大人の年齢。
pub const PARENT_AGES: core::ops::RangeInclusive<u8> = 22..=41;
/// [`PARENT_AGES`] の住民 1 人の 1 年に、その世帯に子どもが生まれる見込み（‰）。
const BIRTH_PERMILLE: u32 = 60;
/// 低密度の住宅に住む世帯の、同じ見込み（‰）。子どもを育てやすいので、集合住宅より多い。
const BIRTH_PERMILLE_IN_HOUSES: u32 = 90;

/// 大人になった子どもが、親の家を出る年齢。
const LEAVE_AGES: core::ops::RangeInclusive<u8> = 19..=34;
/// 親の家にいる [`LEAVE_AGES`] の住民が、1 年に家を出る見込み（‰）。
const LEAVE_HOME_PERMILLE: u32 = 250;
/// この年数より年上の人が同じ世帯にいれば、親の家にいるとみなす。
const GENERATION: u8 = 16;
/// 同じ時に家を出た 2 人が、1 つの世帯になる割合（‰）。
const PAIR_PERMILLE: u32 = 700;

/// この年齢を過ぎると、亡くなることがある。
const FRAIL_FROM: u8 = 64;
/// [`FRAIL_FROM`] を 1 年過ぎるごとに、1 年に亡くなる見込みに足す割合（‰）。
const DEATH_PERMILLE_PER_YEAR: u32 = 6;

const HOURS_PER_DAY: u64 = TICKS_PER_DAY / TICKS_PER_HOUR;

/// 街へ越してくる世帯の、住民の年齢。10 世帯に 8 世帯は、若い大人と子どもの世帯にする。
/// 残りはどの年齢の人も同じように来る。
pub(super) fn draw_movers(r: &mut Pcg32, ages: SmallVec<[u8; 4]>) -> SmallVec<[u8; 4]> {
    if !r.chance(8, 10) {
        return ages;
    }
    let first = 20 + r.below(20) as u8;
    ages.iter()
        .enumerate()
        .map(|(i, _)| match i {
            0 => first,
            1 => (first + r.below(9) as u8).saturating_sub(4).max(20),
            _ => r.below(u32::from(first) - 18) as u8,
        })
        .collect()
}

impl World {
    /// この 1 時間に誕生日の来る住民を 1 歳進め、起きることを起こす。1 時間ごとに呼ぶ。
    pub(super) fn update_lives(&mut self) {
        let hour = self.tick.0 / TICKS_PER_HOUR % HOURS_PER_DAY;
        let born_at = |id: CitizenId| {
            let words = [u64::from(id.index), u64::from(id.generation), 0];
            mix_words(self.seed, RngPurpose::Life, &words) % HOURS_PER_DAY
        };
        let birthdays: Vec<CitizenId> = self
            .population
            .citizen_ids()
            .filter(|id| born_at(*id) == hour)
            .collect();
        let mut leaving = Vec::new();
        for id in birthdays {
            // 先に誕生日の来た家族とともに、街を出ていることがある。
            let Some(row) = self.population.citizen(id) else {
                continue;
            };
            let age = row.age.saturating_add(1);
            self.population.set_age(id, age);
            let mut r = rng(self.seed, RngPurpose::Life, u64::from(id.index), self.tick);
            if r.chance(self.death_permille(row.household, age), 1_000) {
                self.bury(id);
                continue;
            }
            if age == *WORKING_AGES.end() + 1 {
                self.retire(id);
            }
            if PARENT_AGES.contains(&age) && r.chance(self.birth_permille(row.household), 1_000) {
                self.bear(row.household);
            }
            if LEAVE_AGES.contains(&age)
                && r.chance(LEAVE_HOME_PERMILLE, 1_000)
                && self.lives_with_parents(id)
            {
                leaving.push(id);
            }
        }
        self.leave_parents(&leaving);
    }

    fn members(&self, h: HouseholdId) -> &[CitizenId] {
        self.population.members(h).unwrap_or_default()
    }

    fn age(&self, id: CitizenId) -> u8 {
        self.population.citizen(id).map_or(0, |r| r.age)
    }

    /// 世帯 `h` に住む `age` 歳の人が、1 年に亡くなる見込み（‰）。
    fn death_permille(&self, h: HouseholdId, age: u8) -> u32 {
        const HEALTH: usize = PublicService::Health.index();
        let home = self.population.home(h).flatten();
        let care = home.and_then(|b| self.buildings.get(b));
        let lack = care.map_or(0, |b| shortfall(self.public.need[HEALTH], b.public[HEALTH]));
        let full = u32::from(QUALITY_MAX);
        let base = u32::from(age.saturating_sub(FRAIL_FROM)) * DEATH_PERMILLE_PER_YEAR;
        (base * (full + lack as u32) / full).min(1_000)
    }

    /// 住民が亡くなる。大人がいなくなった世帯は、残った子どもごと街を出る。
    fn bury(&mut self, id: CitizenId) {
        let Some(row) = self.population.citizen(id) else {
            return;
        };
        self.call_home(id);
        self.set_workplace(id, None);
        self.population.remove_citizen(id);
        self.migration_totals.died += 1;
        let left = self.members(row.household).to_vec();
        if left.iter().all(|m| self.age(*m) < *WORKING_AGES.start()) {
            self.migration_totals.ended_households += 1;
            self.migration_totals.left_orphans += left.len() as u64;
            self.remove_household(row.household);
        }
    }

    /// 世帯 `h` の [`PARENT_AGES`] の人 1 人の 1 年に、子どもが生まれる見込み（‰）。
    fn birth_permille(&self, h: HouseholdId) -> u32 {
        let home = self.population.home(h).flatten();
        let home = home.and_then(|b| self.buildings.get(b));
        if home.is_some_and(|b| b.zone.density() == Density::Low) {
            BIRTH_PERMILLE_IN_HOUSES
        } else {
            BIRTH_PERMILLE
        }
    }

    /// 仕事をやめる。
    fn retire(&mut self, id: CitizenId) {
        if self.population.workplace(id).is_some() {
            self.call_home(id);
            self.set_workplace(id, None);
        }
    }

    /// 出ている住民の移動と用をやめさせ、家にいるものとする。乗って出た世帯の車は、世帯の枠に戻す。
    fn call_home(&mut self, id: CitizenId) {
        let Some(row) = self.population.citizen(id) else {
            return;
        };
        self.errands.forget(id);
        if let Some(t) = row.trip {
            self.cancel_trip(t);
            self.population.set_trip(id, None);
        }
        self.population.set_schedule(id, ScheduleState::default());
        let own = self.own_lot(row.household);
        self.trips.return_car(row.household, id, own);
        self.place_new_cars(&[row.household]);
    }

    /// 世帯に子どもが生まれる。人数の上限の世帯と、家のない世帯には生まれない。
    fn bear(&mut self, h: HouseholdId) {
        let housed = self.population.home(h).flatten().is_some();
        if housed && self.members(h).len() < MAX_HOUSEHOLD_SIZE as usize {
            self.population.add_citizen(h, 0).expect("世帯がない");
            self.migration_totals.born += 1;
        }
    }

    fn lives_with_parents(&self, id: CitizenId) -> bool {
        let Some(row) = self.population.citizen(id) else {
            return false;
        };
        self.members(row.household)
            .iter()
            .any(|m| self.age(*m) >= row.age + GENERATION)
    }

    /// `leaving` の住民が親の家を出て、空き家に新しい世帯を作る。空き家がなくなれば、残りは親の家にとどまる。
    fn leave_parents(&mut self, leaving: &[CitizenId]) {
        if leaving.is_empty() {
            return;
        }
        let mut homes = self.free_homes();
        let mut rest = leaving.iter().copied().peekable();
        let mut moved = false;
        while let Some(first) = rest.next() {
            // 決めたあとに親が亡くなっていれば、残った家族と家に残る。
            if !self.lives_with_parents(first) {
                continue;
            }
            let Some(home) = homes.take(false) else {
                break;
            };
            let mut r = rng(
                self.seed,
                RngPurpose::Life,
                u64::from(first.index) | 1 << 32,
                self.tick,
            );
            let origin = self.population.citizen(first).map(|r| r.household);
            let h = self.population.add_household(Money::ZERO);
            self.population.set_home(h, Some(home), self.tick);
            self.migration_totals.formed_households += 1;
            self.move_out(first, h);
            let partner = |id: &CitizenId| {
                self.lives_with_parents(*id)
                    && self.population.citizen(*id).map(|r| r.household) != origin
            };
            if r.chance(PAIR_PERMILLE, 1_000)
                && let Some(second) = rest.next_if(partner)
            {
                self.move_out(second, h);
            }
            moved = true;
        }
        if moved {
            self.assign_car_places();
        }
    }

    /// 住民を、別の世帯 `to` へ移す。親の世帯の蓄えから 1 人分を持っていく。職場は、家が変わるので選び直す。
    fn move_out(&mut self, id: CitizenId, to: HouseholdId) {
        self.call_home(id);
        self.set_workplace(id, None);
        let Some(row) = self.population.citizen(id) else {
            return;
        };
        let count = self.members(row.household).len() as i64;
        let share = Money(
            self.population
                .household_money(row.household)
                .unwrap_or(Money::ZERO)
                .0
                / count,
        );
        self.population.move_money(row.household, to, share);
        self.population.move_citizen(id, to);
    }

    /// 住民の数を、子ども、働く年齢、それより上の順に分けたもの。
    pub fn age_groups(&self) -> [u64; 3] {
        self.population.sum_citizens(|_, row| {
            let mut n = [0; 3];
            let group = u8::from(row.age >= *WORKING_AGES.start())
                + u8::from(row.age > *WORKING_AGES.end());
            n[usize::from(group)] = 1;
            n
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::ZoneKind;
    use crate::movement::HouseholdCar;
    use crate::world::people::tests::{run_days, served_city};

    fn city() -> World {
        served_city(&[ZoneKind::Residential, ZoneKind::Industrial])
    }

    fn ages(w: &World) -> Vec<(CitizenId, u8)> {
        let p = w.population();
        p.citizen_ids().map(|id| (id, w.age(id))).collect()
    }

    /// 1 日たつと、その間ずっといた住民は、ちょうど 1 歳だけ年を取る。
    #[test]
    fn everyone_gets_one_year_older_in_a_day() {
        let mut w = city();
        run_days(&mut w, 2);
        let before = ages(&w);
        run_days(&mut w, 1);
        let mut stayed = 0;
        for (id, age) in before {
            if w.population.contains_citizen(id) {
                assert_eq!(w.age(id), age + 1);
                stayed += 1;
            }
        }
        assert!(stayed > 100);
    }

    /// 放っておいた街でも、子どもが生まれ、大人になって家を出て、年寄りが亡くなる。
    /// そのあいだ、表のあいだの参照は食い違わず、働く年齢でない人は職を持たない。
    #[test]
    fn a_town_left_alone_replaces_its_people() {
        let mut w = city();
        run_days(&mut w, 2);
        let households = w.population().household_count();
        for _ in 0..12 {
            run_days(&mut w, 2);
            assert_eq!(w.check_refs(), Ok(()));
            for h in w.population().household_ids() {
                let adult = |m: &CitizenId| w.age(*m) >= *WORKING_AGES.start();
                assert!(w.members(h).iter().any(adult), "大人のいない世帯");
            }
            for id in w.population().citizen_ids() {
                let idle = w.population().workplace(id).is_none();
                assert!(idle || WORKING_AGES.contains(&w.age(id)));
            }
        }
        let t = w.migration_totals();
        assert!(t.born > 0 && t.died > 0, "{t:?}");
        assert!(w.population().household_count() * 10 >= households * 8);
        assert_eq!(
            w.age_groups().iter().sum::<u64>(),
            w.population().citizen_count() as u64
        );
    }

    /// 車で出ている人が亡くなっても、残った家族の車は家の枠に戻る。
    #[test]
    fn a_car_taken_out_by_the_dead_returns_to_the_family() {
        let mut w = city();
        run_days(&mut w, 2);
        let away = |w: &World| {
            w.population().citizen_ids().find(|id| {
                let row = w.population().citizen(*id).unwrap();
                let others = w
                    .members(row.household)
                    .iter()
                    .any(|m| m != id && w.age(*m) >= 18);
                others
                    && w.own_lot(row.household).is_some()
                    && row.trip.is_some_and(|t| {
                        w.trips.household_car(row.household) == Some(HouseholdCar::InUse(t))
                    })
            })
        };
        let id = loop {
            if let Some(id) = away(&w) {
                break id;
            }
            w.step();
        };
        let h = w.population().citizen(id).unwrap().household;
        w.bury(id);
        assert!(!w.population().contains_citizen(id));
        let own = w.own_lot(h).unwrap();
        let parked = w.trips.household_car(h);
        assert!(matches!(parked, Some(HouseholdCar::Parked { lot, .. }) if lot == own));
        assert_eq!(w.check_refs(), Ok(()));
    }

    /// 家を出る人は蓄えの 1 人分を持っていく。同じ家を出た兄弟は、同じ世帯にならない。
    /// 決めたあとに親が亡くなった人は、家に残る。
    #[test]
    fn grown_children_take_their_share_and_siblings_part() {
        let mut w = city();
        run_days(&mut w, 1);
        let homes = |w: &World| w.vacant_homes().iter().map(|(_, n)| n).sum::<u64>();
        while homes(&w) < 2 {
            let h = w.population.household_ids().next().unwrap();
            w.remove_household(h);
        }
        let family = |w: &mut World, ages: [u8; 3]| {
            let h = w.population.add_household(Money(9_000));
            (h, ages.map(|a| w.population.add_citizen(h, a).unwrap()))
        };
        let (h, [_, a, b]) = family(&mut w, [50, 25, 24]);
        w.leave_parents(&[a, b]);
        let of = |w: &World, id| w.population.citizen(id).unwrap().household;
        assert!(of(&w, a) != h && of(&w, b) != h && of(&w, a) != of(&w, b));
        assert_eq!(w.population.household_money(of(&w, a)), Some(Money(3_000)));
        assert_eq!(w.population.household_money(of(&w, b)), Some(Money(3_000)));
        assert_eq!(w.population.household_money(h), Some(Money(3_000)));

        let first = w.population.household_ids().find(|x| *x != h).unwrap();
        w.remove_household(first);
        let (h, [parent, child, _]) = family(&mut w, [80, 25, 10]);
        w.bury(parent);
        w.leave_parents(&[child]);
        assert_eq!(of(&w, child), h);
    }

    /// 大人がいなくなった世帯は、残った子どもごと街を出る。
    #[test]
    fn children_do_not_live_alone() {
        let mut w = city();
        run_days(&mut w, 1);
        let p = w.population();
        let h = p
            .household_ids()
            .find(|h| w.members(*h).iter().any(|m| w.age(*m) < 18))
            .unwrap();
        for id in w.members(h).to_vec() {
            if w.age(id) >= 18 {
                w.bury(id);
            }
        }
        assert!(!w.population().contains_household(h));
        assert!(w.migration_totals().left_orphans > 0);
    }

    /// 低密度の住宅に住む世帯は、集合住宅に住む世帯より子どもが生まれやすい。
    #[test]
    fn houses_have_more_births() {
        let mut w = city();
        run_days(&mut w, 1);
        let p = w.population();
        let h = p.household_ids().find(|h| p.home(*h).flatten().is_some());
        let h = h.unwrap();
        let home = p.home(h).flatten().unwrap();
        assert_eq!(w.birth_permille(h), BIRTH_PERMILLE);
        w.buildings.get_mut(home).unwrap().zone = crate::command::Zone::ResidentialLow;
        assert_eq!(w.birth_permille(h), BIRTH_PERMILLE_IN_HOUSES);
    }

    /// 医療が求められているのに届かない家の年寄りは、届く家の 2 倍まで亡くなりやすい。
    #[test]
    fn lack_of_care_shortens_lives() {
        const HEALTH: usize = PublicService::Health.index();
        let mut w = city();
        run_days(&mut w, 1);
        let h = w
            .population()
            .household_ids()
            .find(|h| w.population().home(*h).flatten().is_some());
        let h = h.unwrap();
        w.public.need[HEALTH] = 0;
        let cared = w.death_permille(h, 80);
        w.public.need[HEALTH] = QUALITY_MAX;
        assert!(cared > 0 && w.death_permille(h, 80) == cared * 2);
        assert_eq!(w.death_permille(h, FRAIL_FROM), 0);
    }
}
