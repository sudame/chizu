use super::*;
use crate::command::{Heading, RoadKind};
use crate::network::Line;
use crate::tile::TileRect;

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

fn add(n: &mut Network, node: NodeId, arm: Heading) {
    n.check_turn_lane(node, arm, true).unwrap();
    n.set_turn_lane(node, arm, true);
}

struct Traffic {
    net: Network,
    node: NodeId,
    router: AstarRouter,
    trips: Trips,
    seed: u64,
    now: u64,
    /// 着いた車の台数と、走っていた tick 数の和。
    arrived: u64,
    spent: u64,
}

impl Traffic {
    /// 種類 `kind` の東西の道路と小の南北の道路の十字路。`lanes` なら、東西の腕に右折レーンを足す。
    fn new(kind: RoadKind, signal: bool, lanes: bool, seed: u64) -> Traffic {
        let (mut net, node) = cross(kind);
        if signal {
            net.set_signal(node, true).unwrap();
        }
        for h in [Heading::E, Heading::W].into_iter().filter(|_| lanes) {
            add(&mut net, node, h);
        }
        let router = AstarRouter::new(&net);
        Traffic {
            net,
            node,
            router,
            trips: Trips::default(),
            seed,
            now: 0,
            arrived: 0,
            spent: 0,
        }
    }

    /// 東西から 3 tick に 1 台ずつ、10 台のうち 2 台は右折、1 台は左折の車を、南北から 9 tick に 1 台ずつ直進の
    /// 車を出して、1 tick 進める。
    fn step(&mut self) {
        let k = self.now;
        let mut ends = Vec::new();
        let pick = |salt: u64, ahead, left, right| match crate::rng::mix64(
            k * 64 + salt + self.seed * 1_000_003,
        ) % 10
        {
            0 | 1 => right,
            9 => left,
            _ => ahead,
        };
        let (north, south) = (at(40, 20, (0, -1)), at(40, 60, (0, 1)));
        if k.is_multiple_of(3) {
            ends.push((at(5, 40, (1, 0)), pick(1, at(70, 40, (1, 0)), north, south)));
        }
        if k % 3 == 1 {
            ends.push((
                at(75, 40, (-1, 0)),
                pick(2, at(10, 40, (-1, 0)), south, north),
            ));
        }
        if k.is_multiple_of(9) {
            ends.push((at(40, 10, (0, 1)), at(40, 70, (0, 1))));
            ends.push((at(40, 70, (0, -1)), at(40, 10, (0, -1))));
        }
        self.trips
            .spawn_drives(&self.net, &mut self.router, &ends, Tick(k));
        self.spent += self.trips.iter().count() as u64;
        self.arrived += self.trips.step(&self.net, &mut self.router, Tick(k)).len() as u64;
        self.now += 1;
    }

    /// 1 台あたりの、走っていた tick 数。
    fn mean(&self) -> u64 {
        self.spent / self.arrived
    }

    /// 右折レーンにいる車の、レーンと位置。
    fn turning(&self) -> Vec<(LaneId, u32)> {
        let on = |t: &Trip| {
            let l = self.net.turn_lane(t.link()).filter(|l| *l == t.lane)?;
            Some((l, t.offset.0))
        };
        let mut out: Vec<_> = self.trips.iter().filter_map(|(_, t)| on(t)).collect();
        out.sort_unstable();
        out
    }
}

fn mean(kind: RoadKind, signal: bool, lanes: bool) -> u64 {
    let runs = (0..3).map(|seed| {
        let mut t = Traffic::new(kind, signal, lanes, seed);
        for _ in 0..900 {
            t.step();
        }
        t.mean()
    });
    runs.sum::<u64>() / 3
}

/// 右折レーンの目当てである。右折待ちの車が後ろをふさがなくなり、交差点を抜けるまでの時間が縮む。
#[test]
fn a_turn_lane_shortens_trips_through_a_busy_junction() {
    for signal in [false, true] {
        let (before, after) = (
            mean(RoadKind::Small, signal, false),
            mean(RoadKind::Small, signal, true),
        );
        assert!(
            after * 10 <= before * 8,
            "信号 {signal}：{before} から {after} にしか縮まない"
        );
    }
    let (before, after) = (
        mean(RoadKind::Medium, true, false),
        mean(RoadKind::Medium, true, true),
    );
    assert!(after < before, "中の道路：{before} から {after}");
}

#[test]
fn only_right_turners_use_the_lane_and_they_keep_their_distance() {
    let mut t = Traffic::new(RoadKind::Small, true, true, 1);
    let mut most = 0;
    for _ in 0..900 {
        t.step();
        let on = t.turning();
        most = most.max(on.len());
        for w in on.windows(2).filter(|w| w[0].0 == w[1].0) {
            assert!(w[1].1 - w[0].1 >= CAR_LENGTH, "重なった {w:?}");
        }
        for (_, c) in t.trips.iter() {
            if t.net.turn_lane(c.link()) == Some(c.lane) {
                let next = c.next_link().expect("右折レーンで着く車");
                assert!(turn_lane::is_right(&t.net, c.link(), next));
                let (start, _) = turn_lane::turn_zone(&t.net, c.link());
                assert!(c.offset >= start, "レーンの始まりより手前にいる");
            }
        }
        assert!(t.trips.is_consistent(&t.net, true));
    }
    assert!(most >= 3, "右折レーンにほとんど車が並ばない：{most}");
}

#[test]
fn removing_the_lane_puts_its_cars_back_without_overlap() {
    let mut t = Traffic::new(RoadKind::Small, true, true, 2);
    while t.turning().len() < 3 {
        t.step();
    }
    let count = t.trips.iter().count();
    for h in [Heading::E, Heading::W] {
        t.net.set_turn_lane(t.node, h, false);
        t.trips.leave_turn_lanes(&t.net);
    }
    assert_eq!(t.trips.iter().count(), count);
    assert!(t.turning().is_empty());
    assert!(t.trips.is_consistent(&t.net, true));
    for _ in 0..200 {
        t.step();
        assert!(t.trips.is_consistent(&t.net, true));
    }
    assert!(t.arrived > 0);
}

#[test]
fn a_filled_turn_lane_calls_an_arrow_that_holds_the_rest() {
    let (mut n, node) = cross(RoadKind::Small);
    n.set_signal(node, true).unwrap();
    add(&mut n, node, Heading::W);
    let demand = |turning: u8| {
        let mut d = signal::Demand::default();
        d.note(node, 0, |a| (a.cars, a.turning) = (true, turning));
        d.note(node, 2, |a| a.cars = true);
        d
    };
    let arrows = |turning: u8| {
        let d = demand(turning);
        (0..signal::PHASE * 2)
            .filter(|t| signal::state(&n, node, Tick(*t), &d).unwrap().arrow == Some(0))
            .collect::<Vec<_>>()
    };
    assert_eq!(arrows(1), Vec::<u64>::new(), "1 台では出さない");
    let on = arrows(4);
    assert!(
        (8..=signal::GREEN as usize / 2).contains(&on.len()),
        "{on:?}"
    );
    // 矢印のあいだ、右折レーンのある腕は矢印、向かいの腕は赤、交わる腕も赤になる。
    for (step, light) in signal::arm_lights(&n, node, Tick(on[0]), &demand(4)) {
        let want = if step == (-1, 0) {
            signal::Light::Arrow
        } else {
            signal::Light::Red
        };
        assert_eq!(light, want, "{step:?}");
    }
}

#[test]
fn lanes_follow_the_arm_through_changes_to_the_road() {
    let (mut n, node) = cross(RoadKind::Small);
    add(&mut n, node, Heading::W);
    let has = |n: &Network| n.turn_lane_of(node, Heading::W).is_some();
    // 腕の途中に道をつないで区間を分けても、広げても残る。
    road(&mut n, (20, 40), (20, 50), RoadKind::Small);
    assert!(has(&n) && n.is_consistent());
    let line = Line::between(TilePos::new(20, 40), TilePos::new(40, 40)).unwrap();
    let change = n.plan_road_kind(&line, RoadKind::Large).unwrap();
    n.change_road_kind(&change);
    assert!(has(&n) && n.is_consistent());
    // 交差点のすぐ手前に道をつなぐと、車の並ぶ長さがなくなるので消える。
    road(&mut n, (37, 40), (37, 50), RoadKind::Small);
    assert!(!has(&n) && n.is_consistent());
    // 腕を取り壊して引き直しても、戻らない。
    let (mut n, node) = cross(RoadKind::Small);
    add(&mut n, node, Heading::W);
    n.bulldoze(TileRect::from_corners(
        TilePos::new(10, 40),
        TilePos::new(12, 40),
    ))
    .unwrap();
    road(&mut n, (0, 40), (40, 40), RoadKind::Small);
    assert!(n.turn_lane_of(node, Heading::W).is_none() && n.is_consistent());
}

#[test]
fn an_arm_without_a_road_to_the_right_gets_no_lane() {
    let mut n = Network::new();
    road(&mut n, (0, 40), (80, 40), RoadKind::Small);
    road(&mut n, (40, 40), (40, 80), RoadKind::Small);
    let node = n.node_at(TilePos::new(40, 40)).unwrap();
    // 左側通行なので、西から来る車は南へ右折し、東から来る車には右へ出る道がない。
    assert!(n.fits_turn_lane(node, Heading::W));
    assert!(!n.fits_turn_lane(node, Heading::E));
    assert!(n.fits_turn_lane(node, Heading::S));
    assert!(!n.fits_turn_lane(node, Heading::N));
}

#[test]
fn a_turn_lane_raises_what_the_coarse_steps_let_through() {
    let (mut n, node) = cross(RoadKind::Small);
    let link = n.arriving(node, Heading::W).unwrap();
    let mut stats = link_stats::LinkStats::default();
    stats.sync(&n);
    stats.passed(link, 200, Tick(0));
    stats.close_hour(Tick(crate::clock::TICKS_PER_DAY / 24), true);
    let wait = stats.link_waits(link)[0];
    let flow = congestion::flow_permille(&n, link, false);
    let cars = congestion::capacity_cars(&n, link, false);
    add(&mut n, node, Heading::W);
    assert_eq!(congestion::flow_permille(&n, link, false), flow + 500);
    assert_eq!(congestion::capacity_cars(&n, link, false), cars + 4);
    stats.sync(&n);
    let after = stats.link_waits(link)[0];
    assert!(0 < after && after < wait, "{wait} から {after}");
}
