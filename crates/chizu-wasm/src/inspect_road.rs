//! 押された道路の、時間帯ごとの交通量と、いま通る人と車の手段、行き先、道筋。検査の欄の絵と、地図に重ねる線に使う。
//!
//! 数えるのは中核の [`World::road_use`] で、ここでは画面に渡す数に並べる。

use chizu_core::{Heading, Line, NodeId, RoadEnd, RoadUse, SegmentId, SegmentKind, TilePos, World};

use crate::inspect_detail::{LINK, MAX_LINKS, Role, center, spread};
use crate::sim::flow_code;

/// 地図に描く道筋の区間の数の上限。通る数の多い区間から残す。
pub const MAX_PATHS: usize = 400;
/// [`encode`] の見出しの数の個数。
pub const HEADER: usize = 78;
/// 道筋の区間 1 つの数の個数。
pub const PATH: usize = 6;

/// 行き先の建物が分からないときに、区画の代わりに送る番号。[`chizu_core::Zone`] の値と重ならない。
const ROADSIDE: u8 = 255;

/// マスの中心。
fn middle(t: TilePos) -> [f64; 2] {
    [t.x as f64 + 0.5, t.y as f64 + 0.5]
}

fn ends_of(line: Line) -> [f64; 4] {
    let ([ax, ay], [bx, by]) = (middle(line.start), middle(line.end()));
    [ax, ay, bx, by]
}

/// 画面に渡す数の並び。区間がなければ空。
///
/// 見出し（[`HEADER`] 個）：`[区間のマスを囲む長方形の min の x, y, max の x, y（max のマスの右下の角）, 区間の両端の x, y, x, y,
/// いまの時間帯, 時間帯ごとの、直近 24 時間の車の台数 × 24, 混んでいるほうの向きの、流せる台数に対する割合（千分率）× 24,
/// 歩く人, 駅へ行き来する人, 車, トラック, 宅配の車の数, 送る道筋の数, 送る行き先の数, 削る前の行き先の数,
/// 区間と道筋と行き先をすべて囲む長方形の min の x, y, max の x, y, 区間を含むまっすぐな通りの両端の x, y, x, y（区間の両端と同じ向き）,
/// 区間の車の通る向き（[`flow_code`]）, 区間を変えられる向き（[`choices`]）, 通りの向き（区間ごとに違えば [`MIXED`]）, 通りを変えられる向き]`。
/// 街の外へ延びる長い高速道路は、囲む長方形に街の側の端だけを入れる。続いて道筋ごとに `[両端の x, y, x, y, この区間に着くまでに通る数, 抜けてから通る数]`（[`PATH`] 個）、
/// 行き先ごとに `[x, y, 区画（街の外は 0、建物が分からなければ 255）, 役割, 数]`（[`LINK`] 個）が並ぶ。
pub fn encode(world: &World, id: SegmentId, ways: &Ways) -> Vec<f64> {
    let net = world.network();
    let (Some(line), Some(found)) = (net.segment_line(id), world.road_use(id)) else {
        return Vec::new();
    };
    let own = ends_of(line);
    let area = [
        own[0].min(own[2]) - 0.5,
        own[1].min(own[3]) - 0.5,
        own[0].max(own[2]) + 0.5,
        own[1].max(own[3]) + 0.5,
    ];
    let hour = world.tick().0 % chizu_core::TICKS_PER_DAY / (chizu_core::TICKS_PER_DAY / 24);
    let mut out = Vec::from(area);
    out.extend(own);
    out.push(hour as f64);
    out.extend(found.hours.cars.map(|n| n as f64));
    out.extend(found.hours.busy.map(|n| n as f64));
    out.extend(found.movers.map(|n| n as f64));

    let (paths, path_bounds) = paths(world, &found);
    let ends = ends(world, &found);
    let mut bounds = town_end(world, id).map_or(area, |[x, y]| [x, y, x, y]);
    for at in path_bounds
        .into_iter()
        .chain(ends.iter().map(|e| [e[0], e[1]]))
    {
        bounds = spread(bounds, at);
    }
    let shown = &ends[..ends.len().min(MAX_LINKS)];
    out.extend([paths.len() as f64, shown.len() as f64, ends.len() as f64]);
    out.extend(bounds);
    out.extend(ways);
    debug_assert_eq!(out.len(), HEADER);
    out.extend(paths.iter().flatten());
    out.extend(shown.iter().flatten());
    out
}

/// 見出しの終わりの、通りの両端と、区間と通りの向き。
pub type Ways = [f64; 8];

/// 区間 `id` の [`Ways`]。道路網だけで決まる。変えられる向きは網の全体をたどって調べるので、大きい街では重い。
/// 欄を開いているあいだ何度も求めないよう、呼ぶ側は網が変わるまで控えておく。区間がなければ 0 が並ぶ。
pub fn ways(world: &World, id: SegmentId) -> Ways {
    let net = world.network();
    let Some(line) = net.segment_line(id) else {
        return Ways::default();
    };
    let (street, flow) = street(world, id);
    let own = choices(world, &line);
    let whole = if street == line {
        own
    } else {
        choices(world, &street)
    };
    let [ax, ay, bx, by] = ends_of(street);
    let now = f64::from(flow_code(net.one_way(id)));
    [ax, ay, bx, by, now, own, flow, whole]
}

/// 通りの区間ごとに、車の通る向きが違う。
pub const MIXED: f64 = 2.0;

/// `line` の道路を変えられる向きのビット。1 は始まりから終わりへの一方通行、2 は逆向きの一方通行、4 は両方の向きである。
/// もうその向きになっているものと、車が出られない所ができるものは立てない。
fn choices(world: &World, line: &Line) -> f64 {
    let back = Line::straight(line.end(), line.start).expect("直線を逆にたどれない");
    let can = |line: &Line, on| world.check_one_way(line, on).is_ok();
    let bits = [can(line, true), can(&back, true), can(line, false)];
    bits.iter()
        .zip([1.0, 2.0, 4.0])
        .map(|(ok, bit)| if *ok { bit } else { 0.0 })
        .sum()
}

/// 区間 `id` から両側へ、曲がらずに続く道路の端まで延ばした直線と、その車の通る向き。高速道路には延ばさない。
fn street(world: &World, id: SegmentId) -> (Line, f64) {
    let net = world.network();
    let line = net.segment_line(id).expect("区間がない");
    let s = net.segment(id).expect("区間がない");
    let mut flows = vec![flow_code(net.one_way(id))];
    if s.kind == SegmentKind::Highway {
        return (line, 0.0);
    }
    // ノードから `ahead` の向きへまっすぐ続く区間を端までたどり、最後のノードのマスを返す
    let mut walk = |mut node: NodeId, ahead: (i64, i64)| {
        let ahead = Heading::of_step(ahead).expect("8 方向の直線でない");
        while let Some(next) = net.arm_segment(node, ahead) {
            let row = net.segment(next).expect("腕の区間がない");
            if row.kind == SegmentKind::Highway {
                break;
            }
            // 通りの向きにそろえて比べる
            let same = net.segment_line(next).is_some_and(|l| l.step == line.step);
            flows.push(flow_code(net.one_way(next)) * if same { 1 } else { -1 });
            node = if row.a == node { row.b } else { row.a };
        }
        net.node(node).expect("端のノードがない").tile()
    };
    let (dx, dy) = line.step;
    let (a, b) = (walk(s.a, (-dx, -dy)), walk(s.b, (dx, dy)));
    // 道路のコマンドで指せる長さを超える通りは、押した区間だけにする
    let Ok(whole) = Line::between(a, b) else {
        return (line, f64::from(flows[0]));
    };
    let uniform = flows.iter().all(|f| *f == flows[0]);
    let flow = if uniform { f64::from(flows[0]) } else { MIXED };
    (whole, flow)
}

/// 高速道路の、街の側の端。ほかの道路では `None`。
fn town_end(world: &World, id: SegmentId) -> Option<[f64; 2]> {
    let net = world.network();
    let s = net.segment(id).filter(|s| s.kind == SegmentKind::Highway)?;
    let ends = [s.a, s.b].into_iter().filter_map(|n| net.node(n));
    let inner = ends.into_iter().find(|n| !n.outside)?;
    Some(middle(inner.tile()))
}

/// 道筋の区間と、高速道路を除いた区間すべての両端。
fn paths(world: &World, found: &RoadUse) -> (Vec<[f64; PATH]>, Vec<[f64; 2]>) {
    let net = world.network();
    let mut paths = Vec::new();
    let mut around = Vec::new();
    for (segment, flow) in &found.flows {
        let Some(line) = net.segment_line(*segment) else {
            continue;
        };
        let [ax, ay, bx, by] = ends_of(line);
        if net.segment(*segment).map(|s| s.kind) != Some(SegmentKind::Highway) {
            around.extend([[ax, ay], [bx, by]]);
        }
        paths.push([ax, ay, bx, by, flow.coming as f64, flow.onward as f64]);
    }
    paths.sort_by(|a, b| (b[4] + b[5]).total_cmp(&(a[4] + a[5])));
    paths.truncate(MAX_PATHS);
    (paths, around)
}

/// 行き先。数の多い順に並べる。
fn ends(world: &World, found: &RoadUse) -> Vec<[f64; LINK]> {
    let mut ends: Vec<[f64; LINK]> = found
        .ends
        .iter()
        .filter_map(|(end, n)| {
            let ([x, y], zone) = match *end {
                RoadEnd::Building(b) => {
                    let b = world.buildings().get(b)?;
                    (center(b.area), b.zone as u8)
                }
                RoadEnd::Outside(t) => (middle(t), 0),
                RoadEnd::Delivery(t) => (middle(t), chizu_core::Zone::Residential as u8),
                RoadEnd::Roadside(t) => (middle(t), ROADSIDE),
            };
            Some([
                x,
                y,
                f64::from(zone),
                f64::from(Role::Travel as u8),
                *n as f64,
            ])
        })
        .collect();
    ends.sort_by(|a, b| b[4].total_cmp(&a[4]));
    ends
}

/// マス `at` を通る区間のうち、直近 24 時間に通った車がいちばん多いもの。道路でなければ `None`。
pub fn road_at(world: &World, at: TilePos) -> Option<SegmentId> {
    let cars = |id: &SegmentId| {
        world
            .road_hours(*id)
            .map_or(0, |h| h.cars.iter().sum::<u64>())
    };
    let through = world.network().segments_through(at);
    through
        .into_iter()
        .max_by_key(|id| (cars(id), std::cmp::Reverse(*id)))
}

/// 両端のマスが `a` と `b` の区間。どちらを始まりとしてもよい。種類や向きを変えて作り直された区間を、また見つけるのに使う。
/// なければ、`a` と `b` の真ん中のマスを通る区間を返す。
pub fn road_between(world: &World, a: TilePos, b: TilePos) -> Option<SegmentId> {
    let net = world.network();
    let same = |id: &SegmentId| {
        net.segment_line(*id).is_some_and(|l| {
            let ends = (l.start, l.end());
            ends == (a, b) || ends == (b, a)
        })
    };
    let middle = TilePos::new((a.x + b.x).div_euclid(2), (a.y + b.y).div_euclid(2));
    let found = net.segments_through(a).into_iter().find(same);
    found.or_else(|| road_at(world, middle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspect::tests::town;
    use crate::sim::Sim;
    use chizu_core::{Command, RoadKind};

    /// いま通る主体がいちばん多い区間。
    fn busiest(world: &World) -> (SegmentId, RoadUse) {
        world
            .network()
            .segments()
            .filter_map(|(id, _)| Some((id, world.road_use(id)?)))
            .max_by_key(|(_, u)| u.movers.iter().sum::<u64>())
            .expect("道路がない")
    }

    #[test]
    fn everyone_who_passes_has_a_destination_and_the_numbers_line_up() {
        let mut sim = town(true);
        // 2 人以上が同じ道を通る時刻まで進める
        let passes = |sim: &Sim| busiest(sim.world()).1.movers.iter().sum::<u64>() > 1;
        for _ in 0..720 {
            if passes(&sim) {
                break;
            }
            sim.advance(10);
        }
        let world = sim.world();
        let (id, found) = busiest(world);
        let passing: u64 = found.movers.iter().sum();
        assert!(passing > 1, "道路を通る人がいない");
        assert_eq!(found.ends.values().sum::<u64>(), passing);
        assert!(
            found.ends.keys().any(|e| matches!(e, RoadEnd::Building(_))),
            "行き先の建物が分からない: {:?}",
            found.ends
        );
        assert!(!found.flows.contains_key(&id));

        let v = encode(world, id, &ways(world, id));
        let (paths, ends) = (v[63] as usize, v[64] as usize);
        assert_eq!(v.len(), HEADER + paths * PATH + ends * LINK);
        assert_eq!(v[8], (world.tick().0 / 300 % 24) as f64);
        assert_eq!(v[57..63].iter().sum::<f64>(), passing as f64);
        // 囲む長方形に、行き先がすべて入る
        for e in v[HEADER + paths * PATH..].chunks(LINK) {
            assert!(v[66] <= e[0] && e[0] <= v[68] && v[67] <= e[1] && e[1] <= v[69]);
        }
    }

    #[test]
    fn a_road_tells_its_street_and_the_ways_it_can_turn() {
        let t = TilePos::new;
        let mut sim = Sim::new(0);
        // 2 本の縦の道でつないだ、上下 2 本の通り。下の通りの先は行き止まりになる
        for (from, to) in [
            (t(10, 10), t(30, 10)),
            (t(10, 20), t(40, 20)),
            (t(10, 10), t(10, 20)),
            (t(30, 10), t(30, 20)),
            (t(20, 10), t(20, 20)),
        ] {
            sim.submit(Command::BuildRoad {
                from,
                to,
                kind: RoadKind::Small,
            })
            .unwrap();
        }
        let seen = |sim: &Sim, x, y| {
            let world = sim.world();
            let id = road_at(world, t(x, y)).expect("道路がない");
            let v = encode(world, id, &ways(world, id));
            <[f64; 8]>::try_from(&v[70..HEADER]).unwrap()
        };
        // 上の通りは区間も通りも、どちらへも一方通行にできる
        let top = seen(&sim, 15, 10);
        assert_eq!(top, [10.5, 10.5, 30.5, 10.5, 0.0, 3.0, 0.0, 3.0]);
        // 下の通りは行き止まりまで続くので、通りごとでは変えられない
        let bottom = seen(&sim, 15, 20);
        assert_eq!(bottom, [10.5, 20.5, 40.5, 20.5, 0.0, 3.0, 0.0, 0.0]);
        sim.submit(Command::SetOneWay {
            from: t(20, 10),
            to: t(10, 10),
            on: true,
        })
        .unwrap();
        // 変えた区間は、逆向きと両方の向きを選べ、通りは向きが混ざる
        let top = seen(&sim, 15, 10);
        assert_eq!(top[4..], [-1.0, 5.0, MIXED, 7.0]);
        assert_eq!(seen(&sim, 25, 10)[4..], [0.0, 3.0, MIXED, 7.0]);
    }

    #[test]
    fn a_road_one_tile_long_is_found_again_after_it_changes() {
        let t = TilePos::new;
        let mut sim = Sim::new(0);
        // 隣り合う 2 本の縦の道が、長さ 1 マスの区間を作る。通る区間が多い側のマスだけでは、どれか決まらない
        for (from, to) in [
            (t(10, 10), t(31, 10)),
            (t(10, 20), t(31, 20)),
            (t(10, 10), t(10, 20)),
            (t(20, 10), t(20, 20)),
            (t(21, 10), t(21, 20)),
            (t(31, 10), t(31, 20)),
        ] {
            sim.submit(Command::BuildRoad {
                from,
                to,
                kind: RoadKind::Small,
            })
            .unwrap();
        }
        let (a, b) = (t(20, 10), t(21, 10));
        let short = road_between(sim.world(), a, b).expect("区間がない");
        sim.submit(Command::SetOneWay {
            from: b,
            to: a,
            on: true,
        })
        .unwrap();
        let world = sim.world();
        assert!(world.network().segment_line(short).is_none());
        for (a, b) in [(a, b), (b, a)] {
            let again = road_between(world, a, b).expect("区間がない");
            let line = world.network().segment_line(again).unwrap();
            assert_eq!((line.start, line.end()), (t(20, 10), t(21, 10)));
            assert!(world.network().one_way(again).is_some());
        }
        // その両端の区間がなければ、真ん中を通る道路にする
        let near = road_between(world, t(12, 10), t(16, 10));
        assert_eq!(near, road_at(world, t(14, 10)));
        assert!(near.is_some());
    }

    #[test]
    fn a_tile_without_a_road_and_a_removed_road_give_nothing() {
        let sim = town(false);
        let world = sim.world();
        assert_eq!(road_at(world, TilePos::new(-90, -90)), None);
        let gone = SegmentId {
            index: u32::MAX,
            generation: 0,
        };
        assert!(encode(world, gone, &ways(world, gone)).is_empty());
    }
}
