//! 駅を使って着いた人の、出てきた建物、乗った駅、降りた駅、行き先の建物の控え。
//!
//! 駅ごとの乗り降りの数だけでは、どこから来てどこへ行く人なのかが分からない。降りる駅に着いた人を 1 人ずつ控え、
//! 直近 24 時間のぶんから、駅に来る人と駅から出る人の流れを求める。読み取り用で、状態ハッシュには入れない。
//! 駅に停まるバスだけを使った人も控える。バス停だけを使った人は、駅を通らないので控えない。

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
    /// 乗り換えた人の、降りた駅と、次に乗った駅。歩いて乗り換えなければ同じ駅である。
    change: Option<(StationId, StationId)>,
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
            change: plan.transfer.map(|t| (plan.alight, t.board)),
            alight: plan.transfer.map_or(plan.alight, |t| t.alight),
            goal: plan.goal,
        };
        let (off, on) = j.change.unwrap_or((j.board, j.alight));
        if [j.board, off, on, j.alight].iter().any(|s| !s.is_bus()) {
            self.0.push_back(j);
        }
    }
}

/// 駅で乗ったか降りた人の、駅の外でつながる建物と、つながる駅。消えた建物と駅も残る。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StationFlow {
    pub people: u64,
    /// 乗った人では出てきた建物、降りた人では行き先の建物。
    pub places: BTreeMap<BuildingId, u64>,
    /// 建物とのあいだを歩かず、この駅か、歩いて行ける別の駅で乗り換えた人。`people` は、`places` の和とこの数を足したものになる。
    pub changed: u64,
    /// 乗った人では最後に降りた駅、降りた人では最初に乗った駅。その先がバス停なら、バスと乗り換えた駅にする。
    /// 駅に停まるバスで直接来たか行った人では、バス停になる。
    pub stations: BTreeMap<StationId, u64>,
}

impl StationFlow {
    /// `place` は、乗り換えた人では `None` である。
    fn add(&mut self, place: Option<BuildingId>, station: StationId) {
        self.people += 1;
        match place {
            Some(b) => *self.places.entry(b).or_default() += 1,
            None => self.changed += 1,
        }
        *self.stations.entry(station).or_default() += 1;
    }
}

/// 駅を通った人の流れ。最後の駅に着いた人だけを数えるので、いま乗っている人は入らない。この駅で乗り換えた人は、
/// 降りて乗ったので両方に入る。別の駅まで歩いて乗り換えた人は、降りた駅と乗った駅に分けて入る。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StationFlows {
    /// この駅で乗った人。
    pub boarded: StationFlow,
    /// この駅で降りた人。
    pub alighted: StationFlow,
}

impl Rail {
    /// 駅 `id` の、tick `now` までの 24 時間の人の流れ。
    pub fn station_flows(&self, id: StationId, now: Tick) -> StationFlows {
        let mut out = StationFlows::default();
        for j in &self.journeys.0 {
            if j.at.saturating_add(TICKS_PER_DAY) <= now.0 {
                continue;
            }
            // 乗り換えた先がバス停なら、乗り換えた駅までを駅の流れとする。
            let last = j.change.map(|(off, _)| off).filter(|_| j.alight.is_bus());
            let first = j.change.map(|(_, on)| on).filter(|_| j.board.is_bus());
            if j.board == id {
                out.boarded.add(Some(j.origin), last.unwrap_or(j.alight));
            }
            if j.alight == id {
                out.alighted.add(Some(j.goal), first.unwrap_or(j.board));
            }
            if let Some((off, on)) = j.change {
                if on == id {
                    out.boarded.add(None, j.alight);
                }
                if off == id {
                    out.alighted.add(None, j.board);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::bus::BUS_ID;
    use super::*;

    fn stop(index: u32) -> StationId {
        StationId {
            index,
            generation: 0,
        }
    }

    fn building(index: u32) -> BuildingId {
        BuildingId {
            index,
            generation: 0,
        }
    }

    /// バスで来て駅で乗り換え、列車で着いた人は、乗り換えた駅では降りた人と乗った人の両方に入る。
    #[test]
    fn changing_counts_as_alighting_and_boarding() {
        let (bus, middle, end) = (stop(BUS_ID | 1), stop(1), stop(2));
        let mut rail = Rail::default();
        rail.journeys.0.push_back(Journey {
            at: 0,
            origin: building(3),
            board: bus,
            change: Some((middle, middle)),
            alight: end,
            goal: building(4),
        });
        let at = |s| rail.station_flows(s, Tick(1));
        let changed = |station| StationFlow {
            people: 1,
            places: BTreeMap::new(),
            changed: 1,
            stations: [(station, 1)].into(),
        };
        assert_eq!(
            at(middle),
            StationFlows {
                boarded: changed(end),
                alighted: changed(bus),
            }
        );
        // 着いた駅からは、バス停でなく、列車に乗った駅が見える。
        assert_eq!(at(end).alighted.stations, [(middle, 1)].into());
        assert_eq!(at(end).alighted.places, [(building(4), 1)].into());
    }
}
