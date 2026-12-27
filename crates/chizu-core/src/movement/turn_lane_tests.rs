use super::*;
use crate::command::{Heading, RoadKind};
use crate::network::Line;
use std::collections::BTreeMap;

fn road(n: &mut Network, from: (i64, i64), to: (i64, i64), kind: RoadKind) {
    let line = Line::between(TilePos::new(from.0, from.1), TilePos::new(to.0, to.1)).unwrap();
    n.build_road(&line, kind).unwrap();
}

fn at(x: i64, y: i64, step: (i8, i8)) -> SidewalkPos {
    SidewalkPos {
        tile: TilePos::new(x, y),
        step,
        along: LaneOffset(0),
    }
}

/// (40, 40) で十字に交わる網。東西は種類 `kind`、南北は小の道路である。
fn cross(kind: RoadKind) -> (Network, NodeId) {
    let mut n = Network::new();
    road(&mut n, (0, 40), (80, 40), kind);
    road(&mut n, (40, 0), (40, 80), RoadKind::Small);
    let node = n.node_at(TilePos::new(40, 40)).unwrap();
    (n, node)
}

/// 東西から `gap` tick に 1 台ずつ車を出し、10 台のうち `rights` 台を右へ、1 台を左へ曲げて、`ticks` tick のうちに
/// 着いた台数。南北からは 6 倍の間で直進の車を出す。
#[allow(clippy::too_many_arguments)]
fn flow(
    seed: u64,
    kind: RoadKind,
    signal: bool,
    lanes: bool,
    rights: u64,
    gap: u64,
    side: u64,
    ticks: u64,
) -> (usize, u64) {
    let (mut n, node) = cross(kind);
    if signal {
        n.set_signal(node, true).unwrap();
    }
    if lanes {
        for h in [Heading::E, Heading::W] {
            n.check_turn_lane(node, h, true).unwrap();
            n.set_turn_lane(node, h, true);
        }
    }
    let mut router = AstarRouter::new(&n);
    let mut trips = Trips::default();
    let mut arrived = 0;
    let mut spent = 0;
    for k in 0..ticks {
        let mut ends = Vec::new();
        let pick = |salt: u64, ahead, left, right| match crate::rng::mix64(
            k * 64 + salt + seed * 1_000_003,
        ) % 10
        {
            c if c < rights => right,
            9 => left,
            _ => ahead,
        };
        let (north, south) = (at(40, 20, (0, -1)), at(40, 60, (0, 1)));
        if k % gap == 0 {
            ends.push((at(5, 40, (1, 0)), pick(1, at(70, 40, (1, 0)), north, south)));
        }
        if k % gap == 1 {
            ends.push((
                at(75, 40, (-1, 0)),
                pick(2, at(10, 40, (-1, 0)), south, north),
            ));
        }
        if k % (gap * side) == 0 {
            ends.push((at(40, 10, (0, 1)), at(40, 70, (0, 1))));
            ends.push((at(40, 70, (0, -1)), at(40, 10, (0, -1))));
        }
        trips.spawn_drives(&n, &mut router, &ends, Tick(k));
        spent += trips.iter().count() as u64;
        arrived += trips.step(&n, &mut router, Tick(k)).len();
    }
    (arrived, spent / arrived.max(1) as u64)
}

#[test]
fn measure() {
    for kind in [RoadKind::Small, RoadKind::Medium] {
        for signal in [false, true] {
            for rights in [1, 2, 3] {
                let f = |l| {
                    (0..3)
                        .map(|seed| flow(seed, kind, signal, l, rights, 2, 6, 1200).0)
                        .sum::<usize>()
                };
                println!("{kind:?} {signal} {rights} {} -> {}", f(false), f(true));
            }
        }
    }
}
