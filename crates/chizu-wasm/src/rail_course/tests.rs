use super::*;
use chizu_core::{Command, Money, RoadKind, ServiceKind};

fn at(x: i64, y: i64) -> TilePos {
    TilePos::new(x, y)
}

fn apply(world: &mut World, commands: impl IntoIterator<Item = Command>) {
    for c in commands {
        let outcome = world.apply(&c);
        assert_eq!(outcome, chizu_core::ApplyOutcome::Applied, "{c:?}");
    }
}

fn rail(from: (i64, i64), to: (i64, i64)) -> Command {
    Command::BuildRail {
        from: at(from.0, from.1),
        to: at(to.0, to.1),
    }
}

/// 駅の線路が y = 58 の x 11〜20 と、y = 8 の x 49〜58 の駅 2 つを、45 度の曲がり 4 つと分岐 1 つのある線路で
/// 結び、路線を作った街。
fn winding() -> World {
    let mut w = World::new_with_money(0, Money(1_000_000_000)).with_unlimited_land();
    for (x0, x1, y) in [(5, 30, 60), (45, 62, 10)] {
        apply(
            &mut w,
            [Command::BuildRoad {
                from: at(x0, y),
                to: at(x1, y),
                kind: RoadKind::Small,
            }],
        );
    }
    for (x, y) in [(20, 59), (58, 9)] {
        apply(
            &mut w,
            [Command::PlaceBuilding {
                kind: ServiceKind::Station,
                at: at(x, y),
                rotation: 2,
            }],
        );
    }
    apply(
        &mut w,
        [
            rail((20, 58), (30, 58)),
            rail((30, 58), (40, 48)),
            rail((40, 48), (40, 14)),
            rail((40, 14), (46, 8)),
            rail((46, 8), (49, 8)),
            rail((40, 34), (30, 24)),
        ],
    );
    let ids: Vec<_> = w.rail().stations().map(|(id, _)| id).collect();
    apply(
        &mut w,
        [Command::CreateLine {
            from: ids[0],
            to: ids[1],
        }],
    );
    w
}

fn cut_of(w: &World, x: i64, y: i64) -> Option<f64> {
    let node = w.rail().node_at(at(x, y)).expect("ノードがない");
    RailCourse::of(w).cuts.get(&node).copied()
}

#[test]
fn bends_and_branches_are_rounded_and_straight_nodes_are_not() {
    let w = winding();
    // 広く空いた曲がり角と分岐は、いちばん緩い曲線になる
    assert_eq!(cut_of(&w, 30, 58), Some(4.0));
    assert_eq!(cut_of(&w, 40, 34), Some(4.0));
    // 駅の線路の端は、まっすぐつながるので折れない
    assert_eq!(cut_of(&w, 20, 58), None);
}

#[test]
fn a_curve_does_not_reach_a_road_inside_the_bend() {
    let mut w = winding();
    // (30, 58) から北東へ曲がる線路の、内側の近くに道路を通す
    apply(
        &mut w,
        [Command::BuildRoad {
            from: at(24, 57),
            to: at(30, 57),
            kind: RoadKind::Small,
        }],
    );
    assert_eq!(cut_of(&w, 30, 58), Some(CUT_TIGHT));
}

#[test]
fn a_bend_at_the_station_stays_clear_of_the_platform() {
    let mut w = winding();
    // 西の駅の、西の端（11, 58）からすぐに曲がる
    apply(&mut w, [rail((11, 58), (5, 52))]);
    let cut = cut_of(&w, 11, 58).expect("曲がり角");
    assert!(cut <= CUT_IN_STATION);
}

/// 道筋は切れ目なくつながり、折り返すところのほかでは、向きが少しずつ変わる。
#[test]
fn the_train_path_is_continuous_and_turns_gradually() {
    let w = winding();
    let course = RailCourse::of(&w);
    let (id, line) = w.rail().lines().next().unwrap();
    for bays in 0..4 {
        let (path, _) = course.path(id, bays, 0).unwrap();
        assert!(
            (path.total() * 8_000.0 - line.path.iter().map(|s| s.len as f64).sum::<f64>()).abs()
                < 1.0
        );
        let step = 0.05;
        let count = (path.total() / step) as usize;
        let mut turns = 0;
        for k in 0..count {
            let s = k as f64 * step;
            let (a, b, c) = (path.at(s), path.at(s + step), path.at(s + 2.0 * step));
            // 曲線は折れ線より少し短く、わたり線は少し長い
            let moved = (b.0 - a.0).hypot(b.1 - a.1);
            assert!(moved < step * 1.1, "s = {s} で {moved} 動く");
            let (h0, h1) = ((b.1 - a.1).atan2(b.0 - a.0), (c.1 - b.1).atan2(c.0 - b.0));
            let turn = (h1 - h0 + core::f64::consts::PI).rem_euclid(core::f64::consts::TAU)
                - core::f64::consts::PI;
            if turn.abs() > 1.0 {
                turns += 1;
            } else {
                assert!(turn.abs() < 0.12, "s = {s} で向きが {turn} 変わる");
            }
        }
        // 向きが急に変わるのは、2 つの終点の折り返しだけである（折り返す点をまたぐ見方が 2 つある）
        assert!((1..=4).contains(&turns), "急に曲がる所が {turns}");
    }
}

/// 終点で折り返した列車は、駅の外のわたり線で左の線路へ移る。左右の移りは線路の幅の中に収まる。
#[test]
fn trains_change_tracks_on_a_crossover_outside_the_terminal() {
    let w = winding();
    let course = RailCourse::of(&w);
    // 終点 2 つの外に、着くときの線と出るときの線が 1 本ずつある
    assert_eq!(course.crossovers.len(), 4);
    for c in &course.crossovers {
        let (a, b) = (c[0], c[c.len() - 1]);
        // どれも、駅の敷地の縁（ノードから半マス）から始まる
        assert!(
            [21.0, 49.0]
                .iter()
                .any(|x| (a.0 - x).abs() < 1e-6 || (b.0 - x).abs() < 1e-6)
        );
    }
}

#[test]
fn the_same_course_gets_the_same_numbers() {
    let mut w = winding();
    let before = RailCourse::of(&w);
    assert_eq!(before, RailCourse::of(&w));
    let ids: Vec<u32> = before.paths.keys().copied().collect();
    // 曲線の形が変わると番号が変わるが、進路の番号は変わらない
    apply(
        &mut w,
        [Command::BuildRoad {
            from: at(24, 57),
            to: at(30, 57),
            kind: RoadKind::Small,
        }],
    );
    let after = RailCourse::of(&w);
    assert!(after.paths.keys().all(|id| !ids.contains(id)));
    let family = |c: &RailCourse| c.paths.values().next().unwrap().family;
    assert_eq!(family(&before), family(&after));
}

/// 終点のすぐ外の線路を取り壊して止まった路線には、道筋もわたり線も作らない。
#[test]
fn a_stopped_line_has_no_course() {
    let mut w = winding();
    apply(
        &mut w,
        [Command::Bulldoze {
            area: chizu_core::TileRect::from_corners(at(25, 58), at(25, 58)),
        }],
    );
    assert!(w.rail().lines().next().unwrap().1.stopped);
    let course = RailCourse::of(&w);
    assert!(course.paths.is_empty() && course.crossovers.is_empty());
}

/// 高架の曲がりは、下の道路にはばまれずに緩く曲がる。
#[test]
fn viaducts_curve_over_roads() {
    let mut w = World::new_with_money(0, Money(1_000_000_000)).with_unlimited_land();
    let high = |from: (i64, i64), to: (i64, i64)| Command::BuildElevatedRail {
        from: at(from.0, from.1),
        to: at(to.0, to.1),
    };
    let road = |from: (i64, i64), to: (i64, i64)| Command::BuildRoad {
        from: at(from.0, from.1),
        to: at(to.0, to.1),
        kind: RoadKind::Small,
    };
    apply(&mut w, [high((0, 8), (20, 8)), high((20, 8), (40, 28))]);
    let cut = |w: &World| {
        let node = w.rail().node_on(Layer::Elevated, at(20, 8)).unwrap();
        RailCourse::of(w).cuts[&node]
    };
    assert_eq!(cut(&w), CUTS[0]);
    apply(&mut w, [road((18, 0), (18, 20)), road((21, 0), (21, 20))]);
    assert_eq!(cut(&w), CUTS[0]);
}
