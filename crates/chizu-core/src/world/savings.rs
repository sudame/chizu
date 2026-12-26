//! 世帯の蓄え。
//!
//! 世帯の蓄えは、越してきたときの額から始まり、1 時間ごとに、暮らしに見合った額（[`World::savings_target`]）へ
//! 少しずつ近づく。見合った額は、働く住民の職場の段階が高いほど大きい。職を失えば下がっていく。
//! 蓄えは暮らし向きの点（幸福度）と、駐車場の料金や運賃の感じ方に効く。

use super::World;
use crate::citizens::WORKING_AGES;
use crate::command::ZoneKind;
use crate::happiness::{REFERENCE_TAX_PERMILLE, SAVINGS_FOR_FULL_BONUS};
use crate::id::HouseholdId;
use crate::movement::map_many;
use crate::rng::{RngPurpose, mix_words};
use crate::round;
use crate::units::Money;

/// 段階 1 の職場で働く住民 1 人が、世帯の見合った額に足す額。
pub const SAVINGS_PER_WORKER: i64 = 30_000;

/// 職場の段階が 1 つ上がるごとに、働く住民 1 人が見合った額に足す額。
pub const SAVINGS_PER_WORKPLACE_LEVEL: i64 = 10_000;

/// 働く年齢を過ぎた住民 1 人が、世帯の見合った額に足す額。
pub const SAVINGS_PER_RETIREE: i64 = 30_000;

/// 世帯の蓄えやすさの範囲（百分率）。同じ職場で働いていても蓄えがばらつき、税率を上げたときなどに、
/// 全員が同時に街を出ていかない。
pub const THRIFT_PERCENT: core::ops::RangeInclusive<u64> = 50..=150;

/// 住宅の税率が基準（[`REFERENCE_TAX_PERMILLE`]）を 1‰ 上回るごとに、見合った額から減らす割合（‰）。
/// 1% 高いごとに 1 割減り、10% 高ければなくなる。
/// 段階の高い職場で蓄えの増えた街でも、税を上げすぎれば人が出ていくようにする。
pub const SAVINGS_LOST_PER_TAX_PERMILLE: i64 = 10;

/// 1 時間に、見合った額との差の何分の 1 だけ近づくか。1 日で差の 1 割あまりが縮む。
/// 1 日に 1 回にしないのは、そのときだけ税率を下げて、高い税の効きを避けられないようにするためである。
pub const SAVINGS_SMOOTHING: i64 = 192;

/// 種 `seed` の街の世帯 `h` の蓄えやすさ（百分率）。種と世帯の ID だけで決まり、状態には持たない。
fn thrift_percent(seed: u64, h: HouseholdId) -> i64 {
    let words = [u64::from(h.index), u64::from(h.generation)];
    let (lo, hi) = (*THRIFT_PERCENT.start(), *THRIFT_PERCENT.end());
    (lo + mix_words(seed, RngPurpose::Thrift, &words) % (hi - lo + 1)).cast_signed()
}

/// `now` の蓄えが、見合った額 `target` へ 1 時間で近づいた額。差があれば必ず動き、行きすぎない。
fn step_toward(now: i64, target: i64) -> i64 {
    let gap = target - now;
    now + gap.signum() * round::div_ceil(gap.abs(), SAVINGS_SMOOTHING)
}

impl World {
    /// 世帯 `h` の、いまの暮らしに見合った蓄え。働く住民と、働く年齢を過ぎた住民の分を足し、
    /// 世帯の蓄えやすさをかける。住宅の税率が基準より高ければ、その分を減らす。
    pub fn savings_target(&self, h: HouseholdId) -> Money {
        let p = &self.population;
        let earned: i64 = p
            .members(h)
            .unwrap_or_default()
            .iter()
            .filter_map(|id| p.citizen(*id))
            .map(|row| {
                if row.age > *WORKING_AGES.end() {
                    return SAVINGS_PER_RETIREE;
                }
                row.workplace
                    .and_then(|b| self.buildings.get(b))
                    .map_or(0, |b| {
                        let above = i64::from(b.level.saturating_sub(1));
                        SAVINGS_PER_WORKER + above * SAVINGS_PER_WORKPLACE_LEVEL
                    })
            })
            .sum();
        let over = i64::from(self.tax_permille[ZoneKind::Residential.index()])
            .saturating_sub(REFERENCE_TAX_PERMILLE)
            .max(0);
        let kept = (1_000 - over * SAVINGS_LOST_PER_TAX_PERMILLE).max(0);
        Money(earned * thrift_percent(self.seed, h) * kept / 100_000)
    }

    /// 越してくる人が見込む世帯の蓄え。家のある世帯の蓄えを、満点になる額（[`SAVINGS_FOR_FULL_BONUS`]）で
    /// 抑えてから平均する。家のある世帯がいなければ、越してくる世帯の平均に近い、その半分にする。
    pub fn newcomer_savings(&self) -> Money {
        let p = &self.population;
        let full = SAVINGS_FOR_FULL_BONUS.0;
        let [sum, housed] = p.sum_households(|h| {
            if p.home(h).flatten().is_none() {
                return [0; 2];
            }
            let savings = p.household_money(h).unwrap_or(Money::ZERO);
            [savings.0.clamp(0, full).cast_unsigned(), 1]
        });
        match housed {
            0 => Money(full / 2),
            n => Money((sum / n).cast_signed()),
        }
    }

    /// 家のある世帯の蓄えを、見合った額へ 1 時間ぶん近づける。1 時間ごとに呼ばれる。
    pub(super) fn update_savings(&mut self) {
        let p = &self.population;
        let housed: Vec<HouseholdId> = p
            .household_ids()
            .filter(|h| p.home(*h).flatten().is_some())
            .collect();
        let next = map_many(&housed, |h| {
            let now = p.household_money(*h).unwrap_or(Money::ZERO);
            Money(step_toward(now.0, self.savings_target(*h).0))
        });
        for (h, money) in housed.into_iter().zip(next) {
            self.population.set_household_money(h, money);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::happiness_causes::HappinessCause;
    use crate::world::people::tests::{city, run_days};

    #[test]
    fn savings_approach_the_target_without_passing_it() {
        assert_eq!(step_toward(0, 96_000), 500);
        assert_eq!(step_toward(96_000, 0), 95_500);
        assert_eq!(step_toward(5, 6), 6);
        assert_eq!(step_toward(6, 5), 5);
        assert_eq!(step_toward(7, 7), 7);
    }

    #[test]
    fn thrift_stays_in_the_range_and_varies() {
        let all: std::collections::BTreeSet<i64> = (0..1_000)
            .map(|index| {
                thrift_percent(
                    3,
                    HouseholdId {
                        index,
                        generation: 0,
                    },
                )
            })
            .collect();
        assert!(all.iter().all(|v| (50..=150).contains(v)));
        assert!(all.len() > 50, "{}", all.len());
    }

    /// 段階の高い職場で働く世帯の蓄えは増え、職のある人も高齢者もいない世帯の蓄えは減る。
    #[test]
    fn good_jobs_raise_savings_and_joblessness_drains_them() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 2);
        let p = &w.population;
        let row_of = |h: HouseholdId, f: &dyn Fn(u8, bool) -> bool| {
            p.members(h).unwrap().iter().any(|id| {
                let r = p.citizen(*id).unwrap();
                f(r.age, r.workplace.is_some())
            })
        };
        let housed: Vec<HouseholdId> = p
            .household_ids()
            .filter(|h| p.home(*h).flatten().is_some())
            .collect();
        let working = *housed
            .iter()
            .find(|h| row_of(**h, &|_, works| works))
            .unwrap();
        let before = w.savings_target(working);
        let ids: Vec<_> = w.buildings.iter().map(|(id, _)| id).collect();
        for id in ids {
            w.buildings.get_mut(id).unwrap().level = 5;
        }
        let after = w.savings_target(working);
        assert!(after > before, "{before:?} → {after:?}");

        w.tax_permille[ZoneKind::Residential.index()] = 150;
        assert_eq!(w.savings_target(working).0, after.0 / 2);
        w.tax_permille[ZoneKind::Residential.index()] = 50;
        assert_eq!(w.savings_target(working), after);

        w.population.set_household_money(working, Money::ZERO);
        w.update_savings();
        let first = w.population.household_money(working).unwrap();
        assert!(first > Money::ZERO && first < after, "{first:?}");

        let members = w.population.members(working).unwrap().to_vec();
        for id in members {
            w.population.set_workplace(id, None);
        }
        assert!(w.savings_target(working) < after);
        w.population.set_household_money(working, Money(200_000));
        w.update_savings();
        assert!(w.population.household_money(working).unwrap() < Money(200_000));
    }

    /// 職場の段階が上がった街では、日がたつと蓄えが増え、蓄えの少なさで下がる幸福度が縮み、
    /// 越してくる人の見込みも上がる。住宅の税率を上げると、蓄えが減る。
    #[test]
    fn better_workplaces_shrink_the_loss_from_low_savings() {
        let mut low = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut low, 2);
        let mut high = low.clone();
        let ids: Vec<_> = high.buildings.iter().map(|(id, _)| id).collect();
        for id in ids {
            high.buildings.get_mut(id).unwrap().level = 5;
        }
        let mut taxed = high.clone();
        taxed.tax_permille[ZoneKind::Residential.index()] = 150;
        for w in [&mut low, &mut high, &mut taxed] {
            run_days(w, 3);
        }
        let loss =
            |w: &World| w.happiness_causes().effects[HappinessCause::LowSavings as usize].centi;
        assert!(loss(&high) < loss(&low), "{} {}", loss(&high), loss(&low));
        assert!(high.newcomer_savings() > low.newcomer_savings());
        assert!(taxed.newcomer_savings() < high.newcomer_savings());
    }
}
