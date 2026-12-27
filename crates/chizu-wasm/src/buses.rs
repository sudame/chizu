//! 路線バスを画面に渡す数の並びに直す。
//!
//! 路線は、バスが通る道を交差点から交差点までの直線に分けて渡す。行きと帰りで同じ道を通るなら、1 つにまとめる。
//! 道は路線か道路が変わったときだけ求め直す。

use std::collections::{BTreeMap, BTreeSet};

use chizu_core::rail::bus::BUS_STOP_COST;
use chizu_core::rail::choice::tile_distance_mm;
use chizu_core::world::BusCall;
use chizu_core::{LineId, StationId, TilePos, World};

use crate::sim::deny_text;
use crate::trains::line_color;

/// バス停 1 つの数の個数。[`network`] と [`stats`] で並びは違う。
pub const NETWORK_STOP: usize = 6;
pub const STATS_STOP: usize = 7;
/// 路線の停留所 1 つの数の個数。
pub const NETWORK_CALL: usize = 6;
/// 路線 1 本の見出しの数の個数。
pub const NETWORK_LINE: usize = 8;
pub const STATS_LINE: usize = 14;

/// 路線の色の番号。はじめの路線どうしが同じ色にならないよう、鉄道の路線の色から 4 つずらす。
pub fn bus_color(line: LineId) -> u32 {
    line_color(line.index % 8 + 4)
}

/// 路線が通る道の、1 つの直線。
#[derive(Clone, Debug)]
pub struct Piece {
    a: TilePos,
    b: TilePos,
    /// ここを通る、止まる所の番号（その停留所から次までの区間）。
    legs: Vec<usize>,
}

/// 路線 1 本が通る道。
#[derive(Clone, Debug)]
pub struct Route {
    line: LineId,
    /// 通る道の直線。はじめに通る順に並べる。
    pieces: Vec<Piece>,
    /// 停留所ごとの、次の停留所までの道の真ん中。往復する路線の終点では `None`。
    middles: Vec<Option<TilePos>>,
}

pub type Routes = Vec<Route>;

/// 道 `path` を半分まで進んだマス。
fn middle(path: &[TilePos]) -> Option<TilePos> {
    let long = |e: &[TilePos]| ((e[1].x - e[0].x) as f64).hypot((e[1].y - e[0].y) as f64);
    let mut left = path.windows(2).map(long).sum::<f64>() / 2.0;
    for e in path.windows(2) {
        let d = long(e);
        if d > 0.0 && left <= d {
            let on = |a: i64, b: i64| a + ((b - a) as f64 * left / d).round() as i64;
            return Some(TilePos::new(on(e[0].x, e[1].x), on(e[0].y, e[1].y)));
        }
        left -= d;
    }
    None
}

/// すべての路線の通る道を求める。
pub fn routes(world: &World) -> Routes {
    let lines = world.rail().bus_lines();
    lines
        .map(|(id, line)| {
            let paths = world.bus_line_paths(id);
            let mut pieces: Vec<Piece> = Vec::new();
            let mut at = BTreeMap::new();
            for (leg, path) in paths.iter().enumerate() {
                for ends in path.windows(2).filter(|e| e[0] != e[1]) {
                    let (a, b) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
                    let k = *at.entry((a, b)).or_insert(pieces.len());
                    if k == pieces.len() {
                        pieces.push(Piece {
                            a,
                            b,
                            legs: Vec::new(),
                        });
                    }
                    pieces[k].legs.push(leg);
                }
            }
            // 止まる所は 2 番目の停留所から数えるので、停留所 i を出る区間は 1 つ前の番号である
            let leaves = |i: usize| (i + paths.len() - 1) % paths.len();
            let last = line.stops.len() - 1;
            let middles = (0..=last)
                .map(|i| (line.looped || i < last).then(|| middle(&paths[leaves(i)]))?)
                .collect();
            Route {
                line: id,
                pieces,
                middles,
            }
        })
        .collect()
}

/// バス停と路線を、`[バス停の数, 路線の数]`、バス停ごとの `[添え字, 世代, バスの停まるマスの x, y, 道路の向きの x, y]`、路線ごとの
/// `[添え字, 世代, 環状か, 決めた台数, 運転間隔（tick。バスがなければ 0）, 1 周の時間（tick）, 停留所の数, 道の直線の数]` と
/// 停留所ごとの `[添え字, 世代, バスの停まるマスの x, y, 次の停留所までの道の真ん中の x, y（次がなければ NaN）]` と直線ごとの `[a の x, y, b の x, y]` で返す。停留所には駅も入る。
pub fn network(world: &World, routes: &Routes) -> Vec<f64> {
    let rail = world.rail();
    let xy = |t: TilePos| [t.x as f64, t.y as f64];
    let mut out = vec![rail.bus_stops().count() as f64, routes.len() as f64];
    for (id, at) in rail.bus_stops() {
        out.extend([f64::from(id.index), f64::from(id.generation)]);
        out.extend(xy(at.tile));
        out.extend([f64::from(at.step.0), f64::from(at.step.1)]);
    }
    for route in routes {
        let (id, pieces) = (route.line, &route.pieces);
        let line = rail.bus_line(id).expect("路線がない");
        let stops = line.stops.iter().zip(&route.middles);
        let spots: Vec<_> = stops
            .filter_map(|(s, mid)| Some((*s, world.bus_spot(*s)?.tile, *mid)))
            .collect();
        out.extend([
            f64::from(id.index),
            f64::from(id.generation),
            f64::from(u8::from(line.looped)),
            f64::from(line.buses),
            line.headway_ticks().unwrap_or(0) as f64,
            line.round_trip_ticks() as f64,
            spots.len() as f64,
            pieces.len() as f64,
        ]);
        for (stop, at, mid) in spots {
            out.extend([f64::from(stop.index), f64::from(stop.generation)]);
            out.extend(xy(at));
            out.extend(mid.map_or([f64::NAN; 2], xy));
        }
        out.extend(pieces.iter().flat_map(|p| [p.a, p.b]).flat_map(xy));
    }
    out
}

/// 同じ 2 本の路線を乗り換えられる所が、このマス数より近くにもう 1 つあれば、歩いて乗り換える組を地図に出さない。
const CHANGE_APART_TILES: i64 = 100;

/// 歩いて乗り換えられる 2 か所と、それぞれのマス。
type Walk = ((StationId, TilePos), (StationId, TilePos));

/// 地図に出す、歩いて乗り換えられるバス停と駅の組を、組ごとに `[a の x, y, b の x, y]` で返す。バス停はバスの停まるマス、
/// 駅は相手に近いほうの出入口のマスである。すべての組は出さず、[`thinned`] で絞る。
pub fn changes(world: &mut World) -> Vec<f64> {
    let Some(planner) = world.rail_planner() else {
        return Vec::new();
    };
    let pairs = planner.change_pairs();
    let lines: Vec<BTreeSet<StationId>> = planner
        .running_lines()
        .map(|l| l.stops.iter().map(|s| s.station).collect())
        .collect();
    let spots = |id: StationId| {
        if id.is_bus() {
            world.bus_spot(id).map(|p| p.tile).into_iter().collect()
        } else {
            world.station_doors(id)
        }
    };
    let walks = pairs
        .into_iter()
        .filter_map(|(a, b)| {
            let (from, to) = (spots(a), spots(b));
            let pairs = from.iter().flat_map(|a| to.iter().map(move |b| [*a, *b]));
            let [from, to] = pairs.min_by_key(|[a, b]| tile_distance_mm(*a, *b))?;
            Some(((a, from), (b, to)))
        })
        .collect();
    let spot = |id| spots(id).first().copied();
    thinned(walks, &lines, spot)
        .into_iter()
        .flat_map(|(a, b)| [a.1, b.1])
        .flat_map(|t| [t.x as f64, t.y as f64])
        .collect()
}

/// 歩いて乗り換えられる組 `walks` のうち、近くにほかの乗り換え方がない路線どうしをつなぐ組だけを、元の順で返す。
///
/// 停留所の多い街ですべての組を出すと、点の網で地図が埋まり、どこで路線がつながるかが読めない。路線の組ごとに、
/// 同じ停留所での乗り換えを先に、歩く組を近い順に見て、[`CHANGE_APART_TILES`] 以内にもう乗り換えられる所があれば外す。
/// `lines` は路線ごとの止まる所、`spot` は停留所か駅のマスである。
fn thinned(
    mut walks: Vec<Walk>,
    lines: &[BTreeSet<StationId>],
    spot: impl Fn(StationId) -> Option<TilePos>,
) -> Vec<Walk> {
    let order: BTreeMap<_, _> = walks
        .iter()
        .enumerate()
        .map(|(i, (a, b))| ((a.0, b.0), i))
        .collect();
    let near = |a: TilePos, b: TilePos| {
        let (dx, dy) = (a.x - b.x, a.y - b.y);
        dx * dx + dy * dy < CHANGE_APART_TILES * CHANGE_APART_TILES
    };
    let on = |id: StationId| (0..lines.len()).filter(move |i| lines[*i].contains(&id));
    // 路線の組ごとの、もう乗り換えられる所
    let mut known: BTreeMap<(usize, usize), Vec<TilePos>> = BTreeMap::new();
    walks.sort_by_key(|(a, b)| (tile_distance_mm(a.1, b.1), a.0, b.0));
    walks.retain(|(a, b)| {
        let mut needed = false;
        for (i, j) in on(a.0).flat_map(|i| on(b.0).map(move |j| (i.min(j), i.max(j)))) {
            if i == j {
                continue;
            }
            let places = known.entry((i, j)).or_insert_with(|| {
                let shared = lines[i].intersection(&lines[j]);
                shared.filter_map(|id| spot(*id)).collect()
            });
            if !places.iter().any(|p| near(*p, a.1)) {
                places.push(a.1);
                needed = true;
            }
        }
        needed
    });
    walks.sort_by_key(|(a, b)| order[&(a.0, b.0)]);
    walks
}

/// 混み具合と乗る人の数を、`[バス停の数, 路線の数]`、バス停ごとの `[添え字, 世代, 待っている人, 乗った人（積み上げ）,
/// 直近 24 時間に乗った人, 降りた人, 直前に乗りきれず人が残ったか（0 か 1）]`、路線ごとの `[添え字, 世代, いちばん混んだバスの
/// 乗車率（‰）, 乗った人（積み上げ）, 待っている人, 乗りきれず人が残った（停留所、向き）の数, バスに乗っている人, 走っているバス,
/// 道の直線の数, 運賃, 自分の運賃を決めているか（0 か 1）, 直近 24 時間の運賃の収入, 1 日の維持費, 直近 24 時間に乗った人]` で返す。最後に、路線ごとに、直線ごとのいまの時間帯のふだんの乗車率（‰）を並べる。
pub fn stats(world: &World, routes: &Routes) -> Vec<f64> {
    let rail = world.rail();
    let rides = rail.ride_tally();
    let mut out = vec![rail.bus_stops().count() as f64, routes.len() as f64];
    for (id, _) in rail.bus_stops() {
        let day = rides.station_last_day(id, world.tick());
        let left = rail.left_behind().iter().any(|(s, _, _)| *s == id);
        out.extend([
            f64::from(id.index),
            f64::from(id.generation),
            rail.waiting_at(id) as f64,
            rides.station_counts.get(&id).map_or(0, |c| c.0) as f64,
            day.0 as f64,
            day.1 as f64,
            f64::from(u8::from(left)),
        ]);
    }
    let mut crowds = Vec::new();
    let finances = rail.line_finances(world.tick());
    for Route { line, pieces, .. } in routes {
        let id = line;
        let id = *id;
        let mine = |(_, l, _): &(StationId, LineId, u8)| *l == id;
        let waiting = rail.queues().filter(|(k, _)| mine(k)).map(|(_, q)| q.len());
        let buses = rail.buses().filter(|(_, b)| b.line == id);
        let aboard = buses.map(|(b, _)| rail.aboard(b).len());
        out.extend([
            f64::from(id.index),
            f64::from(id.generation),
            rail.line_load_permille(id) as f64,
            rides.line_boarded.get(&id).copied().unwrap_or(0) as f64,
            waiting.sum::<usize>() as f64,
            rail.left_behind().iter().filter(|k| mine(k)).count() as f64,
            aboard.sum::<usize>() as f64,
            rail.buses_on(id) as f64,
            pieces.len() as f64,
        ]);
        out.extend(crate::sim::line_money(world, &finances, id));
        let legs = rail.segment_crowds(id, world.tick());
        let load = |k: &usize| legs.get(*k).map_or(0, |c| c.permille);
        crowds.extend(
            pieces
                .iter()
                .map(|p| p.legs.iter().map(load).max().unwrap_or(0) as f64),
        );
    }
    out.extend(crowds);
    out
}

/// マス `at` を指したときに決まる停留所。
pub struct Probe {
    /// 置けない理由の文。置けるなら `None`。
    pub reason: Option<String>,
    /// 停留所のマス。置けないときは指したマス。
    pub at: TilePos,
    /// 既にある停留所か駅か。
    pub existing: bool,
    /// 新しく置く費用。
    pub cost: i64,
}

/// `moving` は、そこへ動かしている停留所である。
pub fn probe(world: &World, at: TilePos, moving: Option<StationId>) -> Probe {
    let found = |at, existing, cost| Probe {
        reason: None,
        at,
        existing,
        cost,
    };
    match world.bus_call_moving(at, moving) {
        Ok(BusCall::New(p)) => found(p.tile, false, BUS_STOP_COST.0),
        Ok(BusCall::Existing(id)) => {
            let spot = world.bus_spot(id).map_or(at, |p| p.tile);
            found(spot, true, 0)
        }
        Err(reason) => Probe {
            reason: Some(deny_text(reason).to_string()),
            ..found(at, false, 0)
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::Sim;
    use chizu_core::{Command, RoadKind};

    fn at(x: i64, y: i64) -> TilePos {
        TilePos::new(x, y)
    }

    fn submit(sim: &mut Sim, c: Command) {
        sim.submit(c).unwrap();
        let r = sim.take_reports().pop().unwrap();
        assert_eq!(r.outcome, chizu_core::ApplyOutcome::Applied, "{:?}", r.note);
    }

    /// 歩く組を、近くにほかの乗り換え方がない路線どうしにだけ残す。
    #[test]
    fn walks_are_kept_only_where_lines_have_no_other_change_nearby() {
        let id = |index| StationId {
            index,
            generation: 0,
        };
        // 0〜2 は北の路線、10〜12 は 10 マス南の路線の停留所。20 は両方が停まれる所
        let spot = |s: StationId| {
            Some(match s.index {
                i @ 0..=2 => at(i64::from(i) * 60, 0),
                i @ 10..=12 => at(i64::from(i - 10) * 60 + i64::from(i - 10), 10),
                _ => at(0, 40),
            })
        };
        let walk = |a, b| ((id(a), spot(id(a)).unwrap()), (id(b), spot(id(b)).unwrap()));
        let all = vec![walk(0, 10), walk(1, 11), walk(2, 12)];
        let kept = |lines: &[&[u32]]| {
            let lines: Vec<_> = lines
                .iter()
                .map(|l| l.iter().map(|i| id(*i)).collect())
                .collect();
            let walks = thinned(all.clone(), &lines, spot).into_iter();
            walks.map(|(a, _)| a.0.index).collect::<Vec<_>>()
        };
        // いちばん近い組と、そこから遠い組を残し、あいだの組は外す
        assert_eq!(kept(&[&[0, 1, 2], &[10, 11, 12]]), [0, 2]);
        // 同じ停留所で乗り換えられる所の近くでは出さず、遠い所では出す
        assert_eq!(kept(&[&[20, 0, 1, 2], &[20, 10, 11, 12]]), [2]);
        // 間の停留所にだけ別の路線も停まれば、その路線へ乗り換える組を残す
        assert_eq!(kept(&[&[0, 1, 2], &[10, 11, 12], &[11]]), [0, 1, 2]);
        // 同じ路線の停留所どうしは出さない
        assert_eq!(kept(&[&[0, 1, 2, 10, 11, 12]]), [0u32; 0]);
    }

    /// 曲がり角のある道に、往復の路線を引いた街。
    fn town() -> Sim {
        let mut sim = Sim::new(1);
        for (from, to) in [(at(0, 0), at(40, 0)), (at(40, 0), at(40, 30))] {
            let kind = RoadKind::Small;
            submit(&mut sim, Command::BuildRoad { from, to, kind });
        }
        let (from, to) = (at(8, 0), at(40, 24));
        submit(&mut sim, Command::CreateBusLine { from, to });
        sim
    }

    /// 停留所に寄るバスは、進む向きの左へハンドルを切ってから道路に沿って止まり、前を向いたまま横へ滑らない。
    #[test]
    fn a_bus_steers_toward_the_curb_and_stops_straight() {
        use crate::movers::{Before, KIND_BUS, Memory, visible_movers};
        let mut w = chizu_core::World::new(1);
        let (from, to) = (at(0, 0), at(40, 0));
        let kind = RoadKind::Small;
        w.apply_recorded(0, &Command::BuildRoad { from, to, kind });
        let (from, to) = (at(8, 0), at(32, 0));
        w.apply_recorded(1, &Command::CreateBusLine { from, to });
        let view = chizu_core::TileRect {
            min: at(0, -8),
            max: at(40, 8),
        };
        let (mut memory, mut out) = (Memory::default(), Vec::new());
        // 東へ走るあいだの、tick ごとの x、左へのずれ、左へ向けた角度（度）。
        let mut seen: Vec<(f64, f64, f64)> = Vec::new();
        for _ in 0..60 {
            w.step();
            let before = Before {
                out: &[],
                base: Default::default(),
            };
            visible_movers(&w, view, &mut out, &mut memory, before);
            let Some(bus) = out.iter().find(|m| m.kind >= KIND_BUS) else {
                continue;
            };
            let turned = -f64::from(bus.heading as i16) * 360.0 / 65_536.0;
            if !seen.is_empty() && turned < -2.0 {
                // 折り返し始めた。
                break;
            }
            if turned.abs() < 45.0 && bus.x > 15.0 {
                seen.push((f64::from(bus.x), -f64::from(bus.y), turned));
            }
        }
        let steered = seen.iter().map(|s| s.2).fold(0.0, f64::max);
        assert!((5.0..15.0).contains(&steered), "{steered}: {seen:?}");
        for p in seen.windows(2) {
            let (dx, dy) = (p[1].0 - p[0].0, p[1].1 - p[0].1);
            assert!(dx > -1e-3 && dy > -1e-3, "後ろか右へ動いた：{p:?}");
            if dy > 0.01 {
                assert!(p[0].2.max(p[1].2) > 2.0, "横へ滑った：{p:?}");
            }
        }
        let rest = seen.last().unwrap();
        assert_eq!(seen[seen.len() - 2], *rest, "止まっていない");
        assert!(rest.2.abs() < 0.1, "斜めに止まった：{rest:?}");
    }

    /// 終点で反対の向きへ出るバスは、どの幅の道路でも、斜めの道路でも、向きが一瞬で入れ替わらない。
    #[test]
    fn a_bus_turns_back_step_by_step_on_every_road() {
        use crate::movers::{Before, KIND_BUS, Memory, visible_movers};
        for kind in [RoadKind::Small, RoadKind::Medium, RoadKind::Large] {
            for slope in [0, 1] {
                let mut w = chizu_core::World::new(1);
                let (from, to) = (at(0, 0), at(40, 40 * slope));
                w.apply_recorded(0, &Command::BuildRoad { from, to, kind });
                let (from, to) = (at(8, 8 * slope), at(32, 32 * slope));
                w.apply_recorded(1, &Command::CreateBusLine { from, to });
                let view = chizu_core::TileRect {
                    min: at(0, -8),
                    max: at(48, 48),
                };
                let (mut memory, mut out) = (Memory::default(), Vec::new());
                let mut last = std::collections::BTreeMap::new();
                let (mut total, mut buses) = (0, 0);
                for _ in 0..120 {
                    w.step();
                    let before = Before {
                        out: &[],
                        base: Default::default(),
                    };
                    visible_movers(&w, view, &mut out, &mut memory, before);
                    for m in out.iter().filter(|m| m.kind >= KIND_BUS) {
                        buses += 1;
                        if let Some(h) = last.insert(m.id, m.heading) {
                            let turn = i32::from(m.heading.wrapping_sub(h) as i16).abs();
                            assert!(turn < 20_000, "{kind:?} {slope}: {h} → {}", m.heading);
                            total += turn;
                        }
                    }
                }
                assert!(
                    buses > 0 && total > 32_000,
                    "折り返していない：{kind:?} {slope}"
                );
            }
        }
    }

    #[test]
    fn the_way_there_and_back_is_one_set_of_lines() {
        let sim = town();
        let v = sim.bus_network();
        assert_eq!(v[..2], [2.0, 1.0]);
        let line = &v[2 + 2 * NETWORK_STOP..];
        // 台数、停留所の数、角までと角からの 2 本の直線。
        assert_eq!((line[3], line[6], line[7]), (2.0, 2.0, 2.0));
        assert_eq!(line.len(), NETWORK_LINE + 2 * NETWORK_CALL + 2 * 4);
        // 曲がり角までが 32 マス、角からが 24 マスなので、真ん中は角の手前にある。
        let calls = &line[NETWORK_LINE..];
        assert_eq!(calls[2..6], [8.0, 0.0, 36.0, 0.0]);
        assert_eq!(calls[8..10], [40.0, 24.0]);
        assert!(calls[10].is_nan());
        let xs = &line[NETWORK_LINE + 2 * NETWORK_CALL..];
        assert_eq!(xs, [40.0, 0.0, 40.0, 24.0, 8.0, 0.0, 40.0, 0.0]);
        let s = sim.bus_stats();
        assert_eq!(s.len(), 2 + 2 * STATS_STOP + STATS_LINE + 2);
    }

    /// 別の路線の停留所が近くにできると、歩いて乗り換えられる組を出す。
    #[test]
    fn stops_of_another_line_nearby_can_be_changed_to() {
        let mut sim = town();
        assert!(sim.change_walks().is_empty());
        let (from, to) = (at(20, 0), at(40, 12));
        submit(&mut sim, Command::CreateBusLine { from, to });
        // もう一方の端（(40, 24) と (40, 12)）も歩けるが、近くで同じ 2 本を乗り換えられるので出さない。
        assert_eq!(sim.change_walks(), [8.0, 0.0, 20.0, 0.0]);
        // バスを 1 台も走らせない路線には乗り換えられない。
        let line = sim.world().rail().bus_lines().last().unwrap().0;
        submit(&mut sim, Command::SetLineTrains { line, trains: 0 });
        assert!(sim.change_walks().is_empty());
    }

    #[test]
    fn a_probe_tells_where_the_stop_goes() {
        let sim = town();
        let new = sim.bus_probe(at(24, 0), None);
        assert_eq!((new.at, new.existing), (at(24, 0), false));
        assert!(new.reason.is_none() && new.cost > 0);
        let old = sim.bus_probe(at(10, 0), None);
        assert_eq!((old.at, old.existing, old.cost), (at(8, 0), true, 0));
        assert!(sim.bus_probe(at(20, 9), None).reason.is_some());
        // 動かしているバス停の近くへは、少しだけずらせる。
        let own = sim.world().rail().bus_stops().next().unwrap().0;
        let near = sim.bus_probe(at(10, 0), Some(own));
        assert_eq!((near.at, near.existing), (at(10, 0), false));
    }

    /// 道路を引くと、路線の通る道も求め直す。
    #[test]
    fn a_shortcut_changes_the_drawn_route() {
        let mut sim = town();
        let before = sim.rail_revision();
        let kind = RoadKind::Large;
        let (from, to) = (at(12, 0), at(40, 28));
        submit(&mut sim, Command::BuildRoad { from, to, kind });
        assert!(sim.rail_revision() > before);
        assert!(sim.bus_network().contains(&28.0));
    }

    /// 道路を引いて路線がなくなったら、控えていた道も捨てる。
    #[test]
    fn a_road_that_ends_the_last_line_clears_the_drawing() {
        let mut sim = Sim::new(1);
        let kind = RoadKind::Small;
        let road = |a: (i64, i64), b: (i64, i64)| Command::BuildRoad {
            from: at(a.0, a.1),
            to: at(b.0, b.1),
            kind,
        };
        submit(&mut sim, road((0, 5), (60, 5)));
        let (from, to) = (at(8, 5), at(30, 5));
        submit(&mut sim, Command::CreateBusLine { from, to });
        assert_eq!(sim.bus_network()[1], 1.0);
        let before = sim.rail_revision();
        for x in [26, 30, 34] {
            submit(&mut sim, road((x, 5), (x, 14)));
        }
        assert!(sim.rail_revision() > before);
        assert_eq!(sim.bus_network()[..2], [0.0, 0.0]);
    }
}
