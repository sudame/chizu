//! 乗る人のテスト。駅で待ち、列車に乗り、降りて歩き、着くまでと、途中で路線や駅がなくなったときを確かめる。

use super::*;
use crate::command::{Command, RoadKind, Zone};
use crate::units::Money;
use crate::world::{ApplyOutcome, DenyReason, World};

/// 建物を見ないテストで、出てきた建物と行き先に使う。
const NOWHERE: crate::id::BuildingId = crate::id::BuildingId {
    index: 0,
    generation: 0,
};

fn at(x: i64, y: i64) -> TilePos {
    TilePos::new(x, y)
}

#[track_caller]
fn ok(outcome: ApplyOutcome) {
    assert_eq!(outcome, ApplyOutcome::Applied);
}

/// 東西に約 2km 離れた住宅（西）と工場（東）を、y = 0 の通りで結んだ街。通りの南に駅を 2 つ置き、
/// 駅のあいだを y = 2 の線路で結んで、本数 `trains` の路線を走らせる。
pub(crate) fn rail_town(seed: u64, trains: u8) -> (World, LineId, StationId, StationId) {
    let (mut w, stations) = street_town(seed, &[-140, 125], &[(-131, 125)]);
    let (west, east) = (stations[0], stations[1]);
    ok(w.apply(&Command::CreateLine {
        from: west,
        to: east,
    }));
    let line = w.rail().lines().next().unwrap().0;
    ok(w.apply(&Command::SetLineTrains { line, trains }));
    (w, line, west, east)
}

/// [`rail_town`] の通りと区画に、駅を `stations`（駅の線路の西の端の x）に置き、`rails`（x の組）の y = 2 の線路で
/// 結んだ街。路線はまだない。駅は `stations` の順に返す。
pub(crate) fn street_town(
    seed: u64,
    stations: &[i64],
    rails: &[(i64, i64)],
) -> (World, Vec<StationId>) {
    // 高速道路が北から入る種を選ぶ。南から入ると、入口から通りまでの道路が線路を横切る。
    let seed = (seed..)
        .find(|s| crate::world::highway_line(*s).start.y < 0)
        .expect("北から入る種がない");
    let mut w = World::new_with_money(seed, Money(1_000_000_000)).with_unlimited_land();
    // 内側から外へ、まわりのチャンクを買い広げる。
    for ring in 2_i32..=3 {
        for cy in -ring..=ring {
            for cx in -ring..=ring {
                if i32::max(cx.abs(), cy.abs()) == ring {
                    w.apply(&Command::BuyChunk {
                        coord: crate::tile::ChunkCoord::new(cx, cy),
                    });
                }
            }
        }
    }
    let road = |from: TilePos, to: TilePos| Command::BuildRoad {
        from,
        to,
        kind: RoadKind::Medium,
    };
    ok(w.apply(&road(at(-160, 0), at(160, 0))));
    // 高速道路の入口から通りまで道路を引き、外の世界とつなぐ。
    let inner = crate::world::highway_line(w.seed()).start;
    let corner = at(inner.x, 0);
    if inner != corner {
        ok(w.apply(&road(inner, corner)));
    }
    if !(-160..=160).contains(&corner.x) {
        ok(w.apply(&road(corner, at(corner.x.clamp(-160, 160), 0))));
    }
    // 駅の線路は、y = 2 の x から x + 9 まで。
    for x in stations {
        ok(w.apply(&Command::PlaceBuilding {
            kind: ServiceKind::Station,
            at: at(*x, 1),
            rotation: 0,
        }));
    }
    let ids: Vec<StationId> = stations
        .iter()
        .map(|x| w.rail().station_at(at(*x, 2)).expect("駅がない"))
        .collect();
    for (a, b) in rails {
        ok(w.apply(&Command::BuildRail {
            from: at(*a, 2),
            to: at(*b, 2),
        }));
    }
    for (area, zone) in [
        (((-160, -6), (-110, -1)), Zone::Residential),
        (((110, -6), (160, -1)), Zone::Industrial),
    ] {
        let c = w.apply(&Command::PaintZone {
            area: TileRect::from_corners(at(area.0.0, area.0.1), at(area.1.0, area.1.1)),
            zone: Some(zone),
        });
        assert!(matches!(
            c,
            ApplyOutcome::Applied | ApplyOutcome::AppliedPartly(_)
        ));
    }
    // 高速道路の入口から通りへ下りる道路を避けて、発電所と浄水場を置く。
    let xs: Vec<i64> = [-80, -60, -40, -20, 20, 40, 60, 80]
        .into_iter()
        .filter(|x| (x - inner.x).abs() > 14)
        .collect();
    for (kind, x) in [
        (ServiceKind::PowerPlant, xs[0]),
        (ServiceKind::WaterPump, xs[1]),
        (ServiceKind::WaterPump, xs[2]),
    ] {
        ok(w.apply(&Command::PlaceBuilding {
            kind,
            at: at(x, -1),
            rotation: 2,
        }));
    }
    (w, ids)
}

fn run(w: &mut World, ticks: u64) {
    for _ in 0..ticks {
        w.step();
        check(w);
    }
}

/// 朝は西の駅から乗って東で降りる。乗る人は家から来て、降りた人は工場へ向かう。両方の駅から見た数は合う。
#[test]
fn flows_tell_where_riders_come_from_and_go() {
    let (mut w, _, west, east) = rail_town(5, 3);
    run(&mut w, 4 * crate::clock::TICKS_PER_DAY);
    let flows = |s| w.rail().station_flows(s, w.tick());
    let (a, b) = (flows(west), flows(east));
    assert!(a.boarded.people > 0 && b.boarded.people > 0);
    assert_eq!(a.boarded.stations, [(east, a.boarded.people)].into());
    assert_eq!(b.alighted.stations, [(west, a.boarded.people)].into());
    assert_eq!(b.boarded.people, a.alighted.people);
    assert_eq!(a.boarded.changed + a.alighted.changed, 0);
    let zones = |f: &crate::rail::StationFlow| {
        let kinds = f.places.keys().filter_map(|b| w.buildings().get(*b));
        kinds.map(|b| b.zone.kind()).collect::<BTreeSet<_>>()
    };
    let (home, factory) = (
        crate::command::ZoneKind::Residential,
        crate::command::ZoneKind::Industrial,
    );
    assert!(zones(&a.boarded).contains(&home));
    assert!(zones(&b.alighted).contains(&factory));
    for f in [&a.boarded, &a.alighted, &b.boarded, &b.alighted] {
        assert_eq!(f.places.values().sum::<u64>(), f.people);
    }
    // 降りた人の数は、駅の乗り降りの数と合う。
    let (_, alighted) = w.rail().ride_tally().station_last_day(east, w.tick());
    assert!(b.alighted.people.abs_diff(alighted) <= alighted / 10 + 2);
    // 24 時間より前のぶんは数えない。
    let later = crate::units::Tick(w.tick().0 + crate::clock::TICKS_PER_DAY);
    assert_eq!(w.rail().station_flows(west, later), Default::default());
}

/// 駅の徒歩圏の世帯の数は、家の正面のマスと駅の出入口のマスの直線で数える。
/// 車を持てない世帯の数は、車を持てない世帯の一覧（`carless_households`）と同じ決まりで数える。
#[test]
fn catchment_counts_households_by_the_door_tile() {
    let (mut w, _, west, east) = rail_town(5, 1);
    run(&mut w, 2 * crate::clock::TICKS_PER_DAY);
    let doors = [w.station_doors(west), w.station_doors(east)];
    // 出入口は駅の敷地の外の道路側（y = 0 の通りの近く）にある
    assert!((-1..=1).contains(&doors[0][0].y), "{:?}", doors[0]);
    assert!(doors.iter().all(|d| d.len() == 1), "裏に道路はない");
    let doors = doors.map(|d| [d[0]]);
    let got = w.catchments(&doors);
    let p = w.population();
    let mut want = [(0_u32, 0_u32); 2];
    for h in p.household_ids() {
        let Some(front) = p
            .home(h)
            .flatten()
            .and_then(|id| w.buildings().get(id))
            .map(|b| b.front)
        else {
            continue;
        };
        for (i, d) in doors.iter().enumerate() {
            if choice::in_walk_range(front, d[0]) {
                want[i].0 += 1;
                want[i].1 += u32::from(w.car_places().get(h).is_none() && w.owns_car(h));
            }
        }
    }
    assert!(want[0].0 > 0, "西の駅の徒歩圏に世帯がいない");
    for (g, (households, carless)) in got.iter().zip(want) {
        assert_eq!((g.households, g.carless), (households, carless));
    }
    // 東は工場だけなので、徒歩圏に家はない
    assert_eq!(got[1].households, 0);
    // 職場の住民は、職場の建物の正面のマスで数える
    let mut workers = [0_u32; 2];
    for c in p.citizen_ids() {
        let Some(front) = p
            .citizen(c)
            .and_then(|r| r.workplace)
            .and_then(|id| w.buildings().get(id))
            .map(|b| b.front)
        else {
            continue;
        };
        for (i, d) in doors.iter().enumerate() {
            workers[i] += u32::from(choice::in_walk_range(front, d[0]));
        }
    }
    assert!(workers[1] > 0, "東の駅の徒歩圏に職場の住民がいない");
    assert_eq!([got[0].workers, got[1].workers], workers);
    let all = w
        .carless_households()
        .iter()
        .filter(|c| choice::in_walk_range(c.front, doors[0][0]))
        .count();
    assert_eq!(got[0].carless as usize, all);
}

/// 重なる世帯は、ほかの駅の徒歩圏にも入る世帯である。同じ出入口を 2 つ並べると全員が重なり、遠い出入口は重ならない。
#[test]
fn catchment_counts_households_shared_with_other_doors() {
    let (mut w, _, west, _) = rail_town(5, 1);
    run(&mut w, 2 * crate::clock::TICKS_PER_DAY);
    let door = w.station_doors(west)[0];
    let far = at(door.x + 10_000, door.y);
    let alone = w.catchments(&[[door]]);
    let twin = w.catchments(&[[door], [door], [far]]);
    assert!(alone[0].households > 0, "徒歩圏に世帯がいない");
    assert_eq!(alone[0].shared, 0);
    assert_eq!(twin[0].shared, twin[0].households);
    assert_eq!(twin[1].shared, twin[1].households);
    assert_eq!((twin[2].households, twin[2].shared), (0, 0));
}

/// 置く前の出入口は、置いたあとの出入口と同じマスになる。置けない所は `None`。
#[test]
fn station_door_before_placing_matches_the_placed_one() {
    let (mut w, _, _, _) = rail_town(5, 1);
    // 通りの北側。南側は y = 2 の線路が通る
    let spot = at(-100, -1);
    let before = w.station_doors_if_placed(spot, 2);
    assert_eq!(before.len(), 1);
    ok(w.apply(&Command::PlaceBuilding {
        kind: ServiceKind::Station,
        at: spot,
        rotation: 2,
    }));
    let id = w.rail().station_at(spot).expect("駅がない");
    assert_eq!(w.station_doors(id), before);
    assert!(w.station_doors_if_placed(spot, 2).is_empty());
}

/// [`rail_town`] の西の駅の裏（南）に、駅の西を回って通りとつながる道路を引き、その南に家を建てる区画を塗る。
/// 駅の表側にある区画の家から駅へは、裏の道路を使わない。
fn build_behind_west(w: &mut World) {
    for (from, to) in [(at(-160, 0), at(-160, 4)), (at(-160, 4), at(-110, 4))] {
        ok(w.apply(&Command::BuildRoad {
            from,
            to,
            kind: RoadKind::Medium,
        }));
    }
    let c = w.apply(&Command::PaintZone {
        area: TileRect::from_corners(at(-158, 5), at(-110, 10)),
        zone: Some(Zone::Residential),
    });
    assert!(matches!(
        c,
        ApplyOutcome::Applied | ApplyOutcome::AppliedPartly(_)
    ));
}

/// 駅の裏に道路を引くと、表の出入口の真向かいに 2 つ目の出入口が付き、道路を消すとなくなる。表の道路だけを消すと、
/// 裏の出入口だけが残る。
#[test]
fn a_road_behind_a_station_opens_a_second_door() {
    let (mut w, _, west, _) = rail_town(5, 1);
    let front = w.station_doors(west);
    assert_eq!(front.len(), 1);
    build_behind_west(&mut w);
    let both = w.station_doors(west);
    let site = w.rail().station(west).unwrap().site();
    let across = front[0].x.clamp(site.area.min.x, site.area.max.x);
    assert_eq!(both, [front[0], at(across, 4)]);
    let mut back_only = w.clone();
    ok(w.apply(&Command::Bulldoze {
        area: TileRect::from_corners(at(-145, 4), at(-125, 4)),
    }));
    assert_eq!(w.station_doors(west), front);
    ok(back_only.apply(&Command::Bulldoze {
        area: TileRect::from_corners(at(-145, 0), at(-125, 0)),
    }));
    let left = back_only.station_doors(west);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].y, 4);
    assert!((site.area.min.x..=site.area.max.x).contains(&left[0].x));
}

/// 裏の道路が敷地の一部にだけ沿っていれば、沿っている所に出入口が付く。突き当たる道路には付かない。
#[test]
fn the_back_door_sits_where_the_road_runs_along() {
    let (w, _, west, _) = rail_town(5, 1);
    let area = w.rail().station(west).unwrap().area;
    let road = |w: &mut World, from, to| {
        ok(w.apply(&Command::BuildRoad {
            from,
            to,
            kind: RoadKind::Medium,
        }));
    };
    for (a, b) in [(-160, area.min.x + 2), (area.max.x - 2, area.max.x + 20)] {
        let mut w = w.clone();
        road(&mut w, at(a, 4), at(b, 4));
        let doors = w.station_doors(west);
        assert_eq!(doors.len(), 2);
        assert_eq!(doors[1].y, 4);
        assert!((a..=b).contains(&doors[1].x));
        assert!((area.min.x..=area.max.x).contains(&doors[1].x));
    }
    let mut w = w.clone();
    road(&mut w, at(-136, 4), at(-136, 20));
    assert_eq!(w.station_doors(west).len(), 1);
}

/// 裏に住む人は裏の出入口から、表に住む人は表の出入口から乗る。降りた人も、行き先に近い側から出る。
#[test]
fn riders_use_the_door_on_their_side() {
    let (mut w, _, west, _) = rail_town(5, 3);
    build_behind_west(&mut w);
    let doors = w.rail().stop_doors(w.network(), west);
    assert_eq!(doors.len(), 2);
    let mut seen = [0_u32; 2];
    for _ in 0..3 * crate::clock::TICKS_PER_DAY {
        w.step();
        check(&w);
        for (_, r) in w.rail().riders() {
            if r.since + 1 < w.tick().0 || r.leg > 0 || r.plan.board != west {
                continue;
            }
            let home = w.buildings().get(r.plan.origin).unwrap().front;
            let side = usize::from(home.y > 4);
            // 通りの端の家は、駅の西を回るほうが近いことがあるので、駅の近くだけを見る。
            if (-145..=-125).contains(&home.x) {
                assert_eq!(r.door, doors[side], "{home:?}");
                seen[side] += 1;
            }
        }
    }
    assert!(seen.iter().all(|n| *n > 0), "{seen:?}");
    let homes: Vec<_> = w
        .buildings()
        .iter()
        .filter(|(_, b)| (-145..=-125).contains(&b.front.x))
        .map(|(_, b)| {
            (
                b.front.y > 4,
                crate::movement::building_spot(w.network(), b).unwrap(),
            )
        })
        .collect();
    assert!(homes.iter().any(|h| h.0) && homes.iter().any(|h| !h.0));
    for (south, home) in homes {
        let walks = w.exit_walks(crate::rail::ExitFrom::Station(west), &[home]);
        assert_eq!(walks.len(), 2);
        assert_eq!(walks[0], (doors[usize::from(south)], home));
    }
}

/// 待っているあいだに、入ってきた側の道路が消えても、待つのをやめた人はもう一方の出入口から歩き出す。
#[test]
fn a_waiting_rider_leaves_by_the_other_door_when_theirs_is_gone() {
    let (mut w, line, west, _) = rail_town(5, 1);
    build_behind_west(&mut w);
    let back = w.rail().stop_doors(w.network(), west)[1];
    let mut trip = None;
    for _ in 0..3 * crate::clock::TICKS_PER_DAY {
        w.step();
        let waiting = |r: &&Rider| r.train.is_none() && r.leg == 0 && r.door == back;
        trip = w
            .rail()
            .riders()
            .map(|(_, r)| r)
            .find(waiting)
            .map(|r| r.trip);
        if trip.is_some() {
            break;
        }
    }
    let trip = trip.expect("裏から入って待つ人がいない");
    ok(w.apply(&Command::Bulldoze {
        area: TileRect::from_corners(at(-145, 4), at(-125, 4)),
    }));
    assert_eq!(w.station_doors(west).len(), 1);
    assert!(w.rail().rider_of(trip).is_some());
    ok(w.apply(&Command::RemoveLine { line }));
    assert_eq!(w.rail().rider_of(trip), None);
    assert!(w.trips().get(trip).is_some(), "移動が消えた");
}

/// 出入口が 2 つある駅の徒歩圏は、どちらかの出入口に近い家を 1 回だけ数える。
#[test]
fn catchment_counts_a_household_once_per_station() {
    let (mut w, _, west, _) = rail_town(5, 1);
    run(&mut w, 2 * crate::clock::TICKS_PER_DAY);
    let door = w.station_doors(west)[0];
    let far = at(door.x + 10_000, door.y);
    let one = w.catchments(&[[door]])[0];
    assert!(one.households > 0, "徒歩圏に世帯がいない");
    assert_eq!(w.catchments(&[[door, door]])[0], one);
    assert_eq!(w.catchments(&[[far, door]])[0], one);
}

/// 乗る人と移動の整合。乗る人は休ませた移動を 1 つずつ持ち、その移動の住民がいる。待っている人は待ち行列に、
/// 乗っている人は列車の並びに 1 回ずつ入っている。列車は定員を超えない。
fn check(w: &World) {
    let rail = w.rail();
    let mut seen = std::collections::BTreeSet::new();
    for ((s, l, d), q) in rail.queues() {
        assert!(!q.is_empty());
        for id in q {
            let r = rail.rider(*id).expect("待ち行列にいない人がいる");
            assert_eq!(r.queue_key(), (*s, *l, *d));
            assert_eq!(r.train, None);
            assert!(seen.insert(*id));
        }
    }
    for (t, _) in rail.trains() {
        let list = rail.aboard(t);
        assert!(list.len() <= TRAIN_CAPACITY);
        for id in list {
            assert_eq!(rail.rider(*id).unwrap().train, Some(t));
            assert!(seen.insert(*id));
        }
    }
    assert_eq!(seen.len(), rail.rider_count(), "どこにもいない乗る人がいる");
    for (id, r) in rail.riders() {
        assert_eq!(rail.rider_of(r.trip), Some(id));
        assert!(w.trips().is_suspended(r.trip), "乗る人の移動が休んでいない");
        assert!(w.trips().commuter(r.trip).is_some(), "乗る人の住民がいない");
    }
}

/// 2km 離れた住宅から工場へ、駅まで歩き、列車に乗り、降りて歩いて着く。運賃は所持金に入る。
#[test]
fn commuters_ride_the_train_and_arrive() {
    let (mut w, _, _, _) = rail_town(5, 3);
    run(&mut w, 3 * crate::TICKS_PER_DAY);
    let t = w.rail().ride_tally().clone();
    assert!(t.boarded > 50, "乗った人が少ない: {t:?}");
    assert!(t.alighted > 0);
    assert_eq!(t.fares, t.boarded as i64 * i64::from(INITIAL_FARE));
    let y = w.traffic().yesterday.expect("前の日の集計がない");
    assert!(y.rode > 20, "鉄道で着いた移動が少ない: {y:?}");
    assert_eq!(y.walked + y.drove + y.rode, y.arrived);
    let day = w.finances().fares.0;
    assert!(day > 0 && day < t.fares, "直近 24 時間の運賃: {day}");
    assert_eq!(day, t.fares_last_day(w.tick()));
    // 駅ごとの直近 24 時間の数は、始まりからの数を超えず、日付が変わった直後にも 0 に戻らない。
    let (mut on, mut off) = (0, 0);
    for (id, all) in &t.station_counts {
        let recent = t.station_last_day(*id, w.tick());
        assert!(recent.0 <= all.0 && recent.1 <= all.1, "{recent:?} {all:?}");
        on += recent.0;
        off += recent.1;
    }
    assert!(on > 0 && off > 0);
    assert_eq!(on as i64 * i64::from(INITIAL_FARE), day);
}

/// 駅まで歩いて着いた人を駅ごとに数え、実際に歩いた時間と、手段を選んだときの見積もりを比べられる。見積もりは
/// 歩く移動と同じ歩道の経路で測るので、ずれは通りを渡るときに待った分ほど（この街では 1 割あまり）に収まる。
#[test]
fn the_walk_to_each_station_is_measured_against_the_estimate() {
    let (mut w, _, west, _) = rail_town(5, 3);
    run(&mut w, 2 * crate::TICKS_PER_DAY);
    let walks = w.rail().ride_tally().station_walks.clone();
    let at_west = walks
        .get(&west)
        .copied()
        .expect("西の駅まで歩いた人がいない");
    assert!(at_west.walks > 50, "{at_west:?}");
    let walked = at_west.average_walked().unwrap();
    let gap = at_west.average_gap().unwrap();
    assert!(walked > 0);
    assert!(
        gap.unsigned_abs() * 4 <= walked,
        "歩いた平均 {walked}、ずれ {gap}"
    );
    // 乗り換えは歩いて着いた人に数えないので、歩いて着いた人は乗った回数を超えない。
    let total: u64 = walks.values().map(|s| s.walks).sum();
    let t = w.rail().ride_tally();
    assert!(total <= t.boarded + t.gave_up + t.evicted + w.rail().rider_count() as u64);
}

/// 列車を走らせない路線は、手段の候補にならない。鉄道のない街と同じく、誰も駅へ向かわない。
#[test]
fn only_a_station_with_running_trains_raises_the_land() {
    let land_at_the_station = |trains| {
        let (mut w, _, west, _) = rail_town(5, trains);
        w.refresh_environment();
        let front = w.rail().station(west).unwrap().front;
        w.environment().at(front).land_value()
    };
    assert!(land_at_the_station(4) >= land_at_the_station(0) + 15);
}

#[test]
fn a_line_without_trains_is_not_a_choice() {
    let (mut w, _, _, _) = rail_town(5, 0);
    run(&mut w, 2 * crate::TICKS_PER_DAY);
    assert_eq!(w.rail().ride_tally().boarded, 0);
    assert_eq!(w.rail().rider_count(), 0);
    assert!(w.trips().iter().all(|(_, t)| t.ride_plan().is_none()));
    assert!(w.traffic().yesterday.unwrap().drove > 0);
}

/// 列車に乗っている人と駅で待つ人が同時にいるところまで進めた [`rail_town`]。
pub(crate) fn busy_rail_town() -> World {
    let (mut w, _, _, _) = rail_town(5, 3);
    for _ in 0..3 * crate::TICKS_PER_DAY {
        w.step();
        if w.rail()
            .trains()
            .any(|(id, _)| !w.rail().aboard(id).is_empty())
            && w.rail().queues().next().is_some()
        {
            return w;
        }
    }
    panic!("乗る人と待つ人が同時にいない");
}

/// 食い違いの名前と、それを作る書き換え。
type Case<'a> = (&'a str, &'a dyn Fn(&mut Rail));

/// 読み戻した線路の参照の食い違いを見つける。
#[test]
fn broken_references_in_the_rail_are_found() {
    let w = busy_rail_town();
    let good = w.rail();
    assert!(good.is_consistent());
    let train = good.trains().next().unwrap().0;
    let line = good.lines().next().unwrap().0;
    let rider = good.riders().next().unwrap().0;
    let cases: [Case; 12] = [
        ("乗る人の行がない", &|r| _ = r.riders.remove(rider)),
        ("待ち行列に載っていない", &|r| r.queues.clear()),
        ("列車の人が載っていない", &|r| r.aboard.clear()),
        ("路線がない", &|r| drop(r.lines.remove(line))),
        ("進路の外の列車", &|r| {
            let len = r.lines.get(line).unwrap().path.len();
            r.trains.get_mut(train).unwrap().pos = u32::try_from(len).unwrap();
        }),
        ("要素の外の列車", &|r| {
            r.trains.get_mut(train).unwrap().offset = -1;
        }),
        ("折り返す先のない列車", &|r| {
            let t = r.trains.get_mut(train).unwrap();
            t.state = TrainState::Turnback { left: 1 };
            t.ahead = 0;
        }),
        ("はてしなく長い線路", &|r| {
            let t = r.lines.get(line).unwrap().path[0].track;
            let a = r.tracks[t].a;
            r.nodes.get_mut(a).unwrap().tile.x = -4_000_000_000_000_000_000;
        }),
        ("進路の線路がない", &|r| {
            let t = r.lines.get(line).unwrap().path[0].track;
            r.tracks.remove(t);
        }),
        ("マスの索引", &|r| drop(r.tiles.pop_first())),
        ("区間の時間の数", &|r| {
            r.lines.get_mut(line).unwrap().seg_ticks.pop();
        }),
        ("混み具合の区間の数", &|r| {
            r.lines.get_mut(line).unwrap().crowd = Default::default();
        }),
    ];
    for (what, edit) in cases {
        let mut r = good.clone();
        edit(&mut r);
        assert!(!r.is_consistent(), "{what}");
    }
}

/// 乗っている途中で書き出して読み戻しても、同じ状態ハッシュから同じように進む。
#[test]
fn riders_round_trip_through_the_snapshot() {
    let mut w = busy_rail_town();
    assert!(w.rail().rider_count() > 0, "乗る人がいない");
    let mut back = World::from_snapshot(&w.to_snapshot()).unwrap();
    assert_eq!(back.state_hash(), w.state_hash());
    for _ in 0..500 {
        w.step();
        back.step();
    }
    assert_eq!(back.state_hash(), w.state_hash());
}

/// 乗っている人がいる路線をなくすと、乗っている人は次に止まる駅で降り、待っている人は駅から歩く。
/// 駅を取り壊しても同じに歩きに戻り、どちらでも乗る人は残らない。
#[test]
fn removing_the_line_or_a_station_sends_riders_walking() {
    for remove_station in [false, true] {
        let (mut w, line, west, _) = rail_town(5, 3);
        let busy = |w: &World| {
            w.rail()
                .trains()
                .any(|(id, _)| !w.rail().aboard(id).is_empty())
                && w.rail().queues().next().is_some()
        };
        let mut found = false;
        for _ in 0..3 * crate::TICKS_PER_DAY {
            w.step();
            if busy(&w) {
                found = true;
                break;
            }
        }
        assert!(found, "乗っている人と待っている人が同時にいない");
        let evicted = w.rail().ride_tally().evicted;
        if remove_station {
            let area = w.rail().station(west).unwrap().area;
            ok(w.apply(&Command::Bulldoze { area }));
        } else {
            ok(w.apply(&Command::RemoveLine { line }));
        }
        assert_eq!(w.rail().rider_count(), 0, "乗る人が残った");
        assert!(w.rail().ride_tally().evicted > evicted);
        check(&w);
        // 歩きに戻った人は、移動を作り直されて歩いている。
        let p = w.population();
        for id in p.citizen_ids() {
            if let Some(t) = p.citizen(id).unwrap().trip {
                assert!(!w.trips().is_suspended(t), "休んだままの移動がある");
            }
        }
        run(&mut w, 600);
    }
}

/// 待ち行列の先頭で長く待った人は、歩きに切り替える。列車が駅を出られない路線で確かめる。
#[test]
fn riders_give_up_after_waiting_too_long() {
    let (mut w, line, _, _) = rail_town(5, 1);
    let mut riding = false;
    for _ in 0..3 * crate::TICKS_PER_DAY {
        w.step();
        if w.rail().queues().next().is_some() {
            riding = true;
            break;
        }
    }
    assert!(riding, "待っている人がいない");
    // 列車の本数を 0 にすると、走っている列車は終点で消える。待っている人は乗れずに待ちきれなくなる。
    ok(w.apply(&Command::SetLineTrains { line, trains: 0 }));
    let before = w.rail().ride_tally().gave_up;
    run(&mut w, RAIL_GIVE_UP + 2_000);
    assert_eq!(w.rail().rider_count(), 0);
    assert!(
        w.rail().ride_tally().gave_up > before,
        "待ちきれずに歩いた人がいない"
    );
}

/// 運賃は 0〜20 で決められ、運賃だけを変えた街も状態ハッシュに映る。
#[test]
fn the_fare_is_set_and_hashed() {
    let mut w = World::new(1);
    let before = w.state_hash();
    ok(w.apply(&Command::SetFare { fare: 12 }));
    assert_eq!(w.rail().fares().city(), 12);
    assert_ne!(w.state_hash(), before);
    assert_eq!(
        w.apply(&Command::SetFare { fare: 21 }),
        ApplyOutcome::Rejected
    );
    ok(w.apply(&Command::SetFare { fare: INITIAL_FARE }));
    assert_eq!(w.state_hash(), before);
}

/// 路線ごとの運賃は、街の運賃より先に効き、路線をなくすと忘れる。ない路線は断る。
#[test]
fn a_line_can_set_its_own_fare() {
    let (mut w, [first, second], _) = transfer_town(1);
    let before = w.state_hash();
    let set = |line, fare| Command::SetLineFare { line, fare };
    ok(w.apply(&set(first, Some(12))));
    assert_ne!(w.state_hash(), before);
    ok(w.apply(&Command::SetFare { fare: 3 }));
    let fares = |w: &World| [first, second].map(|l| w.rail().fares().of(l));
    assert_eq!(fares(&w), [12, 3]);
    assert_eq!(w.apply(&set(first, Some(21))), ApplyOutcome::Rejected);
    // 街の運賃に戻すと、決める前の街と同じになる。
    ok(w.apply(&set(first, None)));
    ok(w.apply(&Command::SetFare { fare: INITIAL_FARE }));
    assert_eq!(w.state_hash(), before);

    ok(w.apply(&set(second, Some(0))));
    ok(w.apply(&Command::RemoveLine { line: second }));
    assert_eq!(w.rail().fares().own(second), None);
    assert_eq!(
        w.apply(&set(second, Some(1))),
        ApplyOutcome::Denied(DenyReason::NoSuchLine)
    );
    // 線路と駅を取り壊して路線がなくなったときも忘れる。
    ok(w.apply(&set(first, Some(9))));
    let area = crate::tile::TileRect::from_corners(at(-150, 1), at(-120, 20));
    ok(w.apply(&Command::Bulldoze { area }));
    assert!(w.rail().line(first).is_none());
    assert_eq!(w.rail().fares().own(first), None);
    w.check_refs().unwrap();
}

/// 乗り換える人は、2 本の路線の高いほうの運賃を払う。安い路線から高い路線へ乗り換えるときの差は、高い路線に入る。
/// 路線ごとの収入を足すと、街の運賃の収入になる。
#[test]
fn a_transfer_pays_the_dearer_fare() {
    let (mut w, [cheap, dear], _) = transfer_town(3);
    for (line, fare) in [(cheap, 2), (dear, 7)] {
        let fare = Some(fare);
        ok(w.apply(&Command::SetLineFare { line, fare }));
    }
    run(&mut w, 20 * 300);
    let mut back = World::from_snapshot(&w.to_snapshot()).unwrap();
    run(&mut w, 300);
    run(&mut back, 300);
    assert_eq!(back.state_hash(), w.state_hash());
    let t = w.rail().ride_tally();
    let on = |l| i64::try_from(t.line_transfers.get(&l).copied().unwrap_or(0)).unwrap();
    assert!(on(dear) > 0 && on(cheap) > 0, "{t:?}");
    let day = |l| t.line_last_day(l, w.tick());
    let (a, b) = (day(cheap), day(dear));
    let boarded = |n: u64| i64::try_from(n).unwrap();
    // 乗り換えて乗った人は、高い路線では差の 5 を、安い路線では 0 を払う。乗り換えの列で待っている人の分だけずれうる。
    let waiting = |l| {
        let q = w.rail().riders();
        q.filter(|(_, r)| r.leg == 1 && r.train.is_none() && r.leg_route().1 == l)
            .count() as i64
    };
    let changed = |l| on(l) - waiting(l) - i64::try_from(lost(t)).unwrap();
    assert_eq!(lost(t), 0, "途中でやめた人がいる");
    assert_eq!(a.1, (boarded(a.0) - changed(cheap)) * 2);
    assert_eq!(b.1, boarded(b.0) * 7 - changed(dear) * 2);
    assert_eq!(a.1 + b.1, w.finances().fares.0);
}

fn lost(t: &RideTally) -> u64 {
    t.gave_up + t.evicted
}

/// 路線の維持費は、使う路線で分けた駅と線路と、走っている列車の分である。すべての路線の和は、街の鉄道の維持費になる。
#[test]
fn line_upkeep_adds_up_to_the_city() {
    let (mut w, [first, second], _) = transfer_town(2);
    run(&mut w, 1_500);
    assert!(w.rail().train_count() > 0);
    let sum = |w: &World| -> i64 {
        let lines = w.rail().line_finances(w.tick());
        lines.iter().map(|l| l.upkeep.0).sum()
    };
    let near = |w: &World| (sum(w) - w.finances().rail_upkeep.0).abs() <= 2;
    assert!(near(&w), "{} と {:?}", sum(&w), w.finances().rail_upkeep);
    let of = |w: &World, id| {
        let lines = w.rail().line_finances(w.tick());
        *lines.iter().find(|l| l.line == id).unwrap()
    };
    // 真ん中の駅を分け合っていた路線がなくなると、残った路線が全部を持つ。
    let shared = of(&w, first);
    ok(w.apply(&Command::RemoveLine { line: second }));
    let trains = |w: &World| w.rail().trains().filter(|(_, t)| t.line == first).count();
    assert!(trains(&w) > 0);
    let half = crate::ServiceKind::Station.upkeep_per_day().0 / 2;
    assert_eq!(of(&w, first).upkeep.0, shared.upkeep.0 + half);
}

/// 運賃を上げた路線は、乗る人が減る。
#[test]
fn a_dearer_line_carries_fewer_people() {
    let riders = |fare| {
        let (mut w, line, ..) = rail_town(5, 3);
        let fare = Some(fare);
        ok(w.apply(&Command::SetLineFare { line, fare }));
        run(&mut w, 20 * 300);
        w.rail().ride_tally().line_last_day(line, w.tick()).0
    };
    let (free, dear) = (riders(0), riders(20));
    assert!(dear < free, "運賃 0 で {free} 人、20 で {dear} 人");
}

/// 進路から求める止まる所と、駅の並びから作る止まる所は同じになる（ベンチマークの形が実際の路線と同じ）。
#[test]
fn stops_from_the_path_match_the_station_order() {
    let (w, line, _, _) = rail_town(5, 0);
    let l = w.rail().line(line).unwrap();
    assert_eq!(
        choice::line_stops(l),
        choice::line_stops_of(&l.stations, l.looped)
    );
    assert_eq!(l.segment_ticks().len(), l.stops().len());
    assert_eq!(l.measured_round_trip_ticks(), l.round_trip_ticks());
}

/// 乗る人を測る街（[`rail_town`]）を、列車を走らせない版と 3 本走らせる版で回し、4 日目からの 3 日の
/// 手段ごとの移動、通勤、幸福度、車、止まった車、救済と、列車にいちばん多く乗った人数と駅でいちばん長い待ち行列を出す。
/// `cargo test -p chizu-core --release measure_riders -- --ignored --nocapture` で回す。
#[test]
#[ignore]
fn measure_riders() {
    use crate::world::CarSample;
    for trains in [0, 3] {
        let (mut w, _, _, _) = rail_town(5, trains);
        for _ in 0..3 * crate::TICKS_PER_DAY {
            w.step();
        }
        for _ in 0..3 {
            let r0 = w.trips().rescues();
            let (mut cars, mut stopped, mut samples, mut happy) = (0_u64, 0_u64, 0_u64, 0_u64);
            let (mut max_aboard, mut max_queue) = (0, 0);
            let mut before = CarSample::default();
            for k in 0..crate::TICKS_PER_DAY {
                w.step();
                let rail = w.rail();
                for (t, _) in rail.trains() {
                    max_aboard = max_aboard.max(rail.aboard(t).len());
                }
                for (_, q) in rail.queues() {
                    max_queue = max_queue.max(q.len());
                }
                if k % 100 == 0 {
                    let s = w.car_sample();
                    stopped += s.stopped_on_road_since(&before) as u64;
                    cars += s.len() as u64;
                    samples += 1;
                    before = s;
                }
                if k % 600 == 0 {
                    happy += u64::from(w.happiness_summary().0);
                }
            }
            let y = w.traffic().yesterday.unwrap();
            let ct = w.commute_times();
            let r1 = w.trips().rescues();
            println!(
                "trains {trains} day {} pop {} walk {} car {} rail {} commute_med {:?} p90 {:?} happy_x12 {} cars_x100 {} stopped_x100 {} teleported {} walked_instead {} gave_up {} fares {} max_aboard {max_aboard} max_queue {max_queue}",
                w.tick().0 / crate::TICKS_PER_DAY,
                w.population().citizen_count(),
                y.walked,
                y.drove,
                y.rode,
                ct.median_seconds,
                ct.p90_seconds,
                happy,
                cars * 100 / samples,
                stopped * 100 / samples,
                r1.teleported - r0.teleported,
                r1.walked_instead - r0.walked_instead,
                w.rail().ride_tally().gave_up,
                w.rail().ride_tally().fares,
            );
        }
    }
}

/// [`rail_town`] の東の駅の先（x 200〜209）に 3 つ目の駅を置き、東の駅から線路でつないだ街。
/// `extend` なら路線をその駅まで延ばす。
fn far_town(trains: u8, extend: bool) -> (World, LineId, [StationId; 3]) {
    let (mut w, line, west, east) = rail_town(5, trains);
    let c = w.apply(&Command::BuildRoad {
        from: at(160, 0),
        to: at(220, 0),
        kind: RoadKind::Medium,
    });
    assert!(matches!(
        c,
        ApplyOutcome::Applied | ApplyOutcome::AppliedPartly(_)
    ));
    ok(w.apply(&Command::PlaceBuilding {
        kind: ServiceKind::Station,
        at: at(200, 1),
        rotation: 0,
    }));
    let far = w.rail().station_at(at(200, 2)).expect("3 つ目の駅がない");
    ok(w.apply(&Command::BuildRail {
        from: at(134, 2),
        to: at(200, 2),
    }));
    if extend {
        ok(w.apply(&Command::ExtendLine { line, station: far }));
    }
    (w, line, [west, east, far])
}

/// 駅 `s` の出入口。
fn station_door(w: &World, s: StationId) -> crate::movement::SidewalkPos {
    let site = w.rail().station(s).expect("駅がない").site();
    crate::movement::facility_spot(w.network(), &site).expect("駅の出入口がない")
}

/// `rail` の列車 `train` に、駅 `board` から向き `dir` で乗って駅 `alight` で降りる人を 1 人乗せ、その移動の ID を返す。
/// 移動は作らず、鉄道の中だけで確かめる。
fn put_aboard(
    rail: &mut Rail,
    train: TrainId,
    (board, line, dir, alight): (StationId, LineId, u8, StationId),
    door: crate::movement::SidewalkPos,
) -> crate::id::TripId {
    let trip = crate::id::TripId {
        index: 1_000_000 + u32::try_from(rail.rider_count()).unwrap(),
        generation: 0,
    };
    let id = rail.riders.insert(Rider {
        trip,
        started: crate::units::Tick::ZERO,
        plan: RidePlan {
            board,
            line,
            dir,
            alight,
            transfer: None,
            to: door,
            walk_estimate: 0,
            origin: NOWHERE,
            goal: NOWHERE,
        },
        leg: 0,
        door,
        since: 0,
        train: Some(train),
    });
    rail.by_trip.insert(trip, id);
    rail.aboard.entry(train).or_default().push(id);
    trip
}

/// 移動 `trip` の人が鉄道を離れたときの [`Exit`]。離れていなければ `None`。
fn exit_of(rail: &mut Rail, trip: crate::id::TripId) -> Option<Exit> {
    rail.take_exits().into_iter().find(|e| e.trip == trip)
}

/// 最初の駅で出るのを待つ列車（終点で折り返したあとの要素 0 にいる）が路線ごと消えると、乗っていた人は
/// その駅で降りる。反対の終点まで運ばれない。
#[test]
fn riders_of_a_train_ready_at_the_first_station_get_off_there() {
    let (mut w, line, west, east) = rail_town(5, 16);
    let train = (0..2_000)
        .find_map(|_| {
            w.step();
            w.rail()
                .trains()
                .find(|(_, t)| t.pos == 0 && t.state == TrainState::Ready)
                .map(|(id, _)| id)
        })
        .expect("最初の駅で待つ列車がない");
    let mut rail = w.rail().clone();
    let door = station_door(&w, west);
    let trip = put_aboard(&mut rail, train, (west, line, 0, east), door);
    rail.remove_line(line).unwrap();
    let e = exit_of(&mut rail, trip).expect("降りていない");
    assert_eq!(e.from, ExitFrom::Station(west));
    assert!(e.rode);
}

/// 終点の駅を取り壊して路線が縮み、新しい進路に置けずに消える列車の乗客は、前の進路で次に止まる駅で降りる。
#[test]
fn riders_of_a_train_cut_off_by_a_shorter_line_get_off_at_its_next_stop() {
    let (mut w, line, [west, east, far]) = far_town(3, true);
    // 帰り（向き 1）に、3 つ目の駅から東の駅へ向かって、駅のあいだの東の駅に近い線路（x 134〜167）を走る列車。
    // 3 つ目の駅に接する線路（x 167〜200）は駅と一緒に取り壊され、そこに体のかかる列車は進路を選び直す前に
    // 消えるので、尾がその線路を抜けた列車を選ぶ。
    let near_east = |w: &World, t: &Train| {
        let rail = w.rail();
        let l = rail.line(t.line).unwrap();
        let tr = rail.track_line(t.track).unwrap();
        rail.track(t.track).unwrap().station.is_none()
            && l.half(t.pos) == 1
            && t.state == TrainState::Running
            && t.offset > 2 * TRAIN_BLOCK_LEN_MM
            && rail
                .reserved_steps(l, t)
                .iter()
                .all(|i| rail.track_line(l.step(*i).track).unwrap().end().x <= 167)
            && [tr.start, tr.end()]
                .iter()
                .all(|p| (134..=170).contains(&p.x))
    };
    let train = (0..3 * crate::TICKS_PER_DAY)
        .find_map(|_| {
            w.step();
            w.rail()
                .trains()
                .find(|(_, t)| near_east(&w, t))
                .map(|(id, _)| id)
        })
        .expect("東の駅へ向かう列車がない");
    let mut rail = w.rail().clone();
    let door = station_door(&w, far);
    let trip = put_aboard(&mut rail, train, (far, line, 1, west), door);
    let area = rail.station(far).unwrap().area;
    rail.bulldoze(area);
    assert!(rail.train(train).is_none(), "列車が残った");
    let e = exit_of(&mut rail, trip).expect("降りていない");
    assert_eq!(e.from, ExitFrom::Station(east));
    assert!(e.rode);
}

/// 終点に止まる列車に、折り返して戻る向きの人が乗っているときに路線を延ばすと、列車は新しい終点へ進むので、
/// その人はいま止まっている駅で降りる。逆の向きへ運ばれない。
#[test]
fn riders_heading_back_get_off_when_the_line_is_extended_past_their_terminal() {
    let (mut w, line, [west, east, far]) = far_town(3, false);
    let train = (0..3 * crate::TICKS_PER_DAY)
        .find_map(|_| {
            w.step();
            let rail = w.rail();
            rail.trains()
                .find(|(_, t)| {
                    let s = rail.line(t.line).unwrap().step(t.pos);
                    s.kind == StepKind::Terminal
                        && s.station == Some(east)
                        && matches!(t.state, TrainState::Dwell { .. })
                })
                .map(|(id, _)| id)
        })
        .expect("東の終点に止まる列車がない");
    let mut rail = w.rail().clone();
    let door = station_door(&w, east);
    let back = put_aboard(&mut rail, train, (east, line, 1, west), door);
    rail.extend_line(line, far).unwrap();
    assert!(rail.train(train).is_some(), "列車が消えた");
    let e = exit_of(&mut rail, back).expect("降りていない");
    assert_eq!(e.from, ExitFrom::Station(east));
    assert!(e.rode);
}

/// 列車が駅を出るときに乗りきれずに人が残ると、その駅と向きを覚え、鉄道の候補の待ちに運転間隔を 1 つ足す。
/// 次に出た列車のあとに人が残らなければ外す。
#[test]
fn riders_left_behind_add_a_headway_to_the_wait() {
    let (mut w, line, west, east) = rail_town(5, 3);
    let train = (0..3 * crate::TICKS_PER_DAY)
        .find_map(|_| {
            w.step();
            let rail = w.rail();
            rail.trains()
                .find(|(_, t)| {
                    let l = rail.line(t.line).unwrap();
                    l.step(t.pos).station == Some(west)
                        && l.half(t.pos) == 0
                        && t.state == TrainState::Ready
                })
                .map(|(id, _)| id)
        })
        .expect("西の駅を出る列車がない");
    let planner = w.rail_planner().unwrap().clone();
    let end = |s| {
        let door = station_door(&w, s);
        choice::WalkEnd::new(w.network(), door.tile, door)
    };
    let (from, to) = (end(west), end(east));
    let before = choice::RideChoice::new(&planner, w.rail(), w.tick())
        .offer(&from, &to)
        .unwrap();
    let mut rail = w.rail().clone();
    let now = w.tick().0;
    let door = station_door(&w, west);
    let key = (west, line, 0);
    let waiting = rail.queues.get(&key).map_or(0, |q| q.len());
    let room = TRAIN_CAPACITY - rail.aboard(train).len();
    for k in 0..room + 100 {
        let trip = crate::id::TripId {
            index: 1_000_000 + u32::try_from(k).unwrap(),
            generation: 0,
        };
        let plan = RidePlan {
            board: west,
            line,
            dir: 0,
            alight: east,
            transfer: None,
            to: door,
            walk_estimate: 0,
            origin: NOWHERE,
            goal: NOWHERE,
        };
        rail.add_rider(trip, crate::units::Tick(now), (plan, 0), door, now);
    }
    rail.serve_departure(train, now);
    assert_eq!(rail.aboard(train).len(), TRAIN_CAPACITY);
    assert_eq!(rail.queues.get(&key).map_or(0, |q| q.len()), waiting + 100);
    assert!(rail.left_behind().contains(&key));
    // 残った人だけを、乗り損ねた人と数える。あとから並んだ人は数えない
    let missed = waiting + 100;
    let day = |r: &Rail, t| r.ride_tally().missed_last_day(west, crate::units::Tick(t));
    let before_day = day(w.rail(), now) as usize;
    assert_eq!(rail.missed_in(&key), missed);
    assert_eq!(rail.missed_at(west), missed);
    assert_eq!(day(&rail, now) as usize, before_day + missed);
    let after = choice::RideChoice::new(&planner, &rail, w.tick())
        .offer(&from, &to)
        .unwrap();
    let l = rail.line(line).unwrap();
    let running = rail.trains().filter(|(_, t)| t.line == line).count() as u64;
    let headway = l.segment_ticks().iter().map(|s| u64::from(*s)).sum::<u64>() / running;
    assert_eq!(after.cost, before.cost + headway);
    // 満員の列車がもう 1 本出ると、あとから並んだ人だけが新しく乗り損ねる。
    let trip = crate::id::TripId {
        index: 2_000_000,
        generation: 0,
    };
    // 列車が出たあとの同じ tick に並んだ人も、その列車には乗り損ねていない
    let plan = rail.rider(rail.queues[&key][0]).unwrap().plan;
    rail.add_rider(trip, crate::units::Tick(now), (plan, 0), door, now);
    assert_eq!(rail.missed_in(&key), missed);
    rail.serve_departure(train, now + 1);
    assert_eq!(rail.missed_in(&key), missed + 1);
    assert_eq!(day(&rail, now + 1) as usize, before_day + missed + 1);
    // 残った人がいなくなってから列車が出れば、外す。
    rail.queues.remove(&key);
    rail.serve_departure(train, now + 1);
    assert!(!rail.left_behind().contains(&key));
    assert_eq!(rail.missed_at(west), 0);
}

/// いつも混む区間は費用が高くなり、本数を増やすと、測り直すのを待たずに下がる。
#[test]
fn a_crowded_line_costs_more_until_trains_are_added() {
    let (mut w, line, west, east) = rail_town(5, 3);
    run(&mut w, 3 * 300);
    let planner = w.rail_planner().unwrap().clone();
    let end = |s| {
        let door = station_door(&w, s);
        choice::WalkEnd::new(w.network(), door.tile, door)
    };
    let (from, to) = (end(west), end(east));
    let offer = |rail: &Rail| {
        choice::RideChoice::new(&planner, rail, w.tick())
            .offer(&from, &to)
            .unwrap()
            .cost
    };
    let mut rail = w.rail().clone();
    let running = rail.trains().filter(|(_, t)| t.line == line).count();
    let l = rail.lines.get_mut(line).unwrap();
    let stops = l.segment_ticks().len();
    l.crowd = crowd::LineCrowd::new(stops);
    let empty = offer(&rail);
    let fill = |rail: &mut Rail, running: usize| {
        let c = &mut rail.lines.get_mut(line).unwrap().crowd;
        *c = crowd::LineCrowd::new(stops);
        for _ in 0..12 {
            for hour in 0..24 {
                for k in 0..stops {
                    c.measure(k, hour * 300, TRAIN_CAPACITY, running);
                }
            }
            c.end_day();
        }
    };
    fill(&mut rail, running);
    let full = offer(&rail);
    // 満員の列車に乗る時間は、およそ 2 倍に感じる。
    let ride = u64::from(rail.line(line).unwrap().segment_ticks()[0]);
    assert!(full > empty + ride * 9 / 10, "{empty} から {full}");
    // 同じ人数を 3 倍の本数で運んでいれば、座れるので空いた路線と同じ費用に戻る。
    fill(&mut rail, running / 3);
    assert_eq!(offer(&rail), empty);
}

/// 朝は西の住宅から東の工場へ向かうので、西の駅を出る区間が、東の駅を出る区間より混むと見込む。
#[test]
fn the_morning_crowd_is_measured_on_the_segment_towards_work() {
    let (mut w, line, west, east) = rail_town(5, 1);
    run(&mut w, 2 * 7_200 + 1);
    let l = w.rail().line(line).unwrap();
    let stops = choice::line_stops(l);
    let load = |from: StationId, hour: usize| {
        let k = stops.iter().position(|s| s.station == from).unwrap();
        l.crowd().load_permille(k, hour, 1)
    };
    let (out, back) = (load(west, 7), load(east, 7));
    assert!(out > back, "西から {out}‰、東から {back}‰");
    // 見せる値は、区間ごとに同じ向きの見込みを出し、上りと下りで同じ線路は混んだほうにする。
    let seven = crate::units::Tick(7 * 300);
    let shown = w.rail().segment_crowds(line, seven);
    let west_out = shown.iter().find(|s| s.from == west).unwrap();
    assert_eq!((west_out.to, west_out.permille), (east, out));
    assert!(west_out.peak_permille >= out);
    let tracks = w.rail().track_crowds(line, seven);
    assert!(tracks.iter().all(|(_, load)| *load == out), "{tracks:?}");
}

/// 駅 3 つの往復の路線で、線路ごとの混み具合は、駅のあいだごとに、上りと下りの混んだほうになる。
/// 走る列車がなければ見せない。
#[test]
fn track_crowds_follow_the_span_between_stations() {
    let (mut w, line, [west, middle, _]) = far_town(1, true);
    run(&mut w, 300);
    let mut rail = w.rail().clone();
    let l = rail.lines.get_mut(line).unwrap();
    let stops = choice::line_stops(l);
    // 西と真ん中のあいだは下りだけを混ませ、真ん中と東のあいだは空ける。
    let k = stops.iter().position(|s| s.station == west).unwrap();
    assert_eq!(stops[(k + 1) % stops.len()].station, middle);
    l.crowd = crowd::LineCrowd::new(stops.len());
    l.crowd.measure(k, 0, TRAIN_CAPACITY, 1);
    let first = rail.stations.get(west).unwrap().area;
    let mid = rail.stations.get(middle).unwrap().area;
    let now = crate::units::Tick(0);
    let tracks = rail.track_crowds(line, now);
    assert!(!tracks.is_empty());
    for (t, load) in &tracks {
        let seg = rail.track_line(*t).unwrap();
        let x = (seg.start.x + seg.end().x) / 2;
        // 駅の線路は、着く区間と出る区間の混んだほうにするので、真ん中の駅までを混んだ側とみる。
        let busy = x >= first.min.x && x <= mid.max.x;
        assert_eq!(*load, if busy { 1_000 } else { 0 }, "x {x}");
    }
    rail.trains = crate::network::Arena::new();
    assert!(rail.segment_crowds(line, now).is_empty());
    assert!(
        rail.track_crowds(line, now)
            .iter()
            .all(|(_, load)| *load == 0)
    );
}

/// 開けた日のうちから、その日に測った混み具合を見せる。選び方の見込みには、日が変わるまで入れない。
#[test]
fn a_new_line_shows_its_crowd_on_the_first_day() {
    let (mut w, line, ..) = rail_town(5, 1);
    run(&mut w, 9 * 300);
    let shown = w.rail().segment_crowds(line, w.tick());
    assert!(shown.iter().any(|s| s.peak_permille > 0), "{shown:?}");
    let l = w.rail().line(line).unwrap();
    assert!((0..2).all(|k| (0..24).all(|h| l.crowd().load_permille(k, h, 1) == 0)));
}

/// [`rail_town`] の通りの南に、駅を西（x -140）、真ん中（x -5）、東（x 125）の 3 つ置き、西と真ん中を結ぶ路線と、
/// 真ん中と東を結ぶ路線を、それぞれ本数 `trains` で走らせる街。西の住宅から東の工場へは、真ん中の駅で
/// 乗り換えないと鉄道で行けない。路線は作った順に、駅は西から順に返す。
pub(crate) fn transfer_town(trains: u8) -> (World, [LineId; 2], [StationId; 3]) {
    let (mut w, s) = street_town(5, &[-140, -5, 125], &[(-131, -5), (4, 125)]);
    let mut lines = Vec::new();
    for (from, to) in [(s[0], s[1]), (s[1], s[2])] {
        ok(w.apply(&Command::CreateLine { from, to }));
        let line = w.rail().lines().last().unwrap().0;
        ok(w.apply(&Command::SetLineTrains { line, trains }));
        lines.push(line);
    }
    (w, [lines[0], lines[1]], [s[0], s[1], s[2]])
}

/// 本数を変えても、上限で抑えられて走らせる本数が変わらなければ、駅の組の表を捨てない。走らせる本数が変われば
/// 捨てる。
#[test]
fn setting_trains_above_the_cap_keeps_the_table() {
    let (mut w, [line, _], _) = transfer_town(3);
    // 上限と、終点の駅で折り返せる本数の小さいほうまで走る。
    let l = w.rail().line(line).unwrap();
    let cap = l.cap().min(l.turn_cap());
    assert!(cap >= 2, "上限が小さすぎる: {cap}");
    ok(w.apply(&Command::SetLineTrains { line, trains: cap }));
    assert!(w.rail_planner().is_some());
    ok(w.apply(&Command::SetLineTrains {
        line,
        trains: crate::rail::line::MAX_LINE_TRAINS,
    }));
    assert_eq!(w.rail().line(line).unwrap().allowed(), cap);
    assert!(w.has_rail_planner(), "走らせる本数が同じなのに表を捨てた");
    ok(w.apply(&Command::SetLineTrains {
        line,
        trains: cap - 1,
    }));
    assert!(
        !w.has_rail_planner(),
        "走らせる本数が変わったのに表を捨てなかった"
    );
}

/// 駅まで歩く表は、路線と本数だけを変えたときは使い回し、道路の網が変わったとき（横断歩道を外したときも）は
/// 作り直す。どちらでも、いまの網と駅から作った表と同じになる。
#[test]
fn walk_tables_are_reused_until_the_network_changes() {
    let (mut w, [line, _], _) = transfer_town(3);
    let fresh = |w: &World| {
        let walk = crate::routing::Graph::build(w.network(), crate::network::LaneMode::Sidewalk);
        choice::RailPlanner::build(w.rail(), w.network(), &walk)
    };
    let same = |w: &mut World| {
        let want = fresh(w);
        let got = w.rail_planner().unwrap().clone();
        assert_eq!(got, want, "使い回した表が作り直した表と違う");
    };
    same(&mut w);
    let built = w.walk_table_builds();
    ok(w.apply(&Command::SetLineTrains { line, trains: 1 }));
    assert!(!w.has_rail_planner());
    same(&mut w);
    assert_eq!(
        w.walk_table_builds(),
        built,
        "路線だけを変えたのに作り直した"
    );
    // 道路を引くと作り直す。
    ok(w.apply(&Command::BuildRoad {
        from: at(-150, 0),
        to: at(-150, -8),
        kind: RoadKind::Small,
    }));
    same(&mut w);
    assert_eq!(w.walk_table_builds(), built + 1);
    // 横断歩道を外すコマンドは表を捨てないが、網の版が変わるので作り直す。
    let node = w.network().node_at(at(-150, 0)).expect("交差点がない");
    ok(w.apply(&Command::SetCrosswalk {
        node,
        arm: crate::command::Heading::E,
        on: false,
    }));
    same(&mut w);
    assert_eq!(w.walk_table_builds(), built + 2);
}

/// 乗り換える駅で待っている人（2 回目の乗車）と、乗り換える前の路線の列車に乗っていて、同じ路線へ乗り換える人。
/// 移動の ID と、乗り換え先の路線である。
fn transfer_pair(rail: &Rail) -> Option<(crate::id::TripId, crate::id::TripId, LineId)> {
    rail.riders().find_map(|(_, waiting)| {
        if waiting.leg != 1 || waiting.train.is_some() {
            return None;
        }
        let line = waiting.leg_route().1;
        let aboard = rail.riders().find(|(_, r)| {
            r.leg == 0 && r.train.is_some() && r.plan.transfer.is_some_and(|t| t.line == line)
        })?;
        Some((waiting.trip, aboard.1.trip, line))
    })
}

/// 乗り換えの組（[`transfer_pair`]）ができるまで回す。
fn run_until_transfer_pair(w: &mut World) -> (crate::id::TripId, crate::id::TripId, LineId) {
    for _ in 0..3 * crate::TICKS_PER_DAY {
        w.step();
        if let Some(p) = transfer_pair(w.rail()) {
            return p;
        }
    }
    panic!("乗り換える駅で待つ人と、乗り換える前の人が同時にいない");
}

/// 西の住宅から東の工場へ、真ん中の駅で乗り換えて着く。乗り換えは真ん中の駅でだけ起き、運賃は乗り換えても
/// 1 回分である。
#[test]
fn commuters_transfer_at_the_shared_station_and_arrive() {
    let (mut w, [first, second], [_, mid, _]) = transfer_town(3);
    run(&mut w, 3 * crate::TICKS_PER_DAY);
    let t = w.rail().ride_tally().clone();
    assert!(t.transfers > 50, "乗り換えた人が少ない: {t:?}");
    assert_eq!(t.station_transfers.get(&mid).copied(), Some(t.transfers));
    assert_eq!(t.station_transfers.len(), 1);
    let on = |l| t.line_transfers.get(&l).copied().unwrap_or(0);
    assert_eq!(on(first) + on(second), t.transfers);
    // 朝は 2 本目に、夕方は 1 本目に乗り換える。
    assert!(on(first) > 0 && on(second) > 0, "{t:?}");
    let fare = i64::from(INITIAL_FARE);
    let boarded = i64::try_from(t.boarded).unwrap();
    let transfers = i64::try_from(t.transfers).unwrap();
    assert!(t.fares < boarded * fare, "乗り換えで運賃を払った: {t:?}");
    assert!(t.fares >= (boarded - transfers) * fare, "{t:?}");
    let y = w.traffic().yesterday.expect("前の日の集計がない");
    assert!(y.rode > 20, "鉄道で着いた移動が少ない: {y:?}");
}

/// 乗り換え先の路線をなくすと、乗り換える駅で待っていた人はその駅から歩く。乗り換える前の路線に乗っていた人は、
/// 乗り換える駅まで乗り、そこから歩く。
#[test]
fn riders_walk_from_the_transfer_station_when_the_next_line_is_removed() {
    let (mut w, _, [_, mid, _]) = transfer_town(3);
    let (waiting, aboard, line) = run_until_transfer_pair(&mut w);
    let mut rail = w.rail().clone();
    rail.remove_line(line).unwrap();
    let mut exits = rail.take_exits();
    let e = *exits
        .iter()
        .find(|e| e.trip == waiting)
        .expect("待っていた人が歩いていない");
    assert_eq!(e.from, ExitFrom::Station(mid));
    // 1 本目には乗ったので、鉄道で移動したと数える。
    assert!(e.rode);
    assert!(rail.rider_of(aboard).is_some(), "乗り換える前の人が降りた");
    let mut tick = w.tick();
    for _ in 0..2_000 {
        if exits.iter().any(|e| e.trip == aboard) {
            break;
        }
        tick = tick.next();
        rail.step(tick);
        exits.extend(rail.take_exits());
    }
    let e = *exits
        .iter()
        .find(|e| e.trip == aboard)
        .expect("乗り換える前の人が降りていない");
    assert_eq!(e.from, ExitFrom::Station(mid));
    assert!(e.rode);
    assert_eq!(rail.rider_of(aboard), None);
    // 街の中でも、乗り換えられなくなった人は歩きに戻り、乗る人の整合は崩れない。
    ok(w.apply(&Command::RemoveLine { line }));
    check(&w);
    run(&mut w, 1_500);
    assert!(
        w.rail().riders().all(|(_, r)| r.leg_route().1 != line),
        "なくした路線を待つ人が残った"
    );
}

/// 乗り換える駅を取り壊すと、そこで乗り換えを待っていた人は、取り壊した駅の敷地の出入口から歩く。
#[test]
fn riders_waiting_at_a_bulldozed_transfer_station_walk_from_its_site() {
    let (mut w, _, [_, mid, _]) = transfer_town(3);
    let (waiting, _, _) = run_until_transfer_pair(&mut w);
    let mut rail = w.rail().clone();
    let site = rail.station(mid).unwrap().site();
    rail.bulldoze(site.area);
    let e = rail
        .take_exits()
        .into_iter()
        .find(|e| e.trip == waiting)
        .expect("待っていた人が歩いていない");
    assert_eq!(e.from, ExitFrom::Site(site));
    assert!(e.rode);
    ok(w.apply(&Command::Bulldoze { area: site.area }));
    check(&w);
    run(&mut w, 600);
}

/// 乗り換える駅で待つ人がいるときに書き出して読み戻しても、同じ状態ハッシュから同じように進む。
#[test]
fn transfer_riders_round_trip_through_the_snapshot() {
    let (mut w, _, _) = transfer_town(3);
    run_until_transfer_pair(&mut w);
    let mut back = World::from_snapshot(&w.to_snapshot()).unwrap();
    assert_eq!(back.state_hash(), w.state_hash());
    let waiting = |w: &World| {
        w.rail()
            .riders()
            .filter(|(_, r)| r.leg == 1 && r.train.is_none())
            .map(|(id, r)| (id, *r))
            .collect::<Vec<_>>()
    };
    assert!(!waiting(&w).is_empty());
    assert_eq!(waiting(&back), waiting(&w));
    for _ in 0..500 {
        w.step();
        back.step();
    }
    assert_eq!(back.state_hash(), w.state_hash());
    assert_eq!(
        back.rail().ride_tally().transfers,
        w.rail().ride_tally().transfers
    );
}

/// 乗り換えの街（[`transfer_town`]）を、乗り換えを使わない版と使う版で回し、4 日目からの 3 日の手段ごとの移動、
/// 乗り換えの数、通勤、幸福度、車、止まった車、救済を出す。乗り換えを使わない版は、直接行ける路線がないので、
/// 鉄道のない街と同じ移動になる。
/// `cargo test -p chizu-core --release measure_transfers -- --ignored --nocapture` で回す。
#[test]
#[ignore]
fn measure_transfers() {
    use crate::world::CarSample;
    for transfers in [false, true] {
        let (mut w, _, _) = transfer_town(3);
        if !transfers {
            w.disable_rail_transfers();
        }
        for _ in 0..3 * crate::TICKS_PER_DAY {
            w.step();
        }
        for _ in 0..3 {
            let r0 = w.trips().rescues();
            let x0 = w.rail().ride_tally().transfers;
            let (mut cars, mut stopped, mut samples, mut happy) = (0_u64, 0_u64, 0_u64, 0_u64);
            let mut before = CarSample::default();
            for k in 0..crate::TICKS_PER_DAY {
                w.step();
                if k % 100 == 0 {
                    let s = w.car_sample();
                    stopped += s.stopped_on_road_since(&before) as u64;
                    cars += s.len() as u64;
                    samples += 1;
                    before = s;
                }
                if k % 600 == 0 {
                    happy += u64::from(w.happiness_summary().0);
                }
            }
            let y = w.traffic().yesterday.unwrap();
            let ct = w.commute_times();
            let r1 = w.trips().rescues();
            println!(
                "transfers {transfers} day {} pop {} walk {} car {} rail {} transferred {} commute_med {:?} p90 {:?} happy_x12 {} cars_x100 {} stopped_x100 {} teleported {} walked_instead {} gave_up {}",
                w.tick().0 / crate::TICKS_PER_DAY,
                w.population().citizen_count(),
                y.walked,
                y.drove,
                y.rode,
                w.rail().ride_tally().transfers - x0,
                ct.median_seconds,
                ct.p90_seconds,
                happy,
                cars * 100 / samples,
                stopped * 100 / samples,
                r1.teleported - r0.teleported,
                r1.walked_instead - r0.walked_instead,
                w.rail().ride_tally().gave_up,
            );
        }
    }
}

/// 運賃の重さは、蓄えのない世帯で基準の 2 倍、蓄えが `SAVINGS_FOR_FULL_BONUS` に届いた世帯で半分になり、
/// あいだは蓄えの割合に比例する。
#[test]
fn the_fare_weighs_less_on_richer_households() {
    use crate::happiness::SAVINGS_FOR_FULL_BONUS;
    let full = SAVINGS_FOR_FULL_BONUS.0;
    assert_eq!(fare_weight_permille(Money(0)), FARE_WEIGHT_POOR_PERMILLE);
    assert_eq!(fare_weight_permille(Money(-5)), FARE_WEIGHT_POOR_PERMILLE);
    assert_eq!(fare_weight_permille(Money(full / 2)), 1_250);
    assert_eq!(fare_weight_permille(Money(full)), FARE_WEIGHT_RICH_PERMILLE);
    assert_eq!(
        fare_weight_permille(Money(full * 3)),
        FARE_WEIGHT_RICH_PERMILLE
    );
    // 運賃 5 は、蓄えのない世帯で 120 秒、蓄えの多い世帯で 30 秒になる。
    assert_eq!(money_seconds(5, Money(0)), 120);
    assert_eq!(money_seconds(5, Money(full)), 30);
    assert_eq!(money_seconds(0, Money(0)), 0);
}

/// 路線 `line` の列車 1 本が、終点の駅 1 つの時間のうち使う割合（`turn_caps` と同じ求め方）。
fn turn_share(line: &RailLine) -> u64 {
    let s = line
        .path
        .iter()
        .find(|s| s.kind == StepKind::Terminal)
        .expect("終点がない");
    (crate::rail::line::turn_ticks(s.len) * crate::rail::line::TURN_FULL)
        .div_ceil(line.round_trip_ticks())
}

/// 乗り換えの駅を終点にする 2 路線は、列車が着いたホームで折り返すので、駅の別々のホームを使い、折り返せる本数を
/// 分け合わない（#371）。同じホームに着いて折り返す路線（同じ駅の組を結ぶ 2 路線）は、そのホームの時間を分け合う
/// （#369）。本数を上限より多く決めても、走らせる本数は折り返せる本数までである。
#[test]
fn lines_ending_at_the_same_station_share_its_turns() {
    use crate::rail::line::TURN_FULL;
    let (mut w, [first, second], [west, mid, _]) = transfer_town(6);
    let caps = |w: &World| [first, second].map(|l| w.rail().line(l).unwrap().turn_cap());
    let alone = caps(&w);
    // 真ん中の駅 M では、どちらの路線もホーム 1 つで折り返す。M の線路はもう一方の路線も通るので、もう 1 つの
    // ホームは使わない。折り返せる本数は、ホーム 1 つの時間に収まる数である。
    for l in [first, second] {
        let line = w.rail().line(l).unwrap();
        assert!(line.cap() > line.turn_cap());
        assert_eq!(line.allowed(), line.turn_cap());
        assert!(u64::from(line.turn_cap()) * turn_share(line) <= TURN_FULL);
        assert!(u64::from(line.turn_cap() + 1) * turn_share(line) > TURN_FULL);
    }
    let c = w.rail().line_capacity(first).unwrap();
    assert_eq!(c.turn_cap, alone[0]);
    // 折り返せる本数を決めているのは、ホーム 1 つの M である。ほかの路線とホームを分け合っていない。
    let limit = c.turn_limit.unwrap();
    assert_eq!((limit.station, limit.platforms), (mid, 1));
    assert!(limit.shared_with.is_empty());
    // もう一方の路線を本数 0 にしても、折り返せる本数は変わらない。
    ok(w.apply(&Command::SetLineTrains {
        line: second,
        trains: 0,
    }));
    assert_eq!(caps(&w), alone);
    // 同じ駅 W と M を結ぶ路線を足すと、W と M の同じホームの時間を分け合う。本数 0 のうちは、走らせたとしたら
    // 配られる本数を見せ、前からある路線の本数は変えない。
    ok(w.apply(&Command::CreateLine {
        from: west,
        to: mid,
    }));
    let third = w.rail().lines().last().unwrap().0;
    assert_eq!(caps(&w)[0], alone[0]);
    ok(w.apply(&Command::SetLineTrains {
        line: third,
        trains: 6,
    }));
    let rail = w.rail();
    let (a, c) = (rail.line(first).unwrap(), rail.line(third).unwrap());
    let used = u64::from(a.turn_cap()) * turn_share(a) + u64::from(c.turn_cap()) * turn_share(c);
    assert!(used <= TURN_FULL, "{used}");
    assert!(used + turn_share(a).min(turn_share(c)) > TURN_FULL);
    assert!(a.turn_cap() < alone[0]);
    // W の線路も 2 路線が通るので、W でももう 1 つのホームは使わない。
    assert!(a.plan.alt.iter().all(|x| !x));
    // 折り返せる本数を決めている終点には、ホームを分け合う路線が出る。
    let limit = rail.line_capacity(first).unwrap().turn_limit.unwrap();
    assert_eq!(limit.platforms, 1);
    assert_eq!(limit.shared_with, vec![third]);
    // ほかの路線が通らない終点は、ホーム 2 つで折り返す。
    let (w, line) = short_town(1);
    let c = w.rail().line_capacity(line).unwrap();
    assert!(c.turn_cap < c.cap);
    assert_eq!(c.turn_limit.unwrap().platforms, 2);
}

/// 本数を多く決めても、列車は終点の手前に並ばず、1 周は見込みの時間で回る（#369）。前は、真ん中の駅で
/// 折り返す列車が 1 本ずつしか入れず、1 周が見込みの 2〜6 倍に延びていた。
#[test]
fn many_trains_do_not_queue_before_a_shared_terminal() {
    let (mut w, lines, _) = transfer_town(6);
    run(&mut w, crate::TICKS_PER_DAY);
    let allowed: usize = lines
        .iter()
        .map(|id| usize::from(w.rail().line(*id).unwrap().allowed()))
        .sum();
    assert!(allowed < 12, "{allowed}");
    assert_eq!(w.rail().train_count(), allowed);
    for id in lines {
        let l = w.rail().line(id).unwrap();
        assert!(
            l.measured_round_trip_ticks() <= l.round_trip_ticks(),
            "{id:?}: {} > {}",
            l.measured_round_trip_ticks(),
            l.round_trip_ticks()
        );
    }
}

/// 乗り換えの街の西の半分（駅 W と M）だけを、本数 `trains` の往復の路線で結んだ街。
fn short_town(trains: u8) -> (World, LineId) {
    let (mut w, s) = street_town(5, &[-140, -5], &[(-131, -5)]);
    ok(w.apply(&Command::CreateLine {
        from: s[0],
        to: s[1],
    }));
    let line = w.rail().lines().next().unwrap().0;
    ok(w.apply(&Command::SetLineTrains { line, trains }));
    (w, line)
}

/// 終点の駅で折り返せる本数（#369、#371）を測る。乗り換えの街（[`transfer_town`]）と、その西の半分だけの短い往復の
/// 路線（[`short_town`]）と、住宅と工場を結ぶ長い往復の路線（[`rail_town`]）で、決めた本数ごとに、走る本数、4 日目からの 3 日の駅を出た数、乗った人（乗り換えを
/// 1 人に数える）、通勤の時間の中央値、いちばん重い 1 tick の時間を出す。
/// `cargo test -p chizu-core --release measure_turns -- --ignored --nocapture` で回す。
#[test]
#[ignore]
fn measure_turns() {
    for name in ["transfer", "short", "long"] {
        for trains in [1, 2, 3, 4, 6, 8, 16] {
            let mut w = match name {
                "transfer" => transfer_town(trains).0,
                "short" => short_town(trains).0,
                _ => rail_town(5, trains).0,
            };
            for _ in 0..3 * crate::TICKS_PER_DAY {
                w.step();
            }
            let before = w.rail().ride_tally().clone();
            let mut departures = 0_u64;
            let mut worst = std::time::Duration::ZERO;
            for _ in 0..3 * crate::TICKS_PER_DAY {
                let now = w.tick().0;
                let t0 = std::time::Instant::now();
                w.step();
                worst = worst.max(t0.elapsed());
                departures += w
                    .rail()
                    .lines()
                    .map(|(_, l)| l.departed.values().filter(|t| **t == now).count() as u64)
                    .sum::<u64>();
            }
            let t = w.rail().ride_tally();
            let running: Vec<String> = w
                .rail()
                .lines()
                .map(|(id, l)| {
                    let n = w.rail().trains().filter(|(_, x)| x.line == id).count();
                    format!("{n}/{}/{}/{}", l.allowed(), l.cap(), l.turn_cap())
                })
                .collect();
            println!(
                "RESULT {name} trains {trains} running(n/allowed/cap/turn) {} departures {departures} riders {} commute_med {:?} worst_tick_us {} deadlock {}",
                running.join(" "),
                (t.boarded - before.boarded) - (t.transfers - before.transfers),
                w.commute_times().median_seconds,
                worst.as_micros(),
                w.rail().tally().deadlock,
            );
        }
    }
}

/// 駅 S1、S2、S3、J を西から東へ並べ、路線 A（S1、S3、J。S2 は止まらずに通り、S3 は止まって通り抜ける）と、路線 B
/// （S2、S3。S3 を終点にする）を、本数 `a` と `b` で走らせた街（#377）。B は、A が止まって通り抜ける S3 の
/// 東向きのホームで折り返し、A が止まらずに通る S2 の西向きのホームで折り返す。
fn through_town(a: u8, b: u8) -> (World, [LineId; 2]) {
    let (mut w, s) = street_town(
        5,
        &[-140, -100, -30, 125],
        &[(-131, -100), (-91, -30), (-21, 125)],
    );
    ok(w.apply(&Command::CreateLine {
        from: s[0],
        to: s[2],
    }));
    let line_a = w.rail().lines().last().unwrap().0;
    ok(w.apply(&Command::ExtendLine {
        line: line_a,
        station: s[3],
    }));
    ok(w.apply(&Command::CreateLine {
        from: s[1],
        to: s[2],
    }));
    let line_b = w.rail().lines().last().unwrap().0;
    for (line, trains) in [(line_a, a), (line_b, b)] {
        ok(w.apply(&Command::SetLineTrains { line, trains }));
    }
    (w, [line_a, line_b])
}

/// ほかの路線が通り抜ける駅を終点にする路線があっても、本数を多く決めて 1 周が延びない（#377）。前は、A の 1 周が
/// 見込みの数倍に延び、乗る人が大きく減った。B が折り返すホームを A も使うので、折り返せる本数（`turn_cap`）には、
/// A がそのホームを使う時間も入る。B が折り返せる本数で抑えられて余った区画の分は、A に回る。
#[test]
fn a_terminal_on_a_through_line_does_not_stretch_its_round_trip() {
    let (mut w, [a, b]) = through_town(7, 3);
    {
        let rail = w.rail();
        let (la, lb) = (rail.line(a).unwrap(), rail.line(b).unwrap());
        // B の終点 S3 のホームは、A も止まって使うので、2 路線で分け合う。
        let capacity = rail.line_capacity(b).unwrap();
        let limit = capacity.turn_limit.unwrap();
        assert_eq!(limit.platforms, 1);
        assert_eq!(limit.shared_with, vec![a]);
        assert!(lb.allowed() < 3);
        // B の区画の分は折り返せる本数まで下がっていて、その分け前が出る（A と枠を分ける）。
        let share = capacity.turn_zone.unwrap();
        assert_eq!(share.share, u32::from(lb.turn_cap()));
        assert_eq!(share.shared_with, vec![a]);
        // B は自分だけの待てる所を持たないので、区画の分は折り返せる本数まででよく、余りは A に回る。
        let zone = lb.plan.quota.keys().next().copied().unwrap();
        assert_eq!(lb.plan.quota[&zone], u32::from(lb.turn_cap()));
        assert!(la.plan.quota[&zone] > 1, "{:?}", la.plan.quota);
    }
    run(&mut w, 2 * crate::TICKS_PER_DAY);
    assert_eq!(w.rail().tally().deadlock, 0);
    let la = w.rail().line(a).unwrap();
    assert!(
        la.measured_round_trip_ticks() * 2 <= la.round_trip_ticks() * 3,
        "{} は見込み {} の 3/2 倍より長い",
        la.measured_round_trip_ticks(),
        la.round_trip_ticks()
    );
}

/// ほかの路線が通り抜ける駅を終点にする街（[`through_town`]）で、本数の組ごとに、走る本数、A と B の 1 周（測った値と
/// 見込み）、2 日目からの 3 日の 1 日あたりの乗った人（乗り換えを 1 人に数える）、いちばん重い 1 tick の時間を出す（#377）。
/// `cargo test -p chizu-core --release measure_through -- --ignored --nocapture` で回す。
#[test]
#[ignore]
fn measure_through() {
    for (a, b) in [(1, 1), (2, 1), (3, 1), (4, 2), (5, 2), (7, 3), (16, 16)] {
        let (mut w, lines) = through_town(a, b);
        for _ in 0..crate::TICKS_PER_DAY {
            w.step();
        }
        let before = w.rail().ride_tally().clone();
        let mut worst = std::time::Duration::ZERO;
        for _ in 0..3 * crate::TICKS_PER_DAY {
            let t0 = std::time::Instant::now();
            w.step();
            worst = worst.max(t0.elapsed());
        }
        let t = w.rail().ride_tally();
        let shown: Vec<String> = lines
            .iter()
            .map(|id| {
                let l = w.rail().line(*id).unwrap();
                let n = w.rail().trains().filter(|(_, x)| x.line == *id).count();
                format!(
                    "{n}/{}/{}/{} rt {}/{}",
                    l.allowed(),
                    l.cap(),
                    l.turn_cap(),
                    l.measured_round_trip_ticks(),
                    l.round_trip_ticks()
                )
            })
            .collect();
        println!(
            "RESULT {a}/{b} running(n/allowed/cap/turn) {} riders_per_day {} worst_tick_us {} deadlock {}",
            shown.join(" "),
            ((t.boarded - before.boarded) - (t.transfers - before.transfers)) / 3,
            worst.as_micros(),
            w.rail().tally().deadlock,
        );
    }
}

/// 本数 0 の路線の終点のホームは、折り返す列車がいないので、そこを通り抜ける路線の折り返せる本数（`turn_cap`）を
/// 下げない。本数を 1 にすると、折り返す列車とホームを分け合うので下がり、0 に戻すと元に戻る。
#[test]
fn an_idle_terminal_does_not_lower_the_turn_cap_of_a_through_line() {
    let (mut w, [a, b]) = through_town(16, 0);
    let idle = w.rail().line(a).unwrap().turn_cap();
    let cap = w.rail().line(a).unwrap().cap();
    ok(w.apply(&Command::RemoveLine { line: b }));
    let alone = w.rail().line(a).unwrap().turn_cap();
    // B をなくすと区画の枠が変わり、A の cap は上がる。比べるのは、A の終点で決まる turn_cap だけである。
    assert!(alone < cap);
    assert_eq!(idle, alone, "本数 0 の B の終点で A の turn_cap が下がった");

    let (mut w, [a, b]) = through_town(16, 0);
    ok(w.apply(&Command::SetLineTrains { line: b, trains: 1 }));
    let busy = w.rail().line(a).unwrap().turn_cap();
    assert!(
        busy < idle,
        "B を走らせても A の turn_cap {busy} が {idle} から下がらない"
    );
    let limit = w.rail().line_capacity(a).unwrap().turn_limit.unwrap();
    assert_eq!(limit.shared_with, vec![b]);
    ok(w.apply(&Command::SetLineTrains { line: b, trains: 0 }));
    assert_eq!(w.rail().line(a).unwrap().turn_cap(), idle);
}
