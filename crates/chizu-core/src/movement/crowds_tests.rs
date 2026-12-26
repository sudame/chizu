//! 溜まり場の数え方のテスト。

use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::command::RoadKind;
use crate::network::Line;

fn at(x: i64, y: i64, step: (i8, i8)) -> SidewalkPos {
    SidewalkPos {
        tile: TilePos::new(x, y),
        step,
        along: LaneOffset(0),
    }
}

fn road(n: &mut Network, from: (i64, i64), to: (i64, i64)) {
    let line = Line::between(TilePos::new(from.0, from.1), TilePos::new(to.0, to.1)).unwrap();
    n.build_road(&line, RoadKind::Small).unwrap();
}

#[test]
fn levels_start_at_the_bounds() {
    let levels: Vec<u8> = [0, 4, 5, 19, 20, 49, 50, 99, 100, 5_000]
        .iter()
        .map(|n| crowd_level(*n))
        .collect();
    assert_eq!(levels, [0, 0, 1, 1, 2, 2, 3, 3, 4, 4]);
}

#[test]
fn walkers_held_by_a_signal_are_counted_at_the_junction() {
    let mut net = Network::new();
    road(&mut net, (0, 10), (20, 10));
    road(&mut net, (10, 0), (10, 20));
    let node = net.node_at(TilePos::new(10, 10)).unwrap();
    net.set_signal(node, true).unwrap();
    let mut router = AstarRouter::new(&net);
    let mut trips = Trips::default();
    let mut most = 0;
    for k in 0..1_000 {
        // 西と南から来る人が、別の腕の横断歩道で待つ。どちらも交差点のマスに数える。
        // 車がいないと信号は人を止めないので、両方の軸に車を流す。
        if k < 200 {
            if k % 4 == 0 {
                let drives = [
                    (at(1, 10, (1, 0)), at(19, 10, (1, 0))),
                    (at(10, 1, (0, 1)), at(10, 19, (0, 1))),
                ];
                trips.spawn_drives(&net, &mut router, &drives, Tick(k));
            }
            for (from, to) in [
                (at(6, 10, (1, 0)), at(16, 10, (1, 0))),
                (at(10, 14, (0, -1)), at(10, 4, (0, -1))),
            ] {
                trips
                    .spawn(&net, &mut router, from, to, Tick(k))
                    .expect("経路がない");
            }
        }
        trips.step(&net, &mut router, Tick(k));
        // まっすぐ進む人は腕を 1 本だけ渡るので、待つ所はリンクの終わりちょうどだけである。
        // 渡り始めた人は、リンクの終わりを越えている。
        let still = trips
            .iter()
            .filter(|(_, t)| t.mode == LaneMode::Sidewalk)
            .filter(|(_, t)| !t.last_leg() && t.offset == t.link_len)
            .count() as u32;
        let crowds = trips.crowds(None);
        assert_eq!(crowds.values().sum::<u32>(), still, "tick {k}");
        assert!(
            crowds.keys().all(|t| *t == TilePos::new(10, 10)),
            "{crowds:?}"
        );
        most = most.max(still);
    }
    assert!(most >= CROWD_LEVELS[0], "溜まらない {most}");
    assert!(trips.is_empty(), "残った {}", trips.len());
    assert!(trips.crowds(None).is_empty());
}

#[test]
fn walkers_before_a_closed_crossing_are_counted_until_it_opens() {
    let mut net = Network::new();
    road(&mut net, (0, 0), (60, 0));
    let mut router = AstarRouter::new(&net);
    let mut trips = Trips::default();
    for _ in 0..3 {
        trips
            .spawn(
                &net,
                &mut router,
                at(27, 0, (1, 0)),
                at(33, 0, (1, 0)),
                Tick::ZERO,
            )
            .unwrap();
    }
    let tile = TilePos::new(30, 0);
    let rail = |closed: &[TilePos]| {
        RailCrossings::new(
            &net,
            [tile],
            &closed.iter().copied().collect::<BTreeSet<_>>(),
        )
    };
    let closed = rail(&[tile]);
    trips.step_with_rail(&net, &mut router, Tick::ZERO, &closed);
    assert!(
        trips.crowds(Some(&closed)).is_empty(),
        "歩いている人を数えた"
    );
    for _ in 0..100 {
        trips.step_with_rail(&net, &mut router, Tick::ZERO, &closed);
    }
    assert_eq!(
        trips.crowds(Some(&closed)),
        BTreeMap::from([(TilePos::new(29, 0), 3)])
    );
    assert!(trips.crowds(Some(&rail(&[]))).is_empty());
}
