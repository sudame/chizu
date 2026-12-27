//! 路線バス（設計 3.10 の「路線バス」）。
//!
//! バスは鉄道と同じ「駅、路線、乗る人」の仕組みに乗る。バス停とバスの路線とバスの ID は、駅と路線と列車の ID と同じ型で、
//! 添え字のいちばん上のビット（[`BUS_ID`]）で見分ける。線路の網と列車の側の表には、この添え字の行はない。
//! こうすると、駅の組の表（[`super::choice`]）、待ち行列と乗り換え（[`super::rider`]）、運賃を、鉄道とバスで分けずに
//! 使える。バスの路線は駅にも止まれるので、駅でバスと列車を乗り換えられる。
//!
//! 車両は、道路を走る移動の主体（[`crate::movement::Trip`]）である。車線の上を他の車と一緒に走るので、渋滞に巻き込まれる。
//! 停留所では車線を外れて路肩に停まる（[`crate::movement::curb`]）。走らせるのは `World` の側（`world/bus.rs`）で、ここは
//! 路線の形と、乗り降りと、間を空ける決まりだけを持つ。
//!
//! 路線の止まる所は 2 番目の停留所から並べ、最後の要素を最初の停留所にする（[`BusLine::calls`]）。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::choice::{StopInfo, line_stops_of};
use super::crowd::{LineCrowd, SlotTicks};
use super::door::{StationDoors, station_doors};
use super::line::{MAX_LINE_STATIONS, MAX_LINES};
use super::rider::{ExitFrom, TRAIN_CAPACITY, mix};
use super::{LineId, Rail, RiderId, StationId, TrainId};
use crate::id::TripId;
use crate::movement::SidewalkPos;
use crate::network::{Arena, ArenaId, Network};
use crate::state_hash::{StateHash, StateHasher};
use crate::units::Money;
use crate::world::DenyReason;

/// バス停、バスの路線、バスの ID の添え字に立てるビット。
pub const BUS_ID: u32 = 1 << 31;

/// バスの定員（人）。日本の大型の路線バスと同じである。
pub const BUS_CAPACITY: usize = 80;

/// 混み具合（[`LineCrowd`]）は列車の定員に対する人数で持つので、バスの人数はこの倍率で列車の人数に直して測る。
const CROWD_SCALE: usize = TRAIN_CAPACITY / BUS_CAPACITY;
const _: () = assert!(CROWD_SCALE * BUS_CAPACITY == TRAIN_CAPACITY);

/// 停留所に停まる時間（tick）。乗り降りが多ければ延ばす。
pub const BUS_DWELL_TICKS: u64 = 8;

/// 停まる時間を延ばすときの、1 tick に乗り降りできる人数。
pub const BUS_BOARDINGS_PER_TICK: usize = 2;

/// 停留所 1 つを置く費用。
pub const BUS_STOP_COST: Money = Money(200);

/// 停留所 1 つの 1 日の維持費。
pub const BUS_STOP_UPKEEP_PER_DAY: Money = Money(5);

/// バス 1 台の 1 日の維持費。
pub const BUS_UPKEEP_PER_DAY: Money = Money(300);

/// 新しい路線を走らせる台数。引いたらすぐに走り出すようにする。
pub const NEW_LINE_BUSES: u8 = 2;

/// バス停まで歩く範囲（マス）。320m である。駅（[`super::choice::STATION_WALK_RADIUS`]）より狭い。
pub const BUS_WALK_RADIUS: i64 = 40;

impl StationId {
    /// 駅でなくバス停か。
    pub fn is_bus(self) -> bool {
        self.index & BUS_ID != 0
    }
}

impl LineId {
    /// 鉄道でなくバスの路線か。
    pub fn is_bus(self) -> bool {
        self.index & BUS_ID != 0
    }
}

impl TrainId {
    /// 列車でなくバスか。
    pub fn is_bus(self) -> bool {
        self.index & BUS_ID != 0
    }
}

/// 外に見せる ID の添え字に [`BUS_ID`] を立てる表。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct BusArena<I, T>(Arena<I, T>);

impl<I: ArenaId, T> BusArena<I, T> {
    fn new() -> Self {
        BusArena(Arena::new())
    }

    fn outer(id: I) -> I {
        let (index, generation) = id.parts();
        I::from_parts(index | BUS_ID, generation)
    }

    fn inner(id: I) -> Option<I> {
        let (index, generation) = id.parts();
        (index & BUS_ID != 0).then(|| I::from_parts(index & !BUS_ID, generation))
    }

    fn insert(&mut self, value: T) -> I {
        Self::outer(self.0.insert(value))
    }

    fn get(&self, id: I) -> Option<&T> {
        self.0.get(Self::inner(id)?)
    }

    fn get_mut(&mut self, id: I) -> Option<&mut T> {
        self.0.get_mut(Self::inner(id)?)
    }

    fn remove(&mut self, id: I) -> Option<T> {
        self.0.remove(Self::inner(id)?)
    }

    fn iter(&self) -> impl Iterator<Item = (I, &T)> {
        self.0.iter().map(|(id, v)| (Self::outer(id), v))
    }
}

/// バスの路線。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusLine {
    /// 停まるバス停か駅の順。環状の路線では、最後の次は最初である。
    pub stops: Vec<StationId>,
    pub looped: bool,
    /// 遊ぶ人が決めた台数。
    pub buses: u8,
    /// 止まる所ごとの、着いてから次に着くまでの時間（tick）。走って測った値を混ぜる。
    seg_ticks: Vec<u32>,
    /// 引いたときの、道の形だけからの見込み。乗り換えの進路はこれで絞る。測った値で絞ると、表を作り直した時点によって
    /// 選び方が変わり、保存した所から続けた街が食い違う。
    free_ticks: Vec<u32>,
    /// 時間帯ごとの、ふだんの区間の時間。
    slot_ticks: SlotTicks,
    /// 止まる所ごとの、次までの区間のふだんの混み具合。人数は `CROWD_SCALE` 倍して測る。
    crowd: LineCrowd,
    /// 止まる所の番号ごとの、最後にバスが出た tick。
    departed: BTreeMap<u32, u64>,
}

impl BusLine {
    /// 止まる所を、1 周ぶん進む順に並べたもの。
    pub fn calls(&self) -> Vec<StopInfo> {
        calls_of(&self.stops, self.looped)
    }

    pub fn segment_ticks(&self) -> &[u32] {
        &self.seg_ticks
    }

    pub fn free_ticks(&self) -> &[u32] {
        &self.free_ticks
    }

    /// 時間帯 `slot` に走る区間ごとの時間の見込み。測った日のない時間帯では、いまの値を使う。
    pub fn ticks_at(&self, slot: usize) -> Vec<u32> {
        let at = |(k, now): (usize, &u32)| self.slot_ticks.expected(k, slot).unwrap_or(*now);
        self.seg_ticks.iter().enumerate().map(at).collect()
    }

    pub fn crowd(&self) -> &LineCrowd {
        &self.crowd
    }

    /// 測った値を混ぜた 1 周の時間（tick）。
    pub fn round_trip_ticks(&self) -> u64 {
        self.seg_ticks.iter().map(|t| u64::from(*t)).sum()
    }

    /// 運転間隔の見込み（tick）。バスがなければ `None`。
    pub fn headway_ticks(&self) -> Option<u64> {
        let n = u64::from(self.buses);
        (n > 0).then(|| self.round_trip_ticks() / n)
    }

    /// 最初の停留所の、止まる所の番号。
    fn home(&self) -> u32 {
        u32::try_from(self.seg_ticks.len() - 1).expect("止まる所が多すぎる")
    }

    /// 止まる所 `k` から、前のバスが出てから空ける tick。折り返す所と環状の路線の最初の所では間隔をならし、途中では
    /// 続いて走る組をほどくだけにする。空ける時間の和は 1 周より短いので、バスはこれで止まり続けない。
    fn gap(&self, k: u32, calls: &[StopInfo]) -> u64 {
        let headway = self.headway_ticks().unwrap_or(0);
        if calls[k as usize].terminal || k == self.home() {
            headway * 4 / 5
        } else {
            headway * 2 / 5
        }
    }
}

/// バスの様子。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BusState {
    /// `next` の停留所へ走っている。
    Driving,
    /// `next` の停留所に停まっている。`until` より前には出ない。
    /// `tries` は、車線に空きがなくて続けて出られなかった回数である。
    Stopped { until: u64, tries: u16 },
}

/// バス。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bus {
    pub line: LineId,
    /// 道路を走る移動の主体。停まっているあいだも同じである。
    pub trip: TripId,
    /// 向かっているか停まっている、止まる所の番号。
    pub next: u32,
    pub state: BusState,
    /// 前に着いた止まる所の番号と tick。区間の時間を測るのに使う。
    last: Option<(u32, u64)>,
}

/// バス停とバスの路線とバス。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Buses {
    /// 路肩に停まる位置。乗る人は、同じ所の歩道で待つ。道路のどちら向きのバスもここに停まる。
    stops: BusArena<StationId, SidewalkPos>,
    lines: BusArena<LineId, BusLine>,
    buses: BusArena<TrainId, Bus>,
}

impl Default for Buses {
    fn default() -> Self {
        Buses {
            stops: BusArena::new(),
            lines: BusArena::new(),
            buses: BusArena::new(),
        }
    }
}

impl Buses {
    /// 一度もバスの路線を引いていないか。
    pub(super) fn is_unused(&self) -> bool {
        self.stops.0.is_unused() && self.lines.0.is_unused() && self.buses.0.is_unused()
    }
}

fn calls_of(stops: &[StationId], looped: bool) -> Vec<StopInfo> {
    let mut calls = line_stops_of(stops, looped);
    if looped {
        // 往復の路線と同じく、最初の停留所を最後にする。
        calls.rotate_left(1);
    }
    calls
}

/// 止まる所の並び `calls` で、停留所 `from` から向き `dir` に乗り、`to` で降りられるなら、乗る所と降りる所の番号。
fn direct(calls: &[StopInfo], from: StationId, to: StationId, dir: u8) -> Option<(usize, usize)> {
    if from == to {
        return None;
    }
    let m = calls.len();
    let k = calls
        .iter()
        .position(|c| c.station == from && c.board_dir == dir)?;
    for d in 1..m {
        let j = (k + d) % m;
        if calls[j].station == to {
            return Some((k, j));
        }
        if calls[j].terminal {
            return None;
        }
    }
    None
}

/// 止まる所 `c` に着くバスの向き。終点では、折り返す前の向きになる。
fn arrival_dir(c: &StopInfo) -> u8 {
    if c.terminal {
        1 - c.board_dir
    } else {
        c.board_dir
    }
}

/// 列車かバスの定員。
pub fn capacity(line: LineId) -> usize {
    if line.is_bus() {
        BUS_CAPACITY
    } else {
        TRAIN_CAPACITY
    }
}

impl Rail {
    pub fn bus_lines(&self) -> impl Iterator<Item = (LineId, &BusLine)> {
        self.bus.lines.iter()
    }

    pub fn bus_line(&self, id: LineId) -> Option<&BusLine> {
        self.bus.lines.get(id)
    }

    /// バス停と、バスの停まる位置。駅は入らない。
    pub fn bus_stops(&self) -> impl Iterator<Item = (StationId, SidewalkPos)> + '_ {
        self.bus.stops.iter().map(|(id, at)| (id, *at))
    }

    pub fn buses(&self) -> impl Iterator<Item = (TrainId, &Bus)> {
        self.bus.buses.iter()
    }

    pub fn bus(&self, id: TrainId) -> Option<&Bus> {
        self.bus.buses.get(id)
    }

    /// 路線 `id` を走っているバスの数。
    pub fn buses_on(&self, id: LineId) -> usize {
        self.buses().filter(|(_, b)| b.line == id).count()
    }

    /// 鉄道の路線かバスの路線があるか。
    pub fn has_lines(&self) -> bool {
        self.lines.iter().next().is_some() || self.bus.lines.iter().next().is_some()
    }

    /// 駅かバス停の出入口。乗る人はこのどれかまで歩く。面した道路がなければ空である。バス停は 1 つだけ持つ。
    pub fn stop_doors(&self, net: &Network, id: StationId) -> StationDoors {
        if id.is_bus() {
            let at = self.bus.stops.get(id);
            at.filter(|at| at.resolve(net).is_some())
                .copied()
                .into_iter()
                .collect()
        } else {
            let station = self.stations.get(id);
            station.map_or_else(StationDoors::new, |s| station_doors(net, &s.site()))
        }
    }

    /// 駅かバス停の出入口の 1 つ目。駅なら駅舎の側で、そちらが道路に面していなければ反対側である。
    pub fn stop_door(&self, net: &Network, id: StationId) -> Option<SidewalkPos> {
        self.stop_doors(net, id).first().copied()
    }

    pub(super) fn has_stop(&self, id: StationId) -> bool {
        self.stations.get(id).is_some() || self.bus.stops.get(id).is_some()
    }

    pub(super) fn has_line(&self, id: LineId) -> bool {
        self.lines.get(id).is_some() || self.bus.lines.get(id).is_some()
    }

    pub(super) fn has_vehicle(&self, id: TrainId) -> bool {
        self.trains.get(id).is_some() || self.bus.buses.get(id).is_some()
    }

    pub(super) fn bus_direct(
        &self,
        line: LineId,
        from: StationId,
        to: StationId,
        dir: u8,
    ) -> Option<(usize, usize)> {
        direct(&self.bus.lines.get(line)?.calls(), from, to, dir)
    }

    /// 向かっているか停まっている停留所。
    pub fn bus_target(&self, id: TrainId) -> Option<StationId> {
        let b = self.bus.buses.get(id)?;
        let calls = self.bus.lines.get(b.line)?.calls();
        calls.get(b.next as usize).map(|c| c.station)
    }

    /// バス停を置く。
    pub(crate) fn add_bus_stop(&mut self, at: SidewalkPos) -> StationId {
        self.bus.stops.insert(at)
    }

    /// バス停 `id` を動かす。待っている人は、停留所と一緒に移る。
    pub(crate) fn move_bus_stop(&mut self, id: StationId, at: SidewalkPos) {
        *self.bus.stops.get_mut(id).expect("バス停がない") = at;
    }

    /// 停留所 2 つを結ぶ路線を引けるか。
    pub(crate) fn check_bus_line(&self, same: bool) -> Result<(), DenyReason> {
        if same {
            return Err(DenyReason::StationInLine);
        }
        if self.bus.lines.iter().count() >= MAX_LINES {
            return Err(DenyReason::LineLimit);
        }
        Ok(())
    }

    /// 停留所 `stops` を往復する路線を作る。`segments` は区間の時間の見込みである。
    pub(crate) fn create_bus_line(&mut self, stops: Vec<StationId>, segments: Vec<u32>) -> LineId {
        self.bus.lines.insert(BusLine {
            crowd: LineCrowd::new(segments.len()),
            slot_ticks: SlotTicks::new(segments.len()),
            free_ticks: segments.clone(),
            stops,
            looped: false,
            buses: NEW_LINE_BUSES,
            seg_ticks: segments,
            departed: BTreeMap::new(),
        })
    }

    /// 路線の終点の先に `stop` を足したときの、停留所の並びと、環状になるか。`stop` が `None` なら新しいバス停である。
    /// 最初の停留所を指せば環状にする。2 つだけの路線は、環状にしても往復と変わらないので断る。
    pub(crate) fn check_extend_bus_line(
        &self,
        id: LineId,
        stop: Option<StationId>,
    ) -> Result<bool, DenyReason> {
        let line = self.bus.lines.get(id).ok_or(DenyReason::NoSuchLine)?;
        let closes = stop == Some(line.stops[0]) && line.stops.len() > 2;
        if !closes && stop.is_some_and(|s| line.stops.contains(&s)) {
            return Err(DenyReason::StationInLine);
        }
        if line.looped || (!closes && line.stops.len() >= MAX_LINE_STATIONS) {
            return Err(DenyReason::LineLimit);
        }
        Ok(closes)
    }

    /// 路線 `id` の停留所の並びを替える。走っているバスは、同じ停留所へ同じ向きに向かう所へ移す。向かう停留所が
    /// なくなったバスは消す。乗れなくなった人と降りられなくなった人は歩く。`moved` は、代わりに停まるようになった
    /// 停留所の、前と後である。前の停留所へ向かうバスは、後の停留所に着いたものとする。
    pub(crate) fn reshape_bus_line(
        &mut self,
        id: LineId,
        stops: Vec<StationId>,
        looped: bool,
        segments: Vec<u32>,
        moved: Option<(StationId, StationId)>,
    ) -> Vec<TripId> {
        let before = self.bus.lines.get(id).expect("路線がない").calls();
        let after = calls_of(&stops, looped);
        assert_eq!(after.len(), segments.len(), "区間の数が合わない");
        let place = |k: u32| -> Option<u32> {
            let c = &before[k as usize];
            let to = match moved {
                Some((old, new)) if old == c.station => new,
                _ => c.station,
            };
            let same = |x: &StopInfo| x.station == to;
            let i = after
                .iter()
                .position(|x| same(x) && arrival_dir(x) == arrival_dir(c))
                .or_else(|| after.iter().position(same))?;
            Some(u32::try_from(i).expect("止まる所が多すぎる"))
        };
        // 乗っている人が降りる所は前の並びから求めるので、並びを替える前に消す。
        let mut gone = Vec::new();
        for bus in self.bus_ids(id) {
            let b = self.bus.buses.get_mut(bus).expect("バスがない");
            match place(b.next) {
                Some(k) => {
                    b.next = k;
                    b.last = None;
                }
                None => gone.extend(self.drop_bus(bus)),
            }
        }
        let line = self.bus.lines.get_mut(id).expect("路線がない");
        line.stops = stops;
        line.looped = looped;
        line.crowd = LineCrowd::new(segments.len());
        line.slot_ticks = SlotTicks::new(segments.len());
        line.free_ticks.clone_from(&segments);
        line.seg_ticks = segments;
        line.departed.clear();
        self.settle_riders();
        self.settle_bus_riders();
        gone
    }

    fn bus_ids(&self, line: LineId) -> Vec<TrainId> {
        let on = |(id, b): (TrainId, &Bus)| (b.line == line).then_some(id);
        self.buses().filter_map(on).collect()
    }

    /// 路線をなくし、消えたバスの移動を返す。どの路線も使わなくなったバス停も消す。
    pub(crate) fn remove_bus_line(&mut self, id: LineId) -> Result<Vec<TripId>, DenyReason> {
        self.bus.lines.get(id).ok_or(DenyReason::NoSuchLine)?;
        let mut gone = Vec::new();
        for bus in self.bus_ids(id) {
            gone.extend(self.drop_bus(bus));
        }
        self.bus.lines.remove(id);
        self.settle_riders();
        self.sweep_bus_stops();
        Ok(gone)
    }

    /// どの路線も使わないバス停を消す。
    pub(crate) fn sweep_bus_stops(&mut self) {
        let lines = &self.bus.lines;
        let used = |s: StationId| lines.iter().any(|(_, l)| l.stops.contains(&s));
        let idle: Vec<StationId> = self
            .bus
            .stops
            .iter()
            .map(|(id, _)| id)
            .filter(|s| !used(*s))
            .collect();
        for s in idle {
            self.bus.stops.remove(s);
        }
    }

    pub(crate) fn set_line_buses(&mut self, id: LineId, buses: u8) -> Result<(), DenyReason> {
        let line = self.bus.lines.get_mut(id).ok_or(DenyReason::NoSuchLine)?;
        line.buses = buses;
        Ok(())
    }

    /// 路線 `id` の最初の停留所から、いま新しいバスを出せるなら、その停留所を返す。台数に足りず、最初の停留所にこの路線の
    /// バスがいなく、前のバスが出てから運転間隔の 2/5 がたっているときである。運転間隔がまるごとたつのを待つと、その前に次の
    /// バスが着くので、台数を増やしてもいつまでも出せない。間隔は、出したバスを停留所で待たせてならす。
    pub(crate) fn wants_bus(&self, id: LineId, now: u64) -> Option<StationId> {
        let line = self.bus.lines.get(id)?;
        let home = line.home();
        let (mut running, mut busy) = (0, false);
        for (_, b) in self.buses().filter(|(_, b)| b.line == id) {
            running += 1;
            busy |= b.next == home && b.state != BusState::Driving;
        }
        let spaced = line
            .departed
            .get(&home)
            .is_none_or(|t| now.saturating_sub(*t) >= line.headway_ticks().unwrap_or(0) * 2 / 5);
        (running < usize::from(line.buses) && !busy && spaced).then(|| line.stops[0])
    }

    /// 最初の停留所の路肩に置いた移動 `trip` を、路線 `line` の新しいバスにする。
    pub(crate) fn add_bus(&mut self, line: LineId, trip: TripId, now: u64) {
        let next = self.bus.lines.get(line).expect("路線がない").home();
        let id = self.bus.buses.insert(Bus {
            line,
            trip,
            next,
            state: BusState::Driving,
            last: None,
        });
        self.bus_arrives(id, now);
    }

    /// バス `id` が、向かっていた停留所に着いた。乗り降りして、停まる時間を決める。終点ではみな降りる。
    pub(crate) fn bus_arrives(&mut self, id: TrainId, now: u64) {
        let b = *self.bus.buses.get(id).expect("バスがない");
        let line = self.bus.lines.get_mut(b.line).expect("路線がない");
        let calls = line.calls();
        let m = u32::try_from(calls.len()).expect("止まる所が多すぎる");
        if let Some((prev, at)) = b.last
            && (prev + 1) % m == b.next
        {
            let took = u32::try_from(now.saturating_sub(at)).unwrap_or(u32::MAX);
            let seg = &mut line.seg_ticks[prev as usize];
            *seg = mix(*seg, took);
            line.slot_ticks.measure(prev as usize, at, took);
        }
        let c = calls[b.next as usize];
        // ここで消えるバスには乗せない。
        let moved = self.exchange_if(id, b.line, c, now, !self.bus_ends_here(id));
        let busy = moved.div_ceil(BUS_BOARDINGS_PER_TICK) as u64;
        let b = self.bus.buses.get_mut(id).expect("バスがない");
        b.last = Some((b.next, now));
        b.state = BusState::Stopped {
            until: now + busy.max(BUS_DWELL_TICKS),
            tries: 0,
        };
    }

    /// 停まっているバス `id` が出てよいなら、次に向かう停留所を返す。
    pub(crate) fn bus_ready(&self, id: TrainId, now: u64) -> Option<StationId> {
        let b = self.bus.buses.get(id)?;
        let BusState::Stopped { until, .. } = b.state else {
            return None;
        };
        let line = self.bus.lines.get(b.line)?;
        let calls = line.calls();
        let spaced = line
            .departed
            .get(&b.next)
            .is_none_or(|t| now.saturating_sub(*t) >= line.gap(b.next, &calls));
        (now >= until && spaced).then(|| calls[(b.next as usize + 1) % calls.len()].station)
    }

    /// バスごとの、いま向かっているか停まっている停留所と、その次に向かう停留所。
    pub(crate) fn bus_next_stops(&self) -> impl Iterator<Item = (&Bus, StationId, StationId)> {
        self.bus.buses.iter().filter_map(|(_, b)| {
            let calls = self.bus.lines.get(b.line)?.calls();
            let at = |k: usize| calls[k % calls.len()].station;
            Some((b, at(b.next as usize), at(b.next as usize + 1)))
        })
    }

    /// バス `id` が、車線に空きがなくて出られなかった。`until` にまた試す。続けて出られなかった回数を返す。
    pub(crate) fn bus_retries(&mut self, id: TrainId, until: u64) -> u16 {
        let b = self.bus.buses.get_mut(id).expect("バスがない");
        let tries = match b.state {
            BusState::Driving => 1,
            BusState::Stopped { tries, .. } => tries.saturating_add(1),
        };
        b.state = BusState::Stopped { until, tries };
        tries
    }

    /// 停まっているバス `id` が、台数を減らしたために要らなくなり、ここで消えてよいか。終点か、環状の路線の最初の停留所で
    /// 消える。
    pub(crate) fn bus_retires(&self, id: TrainId) -> bool {
        let Some(b) = self.bus.buses.get(id) else {
            return false;
        };
        // 乗せたあとに台数が減ったときは、その人たちを運んでから、次の終点で消える。環状の路線は空になる所がないので待たない。
        let looped = self.bus.lines.get(b.line).is_some_and(|l| l.looped);
        let free = looped || self.aboard(id).is_empty();
        b.state != BusState::Driving && free && self.bus_ends_here(id)
    }

    /// バス `id` が、向かっているか停まっている所で消える余りか。
    fn bus_ends_here(&self, id: TrainId) -> bool {
        let Some(b) = self.bus.buses.get(id) else {
            return false;
        };
        let line = self.bus.lines.get(b.line).expect("路線がない");
        let ends = line.calls()[b.next as usize].terminal || b.next == line.home();
        ends && self.buses_on(b.line) > usize::from(line.buses)
    }

    /// バス停 `id` で降りるか、待つのをやめた人が歩き出す所。
    pub(super) fn bus_stop_exit(&self, id: StationId) -> ExitFrom {
        let at = self.bus.stops.get(id).copied();
        at.map_or(ExitFrom::Nowhere, ExitFrom::Door)
    }

    /// バス `id` が停留所を出た。着いたあとに並んだ人を乗せ、混み具合を測る。
    pub(crate) fn bus_departs(&mut self, id: TrainId, now: u64) {
        let b = *self.bus.buses.get(id).expect("バスがない");
        let line = self.bus.lines.get(b.line).expect("路線がない");
        let calls = line.calls();
        let c = calls[b.next as usize];
        let key = (c.station, b.line, c.board_dir);
        self.board(id, key, now);
        let left = self.queues.get(&key).map_or(0, |q| q.len());
        let people = (self.aboard(id).len() + left) * CROWD_SCALE;
        let running = self.buses_on(b.line);
        let line = self.bus.lines.get_mut(b.line).expect("路線がない");
        line.crowd.measure(b.next as usize, now, people, running);
        line.departed.insert(b.next, now);
        self.note_left_behind(key, now);
        let b = self.bus.buses.get_mut(id).expect("バスがない");
        b.next = (b.next + 1) % u32::try_from(calls.len()).expect("止まる所が多すぎる");
        b.state = BusState::Driving;
    }

    /// 1 日ぶんの混み具合を見込みに混ぜる。
    pub(super) fn end_bus_day(&mut self) {
        let ids: Vec<LineId> = self.bus_lines().map(|(id, _)| id).collect();
        for id in ids {
            let line = self.bus.lines.get_mut(id).expect("路線がない");
            line.crowd.end_day();
            line.slot_ticks.end_day();
        }
    }

    /// 移動 `trip` のバス。
    pub(crate) fn bus_of(&self, trip: TripId) -> Option<TrainId> {
        self.buses().find(|(_, b)| b.trip == trip).map(|(id, _)| id)
    }

    /// バスを消し、その移動を返す。乗っていた人は、停まっているか向かっていた停留所から歩く。
    pub(crate) fn drop_bus(&mut self, id: TrainId) -> Option<TripId> {
        let from = self.bus_exit(id);
        let b = self.bus.buses.remove(id)?;
        for r in self.aboard.remove(&id).unwrap_or_default() {
            self.ride_tally.evicted += 1;
            self.evict(r, from, true);
        }
        Some(b.trip)
    }

    fn bus_exit(&self, id: TrainId) -> ExitFrom {
        self.bus_target(id)
            .filter(|s| self.has_stop(*s))
            .map_or(ExitFrom::Nowhere, ExitFrom::Station)
    }

    /// 路線の形が変わって、乗っているバスが降りる停留所に着かなくなった人を歩かせる。
    fn settle_bus_riders(&mut self) {
        let ids: Vec<TrainId> = self.buses().map(|(id, _)| id).collect();
        for id in ids {
            let b = *self.bus.buses.get(id).expect("バスがない");
            let calls = self.bus.lines.get(b.line).expect("路線がない").calls();
            let from = self.bus_exit(id);
            // 停まっているバスは、いまの停留所での乗り降りを終えている。
            let first = usize::from(b.state != BusState::Driving);
            let reaches = |to: StationId| {
                for d in first..calls.len() + first {
                    let c = &calls[(b.next as usize + d) % calls.len()];
                    if c.station == to || c.terminal {
                        return c.station == to;
                    }
                }
                false
            };
            let list = self.aboard.remove(&id).unwrap_or_default();
            let (stay, out): (Vec<RiderId>, Vec<RiderId>) = list
                .into_iter()
                .partition(|r| reaches(self.riders.get(*r).expect("乗る人がいない").leg_route().3));
            for r in out {
                self.ride_tally.evicted += 1;
                self.evict(r, from, true);
            }
            if !stay.is_empty() {
                self.aboard.insert(id, stay);
            }
        }
    }

    /// バス停、路線、バスのあいだの参照が食い違っていないか。
    pub(super) fn buses_are_consistent(&self) -> bool {
        let b = &self.bus;
        b.stops.0.is_consistent()
            && b.lines.0.is_consistent()
            && b.buses.0.is_consistent()
            && b.lines.iter().all(|(_, l)| {
                let n = l.stops.len();
                let calls = if l.looped { n } else { 2 * n.max(1) - 2 };
                n >= 2
                    && l.seg_ticks.len() == calls
                    && l.crowd.len() == calls
                    && l.free_ticks.len() == calls
                    && l.slot_ticks.len() == calls
                    && l.stops.iter().all(|s| self.has_stop(*s))
                    && l.departed.keys().all(|k| (*k as usize) < calls)
            })
            && b.buses.iter().all(|(_, x)| {
                b.lines.get(x.line).is_some_and(|l| {
                    let ok = |k: u32| (k as usize) < l.seg_ticks.len();
                    ok(x.next) && x.last.is_none_or(|(k, _)| ok(k))
                })
            })
    }
}

impl StateHash for BusLine {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.stops);
        h.write(&self.looped);
        h.write(&self.buses);
        h.write(&self.seg_ticks);
        h.write(&self.free_ticks);
        h.write(&self.slot_ticks);
        h.write(&self.crowd);
        h.write(&self.departed);
    }
}

impl StateHash for Bus {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.line);
        h.write(&self.trip);
        h.write(&self.next);
        h.write(&match self.state {
            BusState::Driving => None,
            BusState::Stopped { until, tries } => Some((until, tries)),
        });
        h.write(&self.last);
    }
}

impl StateHash for Buses {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.stops.0);
        h.write(&self.lines.0);
        h.write(&self.buses.0);
    }
}
