//! 高架の線路のテスト。

use super::*;
use crate::chunk::TileUse;
use crate::command::{Command, RoadKind, Zone};
use crate::record::{CommandLog, replay};
use crate::tile::{ChunkCoord, local_index};
use crate::world::{ApplyOutcome, DenyReason, World};

fn at(x: i64, y: i64) -> TilePos {
    TilePos::new(x, y)
}

fn road_of(from: (i64, i64), to: (i64, i64), kind: RoadKind) -> Command {
    Command::BuildRoad {
        from: at(from.0, from.1),
        to: at(to.0, to.1),
        kind,
    }
}

fn road(from: (i64, i64), to: (i64, i64)) -> Command {
    road_of(from, to, RoadKind::Small)
}

fn rail(from: (i64, i64), to: (i64, i64)) -> Command {
    Command::BuildRail {
        from: at(from.0, from.1),
        to: at(to.0, to.1),
    }
}

fn high(from: (i64, i64), to: (i64, i64)) -> Command {
    Command::BuildElevatedRail {
        from: at(from.0, from.1),
        to: at(to.0, to.1),
    }
}

fn bulldoze(a: (i64, i64), b: (i64, i64)) -> Command {
    Command::Bulldoze {
        area: TileRect::from_corners(at(a.0, a.1), at(b.0, b.1)),
    }
}

#[track_caller]
fn ok(w: &mut World, c: Command) {
    assert_eq!(w.apply(&c), ApplyOutcome::Applied, "{c:?}");
}

#[track_caller]
fn denied(w: &mut World, c: Command, reason: DenyReason) {
    let hash = w.state_hash();
    assert_eq!(w.apply(&c), ApplyOutcome::Denied(reason), "{c:?}");
    assert_eq!(w.state_hash(), hash, "断ったのに街が変わった {c:?}");
}

fn world() -> World {
    World::new_with_money(0, Money(1_000_000_000)).with_unlimited_land()
}

/// 駅の線路の東の端が `east` になるように、南の道路に面した駅を置く。
fn station(w: &mut World, east: (i64, i64)) -> StationId {
    ok(
        w,
        Command::PlaceBuilding {
            kind: ServiceKind::Station,
            at: at(east.0, east.1 + 1),
            rotation: 2,
        },
    );
    w.rail().station_at(at(east.0, east.1)).expect("駅がない")
}

fn tile_use(w: &World, t: TilePos) -> TileUse {
    let (lx, ly) = t.local();
    w.chunk(t.chunk().unwrap())
        .and_then(|c| c.layer(Layer::Ground))
        .map_or(TileUse::Empty, |l| l.occupancy[local_index(lx, ly)])
}

/// 線路の網の形、索引、マスの使い道が食い違っていないことを確かめる。
fn check(w: &World) {
    check_levels(w);
    for (id, _) in w.rail().nodes() {
        assert!(arms_ok(&arms(w.rail(), id)), "{id:?} が曲がりすぎている");
    }
}

/// ノードから線路が出ていく向き。
fn arms(r: &Rail, id: RailNodeId) -> Vec<Heading> {
    let n = r.node(id).unwrap();
    n.tracks
        .iter()
        .map(|t| {
            let tr = r.track(*t).unwrap();
            let far = r.node(if tr.a == id { tr.b } else { tr.a }).unwrap().tile;
            heading_of(((far.x - n.tile.x).signum(), (far.y - n.tile.y).signum()))
        })
        .collect()
}

/// [`check`] のうち、取り壊しで分岐の片方がなくなっても保たれる決まりを確かめる。
fn check_levels(w: &World) {
    let r = w.rail();
    let mut fresh = r.clone();
    fresh.restore_high();
    assert_eq!(fresh.high, r.high, "高架の索引が線路と食い違う");
    let mut steps = BTreeSet::new();
    for (id, tr) in r.tracks() {
        let l = r.track_line(id).unwrap();
        for k in 0..l.len {
            let (p, q) = (l.tile(k), l.tile(k + 1));
            assert!(steps.insert((p.min(q), p.max(q))), "1 歩の重なり {p:?}");
        }
        for t in l.tiles() {
            assert!(
                [Layer::Ground, Layer::Elevated]
                    .iter()
                    .any(|layer| r.tracks_on(*layer, t).contains(&id))
            );
        }
        if r.is_ramp(id) {
            assert_eq!(l.len, ramp_steps(l.is_diagonal()));
            assert_eq!(tr.layer, Layer::Elevated);
            for t in l.tiles().skip(1).take(l.len as usize - 1) {
                assert!(r.is_ramp_tile(t));
                assert!(!w.network().is_road_tile(t), "坂の途中に道路 {t:?}");
                for layer in [Layer::Ground, Layer::Elevated] {
                    assert_eq!(r.tracks_on(layer, t), [id], "坂の途中にほかの線路 {t:?}");
                }
            }
        }
    }
    let mut seen = BTreeSet::new();
    for (id, n) in r.nodes() {
        assert!(seen.insert((n.layer as u8, n.tile)), "ノードの重なり");
        assert_eq!(r.node_on(n.layer, n.tile), Some(id));
        assert!(n.tracks.len() <= MAX_TRACKS_PER_NODE);
    }
    for t in r.high.keys().chain(r.tiles.keys()) {
        let used = tile_use(w, *t);
        let (on_road, on_rail) = (w.network().is_road_tile(*t), r.is_rail_tile(*t));
        let expected = match (on_road, on_rail) {
            (true, true) => TileUse::Crossing,
            (true, false) => TileUse::Road,
            (false, _) if r.station_at(*t).is_some() => TileUse::Station,
            (false, true) => TileUse::Rail,
            (false, false) => TileUse::Viaduct,
        };
        assert_eq!(used, expected, "{t:?}");
        assert_eq!(r.is_crossing(*t), expected == TileUse::Crossing, "{t:?}");
    }
}

/// 坂は、列車が上で先を待てる長さがある。
#[test]
fn a_train_can_wait_on_a_ramp() {
    assert_eq!((ramp_steps(false), ramp_steps(true)), (9, 7));
}

/// 高架は、道路と交差点を、踏切を作らずに越える。
#[test]
fn a_viaduct_passes_over_roads_without_crossings() {
    let mut w = world();
    ok(&mut w, road((10, -10), (10, 20)));
    ok(&mut w, road((10, 0), (30, 0)));
    ok(&mut w, road_of((20, -10), (20, -4), RoadKind::Large));
    let before = w.network().clone();
    ok(&mut w, high((0, -6), (40, -6)));
    // 交差点の真上も通れる
    ok(&mut w, high((0, 10), (14, -4)));
    assert_eq!(w.rail().crossing_count(), 0);
    assert_eq!(w.network(), &before);
    assert_eq!(tile_use(&w, at(5, -6)), TileUse::Viaduct);
    assert_eq!(tile_use(&w, at(10, -6)), TileUse::Road);
    check(&w);
    // 建てたあとの高架の下にも、道路を通せる
    ok(&mut w, road((35, -20), (35, 20)));
    assert_eq!(tile_use(&w, at(35, -6)), TileUse::Road);
    // 道路を消すと、高架の下に戻る
    ok(&mut w, bulldoze((35, 0), (35, 0)));
    assert_eq!(tile_use(&w, at(35, -6)), TileUse::Viaduct);
    check(&w);
}

/// 高架どうしは、地上の線路と同じく、交わる所でつながる。上と下の線路は、交わってもつながらない。
#[test]
fn rails_on_different_levels_cross_without_joining() {
    let mut w = world();
    ok(&mut w, rail((0, 10), (40, 10)));
    ok(&mut w, high((20, 0), (20, 20)));
    check(&w);
    assert_eq!(w.rail().tracks().count(), 2);
    assert!(w.rail().node_at(at(20, 10)).is_none());
    // 斜めに交わるのもよい
    ok(&mut w, high((25, 5), (35, 15)));
    check(&w);
    // 同じ高さで直角に交わるのは、地上と同じく断る
    denied(
        &mut w,
        high((10, 5), (30, 5)),
        DenyReason::RailTooManyBranches,
    );
    // 高架どうしは、まっすぐつながる
    ok(&mut w, high((20, 20), (20, 30)));
    let n = w.rail().node_on(Layer::Elevated, at(20, 20)).unwrap();
    assert_eq!(w.rail().node(n).unwrap().tracks.len(), 2);
    check(&w);
}

/// 高架の端が地上の線路や駅の端に重なると、そこが坂になる。地上の線路を高架の端につないでも同じである。
#[test]
fn ends_on_the_other_level_become_ramps() {
    let mut w = world();
    ok(&mut w, road((0, 10), (100, 10)));
    station(&mut w, (12, 8));
    ok(&mut w, road((30, 0), (30, 9)));
    let line = Line::between(at(12, 8), at(40, 8)).unwrap();
    let plan = w.rail().plan_rail(&line, Layer::Elevated);
    assert_eq!(plan.ramps, [true, false]);
    assert_eq!(plan.level(), Some((9, 28)));
    let cost = w.check_rail_plan(&plan).unwrap();
    assert_eq!(cost, Money(28 * 500 * ELEVATED_COST_FACTOR));
    let before = w.money();
    ok(&mut w, high((12, 8), (40, 8)));
    assert_eq!(w.money(), before - cost);
    check(&w);
    let ramps = |w: &World| {
        w.rail()
            .tracks()
            .filter(|(id, _)| w.rail().is_ramp(*id))
            .count()
    };
    assert_eq!(ramps(&w), 1);
    assert_eq!(tile_use(&w, at(15, 8)), TileUse::Rail);
    assert_eq!(tile_use(&w, at(21, 8)), TileUse::Viaduct);
    // 地上の線路を高架の端から引くと、降りる坂になる
    ok(&mut w, rail((40, 8), (60, 8)));
    assert_eq!(ramps(&w), 2);
    assert_eq!(tile_use(&w, at(40, 8)), TileUse::Viaduct);
    assert_eq!(tile_use(&w, at(49, 8)), TileUse::Rail);
    check(&w);
    let back = World::from_snapshot(&w.to_snapshot()).unwrap();
    assert_eq!(back, w);
}

/// 向きが合わずにつながらない線路の上では、坂を作らずに上を通る。
#[test]
fn an_end_that_cannot_join_stays_on_its_level() {
    let mut w = world();
    ok(&mut w, rail((0, 10), (40, 10)));
    ok(&mut w, high((20, 10), (20, 0)));
    assert!(w.rail().tracks().all(|(id, _)| !w.rail().is_ramp(id)));
    check(&w);
    // 地上の線路の端から曲がらずに続くなら坂になる
    ok(&mut w, high((40, 10), (60, 10)));
    assert_eq!(
        w.rail()
            .tracks()
            .filter(|(id, _)| w.rail().is_ramp(*id))
            .count(),
        1
    );
    check(&w);
}

/// 坂の長さが足りない線と、坂の途中に道路か線路がかかる線は断る。
#[test]
fn ramps_need_room() {
    let mut w = world();
    ok(&mut w, rail((0, 10), (10, 10)));
    ok(&mut w, rail((25, 10), (40, 10)));
    denied(&mut w, high((10, 10), (18, 10)), DenyReason::RampTooShort);
    denied(&mut w, high((10, 10), (25, 10)), DenyReason::RampTooShort);
    ok(&mut w, road((15, 0), (15, 20)));
    denied(&mut w, high((10, 10), (22, 10)), DenyReason::RampBlocked);
    ok(&mut w, bulldoze((15, 0), (15, 20)));
    ok(&mut w, high((10, 10), (22, 10)));
    check(&w);
    // できた坂の途中は、道路も線路も、上も下も通れない
    denied(&mut w, road((15, 0), (15, 20)), DenyReason::RampBlocked);
    denied(&mut w, rail((15, 0), (15, 20)), DenyReason::RampBlocked);
    denied(&mut w, high((15, 0), (15, 20)), DenyReason::RampBlocked);
    // 坂の上がりきった所の下は、道路を通せる
    ok(&mut w, road((20, 0), (20, 20)));
    check(&w);
}

/// 上がる坂と下りる坂は、上でちょうど合わさってもよい。
#[test]
fn two_ramps_may_share_the_top() {
    let mut w = world();
    ok(&mut w, rail((0, 10), (10, 10)));
    ok(&mut w, rail((28, 10), (40, 10)));
    ok(&mut w, road((19, 0), (19, 20)));
    ok(&mut w, high((10, 10), (28, 10)));
    assert_eq!(w.rail().crossing_count(), 0);
    check(&w);
}

/// 高架は、真下の道路や線路に沿っては走れない。逆も同じである。
#[test]
fn nothing_runs_right_along_a_viaduct() {
    let mut w = world();
    ok(&mut w, road((0, 0), (40, 0)));
    ok(&mut w, rail((0, 10), (40, 10)));
    denied(&mut w, high((5, 0), (30, 0)), DenyReason::Occupied);
    denied(&mut w, high((5, 10), (30, 10)), DenyReason::Overlap);
    ok(&mut w, high((0, 5), (40, 5)));
    denied(&mut w, road((5, 5), (20, 5)), DenyReason::Occupied);
    denied(&mut w, rail((5, 5), (20, 5)), DenyReason::Overlap);
    check(&w);
}

/// 高架の下には、建物も施設も建たず、区画も塗れない。高架は建物を取り壊して通り、施設と駅の上は通れない。
#[test]
fn nothing_is_built_below_a_viaduct() {
    let mut w = world();
    ok(&mut w, road((0, 10), (40, 10)));
    ok(
        &mut w,
        Command::PaintZone {
            area: TileRect::from_corners(at(0, 6), at(40, 9)),
            zone: Some(Zone::ResidentialLow),
        },
    );
    ok(&mut w, high((0, 8), (40, 8)));
    assert_eq!(w.zone_at(at(5, 8)), None);
    assert_eq!(w.zone_at(at(5, 9)), Some(Zone::ResidentialLow));
    let place = Command::PlaceBuilding {
        kind: ServiceKind::Clinic,
        at: at(20, 9),
        rotation: 2,
    };
    denied(&mut w, place, DenyReason::Occupied);
    ok(&mut w, bulldoze((0, 8), (40, 8)));
    assert_eq!(tile_use(&w, at(5, 8)), TileUse::Empty);
    ok(&mut w, place);
    denied(&mut w, high((0, 8), (40, 8)), DenyReason::Occupied);
    let s = station(&mut w, (38, 8));
    let area = w.rail().station(s).unwrap().area;
    denied(
        &mut w,
        high((area.min.x + 3, 0), (area.min.x + 3, 20)),
        DenyReason::Occupied,
    );
    check(&w);
}

/// 高架は水辺を渡れる。地上の線路と、坂は渡れない。
#[test]
fn a_viaduct_crosses_water() {
    // はじめの土地には水辺がないので、まわりを買い足す
    let mut w = world();
    for r in 2..=5_i32 {
        for cy in -r..=r {
            for cx in -r..=r {
                w.apply(&Command::BuyChunk {
                    coord: ChunkCoord::new(cx, cy),
                });
            }
        }
    }
    let len = 40;
    let on = |x: i64, y: i64| w.check_buildable(at(x, y));
    let (x, y) = (-320..320)
        .step_by(8)
        .flat_map(|y| (-320..320).step_by(8).map(move |x| (x, y)))
        .find(|(x, y)| {
            let wet = (1..len).filter(|k| on(x + k, *y) == Err(DenyReason::Water));
            let owned = (0..=len).all(|k| on(x + k, *y) != Err(DenyReason::NotOwned));
            owned && wet.count() > 2 && [*x, x + len].iter().all(|x| on(*x, *y).is_ok())
        })
        .expect("渡れる水辺がない");
    denied(&mut w, rail((x, y), (x + len, y)), DenyReason::Water);
    ok(&mut w, high((x, y), (x + len, y)));
    check(&w);
    let back = World::from_snapshot(&w.to_snapshot()).unwrap();
    assert_eq!(back, w);
}

/// 列車は、坂を上がって道路と線路の上を越え、坂を下りて次の駅に着く。上と下の列車は互いに待たない。
#[test]
fn trains_run_over_a_viaduct() {
    let mut w = world();
    ok(&mut w, road((0, 10), (70, 10)));
    let a = station(&mut w, (12, 8));
    let b = station(&mut w, (62, 8));
    ok(&mut w, road((30, 0), (30, 9)));
    ok(&mut w, rail((35, 0), (35, 9)));
    ok(&mut w, high((12, 8), (53, 8)));
    assert_eq!(w.rail().crossing_count(), 0);
    ok(&mut w, Command::CreateLine { from: a, to: b });
    let (line, _) = w.rail().lines().next().unwrap();
    ok(&mut w, Command::SetLineTrains { line, trains: 2 });
    let mut log = [false; 3];
    for _ in 0..4_000 {
        w.step();
        for (_, t) in w.rail().trains() {
            let ramp = w.rail().is_ramp(t.track);
            let high = w.rail().track(t.track).unwrap().layer == Layer::Elevated;
            log[usize::from(ramp) + usize::from(high && !ramp) * 2] = true;
        }
        assert_eq!(w.rail().tally().deadlock, 0);
    }
    assert_eq!(log, [true; 3], "地上、坂、高架のどれかを走っていない");
    assert!(w.rail().train_count() > 0);
    check(&w);
}

struct Xorshift(u64);

impl Xorshift {
    fn below(&mut self, n: u64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n) as i64
    }
}

/// でたらめに道路、線路、高架を引いて消しても、網とマスの使い道は食い違わず、取り壊しの見込みは結果と合い、
/// 記録の再生と書き出しは同じ街になる。
#[test]
fn random_building_keeps_the_levels_consistent() {
    let mut applied = [0_usize; 4];
    for seed in 1..=24_u64 {
        let mut r = Xorshift(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut w = world();
        let mut log = CommandLog::new();
        for _ in 0..60 {
            let from = (r.below(8) * 5, r.below(8) * 5);
            let (sx, sy) = [(1, 0), (0, 1), (1, 1), (1, -1), (-1, 0), (0, -1)][r.below(6) as usize];
            let len = 5 + r.below(8) * 5 + r.below(2) * r.below(3);
            let to = (from.0 + sx * len, from.1 + sy * len);
            let kind = [0, 1, 1, 2, 2, 2, 3][r.below(7) as usize];
            let c = match kind {
                0 => road(from, to),
                1 => rail(from, to),
                2 => high(from, to),
                _ => bulldoze(from, (from.0 + r.below(4), from.1 + r.below(4))),
            };
            let preview = match c {
                Command::Bulldoze { area } => Some(w.bulldoze_preview(area)),
                _ => None,
            };
            let before = w.rail().rail_tile_count();
            let seq = log.record(w.tick(), c).unwrap();
            let outcome = w.apply_recorded(seq, &c);
            if outcome == ApplyOutcome::Applied {
                applied[kind] += 1;
            }
            if let Some(p) = preview {
                assert_eq!(p.rail_tiles as usize, before - w.rail().rail_tile_count());
            }
            check_levels(&w);
            w.step();
        }
        let back = World::from_snapshot(&w.to_snapshot()).unwrap();
        assert_eq!(back, w, "種 {seed}");
        let mut again = world();
        replay(&mut again, &log, w.tick().0);
        assert_eq!(again.state_hash(), w.state_hash(), "種 {seed}");
    }
    assert!(applied.iter().all(|n| *n > 50), "{applied:?}");
}

/// 高架の行き止まりも、まっすぐ延ばしてつなげる端として選ぶ。
#[test]
fn a_route_block_joins_the_end_of_a_viaduct() {
    let mut w = world();
    ok(&mut w, road((0, 10), (120, 10)));
    let a = station(&mut w, (12, 8));
    let b = station(&mut w, (110, 8));
    ok(&mut w, high((12, 8), (40, 8)));
    // 高架の途中の近くから、もう片方の駅の近くまで続く地上の線路
    ok(&mut w, rail((30, 4), (30, -4)));
    ok(&mut w, rail((30, -4), (38, -12)));
    ok(&mut w, rail((38, -12), (80, -12)));
    ok(&mut w, rail((80, -12), (90, -2)));
    assert_eq!(
        w.rail()
            .route_block(&Command::CreateLine { from: a, to: b }),
        Some(RouteBlock::Gaps(vec![(at(40, 8), at(101, 8))]))
    );
}
