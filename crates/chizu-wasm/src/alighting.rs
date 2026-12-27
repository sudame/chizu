//! 列車から降りた人の数を、ホームごとに数える。
//!
//! 画面は、この数が増えたぶんだけ、列車の扉から人を歩き出させる（`web/src/map/platform-crowd.ts`）。
//! 画面は tick を飛ばして枠を読むので、1 tick の数ではなく、数え始めてからの合計を渡す。
//! 中核の読み取り用の数の増え方から求め、中核の状態は変えない。

use std::collections::BTreeMap;

use chizu_core::{Dir, StationId, Tick, TrackId, World};

/// ホームの鍵。（駅、駅舎のある道路の側のホームか）。
pub type PlatformKey = (StationId, bool);

#[derive(Default)]
pub struct Alighting {
    /// 前に見た tick と、降りた人の合計（バスを含む）。
    seen: Option<(Tick, u64)>,
    /// 駅ごとの、前に見た降りた人の合計。
    stations: BTreeMap<StationId, u64>,
    /// ホームごとの、数え始めてから降りた人の合計。桁があふれたら 0 に戻る。
    totals: BTreeMap<PlatformKey, u32>,
}

/// 線路 `track` を向き `dir` に走る列車の左のホームが、駅舎のある道路の側か。
pub fn is_front(world: &World, station: StationId, track: TrackId, dir: Dir) -> Option<bool> {
    let rail = world.rail();
    let line = rail.track_line(track)?;
    let (a, b) = match dir {
        Dir::Forward => (line.start, line.end()),
        Dir::Backward => (line.end(), line.start),
    };
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let (tx, ty) = rail.station(station)?.toward_road;
    // y は下向きなので、進む向き (dx, dy) の左は (dy, -dx) である
    Some(dy * tx - dx * ty > 0)
}

impl Alighting {
    /// `world` を 1 tick 進める直前に呼ぶ。前に見た街の続きでなければ（読み込みと取り消し）、いまの数から数え直す。
    pub fn before_step(&mut self, world: &World) {
        let tally = world.rail().ride_tally();
        let now = (world.tick(), tally.alighted);
        if self.seen != Some(now) {
            self.seen = Some(now);
            self.stations = tally
                .station_counts
                .iter()
                .map(|(id, (_, off))| (*id, *off))
                .collect();
        }
    }

    /// `world` を 1 tick 進めた直後に呼ぶ。この tick に降りた人を、着いた列車のいるホームに足す。
    pub fn after_step(&mut self, world: &World) {
        let rail = world.rail();
        let tally = rail.ride_tally();
        let before = self.seen.map_or(0, |s| s.1);
        self.seen = Some((world.tick(), tally.alighted));
        if tally.alighted == before {
            return;
        }
        // 駅ごとの、いちばん後に着いた列車の着いた tick と、そのいるホーム。両側に同時に着くことがある
        let mut arrived: BTreeMap<StationId, (u64, Vec<bool>)> = BTreeMap::new();
        for (id, train) in rail.trains() {
            let (Some(at), Some(line)) = (rail.last_stop_at(id), rail.line(train.line)) else {
                continue;
            };
            let Some(station) = line.path.get(train.pos as usize).and_then(|s| s.station) else {
                continue;
            };
            let (track, dir) = line.lane(train.pos, train.bays);
            let Some(front) = is_front(world, station, track, dir) else {
                continue;
            };
            let latest = arrived.entry(station).or_default();
            if at > latest.0 || latest.1.is_empty() {
                *latest = (at, vec![front]);
            } else if at == latest.0 {
                latest.1.push(front);
            }
        }
        for (station, (_, fronts)) in arrived {
            let total = tally.station_counts.get(&station).map_or(0, |c| c.1);
            let seen = self.stations.insert(station, total).unwrap_or(0);
            let count = u32::try_from(total.saturating_sub(seen)).unwrap_or(u32::MAX);
            let trains = u32::try_from(fronts.len()).unwrap_or(u32::MAX);
            for (k, front) in (0..trains).zip(fronts) {
                // 同時に着いた列車のどちらから降りたかは中核が残さないので、等分する
                let share = count / trains + u32::from(k < count % trains);
                if share > 0 {
                    let sum = self.totals.entry((station, front)).or_default();
                    *sum = sum.wrapping_add(share);
                }
            }
        }
    }

    /// ホームごとの、数え始めてから降りた人の合計。
    pub fn totals(&self) -> &BTreeMap<PlatformKey, u32> {
        &self.totals
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rail_course::RailCourse;
    use crate::sim::Sim;
    use crate::trains::collect_cars;
    use chizu_core::{CommandLog, Money, replay};

    /// 乗り換えのある街（中核のゴールデンの rail_transfers と同じ記録と種）を、`tick` まで進めたもの。
    fn transfer_town(tick: u64) -> Sim {
        let log = CommandLog::decode(include_bytes!(
            "../../chizu-core/tests/golden/rail_transfers.rec"
        ))
        .expect("記録が読めない");
        let seed = (0..)
            .find(|s| chizu_core::world::highway_line(*s).start.y < 0)
            .unwrap();
        let mut world = World::new_with_money(seed, Money(10_000_000));
        replay(&mut world, &log, tick);
        Sim::from_parts(world, log)
    }

    /// 降りた人はみな、その tick に列車が止まっているホームに数える。
    #[test]
    fn everyone_who_alights_is_counted_where_the_train_stands() {
        let mut sim = transfer_town(9_000);
        let start = sim.world().rail().ride_tally().alighted;
        let mut before = BTreeMap::new();
        let mut sides = [false; 2];
        for _ in 0..4_000 {
            sim.advance(1);
            let world = sim.world();
            let totals = sim.alighting().totals().clone();
            for (key, n) in &totals {
                if before.get(key) == Some(n) {
                    continue;
                }
                let mut cars = Vec::new();
                let base = collect_cars(world, &RailCourse::of(world), &mut cars);
                let station = world.rail().station(key.0).unwrap();
                let (min, max) = (station.area.min, station.area.max);
                let (tx, ty) = station.toward_road;
                let at_platform = cars.iter().any(|c| {
                    let side = chizu_core::CHUNK_SIDE as f64;
                    let x = f64::from(base.cx) * side + f64::from(c.x);
                    let y = f64::from(base.cy) * side + f64::from(c.y);
                    let dx = x - (min.x + max.x + 1) as f64 / 2.0;
                    let dy = y - (min.y + max.y + 1) as f64 / 2.0;
                    (min.x as f64..=(max.x + 1) as f64).contains(&x)
                        && (min.y as f64..=(max.y + 1) as f64).contains(&y)
                        && (dx * tx as f64 + dy * ty as f64 > 0.0) == key.1
                });
                assert!(at_platform, "{key:?}");
                sides[usize::from(key.1)] = true;
            }
            before = totals;
        }
        let counted: u32 = before.values().sum();
        let alighted = sim.world().rail().ride_tally().alighted - start;
        assert!(alighted > 100, "{alighted}");
        assert_eq!(u64::from(counted), alighted);
        assert_eq!(sides, [true; 2]);
    }

    /// 前に見た街の続きでない街（読み込みと取り消し）では、それまでに降りた人を数えない。
    #[test]
    fn a_replaced_world_starts_counting_again() {
        let sim = transfer_town(9_000);
        let mut world = sim.world().clone();
        assert!(world.rail().ride_tally().alighted > 0);
        let mut alighting = Alighting::default();
        alighting.before_step(&world);
        let before = world.rail().ride_tally().alighted;
        world.step();
        alighting.after_step(&world);
        let counted: u32 = alighting.totals().values().sum();
        assert_eq!(
            u64::from(counted),
            world.rail().ride_tally().alighted - before
        );
    }
}
