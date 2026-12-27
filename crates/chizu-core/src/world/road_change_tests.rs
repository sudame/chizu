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

fn one_way(w: &mut World, a: TilePos, b: TilePos, on: bool) -> ApplyOutcome {
    w.apply(&Command::SetOneWay { from: a, to: b, on })
}

#[test]
fn one_way_roads_keep_their_direction_when_split_upgraded_and_restored() {
    let mut w = town();
    let (a, b) = (t(20, 40), t(50, 40));
    assert_eq!(one_way(&mut w, b, a, true), ApplyOutcome::Applied);
    assert_eq!(
        one_way(&mut w, b, a, true),
        ApplyOutcome::Denied(DenyReason::OneWayUnchanged)
    );
    // どの車も、変えたその場で通る向きへ走り出す。
    for _ in 0..5 {
        w.step();
        for (_, trip) in w.trips.iter().filter(|(_, x)| x.mode() == LaneMode::Car) {
            let p = trip.position();
            assert!(
                !(p.tile.y == 40 && p.tile.x < 50 && p.step == (1, 0)),
                "逆走 {p:?}"
            );
        }
    }
    assert_eq!(
        w.build_road(t(35, 40), t(35, 50), RoadKind::Small),
        ApplyOutcome::Applied
    );
    assert_eq!(
        w.apply(&Command::UpgradeRoad {
            from: a,
            to: b,
            kind: RoadKind::Large
        }),
        ApplyOutcome::Applied
    );
    let line = Line::between(b, a).unwrap();
    let ids = w.network.segments_along(&line);
    assert_eq!(ids.len(), 2);
    for id in ids {
        let dir = w.network.one_way(id).expect("一方通行でなくなった");
        let link = crate::network::LinkId {
            segment: id,
            dir,
            mode: LaneMode::Car,
        };
        assert_eq!(w.network.link_lanes(link).count(), 6);
        let step = w.network.segment_line(id).unwrap().step.0;
        assert_eq!(
            step,
            if dir == crate::network::Dir::Forward {
                -1
            } else {
                1
            }
        );
    }
    w.step();
    let mut back = World::from_snapshot(&w.to_snapshot()).expect("読み戻せない");
    for _ in 0..50 {
        w.step();
        back.step();
    }
    assert_eq!(back.state_hash(), w.state_hash());
    assert_eq!(one_way(&mut w, a, b, false), ApplyOutcome::Applied);
    let line = Line::between(a, b).unwrap();
    assert!(
        w.network
            .segments_along(&line)
            .iter()
            .all(|id| w.network.one_way(*id).is_none())
    );
}

#[test]
fn a_one_way_road_that_would_trap_cars_is_denied() {
    let trap = ApplyOutcome::Denied(DenyReason::OneWayTraps);
    let mut w = town();
    // 行き止まりの道は、どちら向きにもできない。
    let (a, b) = (t(60, 40), t(60, 30));
    assert_eq!(w.build_road(a, b, RoadKind::Small), ApplyOutcome::Applied);
    let before = w.state_hash();
    assert_eq!(one_way(&mut w, a, b, true), trap);
    assert_eq!(one_way(&mut w, b, a, true), trap);
    assert_eq!(w.state_hash(), before);
    // 環状の道は回る向きになら 1 本ずつ変えられ、向かい合わせにはできない。
    let ring = [t(20, 40), t(20, 50), t(50, 50), t(50, 40)];
    let mut w = World::new(1);
    w.money = Money(100_000_000);
    for k in 0..4 {
        let built = w.build_road(ring[k], ring[(k + 1) % 4], RoadKind::Small);
        assert_eq!(built, ApplyOutcome::Applied);
    }
    for k in 0..3 {
        assert_eq!(
            one_way(&mut w, ring[k], ring[k + 1], true),
            ApplyOutcome::Applied
        );
    }
    assert_eq!(one_way(&mut w, ring[0], ring[3], true), trap);
    assert_eq!(
        one_way(&mut w, ring[3], ring[0], true),
        ApplyOutcome::Applied
    );
}

#[test]
fn the_only_road_to_the_highway_cannot_be_one_way() {
    let mut w = World::new(1);
    w.money = Money(100_000_000);
    let inner = w
        .network
        .segments()
        .find_map(|(_, s)| {
            let n = w.network.node(s.a)?;
            (s.kind == crate::network::SegmentKind::Highway).then(|| n.tile())
        })
        .expect("高速道路がない");
    let line = |id| w.network.segment_line(id).unwrap();
    let step = w
        .network
        .segments()
        .map(|(id, _)| line(id).step)
        .next()
        .unwrap();
    // 高速道路の内側の端から街へ延ばし、その先に輪を作る。
    let end = TilePos::new(inner.x - step.0 * 10, inner.y - step.1 * 10);
    let side = |t: TilePos, k: i64| TilePos::new(t.x - step.1 * k, t.y - step.0 * k);
    let far = TilePos::new(end.x - step.0 * 10, end.y - step.1 * 10);
    for (a, b) in [
        (inner, end),
        (end, far),
        (end, side(end, 10)),
        (far, side(far, 10)),
        (side(end, 10), side(far, 10)),
    ] {
        assert_eq!(w.build_road(a, b, RoadKind::Small), ApplyOutcome::Applied);
    }
    let trap = ApplyOutcome::Denied(DenyReason::OneWayTraps);
    assert_eq!(one_way(&mut w, inner, end, true), trap);
    assert_eq!(one_way(&mut w, end, inner, true), trap);
    assert_eq!(one_way(&mut w, end, far, true), ApplyOutcome::Applied);
}
