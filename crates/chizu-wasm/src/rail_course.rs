//! 線路と列車を、滑らかな曲線の上に描くための形。
//!
//! 中核の線路は 8 方向の直線で、ノードで 45 度まで折れる。そのまま描くと、線路も列車も角で急に向きを変える。
//! 画面では、折れるノードの前後を円弧で丸める。円弧の始まりと終わりがノードから離れる長さ（[`RailCourse::cut`]）を
//! ノードごとに 1 つ決め、線路の描き方（`web/src/map/rail-course.ts`）と列車の道筋の両方がこの値を使うので、
//! 列車は描いた線路の上を外れない。中核の状態は変えない。
//!
//! 列車の道筋（[`TrainPath`]）は、路線の進路 1 周を折れ線にしたものである。点ごとの長さには、曲線に沿った長さでは
//! なく中核の道のりを書くので、画面は中核の位置の進みをそのまま道筋に写せる。
//!
//! 終点の駅では、列車は着いたホームで折り返すので、出るときか着くときに、進む向きの右の線路を通る。
//! 駅の外のわたり線（[`BLEND_TILES`]）で、左の線路と右の線路のあいだを移る。

use std::collections::{BTreeMap, BTreeSet};

use chizu_core::network::TILE_MM;
use chizu_core::rail::{Rail, RailLine, RailNodeId, StepKind, TrackId};
use chizu_core::{Dir, Layer, LineId, TilePos, TileUse, World};

/// 複線の上りと下りの線路の中心が、線路の中心線から離れる幅（マス）。画面の `TRACK_OFFSET` と同じ。
pub const LANE_OFFSET: f64 = 0.2;

/// 円弧の端をノードから離す長さ（マス）の候補。長いほど緩い曲線になるが、内側のマスへ張り出す。
/// 内側のマスの建物や道路にかからない、いちばん長いものを選ぶ。4 マスで半径はおよそ 77m になる。
const CUTS: [f64; 6] = [4.0, 3.5, 3.0, 2.5, 2.0, 1.5];
/// どの候補も内側のマスにかかるときの長さ。張り出しは 0.24 マスで、建物の縁の余白にほぼ収まる。
const CUT_TIGHT: f64 = 1.2;
/// 駅の線路の側へ入ってよい長さ。ホームの縁に車体がかからない。
const CUT_IN_STATION: f64 = 1.2;
/// 踏切の真ん中から、これより近くには曲線を入れない（マス）。踏板の上のレールはまっすぐ描く。
const CROSSING_CLEAR: f64 = 0.45;
/// 内側へ張り出してよいかを確かめる、線路の中心線からの幅（マス）。車体の外の縁までである。
const CLEAR_HALF: f64 = 0.42;
/// 建物の絵の、マスの縁からの余白（マス）。
const BUILDING_INSET: f64 = 0.15;

/// 円弧 1 つを折れ線に分ける数。
const ARC_SAMPLES: usize = 10;
/// わたり線の長さ（マス）と、折れ線に分ける数。
const BLEND_TILES: f64 = 4.0;
const BLEND_SAMPLES: usize = 10;
/// 駅の線路の端のノードから、わたり線の始まりまで（マス）。駅の敷地の縁までである。
const BLEND_START: f64 = 0.5;

/// 道筋の点 1 つの数の個数。画面の `mover-interpolation.ts` の `POINT_STRIDE` と同じ。
const POINT_STRIDE: usize = 4;

type V = (f64, f64);

/// 路線の進路 1 周の道筋。
#[derive(Clone, Debug, PartialEq)]
pub struct TrainPath {
    /// 中身から決まる番号（0 にはしない）。中身が同じなら、線路を変えたあとも同じ番号になる。
    pub id: u32,
    /// 路線の進路から決まる番号。同じ進路で、終点のホームの選び方だけが違う道筋は同じ値になる。
    pub family: u32,
    /// 点ごとの、x、y（マス）、始まりからの中核の道のり（マス）、進む向き（ラジアン）。
    pub points: Vec<f64>,
}

impl TrainPath {
    /// 1 周の道のり（マス）。
    pub fn total(&self) -> f64 {
        self.points[self.points.len() - 2]
    }

    /// 始まりから `s`（マス）の点の位置。
    pub fn at(&self, s: f64) -> V {
        let s = s.rem_euclid(self.total());
        let count = self.points.len() / POINT_STRIDE;
        let p = |k: usize, i: usize| self.points[k * POINT_STRIDE + i];
        let (mut lo, mut hi) = (0, count);
        while lo < hi {
            let mid = usize::midpoint(lo, hi);
            if p(mid, 2) <= s {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let b = lo.clamp(1, count - 1);
        let a = b - 1;
        let len = p(b, 2) - p(a, 2);
        let t = if len > 0.0 {
            ((s - p(a, 2)) / len).clamp(0.0, 1.0)
        } else {
            1.0
        };
        (
            p(a, 0) + (p(b, 0) - p(a, 0)) * t,
            p(a, 1) + (p(b, 1) - p(a, 1)) * t,
        )
    }
}

/// 線路の網の、画面に描く形。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RailCourse {
    /// 折れるノードごとの、円弧の端をノードから離す長さ（マス）。
    cuts: BTreeMap<RailNodeId, f64>,
    /// 路線ごとの、進路の要素の始まりまでの道のり（マス）と、終点のホームの選び方（`Train::bays`）ごとの道筋の番号。
    lines: BTreeMap<LineId, (Vec<f64>, [u32; 4])>,
    paths: BTreeMap<u32, TrainPath>,
    /// わたり線の中心線の折れ線。
    crossovers: Vec<Vec<V>>,
}

fn unit(v: V) -> V {
    let n = v.0.hypot(v.1);
    (v.0 / n, v.1 / n)
}

fn center(t: TilePos) -> V {
    (t.x as f64 + 0.5, t.y as f64 + 0.5)
}

/// 直線の上の向き `d0` から `d1` へ、`corner` を角とする 45 度の円弧の、割合 `t`（0〜1）の点と進む向き。
/// 円弧は角の `cut` だけ手前から始まり、角の `cut` だけ先で終わる。
fn arc(corner: V, d0: V, d1: V, cut: f64, t: f64) -> (V, V) {
    let cross = d0.0 * d1.1 - d0.1 * d1.0;
    let turn = cross.atan2(d0.0 * d1.0 + d0.1 * d1.1);
    let radius = cut / (turn.abs() / 2.0).tan();
    let side = turn.signum();
    // 曲がる側の法線
    let n = (-d0.1 * side, d0.0 * side);
    let a = turn.abs() * t;
    let along = radius * a.sin() - cut;
    let across = radius * (1.0 - a.cos());
    (
        (
            corner.0 + d0.0 * along + n.0 * across,
            corner.1 + d0.1 * along + n.1 * across,
        ),
        (
            d0.0 * a.cos() + n.0 * a.sin(),
            d0.1 * a.cos() + n.1 * a.sin(),
        ),
    )
}

/// 進む向き `d0` から `d1` への折れが、列車の通れる 45 度の曲がりか。
fn is_bend(d0: V, d1: V) -> bool {
    let dot = d0.0 * d1.0 + d0.1 * d1.1;
    (0.5..0.9).contains(&dot)
}

/// ノードから出る線路 1 本。
struct Arm {
    /// ノードから遠ざかる向き。
    out: V,
    /// 円弧をこの線路の側へ入れてよい長さ（マス）。
    limit: f64,
}

/// ノード `node` の、折れて通れる線路の組（入る向きと出る向き）。
fn bends(arms: &[Arm]) -> Vec<(V, V)> {
    let mut out = Vec::new();
    for (i, a) in arms.iter().enumerate() {
        for b in &arms[i + 1..] {
            let d0 = (-a.out.0, -a.out.1);
            if is_bend(d0, b.out) {
                out.push((d0, b.out));
            }
        }
    }
    out
}

fn outward(rail: &Rail, node: RailNodeId, track: TrackId) -> Option<(V, f64, RailNodeId)> {
    let t = rail.track(track)?;
    let other = if t.a == node { t.b } else { t.a };
    let (from, to) = (
        center(rail.node(node)?.tile),
        center(rail.node(other)?.tile),
    );
    let v = (to.0 - from.0, to.1 - from.1);
    Some((unit(v), v.0.hypot(v.1), other))
}

fn turns_at(rail: &Rail, node: RailNodeId) -> bool {
    let arms: Vec<Arm> = rail
        .node(node)
        .into_iter()
        .flat_map(|n| &n.tracks)
        .filter_map(|t| outward(rail, node, *t))
        .map(|(out, _, _)| Arm { out, limit: 0.0 })
        .collect();
    !bends(&arms).is_empty()
}

/// 点 `p` に、層 `layer` の線路の曲線が張り出してはいけないものがあるか。高架は、道路と水辺の上へ張り出してよい。
fn blocked(world: &World, on: Layer, p: V) -> bool {
    let t = TilePos::new(p.0.floor() as i64, p.1.floor() as i64);
    let Some(chunk) = t.chunk().and_then(|c| world.chunk(c)) else {
        return false;
    };
    let (lx, ly) = t.local();
    let high = on == Layer::Elevated;
    if chunk.terrain().is_water(lx, ly) {
        return !high;
    }
    let Some(layer) = chunk.layer(Layer::Ground) else {
        return false;
    };
    match layer.occupancy[chizu_core::tile::local_index(lx, ly)] {
        TileUse::Empty | TileUse::Rail | TileUse::Viaduct => false,
        TileUse::Building => [p.0, p.1]
            .iter()
            .all(|v| (BUILDING_INSET..=1.0 - BUILDING_INSET).contains(&v.rem_euclid(1.0))),
        TileUse::Road | TileUse::Crossing => !high,
        TileUse::Facility | TileUse::Station => true,
    }
}

/// 曲がりの内側の縁が、何にもかからないか。
fn is_clear(world: &World, on: Layer, corner: V, (d0, d1): (V, V), cut: f64) -> bool {
    let side = (d0.0 * d1.1 - d0.1 * d1.0).signum();
    // 円弧の両端の近くは直線とほとんど重なるので、張り出しの大きい真ん中だけを見る
    (2..=14).all(|k| {
        let (p, d) = arc(corner, d0, d1, cut, f64::from(k) / 16.0);
        let edge = (p.0 - d.1 * side * CLEAR_HALF, p.1 + d.0 * side * CLEAR_HALF);
        // まっすぐな線路のマスの中なら、曲げなくてもそこを通る
        let t = TilePos::new(edge.0.floor() as i64, edge.1.floor() as i64);
        !world.rail().tracks_on(on, t).is_empty() || !blocked(world, on, edge)
    })
}

/// 円弧の端をノード `node` から離す長さ。折れて通れる組がなければ `None`。
fn cut_at(world: &World, node: RailNodeId) -> Option<f64> {
    let rail = world.rail();
    let n = rail.node(node)?;
    let arms: Vec<Arm> = n
        .tracks
        .iter()
        .filter_map(|id| {
            let (out, len, other) = outward(rail, node, *id)?;
            let mut limit = if turns_at(rail, other) {
                len / 2.0
            } else {
                len
            };
            if rail.track(*id)?.station.is_some() {
                limit = limit.min(CUT_IN_STATION);
            }
            // 踏切はノードの隣のマスにだけある。高架は踏切の上を越えるだけである
            let line = rail.track_line(*id)?;
            let low = rail.track(*id)?.layer == Layer::Ground;
            for t in line.tiles().filter(|t| low && rail.is_crossing(*t)) {
                let (c, at) = (center(t), center(n.tile));
                limit = limit.min((c.0 - at.0).hypot(c.1 - at.1) - CROSSING_CLEAR);
            }
            Some(Arm { out, limit })
        })
        .collect();
    let bends = bends(&arms);
    if bends.is_empty() {
        return None;
    }
    let limit = arms.iter().map(|a| a.limit).fold(f64::INFINITY, f64::min);
    let corner = center(n.tile);
    let wide = CUTS.iter().map(|c| c.min(limit)).find(|c| {
        bends
            .iter()
            .all(|b| is_clear(world, n.layer, corner, *b, *c))
    });
    Some(wide.unwrap_or(CUT_TIGHT.min(limit)))
}

fn cuts_of(world: &World) -> BTreeMap<RailNodeId, f64> {
    world
        .rail()
        .nodes()
        .filter_map(|(id, _)| Some((id, cut_at(world, id)?)))
        .collect()
}

/// 進路の要素 1 つの、描くための形。
struct Leg {
    start: V,
    dir: V,
    /// 描く長さと、中核の長さ（マス）。
    len: f64,
    core: f64,
    /// 要素の始まりまでの中核の道のり（マス）。
    base: f64,
    /// 入る側と出る側の円弧の、隣の要素の向きと、角から離す長さ。
    before: Option<(V, f64)>,
    after: Option<(V, f64)>,
    /// 進む向きの左を通るなら 1、右を通るなら -1。
    side: f64,
    pocket: bool,
}

impl Leg {
    /// 始まりから `d`（描く長さ、マス）の、線路の中心線の上の点と進む向き。
    fn at(&self, d: f64) -> (V, V) {
        if let Some((dir, cut)) = self.before
            && d < cut
        {
            return arc(self.start, dir, self.dir, cut, 0.5 + 0.5 * d / cut);
        }
        if let Some((dir, cut)) = self.after
            && d > self.len - cut
        {
            let end = self.point(self.len);
            return arc(end, self.dir, dir, cut, 0.5 * (d - self.len + cut) / cut);
        }
        (self.point(d), self.dir)
    }

    fn point(&self, d: f64) -> V {
        (self.start.0 + self.dir.0 * d, self.start.1 + self.dir.1 * d)
    }
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 駅の線路を右で通る区間（終点の駅の要素）。道のり（マス）で表す。
struct Swap {
    from: f64,
    to: f64,
    /// わたり線の長さ（マス）。
    blend: f64,
    /// 手前と先のどちら側で移るか。終点の駅の、もう 1 つの要素の側では移らない。
    enters: bool,
}

/// 進路の道のり `s` での、線路の中心線から左へのずれ（-1〜1）。
fn side_at(swaps: &[Swap], total: f64, s: f64) -> f64 {
    let mut weight: f64 = 0.0;
    for w in swaps {
        let gap = if w.enters {
            (w.from - s).rem_euclid(total)
        } else {
            (s - w.to).rem_euclid(total)
        };
        weight = weight.max(1.0 - smooth((gap - BLEND_START) / w.blend));
    }
    1.0 - 2.0 * weight
}

fn legs(world: &World, line: &RailLine, bays: u8, cuts: &BTreeMap<RailNodeId, f64>) -> Vec<Leg> {
    let rail = world.rail();
    let mut out: Vec<Leg> = Vec::with_capacity(line.path.len());
    let mut base = 0.0;
    let mut ends = Vec::with_capacity(line.path.len());
    for (i, step) in line.path.iter().enumerate() {
        let core = step.len as f64 / TILE_MM as f64;
        let index = u32::try_from(i).expect("進路が長すぎる");
        let (a, b, node) = match (rail.track(step.track), rail.track_line(step.track)) {
            (Some(t), Some(l)) if step.dir == Dir::Forward => (l.start, l.end(), Some(t.b)),
            (Some(t), Some(l)) => (l.end(), l.start, Some(t.a)),
            _ => unreachable!("走っている路線の進路の線路がない"),
        };
        let (from, to) = (center(a), center(b));
        let v = (to.0 - from.0, to.1 - from.1);
        ends.push(node);
        out.push(Leg {
            start: from,
            dir: unit(v),
            len: v.0.hypot(v.1),
            core,
            base,
            before: None,
            after: None,
            side: if line.lane(index, bays).1 == step.dir {
                1.0
            } else {
                -1.0
            },
            pocket: line.pocket(index).is_some(),
        });
        base += core;
    }
    let n = out.len();
    for i in 0..n {
        let j = (i + 1) % n;
        let (d0, d1) = (out[i].dir, out[j].dir);
        let joined = ends[i].is_some() && ends[j].is_some() && {
            let e = out[i].point(out[i].len);
            (e.0 - out[j].start.0).hypot(e.1 - out[j].start.1) < 1e-6
        };
        if let Some(cut) = ends[i].and_then(|node| cuts.get(&node))
            && joined
            && is_bend(d0, d1)
        {
            out[i].after = Some((d1, *cut));
            out[j].before = Some((d0, *cut));
        }
    }
    out
}

/// 進路の要素の並びから、右を通る終点の区間を求める。
fn swaps(line: &RailLine, legs: &[Leg]) -> Vec<Swap> {
    let total: f64 = legs.iter().map(|l| l.core).sum();
    let pockets: Vec<&Leg> = legs.iter().filter(|l| l.pocket).collect();
    legs.iter()
        .enumerate()
        .filter(|(_, l)| l.pocket && l.side < 0.0)
        .map(|(i, l)| {
            let enters = line.path[i].kind == StepKind::Terminal;
            // 次の終点の駅までの真ん中を越えない
            let gap = pockets
                .iter()
                .map(|p| {
                    if enters {
                        (l.base - (p.base + p.core)).rem_euclid(total)
                    } else {
                        (p.base - (l.base + l.core)).rem_euclid(total)
                    }
                })
                .filter(|g| *g > 1e-6)
                .fold(f64::INFINITY, f64::min);
            Swap {
                from: l.base,
                to: l.base + l.core,
                blend: (gap / 2.0 - BLEND_START).clamp(0.5, BLEND_TILES),
                enters,
            }
        })
        .collect()
}

/// 道筋の点と、わたり線の中心線。
fn trace(line: &RailLine, legs: &[Leg]) -> (Vec<f64>, Vec<Vec<V>>) {
    let total: f64 = legs.iter().map(|l| l.core).sum();
    let swaps = swaps(line, legs);
    // わたり線の折れ線の点を置く道のり
    let ranges: Vec<Vec<f64>> = swaps
        .iter()
        .map(|w| {
            let (at, sign) = if w.enters {
                (w.from, -1.0)
            } else {
                (w.to, 1.0)
            };
            (0..=BLEND_SAMPLES)
                .map(|k| {
                    let d = BLEND_START + w.blend * k as f64 / BLEND_SAMPLES as f64;
                    (at + sign * d).rem_euclid(total)
                })
                .collect()
        })
        .collect();
    let place = |leg: &Leg, d: f64| {
        let s = leg.base + d / leg.len * leg.core;
        let (p, dir) = leg.at(d);
        let side = if leg.pocket {
            leg.side
        } else {
            side_at(&swaps, total, s)
        };
        // 画面は y が下向きなので、東へ進むときの左（北）は (0, -1) になる
        let o = LANE_OFFSET * side;
        (s, (p.0 + dir.1 * o, p.1 - dir.0 * o), dir)
    };
    let mut points = Vec::new();
    for leg in legs {
        let mut ds = vec![0.0, leg.len];
        if let Some((_, cut)) = leg.before {
            ds.extend((1..=ARC_SAMPLES).map(|k| cut * k as f64 / ARC_SAMPLES as f64));
        }
        if let Some((_, cut)) = leg.after {
            ds.extend((1..=ARC_SAMPLES).map(|k| leg.len - cut * k as f64 / ARC_SAMPLES as f64));
        }
        ds.extend(
            ranges
                .iter()
                .flatten()
                .filter(|s| (leg.base..leg.base + leg.core).contains(*s))
                .map(|s| (s - leg.base) / leg.core * leg.len),
        );
        ds.sort_by(f64::total_cmp);
        ds.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        for d in ds {
            let (s, p, dir) = place(leg, d);
            points.extend([p.0, p.1, s, dir.1.atan2(dir.0)]);
        }
    }
    let crossovers = ranges
        .iter()
        .map(|r| {
            r.iter()
                .map(|s| {
                    let i = legs.partition_point(|l| l.base <= *s).max(1) - 1;
                    let leg = &legs[i];
                    place(leg, (s - leg.base) / leg.core * leg.len).1
                })
                .collect()
        })
        .collect();
    (points, crossovers)
}

/// FNV-1a の 32 ビットのハッシュ。0 は「道筋がない」に使うので避ける。
fn hash(words: impl Iterator<Item = u64>) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in words.flat_map(u64::to_le_bytes) {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    h.max(1)
}

impl RailCourse {
    pub fn of(world: &World) -> RailCourse {
        RailCourse::with_cuts(world, cuts_of(world))
    }

    /// 線路と路線は前と同じで、まわりの建物だけが変わったかもしれないときに求め直す。円弧の長さが変わらなければ
    /// `None` を返し、道筋を作り直さない。
    pub fn refreshed(&self, world: &World) -> Option<RailCourse> {
        let cuts = cuts_of(world);
        (cuts != self.cuts).then(|| RailCourse::with_cuts(world, cuts))
    }

    fn with_cuts(world: &World, cuts: BTreeMap<RailNodeId, f64>) -> RailCourse {
        let rail = world.rail();
        let mut out = RailCourse {
            cuts,
            ..RailCourse::default()
        };
        let mut seen = BTreeSet::new();
        for (id, line) in rail.lines() {
            // 止まった路線の進路には取り壊した線路が残る。列車もいないので、道筋は要らない
            if line.path.is_empty() || line.stopped {
                continue;
            }
            let family = hash(
                [u64::from(id.index), u64::from(id.generation)]
                    .into_iter()
                    .chain(line.path.iter().flat_map(|s| {
                        [
                            u64::from(s.track.index),
                            u64::from(s.track.generation),
                            u64::from(s.dir == Dir::Forward),
                        ]
                    })),
            );
            let mut bases = Vec::new();
            let ids = [0, 1, 2, 3].map(|bays| {
                let legs = legs(world, line, bays, &out.cuts);
                let (points, crossovers) = trace(line, &legs);
                bases = legs.iter().map(|l| l.base).collect();
                for c in crossovers {
                    // 同じ所を通る路線が複数あっても、わたり線は 1 本だけ描く。向きによらず同じものとみなす
                    let key = |p: V| ((p.0 * 100.0).round() as i64, (p.1 * 100.0).round() as i64);
                    let (a, b) = (key(c[0]), key(c[c.len() - 1]));
                    if seen.insert((a.min(b), a.max(b))) {
                        out.crossovers.push(c);
                    }
                }
                let path_id = hash(
                    core::iter::once(u64::from(family)).chain(points.iter().map(|v| v.to_bits())),
                );
                out.paths.entry(path_id).or_insert(TrainPath {
                    id: path_id,
                    family,
                    points,
                });
                path_id
            });
            out.lines.insert(id, (bases, ids));
        }
        out
    }

    /// 線路 `id` の、a の端と b の端で円弧に譲る長さ（マス）。折れないノードの側は 0。
    pub fn cut(&self, rail: &Rail, id: TrackId) -> [f64; 2] {
        rail.track(id).map_or([0.0; 2], |t| {
            [t.a, t.b].map(|n| self.cuts.get(&n).copied().unwrap_or(0.0))
        })
    }

    /// 路線 `line` の道筋の、始まりからの道のり `s`（マス。0 以上で 1 周より短い）が、進路の何番目の要素にあるか。
    pub fn leg_at(&self, line: LineId, s: f64) -> Option<usize> {
        let (bases, _) = self.lines.get(&line)?;
        bases.partition_point(|b| *b <= s).checked_sub(1)
    }

    /// 路線 `line` の、ホームの選び方が `bays` の列車が通る道筋と、進路の要素 `pos` の始まりまでの道のり（マス）。
    pub fn path(&self, line: LineId, bays: u8, pos: u32) -> Option<(&TrainPath, f64)> {
        let (bases, ids) = self.lines.get(&line)?;
        let base = bases.get(pos as usize)?;
        Some((self.paths.get(&ids[usize::from(bays & 3)])?, *base))
    }

    /// 列車の道筋を画面へ送る並び。道筋ごとに `[番号, 進路の番号, 点の数]` と、点ごとの 4 つの数が続く。
    pub fn encode_paths(&self) -> Vec<f64> {
        let mut out = Vec::new();
        for p in self.paths.values() {
            out.extend([
                f64::from(p.id),
                f64::from(p.family),
                (p.points.len() / POINT_STRIDE) as f64,
            ]);
            out.extend(&p.points);
        }
        out
    }

    /// わたり線を画面へ送る並び。1 本ごとに、点の数と、点ごとの x、y（マス）が続く。
    pub fn encode_crossovers(&self) -> Vec<f64> {
        let mut out = Vec::new();
        for c in &self.crossovers {
            out.push(c.len() as f64);
            out.extend(c.iter().flat_map(|p| [p.0, p.1]));
        }
        out
    }
}

#[cfg(test)]
mod tests;
