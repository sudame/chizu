//! 最高速で使う一括の計算を、街ごと回して確かめる。
//!
//! 細かい計算との数字のずれ（設計 8.2）と、速度の切り替え、保存と読み込み、道路の変更をまたいでも
//! 決定論が保たれることを見る。

use std::collections::BTreeMap;

use chizu_core::{
    ApplyOutcome, Command, LaneMode, LinkId, RoadKind, ServiceKind, SimSpeed, TICKS_PER_DAY,
    TilePos, TileRect, World,
};
use chizu_scenario::small_grid_city;

/// 経路の遅れと交通量をまとめる 1 時間の tick 数。
const HOUR: u64 = TICKS_PER_DAY / 24;

fn set_speed(w: &mut World, speed: SimSpeed) {
    w.apply(&Command::SetSimSpeed { speed });
}

fn run(w: &mut World, ticks: u64) {
    for _ in 0..ticks {
        w.step();
    }
}

/// 3 日目の数字。
struct Day {
    commute: u64,
    travel: u64,
    arrived: u64,
    income: i64,
    links: BTreeMap<LinkId, u64>,
}

fn third_day(mut w: World, speed: SimSpeed) -> Day {
    set_speed(&mut w, speed);
    run(&mut w, 2 * TICKS_PER_DAY);
    let mut links = BTreeMap::new();
    for _ in 0..24 {
        // 時間帯の終わりに読むと、その時間帯に抜けた台数がそろっている。
        run(&mut w, HOUR);
        for (link, n) in w.trips().link_volumes() {
            *links.entry(link).or_default() += u64::from(n);
        }
    }
    let day = w.traffic().yesterday.expect("1 日が終わっていない");
    Day {
        commute: w.commute_times().median_seconds.expect("通勤がない"),
        travel: day.travel_ticks / day.arrived,
        arrived: day.arrived,
        income: w.finances().income().0,
        links,
    }
}

/// 中速。
fn middle() -> SimSpeed {
    SimSpeed::new(48).unwrap()
}

/// 混む 50 本のリンクの交通量の和。リンクは 2 つの計算の和で選ぶ。片方だけで選ぶと、その計算でたまたま
/// 多かったリンクに寄り、もう片方がいつも少なく出る。
fn busiest_volumes(fine: &Day, day: &Day) -> [u64; 2] {
    let both = |l: &LinkId| [fine, day].map(|d| d.links.get(l).copied().unwrap_or(0));
    let mut busiest: Vec<LinkId> = fine.links.keys().chain(day.links.keys()).copied().collect();
    busiest.sort_unstable();
    busiest.dedup();
    busiest.sort_by_key(|l| (std::cmp::Reverse(both(l).iter().sum::<u64>()), *l));
    busiest[..50]
        .iter()
        .map(both)
        .fold([0; 2], |a, b| [a[0] + b[0], a[1] + b[1]])
}

/// 街が育つ 3 日間を、3 つの計算でそれぞれ回し、3 日目の数字を細かい計算と比べる。
///
/// 混むリンクの交通量は、街の形が少し違うだけで 1 割ほど揺れる。学校の場所だけが違う 2 つの街の和で比べる。
#[test]
fn the_coarse_calculations_stay_close_to_the_fine_one() {
    // 医療や教育がないと育ちが鈍り、街が小さくなって揺れが大きく出る。街のまんなかの街区に病院を、
    // その東か西に学校を置く。
    let cities = [5, -19].map(|school_x| {
        let mut city = small_grid_city(4);
        for (kind, x) in [
            (ServiceKind::Hospital, -7),
            (ServiceKind::LargeSchool, school_x),
        ] {
            let placed = city.apply(&Command::PlaceBuilding {
                kind,
                at: TilePos::new(x, -7),
                rotation: 0,
            });
            assert_eq!(placed, ApplyOutcome::Applied);
        }
        city
    });
    let days = std::thread::scope(|s| {
        cities
            .map(|city| {
                [SimSpeed::NORMAL, middle(), SimSpeed::MAX].map(|speed| {
                    let city = city.clone();
                    s.spawn(move || third_day(city, speed))
                })
            })
            .map(|runs| runs.map(|r| r.join().unwrap()))
    });
    for (name, k) in [("区間", 1), ("一括", 2)] {
        let sum = |f: fn(&Day) -> u64| [0, k].map(|i| days.iter().map(|d| f(&d[i])).sum::<u64>());
        let volumes = days
            .iter()
            .map(|d| busiest_volumes(&d[0], &d[k]))
            .fold([0; 2], |a, b| [a[0] + b[0], a[1] + b[1]]);
        for (what, [a, b]) in [
            ("通勤の時間の中央値", sum(|d| d.commute)),
            ("移動の時間の平均", sum(|d| d.travel)),
            ("移動の数", sum(|d| d.arrived)),
            ("税収", sum(|d| d.income.unsigned_abs())),
            ("混む 50 本のリンクの交通量", volumes),
        ] {
            assert!(a > 0, "{what} が 0 である");
            assert!(
                a.abs_diff(b) * 10 <= a,
                "{what} のずれが 1 割を超えた: 細かい {a}、{name} {b}"
            );
        }
    }
}

/// 動いている人と車の通る道路を、分け、広げ、消す。
fn edit_roads(w: &mut World, k: i64) {
    let tile = TilePos::new;
    let small = RoadKind::Small;
    // 街区の真ん中を空けて、向かい合う 2 本の道路のあいだに引くと、どちらの道路も途中で分かれる。
    for row in -4..4 {
        let (x, y) = (4 + 12 * k, 10 + 12 * row);
        let area = TileRect::from_corners(tile(x + 1, y), tile(x + 11, y));
        w.apply(&Command::Bulldoze { area });
        let (from, to) = (tile(x, y), tile(x + 12, y));
        let built = w.apply(&Command::BuildRoad {
            from,
            to,
            kind: small,
        });
        assert_eq!(built, ApplyOutcome::Applied, "{from:?} から道路が引けない");
    }
    let (from, to) = (tile(-44, 4 + 12 * k), tile(40, 4 + 12 * k));
    let kind = RoadKind::Medium;
    w.apply(&Command::UpgradeRoad { from, to, kind });
    let area = TileRect::from_corners(tile(-20 - 12 * k, -44), tile(-18 - 12 * k, 40));
    w.apply(&Command::Bulldoze { area });
}

/// 速度を行き来し、道路を変えながら回す。`saves` なら、途中で書き出して読み戻す。
/// 決まった時点の状態ハッシュを返す。
fn switching(saves: bool) -> Vec<u64> {
    let mut w = small_grid_city(4);
    let mut hashes = Vec::new();
    set_speed(&mut w, SimSpeed::MAX);
    run(&mut w, TICKS_PER_DAY + 7 * HOUR);
    for (k, speed) in (0..).zip([
        middle(),
        SimSpeed::NORMAL,
        middle(),
        SimSpeed::MAX,
        SimSpeed::NORMAL,
    ]) {
        // 時間帯の途中で切り替える。
        set_speed(&mut w, speed);
        run(&mut w, 40);
        assert!(w.trips().len() > 50, "移動の途中の人が少ない");
        for edits in [true, false] {
            if edits {
                edit_roads(&mut w, k);
            }
            if saves {
                w = World::from_snapshot(&w.to_snapshot()).expect("読み戻せない");
            }
            run(&mut w, HOUR / 2);
            hashes.push(w.state_hash());
        }
    }
    hashes
}

#[test]
fn switching_the_speed_is_deterministic_across_threads_and_saves() {
    let on = |threads, saves| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| switching(saves))
    };
    let once = on(1, false);
    assert_eq!(once, on(4, false), "スレッドの数で変わる");
    assert_eq!(once, on(2, true), "読み戻すと変わる");
}

/// 一括の計算から細かい計算に戻しても、途中の移動が消えず、車が行き先に着き続ける。
#[test]
fn trips_survive_going_back_to_the_fine_calculation() {
    let mut w = small_grid_city(4);
    set_speed(&mut w, SimSpeed::MAX);
    run(&mut w, TICKS_PER_DAY + 8 * HOUR);
    let before = w.trips().len();
    let moving: Vec<_> = w.trips().iter().map(|(id, _)| id).collect();
    assert!(before > 50, "移動の途中の人が少ない: {before}");
    set_speed(&mut w, SimSpeed::NORMAL);
    w.step();
    let left = |w: &World, mode: Option<LaneMode>| {
        let trips = moving.iter().filter_map(|id| w.trips().get(*id));
        trips.filter(|t| mode.is_none_or(|m| t.mode() == m)).count()
    };
    let kept = left(&w, None);
    assert!(
        kept * 10 >= before * 9,
        "{before} 件のうち {kept} 件しか残らない"
    );
    run(&mut w, 6 * HOUR);
    let cars = left(&w, Some(LaneMode::Car));
    assert_eq!(cars, 0, "着かない車がいる");
    // 街の端から端まで何時間も歩く人がいるので、歩く人が着くまでは長く待つ。
    run(&mut w, 4 * HOUR);
    let still = left(&w, None);
    assert!(
        still * 200 <= before,
        "{before} 件のうち {still} 件が着かない"
    );
}
