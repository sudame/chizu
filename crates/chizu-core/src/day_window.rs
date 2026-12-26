//! 直近 24 時間の数。
//!
//! 日付が変わるたびに 0 に戻る数は、朝に見ると少なく、夜に見ると多く見える。ここでは 1 時間ごとの升に数え、
//! 24 時間より古くなった升を捨てて、いつ見ても同じ長さの間の和になるようにする。

use serde::{Deserialize, Serialize};

use crate::clock::TICKS_PER_DAY;

/// 1 つの升の tick 数。ゲーム内の 1 時間である。
const SLOT_TICKS: u64 = TICKS_PER_DAY / 24;

/// 升の数。いまの 1 時間と、その前の 24 時間である。
const SLOTS: usize = 25;

/// 直近 24 時間に起きたことの数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayWindow {
    /// 最後に数えた升の、街の始まりからの番号。
    last: u64,
    /// 番号を升の数で割った余りの位置に置いた、升ごとの数。
    slots: [u64; SLOTS],
}

impl DayWindow {
    /// tick `now` に `n` を足す。`now` は前に足した tick より戻らない。
    pub fn add(&mut self, now: u64, n: u64) {
        let slot = now / SLOT_TICKS;
        // 数えなかった升には、25 時間以上前の数が残っている
        for s in (self.last + 1..=slot).take(SLOTS) {
            self.slots[position(s)] = 0;
        }
        // 25 時間より長く空いたら、上の繰り返しがすべての升を消している
        self.last = self.last.max(slot);
        self.slots[position(slot)] += n;
    }

    /// tick `now` までの 24 時間の和。24 時間前をまたぐ升は、まだ 24 時間の中にある長さの割合だけ数える。
    pub fn sum(&self, now: u64) -> u64 {
        let slot = now / SLOT_TICKS;
        let passed = now % SLOT_TICKS;
        let at = |s: u64| {
            // `last` の後の升はまだ空で、`last` から升の数より前の升はもう残っていない
            let kept = s <= self.last && self.last - s < SLOTS as u64;
            if kept { self.slots[position(s)] } else { 0 }
        };
        let first = slot.saturating_sub(23);
        let whole: u64 = (first..=slot).map(at).sum();
        let edge = slot.checked_sub(24).map_or(0, at);
        whole + edge * (SLOT_TICKS - passed) / SLOT_TICKS
    }
}

fn position(slot: u64) -> usize {
    (slot % SLOTS as u64) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sum_does_not_drop_when_the_date_changes() {
        let mut w = DayWindow::default();
        w.add(TICKS_PER_DAY - 1, 40);
        assert_eq!(w.sum(TICKS_PER_DAY - 1), 40);
        assert_eq!(w.sum(TICKS_PER_DAY), 40);
        assert_eq!(w.sum(TICKS_PER_DAY + TICKS_PER_DAY / 2), 40);
    }

    #[test]
    fn a_steady_flow_gives_the_same_sum_at_any_time() {
        let mut w = DayWindow::default();
        for t in 0..3 * TICKS_PER_DAY {
            w.add(t, 2);
            if t >= TICKS_PER_DAY {
                let sum = w.sum(t + 1);
                let day = 2 * TICKS_PER_DAY;
                assert!(sum.abs_diff(day) <= 1, "{t}: {sum}");
            }
        }
    }

    #[test]
    fn old_counts_fade_out_after_a_day() {
        let mut w = DayWindow::default();
        w.add(0, 100);
        assert_eq!(w.sum(TICKS_PER_DAY), 100);
        assert_eq!(w.sum(TICKS_PER_DAY + SLOT_TICKS / 2), 50);
        assert_eq!(w.sum(TICKS_PER_DAY + SLOT_TICKS), 0);
    }

    #[test]
    fn a_long_pause_leaves_nothing_behind() {
        let mut w = DayWindow::default();
        for h in 0..30 {
            w.add(h * SLOT_TICKS, 7);
        }
        for later in [26, 40, 400] {
            let mut w = w;
            let now = (29 + later) * SLOT_TICKS;
            w.add(now, 1);
            assert_eq!(w.sum(now), 1, "{later} 時間あと");
        }
    }
}
