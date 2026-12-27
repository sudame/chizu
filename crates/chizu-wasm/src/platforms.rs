//! 駅のホームで列車を待つ人と、列車から降りた人の数。
//!
//! 画面は、待つ人の数だけホームに人を立たせ、降りた人の数が増えたぶんだけ列車から人を降ろす（`web/src/map/platform-crowd.ts`）。どこに立つかは画面が決める。
//! 列車が着いた tick に人が減るので、列車の車両と同じ枠に書く。中核の状態は変えない。

use std::collections::BTreeMap;

use chizu_core::World;
use chizu_core::rail::rider::QueueKey;

use crate::alighting::{Alighting, PlatformKey, is_front};
use crate::snapshot::Platform;

/// 待ち行列 `key` の人が待つホームが、駅舎のある道路の側か。バス停の行列なら `None`。
///
/// 列車は進む向きの左の線路を通るので、着く列車の左のホームで待つ。終点では、折り返す前の、着く向きで決める。
fn at_front(world: &World, key: &QueueKey) -> Option<bool> {
    let rail = world.rail();
    let (station, line, dir) = *key;
    let step = rail.line(line)?.boarding_step(station, dir)?;
    is_front(world, station, step.track, step.dir)
}

/// 人が待っているか、数え始めてから人が降りたホームを、駅の ID の順に返す。
pub fn collect(world: &World, alighting: &Alighting) -> Vec<Platform> {
    let rail = world.rail();
    let mut found: BTreeMap<PlatformKey, (usize, usize)> =
        alighting.totals().keys().map(|k| (*k, (0, 0))).collect();
    for (key, queue) in rail.queues() {
        if queue.is_empty() {
            continue;
        }
        if let Some(front) = at_front(world, key) {
            let n = found.entry((key.0, front)).or_default();
            n.0 += queue.len();
            n.1 += rail.missed_in(key);
        }
    }
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    found
        .into_iter()
        .filter_map(|((id, front), (waiting, missed))| {
            let min = rail.station(id)?.area.min;
            Some(Platform {
                x: i32::try_from(min.x).ok()?,
                y: i32::try_from(min.y).ok()?,
                front,
                waiting: count(waiting),
                missed: count(missed),
                alighted: alighting.totals().get(&(id, front)).copied().unwrap_or(0),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rail_course::RailCourse;
    use crate::trains::{collect_cars, tests::shuttle};

    /// 終点に止まった列車は、そこで乗る人が待つホームの側の線路にいる。
    #[test]
    fn riders_wait_on_the_side_where_the_train_stops() {
        let mut sim = shuttle(1);
        let ids: Vec<_> = sim.world().rail().stations().map(|(id, _)| id).collect();
        let line = sim.world().rail().lines().next().unwrap().0;
        let mut seen = [false; 2];
        for _ in 0..4_000 {
            sim.advance(1);
            let world = sim.world();
            let mut cars = Vec::new();
            collect_cars(world, &RailCourse::of(world), &mut cars);
            let Some((_, train)) = world.rail().trains().next() else {
                continue;
            };
            if train.speed != 0 {
                continue;
            }
            // 駅の線路の中心線は y = 8.5 で、道路は y の大きい側にある。西の駅の線路は x が 13 より小さい
            for (k, dir) in [(0, 0), (1, 1)] {
                let mut there = cars.iter().filter(|c| (c.x < 13.0) == (k == 0));
                if there.clone().count() != cars.len() || !(cars[0].x < 13.0 || cars[3].x > 53.0) {
                    continue;
                }
                let front = at_front(world, &(ids[k], line, dir)).expect("ホームがない");
                assert!(there.all(|c| (c.y > 8.5) == front), "{cars:?}");
                seen[k] = true;
            }
        }
        assert_eq!(seen, [true; 2]);
    }

    #[test]
    fn a_station_without_riders_has_no_platform() {
        assert!(collect(shuttle(1).world(), &Alighting::default()).is_empty());
    }
}
