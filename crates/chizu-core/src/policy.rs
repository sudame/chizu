//! 街の政策。街で 1 つずつ、入れるか切るかを決める。
//!
//! 入れているあいだ、家のある住民 1 人あたりの費用が毎日かかる。街が大きいほど費用も増えるので、貯まったお金の
//! 使い道が街の大きさについてくる。効き目は街の環境（[`crate::environment`]）に出る。電気の買い足しだけは、
//! 買った量に費用がかかり、電気の供給（[`crate::service`]）に効く。
//! 人口のマイルストーンに届くと入れられるようになる。

use serde::{Deserialize, Serialize};

use crate::units::Money;

/// 政策。値は記録と画面で使う番号である。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Policy {
    /// 公園の手入れ。公園から届く緑が増える。
    ParkCare = 0,
    /// 静かな舗装。道路の騒音が減る。
    QuietRoads = 1,
    /// 工場の公害対策。工業の建物と発電所の騒音と汚染が減る。
    CleanIndustry = 2,
    /// 電気の買い足し。街の発電所で足りない電気を、街の外から割高に買う。
    BuyPower = 3,
}

impl Policy {
    pub const ALL: [Policy; 4] = [
        Policy::ParkCare,
        Policy::QuietRoads,
        Policy::CleanIndustry,
        Policy::BuyPower,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub fn from_code(code: u8) -> Option<Policy> {
        Policy::ALL.get(usize::from(code)).copied()
    }

    /// 家のある住民 1 人あたりの 1 日の費用。住民の数でなく、買った電気の量で払うものは `None` である。
    pub const fn cost_per_citizen(self) -> Option<Money> {
        match self {
            Policy::QuietRoads => Some(Money(2)),
            Policy::ParkCare | Policy::CleanIndustry => Some(Money(1)),
            Policy::BuyPower => None,
        }
    }

    /// 入れられるようになる、人口のマイルストーンの段階。
    pub const fn milestone(self) -> u32 {
        match self {
            Policy::ParkCare => 1,
            Policy::QuietRoads => 3,
            Policy::CleanIndustry => 6,
            Policy::BuyPower => 4,
        }
    }

    /// 入れているあいだの、対象の強さの割合（%）。
    const fn percent(self) -> u32 {
        match self {
            Policy::ParkCare => 150,
            Policy::QuietRoads => 40,
            Policy::CleanIndustry => 50,
            Policy::BuyPower => 100,
        }
    }
}

/// 入れている政策の組。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policies([bool; Policy::ALL.len()]);

impl Policies {
    pub fn is_on(self, policy: Policy) -> bool {
        self.0[policy.index()]
    }

    pub fn set(&mut self, policy: Policy, on: bool) {
        self.0[policy.index()] = on;
    }

    pub fn any(self) -> bool {
        self.0.contains(&true)
    }

    /// 政策の対象の強さの割合（%）。入れていなければ 100 である。
    pub(crate) fn percent(self, policy: Policy) -> u32 {
        if self.is_on(policy) {
            policy.percent()
        } else {
            100
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_indices_agree() {
        for (i, p) in Policy::ALL.into_iter().enumerate() {
            assert_eq!(p.index(), i);
            assert_eq!(Policy::from_code(i as u8), Some(p));
            assert!(p.milestone() > 0);
        }
        assert_eq!(Policy::from_code(4), None);
    }
}
