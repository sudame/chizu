//! 街の目標。
//!
//! 人口のほかに、通勤、環境、公共サービス、公共交通の 4 つの分野で、街の出来を目指す目標を置く。
//! 目標は分野ごとに 5 段あり、段ごとに「この人口以上の街で、この値以上を 1 日続ける」と決めてある。
//! 達成すると、祝い金を 1 度だけ受け取る。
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

/// 段ごとの祝い金。同じころに届く人口のマイルストーンの祝い金の半分ほどにする。
pub const REWARDS: [i64; GRADES] = [20_000, 40_000, 80_000, 160_000, 300_000];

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
            // 施設がなくても、求められていない分は満点に数える。小さい街の値は、それだけでは届かない高さにする
            GoalField::Public => [95, 75, 70, 70, 70],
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

    /// 人口 `population` で値が `value` の街が、段 `grade` を満たすか。
    fn met(self, grade: u8, population: u64, value: u64) -> bool {
        let goal = self.goal(grade);
        population >= goal.population && value >= goal.value
    }
}

/// 1 つの分野の進み具合。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Progress {
    /// 達成した段。0 ならまだない。
    grade: u8,
    /// 段ごとの、満たし続けている時間。達成した段までは 0 にする。
    held: [u8; GRADES],
}

/// 街の目標の進み具合。並びは [`GoalField::ALL`] と同じである。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Goals([Progress; GoalField::ALL.len()]);

impl StateHash for Goals {
    fn write_state(&self, h: &mut StateHasher) {
        for p in &self.0 {
            h.write(&p.grade);
            p.held.iter().for_each(|held| h.write(held));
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
            let grade = usize::from(p.grade);
            grade <= GRADES
                && p.held[..grade].iter().all(|h| *h == 0)
                && p.held[grade..].iter().all(|h| *h < HOLD_HOURS)
        })
    }
}

impl Progress {
    /// 1 時間分進める。`met` は段（1 から数える）を満たしているか。達成したら、増えた段の範囲を返す。
    fn pass_hour(&mut self, met: impl Fn(u8) -> bool) -> Option<std::ops::Range<usize>> {
        let before = usize::from(self.grade);
        for (i, held) in self.held.iter_mut().enumerate().skip(before) {
            *held = if met(i as u8 + 1) { *held + 1 } else { 0 };
            if *held == HOLD_HOURS {
                self.grade = i as u8 + 1;
            }
        }
        let reached = usize::from(self.grade);
        self.held[..reached].fill(0);
        (reached > before).then_some(before..reached)
    }

    /// 満たし続けている段のうち、いちばん上。
    fn holding(&self) -> Option<u8> {
        self.held.iter().rposition(|h| *h > 0).map(|i| i as u8 + 1)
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
    /// 次に目指す段は、満たし続けている段があれば、そのうちいちばん上にする。なければ、いまの人口で挑める段の
    /// いちばん上で、どれも挑めなければ、達成した段の次である。
    pub fn goals(&self) -> [GoalStatus; GoalField::ALL.len()] {
        let (values, population) = (self.goal_values(), self.housed_citizens());
        std::array::from_fn(|i| {
            let (field, value, p) = (GoalField::ALL[i], values[i], self.goals.0[i]);
            let open = POPULATIONS.iter().filter(|n| population >= **n).count() as u8;
            let grade = p.holding().unwrap_or(open.max(p.grade + 1));
            let next = (p.grade < GRADES as u8).then(|| NextGoal {
                grade,
                goal: field.goal(grade),
                reward: rewards(usize::from(p.grade)..usize::from(grade)),
                held: p.held[usize::from(grade) - 1],
            });
            GoalStatus {
                field,
                grade: p.grade,
                value,
                received: rewards(0..usize::from(p.grade)),
                next,
            }
        })
    }

    /// 目標を 1 時間分進め、達成した分の祝い金を受け取る。
    pub(super) fn update_goals(&mut self) {
        let population = self.housed_citizens();
        if population < POPULATIONS[0] && self.goals.is_untouched() {
            return;
        }
        let values = self.goal_values();
        for (i, field) in GoalField::ALL.into_iter().enumerate() {
            let met = |grade| field.met(grade, population, values[i]);
            if let Some(gained) = self.goals.0[i].pass_hour(met) {
                self.money = self.money + rewards(gained);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::public_service::{PublicService, score};

    /// 段 `from` から `to` までを `hours` 時間満たす。
    fn hold(p: &mut Progress, from: u8, to: u8, hours: u8) -> Vec<(usize, usize)> {
        (0..hours)
            .filter_map(|_| p.pass_hour(|g| (from..=to).contains(&g)))
            .map(|r| (r.start, r.end))
            .collect()
    }

    #[test]
    fn a_goal_is_reached_after_holding_it_for_a_day() {
        let mut p = Progress::default();
        assert_eq!(hold(&mut p, 1, 1, HOLD_HOURS - 1), []);
        // 1 時間でも割ると、数え直しになる。
        assert_eq!(hold(&mut p, 0, 0, 1), []);
        assert_eq!(p, Progress::default());
        assert_eq!(hold(&mut p, 1, 1, HOLD_HOURS), [(0, 1)]);
        // 達成した段は、値が落ちても残り、2 度は受け取らない。
        assert_eq!(hold(&mut p, 0, 0, 1), []);
        assert_eq!(hold(&mut p, 1, 1, HOLD_HOURS * 2), []);
        assert_eq!(p.grade, 1);
    }

    #[test]
    fn every_grade_counts_its_own_hours() {
        let mut p = Progress::default();
        // 途中で上の段も満たしたら、上の段はそのときから数える。
        hold(&mut p, 1, 1, 10);
        assert_eq!(hold(&mut p, 1, 2, HOLD_HOURS - 10), [(0, 1)]);
        assert_eq!(p.holding(), Some(2));
        assert_eq!(hold(&mut p, 1, 2, 10), [(1, 2)]);
        // 上の段に届けば、満たしていない下の段の分もまとめて受け取る。
        assert_eq!(hold(&mut p, 5, 5, HOLD_HOURS), [(2, 5)]);
        assert_eq!(p.holding(), None);
    }

    #[test]
    fn a_grade_needs_both_the_population_and_the_value() {
        let f = GoalField::Commute;
        let first = f.goal(1);
        assert!(f.met(1, first.population, first.value));
        assert!(!f.met(1, first.population - 1, 100));
        assert!(!f.met(1, first.population, first.value - 1));
        // 大きい街は、下の段の値に届いていなくても、上の段で認められる。
        let last = f.goal(GRADES as u8);
        assert!(last.value < first.value);
        assert!(f.met(GRADES as u8, last.population, last.value));
    }

    #[test]
    fn the_public_goals_need_facilities() {
        for grade in 1..=GRADES as u8 {
            let goal = GoalField::Public.goal(grade);
            let need = PublicService::ALL.map(|s| s.need(goal.population));
            assert!(u64::from(score(need, [0; PublicService::ALL.len()])) < goal.value);
        }
    }

    #[test]
    fn the_status_shows_the_grade_being_held() {
        let mut w = World::new(1);
        let hash = w.state_hash();
        let next = w.goals()[0].next.unwrap();
        assert_eq!((next.grade, next.goal), (1, GoalField::Commute.goal(1)));
        assert_eq!((next.reward.0, next.held), (REWARDS[0], 0));
        w.goals.0[0].held = [9, 4, 0, 0, 0];
        assert_ne!(w.state_hash(), hash);
        let next = w.goals()[0].next.unwrap();
        assert_eq!((next.grade, next.held), (2, 4));
        assert_eq!(next.reward.0, REWARDS[0] + REWARDS[1]);
        w.goals.0[0] = Progress {
            grade: GRADES as u8,
            held: [0; GRADES],
        };
        assert!(w.goals.is_consistent());
        let done = w.goals()[0];
        assert_eq!((done.received.0, done.next), (REWARDS.iter().sum(), None));
    }
}
