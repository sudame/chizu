//! 物流のトラック。
//!
//! 工場と店への搬入と、工場からの出荷のトラックを、夜を中心に走らせる。物の量は持たず、車を走らせる。
//! 荷が着くまでの時間（[`World::haul_time`]）が長い工場と店は、売り上げが減る（[`late_loss_percent`]）。道の渋滞が街の
//! 稼ぎに響き、店と工場を高速道路の近くに置く理由になるようにするためである。
//!
//! - 店への搬入：街の工場か外の世界から店へ行き、荷を下ろして帰る。
//! - 工場への搬入：外の世界から工場へ行き、荷を下ろして帰る。
//! - 工場からの出荷：工場から外の世界へ行き、帰ってくる。
//!
//! 便の数は、そこで働く住民の数に比例し、[`WORKERS_PER_HAUL`] 人あたり 1 日に 1 便ほどである。1 時間ごとに、その時間に
//! 出る便を [`HOUR_WEIGHTS`] の重みで決め、時間の中に散らす。
//!
//! 外の世界は、外部接続の高速道路の外の端である。端から出るトラックは高速道路を走って街に入る。
//! 着いた所では敷地の中に入り、[`UNLOAD_MIN`] から [`UNLOAD_MIN`] ＋ [`UNLOAD_SPREAD`] のあいだ荷を扱ってから帰る。
//! 駐車場の台数は使わない。経路がないか、建物が消えた便は、そこでやめる。

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use super::World;
use super::economy::TICKS_PER_HOUR;
use crate::clock::TICKS_PER_DAY;
use crate::command::ZoneKind;
use crate::id::{BuildingId, TripId};
use crate::movement::{SidewalkPos, lot_spot};
use crate::network::{Dir, LaneMode, LinkId, Network};
use crate::rng::{Pcg32, RngPurpose, rng};
use crate::state_hash::{StateHash, StateHasher};
use crate::units::{LaneOffset, Tick};

/// 1 日に 1 便を出すか受け取る、働く住民の数。
pub const WORKERS_PER_HAUL: u64 = 10;

/// 時刻ごとの、便の出やすさの重み。22 時から 5 時までに 6 割あまりが出る。昼も少しは走る。
pub const HOUR_WEIGHTS: [u64; 24] = [
    8, 8, 8, 8, 8, 4, 4, 4, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 4, 4, 8, 8,
];

/// 店への搬入のうち、街の工場から運ぶ割合（分子, 分母）。残りと、街に工場がないときは外の世界から運ぶ。
pub const LOCAL_SUPPLY: (u32, u32) = (2, 3);

/// 街の中を同時に走れるトラックの数。これだけ走っているあいだに出るはずの行きの便は出ない。
/// 外の世界との便は 1 つの高速道路の出入口に集まるので、大きな街で便を働く人の数のまま増やすと、
/// 夜のうちにさばけずに列が朝の通勤まで残る。
pub const MAX_DRIVING: usize = 200;

/// 荷を扱う時間の下限（tick）。20 分である。
pub const UNLOAD_MIN: u64 = TICKS_PER_DAY / 72;

/// 荷を扱う時間の幅（tick）。20 分で、長くても 40 分で出る。
pub const UNLOAD_SPREAD: u32 = (TICKS_PER_DAY / 72) as u32;

/// 行きの便がこの時間（tick）で着くうちは、売り上げは減らない。
pub const TIME_FULL: u64 = 300;

/// 行きの便がこの時間（tick）かかると、売り上げがいちばん減る。
pub const TIME_LATE: u64 = 1_200;

/// 荷がいちばん遅れたときに減る、売り上げの割合（%）。
pub const LATE_LOSS_PERCENT: u64 = 60;

/// 便の時間を均すときに、新しい 1 便を混ぜる割合の分母。小さな店には 1 日に 1 便ほどしか来ないので、
/// 渋滞を直してから数日で売り上げが戻るよう、大きくしない。
pub const TIME_SMOOTHING: u64 = 2;

/// 行きの便に `ticks` かかる工場か店の、減る売り上げの割合（%）。
pub fn late_loss_percent(ticks: u32) -> u8 {
    let over = u64::from(ticks).clamp(TIME_FULL, TIME_LATE) - TIME_FULL;
    let loss = over * LATE_LOSS_PERCENT / (TIME_LATE - TIME_FULL);
    u8::try_from(loss).expect("割合があふれた")
}

/// トラックの行き来する所。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Depot {
    /// 外の世界。
    Outside,
    /// 工場か店。
    Building(BuildingId),
}

impl StateHash for Depot {
    fn write_state(&self, h: &mut StateHasher) {
        match self {
            Depot::Outside => h.write(&0_u8),
            Depot::Building(b) => {
                h.write(&1_u8);
                h.write(b);
            }
        }
    }
}

/// 1 便の、いまの片道。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Haul {
    pub from: Depot,
    pub to: Depot,
    /// 荷を扱い終えて帰る片道か。
    pub returning: bool,
}

impl StateHash for Haul {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.from);
        h.write(&self.to);
        h.write(&self.returning);
    }
}

/// 走っている便と、出発を待っている便。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Freight {
    driving: BTreeMap<TripId, Haul>,
    /// 出発の時刻の順に並ぶ。同じ時刻の同じ片道の便は、続きの番号で分ける。
    waiting: BTreeSet<(Tick, Haul, u32)>,
    /// 工場と店の、行きの便が走った時間（tick）を均した値。まだ 1 便も着いていない建物は持たない。
    #[serde(default)]
    times: BTreeMap<BuildingId, u32>,
}

impl StateHash for Freight {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.driving);
        h.write(&self.waiting);
        h.write(&self.times);
    }
}

impl Freight {
    /// 便も待ちもまだないか。
    pub(super) fn is_empty(&self) -> bool {
        self.driving.is_empty() && self.waiting.is_empty() && self.times.is_empty()
    }

    /// 走っている便の片方だけを書き換える。食い違った街を作るテストで使う。
    #[cfg(test)]
    pub(super) fn forget_driving(&mut self, id: TripId) -> Option<Haul> {
        self.driving.remove(&id)
    }

    #[cfg(test)]
    pub(super) fn set_driving(&mut self, id: TripId, haul: Haul) {
        self.driving.insert(id, haul);
    }

    /// 荷の時間を持つ建物。
    pub(super) fn timed(&self) -> impl Iterator<Item = BuildingId> + '_ {
        self.times.keys().copied()
    }

    /// 工場か店 `id` の便が `ticks` かけて着いたことを、均した値に入れる。はじめの便ならその値にし、
    /// あとは [`TIME_SMOOTHING`] 分の 1 だけ近づける。
    pub(super) fn record_time(&mut self, id: BuildingId, ticks: u64) {
        let ticks = u32::try_from(ticks).unwrap_or(u32::MAX);
        let slot = self.times.entry(id).or_insert(ticks);
        let n = TIME_SMOOTHING;
        let mixed = (u64::from(*slot) * (n - 1) + u64::from(ticks) + n / 2) / n;
        *slot = u32::try_from(mixed).expect("均した時間は 2 つの値のあいだにある");
    }

    fn schedule(&mut self, at: Tick, haul: Haul) {
        let mut n = 0;
        while !self.waiting.insert((at, haul, n)) {
            n += 1;
        }
    }

    /// `now` までに出る便を取り出す。走っているトラックが `max` 台になるなら、行きの便はやめる。
    /// 帰りの便は、街の中に残らないよう、いつでも出す。
    fn pop_due(&mut self, now: Tick, max: usize) -> Vec<Haul> {
        let mut due = Vec::new();
        while let Some(&(at, haul, _)) = self.waiting.first()
            && at <= now
        {
            self.waiting.pop_first();
            if haul.returning || self.driving.len() + due.len() < max {
                due.push(haul);
            }
        }
        due
    }
}

/// トラックの台数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TruckCounts {
    /// 道路を走っている台数。車線に出るのを待つ車も含む。
    pub driving: u64,
    /// 工場か店の敷地で荷を扱っている台数。
    pub unloading: u64,
}

/// 外の世界につながる高速道路の、外の端の位置。街に入る向きのリンクの始まりである。なければ `None`。
fn outside_spot(net: &Network) -> Option<SidewalkPos> {
    let (id, node) = net.nodes().find(|(_, n)| n.outside)?;
    let segment = *node.segments.first()?;
    let dir = if net.segment(segment)?.a == id {
        Dir::Forward
    } else {
        Dir::Backward
    };
    let link = LinkId {
        segment,
        dir,
        mode: LaneMode::Car,
    };
    SidewalkPos::on_any_link(net, link, LaneOffset(0))
}

/// 働く住民が `workers` 人の建物で、1 日の `hour` 時台に出る便の数。端数は確率にする。
fn hauls_in_hour(workers: u64, hour: usize, r: &mut Pcg32) -> u64 {
    let total = HOUR_WEIGHTS.iter().sum::<u64>() * WORKERS_PER_HAUL;
    let share = workers * HOUR_WEIGHTS[hour];
    let den = u32::try_from(total).expect("重みの和があふれた");
    let rest = u32::try_from(share % total).expect("余りがあふれた");
    share / total + u64::from(r.chance(rest, den))
}

impl World {
    /// トラックの台数。状態は変えない。
    pub fn trucks(&self) -> TruckCounts {
        TruckCounts {
            driving: self.freight.driving.len() as u64,
            unloading: self
                .freight
                .waiting
                .iter()
                .filter(|(_, h, _)| h.returning && h.from != Depot::Outside)
                .count() as u64,
        }
    }

    /// 工場か店 `id` の、行きの便が走った時間（tick）を均した値。まだ 1 便も着いていなければ `None`。
    pub fn haul_time(&self, id: BuildingId) -> Option<u32> {
        self.freight.times.get(&id).copied()
    }

    /// 荷が遅れて減っている、工場か店 `id` の売り上げの割合（%）。
    pub fn late_loss(&self, id: BuildingId) -> u8 {
        self.haul_time(id).map_or(0, late_loss_percent)
    }

    /// 走っているトラックの移動と、その片道。移動の ID の順に並ぶ。
    pub fn truck_trips(&self) -> impl Iterator<Item = (TripId, Haul)> + '_ {
        self.freight.driving.iter().map(|(id, h)| (*id, *h))
    }

    /// 1 tick ぶんの物流の処理。1 時間ごとに便を決め、時刻の来た便を走らせる。
    pub(super) fn update_freight(&mut self) {
        if self.tick.0.is_multiple_of(TICKS_PER_HOUR) && !super::people::daytime_only() {
            self.plan_hauls();
        }
        self.start_hauls();
    }

    /// これからの 1 時間に出る便を決める。
    fn plan_hauls(&mut self) {
        let buildings = &self.buildings;
        self.freight
            .times
            .retain(|id, _| buildings.get(*id).is_some());
        let hour = usize::try_from(self.tick.0 % TICKS_PER_DAY / TICKS_PER_HOUR).expect("時刻");
        let workers = self.population.workers_by_building(&self.buildings);
        // 働く人のいる工場と店を、建物の並びの順に見る。
        let sites: Vec<(BuildingId, ZoneKind, u64)> = self
            .buildings
            .iter()
            .map(|(id, b)| (id, b.zone.kind(), workers.get(id)))
            .filter(|&(_, zone, n)| {
                n > 0 && matches!(zone, ZoneKind::Industrial | ZoneKind::Commercial)
            })
            .collect();
        let factories: Vec<BuildingId> = sites
            .iter()
            .filter(|(_, zone, _)| *zone == ZoneKind::Industrial)
            .map(|(id, ..)| *id)
            .collect();
        let mut plans = Vec::new();
        for (id, zone, n) in sites {
            let mut r = rng(
                self.seed,
                RngPurpose::Freight,
                u64::from(id.index),
                self.tick,
            );
            let here = Depot::Building(id);
            for _ in 0..hauls_in_hour(n, hour, &mut r) {
                let (from, to) = if zone == ZoneKind::Industrial {
                    if r.chance(1, 2) {
                        (Depot::Outside, here)
                    } else {
                        (here, Depot::Outside)
                    }
                } else {
                    let (num, den) = LOCAL_SUPPLY;
                    let count = u32::try_from(factories.len()).expect("工場の数があふれた");
                    if count > 0 && r.chance(num, den) {
                        (Depot::Building(factories[r.below(count) as usize]), here)
                    } else {
                        (Depot::Outside, here)
                    }
                };
                let spread = u32::try_from(TICKS_PER_HOUR).expect("1 時間があふれた");
                let haul = Haul {
                    from,
                    to,
                    returning: false,
                };
                plans.push((self.tick + u64::from(r.below(spread)), haul));
            }
        }
        for (at, haul) in plans {
            self.freight.schedule(at, haul);
        }
    }

    /// トラックが出入りする位置。建物が消えたか、外の世界への道路がなければ `None`。
    pub(super) fn depot_spot(&self, d: Depot) -> Option<SidewalkPos> {
        match d {
            Depot::Outside => outside_spot(&self.network),
            Depot::Building(id) => lot_spot(
                &self.network,
                self.buildings.get(id)?,
                self.buildings.seed(),
            ),
        }
    }

    /// `until` より前に出る予定の便の、出発と行き先の位置。経路を先に探すための見込みで、台数がもう上限なら、
    /// 必ず出る帰りの便だけにする。
    pub(super) fn hauls_before(&self, until: Tick) -> Vec<(SidewalkPos, SidewalkPos)> {
        let full = self.freight.driving.len() >= MAX_DRIVING;
        let waiting = self.freight.waiting.iter();
        waiting
            .take_while(|(at, _, _)| *at < until)
            .filter(|(_, h, _)| h.returning || !full)
            .filter_map(|(_, h, _)| Some((self.depot_spot(h.from)?, self.depot_spot(h.to)?)))
            .collect()
    }

    /// 走る道のない便をやめる。
    fn lose_haul(&mut self, haul: Haul) {
        if !haul.returning {
            self.record_haul(haul, TIME_LATE);
        }
    }

    /// 行きの便 `haul` に `ticks` かかったことを、両端の工場と店に数える。
    fn record_haul(&mut self, haul: Haul, ticks: u64) {
        for end in [haul.from, haul.to] {
            if let Depot::Building(id) = end
                && self.buildings.get(id).is_some()
            {
                self.freight.record_time(id, ticks);
            }
        }
    }

    /// 出発の時刻が来た便を走らせる。経路がない便はやめ、行きの便ならいちばん遅い荷とみなす。
    fn start_hauls(&mut self) {
        let due = self.freight.pop_due(self.tick, MAX_DRIVING);
        let mut ends: Vec<(Haul, (SidewalkPos, SidewalkPos))> = Vec::new();
        for h in due {
            match (self.depot_spot(h.from), self.depot_spot(h.to)) {
                (Some(from), Some(to)) => ends.push((h, (from, to))),
                _ => self.lose_haul(h),
            }
        }
        if ends.is_empty() {
            return;
        }
        let drives: Vec<_> = ends.iter().map(|(_, e)| *e).collect();
        let trips =
            self.trips
                .spawn_trucks(&self.network, &mut self.router.router, &drives, self.tick);
        for ((haul, _), trip) in ends.into_iter().zip(trips) {
            match trip {
                Some(t) => _ = self.freight.driving.insert(t, haul),
                None => self.lose_haul(haul),
            }
        }
    }

    /// 移動 `trip` がトラックなら、覚えていた分を消して `true` を返す。行き先に着いた行きの便は、荷を扱ってから帰る。
    pub(super) fn end_haul(&mut self, trip: TripId) -> bool {
        let Some(haul) = self.freight.driving.remove(&trip) else {
            return false;
        };
        let done = self.trips.finished(trip);
        if !haul.returning {
            let ticks = done.map(|f| self.tick.0 - f.departed.0);
            // 止まったままになったトラックと、着けずにやめたトラックは、いちばん遅い荷とみなす。走った時間のまま
            // 数えるか何も数えないと、ひどく詰まった所ほど遅れが小さく見える。
            let ticks = match done {
                Some(f) if f.reached && !f.rescued => ticks,
                _ => ticks.max(Some(TIME_LATE)),
            };
            self.record_haul(haul, ticks.unwrap_or(TIME_LATE));
        }
        if done.is_some_and(|f| f.reached) && !haul.returning {
            let mut r = rng(
                self.seed,
                RngPurpose::Freight,
                (1 << 32) | u64::from(trip.index),
                self.tick,
            );
            let at = self.tick + UNLOAD_MIN + u64::from(r.below(UNLOAD_SPREAD));
            let back = Haul {
                from: haul.to,
                to: haul.from,
                returning: true,
            };
            self.freight.schedule(at, back);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movement::HouseholdCar;
    use crate::network::SegmentKind;
    use crate::tile::{TilePos, TileRect};
    use crate::world::people::tests::{city, run_days};

    fn town() -> World {
        city(&[
            ZoneKind::Residential,
            ZoneKind::Commercial,
            ZoneKind::Industrial,
        ])
    }

    /// 1 日の便の数は、働く人の数に比例し、夜に多い。
    #[test]
    fn hauls_scale_with_workers_and_gather_at_night() {
        let count = |workers: u64, hours: std::ops::Range<usize>| -> u64 {
            (0..1_000)
                .map(|k| {
                    let mut r = rng(1, RngPurpose::Freight, k, Tick(0));
                    hours
                        .clone()
                        .map(|h| hauls_in_hour(workers, h, &mut r))
                        .sum::<u64>()
                })
                .sum()
        };
        let day = count(WORKERS_PER_HAUL, 0..24);
        assert!((900..1_100).contains(&day), "{day}");
        let big = count(WORKERS_PER_HAUL * 30, 0..24);
        assert!((29_000..31_000).contains(&big), "{big}");
        let night = count(WORKERS_PER_HAUL, 0..5) + count(WORKERS_PER_HAUL, 22..24);
        assert!(night * 2 > day, "夜 {night}、1 日 {day}");
        assert_eq!(count(0, 0..24), 0);
    }

    /// 走っているトラックが上限に届くと、行きの便は出ずに消え、帰りの便は出る。
    #[test]
    fn a_full_town_drops_new_hauls_but_lets_trucks_go_home() {
        let haul = |returning| Haul {
            from: Depot::Outside,
            to: Depot::Outside,
            returning,
        };
        let mut f = Freight::default();
        for at in 0..3 {
            f.schedule(Tick(at), haul(false));
        }
        f.schedule(Tick(3), haul(true));
        f.schedule(Tick(9), haul(false));
        let due = f.pop_due(Tick(5), 2);
        assert_eq!(due, [haul(false), haul(false), haul(true)]);
        assert_eq!(f.waiting.len(), 1);
    }

    /// 荷が 1 時間で着くうちは売り上げが減らず、4 時間でいちばん減る。
    #[test]
    fn late_hauls_cut_earnings_between_the_limits() {
        assert_eq!(late_loss_percent(0), 0);
        assert_eq!(late_loss_percent(TIME_FULL as u32), 0);
        assert_eq!(late_loss_percent(750), (LATE_LOSS_PERCENT / 2) as u8);
        assert_eq!(late_loss_percent(TIME_LATE as u32), LATE_LOSS_PERCENT as u8);
        assert_eq!(late_loss_percent(u32::MAX), LATE_LOSS_PERCENT as u8);
    }

    /// 着いた便の時間を均して覚え、遅い建物のぶんだけ税収が減る。消えた建物の時間は残らない。
    #[test]
    fn arrivals_are_measured_and_late_ones_lower_the_taxes() {
        let mut w = town();
        run_days(&mut w, 2);
        let measured: Vec<BuildingId> = w.freight.times.keys().copied().collect();
        assert!(!measured.is_empty(), "便が 1 つも着いていない");
        for id in &measured {
            let zone = w.buildings().get(*id).unwrap().zone.kind();
            assert!(matches!(zone, ZoneKind::Commercial | ZoneKind::Industrial));
        }
        let taxes = |w: &World| {
            let f = w.finances();
            let of = |z: ZoneKind| f.taxes[z.index()].0;
            (
                of(ZoneKind::Commercial) + of(ZoneKind::Industrial),
                of(ZoneKind::Residential),
                f.late_loss.0,
            )
        };
        w.freight.times.clear();
        let quick = taxes(&w);
        assert_eq!(quick.2, 0);
        for (id, b) in w.buildings.iter() {
            if matches!(b.zone.kind(), ZoneKind::Commercial | ZoneKind::Industrial) {
                w.freight.times.insert(id, TIME_LATE as u32);
            }
        }
        let late = taxes(&w);
        assert_eq!(late.1, quick.1, "住宅の税収は変わらない");
        assert!(late.2 > 0);
        assert!((late.0 + late.2 - quick.0).abs() <= 4, "{late:?} {quick:?}");
        // 新しい 1 便は半分だけ効く。
        let id = measured[0];
        w.freight.record_time(id, 0);
        assert_eq!(w.haul_time(id), Some(TIME_LATE as u32 / 2));
        w.buildings.remove(id);
        w.plan_hauls();
        assert_eq!(w.haul_time(id), None);
    }

    /// 外の世界への道がなくなると、街の外との便はいちばん遅い荷として数える。
    #[test]
    fn hauls_without_a_road_count_as_the_latest() {
        let mut w = town();
        run_days(&mut w, 2);
        let id = *w.freight.times.keys().next().expect("便が着いていない");
        w.freight.times.clear();
        w.freight.waiting.clear();
        w.network = Network::default();
        for returning in [true, false] {
            let haul = Haul {
                from: Depot::Outside,
                to: Depot::Building(id),
                returning,
            };
            w.freight.schedule(w.tick, haul);
            w.start_hauls();
            let expected = (!returning).then_some(TIME_LATE as u32);
            assert_eq!(w.haul_time(id), expected);
        }
    }

    /// 止まったままになったトラックは、短い時間で消えても、いちばん遅い荷として数える。
    #[test]
    fn rescued_trucks_count_as_the_latest() {
        let mut w = town();
        run_days(&mut w, 2);
        let mut checked = 0;
        while checked < 2 {
            w.step();
            assert!(w.tick().0 < 5 * TICKS_PER_DAY, "行きのトラックが走らない");
            let next = w.truck_trips().find(|(_, h)| !h.returning);
            let Some((trip, haul)) = next else { continue };
            let rescued = checked == 0;
            w.freight.times.clear();
            w.trips.finish_for_test(trip, rescued);
            assert!(w.end_haul(trip));
            let Depot::Building(id) = (if haul.to == Depot::Outside {
                haul.from
            } else {
                haul.to
            }) else {
                panic!("工場にも店にも行かない便");
            };
            let ticks = w.haul_time(id).expect("数えていない");
            assert_eq!(ticks == TIME_LATE as u32, rescued, "{ticks}");
            checked += 1;
        }
    }

    /// 夜の 2 時台に、高速道路と街の道路をトラックが走る。着いたら荷を扱って帰り、最後には消える。
    #[test]
    fn trucks_run_through_the_night_and_go_back() {
        let mut w = town();
        run_days(&mut w, 2);
        let (mut highway, mut street, mut unloading, mut back) = (0, 0, 0, 0);
        for _ in 0..5 * TICKS_PER_HOUR {
            w.step();
            for (id, haul) in w.truck_trips() {
                let t = w.trips().get(id).expect("走っているトラックの移動がない");
                assert_eq!(t.mode(), LaneMode::Car);
                assert!(t.is_truck());
                match w.network().segment(t.link().segment).unwrap().kind {
                    SegmentKind::Highway => highway += 1,
                    SegmentKind::Road(_) => street += 1,
                }
                back += usize::from(haul.returning);
            }
            unloading += w.trucks().unloading;
        }
        assert!(highway > 0 && street > 0, "高速 {highway}、街 {street}");
        assert!(unloading > 0 && back > 0, "荷 {unloading}、帰り {back}");
        // 工場と店で働く人がいなくなれば、走っている便が帰って終わる。
        let ids: Vec<_> = w.population().citizen_ids().collect();
        for _ in 0..TICKS_PER_DAY {
            for id in &ids {
                w.population_mut().set_workplace(*id, None);
            }
            w.freight.waiting.retain(|(_, h, _)| h.returning);
            w.step();
        }
        assert!(
            w.truck_trips().all(|(id, _)| {
                w.tick().0 - w.trips().get(id).unwrap().departed().0 < 4 * TICKS_PER_HOUR
            }),
            "帰れないトラックがいる"
        );
    }

    /// トラックは、着いた通勤の数にも、停めてある世帯の車にも数えない。
    #[test]
    fn trucks_are_not_commutes_and_use_no_parking() {
        let mut w = town();
        run_days(&mut w, 2);
        for _ in 0..5 * TICKS_PER_HOUR {
            w.step();
            for (id, _) in w.truck_trips() {
                assert!(w.trips().commuter(id).is_none());
                assert!(w.trips().get(id).unwrap().parking_lot().is_none());
            }
        }
        let p = w.population();
        for h in p.household_ids() {
            if let Some(HouseholdCar::InUse(t)) = w.trips().household_car(h) {
                assert!(w.truck_trips().all(|(id, _)| id != t));
            }
        }
    }

    /// 走っている途中で道路と建物が消えても、トラックの表に、もういない移動が残らない。
    #[test]
    fn lost_roads_leave_no_ghost_trucks() {
        let mut w = town();
        run_days(&mut w, 2);
        while w.truck_trips().count() < 3 {
            w.step();
            assert!(w.tick().0 < 4 * TICKS_PER_DAY, "トラックが走らない");
        }
        let area = TileRect::from_corners(TilePos::new(-30, 0), TilePos::new(19, 46));
        w.apply(&crate::command::Command::Bulldoze { area });
        for _ in 0..TICKS_PER_HOUR {
            w.step();
            assert!(w.truck_trips().all(|(id, _)| w.trips().get(id).is_some()));
        }
        let trucks = w.trips().iter().filter(|(_, t)| t.is_truck()).count();
        assert_eq!(trucks, w.truck_trips().count());
    }
}
