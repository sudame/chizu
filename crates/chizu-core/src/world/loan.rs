//! 街の借り入れ。
//!
//! 街は、届いたマイルストーンで決まる上限までお金を借りられる。借りているあいだは、利子を 1 日ごとの収支の支出に数える。
//! 上限に近いほど利率が上がるので、少し借りて次の区画を早く開くのは得になりやすく、上限まで借り続けるのは重い。
//! 上限は マイルストーンに届くたびに増え、同じ額を借りたままでも利率は下がる。返すのはいつでもできる。

use super::{ApplyOutcome, DenyReason, World};
use crate::units::Money;

/// 借りられる額の上限。添え字は届いたマイルストーンの段階（0 はまだどこにも届いていない）である。
///
/// 段階に届いたころの 1 日の黒字の 2〜3 日分ほどにする。
const LIMITS: [u32; 11] = [
    40_000, 50_000, 60_000, 80_000, 120_000, 200_000, 300_000, 600_000, 1_000_000, 1_500_000,
    2_000_000,
];

/// 表の最後より先の段階 1 つで増える上限。
const LIMIT_STEP: u32 = 500_000;

/// 少しだけ借りたときの 1 日の利率（%）。
pub const LEAST_RATE: u128 = 3;

/// 上限まで借りたときの 1 日の利率（%）。あいだは借りた割合に比例して上がる。
pub const MOST_RATE: u128 = 10;

/// 段階 `milestone` に届いた街が借りられる額の上限。
pub fn loan_limit(milestone: u32) -> u32 {
    match LIMITS.get(milestone as usize) {
        Some(limit) => *limit,
        None => (milestone - (LIMITS.len() as u32 - 1))
            .saturating_mul(LIMIT_STEP)
            .saturating_add(LIMITS[LIMITS.len() - 1]),
    }
}

/// 上限 `limit` の街が `loan` を借りているときの、1 日の利子。端数は切り上げる。
pub fn loan_interest(loan: u32, limit: u32) -> Money {
    let (loan, limit) = (u128::from(loan), u128::from(limit.max(1)));
    // 利率は「少しだけ借りたときの利率 + 差 × 借りた割合」である。
    let rate = LEAST_RATE * limit + (MOST_RATE - LEAST_RATE) * loan;
    let interest = (loan * rate).div_ceil(100 * limit);
    Money(i64::try_from(interest).expect("利子の計算があふれた"))
}

impl World {
    /// いま借りている額。
    pub fn loan(&self) -> u32 {
        self.loan
    }

    /// いまの段階で借りられる額の上限。
    pub fn loan_limit(&self) -> u32 {
        loan_limit(self.milestone)
    }

    /// いま借りている額の 1 日の利子。
    pub fn loan_interest(&self) -> Money {
        loan_interest(self.loan, self.loan_limit())
    }

    /// 借りている額を `amount` に変える。増やした分は所持金に足し、減らした分は所持金から返す。
    pub(super) fn set_loan(&mut self, amount: u32) -> ApplyOutcome {
        let change = i64::from(amount) - i64::from(self.loan);
        if change > 0 && amount > self.loan_limit() {
            return ApplyOutcome::Denied(DenyReason::LoanLimit);
        }
        if change < 0 && self.money.0 < -change {
            return ApplyOutcome::Denied(DenyReason::NotEnoughMoney);
        }
        self.money = self.money + Money(change);
        self.loan = amount;
        ApplyOutcome::Applied
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::TICKS_PER_DAY;
    use crate::command::Command;

    fn set(w: &mut World, amount: u32) -> ApplyOutcome {
        w.apply(&Command::SetLoan { amount })
    }

    #[test]
    fn borrowing_and_repaying_move_the_same_amount() {
        let mut w = World::new(1);
        let (money, hash) = (w.money(), w.state_hash());
        let limit = w.loan_limit();
        assert_eq!(set(&mut w, limit), ApplyOutcome::Applied);
        assert_eq!((w.loan(), w.money().0), (limit, money.0 + i64::from(limit)));
        assert_ne!(w.state_hash(), hash);
        assert_eq!(set(&mut w, 10_000), ApplyOutcome::Applied);
        assert_eq!((w.loan(), w.money().0), (10_000, money.0 + 10_000));
        assert_eq!(set(&mut w, 0), ApplyOutcome::Applied);
        assert_eq!((w.money(), w.state_hash()), (money, hash));
    }

    #[test]
    fn the_limit_and_the_purse_are_checked() {
        let mut w = World::new(1);
        let limit = w.loan_limit();
        let over = ApplyOutcome::Denied(DenyReason::LoanLimit);
        assert_eq!(set(&mut w, limit + 1), over);
        assert_eq!(set(&mut w, limit), ApplyOutcome::Applied);
        w.money = Money(9_999);
        let short = ApplyOutcome::Denied(DenyReason::NotEnoughMoney);
        assert_eq!(set(&mut w, limit - 10_000), short);
        assert_eq!((w.loan(), w.money()), (limit, Money(9_999)));
        // 所持金が負の街でも、上限までは借りて立て直せる。
        assert_eq!(set(&mut w, limit - 9_999), ApplyOutcome::Applied);
        w.money = Money(-5_000);
        assert_eq!(set(&mut w, limit), ApplyOutcome::Applied);
        assert_eq!(w.money(), Money(4_999));
    }

    #[test]
    fn interest_is_paid_from_the_daily_balance() {
        let mut w = World::new(1);
        let limit = w.loan_limit();
        assert_eq!(set(&mut w, limit), ApplyOutcome::Applied);
        let interest = w.loan_interest();
        assert_eq!(interest.0, i64::from(limit) * 10 / 100);
        assert_eq!(w.finances().loan_interest, interest);
        assert_eq!(w.finances().net(), Money(-interest.0));
        let before = w.money();
        for _ in 0..TICKS_PER_DAY {
            w.step();
        }
        assert_eq!(w.money().0, before.0 - interest.0);
    }

    #[test]
    fn the_rate_rises_with_the_share_borrowed() {
        assert_eq!(loan_interest(0, 100_000), Money(0));
        assert_eq!(loan_interest(50_000, 100_000), Money(3_250));
        assert_eq!(loan_interest(100_000, 100_000), Money(10_000));
        // 段階が上がると、同じ額の利子は下がり、上限は下がらない。
        for k in 0..20 {
            let (now, next) = (loan_limit(k), loan_limit(k + 1));
            assert!(now < next);
            assert!(loan_interest(50_000, next) <= loan_interest(50_000, now));
        }
        assert_eq!(loan_limit(12), 3_000_000);
        // いちばん大きい額でもあふれない。
        assert!(loan_interest(u32::MAX, loan_limit(u32::MAX)).0 > 0);
    }
}
