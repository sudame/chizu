//! 街の目標。
//!
//! 人口のほかに、通勤、環境、公共サービス、公共交通の 4 つの分野で、街の出来を目指す目標を置く。
//! 目標は分野ごとに 5 段あり、段ごとに「この人口以上の街で、この値以上を 1 日続ける」と決めてある。
//! 達成すると、祝い金と、買える土地の枠を 1 度だけ受け取る。
//!
//! 街が大きいほど道は混み、公園や学校は行き渡りにくい。求める値は、大きい段ほど人口に見合うだけ緩めるか、きつくする。
//! 上の段に届いた街は、下の段も達成したことにする。育ってから始めた街が、小さい街向けの値に戻る必要をなくすためである。

use serde::{Deserialize, Serialize};

use super::World;
use super::economy::HOURS_PER_DAY;
use crate::state_hash::{StateHash, StateHasher};
use crate::units::Money;

/// 目標の分野。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalField {
    /// 住民の通勤の点数の平均。
    Commute,
    /// 住民の環境の点数の平均。
    Environment,
    /// 住民の公共サービスの点数の平均。
    Public,
    /// 直近 24 時間に鉄道とバスに乗った回数。
    Transit,
}

/// 目標の 1 つの段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Goal {
    /// 要る人口。
    pub population: u64,
    /// 要る値。
    pub value: u64,
}

/// 分野ごとの段の数。
pub const GRADES: usize = 5;

/// 段ごとの要る人口。人口のマイルストーンのあいだに来るように置く。
pub const POPULATIONS: [u64; GRADES] = [3_000, 7_500, 15_000, 30_000, 60_000];

/// 段ごとの祝い金。同じころに届く人口のマイルストーンの祝い金の 1/3 ほどにする。
pub const REWARDS: [i64; GRADES] = [20_000, 30_000, 60_000, 120_000, 200_000];

/// 目標を 1 段達成するごとに増える、買える土地の枠。
pub const SLOTS_PER_GRADE: u32 = 2;

/// 達成と認めるまでに、値を保つ時間。
pub const HOLD_HOURS: u8 = HOURS_PER_DAY as u8;

impl GoalField {
    pub const ALL: [GoalField; 4] = [
        GoalField::Commute,
        GoalField::Environment,
        GoalField::Public,
        GoalField::Transit,
    ];

    /// 段ごとの要る値。
    const fn values(self) -> [u64; GRADES] {
        match self {
            GoalField::Commute => [90, 84, 80, 77, 75],
            GoalField::Environment => [55, 58, 60, 60, 60],
            GoalField::Public => [40, 50, 60, 70, 75],
            GoalField::Transit => [500, 2_000, 5_000, 12_000, 30_000],
        }
    }

    /// 段 `grade`（1 から数える）の目標。
    pub fn goal(self, grade: u8) -> Goal {
        let i = usize::from(grade) - 1;
        Goal {
            population: POPULATIONS[i],
            value: self.values()[i],
        }
    }

    /// 人口 `population` で値が `value` の街が満たす、いちばん上の段。どれも満たさなければ 0。
    fn met(self, population: u64, value: u64) -> u8 {
        (1..=GRADES as u8)
            .rev()
            .find(|g| {
                let goal = self.goal(*g);
                population >= goal.population && value >= goal.value
            })
            .unwrap_or(0)
    }
}

/// 1 つの分野の進み具合。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Progress {
    /// 達成した段。0 ならまだない。
    grade: u8,
    /// 達成した段より上の段を満たし続けている時間。
    held: u8,
    /// `held` のあいだ、ずっと満たしていた段。
    holding: u8,
}

/// 街の目標の進み具合。並びは [`GoalField::ALL`] と同じである。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Goals([Progress; GoalField::ALL.len()]);

impl StateHash for Goals {
    fn write_state(&self, h: &mut StateHasher) {
        for p in &self.0 {
            (p.grade, p.held, p.holding).write_state(h);
        }
    }
}

impl Goals {
    /// どの分野も始めたままか。
    pub(super) fn is_untouched(&self) -> bool {
        *self == Goals::default()
    }

    /// 段が表の中にあり、続けた時間が 1 日に届いていないか。
    pub(super) fn is_consistent(&self) -> bool {
        self.0.iter().all(|p| {
            let holds = if p.held == 0 {
                p.holding == 0
            } else {
                p.holding > p.grade
            };
            holds && p.grade.max(p.holding) <= GRADES as u8 && p.held < HOLD_HOURS
        })
    }
}

impl Progress {
    /// 1 時間分進める。`met` はいま満たしている段。達成したら、増えた段の範囲を返す。
    fn pass_hour(&mut self, met: u8) -> Option<std::ops::Range<usize>> {
        if met <= self.grade {
            (self.held, self.holding) = (0, 0);
            return None;
        }
        self.holding = if self.held == 0 {
            met
        } else {
            self.holding.min(met)
        };
        self.held += 1;
        if self.held < HOLD_HOURS {
            return None;
        }
        let gained = usize::from(self.grade)..usize::from(self.holding);
        *self = Progress {
            grade: self.holding,
            held: 0,
            holding: 0,
        };
        Some(gained)
    }
}

/// 画面と chizu-cli に出す、1 つの分野の様子。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GoalStatus {
    pub field: GoalField,
    /// 達成した段。0 ならまだない。
    pub grade: u8,
    /// いまの値。
    pub value: u64,
    /// 達成した段までに受け取った祝い金の合計。
    pub received: Money,
    /// 達成した段までに増えた土地の枠。
    pub slots: u32,
    /// 次に目指す段。すべて達成していれば `None`。
    pub next: Option<NextGoal>,
}

/// 次に目指す段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NextGoal {
    pub grade: u8,
    pub goal: Goal,
    /// 達成すると受け取る祝い金。飛ばした下の段の分も含む。
    pub reward: Money,
    /// 達成すると増える土地の枠。飛ばした下の段の分も含む。
    pub slots: u32,
    /// この段を満たし続けている時間。[`HOLD_HOURS`] に届くと達成になる。
    pub held: u8,
}

fn rewards(grades: std::ops::Range<usize>) -> Money {
    Money(REWARDS[grades].iter().sum())
}

impl World {
    /// 目標の値を、[`GoalField::ALL`] の並びで求める。
    fn goal_values(&self) -> [u64; GoalField::ALL.len()] {
        let (_, parts) = self.happiness_summary();
        GoalField::ALL.map(|f| match f {
            GoalField::Commute => u64::from(parts.commute),
            GoalField::Environment => u64::from(parts.environment),
            GoalField::Public => u64::from(parts.public),
            GoalField::Transit => self.rail.ride_tally().boarded_last_day(self.tick),
        })
    }

    /// 分野ごとの目標の様子。
    ///
    /// 次に目指す段は、いまの人口で挑める段のうちいちばん上にする。どれも挑めなければ、達成した段の次である。
    pub fn goals(&self) -> [GoalStatus; GoalField::ALL.len()] {
        let (values, population) = (self.goal_values(), self.housed_citizens());
        std::array::from_fn(|i| {
            let (field, value, p) = (GoalField::ALL[i], values[i], self.goals.0[i]);
            let open = POPULATIONS.iter().filter(|n| population >= **n).count() as u8;
            let grade = open.max(p.grade + 1);
            let next = (p.grade < GRADES as u8).then(|| NextGoal {
                grade,
                goal: field.goal(grade),
                reward: rewards(usize::from(p.grade)..usize::from(grade)),
                slots: u32::from(grade - p.grade) * SLOTS_PER_GRADE,
                held: if p.holding >= grade { p.held } else { 0 },
            });
            GoalStatus {
                field,
                grade: p.grade,
                value,
                received: rewards(0..usize::from(p.grade)),
                slots: u32::from(p.grade) * SLOTS_PER_GRADE,
                next,
            }
        })
    }

    /// 目標を達成して増えた、買える土地の枠。
    pub fn goal_slots(&self) -> u32 {
        self.goals
            .0
            .iter()
            .map(|p| u32::from(p.grade) * SLOTS_PER_GRADE)
            .sum()
    }

    /// 目標を 1 時間分進め、達成した分の祝い金を受け取る。
    pub(super) fn update_goals(&mut self) {
        let population = self.housed_citizens();
        if population < POPULATIONS[0] && self.goals.is_untouched() {
            return;
        }
        let values = self.goal_values();
        for (i, field) in GoalField::ALL.into_iter().enumerate() {
            let met = field.met(population, values[i]);
            if let Some(gained) = self.goals.0[i].pass_hour(met) {
                self.money = self.money + rewards(gained);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 目標 `field` の段 `met` を `hours` 時間続ける。
    fn hold(p: &mut Progress, met: u8, hours: u8) -> Vec<std::ops::Range<usize>> {
        (0..hours).filter_map(|_| p.pass_hour(met)).collect()
    }

    #[test]
    fn a_goal_is_reached_after_holding_it_for_a_day() {
        let mut p = Progress::default();
        assert_eq!(hold(&mut p, 1, HOLD_HOURS - 1), []);
        // 1 時間でも割ると、数え直しになる。
        assert_eq!(hold(&mut p, 0, 1), []);
        assert_eq!(p, Progress::default());
        assert_eq!(hold(&mut p, 1, HOLD_HOURS), [0..1]);
        // 達成した段は、値が落ちても残り、2 度は受け取らない。
        assert_eq!(hold(&mut p, 0, 1), []);
        assert_eq!(hold(&mut p, 1, HOLD_HOURS * 2), []);
        assert_eq!(p.grade, 1);
    }

    #[test]
    fn only_the_grade_held_all_day_counts() {
        let mut p = Progress::default();
        hold(&mut p, 2, 1);
        hold(&mut p, 4, HOLD_HOURS - 2);
        assert_eq!(hold(&mut p, 3, 1), [0..2]);
        assert_eq!(hold(&mut p, 5, HOLD_HOURS), [2..5]);
    }

    #[test]
    fn a_grade_needs_both_the_population_and_the_value() {
        let f = GoalField::Commute;
        let first = f.goal(1);
        assert_eq!(f.met(first.population, first.value), 1);
        assert_eq!(f.met(first.population - 1, 100), 0);
        assert_eq!(f.met(first.population, first.value - 1), 0);
        // 大きい街は、下の段の値に届いていなくても、上の段で認められる。
        let last = f.goal(GRADES as u8);
        assert!(last.value < first.value);
        assert_eq!(f.met(last.population, last.value), GRADES as u8);
    }

    #[test]
    fn reaching_goals_pays_and_opens_land() {
        let mut w = World::new(1);
        let slots = w.chunk_slots();
        let hash = w.state_hash();
        assert_eq!(w.goals().map(|g| g.grade), [0; 4]);
        let next = w.goals()[0].next.unwrap();
        assert_eq!((next.grade, next.goal), (1, GoalField::Commute.goal(1)));
        assert_eq!(next.reward.0, REWARDS[0]);
        w.goals.0[1] = Progress {
            grade: 2,
            held: 0,
            holding: 0,
        };
        assert_eq!(w.chunk_slots(), slots + 2 * SLOTS_PER_GRADE);
        assert_ne!(w.state_hash(), hash);
        assert_eq!(w.goals()[1].next.unwrap().grade, 3);
        w.goals.0[1].grade = GRADES as u8;
        assert_eq!(w.goals()[1].next, None);
    }
}
