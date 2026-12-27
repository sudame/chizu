//! 運賃と、路線ごとの収支。
//!
//! 運賃は 1 回の乗車の額で、鉄道とバスの路線ごとに決められる。決めていない路線は、街の運賃に従う。
//! 乗り換えるときは、2 本の路線の高いほうの運賃を 1 回だけ払う（[`journey_fare`]）。どの路線も同じ運賃なら、
//! 乗り換えても 1 回分のままである。

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::bus::{BUS_STOP_UPKEEP_PER_DAY, BUS_UPKEEP_PER_DAY};
use super::train::TRAIN_UPKEEP_PER_DAY;
use super::{LineId, MAX_FARE, RAIL_COST_PER_TILE, Rail, StationId, TrackId};
use crate::command::ServiceKind;
use crate::network::TILE_MM;
use crate::units::{Money, Tick};
use crate::world::DenyReason;
use crate::world::economy::ROAD_UPKEEP_PERMILLE_PER_DAY;

/// 街の運賃と、路線ごとに決めた運賃。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fares {
    /// 街の運賃。自分の運賃を決めていない路線は、この運賃を取る。
    city: u16,
    /// 自分の運賃を決めた路線の運賃。
    by_line: BTreeMap<LineId, u16>,
}

impl Fares {
    pub fn new(city: u16) -> Fares {
        Fares {
            city,
            by_line: BTreeMap::new(),
        }
    }

    /// 街の運賃。
    pub fn city(&self) -> u16 {
        self.city
    }

    /// 路線 `line` の運賃。
    pub fn of(&self, line: LineId) -> u16 {
        self.own(line).unwrap_or(self.city)
    }

    /// 路線 `line` が決めた自分の運賃。街の運賃に従うなら `None`。
    pub fn own(&self, line: LineId) -> Option<u16> {
        self.by_line.get(&line).copied()
    }

    /// 自分の運賃を決めた路線の運賃。路線の ID の順に並ぶ。
    pub(crate) fn overrides(&self) -> &BTreeMap<LineId, u16> {
        &self.by_line
    }

    /// どの路線の運賃もこれより安くない額。
    pub fn lowest(&self) -> u16 {
        self.by_line
            .values()
            .fold(self.city, |low, fare| low.min(*fare))
    }

    pub(crate) fn set_city(&mut self, fare: u16) {
        self.city = fare.min(MAX_FARE);
    }

    /// 路線 `line` の運賃を決める。`None` なら街の運賃に従わせる。
    pub fn set(&mut self, line: LineId, fare: Option<u16>) {
        match fare {
            Some(fare) => self.by_line.insert(line, fare.min(MAX_FARE)),
            None => self.by_line.remove(&line),
        };
    }
}

/// 運賃 `first` の路線から運賃 `second` の路線に乗り換えて行くときに、払う運賃の合計。
pub fn journey_fare(first: u16, second: u16) -> u16 {
    first.max(second)
}

/// 路線の 1 日の収支。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineFinance {
    pub line: LineId,
    /// 直近 24 時間の運賃の収入。乗り換えて高いほうの運賃との差を払った分は、乗り換え先の路線に入れる。
    pub fares: Money,
    /// 1 日の維持費。走っている列車かバスと、止まる駅かバス停と、通る線路の分である。
    pub upkeep: Money,
}

impl LineFinance {
    /// 収入から維持費を引いた額。負なら赤字である。
    pub fn net(&self) -> Money {
        self.fares - self.upkeep
    }
}

/// 維持費を路線で分けるときの単位。1 円を、線路の維持費の端数（建設費の ‰ と mm）まで割れる大きさにする。
const UPKEEP_UNIT: i64 = TILE_MM * 1_000;

impl Rail {
    /// 街の運賃と、路線ごとに決めた運賃。
    pub fn fares(&self) -> &Fares {
        &self.fares
    }

    pub(crate) fn set_fare(&mut self, fare: u16) {
        self.fares.set_city(fare);
    }

    /// 路線 `line` の運賃を決める。`None` なら街の運賃に従わせる。鉄道とバスのどちらの路線も指せる。
    pub(crate) fn set_line_fare(
        &mut self,
        line: LineId,
        fare: Option<u16>,
    ) -> Result<(), DenyReason> {
        if !self.has_line(line) {
            return Err(DenyReason::NoSuchLine);
        }
        self.fares.set(line, fare);
        Ok(())
    }

    /// なくなった路線の運賃と、直近 24 時間の数を忘れる。
    pub(crate) fn forget_lost_lines(&mut self) {
        let gone = |ids: &mut dyn Iterator<Item = LineId>| -> BTreeSet<LineId> {
            ids.filter(|l| !self.has_line(*l)).collect()
        };
        let fares = gone(&mut self.fares.by_line.keys().copied());
        let days = gone(&mut self.ride_tally.line_day.keys().copied());
        for l in fares {
            self.fares.set(l, None);
        }
        for l in days {
            self.ride_tally.line_day.remove(&l);
        }
    }

    /// 自分の運賃を決めた路線が、すべてあるか。
    pub(crate) fn fares_are_consistent(&self) -> bool {
        self.fares.by_line.keys().all(|l| self.has_line(*l))
    }

    /// 路線ごとの収支を、鉄道、バスの順に、それぞれ路線の ID の順で返す。いくつかの路線が使う駅、バス停、線路の
    /// 維持費は、使う路線で等しく分ける。どの路線も使わないものは、どの路線にも入れない。駅は建てるのも保つのも
    /// 鉄道のためなので、バスも停まる駅の維持費は鉄道の路線だけで分ける。
    pub fn line_finances(&self, now: Tick) -> Vec<LineFinance> {
        let unique = |stops: &[StationId]| stops.iter().copied().collect::<BTreeSet<_>>();
        let mut stops: Vec<(LineId, BTreeSet<StationId>)> = Vec::new();
        let mut tracks: Vec<BTreeSet<TrackId>> = Vec::new();
        for (id, l) in self.lines() {
            stops.push((id, unique(&l.stations)));
            // 駅の線路は、駅の維持費に含む。
            let open = |t: &TrackId| self.track(*t).is_some_and(|t| t.station.is_none());
            tracks.push(l.path.iter().map(|s| s.track).filter(open).collect());
        }
        for (id, l) in self.bus_lines() {
            let mut own = unique(&l.stops);
            own.retain(|s| s.is_bus());
            stops.push((id, own));
            tracks.push(BTreeSet::new());
        }
        let mut stop_users = BTreeMap::<StationId, i64>::new();
        for s in stops.iter().flat_map(|(_, s)| s) {
            *stop_users.entry(*s).or_default() += 1;
        }
        let mut track_users = BTreeMap::<TrackId, i64>::new();
        for t in tracks.iter().flatten() {
            *track_users.entry(*t).or_default() += 1;
        }
        let mut running = BTreeMap::<LineId, i64>::new();
        for (_, t) in self.trains() {
            *running.entry(t.line).or_default() += TRAIN_UPKEEP_PER_DAY.0;
        }
        for (_, b) in self.buses() {
            *running.entry(b.line).or_default() += BUS_UPKEEP_PER_DAY.0;
        }
        let stop_share = |s: &StationId| {
            let upkeep = if s.is_bus() {
                BUS_STOP_UPKEEP_PER_DAY
            } else {
                ServiceKind::Station.upkeep_per_day()
            };
            upkeep.0 * UPKEEP_UNIT / stop_users[s]
        };
        let track_share = |t: &TrackId| {
            let length = self.track_line(*t).expect("線路がない").length().0;
            RAIL_COST_PER_TILE.0 * length * ROAD_UPKEEP_PERMILLE_PER_DAY / track_users[t]
        };
        stops
            .iter()
            .zip(&tracks)
            .map(|((line, stops), tracks)| {
                let shared: i64 = stops.iter().map(stop_share).sum::<i64>()
                    + tracks.iter().map(track_share).sum::<i64>();
                let upkeep = (shared + UPKEEP_UNIT / 2) / UPKEEP_UNIT
                    + running.get(line).copied().unwrap_or(0);
                LineFinance {
                    line: *line,
                    fares: Money(self.ride_tally.line_last_day(*line, now).1),
                    upkeep: Money(upkeep),
                }
            })
            .collect()
    }
}
