//! 騒音、汚染、公園が住民の幸福度に効くことを、街を育てて確かめる。

use chizu_core::clock::TICKS_PER_DAY;
use chizu_core::command::{Command, RoadKind, ServiceKind, Zone};
use chizu_core::happiness::total;
use chizu_core::tile::{TilePos, TileRect};
use chizu_core::units::Money;
use chizu_core::world::{ApplyOutcome, World, highway_line};

fn apply(w: &mut World, c: Command) {
    assert_eq!(w.apply(&c), ApplyOutcome::Applied, "{c:?}");
}

fn road(w: &mut World, a: (i64, i64), b: (i64, i64)) {
    let c = Command::BuildRoad {
        from: TilePos::new(a.0, a.1),
        to: TilePos::new(b.0, b.1),
        kind: RoadKind::Small,
    };
    apply(w, c);
}

fn place(w: &mut World, kind: ServiceKind, at: (i64, i64), rotation: u8) {
    let at = TilePos::new(at.0, at.1);
    apply(w, Command::PlaceBuilding { kind, at, rotation });
}

/// 工業の向かいの住宅の並びの道路と、工業から離れた住宅の並びの道路。
const NEAR_Y: i64 = -40;
const FAR_Y: i64 = 60;

/// 2 本の横の道路を縦の道路でつないだ街。片方は住宅の向かいが工業、もう片方は住宅の向かいが商業である。
fn town() -> World {
    let mut w = World::new_with_money(3, Money(100_000_000));
    for y in [NEAR_Y, FAR_Y] {
        road(&mut w, (-60, y), (20, y));
    }
    road(&mut w, (-60, NEAR_Y), (-60, FAR_Y));
    let inner = highway_line(w.seed()).start;
    if inner.y != 10 {
        road(&mut w, (inner.x, inner.y), (inner.x, 10));
    }
    road(&mut w, (inner.x, 10), (-60, 10));
    for (zone, y0, y1) in [
        (Zone::Residential, NEAR_Y - 6, NEAR_Y - 1),
        (Zone::Industrial, NEAR_Y + 1, NEAR_Y + 6),
        (Zone::Residential, FAR_Y + 1, FAR_Y + 6),
        (Zone::Commercial, FAR_Y - 6, FAR_Y - 1),
    ] {
        let area = TileRect::from_corners(TilePos::new(-59, y0), TilePos::new(0, y1));
        let zone = Some(zone);
        apply(&mut w, Command::PaintZone { area, zone });
    }
    for y in [18, 26, 34, 42] {
        place(&mut w, ServiceKind::PowerPlant, (-59, y), 3);
        place(&mut w, ServiceKind::WaterPump, (-59, y + 3), 3);
    }
    w
}

fn run_days(w: &mut World, days: u64) {
    for _ in 0..days * TICKS_PER_DAY {
        w.step();
    }
}

/// 道路 `y` の並びの住民の、環境の点数と幸福度の平均。
fn row(w: &World, y: i64) -> (u64, u64) {
    let p = w.population();
    let (mut environment, mut happiness, mut n) = (0, 0, 0);
    for h in p.household_ids() {
        let Some(home) = p.home(h).flatten().and_then(|b| w.buildings().get(b)) else {
            continue;
        };
        if (home.front.y - y).abs() > 1 {
            continue;
        }
        for c in p.members(h).unwrap() {
            let parts = p.citizen(*c).unwrap().happiness;
            environment += u64::from(parts.environment);
            happiness += u64::from(total(parts));
            n += 1;
        }
    }
    assert!(n > 100, "住民が少なすぎる: {n}");
    (environment / n, happiness / n)
}

#[test]
fn homes_beside_industry_are_less_happy_and_parks_make_up_for_it() {
    let mut w = town();
    run_days(&mut w, 8);
    let (near, near_happiness) = row(&w, NEAR_Y);
    let (far, far_happiness) = row(&w, FAR_Y);
    assert!(near + 15 <= far, "near {near} far {far}");
    assert!(
        near_happiness < far_happiness,
        "near {near_happiness} far {far_happiness}"
    );
    // 住宅の並びの裏に道路を引いて大きな公園を 2 つ置くと、工業の向かいでも環境がよくなる
    let upkeep = w.finances().expenses();
    road(&mut w, (-60, NEAR_Y - 8), (20, NEAR_Y - 8));
    let roads_only = w.finances().expenses();
    for x in [-45, -20] {
        place(&mut w, ServiceKind::LargePark, (x, NEAR_Y - 9), 2);
    }
    let f = w.finances();
    assert_eq!(
        f.park_upkeep,
        Money(2 * ServiceKind::LargePark.upkeep_per_day().0)
    );
    assert_eq!(f.expenses(), Money(roads_only.0 + f.park_upkeep.0));
    assert!(roads_only.0 > upkeep.0);
    run_days(&mut w, 3);
    let (with_parks, _) = row(&w, NEAR_Y);
    assert!(near + 15 <= with_parks, "before {near} after {with_parks}");
    // 公園を壊すと、緑はすぐになくなる
    let at = TilePos::new(-45, NEAR_Y - 12);
    assert!(w.environment().at(at).green > 50);
    apply(
        &mut w,
        Command::Bulldoze {
            area: TileRect::from_corners(
                TilePos::new(-60, NEAR_Y - 14),
                TilePos::new(20, NEAR_Y - 9),
            ),
        },
    );
    assert_eq!(w.environment().at(at).green, 0);
    assert_eq!(w.finances().park_upkeep, Money(0));
}
