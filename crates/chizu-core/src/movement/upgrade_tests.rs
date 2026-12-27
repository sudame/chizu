//! 道路の種類を変えたときに、走っている車がおかしくならないことを確かめる。

use super::*;
use crate::command::RoadKind;
use crate::network::Line;
use crate::state_hash::state_hash_of;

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

struct Cars {
    net: Network,
    router: AstarRouter,
    trips: Trips,
}

impl Cars {
    fn new(net: Network) -> Cars {
        Cars {
            router: AstarRouter::new(&net),
            net,
            trips: Trips::default(),
        }
    }

    fn drive(&mut self, from: SidewalkPos, to: SidewalkPos) -> TripId {
        self.trips
            .spawn_drives(&self.net, &mut self.router, &[(from, to)], Tick::ZERO)[0]
            .unwrap()
    }

    fn step(&mut self) -> Vec<TripId> {
        let ended = self.trips.step(&self.net, &mut self.router, Tick::ZERO);
        self.check();
        ended
    }

    /// `from` から `to` への直線が通る道路を `kind` に変え、`World` と同じく経路探索を作り直して探し直す。
    fn change(&mut self, from: (i64, i64), to: (i64, i64), kind: RoadKind) {
        let line = Line::between(TilePos::new(from.0, from.1), TilePos::new(to.0, to.1)).unwrap();
        let change = self.net.plan_road_kind(&line, kind).unwrap();
        self.trips
            .note_before_change(&self.net, &change.segments.iter().copied().collect());
        self.net.change_road_kind(&change);
        assert!(self.router.sync(&self.net));
        let lost = self.trips.reroute(&self.net, &mut self.router);
        assert!(lost.is_empty(), "通れなくなった車がある {lost:?}");
        self.check();
    }

    /// どの車も、いまのリンクの車線の上にいて、同じ車線の車と重ならない。
    fn check(&self) {
        let mut by_lane: Vec<(LaneId, LaneOffset)> = Vec::new();
        for (id, t) in self.trips.iter() {
            let lane = self.net.lane(t.lane()).expect("車が消えた車線にいる");
            let link = t.link();
            assert_eq!(
                (lane.segment, lane.dir, lane.mode),
                (link.segment, link.dir, LaneMode::Car),
                "{id:?} がリンクの外の車線にいる"
            );
            if car::on_road(t) {
                by_lane.push((t.lane(), t.offset()));
            }
        }
        by_lane.sort();
        for w in by_lane.windows(2) {
            if w[0].0 == w[1].0 {
                assert!(w[1].1.0 - w[0].1.0 >= CAR_LENGTH + MIN_GAP, "{w:?}");
            }
        }
    }

    /// すべての車が着くまで進める。止まったまま救済された車がないことも確かめる。
    fn run_until_empty(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.step();
            if self.trips.is_empty() {
                break;
            }
        }
        assert!(
            self.trips.is_empty(),
            "着かない車が {} 台残った",
            self.trips.len()
        );
        let r = self.trips.rescues();
        assert_eq!(
            (r.teleported, r.walked_instead),
            (0, 0),
            "止まったままの車がいた"
        );
    }
}

/// `kind` の道路を東西に 2 区間つなぎ、西の区間の上を両向きに車が走る。東の区間から西へ向かう車もいる。
fn two_ways(kind: RoadKind) -> Cars {
    let mut n = Network::new();
    road(&mut n, (0, 0), (30, 0), kind);
    road(&mut n, (30, 0), (60, 0), kind);
    let mut c = Cars::new(n);
    for _ in 0..6 {
        c.drive(at(2, 0, (1, 0)), at(55, 0, (1, 0)));
    }
    for _ in 0..4 {
        c.drive(at(28, 0, (-1, 0)), at(3, 0, (-1, 0)));
        c.drive(at(50, 0, (-1, 0)), at(5, 0, (-1, 0)));
    }
    for _ in 0..8 {
        c.step();
    }
    c
}

#[test]
fn cars_keep_their_lane_and_arrive_after_the_road_is_upgraded() {
    for from in [RoadKind::Small, RoadKind::Medium] {
        keeps_lanes(from);
    }
}

fn keeps_lanes(from: RoadKind) {
    let mut c = two_ways(from);
    let moving = c.trips.iter().filter(|(_, t)| car::on_road(t)).count();
    assert!(moving >= 8, "走っている車が少ない {moving}");
    let before: Vec<(TripId, SidewalkPos, usize)> = c
        .trips
        .iter()
        .filter(|(_, t)| car::on_road(t))
        .map(|(id, t)| {
            let index = c
                .net
                .link_lanes(t.link())
                .position(|l| l == t.lane())
                .unwrap();
            (id, t.position(), index)
        })
        .collect();
    if from == RoadKind::Medium {
        assert!(
            before.iter().any(|b| b.2 == 1),
            "2 番めの車線を走る車がいない"
        );
    }
    let shown: Vec<_> = before
        .iter()
        .map(|(id, _, _)| c.trips.get(*id).unwrap().shift(&c.net))
        .collect();
    c.change((0, 0), (30, 0), RoadKind::Large);
    // 描くずれは、種類を変える直前と同じところから移り始める。
    for ((id, _, _), shift) in before.iter().zip(shown) {
        assert_eq!(
            c.trips.get(*id).unwrap().shift(&c.net),
            shift,
            "{id:?} が飛んで見える"
        );
    }
    // 位置と、リンクの中の車線の番号は変わらない。
    for (id, pos, index) in before {
        let t = c.trips.get(id).unwrap();
        assert!(car::on_road(t), "{id:?} が車線から外れた");
        assert_eq!(t.position(), pos, "{id:?} の位置が飛んだ");
        let now = c
            .net
            .link_lanes(t.link())
            .position(|l| l == t.lane())
            .unwrap();
        assert_eq!(now, index, "{id:?} の車線が変わった");
    }
    c.run_until_empty(400);
}

/// 大きい道路の 3 車線に並んで走る車がいるところで、小さい道路に下げる。
fn narrowed(check_spread: bool) -> u64 {
    let mut n = Network::new();
    road(&mut n, (0, 0), (40, 0), RoadKind::Large);
    road(&mut n, (40, 0), (70, 0), RoadKind::Large);
    let mut c = Cars::new(n);
    for _ in 0..12 {
        c.drive(at(5, 0, (1, 0)), at(65, 0, (1, 0)));
    }
    for _ in 0..6 {
        c.step();
    }
    if check_spread {
        let lanes: std::collections::BTreeSet<LaneId> = c
            .trips
            .iter()
            .filter(|(_, t)| car::on_road(t))
            .map(|(_, t)| t.lane())
            .collect();
        assert_eq!(lanes.len(), 3, "3 車線に並んでいない");
    }
    // 長く止まっていた車でも、車線が減って待つ車になったら、待ち始めから数え直す。
    for t in c.trips.rows.iter_mut().flatten() {
        t.stalled = junction::RESCUE;
    }
    c.change((0, 0), (40, 0), RoadKind::Small);
    let waiting: Vec<u32> = c
        .trips
        .iter()
        .filter(|(_, t)| t.waiting)
        .map(|(_, t)| t.stalled)
        .collect();
    assert!(!waiting.is_empty(), "待つ車になった車がいない");
    assert!(waiting.iter().all(|s| *s == 0), "{waiting:?}");
    let h = state_hash_of(&c.trips);
    c.run_until_empty(600);
    h
}

#[test]
fn cars_merge_without_overlapping_after_the_road_is_narrowed() {
    let one = narrowed(true);
    #[cfg(feature = "parallel")]
    for threads in [1, 4] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        assert_eq!(pool.install(|| narrowed(false)), one);
    }
}

#[test]
fn cars_pushed_off_a_narrowed_road_count_as_stopped_on_the_road() {
    use crate::world::CarSample;

    let mut n = Network::new();
    road(&mut n, (0, 0), (40, 0), RoadKind::Large);
    road(&mut n, (40, 0), (70, 0), RoadKind::Large);
    let mut c = Cars::new(n);
    for _ in 0..12 {
        c.drive(at(5, 0, (1, 0)), at(65, 0, (1, 0)));
    }
    for _ in 0..6 {
        c.step();
    }
    c.change((0, 0), (40, 0), RoadKind::Small);
    let off: Vec<&Trip> = c
        .trips
        .iter()
        .filter(|(_, t)| t.waiting)
        .map(|(_, t)| t)
        .collect();
    assert!(!off.is_empty(), "車線を外れた車がいない");
    // 区間の途中で車線に戻るのを待つ車は、建物の前から出発を待つ車ではない。
    assert!(off.iter().all(|t| t.rejoining && !t.waiting_to_depart()));
    let before = CarSample::of(&c.trips, &c.net);
    assert_eq!(before.waiting_at_curb(), 0);
    assert!(before.stopped_on_road_since(&before) >= off.len());
    // 止まっている車として、道路の遅れにも数える。
    let link = off[0].link();
    let on_link = c
        .trips
        .iter()
        .filter(|(_, t)| t.link() == link && t.speed.0 < congestion::QUEUED_BELOW)
        .count() as u64;
    assert_eq!(
        c.trips.queue_delays(&c.net, Tick::ZERO).get(link),
        on_link * congestion::QUEUE_MS_PER_CAR / c.net.link_lanes(link).count() as u64
    );
    c.run_until_empty(600);
}

impl Cars {
    /// `from` から `to` への直線が通る道路を一方通行にするか戻し、`World` と同じく探し直す。
    fn one_way(&mut self, from: (i64, i64), to: (i64, i64), on: bool) {
        let line = Line::between(TilePos::new(from.0, from.1), TilePos::new(to.0, to.1)).unwrap();
        let changes = self.net.plan_one_way(&line, on).unwrap();
        self.trips
            .note_before_change(&self.net, &changes.iter().map(|c| c.segment).collect());
        self.net.change_one_way(&changes);
        assert!(self.router.sync(&self.net));
        let lost = self.trips.reroute(&self.net, &mut self.router);
        assert!(lost.is_empty(), "通れなくなった車がある {lost:?}");
        self.check();
    }
}

/// 東西の 2 本の通りを、両端と真ん中の南北の道でつないだ街区。
fn block(kind: RoadKind) -> Network {
    let mut n = Network::new();
    road(&mut n, (0, 0), (40, 0), kind);
    road(&mut n, (0, 20), (40, 20), kind);
    for x in [0, 20, 40] {
        road(&mut n, (x, 0), (x, 20), kind);
    }
    n
}

#[test]
fn cars_on_a_road_made_one_way_all_arrive_and_never_drive_against_it() {
    for kind in [
        RoadKind::Small,
        RoadKind::Medium,
        RoadKind::Large,
        RoadKind::Bus,
    ] {
        let mut c = Cars::new(block(kind));
        for x in [3, 8, 24, 30] {
            c.drive(at(x, 0, (1, 0)), at(35, 0, (1, 0)));
            c.drive(at(x + 5, 0, (-1, 0)), at(3, 0, (-1, 0)));
            c.drive(at(x, 20, (1, 0)), at(12, 0, (-1, 0)));
        }
        for _ in 0..6 {
            c.step();
        }
        assert!(c.trips.iter().any(|(_, t)| t.step.0 < 0));
        c.one_way((0, 0), (40, 0), true);
        c.one_way((40, 20), (0, 20), true);
        for _ in 0..600 {
            c.step();
            for (_, t) in c.trips.iter() {
                let y = t.position().tile.y;
                if t.step.1 == 0 {
                    assert_eq!(t.step.0, if y == 0 { 1 } else { -1 }, "{kind:?} を逆走した");
                }
            }
            if c.trips.is_empty() {
                break;
            }
        }
        c.run_until_empty(1);
    }
}

#[test]
fn a_one_way_road_uses_every_lane_in_one_direction() {
    let mut c = Cars::new(block(RoadKind::Small));
    c.one_way((20, 0), (40, 0), true);
    let (link, _) = at(25, 0, (-1, 0))
        .resolve_on(&c.net, LaneMode::Car)
        .unwrap();
    assert_eq!(c.net.link_lanes(link).count(), 2);
    for _ in 0..8 {
        c.drive(at(2, 0, (1, 0)), at(38, 0, (1, 0)));
    }
    let mut used = std::collections::BTreeSet::new();
    for _ in 0..300 {
        c.step();
        let on = c.trips.iter().filter(|(_, t)| t.link() == link);
        used.extend(on.filter_map(|(_, t)| c.net.link_lanes(t.link()).position(|l| l == t.lane())));
    }
    assert!(c.trips.is_empty());
    assert_eq!(used.into_iter().collect::<Vec<_>>(), [0, 1]);
}

#[test]
fn a_door_on_either_side_of_a_one_way_road_is_reached_at_the_same_spot() {
    let mut c = Cars::new(block(RoadKind::Medium));
    let spots = [at(5, 0, (1, 0)), at(6, 0, (-1, 0))].map(|p| SidewalkPos {
        along: LaneOffset(3_000),
        ..p
    });
    let world = spots.map(|p| p.world());
    c.one_way((40, 0), (0, 0), true);
    for (p, w) in spots.into_iter().zip(world) {
        let (link, offset) = p.resolve_on(&c.net, LaneMode::Car).unwrap();
        assert_eq!(link.dir, crate::network::Dir::Backward);
        let on = SidewalkPos::on_any_link(&c.net, link, offset).unwrap();
        assert_eq!((on.step, on.world()), ((-1, 0), w));
        // 歩道は、これまでどおり両側にある。
        let (walk, _) = p.resolve(&c.net).unwrap();
        assert_eq!(walk.dir == link.dir, p.step == (-1, 0));
        assert!(curb::curb_spot(&c.net, p).is_some_and(|s| curb::may_stop(&c.net, s)));
    }
    // 1 本の道に 1 台ずつ、行き先が手前にあるときは街区を回って着く。
    c.drive(at(5, 0, (1, 0)), at(12, 0, (1, 0)));
    c.run_until_empty(400);
}
