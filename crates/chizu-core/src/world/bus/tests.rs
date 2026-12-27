//! バスの路線を引いて走らせるテスト。

use super::*;
use crate::TICKS_PER_DAY;
use crate::command::{Command, RoadKind, SimSpeed};
use crate::movement::Via;
use crate::movement::curb::CurbUser;
use crate::rail::rider_tests::{rail_town, street_town};
use crate::tile::TileRect;
use crate::world::ApplyOutcome;

fn at(x: i64, y: i64) -> TilePos {
    TilePos::new(x, y)
}

fn ok(outcome: ApplyOutcome) {
    assert_eq!(outcome, ApplyOutcome::Applied);
}

fn run(w: &mut World, ticks: u64) {
    for _ in 0..ticks {
        w.step();
    }
}

/// 約 2km 離れた住宅と工場を通りで結んだ街に、バスの路線を引く。
fn bus_town(buses: u8) -> (World, LineId) {
    let (mut w, _) = street_town(5, &[], &[]);
    let (from, to) = (at(-130, 0), at(130, 0));
    ok(w.apply(&Command::CreateBusLine { from, to }));
    let line = w.rail().bus_lines().next().unwrap().0;
    ok(w.apply(&Command::SetLineTrains {
        line,
        trains: buses,
    }));
    (w, line)
}

#[test]
fn only_a_stop_with_running_buses_raises_the_land() {
    let land_at_the_stop = |buses| {
        let (mut w, line) = bus_town(buses);
        w.refresh_environment();
        w.environment().at(stop_tiles(&w, line)[0]).land_value()
    };
    assert!(land_at_the_stop(2) > land_at_the_stop(0));
}

/// 路線の停留所のマス。
fn stop_tiles(w: &World, line: LineId) -> Vec<TilePos> {
    let stops = &w.rail().bus_line(line).unwrap().stops;
    stops.iter().map(|s| w.bus_spot(*s).unwrap().tile).collect()
}

fn denied(w: &mut World, c: &Command, r: DenyReason) {
    let before = w.state_hash();
    assert_eq!(w.apply(c), ApplyOutcome::Denied(r));
    assert_eq!(w.state_hash(), before);
}

#[test]
fn a_line_puts_its_stops_and_pays_for_them() {
    let (mut w, _) = street_town(5, &[], &[]);
    let money = w.money();
    let (from, to) = (at(-100, 0), at(100, 0));
    ok(w.apply(&Command::CreateBusLine { from, to }));
    assert_eq!(money - w.money(), Money(2 * BUS_STOP_COST.0));
    assert_eq!(w.rail().bus_stops().count(), 2);
    // 近くを指した路線は、同じバス停を使い、バス停の費用はかからない。
    let money = w.money();
    let (from, to) = (at(-98, 0), at(101, 0));
    ok(w.apply(&Command::CreateBusLine { from, to }));
    assert_eq!(w.money(), money);
    assert_eq!(w.rail().bus_stops().count(), 2);
    // 路線をなくすと、使わなくなったバス停も消える。
    let lines: Vec<LineId> = w.rail().bus_lines().map(|(id, _)| id).collect();
    ok(w.apply(&Command::RemoveLine { line: lines[0] }));
    assert_eq!(w.rail().bus_stops().count(), 2);
    ok(w.apply(&Command::RemoveLine { line: lines[1] }));
    assert_eq!(w.rail().bus_stops().count(), 0);
}

#[test]
fn bad_places_are_denied_without_changing_the_town() {
    let (mut w, line) = bus_town(2);
    let far = at(-130, 0);
    let new = |to| Command::CreateBusLine { from: far, to };
    denied(&mut w, &new(at(0, 9)), DenyReason::NoBusRoad);
    denied(&mut w, &new(at(-128, 0)), DenyReason::StationInLine);
    denied(&mut w, &new(at(4_000, 0)), DenyReason::NotOwned);
    let extend = |at| Command::ExtendBusLine { line, at };
    denied(&mut w, &extend(at(130, 0)), DenyReason::StationInLine);
    denied(&mut w, &extend(far), DenyReason::StationInLine);
    // 離れた道路には、バスが着けない。
    ok(w.apply(&Command::BuildRoad {
        from: at(-60, 60),
        to: at(-20, 60),
        kind: RoadKind::Small,
    }));
    denied(&mut w, &new(at(-40, 60)), DenyReason::NoBusRoute);
    w.money = Money(BUS_STOP_COST.0 - 1);
    denied(&mut w, &new(at(0, 0)), DenyReason::NotEnoughMoney);
}

#[test]
fn buses_run_back_and_forth_and_carry_commuters() {
    let (mut w, line) = bus_town(4);
    let mut arrivals = std::collections::BTreeSet::new();
    let (mut most, mut bused) = (0, 0);
    for _ in 0..4 * TICKS_PER_DAY {
        w.step();
        for (_, b) in w.rail().buses() {
            if b.state != BusState::Driving {
                arrivals.insert(b.next);
            }
        }
        most = most.max(w.rail().buses_on(line));
        bused = bused.max(w.traffic().today.bused);
    }
    assert_eq!(arrivals.len(), 2);
    assert_eq!(most, 4);
    assert!(bused > 0, "だれもバスで移動していない");
}

/// 台数を減らすと、余ったバスは終点で消える。0 台にすると、みないなくなる。
#[test]
fn fewer_buses_leave_at_the_ends() {
    let (mut w, line) = bus_town(3);
    run(&mut w, 2_000);
    assert_eq!(w.rail().buses_on(line), 3);
    for n in [1, 0] {
        ok(w.apply(&Command::SetLineTrains { line, trains: n }));
        run(&mut w, 2_000);
        assert_eq!(w.rail().buses_on(line), usize::from(n));
    }
    let mut stopped = w.trips().curb_stops();
    assert!(stopped.all(|(_, s)| s.user != CurbUser::Bus));
}

#[test]
fn a_line_can_grow_into_a_loop() {
    let (mut w, line) = bus_town(2);
    for (from, to) in [
        ((-90, 0), (-90, 50)),
        ((90, 0), (90, 50)),
        ((-90, 50), (90, 50)),
    ] {
        ok(w.apply(&Command::BuildRoad {
            from: at(from.0, from.1),
            to: at(to.0, to.1),
            kind: RoadKind::Small,
        }));
    }
    run(&mut w, 300);
    ok(w.apply(&Command::ExtendBusLine {
        line,
        at: at(0, 50),
    }));
    ok(w.apply(&Command::ExtendBusLine {
        line,
        at: at(-130, 0),
    }));
    let l = w.rail().bus_line(line).unwrap();
    assert!(l.looped);
    assert_eq!((l.stops.len(), l.calls().len()), (3, 3));
    denied(
        &mut w,
        &Command::ExtendBusLine { line, at: at(0, 0) },
        DenyReason::LineLimit,
    );
    let paths = w.bus_line_paths(line);
    let tiles = stop_tiles(&w, line);
    assert_eq!(paths.len(), 3);
    for (k, p) in paths.iter().enumerate() {
        let ends = (*p.first().unwrap(), *p.last().unwrap());
        assert_eq!(ends, (tiles[(k + 1) % 3], tiles[(k + 2) % 3]));
    }
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..3_000 {
        w.step();
        seen.extend(w.rail().buses().map(|(_, b)| b.next));
    }
    assert_eq!(seen.len(), 3);
}

/// 停留所の道路を壊すと、その停留所だけが路線から外れる。残りが 1 つになれば、路線もバスもなくなる。
#[test]
fn bulldozing_the_road_drops_the_stop() {
    let (mut w, line) = bus_town(3);
    for y in [40, -40] {
        ok(w.apply(&Command::BuildRoad {
            from: at(0, 0),
            to: at(0, y),
            kind: RoadKind::Small,
        }));
    }
    ok(w.apply(&Command::ExtendBusLine {
        line,
        at: at(0, 30),
    }));
    run(&mut w, 1_500);
    ok(w.apply(&Command::Bulldoze {
        area: TileRect::from_corners(at(0, 20), at(0, 20)),
    }));
    assert_eq!(stop_tiles(&w, line).len(), 2);
    run(&mut w, 1_500);
    assert_eq!(w.rail().buses_on(line), 3);
    ok(w.apply(&Command::Bulldoze {
        area: TileRect::from_corners(at(130, 0), at(130, 0)),
    }));
    assert_eq!(w.rail().bus_lines().count(), 0);
    assert_eq!(w.rail().buses().count(), 0);
    assert_eq!(w.rail().bus_stops().count(), 0);
    run(&mut w, 100);
    w.check_refs().unwrap();
}

/// 駅のそばを指すと、バス停を置かずに駅に停まる。
#[test]
fn a_bus_line_can_call_at_a_rail_station() {
    let (mut w, _, west, _) = rail_town(5, 3);
    let near = w.bus_spot(west).unwrap().tile;
    ok(w.apply(&Command::CreateBusLine {
        from: near,
        to: at(0, 0),
    }));
    let (line, l) = w.rail().bus_lines().next().unwrap();
    assert_eq!(l.stops[0], west);
    assert_eq!(w.rail().bus_stops().count(), 1);
    run(&mut w, 500);
    assert_eq!(w.rail().buses_on(line), 2);
    // 駅を壊すと、路線もなくなる。
    let area = w.rail().station(west).unwrap().area;
    ok(w.apply(&Command::Bulldoze { area }));
    assert_eq!(w.rail().bus_lines().count(), 0);
    run(&mut w, 100);
    w.check_refs().unwrap();
}

/// 途中で書き出して読み戻した街も、同じ操作で作り直した街も、同じ街になる。
#[test]
fn a_bus_town_is_deterministic_and_survives_a_snapshot() {
    let (mut a, _) = bus_town(4);
    let (mut b, _) = bus_town(4);
    run(&mut a, 3 * TICKS_PER_DAY / 2);
    run(&mut b, 3 * TICKS_PER_DAY / 2);
    assert_eq!(a.state_hash(), b.state_hash());
    a.check_refs().unwrap();
    let bytes = a.to_snapshot();
    let mut c = World::from_snapshot(&bytes).unwrap();
    assert_eq!(a.state_hash(), c.state_hash());
    run(&mut a, TICKS_PER_DAY / 2);
    run(&mut c, TICKS_PER_DAY / 2);
    assert_eq!(a.state_hash(), c.state_hash());
}

/// 乗り換えの進路を絞る時間は、走って測っても変わらない。変わると、表を作り直した時点によって人の選び方が変わり、
/// 保存した所から続けた街が食い違う。
#[test]
fn measured_times_do_not_change_the_transfer_table() {
    let (mut w, line) = bus_town(4);
    let ticks = |w: &World| {
        let l = w.rail().bus_line(line).unwrap();
        (l.free_ticks().to_vec(), l.segment_ticks().to_vec())
    };
    let (free, live) = ticks(&w);
    assert_eq!(free, live);
    run(&mut w, TICKS_PER_DAY);
    let after = ticks(&w);
    assert_eq!(after.0, free);
    assert_ne!(after.1, live);
}

/// 朝の見込みは、朝に測った日の値になる。測っていない時間帯は、直前に測った値を使う。
#[test]
fn rush_hours_have_their_own_times() {
    let (mut w, line) = bus_town(4);
    let slot = 8;
    let l = w.rail().bus_line(line).unwrap();
    assert_eq!(l.ticks_at(slot), l.segment_ticks());
    run(&mut w, TICKS_PER_DAY + 1);
    let known = w.rail().bus_line(line).unwrap().ticks_at(slot);
    run(&mut w, TICKS_PER_DAY / 4);
    assert_eq!(w.rail().bus_line(line).unwrap().ticks_at(slot), known);
}

/// 粗い計算でもバスは走って人を運び、速さを戻しても続く。
#[test]
fn buses_keep_running_at_every_speed() {
    let (mut w, line) = bus_town(3);
    run(&mut w, 1_000);
    let mut bused = 0;
    for speed in [SimSpeed::MAX, SimSpeed::NORMAL] {
        ok(w.apply(&Command::SetSimSpeed { speed }));
        for _ in 0..2 * TICKS_PER_DAY {
            w.step();
            bused = bused.max(w.traffic().today.bused);
        }
        assert_eq!(w.rail().buses_on(line), 3);
        w.check_refs().unwrap();
    }
    assert!(bused > 0);
}

/// 路線をなくすと、乗っている人は向かっていた停留所から歩く。その場で着いたことにはしない。
#[test]
fn riders_of_a_removed_line_walk_on() {
    let (mut w, line) = bus_town(4);
    let riding = |w: &World| w.rail().riders().filter(|(_, r)| r.train.is_some()).count();
    while riding(&w) == 0 {
        w.step();
        assert!(w.tick().0 < 4 * TICKS_PER_DAY, "だれも乗らない");
    }
    let before = w.traffic().today;
    ok(w.apply(&Command::RemoveLine { line }));
    let after = w.traffic().today;
    assert_eq!((after.arrived, after.bused), (before.arrived, before.bused));
    assert_eq!(w.rail().bus_stops().count(), 0);
    run(&mut w, 200);
    w.check_refs().unwrap();
}

/// 余って消えるバスは、最後の停留所で人を乗せない。
#[test]
fn a_leaving_bus_takes_no_one_aboard() {
    let (mut w, line) = bus_town(6);
    for _ in 0..3 {
        run(&mut w, TICKS_PER_DAY / 3);
        let evicted = w.rail().ride_tally().evicted;
        for trains in [1, 6] {
            ok(w.apply(&Command::SetLineTrains { line, trains }));
            run(&mut w, TICKS_PER_DAY / 6);
        }
        assert_eq!(w.rail().ride_tally().evicted, evicted);
    }
}

/// 交差点を避けてずれた先の近くにバス停があれば、それを使う。答えた位置を指し直しても、同じ答えになる。
#[test]
fn pressing_the_answered_spot_gives_the_same_answer() {
    let (w, _) = bus_town(2);
    for x in -140..140 {
        let Ok(call) = w.bus_call(at(x, 0)) else {
            continue;
        };
        let spot = w.call_spot(call).unwrap().tile;
        let again = w.bus_call(spot).unwrap();
        assert_eq!(again.existing(), call.existing(), "{x}");
        assert_eq!(w.call_spot(again).unwrap().tile, spot, "{x}");
    }
}

/// 短い路線でも、台数を増やせば、いつ増やしてもバスが出てくる。
#[test]
fn added_buses_come_out_on_a_short_line() {
    for start in (0..400).step_by(37) {
        let mut w = World::new(1);
        let (from, to, kind) = (at(0, 32), at(40, 32), RoadKind::Small);
        ok(w.apply(&Command::BuildRoad { from, to, kind }));
        let (from, to) = (at(4, 32), at(32, 32));
        ok(w.apply(&Command::CreateBusLine { from, to }));
        run(&mut w, start);
        let (line, _) = w.rail().bus_lines().next().unwrap();
        for trains in 2..=5 {
            ok(w.apply(&Command::SetLineTrains { line, trains }));
            run(&mut w, 300);
            let running = w.rail().buses().count();
            assert_eq!(running, usize::from(trains), "{start} tick 走らせたあと");
        }
    }
}

/// 終点で人を乗せたバスは、台数を減らしても、その人たちを運んでから消える。
#[test]
fn a_loaded_bus_carries_its_riders_before_leaving() {
    let (mut w, line) = bus_town(6);
    let loaded = |w: &World| {
        let calls = w.rail().bus_line(line).unwrap().calls();
        w.rail().buses().any(|(id, b)| {
            b.state != BusState::Driving
                && calls[b.next as usize].terminal
                && w.rail().riders().any(|(_, r)| r.train == Some(id))
        })
    };
    while !loaded(&w) {
        w.step();
        assert!(w.tick().0 < 4 * TICKS_PER_DAY, "だれも乗らない");
    }
    let evicted = w.rail().ride_tally().evicted;
    ok(w.apply(&Command::SetLineTrains { line, trains: 1 }));
    run(&mut w, 1000);
    assert_eq!(w.rail().ride_tally().evicted, evicted);
    assert_eq!(w.rail().buses().count(), 1);
}

/// 通りを西の端から東の端まで走る車を 1 台出す。
fn drive_along(w: &mut World) {
    let spot = |x| SidewalkPos {
        tile: at(x, 0),
        step: (1, 0),
        along: crate::units::LaneOffset(0),
    };
    let (net, now) = (&w.network, w.tick);
    let router = &mut w.router.router;
    w.trips
        .spawn_drives(net, router, &[(spot(-150), spot(150))], now);
}

/// 混んだバス通りのバスは、空いた並行する道があっても、自分の車線のある通りを走り続ける。ほかの車は並行する道へ回る。
#[test]
fn buses_stay_on_their_street_when_the_cars_jam() {
    for speed in [SimSpeed::NORMAL, SimSpeed::new(48).unwrap(), SimSpeed::MAX] {
        let (mut w, _) = jammed_town(RoadKind::Bus, speed);
        for ((ax, ay), (bx, by)) in [
            ((-140, 0), (-140, 30)),
            ((-140, 30), (140, 30)),
            ((140, 30), (140, 0)),
        ] {
            let (from, to, kind) = (at(ax, ay), at(bx, by), RoadKind::Medium);
            ok(w.apply(&Command::BuildRoad { from, to, kind }));
        }
        let (mut on, mut off, mut cars_off) = (0, 0, 0);
        for t in 0..3_000 {
            if t % 2 == 0 {
                drive_along(&mut w);
            }
            w.step();
            for (_, trip) in w.trips.iter().filter(|(_, t)| !t.waiting()) {
                let here = w.network.has_bus_lane(trip.link());
                match (trip.is_bus(), here) {
                    (true, true) => on += 1,
                    (true, false) => off += 1,
                    (false, false) => cars_off += 1,
                    _ => {}
                }
            }
        }
        assert!(on > 500, "{speed:?}：バスが走っていない（{on}）");
        assert_eq!(off, 0, "{speed:?}：バス通りの外を走った");
        assert!(cars_off > 0, "{speed:?}：車が混んでいない");
    }
}

/// 種類 `kind` の通りを車で混ませ、速さ `speed` でバスを走らせた街と、路線。
fn jammed_town(kind: RoadKind, speed: SimSpeed) -> (World, LineId) {
    let (mut w, line) = bus_town(2);
    if kind != RoadKind::Medium {
        let (from, to) = (at(-160, 0), at(160, 0));
        ok(w.apply(&Command::UpgradeRoad { from, to, kind }));
    }
    for x in [-90, 95] {
        let (from, to, kind) = (at(x, -30), at(x, 30), RoadKind::Large);
        ok(w.apply(&Command::BuildRoad { from, to, kind }));
    }
    ok(w.apply(&Command::SetSimSpeed { speed }));
    let spot = |x, y, step| SidewalkPos {
        tile: at(x, y),
        step,
        along: crate::units::LaneOffset(0),
    };
    for t in 0..4_000 {
        w.step();
        if t < 3_000 && t % 2 == 0 {
            let drives = [
                (spot(-150, 0, (1, 0)), spot(150, 0, (1, 0))),
                (spot(150, 0, (-1, 0)), spot(-150, 0, (-1, 0))),
                (spot(-90, -28, (0, 1)), spot(-90, 28, (0, 1))),
                (spot(95, 28, (0, -1)), spot(95, -28, (0, -1))),
            ];
            let (net, now) = (&w.network, w.tick);
            let router = &mut w.router.router;
            w.trips.spawn_drives(net, router, &drives, now);
        }
        if speed == SimSpeed::NORMAL {
            for (id, trip) in w.trips.iter().filter(|(_, t)| !t.waiting()) {
                let link = trip.link();
                if w.network.has_bus_lane(link) {
                    let first = w.network.link_lanes(link).next() == Some(trip.lane());
                    assert_eq!(first, trip.is_bus(), "{id:?} の車線が違う");
                }
            }
        }
    }
    w.check_refs().unwrap();
    (w, line)
}

/// 混んだ細い通りをバス通りにすると、車の車線は同じ数のまま、バスだけが列に並ばずに走る。どの速さで遊んでも同じである。
#[test]
fn buses_pass_the_jam_on_a_bus_street() {
    for speed in [SimSpeed::NORMAL, SimSpeed::new(48).unwrap(), SimSpeed::MAX] {
        let lap = |kind| {
            let (w, line) = jammed_town(kind, speed);
            w.rail().bus_line(line).unwrap().round_trip_ticks()
        };
        let (shared, own) = (lap(RoadKind::Small), lap(RoadKind::Bus));
        assert!(own * 5 < shared * 4, "{speed:?}：{shared} → {own}");
    }
}

/// 車とバスが走っている通りを、バス通りに変え、また戻しても、街の表は食い違わない。読み戻した街も同じ続きを進む。
#[test]
fn a_busy_street_can_become_a_bus_street_and_back() {
    for speed in [SimSpeed::NORMAL, SimSpeed::new(48).unwrap(), SimSpeed::MAX] {
        let (mut w, _) = jammed_town(RoadKind::Medium, speed);
        for kind in [
            RoadKind::Bus,
            RoadKind::Large,
            RoadKind::Bus,
            RoadKind::Small,
        ] {
            for t in 0..600 {
                if t % 2 == 0 {
                    drive_along(&mut w);
                }
                w.step();
            }
            assert!(w.trips.iter().count() > 20, "車が走っていない");
            let (from, to) = (at(-160, 0), at(160, 0));
            ok(w.apply(&Command::UpgradeRoad { from, to, kind }));
            w.step();
            w.check_refs().unwrap();
            let mut copy = World::from_snapshot(&w.to_snapshot()).unwrap();
            for _ in 0..200 {
                w.step();
                copy.step();
            }
            assert_eq!(copy.state_hash(), w.state_hash(), "{speed:?} {kind:?}");
        }
    }
}

/// 先に探しておいた経路で出ても、出るときに探したときと同じになる。
#[test]
fn routes_found_ahead_do_not_change_the_buses() {
    use crate::movement::Ahead;
    for kind in [RoadKind::Medium, RoadKind::Bus] {
        let (mut w, _) = jammed_town(kind, SimSpeed::MAX);
        let mut plain = w.clone();
        let mut found = 0;
        for t in 0..1200 {
            if t % 2 == 0 {
                drive_along(&mut w);
                drive_along(&mut plain);
            }
            found += w.bus_legs_before(Tick(w.tick.0 + 20)).len();
            w.step();
            plain.router.router.ahead = Ahead::default();
            plain.router.router.for_buses().ahead = Ahead::default();
            plain.step();
        }
        assert!(found > 0, "先に探すバスがない");
        assert_eq!(w.state_hash(), plain.state_hash(), "{kind:?}");
    }
}

/// 住宅から西の停留所まで来る路線と、20 マス東の停留所から工場へ行く路線の街。乗り継ぐには、停留所のあいだを歩く。
fn two_line_town() -> (World, LineId) {
    let (mut w, _) = street_town(5, &[], &[]);
    for (from, to) in [(-130, -10), (10, 130)] {
        let (from, to) = (at(from, 0), at(to, 0));
        ok(w.apply(&Command::CreateBusLine { from, to }));
    }
    let lines: Vec<LineId> = w.rail().bus_lines().map(|(id, _)| id).collect();
    for line in &lines {
        ok(w.apply(&Command::SetLineTrains {
            line: *line,
            trains: 4,
        }));
    }
    (w, lines[1])
}

/// 1 本目を降りて、次の停留所へ歩いている人。
fn changing(w: &World) -> Vec<TripId> {
    let on_foot = |t: &crate::movement::Trip| t.ride_plan().is_some() && t.via() != Via::Walk;
    let trips = w.trips().iter().filter(|(_, t)| on_foot(t));
    trips.map(|(id, _)| id).collect()
}

fn run_until_changing(w: &mut World) -> Vec<TripId> {
    for _ in 0..4 * TICKS_PER_DAY {
        w.step();
        let people = changing(w);
        if !people.is_empty() {
            return people;
        }
    }
    panic!("だれも歩いて乗り換えていない");
}

/// 降りた停留所の近くに、行き先まで行く別の路線の停留所があれば、そこまで歩いて乗り換える。運賃は 1 回分で、書き出して
/// 読み戻しても同じ街になる。
#[test]
fn riders_walk_to_a_nearby_stop_to_change() {
    let (mut w, second) = two_line_town();
    let id = run_until_changing(&mut w)[0];
    let mut back = World::from_snapshot(&w.to_snapshot()).unwrap();
    let mut boarded = false;
    for _ in 0..2_000 {
        w.step();
        back.step();
        let rider = w.rail().riders().find(|(_, r)| r.trip == id);
        if let Some((_, r)) = rider {
            assert_eq!((r.leg, r.queue_key().1), (1, second));
            boarded |= r.train.is_some();
        }
        if w.trips().finished(id).is_some() {
            break;
        }
    }
    assert!(boarded, "乗り換え先のバスに乗っていない");
    let f = w.trips().finished(id).expect("着いていない");
    assert_eq!((f.reached, f.via), (true, Via::Bus));
    assert_eq!(back.state_hash(), w.state_hash());
    let tally = w.rail().ride_tally();
    assert_eq!(tally.line_transfers.keys().copied().max(), Some(second));
    // 駅を通らない人も、乗ったバス停、乗り換えたバス停、降りたバス停の流れに入る。
    let ends = stops(&w, second);
    let changed: u64 = (ends.iter())
        .map(|s| w.rail().station_flows(*s, w.tick()).boarded.changed)
        .sum();
    assert!(changed > 0, "乗り換えた人がバス停の流れにいない");
    let (mut on, mut off) = (0, 0);
    for (s, _) in w.rail().bus_stops() {
        let f = w.rail().station_flows(s, w.tick());
        on += f.boarded.places.values().sum::<u64>();
        off += f.alighted.places.values().sum::<u64>();
    }
    assert!(on > 0 && on == off, "{on} {off}");
    // 2 本目に乗るときは、運賃を取らない。
    let paid = u64::try_from(tally.fares / i64::from(w.rail().fares().city())).unwrap();
    let free = tally.line_boarded.values().sum::<u64>() - paid;
    assert!((1..=tally.transfers).contains(&free));
    w.check_refs().unwrap();
}

/// 歩いて乗り換えるあいだに次の路線がなくなると、そこから行き先まで歩く。
#[test]
fn a_change_without_its_line_ends_on_foot() {
    let (mut w, second) = two_line_town();
    let id = run_until_changing(&mut w)[0];
    ok(w.apply(&Command::RemoveLine { line: second }));
    for _ in 0..3_000 {
        w.step();
        if let Some(f) = w.trips().finished(id) {
            assert_eq!((f.reached, f.via), (true, Via::Bus));
            return;
        }
    }
    panic!("着いていない");
}

/// 路線の停留所の ID。
fn stops(w: &World, line: LineId) -> Vec<StationId> {
    w.rail().bus_line(line).unwrap().stops.clone()
}

/// バス停を動かしても、路線、走っているバス、待っている人と乗っている人が残る。
#[test]
fn a_stop_moves_with_its_lines_and_riders() {
    let (mut w, line) = bus_town(4);
    let (from, to) = (at(-130, 0), at(60, 0));
    ok(w.apply(&Command::CreateBusLine { from, to }));
    let other = w.rail().bus_lines().find(|(id, _)| *id != line).unwrap().0;
    // 人が乗っているときに動かす。
    let mut left = 3 * TICKS_PER_DAY;
    while !w
        .rail()
        .buses()
        .any(|(id, _)| !w.rail().aboard(id).is_empty())
    {
        w.step();
        left -= 1;
        assert!(left > 0, "だれも乗らない");
    }
    let before = (w.rail().buses().count(), w.rail().ride_tally().evicted);
    let (stop, money) = (stops(&w, line)[0], w.money());
    // 1 マスだけでも動かせる。同じ所へは動かせない。
    for x in [-129, -110] {
        ok(w.apply(&Command::MoveBusStop { stop, at: at(x, 0) }));
        assert_eq!(stops(&w, line)[0], stop);
        assert_eq!(stop_tiles(&w, line)[0], at(x, 0));
        assert_eq!(stop_tiles(&w, other)[0], at(x, 0));
    }
    assert_eq!(money - w.money(), Money(2 * BUS_STOP_COST.0));
    let after = (w.rail().buses().count(), w.rail().ride_tally().evicted);
    assert_eq!(before, after);
    let same = Command::MoveBusStop {
        stop,
        at: at(-110, 0),
    };
    denied(&mut w, &same, DenyReason::StationInLine);
    let onto_the_next = Command::MoveBusStop {
        stop,
        at: at(130, 0),
    };
    denied(&mut w, &onto_the_next, DenyReason::StationInLine);
    w.check_refs().unwrap();
    run(&mut w, 2_000);
    w.check_refs().unwrap();
    assert_eq!(w.rail().buses_on(line), 4);
}

/// ほかのバス停の上へ動かすと、そこにまとまり、使わなくなったバス停は消える。
#[test]
fn a_stop_moved_onto_another_merges() {
    let (mut w, line) = bus_town(3);
    let (from, to) = (at(-60, 0), at(60, 0));
    ok(w.apply(&Command::CreateBusLine { from, to }));
    let other = w.rail().bus_lines().find(|(id, _)| *id != line).unwrap().0;
    run(&mut w, 1_500);
    let (stop, money) = (stops(&w, line)[0], w.money());
    let running = w.rail().buses_on(line);
    assert_eq!(running, 3);
    let c = Command::MoveBusStop {
        stop,
        at: at(-59, 0),
    };
    ok(w.apply(&c));
    assert_eq!(w.rail().buses_on(line), running);
    assert_eq!(w.money(), money);
    assert_eq!(stops(&w, line)[0], stops(&w, other)[0]);
    assert_eq!(w.rail().bus_stops().count(), 3);
    denied(&mut w, &c, DenyReason::NoSuchStation);
    w.check_refs().unwrap();
    run(&mut w, 2_000);
    w.check_refs().unwrap();
}

#[test]
fn stops_can_be_put_between_and_taken_out() {
    let (mut w, line) = bus_town(3);
    let ends = stops(&w, line);
    let insert = |after_index, x| Command::InsertBusStop {
        line,
        after_index,
        at: at(x, 0),
    };
    denied(&mut w, &insert(2, 0), DenyReason::NoSuchStation);
    denied(&mut w, &insert(0, 129), DenyReason::StationInLine);
    let remove = |stop| Command::RemoveBusStop { stop };
    denied(&mut w, &remove(ends[0]), DenyReason::TooFewStops);
    ok(w.apply(&insert(0, 0)));
    assert_eq!(stop_tiles(&w, line), [at(-130, 0), at(0, 0), at(130, 0)]);
    run(&mut w, 1_500);
    ok(w.apply(&remove(ends[0])));
    assert_eq!(stop_tiles(&w, line), [at(0, 0), at(130, 0)]);
    assert_eq!(w.rail().bus_stops().count(), 2);
    denied(&mut w, &remove(ends[0]), DenyReason::NoSuchStation);
    w.check_refs().unwrap();
    run(&mut w, 1_500);
    w.check_refs().unwrap();
    assert_eq!(w.rail().buses_on(line), 3);
}

/// 鉄道の駅を動かすと、バスだけが移り、駅は残る。
#[test]
fn moving_a_call_off_a_rail_station_leaves_the_station() {
    let (mut w, _, west, _) = rail_town(5, 3);
    let from = w.bus_spot(west).unwrap().tile;
    let to = at(0, 0);
    ok(w.apply(&Command::CreateBusLine { from, to }));
    let line = w.rail().bus_lines().next().unwrap().0;
    run(&mut w, 500);
    ok(w.apply(&Command::MoveBusStop {
        stop: west,
        at: at(-60, 0),
    }));
    assert_eq!(stop_tiles(&w, line)[0], at(-60, 0));
    assert_eq!(w.rail().buses_on(line), 2);
    assert!(w.rail().station(west).is_some());
    w.check_refs().unwrap();
    run(&mut w, 1_000);
    w.check_refs().unwrap();
}

/// 環状の路線は、停留所が 2 つになると往復に戻る。
#[test]
fn a_loop_of_two_stops_goes_back_and_forth() {
    let (mut w, line) = bus_town(2);
    ok(w.apply(&Command::ExtendBusLine { line, at: at(0, 0) }));
    ok(w.apply(&Command::ExtendBusLine {
        line,
        at: at(-130, 0),
    }));
    // 最後の停留所から最初の停留所へ戻る途中にも挿せる。
    ok(w.apply(&Command::InsertBusStop {
        line,
        after_index: 2,
        at: at(-60, 0),
    }));
    assert_eq!(stop_tiles(&w, line)[3], at(-60, 0));
    run(&mut w, 600);
    for (left, looped) in [(3, true), (2, false)] {
        let stop = *stops(&w, line).last().unwrap();
        ok(w.apply(&Command::RemoveBusStop { stop }));
        let l = w.rail().bus_line(line).unwrap();
        assert_eq!((l.stops.len(), l.looped), (left, looped));
        w.check_refs().unwrap();
        run(&mut w, 600);
    }
}

/// 停留所が 2 つの路線も停まる停留所は、ほかの路線からも抜かない。
#[test]
fn a_shared_stop_stays_if_one_line_needs_it() {
    let (mut w, line) = bus_town(2);
    ok(w.apply(&Command::InsertBusStop {
        line,
        after_index: 0,
        at: at(0, 0),
    }));
    let (from, to) = (at(0, 0), at(60, 0));
    ok(w.apply(&Command::CreateBusLine { from, to }));
    let stop = stops(&w, line)[1];
    let remove = Command::RemoveBusStop { stop };
    denied(&mut w, &remove, DenyReason::TooFewStops);
}
