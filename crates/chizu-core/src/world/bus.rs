//! 路線バスを引いて走らせる（設計 3.10 の「路線バス」）。
//!
//! バス停は、遊ぶ人が指した道路のマスのそばの、路肩に停まれる所に置く。バスの路線のコマンドがバス停も一緒に置き、
//! どの路線も使わなくなったバス停は消える。バスは道路を走る移動の主体で、停留所から停留所へ、車と同じ経路探索で走る。
//! 路線の形と乗り降りは [`crate::rail::bus`] にある。

use super::{DenyReason, World};
use crate::id::TripId;
use crate::movement::curb::{LeaveCurb, curb_spot, may_stop};
use crate::movement::{SidewalkPos, drive_paths, drive_ticks};
use crate::network::LaneMode;
use crate::rail::bus::{BUS_DWELL_TICKS, BUS_STOP_COST};
use crate::rail::choice::within;
use crate::rail::line::MAX_LINE_STATIONS;
use crate::rail::{BusState, LineId, StationId, TrainId};
use crate::routing::Graph;
use crate::tile::TilePos;
use crate::units::{LaneOffset, Money, Tick};

/// 指した所からこのマス数のうちにバス停か駅の前があれば、新しく置かずにそれを使う。
const MERGE_TILES: i64 = 4;

/// 区間の時間の見込みに、停まる時間のほかに足す、減速と加速と車線の空き待ちの tick。
const STOP_LOSS_TICKS: u64 = 12;

/// 新しいバスを出すかを確かめる間隔（tick）。
const SPAWN_TICKS: u64 = 10;

/// 車線に空きがなくて出られなかったバスが、確かめ直すまでの tick。
const RETRY_TICKS: u64 = 3;

/// 車線に空きがなくて、この回数だけ続けて出られなかったバスは消す。乗っている人は歩き、新しいバスが最初の停留所から出直す。
const MAX_TRIES: u16 = 400;

/// 指したマスで決まる停留所。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusCall {
    /// 既にあるバス停か駅。
    Existing(StationId),
    /// 新しいバス停と、バスの停まる位置。
    New(SidewalkPos),
}

impl BusCall {
    fn existing(self) -> Option<StationId> {
        match self {
            BusCall::Existing(id) => Some(id),
            BusCall::New(_) => None,
        }
    }
}

impl World {
    /// バスが停留所 `id`（バス停か駅）で停まる路肩の位置。停まれる所がなければ `None`。
    pub fn bus_spot(&self, id: StationId) -> Option<SidewalkPos> {
        let at = self.bus_curb(self.rail.stop_door(&self.network, id)?)?;
        self.clear_of_crossings(at).then_some(at)
    }

    /// マス `at` を指したときの停留所。画面が置く前に位置と断る理由を示すために公開してある。
    pub fn bus_call(&self, at: TilePos) -> Result<BusCall, DenyReason> {
        self.bus_call_moving(at, None)
    }

    /// 停留所 `moving` をマス `at` へ動かすときの、行き先の停留所。少しだけ動かせるよう、動かすバス停にはまとめない。
    pub fn bus_call_moving(
        &self,
        at: TilePos,
        moving: Option<StationId>,
    ) -> Result<BusCall, DenyReason> {
        if let Some(id) = self.rail.station_at(at) {
            return match self.bus_spot(id) {
                Some(_) => Ok(BusCall::Existing(id)),
                None => Err(DenyReason::NoBusStopSpace),
            };
        }
        if !self.owns_tile(at) {
            return Err(DenyReason::NotOwned);
        }
        if self.road_spots(at).next().is_none() {
            return Err(DenyReason::NoBusRoad);
        }
        // 駅やバス停の近くを指したら、いちばん近いものを使う。
        if let Some(id) = self.stop_near(at, moving) {
            return Ok(BusCall::Existing(id));
        }
        // 交差点を避けてずらした先でも確かめる。ずらした位置を指し直しても、同じ停留所になる。
        self.road_spots(at)
            .filter_map(|p| self.bus_curb(p))
            .find(|p| self.clear_of_crossings(*p) && self.owns_tile(p.tile))
            .map(|p| {
                self.stop_near(p.tile, moving)
                    .map_or(BusCall::New(p), BusCall::Existing)
            })
            .ok_or(DenyReason::NoBusStopSpace)
    }

    /// マス `at` の近くの、バスが停まれる駅かバス停のうち、いちばん近いもの。`except` は選ばない。
    fn stop_near(&self, at: TilePos, except: Option<StationId>) -> Option<StationId> {
        let ids = self.rail.stations().map(|(id, _)| id);
        ids.chain(self.rail.bus_stops().map(|(id, _)| id))
            .filter(|id| Some(*id) != except)
            .filter_map(|id| Some((self.bus_spot(id)?.tile, id)))
            .filter(|(t, _)| within(*t, at, MERGE_TILES))
            .min_by_key(|(t, id)| (t.x.abs_diff(at.x).pow(2) + t.y.abs_diff(at.y).pow(2), *id))
            .map(|(_, id)| id)
    }

    fn bus_curb(&self, door: SidewalkPos) -> Option<SidewalkPos> {
        curb_spot(&self.network, door).map(|at| at.on_own_tile(&self.network))
    }

    fn owns_tile(&self, t: TilePos) -> bool {
        t.chunk().is_some_and(|c| self.is_owned(c))
    }

    /// 歩道のある道路のマス `at` の、歩道の上の位置。交差点では、枝ごとに 1 つある。
    fn road_spots(&self, at: TilePos) -> impl Iterator<Item = SidewalkPos> + '_ {
        let around = (-1..=1).flat_map(|x| (-1..=1).map(move |y| (x, y)));
        around
            .filter(|step| *step != (0, 0))
            .map(move |step| SidewalkPos {
                tile: at,
                step,
                along: LaneOffset(0),
            })
            .filter(|p| p.resolve(&self.network).is_some())
    }

    /// 停まる位置 `spots` を順に回る路線の、止まる所ごとの区間の時間の見込み。着けない区間があれば断る。
    fn bus_segments(
        &mut self,
        spots: &[SidewalkPos],
        looped: bool,
    ) -> Result<Vec<u32>, DenyReason> {
        self.sync_router();
        let n = spots.len();
        // 止まる所は 2 番目の停留所から始まり、最初の停留所で終わる。
        let calls: Vec<usize> = if looped {
            (1..n).chain([0]).collect()
        } else {
            (1..n).chain((0..n - 1).rev()).collect()
        };
        // `calls` の最後が最初の停留所なので、区間 k は calls[k] から calls[k + 1] までである。
        let pairs: Vec<(SidewalkPos, SidewalkPos)> = (0..calls.len())
            .map(|k| (spots[calls[k]], spots[calls[(k + 1) % calls.len()]]))
            .collect();
        drive_ticks(&self.network, &mut self.router.router, &pairs)
            .into_iter()
            .map(|s| {
                let ticks = s.ok_or(DenyReason::NoBusRoute)? + BUS_DWELL_TICKS + STOP_LOSS_TICKS;
                Ok(u32::try_from(ticks).unwrap_or(u32::MAX))
            })
            .collect()
    }

    fn call_spot(&self, call: BusCall) -> Result<SidewalkPos, DenyReason> {
        match call {
            BusCall::New(at) => Ok(at),
            BusCall::Existing(id) => self.bus_spot(id).ok_or(DenyReason::NoBusStopSpace),
        }
    }

    /// 停留所を決める。新しいバス停なら置いて、費用を払う。
    fn settle_call(&mut self, call: BusCall) -> StationId {
        match call {
            BusCall::Existing(id) => id,
            BusCall::New(at) => {
                self.money = self.money - BUS_STOP_COST;
                self.rail.add_bus_stop(at)
            }
        }
    }

    fn can_pay_stops(&self, calls: &[BusCall]) -> Result<(), DenyReason> {
        let new = calls.iter().filter(|c| c.existing().is_none()).count();
        let cost = Money(BUS_STOP_COST.0 * i64::try_from(new).expect("バス停が多すぎる"));
        if new > 0 && self.money < cost {
            return Err(DenyReason::NotEnoughMoney);
        }
        Ok(())
    }

    pub(super) fn create_bus_line(&mut self, from: TilePos, to: TilePos) -> Result<(), DenyReason> {
        let calls = [self.bus_call(from)?, self.bus_call(to)?];
        // 近すぎる 2 か所は、置くと 1 つのバス停にまとまる所である。
        let same = match calls {
            [BusCall::New(a), BusCall::New(b)] => within(a.tile, b.tile, MERGE_TILES),
            [a, b] => a == b,
        };
        self.rail.check_bus_line(same)?;
        let spots = [self.call_spot(calls[0])?, self.call_spot(calls[1])?];
        let segments = self.bus_segments(&spots, false)?;
        self.can_pay_stops(&calls)?;
        let stops = calls.map(|c| self.settle_call(c)).to_vec();
        self.rail.create_bus_line(stops, segments);
        Ok(())
    }

    pub(super) fn extend_bus_line(&mut self, line: LineId, at: TilePos) -> Result<(), DenyReason> {
        let old = self.rail.bus_line(line).ok_or(DenyReason::NoSuchLine)?;
        let mut stops = old.stops.clone();
        let call = self.bus_call(at)?;
        let closes = self.rail.check_extend_bus_line(line, call.existing())?;
        let mut spots = self.spots_of(&stops)?;
        if !closes {
            spots.push(self.call_spot(call)?);
        }
        let segments = self.bus_segments(&spots, closes)?;
        self.can_pay_stops(&[call])?;
        if !closes {
            stops.push(self.settle_call(call));
        }
        let gone = self
            .rail
            .reshape_bus_line(line, stops, closes, segments, None);
        self.forget_bus_trips(gone);
        Ok(())
    }

    /// 停留所 `stop` に停まるバスの路線と、その停留所の並び。どの路線も停まらなければ断る。
    fn lines_at(&self, stop: StationId) -> Result<Vec<(LineId, Vec<StationId>, bool)>, DenyReason> {
        let lines: Vec<_> = self
            .rail
            .bus_lines()
            .filter(|(_, l)| l.stops.contains(&stop))
            .map(|(id, l)| (id, l.stops.clone(), l.looped))
            .collect();
        if lines.is_empty() {
            return Err(DenyReason::NoSuchStation);
        }
        Ok(lines)
    }

    pub(super) fn move_bus_stop(&mut self, stop: StationId, at: TilePos) -> Result<(), DenyReason> {
        let lines = self.lines_at(stop)?;
        let call = self.bus_call_moving(at, Some(stop))?;
        let taken = |id| lines.iter().any(|(_, stops, _)| stops.contains(&id));
        let to = self.call_spot(call)?;
        if call.existing().is_some_and(taken) || self.bus_spot(stop) == Some(to) {
            return Err(DenyReason::StationInLine);
        }
        let mut plans = Vec::new();
        for (id, stops, looped) in lines {
            let mut spots = Vec::new();
            for s in &stops {
                spots.push(if *s == stop {
                    to
                } else {
                    self.bus_spot(*s).ok_or(DenyReason::NoBusStopSpace)?
                });
            }
            plans.push((id, stops, looped, self.bus_segments(&spots, looped)?));
        }
        self.can_pay_stops(&[call])?;
        // バス停は同じ ID のまま動かし、待っている人や乗っている人が降りる所を保つ。
        let new = match call {
            BusCall::New(spot) if stop.is_bus() => {
                self.money = self.money - BUS_STOP_COST;
                self.rail.move_bus_stop(stop, spot);
                stop
            }
            _ => self.settle_call(call),
        };
        for (id, mut stops, looped, segments) in plans {
            for s in stops.iter_mut().filter(|s| **s == stop) {
                *s = new;
            }
            let gone = self
                .rail
                .reshape_bus_line(id, stops, looped, segments, Some((stop, new)));
            self.forget_bus_trips(gone);
        }
        self.rail.sweep_bus_stops();
        Ok(())
    }

    pub(super) fn insert_bus_stop(
        &mut self,
        line: LineId,
        after_index: u8,
        at: TilePos,
    ) -> Result<(), DenyReason> {
        let old = self.rail.bus_line(line).ok_or(DenyReason::NoSuchLine)?;
        let (mut stops, looped) = (old.stops.clone(), old.looped);
        let after = usize::from(after_index);
        if after >= stops.len() {
            return Err(DenyReason::NoSuchStation);
        }
        let call = self.bus_call(at)?;
        if call.existing().is_some_and(|s| stops.contains(&s)) {
            return Err(DenyReason::StationInLine);
        }
        if stops.len() >= MAX_LINE_STATIONS {
            return Err(DenyReason::LineLimit);
        }
        let mut spots = self.spots_of(&stops)?;
        spots.insert(after + 1, self.call_spot(call)?);
        let segments = self.bus_segments(&spots, looped)?;
        self.can_pay_stops(&[call])?;
        stops.insert(after + 1, self.settle_call(call));
        let gone = self
            .rail
            .reshape_bus_line(line, stops, looped, segments, None);
        self.forget_bus_trips(gone);
        Ok(())
    }

    pub(super) fn remove_bus_stop(&mut self, stop: StationId) -> Result<(), DenyReason> {
        let mut plans = Vec::new();
        for (id, mut stops, looped) in self.lines_at(stop)? {
            stops.retain(|s| *s != stop);
            if stops.len() < 2 {
                return Err(DenyReason::TooFewStops);
            }
            let looped = looped && stops.len() > 2;
            let spots = self.spots_of(&stops)?;
            let segments = self.bus_segments(&spots, looped)?;
            plans.push((id, stops, looped, segments));
        }
        for (id, stops, looped, segments) in plans {
            let gone = self
                .rail
                .reshape_bus_line(id, stops, looped, segments, None);
            self.forget_bus_trips(gone);
        }
        self.rail.sweep_bus_stops();
        Ok(())
    }

    fn spots_of(&self, stops: &[StationId]) -> Result<Vec<SidewalkPos>, DenyReason> {
        let spot = |s: &StationId| self.bus_spot(*s).ok_or(DenyReason::NoBusStopSpace);
        stops.iter().map(spot).collect()
    }

    pub(super) fn remove_bus_line(&mut self, line: LineId) -> Result<(), DenyReason> {
        let gone = self.rail.remove_bus_line(line)?;
        self.forget_bus_trips(gone);
        Ok(())
    }

    /// 消えたバスの移動を道路から外す。
    fn forget_bus_trips(&mut self, trips: Vec<TripId>) {
        for t in trips {
            self.trips.cancel(t);
        }
    }

    /// 道路か駅が変わったあとに、停まれなくなった停留所を路線から外す。残りが 2 つに満たない路線と、着けない区間ができた
    /// 路線はなくす。
    pub(super) fn prune_bus_lines(&mut self) {
        let lines: Vec<(LineId, Vec<StationId>, bool)> = self
            .rail
            .bus_lines()
            .map(|(id, l)| (id, l.stops.clone(), l.looped))
            .collect();
        for (id, stops, looped) in lines {
            let left: Vec<StationId> = stops
                .iter()
                .copied()
                .filter(|s| self.bus_spot(*s).is_some())
                .collect();
            let looped = looped && left.len() > 2;
            let segments = match self.spots_of(&left) {
                Ok(spots) if spots.len() >= 2 => self.bus_segments(&spots, looped).ok(),
                _ => None,
            };
            let gone = match segments {
                None => self.rail.remove_bus_line(id).expect("路線がない"),
                Some(_) if left == stops => Vec::new(),
                Some(s) => self.rail.reshape_bus_line(id, left, looped, s, None),
            };
            self.forget_bus_trips(gone);
        }
        self.rail.sweep_bus_stops();
    }

    /// 1 tick ぶんのバスの処理。着いたバスの乗り降りをし、時間の来たバスを次の停留所へ走らせ、足りないバスを出す。
    pub(super) fn update_buses(&mut self) {
        let now = self.tick.0;
        let ids: Vec<TrainId> = self.rail.buses().map(|(id, _)| id).collect();
        for id in ids {
            let b = *self.rail.bus(id).expect("バスがない");
            match b.state {
                BusState::Driving => {
                    if self.trips.at_curb(b.trip) {
                        self.rail.bus_arrives(id, now);
                    }
                }
                BusState::Stopped { until, .. } if until <= now => self.send_bus(id),
                BusState::Stopped { .. } => {}
            }
        }
        if now.is_multiple_of(SPAWN_TICKS) {
            let lines: Vec<LineId> = self.rail.bus_lines().map(|(id, _)| id).collect();
            for line in lines {
                if let Some(at) = self
                    .rail
                    .wants_bus(line, now)
                    .and_then(|s| self.bus_spot(s))
                {
                    let trip = self.trips.spawn_bus(at, self.tick);
                    self.rail.add_bus(line, trip, now);
                }
            }
        }
    }

    /// `until` より前に停留所を出そうなバスの、出発と行き先の位置。経路を先に探すための見込みである。
    pub(super) fn bus_legs_before(&self, until: Tick) -> Vec<(SidewalkPos, SidewalkPos)> {
        self.rail
            .bus_next_stops()
            .filter(|(b, _, _)| match b.state {
                BusState::Stopped { until: at, .. } => at < until.0,
                BusState::Driving => self
                    .trips
                    .arrives_before(b.trip, Tick(until.0.saturating_sub(BUS_DWELL_TICKS))),
            })
            .filter_map(|(b, here, next)| {
                let here = self.trips.curb_at(b.trip).or_else(|| self.bus_spot(here));
                Some((here?, self.bus_spot(next)?))
            })
            .collect()
    }

    /// 停まっているバスを、次の停留所へ走らせる。要らなくなったバスと、出られなくなったバスは消す。
    fn send_bus(&mut self, id: TrainId) {
        let now = self.tick.0;
        let trip = self.rail.bus(id).expect("バスがない").trip;
        if self.rail.bus_retires(id) {
            self.retire_bus(id);
            return;
        }
        let Some(next) = self.rail.bus_ready(id, now) else {
            return;
        };
        let here = self.trips.curb_at(trip).expect("停まっているバスがいない");
        let safe = may_stop(&self.network, here) && self.clear_of_crossings(here);
        let left = match self.bus_spot(next).filter(|_| safe) {
            Some(to) => {
                let router = &mut self.router.router;
                self.trips
                    .leave_curb(&self.network, router, trip, (to, true), self.tick)
            }
            None => LeaveCurb::NoRoute,
        };
        match left {
            LeaveCurb::Left => self.rail.bus_departs(id, now),
            LeaveCurb::Blocked if self.rail.bus_retries(id, now + RETRY_TICKS) < MAX_TRIES => {}
            LeaveCurb::Blocked | LeaveCurb::NoRoute => self.retire_bus(id),
        }
    }

    fn retire_bus(&mut self, id: TrainId) {
        let gone = self.rail.drop_bus(id);
        self.forget_bus_trips(gone.into_iter().collect());
    }

    /// 移動 `trip` がバスなら、バスを消して `true` を返す。乗っていた人は、向かっていた停留所から歩く。
    pub(super) fn end_bus(&mut self, trip: TripId) -> bool {
        match self.rail.bus_of(trip) {
            Some(id) => self.rail.drop_bus(id).is_some(),
            None => false,
        }
    }

    /// バスの路線 `id` の、止まる所ごとの、次の停留所までバスが通る道。停留所と通る交差点のマスを順に並べる。
    /// 画面に路線を描くのに使う。状態は変えない。
    pub fn bus_line_paths(&self, id: LineId) -> Vec<Vec<TilePos>> {
        let Some(line) = self.rail.bus_line(id) else {
            return Vec::new();
        };
        let spots: Vec<Option<SidewalkPos>> = line
            .calls()
            .iter()
            .map(|c| self.bus_spot(c.station))
            .collect();
        let next = spots.iter().cycle().skip(1);
        let pairs: Vec<_> = spots.iter().zip(next).map(|(a, b)| a.zip(*b)).collect();
        let router = &self.router.router;
        if router.version() == self.network.version() {
            drive_paths(&self.network, router.bus_graph(), &pairs)
        } else {
            let own = Graph::build(&self.network, LaneMode::Car);
            drive_paths(&self.network, &own, &pairs)
        }
    }
}

#[cfg(test)]
mod tests;
