//! 道路を分けたり取り壊したりしても、そこにいた車と人の車線と描く位置が保たれることを確かめる。

use super::*;
use crate::command::Command;
use crate::network::LaneMode;
use crate::units::LaneOffset;

fn t(x: i64, y: i64) -> TilePos {
    TilePos::new(x, y)
}

fn at(x: i64, step: (i8, i8)) -> SidewalkPos {
    SidewalkPos {
        tile: t(x, 40),
        step,
        along: LaneOffset(0),
    }
}

/// 片側 2 車線の道路の上を、車が 2 車線に並んで走り、人が歩いている街。
/// 道路は x=20 から x=50 で、x=70 まで次の区間が続く。
fn town() -> World {
    let mut w = World::new(1);
    w.money = Money(100_000_000);
    for (a, b) in [(20, 50), (50, 70)] {
        let built = w.build_road(t(a, 40), t(b, 40), RoadKind::Medium);
        assert_eq!(built, ApplyOutcome::Applied);
    }
    // 取り壊しても遠回りできるよう、道路の南に回り道を作る
    for (a, b) in [
        (t(20, 40), t(20, 50)),
        (t(20, 50), t(70, 50)),
        (t(70, 50), t(70, 40)),
        (t(50, 40), t(50, 50)),
    ] {
        assert_eq!(w.build_road(a, b, RoadKind::Small), ApplyOutcome::Applied);
    }
    w.sync_router();
    let home = SidewalkPos {
        tile: t(70, 43),
        step: (0, 1),
        along: LaneOffset(0),
    };
    for i in 0..8 {
        w.spawn_walk(at(22 + i, (1, 0)), home).unwrap();
        w.trips
            .spawn_drives(
                &w.network,
                &mut w.router.router,
                &[(at(22, (1, 0)), home)],
                Tick::ZERO,
            )
            .remove(0)
            .unwrap();
    }
    for _ in 0..12 {
        w.step();
    }
    w
}

type Shown = (TripId, SidewalkPos, Option<usize>, (Mm, Mm));

/// 車道か歩道にいる移動の、位置、リンクの中の車線の番号、描くずれ。
fn shown(w: &World) -> Vec<Shown> {
    let all = TileRect::from_corners(t(-200, -200), t(200, 200));
    w.movers_in(all)
        .iter()
        .map(|m| {
            let trip = w.trips.get(m.id).unwrap();
            let index = w
                .network
                .link_lanes(trip.link())
                .position(|l| l == trip.lane());
            (m.id, trip.position(), index, m.shift)
        })
        .collect()
}

fn check(before: &[Shown], w: &World) {
    assert_eq!(before.len(), 16);
    let cars = before
        .iter()
        .filter(|b| w.trips.get(b.0).unwrap().mode() == LaneMode::Car);
    assert!(cars.clone().count() == 8 && cars.clone().any(|b| b.2 == Some(1)));
    assert!(before.iter().all(|b| b.3 != (Mm(0), Mm(0))));
    // 止めたままなら、車線の番号は次に進めるときまで決まらないが、描く位置は変わらない
    let place = |b: &Shown| (b.0, b.1, b.3);
    assert_eq!(
        before.iter().map(place).collect::<Vec<_>>(),
        shown(w).iter().map(place).collect::<Vec<_>>()
    );
    // 進めるときの探し直しで、車線の番号も描く位置も引き継ぐ
    let mut next = w.clone();
    next.sync_router();
    assert_eq!(before, shown(&next));
    // 止めているあいだに書き出して読み戻しても、続きは同じになる
    let mut loaded = World::from_snapshot(&w.to_snapshot()).unwrap();
    assert_eq!(loaded.state_hash(), w.state_hash());
    let mut kept = w.clone();
    for _ in 0..3 {
        kept.step();
        loaded.step();
    }
    assert_eq!(loaded.state_hash(), kept.state_hash());
}

#[test]
fn trips_keep_their_lanes_and_drawn_positions_when_a_road_is_split() {
    let mut w = town();
    let before = shown(&w);
    // 車と人の先で T 字につなぐ
    let built = w.apply(&Command::BuildRoad {
        from: t(40, 40),
        to: t(40, 30),
        kind: RoadKind::Small,
    });
    assert_eq!(built, ApplyOutcome::Applied);
    check(&before, &w);
}

#[test]
fn trips_keep_their_lanes_and_drawn_positions_when_the_road_ahead_is_bulldozed() {
    let mut w = town();
    let before = shown(&w);
    // いまいる区間は残り、先の区間がなくなる
    let removed = w.apply(&Command::Bulldoze {
        area: TileRect::from_corners(t(60, 40), t(60, 40)),
    });
    assert_eq!(removed, ApplyOutcome::Applied);
    check(&before, &w);
}

#[test]
fn trips_survive_when_a_bulldozed_road_is_rebuilt_before_the_next_step() {
    let mut w = town();
    let before = shown(&w);
    let removed = w.apply(&Command::Bulldoze {
        area: TileRect::from_corners(t(35, 40), t(35, 40)),
    });
    assert_eq!(removed, ApplyOutcome::Applied);
    let built = w.apply(&Command::BuildRoad {
        from: t(20, 40),
        to: t(50, 40),
        kind: RoadKind::Medium,
    });
    assert_eq!(built, ApplyOutcome::Applied);
    check(&before, &w);
}
