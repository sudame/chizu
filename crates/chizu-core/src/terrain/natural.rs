//! 自然な水辺の生成。海、川、湖を、水が低いほうへ流れて海に注ぐように作る。
//!
//! # 海
//!
//! 周期の違う勾配ノイズを重ねた「高さ」が負のところを海にする。細かい層の強さは場所ごとに変え、
//! なめらかな浜と入り組んだ磯の両方を作る。始まりの土地では、次の 2 つを高さに足す。
//!
//! - 傾き：高速道路の延びるほうを内陸に、反対側を海にする。岸を断ち切らずに、高速道路を陸に通すためである。
//! - 盛り土：始まりの土地と高速道路のまわりを、離れるほどなだらかに低くなる形で高くする。
//!
//! # 川
//!
//! 川は流域の全体を見ないと決まらないので、1 辺 [`REGION`] マスの地方ごとに計算して覚えておく。
//! 地方の中を [`CELL`] マスのセルに分け、どのセルからも、いちばん安い道のりで海まで水を流す。
//! 道のりは、多くの水が集まる所ほど安くして数回解き直す。こうすると細い流れが太い流れに集まり、
//! 本物の水系と同じ枝分かれの形になる。流れは木になるので、川が輪を描くことも、途中で消えることもない。
//!
//! 集まる水が [`RIVER_CELLS`] セルを超えた流れを川として描く。幅は流域の広さの平方根に比例する。
//! 湖は、川の途中を太らせて作る。だから湖には必ず、流れ込む川と流れ出す川がある。
//!
//! 地方の縁のセルには水を通さない。縁は分水嶺になり、隣の地方を計算しなくても川が決まる。
//! 海は地方によらず座標だけで決まるので、縁でも途切れない。
//!
//! # 決定論
//!
//! 値はすべて整数で、種と座標だけから決まる。覚えておいた地方は、捨てても同じものを作り直せる。

use crate::rng::{RngPurpose, mix_words};
use crate::tile::{CHUNK_SIDE, ChunkCoord, TilePos};
use crate::world::{START_CHUNK_RADIUS, highway_line};
#[cfg(feature = "parallel")]
use rayon::prelude::*;
use smallvec::SmallVec;
use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

/// 地方の 1 辺（マス）。始まりの土地の地方は原点を真ん中に置き、高速道路の全体を含む。
const REGION: i64 = 4096;
/// 流れを解くセルの 1 辺（マス）。
const CELL: i64 = 16;
/// 地方の 1 辺に並ぶセルの数。
const CELLS: usize = (REGION / CELL) as usize;
/// 地方の縁から、水を通さないセルの数。
const RIM: usize = 3;
/// 座標の小数の桁。川の線の座標は 1 マスを 256 とする。
const FP: u32 = 8;
const ONE: i64 = 1 << FP;
/// 高さの単位。ノイズの 1 つの層は、およそ `-UNIT..=UNIT` の値をとる。
const UNIT: i64 = 1 << 16;

/// 川として描く、集まる水のセルの数。1 セルは 128m 四方なので、およそ 4km² になる。
const RIVER_CELLS: u32 = 240;
/// 流れを解く回数。
const FLOW_ROUNDS: usize = 6;
/// 海とみなす、つながった水のセルの数。これより小さい窪みは埋める。
const MIN_SEA_CELLS: usize = 1200;

/// 高さを決める層。波長（マスの 2 の累乗）と強さ（[`UNIT`] を 256 とする）。
const LAND_OCTAVES: [(u32, i64); 3] = [(11, 300), (10, 190), (9, 110)];
/// 岸の細かい形を決める層。場所ごとに強さを変える。
const COAST_OCTAVES: [(u32, i64); 5] = [(8, 64), (7, 36), (6, 20), (5, 11), (4, 6)];

fn hash(seed: u64, words: &[u64]) -> u64 {
    mix_words(seed, RngPurpose::Terrain, words)
}

/// 勾配ノイズの向き。長さはどれもおよそ 256 である。
const GRADIENTS: [(i64, i64); 16] = [
    (256, 0),
    (237, 98),
    (181, 181),
    (98, 237),
    (0, 256),
    (-98, 237),
    (-181, 181),
    (-237, 98),
    (-256, 0),
    (-237, -98),
    (-181, -181),
    (-98, -237),
    (0, -256),
    (98, -237),
    (181, -181),
    (237, -98),
];

/// 波長 `1 << shift` マスの勾配ノイズ。座標は 1 マスを [`ONE`] とする。およそ `-UNIT..=UNIT` の値を返す。
///
/// 格子の向きと位置が見えないよう、層ごとに座標を回してずらす。
fn noise(seed: u64, id: u64, shift: u32, x: i64, y: i64) -> i64 {
    let h = id.wrapping_mul(7) + u64::from(shift);
    // 長さがおよそ 256 の、格子の軸から離れた向き
    let (c, s) = [(237, 98), (222, 128), (203, 156), (247, 66)][(h % 4) as usize];
    let (u, v) = ((x * c - y * s) >> 8, (x * s + y * c) >> 8);
    let side = shift + FP;
    let (ix, iy) = (u >> side, v >> side);
    // 格子の中の位置を、1 を 65536 とする小数にする
    let frac = |v: i64| ((v & ((1 << side) - 1)) << 16) >> side;
    let (fx, fy) = (frac(u), frac(v));
    let fade = |t: i64| {
        let inner = ((t * (6 * t - 15 * 65536)) >> 16) + 10 * 65536;
        (((((t * t) >> 16) * t) >> 16) * inner) >> 16
    };
    let corner = |dx: i64, dy: i64| {
        let g = hash(
            seed,
            &[id, u64::from(shift), (ix + dx) as u64, (iy + dy) as u64],
        ) >> 60;
        let (gx, gy) = GRADIENTS[g as usize];
        (gx * (fx - dx * 65536) + gy * (fy - dy * 65536)) >> 8
    };
    let (sx, sy) = (fade(fx), fade(fy));
    let lerp = |a: i64, b: i64, t: i64| a + (((b - a) * t) >> 16);
    let top = lerp(corner(0, 0), corner(1, 0), sx);
    let bottom = lerp(corner(0, 1), corner(1, 1), sx);
    // 勾配ノイズの値は 0.7 ほどまでなので、1.5 倍して幅をそろえる
    lerp(top, bottom, sy) * 3 / 2
}

/// 0 以上の整数の平方根（切り捨て）。
fn isqrt(v: i64) -> i64 {
    v.max(0).isqrt()
}

/// 始まりの土地と高速道路。どの種でも原点の地方にある。
struct Origin {
    /// 高速道路の延びる向き。
    step: (i64, i64),
    /// 高速道路の両端（内側、外側）。
    highway: (TilePos, TilePos),
}

impl Origin {
    fn new(seed: u64) -> Origin {
        let line = highway_line(seed);
        Origin {
            step: line.step,
            highway: (line.start, line.end()),
        }
    }

    /// 始まりの土地と高速道路からの距離（マス）。中なら 0。
    fn distance(&self, x: i64, y: i64) -> i64 {
        let side = CHUNK_SIDE as i64;
        let r = i64::from(START_CHUNK_RADIUS);
        let (min, max) = (-r * side, (r + 1) * side - 1);
        let (a, b) = self.highway;
        let rect = |x0: i64, x1: i64, y0: i64, y1: i64| {
            // 遠くでは、2 乗があふれないように頭打ちにする
            let dx = (x0 - x).max(x - x1).clamp(0, 1 << 20);
            let dy = (y0 - y).max(y - y1).clamp(0, 1 << 20);
            isqrt(dx * dx + dy * dy)
        };
        rect(min, max, min, max).min(rect(a.x.min(b.x), a.x.max(b.x), a.y.min(b.y), a.y.max(b.y)))
    }

    /// 高さに足す、始まりの土地のまわりの傾きと盛り土。
    fn lift(&self, x: i64, y: i64) -> i64 {
        const REACH: i64 = REGION / 2;
        if x.abs() >= REACH || y.abs() >= REACH {
            return 0;
        }
        // 地方の縁に近づくほど弱める
        let edge = (REACH - x.abs()).min(REACH - y.abs()).min(512);
        let inland = (x * self.step.0 + y * self.step.1 + 160).clamp(-900, 900);
        let tilt = inland * UNIT / 1100;
        let d = self.distance(x, y);
        let bank = if d < 260 { (260 - d) * (260 - d) } else { 0 } * (2 * UNIT) / (260 * 260);
        tilt * edge / 512 + bank
    }
}

/// 高さを求める点の間隔（マス）。あいだは直線でつなぐ。いちばん細かい層の波長の 4 分の 1 である。
const HEIGHT_STEP: i64 = 4;

/// 埋める前の高さ。負なら海になる。座標はマスである。
fn raw_height(seed: u64, origin: &Origin, x: i64, y: i64) -> i64 {
    let (fx, fy) = (x * ONE, y * ONE);
    // 座標をゆがめて、ノイズの丸い形を崩す
    let warp =
        |id: u64| (noise(seed, id, 9, fx, fy) * 90 + noise(seed, id, 7, fx, fy) * 22) >> (16 - FP);
    let (wx, wy) = (fx + warp(1), fy + warp(2));
    let mut h: i64 = UNIT / 4;
    for (shift, weight) in LAND_OCTAVES {
        h += noise(seed, 3, shift, wx, wy) * weight / 256;
    }
    let rough = (UNIT / 2 + noise(seed, 4, 10, fx, fy)).clamp(UNIT / 6, UNIT);
    let mut fine = 0;
    for (shift, weight) in COAST_OCTAVES {
        fine += noise(seed, 5, shift, wx, wy) * weight / 256;
    }
    h + ((fine * rough) >> 16) * 2 + origin.lift(x, y)
}

/// 川の線の 1 節。座標と幅の半分は、1 マスを [`ONE`] とする。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Segment {
    a: (i64, i64),
    b: (i64, i64),
    wa: i64,
    wb: i64,
}

/// 1 つの地方の、計算して覚えておくもの。
struct Region {
    origin: Origin,
    /// 左上のマス。
    min: TilePos,
    /// 窪みを埋めるために足す高さ。セルの角ごとに持つ。
    fill: Vec<i64>,
    /// 川の線。
    segments: Vec<Segment>,
    /// チャンクごとの、かかる線の番号。
    bins: Vec<Vec<u32>>,
}

const CHUNKS: usize = REGION as usize / CHUNK_SIDE;

const NEIGHBORS: [(i64, i64, i64); 8] = [
    (1, 0, 10),
    (-1, 0, 10),
    (0, 1, 10),
    (0, -1, 10),
    (1, 1, 14),
    (1, -1, 14),
    (-1, 1, 14),
    (-1, -1, 14),
];

fn neighbors(i: usize) -> impl Iterator<Item = (usize, i64)> {
    let side = CELLS as i64;
    let (x, y) = (i as i64 % side, i as i64 / side);
    NEIGHBORS.iter().filter_map(move |&(dx, dy, d)| {
        let (nx, ny) = (x + dx, y + dy);
        ((0..side).contains(&nx) && (0..side).contains(&ny)).then(|| ((ny * side + nx) as usize, d))
    })
}

/// セルから地方の縁までのセルの数。
fn rim(i: usize) -> usize {
    let (x, y) = (i % CELLS, i / CELLS);
    x.min(y).min(CELLS - 1 - x).min(CELLS - 1 - y)
}

/// 水の流れ。セルごとの、流れる先と、集まる水のセルの数。
struct Flow {
    down: Vec<Option<u32>>,
    area: Vec<u32>,
    /// 下流から上流への順。
    order: Vec<u32>,
}

/// どのセルからも、いちばん安い道のりで `sinks` まで流す。
fn solve_flow(resist: &[i64], sinks: &[bool]) -> Flow {
    let n = resist.len();
    let mut flow = Flow {
        down: Vec::new(),
        area: vec![1; n],
        order: Vec::new(),
    };
    for _ in 0..FLOW_ROUNDS {
        let mut cost = vec![i64::MAX; n];
        let mut done = vec![false; n];
        flow.down = vec![None; n];
        flow.order.clear();
        let mut heap = BinaryHeap::new();
        for i in 0..n {
            if sinks[i] {
                cost[i] = 0;
                heap.push(Reverse((0_i64, i as u32)));
            }
        }
        while let Some(Reverse((c, i))) = heap.pop() {
            let i = i as usize;
            if done[i] {
                continue;
            }
            done[i] = true;
            flow.order.push(i as u32);
            for (j, d) in neighbors(i) {
                if done[j] || sinks[j] {
                    continue;
                }
                // 上流のセル j から i へ流す費用。水の多い所ほど安い。
                let next = c + d * resist[j] * 64 / isqrt(i64::from(flow.area[j]) * 64);
                if next < cost[j] {
                    cost[j] = next;
                    flow.down[j] = Some(i as u32);
                    heap.push(Reverse((next, j as u32)));
                }
            }
        }
        flow.area = vec![1; n];
        for &i in flow.order.iter().rev() {
            if let Some(d) = flow.down[i as usize] {
                flow.area[d as usize] += flow.area[i as usize];
            }
        }
    }
    flow
}

/// 地方のセルごとに `f` を求める。セルごとに独立なので、スレッドに分けても結果は変わらない。
fn by_cell(f: impl Fn(usize) -> i64 + Send + Sync) -> Vec<i64> {
    let n = CELLS * CELLS;
    #[cfg(feature = "parallel")]
    return (0..n).into_par_iter().with_min_len(CELLS).map(f).collect();
    #[cfg(not(feature = "parallel"))]
    return (0..n).map(f).collect();
}

impl Region {
    fn new(seed: u64, rx: i64, ry: i64) -> Region {
        let min = TilePos::new(rx * REGION - REGION / 2, ry * REGION - REGION / 2);
        let origin = Origin::new(seed);
        let cell_hash = |i: usize, salt: u64| {
            let (x, y) = ((i % CELLS) as i64, (i / CELLS) as i64);
            hash(
                seed,
                &[salt, (min.x + x * CELL) as u64, (min.y + y * CELL) as u64],
            )
        };
        let center = |i: usize| {
            let (x, y) = ((i % CELLS) as i64, (i / CELLS) as i64);
            (min.x + x * CELL + CELL / 2, min.y + y * CELL + CELL / 2)
        };

        let height = by_cell(|i| {
            let (x, y) = center(i);
            raw_height(seed, &origin, x, y)
        });
        // 川は海にだけ注ぐ。海が 1 つもない地方には、川も湖もできない
        let (sinks, fill) = find_sea(&Cells {
            seed,
            origin: &origin,
            min: (min.x / CELL, min.y / CELL),
            height: &height,
        });

        let resist = by_cell(|i| {
            let (x, y) = center(i);
            let (fx, fy) = (x * ONE, y * ONE);
            // 谷になりやすい所は安い
            let valley = noise(seed, 6, 8, fx, fy) + noise(seed, 6, 6, fx, fy) / 2;
            let mut r = 400 + (valley * 260 / UNIT).clamp(-280, 400);
            r += (cell_hash(i, 7) % 160) as i64;
            if origin.distance(x, y) < 64 || rim(i) < RIM {
                r *= 4000;
            } else {
                let d = origin.distance(x, y);
                if d < 200 {
                    r += r * (200 - d) / 50;
                }
            }
            r
        });
        let flow = solve_flow(&resist, &sinks);
        let segments = draw_rivers(seed, &origin, min, &flow, &sinks, &cell_hash);

        let mut bins = vec![Vec::new(); CHUNKS * CHUNKS];
        for (k, s) in segments.iter().enumerate() {
            // 岸の揺らぎの分だけ広く取る
            let pad = s.wa.max(s.wb) * 2 + ONE;
            let bin = |v: i64, m: i64| {
                (((v >> FP) - m) / CHUNK_SIDE as i64).clamp(0, CHUNKS as i64 - 1) as usize
            };
            for by in bin(s.a.1.min(s.b.1) - pad, min.y)..=bin(s.a.1.max(s.b.1) + pad, min.y) {
                for bx in bin(s.a.0.min(s.b.0) - pad, min.x)..=bin(s.a.0.max(s.b.0) + pad, min.x) {
                    bins[by * CHUNKS + bx].push(k as u32);
                }
            }
        }
        Region {
            origin,
            min,
            fill,
            segments,
            bins,
        }
    }

    /// [`HEIGHT_STEP`] ごとに置いた点の高さ。
    fn height(&self, seed: u64, ix: i64, iy: i64) -> i64 {
        raw_height(seed, &self.origin, ix * HEIGHT_STEP, iy * HEIGHT_STEP)
    }

    /// マスが水か。`tile` はこの地方の中のマスで、`height` は点の添え字から高さを返す。
    fn is_water(&self, seed: u64, tile: TilePos, height: impl Fn(i64, i64) -> i64) -> bool {
        let (x, y) = (tile.x, tile.y);
        if self.origin.distance(x, y) <= super::HIGHWAY_CLEARANCE as i64 {
            return false;
        }
        let (x0, y0) = (x.div_euclid(HEIGHT_STEP), y.div_euclid(HEIGHT_STEP));
        let (tx, ty) = (x.rem_euclid(HEIGHT_STEP), y.rem_euclid(HEIGHT_STEP));
        let top = height(x0, y0) * (HEIGHT_STEP - tx) + height(x0 + 1, y0) * tx;
        let bottom = height(x0, y0 + 1) * (HEIGHT_STEP - tx) + height(x0 + 1, y0 + 1) * tx;
        let ground = (top * (HEIGHT_STEP - ty) + bottom * ty) / (HEIGHT_STEP * HEIGHT_STEP);
        if ground + self.fill_at(x, y) < 0 {
            return true;
        }
        let (cx, cy) = (
            (x - self.min.x) as usize / CHUNK_SIDE,
            (y - self.min.y) as usize / CHUNK_SIDE,
        );
        let near = &self.bins[cy * CHUNKS + cx];
        if near.is_empty() {
            return false;
        }
        let p = (x * ONE + ONE / 2, y * ONE + ONE / 2);
        // 岸を揺らす。広い湖ほど大きく揺れる
        let ripple =
            (noise(seed, 8, 5, p.0, p.1) + noise(seed, 8, 4, p.0, p.1) / 2).clamp(-UNIT, UNIT);
        near.iter()
            .any(|&k| self.segments[k as usize].covers(p, ripple))
    }

    fn fill_at(&self, x: i64, y: i64) -> i64 {
        let (x, y) = (x - self.min.x, y - self.min.y);
        let (cx, cy) = ((x / CELL) as usize, (y / CELL) as usize);
        let at = |dx: usize, dy: usize| self.fill[(cy + dy) * (CELLS + 1) + cx + dx];
        let (tx, ty) = (x % CELL, y % CELL);
        let top = at(0, 0) * (CELL - tx) + at(1, 0) * tx;
        let bottom = at(0, 1) * (CELL - tx) + at(1, 1) * tx;
        (top * (CELL - ty) + bottom * ty) / (CELL * CELL)
    }
}

impl Segment {
    fn covers(&self, p: (i64, i64), ripple: i64) -> bool {
        let (dx, dy) = (self.b.0 - self.a.0, self.b.1 - self.a.1);
        let (px, py) = (p.0 - self.a.0, p.1 - self.a.1);
        let len2 = dx * dx + dy * dy;
        let t = if len2 == 0 {
            0
        } else {
            ((px * dx + py * dy).clamp(0, len2) << 12) / len2
        };
        let (qx, qy) = (px - ((dx * t) >> 12), py - ((dy * t) >> 12));
        let w = self.wa + (((self.wb - self.wa) * t) >> 12);
        let sway = (w - ONE).max(0) * 2 / 5;
        let w = w + ((sway * ripple) >> 16);
        qx * qx + qy * qy < w * w
    }
}

/// セルの真ん中の高さと、つながりを調べる。セルは、世界のどこからでも同じ座標で指す。
struct Cells<'a> {
    seed: u64,
    origin: &'a Origin,
    /// 地方の左上のセル。
    min: (i64, i64),
    /// 地方の中のセルの高さ。
    height: &'a [i64],
}

impl Cells<'_> {
    /// 地方の中のセルの添え字。
    fn index(&self, (x, y): (i64, i64)) -> Option<usize> {
        let side = CELLS as i64;
        let (x, y) = (x - self.min.0, y - self.min.1);
        ((0..side).contains(&x) && (0..side).contains(&y)).then(|| (y * side + x) as usize)
    }

    fn height(&self, c: (i64, i64)) -> i64 {
        self.index(c).map_or_else(
            || {
                raw_height(
                    self.seed,
                    self.origin,
                    c.0 * CELL + CELL / 2,
                    c.1 * CELL + CELL / 2,
                )
            },
            |i| self.height[i],
        )
    }

    /// `c` と隣の水のセルのうち、真ん中どうしを結ぶ線がずっと水の上にあるもの。
    /// 線は高さを求める点を通るので、点がどれも負なら、あいだのマスもすべて水になる。
    /// 線の上の高さを求めるのは重いので、`known` が真のセルは調べずに除く。
    fn joined(
        &self,
        c: (i64, i64),
        known: impl Fn((i64, i64)) -> bool,
    ) -> impl Iterator<Item = (i64, i64)> {
        let here = self.height(c);
        [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .into_iter()
            .filter_map(move |(dx, dy)| {
                let next = (c.0 + dx, c.1 + dy);
                if known(next) {
                    return None;
                }
                let (x, y) = (c.0 * CELL + CELL / 2, c.1 * CELL + CELL / 2);
                let far = self.height(next);
                // どちらも深ければ、あいだに陸が顔を出すことはない
                let deep = here.max(far) < -UNIT / 2;
                let wet = far < 0
                    && (deep
                        || (1..CELL / HEIGHT_STEP).all(|k| {
                            let d = k * HEIGHT_STEP;
                            raw_height(self.seed, self.origin, x + dx * d, y + dy * d) < 0
                        }));
                wet.then_some(next)
            })
    }
}

/// 海のセルと、窪みを埋めるためにセルの角ごとに足す高さ。
///
/// 海は、[`MIN_SEA_CELLS`] セル以上つながった水である。地方の縁にかかる水は、地方の外までたどって数えるので、
/// 隣の地方から見ても同じ答えになる。海でない窪みは埋める。縁にかかる窪みだけは、隣の地方とそろうように残す。
fn find_sea(cells: &Cells) -> (Vec<bool>, Vec<i64>) {
    let n = cells.height.len();
    let corners = |i: usize| {
        let at = (i / CELLS) * (CELLS + 1) + i % CELLS;
        [at, at + 1, at + CELLS + 1, at + CELLS + 2]
    };
    let mut sea = vec![false; n];
    let mut water: Vec<bool> = cells.height.iter().map(|h| *h < 0).collect();
    let mut seen = vec![false; n];
    let mut hollows = Vec::new();
    for start in 0..n {
        if seen[start] || !water[start] {
            continue;
        }
        seen[start] = true;
        let at = |i: usize| {
            (
                cells.min.0 + (i % CELLS) as i64,
                cells.min.1 + (i / CELLS) as i64,
            )
        };
        // 地方の中をたどり終えても足りないときだけ、外へ出たセルから続きをたどる
        let mut inside = vec![start];
        let mut outside: Vec<(i64, i64)> = Vec::new();
        let mut k = 0;
        while k < inside.len() {
            let known = |c| cells.index(c).is_some_and(|j| seen[j]);
            // 隣どうしは別のセルなので、先に集めても、調べる途中で `seen` が変わることはない
            let found: SmallVec<[(i64, i64); 4]> = cells.joined(at(inside[k]), known).collect();
            for next in found {
                match cells.index(next) {
                    Some(j) => {
                        seen[j] = true;
                        inside.push(j);
                    }
                    None => outside.push(next),
                }
            }
            k += 1;
        }
        let mut size = inside.len();
        if size < MIN_SEA_CELLS && !outside.is_empty() {
            let mut found: BTreeSet<(i64, i64)> = inside.iter().map(|&i| at(i)).collect();
            while let Some(c) = outside.pop() {
                if found.len() >= MIN_SEA_CELLS {
                    break;
                }
                if found.insert(c) {
                    let next: SmallVec<[(i64, i64); 4]> =
                        cells.joined(c, |c| found.contains(&c)).collect();
                    outside.extend(next);
                }
            }
            size = found.len();
        }
        if size >= MIN_SEA_CELLS {
            for i in inside {
                sea[i] = true;
            }
        } else if inside.iter().all(|&i| rim(i) >= RIM) {
            hollows.push(inside);
        }
    }

    let mut fill = vec![0; (CELLS + 1) * (CELLS + 1)];
    for hollow in &hollows {
        let depth = hollow.iter().map(|&i| -cells.height[i]).max().unwrap_or(0);
        for &i in hollow {
            water[i] = false;
            // 窪みの外の 1 セルまで埋めて、縁に水たまりを残さない
            for j in neighbors(i).map(|(j, _)| j).chain([i]) {
                for c in corners(j) {
                    fill[c] = fill[c].max(depth * 3 / 2 + UNIT / 16);
                }
            }
        }
    }
    // セルの真ん中の高さだけでは見つからない小さな水たまりは、水のセルから離れた所を少し高くして消す
    let mut near_water = vec![false; fill.len()];
    for i in (0..n).filter(|&i| water[i]) {
        for j in neighbors(i).map(|(j, _)| j).chain([i]) {
            for c in corners(j) {
                near_water[c] = true;
            }
        }
    }
    for y in RIM..=CELLS - RIM {
        for x in RIM..=CELLS - RIM {
            let c = y * (CELLS + 1) + x;
            if !near_water[c] {
                fill[c] = fill[c].max(UNIT / 6);
            }
        }
    }
    // 残した水にかかる所は埋めない
    for i in (0..n).filter(|&i| water[i]) {
        for c in corners(i) {
            fill[c] = 0;
        }
    }
    (sea, fill)
}

/// 流れの太い所を、なめらかな線にする。
fn draw_rivers(
    seed: u64,
    origin: &Origin,
    min: TilePos,
    flow: &Flow,
    sinks: &[bool],
    cell_hash: &impl Fn(usize, u64) -> u64,
) -> Vec<Segment> {
    let n = sinks.len();
    let river = |i: usize| !sinks[i] && flow.area[i] >= RIVER_CELLS;
    let down = |i: usize| flow.down[i].map(|d| d as usize);

    // 川の幅の半分。流域 1km² あたりの幅の伸びは、日本の川に合わせておよそ 1 マスにする。
    let mut half: Vec<i64> = (0..n)
        .map(|i| {
            if flow.area[i] < RIVER_CELLS {
                0
            } else {
                isqrt(i64::from(flow.area[i]) * 65536 / 61) * 9 / 16
            }
        })
        .collect();
    // 海までのセルの数。下流から順に決まる。
    let mut to_sea = vec![0_i64; n];
    for &i in &flow.order {
        let i = i as usize;
        if let Some(d) = down(i) {
            to_sea[i] = to_sea[d] + 1;
        }
    }
    for i in 0..n {
        let near = 14 - to_sea[i];
        if river(i) && near > 0 {
            half[i] += half[i] * near * near / 200;
        }
    }

    // いちばん太い支流。川の本流になる。
    let mut main: Vec<Option<usize>> = vec![None; n];
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in (0..n).filter(|i| river(*i)) {
        let Some(d) = down(i) else { continue };
        children[d].push(i);
        if main[d].is_none_or(|m| flow.area[m] < flow.area[i]) {
            main[d] = Some(i);
        }
    }

    // 湖
    for i in 0..n {
        let (x, y) = cell_center(min, i);
        let picked = river(i)
            && flow.area[i] < RIVER_CELLS * 12
            && to_sea[i] > 16
            && origin.distance(x, y) > 160
            && cell_hash(i, 9).is_multiple_of(70);
        if !picked {
            continue;
        }
        let h = cell_hash(i, 10);
        let reach = 3 + (h % 5) as i64;
        let wide = (9 + (h >> 8) as i64 % 18) * ONE;
        let mut queue = VecDeque::from([(i, 0_i64, None)]);
        while let Some((j, d, from)) = queue.pop_front() {
            let w = wide * (reach * reach - d * d) / (reach * reach);
            half[j] = half[j].max(w);
            if d + 1 < reach {
                let next = children[j]
                    .iter()
                    .copied()
                    .chain(down(j).filter(|d| !sinks[*d]));
                queue.extend(
                    next.filter(|k| Some(*k) != from)
                        .map(|k| (k, d + 1, Some(j))),
                );
            }
        }
    }

    // セルの中で揺らした点を、上流と下流の点とならして、格子の折れ目を消す
    let mut at: Vec<(i64, i64)> = (0..n)
        .map(|i| {
            let (x, y) = cell_center(min, i);
            let h = cell_hash(i, 11);
            let jitter = |v: u64| (v % (CELL as u64 * 192)) as i64 - CELL * 96;
            if sinks[i] {
                (x * ONE, y * ONE)
            } else {
                (x * ONE + jitter(h & 0xFFFF), y * ONE + jitter(h >> 32))
            }
        })
        .collect();
    for _ in 0..5 {
        at = (0..n)
            .map(|i| match (main[i], down(i)) {
                (Some(u), Some(d)) if river(i) => (
                    (at[u].0 + 2 * at[i].0 + at[d].0) / 4,
                    (at[u].1 + 2 * at[i].1 + at[d].1) / 4,
                ),
                _ => at[i],
            })
            .collect();
    }

    // 本流から順に、源から合流する所までを 1 本の線にする。支流は、蛇行させたあとの本流の点につなぐ。
    let mut stem_of = vec![usize::MAX; n];
    for &i in &flow.order {
        let i = i as usize;
        if river(i) {
            stem_of[i] = match down(i) {
                Some(d) if !sinks[d] && main[d] == Some(i) => stem_of[d],
                _ => i,
            };
        }
    }
    // ほかの川が近い所では、蛇行してぶつからないように振れ幅を狭める
    const APART: i64 = 5;
    let room = |i: usize| {
        let (x, y) = ((i % CELLS) as i64, (i / CELLS) as i64);
        let side = 0..CELLS as i64;
        let near = (-APART..=APART)
            .flat_map(|dy| (-APART..=APART).map(move |dx| (dx, dy)))
            .filter(|(dx, dy)| side.contains(&(x + dx)) && side.contains(&(y + dy)))
            .filter(|(dx, dy)| {
                let j = ((y + dy) * CELLS as i64 + x + dx) as usize;
                stem_of[j] != usize::MAX && stem_of[j] != stem_of[i]
            })
            .map(|(dx, dy)| dx.abs().max(dy.abs()))
            .min();
        near.map_or(UNIT, |d| (d - 1) * UNIT / APART)
    };
    let mut joints: Vec<Option<Knot>> = vec![None; n];
    let mut segments = Vec::new();
    for &i in &flow.order {
        let i = i as usize;
        let Some(d) = down(i).filter(|_| river(i)) else {
            continue;
        };
        if !sinks[d] && main[d] == Some(i) {
            continue;
        }
        // 下流から上流へのセルの列。`i` が、海か本流に注ぐセルである。
        let mut stem = vec![i];
        while let Some(u) = stem.last().and_then(|&k| main[k]) {
            stem.push(u);
        }
        // 短い流れは、とげのように見えるので描かない
        if stem.len() < MIN_STEM {
            continue;
        }
        let end = if sinks[d] {
            Knot {
                at: at[d],
                half: half[i] * 5 / 4,
                room: 0,
            }
        } else {
            // 先に引いた本流が短くて描かれていなければ、支流も描かない
            let Some(joint) = joints[d] else { continue };
            Knot {
                half: half[i].min(joint.half),
                ..joint
            }
        };
        let mut knots = vec![end];
        knots.extend(stem.iter().map(|&k| Knot {
            at: at[k],
            half: half[k],
            room: room(k),
        }));
        if let Some(head) = knots.last_mut() {
            head.half = head.half.max(ONE / 2);
        }
        let line = meander(seed, origin, &knots, cell_hash(i, 15));
        for (k, &cell) in stem.iter().enumerate() {
            joints[cell] = Some(line[((k + 1) * STEPS as usize).min(line.len() - 1)]);
        }
        segments.extend(line.windows(2).map(|w| Segment {
            a: w[0].at,
            b: w[1].at,
            wa: w[0].half,
            wb: w[1].half,
        }));
    }
    segments
}

/// これより短い流れ（セルの数）は描かない。
const MIN_STEM: usize = 6;
/// セルとセルのあいだを分ける数。
const STEPS: i64 = 5;

/// 川の線の 1 点。座標と幅の半分は、1 マスを [`ONE`] とする。
#[derive(Clone, Copy)]
struct Knot {
    at: (i64, i64),
    half: i64,
    /// 蛇行してよい度合い。`0..=UNIT` である。
    room: i64,
}

/// 1 周を 65536 とする位相の正弦の近似。`-UNIT..=UNIT` を返す。
fn wave(phase: i64) -> i64 {
    let p = phase & 0xFFFF;
    let half = (p & 0x7FFF) * 2;
    let v = (4 * half * (UNIT - half)) >> 16;
    if p < 0x8000 { v } else { -v }
}

/// 下流から上流への点の列をなめらかにつなぎ、蛇行させる。
///
/// 蛇行の波長は川幅に比例し、うねりの大きさは場所ごとに変える。両端では弱めて、海と本流に届くようにする。
fn meander(seed: u64, origin: &Origin, knots: &[Knot], start: u64) -> Vec<Knot> {
    let mix = |a: Knot, b: Knot| Knot {
        at: ((a.at.0 + b.at.0) / 2, (a.at.1 + b.at.1) / 2),
        half: a.half.midpoint(b.half),
        room: a.room.midpoint(b.room),
    };
    // 点のあいだの真ん中どうしを 2 次のベジェ曲線でつなぐ
    let mut line = vec![knots[0]];
    for k in 0..knots.len() {
        let c = knots[k];
        let a = if k == 0 { c } else { mix(knots[k - 1], c) };
        let b = knots.get(k + 1).map_or(c, |next| mix(c, *next));
        for t in 1..=STEPS {
            let s = STEPS - t;
            let f =
                |a: i64, c: i64, b: i64| (a * s * s + 2 * c * s * t + b * t * t) / (STEPS * STEPS);
            line.push(Knot {
                at: (f(a.at.0, c.at.0, b.at.0), f(a.at.1, c.at.1, b.at.1)),
                half: f(a.half, c.half, b.half),
                room: f(a.room, c.room, b.room),
            });
        }
    }
    let last = line.len() - 1;
    let mut phase = (start & 0xFFFF) as i64;
    (0..=last)
        .map(|k| {
            let Knot {
                at: (x, y),
                half,
                room,
            } = line[k];
            let (prev, next) = (line[k.saturating_sub(2)].at, line[(k + 2).min(last)].at);
            let (tx, ty) = (next.0 - prev.0, next.1 - prev.1);
            let len = isqrt(tx * tx + ty * ty).max(1);
            let bend = noise(seed, 16, 6, x, y).clamp(-UNIT, UNIT);
            // 湖の中では、川の幅だけを見る
            let w = half.min(6 * ONE);
            let period = 34 * ONE + 14 * w;
            if k > 0 {
                let before = line[k - 1].at;
                let step = isqrt((x - before.0).pow(2) + (y - before.1).pow(2));
                phase += step * (UNIT + bend * 3 / 5) / period;
            }
            // 端と、始まりの土地や高速道路の近くでは弱める
            let ends = (k.min(last - k) as i64 * UNIT / 24).min(UNIT);
            let start = ((origin.distance(x >> FP, y >> FP) - 24) * UNIT / 64).clamp(0, UNIT);
            let calm = ends.min(start);
            // 湖はうねらせない
            let calm_bend = calm.min(room) * w / half.max(w);
            let flat = (UNIT * 2 / 5 + noise(seed, 14, 8, x, y) + noise(seed, 14, 6, x, y) / 2)
                .clamp(UNIT / 12, UNIT);
            let size = (((period * 9 / 32 * flat) >> 16) * calm_bend) >> 16;
            // 横に振りながら、流れに沿っても倍の速さで揺らすと、曲がりの先がふくらんだ形になる
            let across = (wave(phase) * size) >> 16;
            let along = -((wave(phase * 2) * size) >> 16) / 3;
            let sway = |id: u64| {
                let v = noise(seed, id, 8, x, y) * 40 + noise(seed, id, 7, x, y) * 18;
                ((v >> (16 - FP)) * calm) >> 16
            };
            Knot {
                at: (
                    x + (tx * along - ty * across) / len + sway(12),
                    y + (ty * along + tx * across) / len + sway(13),
                ),
                half,
                room,
            }
        })
        .collect()
}

fn cell_center(min: TilePos, i: usize) -> (i64, i64) {
    let (x, y) = ((i % CELLS) as i64, (i / CELLS) as i64);
    (min.x + x * CELL + CELL / 2, min.y + y * CELL + CELL / 2)
}

/// 覚えておく地方の数。画面に入るのは多くて 4 つである。
const KEPT_REGIONS: usize = 6;

type Kept = VecDeque<((u64, i64, i64), Arc<Region>)>;

/// 計算した地方。種と位置だけで決まるものを覚えておくだけなので、結果は計算の順番によらない。
static REGIONS: Mutex<Kept> = Mutex::new(VecDeque::new());

fn region_at(seed: u64, x: i64, y: i64) -> Arc<Region> {
    let index = |v: i64| (v + REGION / 2).div_euclid(REGION);
    let key = (seed, index(x), index(y));
    let recall = || {
        let mut kept = REGIONS.lock().unwrap_or_else(PoisonError::into_inner);
        let k = kept.iter().position(|(other, _)| *other == key)?;
        let hit = kept.remove(k).expect("見つけた添え字");
        let region = Arc::clone(&hit.1);
        kept.push_front(hit);
        Some(region)
    };
    if let Some(region) = recall() {
        return region;
    }
    // 計算はスレッドに分け、待つあいだに同じスレッドがほかの地形の仕事を拾いうるので、鍵を持ったまま計算しない。
    // 重ねて計算しても同じ地方になる。
    let region = Arc::new(Region::new(seed, key.1, key.2));
    let mut kept = REGIONS.lock().unwrap_or_else(PoisonError::into_inner);
    if !kept.iter().any(|(other, _)| *other == key) {
        kept.push_front((key, Arc::clone(&region)));
        kept.truncate(KEPT_REGIONS);
    }
    region
}

/// 地形を作れる座標の限り。これより外は、桁があふれないように限りのマスと同じ地形とする。
const LIMIT: i64 = 1 << 40;

pub(super) fn is_water(seed: u64, tile: TilePos) -> bool {
    let tile = TilePos::new(tile.x.clamp(-LIMIT, LIMIT), tile.y.clamp(-LIMIT, LIMIT));
    let region = region_at(seed, tile.x, tile.y);
    region.is_water(seed, tile, |ix, iy| region.height(seed, ix, iy))
}

/// チャンクの水のマス。行 `ly` のビット `lx` が、マス `(lx, ly)` を表す。
pub(super) fn water_rows(seed: u64, coord: ChunkCoord) -> [u64; CHUNK_SIDE] {
    let origin = coord.origin();
    // チャンクは 1 つの地方に収まる
    let region = region_at(seed, origin.x, origin.y);
    const POINTS: usize = CHUNK_SIDE / HEIGHT_STEP as usize + 1;
    let (px, py) = (origin.x / HEIGHT_STEP, origin.y / HEIGHT_STEP);
    let heights: Vec<i64> = (0..POINTS * POINTS)
        .map(|k| region.height(seed, px + (k % POINTS) as i64, py + (k / POINTS) as i64))
        .collect();
    let height = |ix: i64, iy: i64| heights[(iy - py) as usize * POINTS + (ix - px) as usize];
    let mut rows = [0_u64; CHUNK_SIDE];
    for (ly, row) in rows.iter_mut().enumerate() {
        for lx in 0..CHUNK_SIDE {
            let tile = TilePos::new(origin.x + lx as i64, origin.y + ly as i64);
            *row |= u64::from(region.is_water(seed, tile, height)) << lx;
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::super::{HIGHWAY_CLEARANCE, NATURAL_SEED_BIT, NEW_GAME_SEED, terrain};
    use super::*;

    /// 原点を真ん中とする、`2 * r + 1` チャンク四方の水のマス。
    struct Window {
        side: usize,
        water: Vec<bool>,
    }

    impl Window {
        fn new(seed: u64, r: i32) -> Window {
            let side = (2 * r + 1) as usize * CHUNK_SIDE;
            let mut water = vec![false; side * side];
            for cy in -r..=r {
                for cx in -r..=r {
                    let t = terrain(seed, ChunkCoord::new(cx, cy));
                    let (x0, y0) = (
                        (cx + r) as usize * CHUNK_SIDE,
                        (cy + r) as usize * CHUNK_SIDE,
                    );
                    for ly in 0..CHUNK_SIDE {
                        for lx in 0..CHUNK_SIDE {
                            water[(y0 + ly) * side + x0 + lx] = t.is_water(lx, ly);
                        }
                    }
                }
            }
            Window { side, water }
        }

        /// `start` から、8 方向につながる同じ種類のマスの数と、窓の縁に届いたか。
        fn flood(&self, start: usize, seen: &mut [bool]) -> (usize, bool) {
            let kind = self.water[start];
            let (mut count, mut edge) = (0, false);
            let mut stack = vec![start];
            seen[start] = true;
            while let Some(i) = stack.pop() {
                count += 1;
                let (x, y) = (i % self.side, i / self.side);
                let rim = x.min(y).min(self.side - 1 - x).min(self.side - 1 - y);
                // 縁のマスは先に見つかった水が取っていることがあるので、1 つ内側でも縁に届いたとみなす
                edge |= rim <= 1;
                if rim == 0 {
                    continue;
                }
                for ny in y - 1..=y + 1 {
                    for nx in x - 1..=x + 1 {
                        let j = ny * self.side + nx;
                        if !seen[j] && self.water[j] == kind {
                            seen[j] = true;
                            stack.push(j);
                        }
                    }
                }
            }
            (count, edge)
        }
    }

    fn seeds() -> impl Iterator<Item = u64> {
        (0..6).map(|k| NATURAL_SEED_BIT | k).chain([NEW_GAME_SEED])
    }

    #[test]
    fn large_waters_near_the_start_are_connected() {
        for seed in (0..12).map(|k| NATURAL_SEED_BIT | k).chain([NEW_GAME_SEED]) {
            let w = Window::new(seed, 10);
            let mut seen = vec![false; w.water.len()];
            for i in 0..w.water.len() {
                if w.water[i] && !seen[i] {
                    let (count, edge) = w.flood(i, &mut seen);
                    // 磯の小さな潮だまりは残ってよい
                    assert!(
                        edge || count < 400,
                        "種 {seed}：({}, {}) の水 {count} マスが、どこにもつながらない",
                        i % w.side,
                        i / w.side
                    );
                }
            }
        }
    }

    /// 地方の全体で、川と湖のどのマスからも、水だけを伝って海に出られる。
    #[test]
    fn every_river_in_the_region_reaches_the_sea() {
        let half = (REGION / 2) as i32 / CHUNK_SIDE as i32;
        for seed in [NEW_GAME_SEED, NATURAL_SEED_BIT | 9] {
            let region = region_at(seed, 0, 0);
            assert!(!region.segments.is_empty());
            // 縁の外まで見るので、窓は地方より 1 チャンク広い
            let w = Window::new(seed, half);
            let shift = i64::from(half) * CHUNK_SIDE as i64;
            let mut seen = vec![false; w.water.len()];
            for s in &region.segments {
                let (x, y) = ((s.a.0 >> FP) + shift, (s.a.1 >> FP) + shift);
                let at = y as usize * w.side + x as usize;
                if !w.water[at] || seen[at] {
                    continue;
                }
                let (count, edge) = w.flood(at, &mut seen);
                let sea = MIN_SEA_CELLS * (CELL * CELL) as usize / 4;
                assert!(
                    edge || count >= sea,
                    "種 {seed}：{:?} の川が、{count} マスの水で終わる",
                    s.a
                );
            }
        }
    }

    /// 始まりの土地と高速道路のまわりの水は、岸を切り落とすのではなく、もともと届かないようにして避ける。
    #[test]
    fn start_and_highway_are_dry_without_cutting_the_shore() {
        let wide = HIGHWAY_CLEARANCE as i64 + 8;
        for seed in (0..24).map(|k| NATURAL_SEED_BIT | k).chain([NEW_GAME_SEED]) {
            let region = region_at(seed, 0, 0);
            let Origin {
                highway: (a, b), ..
            } = region.origin;
            let mut tiles: Vec<TilePos> = Vec::new();
            for x in a.x.min(b.x) - wide..=a.x.max(b.x) + wide {
                for y in a.y.min(b.y) - wide..=a.y.max(b.y) + wide {
                    tiles.push(TilePos::new(x, y));
                }
            }
            for x in -64 - wide..128 + wide {
                for y in -64 - wide..128 + wide {
                    tiles.push(TilePos::new(x, y));
                }
            }
            for t in tiles.into_iter().filter(|t| (t.x + t.y) % 3 == 0) {
                assert!(!is_water(seed, t), "種 {seed} の {t:?} が水辺");
            }
        }
    }

    #[test]
    fn there_is_room_to_build_and_water_to_see() {
        for seed in seeds() {
            let r = 6;
            let w = Window::new(seed, r);
            let start = r as usize * CHUNK_SIDE + CHUNK_SIDE / 2;
            let mut seen = vec![false; w.water.len()];
            let (land, _) = w.flood(start * w.side + start, &mut seen);
            assert!(land * 5 > w.water.len(), "種 {seed} の陸が狭い：{land}");
            assert!(w.water.contains(&true), "種 {seed} のまわりに水辺がない");
        }
    }

    #[test]
    fn regions_meet_without_a_seam() {
        // 地方の境目をはさむマスどうしで、水と陸が入れ替わる所の数を、すぐ隣の列の数と比べる
        let seed = NEW_GAME_SEED;
        let edge = REGION / 2;
        let flips = |x: i64| {
            (-edge..edge)
                .filter(|y| {
                    is_water(seed, TilePos::new(x - 1, *y)) != is_water(seed, TilePos::new(x, *y))
                })
                .count()
        };
        let (across, inside) = (flips(edge), flips(edge - 8) + flips(edge + 8));
        assert!(across <= inside + 8, "境目で {across}、隣で {inside}");
    }

    /// 地形が変わると、前からある街の建物が水に沈みうる。この値を書き換えて直さず、
    /// 作り方を種の別のビットで分ける。
    #[test]
    fn terrain_of_existing_cities_does_not_change() {
        let hash_of = |seed: u64| {
            let mut bytes = Vec::new();
            // 始まりの土地のまわり、地方の境目、遠くの地方
            for (x0, y0) in [(-8, -8), (24, 24), (-40, 200)] {
                for cy in y0..y0 + 16 {
                    for cx in x0..x0 + 16 {
                        for row in water_rows(seed, ChunkCoord::new(cx, cy)) {
                            bytes.extend_from_slice(&row.to_le_bytes());
                        }
                    }
                }
            }
            xxhash_rust::xxh3::xxh3_64(&bytes)
        };
        let got = [NEW_GAME_SEED, NATURAL_SEED_BIT | 4].map(hash_of);
        assert_eq!(
            got,
            [0xC162_EC12_F036_2208, 0x212E_9FF0_D41C_AE60],
            "{got:x?}"
        );
    }

    #[test]
    fn far_away_tiles_do_not_overflow() {
        for (x, y) in [(i64::MIN, i64::MAX), (i64::MAX, 0), (LIMIT, -LIMIT)] {
            let t = TilePos::new(x, y);
            assert_eq!(is_water(NEW_GAME_SEED, t), is_water(NEW_GAME_SEED, t));
        }
    }
}
