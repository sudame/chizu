//! 鉄道で着いた人の、出てきた建物、乗った駅、降りた駅、行き先の建物の控え。
//!
//! 駅ごとの乗り降りの数だけでは、どこから来てどこへ行く人なのかが分からない。降りる駅に着いた人を 1 人ずつ控え、
//! 直近 24 時間のぶんから、駅に来る人と駅から出る人の流れを求める。読み取り用で、状態ハッシュには入れない。
//! バスだけの移動は、駅を通らないので控えない。

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use super::{Rail, RidePlan, StationId};
use crate::clock::TICKS_PER_DAY;
use crate::id::BuildingId;
use crate::units::Tick;

/// 降りる駅に着いた人 1 人の道のり。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Journey {
    /// 降りる駅に着いた tick。
    at: u64,
    origin: BuildingId,
    board: StationId,
    change: Option<StationId>,
    alight: StationId,
    goal: BuildingId,
}

/// 直近 24 時間の [`Journey`]。着いた順に並ぶ。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct JourneyLog(VecDeque<Journey>);

impl JourneyLog {
    /// 計画 `plan` の人が、最後の駅に着いた。
    pub(super) fn add(&mut self, plan: &RidePlan, now: u64) {
        while self
            .0
            .front()
            .is_some_and(|j| j.at.saturating_add(TICKS_PER_DAY) <= now)
        {
            self.0.pop_front();
        }
        let j = Journey {
            at: now,
            origin: plan.origin,
            board: plan.board,
            change: plan.transfer.map(|_| plan.alight),
            alight: plan.transfer.map_or(plan.alight, |t| t.alight),
            goal: plan.goal,
        };
        let stops = [Some(j.board), j.change, Some(j.alight)];
        if stops.into_iter().flatten().any(|s| !s.is_bus()) {
            self.0.push_back(j);
        }
    }
}

/// 駅で乗ったか降りた人の、駅の外でつながる建物と、鉄道でつながる駅。消えた建物と駅も残る。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StationFlow {
    pub people: u64,
    /// 乗った人では出てきた建物、降りた人では行き先の建物。
    pub places: BTreeMap<BuildingId, u64>,
    /// 乗った人では最後に降りた駅、降りた人では最初に乗った駅。バス停のこともある。
    pub stations: BTreeMap<StationId, u64>,
}

impl StationFlow {
    fn add(&mut self, place: BuildingId, station: StationId) {
        self.people += 1;
        *self.places.entry(place).or_default() += 1;
        *self.stations.entry(station).or_default() += 1;
    }
}

/// 駅を通った人の流れ。降りる駅に着いた人だけを数えるので、いま乗っている人は入らない。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StationFlows {
    /// この駅で最初に乗った人。
    pub boarded: StationFlow,
    /// この駅で降りて、行き先へ向かった人。
    pub alighted: StationFlow,
    /// この駅で乗り換えた人。
    pub changed: u64,
}

impl Rail {
    /// 駅 `id` の、tick `now` までの 24 時間の人の流れ。
    pub fn station_flows(&self, id: StationId, now: Tick) -> StationFlows {
        let mut out = StationFlows::default();
        for j in &self.journeys.0 {
            if j.at.saturating_add(TICKS_PER_DAY) <= now.0 {
                continue;
            }
            if j.board == id {
                out.boarded.add(j.origin, j.alight);
            }
            if j.alight == id {
                out.alighted.add(j.goal, j.board);
            }
            out.changed += u64::from(j.change == Some(id));
        }
        out
    }
}
