//! 線路を引く計画。どの高さに引き、どちらの端を坂にするかを決める（設計 3.10 の「高架」）。
//!
//! 線路は、地上か高架のどちらかの層に引く。引く線の端が、もう一方の層の線路に重なり、列車がそのまま抜けられる
//! 向きなら、その端の [`ramp_steps`] 歩を坂にしてつなぐ。遊ぶ人は坂を別に引かない。
//!
//! 坂は、層の違う 2 つのノードを結ぶ 1 本の線路である。途中のマスは地上と高架の両方をふさぐので、道路も
//! ほかの線路も通れない。上の端のマスは高架だけを、下の端のマスは地上だけを使う。

use std::collections::BTreeSet;

use smallvec::SmallVec;

use super::train::TRAIN_BLOCK_LEN_MM;
use super::{
    MAX_TRACKS_PER_NODE, RAIL_COST_PER_TILE, Rail, RailNodeId, TrackId, arms_ok, block_steps,
    heading_of,
};
use crate::chunk::Layer;
use crate::network::{DIAGONAL_TILE_MM, Line, TILE_MM};
use crate::round;
use crate::tile::TilePos;
use crate::units::Money;
use crate::world::DenyReason;

/// 高架と坂の建設費の、地上の線路に対する倍率。
pub const ELEVATED_COST_FACTOR: i64 = 3;

/// 坂の歩数。列車が坂の上で先を待てる、いちばん短い長さにする。短い線路は待てる所にならず、本数の上限を下げるためである。
pub fn ramp_steps(diagonal: bool) -> u64 {
    let step = if diagonal { DIAGONAL_TILE_MM } else { TILE_MM };
    round::div_ceil(TRAIN_BLOCK_LEN_MM, step).unsigned_abs()
}

/// 線路を引く計画。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RailPlan {
    pub line: Line,
    /// 引く層。地上か高架である。
    pub layer: Layer,
    /// 始点の側と終点の側を坂にするか。坂の外の端は、もう一方の層の線路につながる。
    pub ramps: [bool; 2],
}

fn other(layer: Layer) -> Layer {
    match layer {
        Layer::Elevated => Layer::Ground,
        Layer::Ground | Layer::Underground => Layer::Elevated,
    }
}

impl RailPlan {
    /// 地上に、坂を付けずに引く計画。
    pub fn ground(line: &Line) -> RailPlan {
        RailPlan {
            line: *line,
            layer: Layer::Ground,
            ramps: [false; 2],
        }
    }

    /// `layer` の高さを走る部分の、始まりと終わりの歩数。線が坂より短ければ `None`。
    pub fn level(&self) -> Option<(u64, u64)> {
        let ramp = ramp_steps(self.line.is_diagonal());
        let [a, b] = self.ramps.map(|r| if r { ramp } else { 0 });
        let hi = self.line.len.checked_sub(b)?;
        (a <= hi).then_some((a, hi))
    }

    /// 高さの変わらない部分の直線。1 マスしかなければ `None`。
    pub fn level_line(&self) -> Option<Line> {
        let (lo, hi) = self.level()?;
        self.part(lo, hi)
    }

    /// 坂の直線。
    pub fn ramp_lines(&self) -> impl Iterator<Item = Line> {
        let level = self.level();
        let len = self.line.len;
        let [a, b] = self.ramps;
        let first = level.filter(|_| a).and_then(|(lo, _)| self.part(0, lo));
        let last = level.filter(|_| b).and_then(|(_, hi)| self.part(hi, len));
        first.into_iter().chain(last)
    }

    fn part(&self, lo: u64, hi: u64) -> Option<Line> {
        (lo < hi).then(|| Line {
            start: self.line.tile(lo),
            step: self.line.step,
            len: hi - lo,
        })
    }

    /// 歩数 `k` が坂の途中（両端のノードを除く）か。
    pub fn is_inside_ramp(&self, k: u64) -> bool {
        self.level()
            .is_some_and(|(lo, hi)| (0 < k && k < lo) || (hi < k && k < self.line.len))
    }

    /// 歩数 `k` のマスが、高架の高さを走るだけで、地上をふさがないか。
    pub fn is_overhead(&self, k: u64) -> bool {
        if self.is_inside_ramp(k) {
            return false;
        }
        let outer = (k == 0 && self.ramps[0]) || (k == self.line.len && self.ramps[1]);
        (self.layer == Layer::Elevated) != outer
    }

    /// 建設費。端数は切り上げる。
    pub fn cost(&self) -> Money {
        let factor = |layer| {
            if layer == Layer::Elevated {
                ELEVATED_COST_FACTOR
            } else {
                1
            }
        };
        let mm = |l: Line| l.length().0;
        let ramps: i64 = self.ramp_lines().map(mm).sum();
        let level = self.line.length().0 - ramps;
        let total = (ramps * ELEVATED_COST_FACTOR)
            .checked_add(level * factor(self.layer))
            .and_then(|v| v.checked_mul(RAIL_COST_PER_TILE.0))
            .expect("建設費があふれた");
        Money(round::div_ceil(total, TILE_MM))
    }

    /// 坂をノードでつなぐ所を含む、引いたあとにノードになるマスの歩数と層。`extra` は、ほかにノードを置く歩数である。
    fn nodes(&self, rail: &Rail, extra: &BTreeSet<u64>) -> Vec<(u64, Layer)> {
        let Some((lo, hi)) = self.level() else {
            return Vec::new();
        };
        let mut level = BTreeSet::from([lo, hi]);
        level.extend(extra.iter().copied().filter(|k| (lo..=hi).contains(k)));
        level.extend((lo + 1..hi).filter(|k| rail.is_on(self.layer, self.line.tile(*k))));
        let first = self.ramps[0].then_some((0, other(self.layer)));
        let last = self.ramps[1].then_some((self.line.len, other(self.layer)));
        first
            .into_iter()
            .chain(level.into_iter().map(|k| (k, self.layer)))
            .chain(last)
            .collect()
    }
}

impl Rail {
    /// 層 `layer` のマス `t` を通る線路。ID の順に並ぶ。坂は、途中のマスでは地上と高架の両方に入る。
    pub fn tracks_on(&self, layer: Layer, t: TilePos) -> &[TrackId] {
        let tiles = match layer {
            Layer::Ground => &self.tiles,
            Layer::Elevated => &self.high,
            Layer::Underground => return &[],
        };
        tiles.get(&t).map_or(&[], |s| s.as_slice())
    }

    fn is_on(&self, layer: Layer, t: TilePos) -> bool {
        !self.tracks_on(layer, t).is_empty()
    }

    /// マス `t` の上を高架が通っているか。坂の途中のマスも含む。
    pub fn is_under_viaduct(&self, t: TilePos) -> bool {
        self.is_on(Layer::Elevated, t)
    }

    /// 線路 `id` が坂か。
    pub fn is_ramp(&self, id: TrackId) -> bool {
        self.track(id)
            .is_some_and(|t| self.nodes[t.a].layer != self.nodes[t.b].layer)
    }

    /// マス `t` を、坂の途中が通るか。坂の両端のマスは含まない。
    pub fn is_ramp_tile(&self, t: TilePos) -> bool {
        self.tracks_on(Layer::Ground, t).iter().any(|id| {
            let tr = &self.tracks[*id];
            self.is_ramp(*id) && [tr.a, tr.b].iter().all(|n| self.nodes[*n].tile != t)
        })
    }

    /// 線路 `id` が、層 `layer` でふさぐマス。
    pub(super) fn tiles_on(&self, id: TrackId, layer: Layer) -> Vec<TilePos> {
        let line = self.track_line(id).expect("線路がない");
        let tr = &self.tracks[id];
        let ramp = self.is_ramp(id);
        if !ramp && tr.layer != layer {
            return Vec::new();
        }
        let away: SmallVec<[TilePos; 2]> = [tr.a, tr.b]
            .iter()
            .map(|n| &self.nodes[*n])
            .filter(|n| n.layer != layer)
            .map(|n| n.tile)
            .collect();
        line.tiles().filter(|t| !away.contains(t)).collect()
    }

    /// 高架のマスの索引を、線路から作り直す。書き出しには入れないので、読み戻したあとに呼ぶ。
    pub(super) fn restore_high(&mut self) {
        let ids: Vec<TrackId> = self.tracks().map(|(id, _)| id).collect();
        self.high.clear();
        for id in ids {
            for t in self.tiles_on(id, Layer::Elevated) {
                self.high.entry(t).or_default().push(id);
            }
        }
    }

    /// `line` を層 `layer` に引く計画。端が、もう一方の層の線路にだけ重なり、そのまま抜けられる向きなら坂でつなぐ。
    /// 抜けられない向きなら、上か下を通るだけとみなして坂を作らない。駅の線路の端には、いつも坂でつなぐ。
    pub fn plan_rail(&self, line: &Line, layer: Layer) -> RailPlan {
        let from = other(layer);
        let joins = |k: u64, out: (i64, i64)| {
            let t = line.tile(k);
            if self.is_on(layer, t)
                || !self.is_on(from, t)
                || self.is_ramp_tile(t)
                || (from == Layer::Ground && self.is_crossing(t))
            {
                return false;
            }
            if from == Layer::Ground && self.is_station_end(t) {
                return true;
            }
            let mut arms = self.arms_at(from, t);
            // もう一方の層の線路に沿って重なる線は、坂にせずに重なりとして断る
            if arms.contains(&heading_of(out)) {
                return false;
            }
            arms.push(heading_of(out));
            arms.len() <= MAX_TRACKS_PER_NODE && arms_ok(&arms)
        };
        let (dx, dy) = line.step;
        RailPlan {
            line: *line,
            layer,
            ramps: [joins(0, (dx, dy)), joins(line.len, (-dx, -dy))],
        }
    }

    /// 線路を引けるか確かめる。土地、道路、駅、施設とのかかわりは呼ぶ側で確かめる。
    /// `extra` は、ほかにノードを置く歩数（踏切の両隣）である。
    ///
    /// 上下に重なる線路どうしは、交わるだけならよいが、同じ 1 歩を通ることはできない。下の線路が見えなくなるためである。
    pub(crate) fn check_plan(
        &self,
        plan: &RailPlan,
        extra: &BTreeSet<u64>,
    ) -> Result<(), DenyReason> {
        let line = &plan.line;
        let (lo, hi) = plan.level().ok_or(DenyReason::RampTooShort)?;
        for k in 0..=line.len {
            let t = line.tile(k);
            let blocked = if plan.is_inside_ramp(k) {
                self.is_rail_tile(t) || self.is_under_viaduct(t)
            } else {
                (lo..=hi).contains(&k) && self.is_ramp_tile(t)
            };
            if blocked {
                return Err(DenyReason::RampBlocked);
            }
        }
        for k in 0..line.len {
            let (p, q) = (line.tile(k), line.tile(k + 1));
            let level = (lo..hi).contains(&k);
            for layer in [Layer::Ground, Layer::Elevated] {
                if self.shares_step(layer, p, q) {
                    return Err(DenyReason::Overlap);
                }
                if (layer == plan.layer || !level)
                    && line.is_diagonal()
                    && self.shares_step(layer, TilePos::new(q.x, p.y), TilePos::new(p.x, q.y))
                {
                    return Err(DenyReason::CornerCrossing);
                }
            }
        }
        let forward = heading_of(line.step);
        let back = heading_of((-line.step.0, -line.step.1));
        for (k, layer) in plan.nodes(self, extra) {
            let mut arms = self.arms_at(layer, line.tile(k));
            if k > 0 {
                arms.push(back);
            }
            if k < line.len {
                arms.push(forward);
            }
            if arms.len() > MAX_TRACKS_PER_NODE {
                return Err(DenyReason::RailTooManyBranches);
            }
            if !arms_ok(&arms) {
                return Err(DenyReason::RailTooSharp);
            }
        }
        Ok(())
    }

    /// 計画のとおりに線路を引く。途中で同じ層の線路に当たれば、そこで分けてつなぐ。長い区間には区切りのノードを置く。
    /// `extra` の歩数（踏切の両隣）にもノードを置く。引けないときは網を変えない。
    pub fn build_plan(&mut self, plan: &RailPlan, extra: &BTreeSet<u64>) -> Result<(), DenyReason> {
        self.check_plan(plan, extra)?;
        let line = &plan.line;
        let nodes: Vec<(u64, Layer, RailNodeId)> = plan
            .nodes(self, extra)
            .into_iter()
            .map(|(k, layer)| {
                let t = line.tile(k);
                let n = if let Some(n) = self.node_on(layer, t) {
                    n
                } else if let Some(id) = self.tracks_on(layer, t).first().copied() {
                    self.split_track(id, t)
                } else {
                    self.add_node(t, layer)
                };
                (k, layer, n)
            })
            .collect();
        let max = block_steps(line.is_diagonal());
        for w in nodes.windows(2) {
            let ((k0, layer, n0), (k1, next, n1)) = (w[0], w[1]);
            let len = k1 - k0;
            // 坂は途中で分けない
            let pieces = if layer == next { len.div_ceil(max) } else { 1 };
            let mut prev = n0;
            for i in 1..pieces {
                let n = self.add_node(line.tile(k0 + len * i / pieces), layer);
                self.add_track(prev, n);
                prev = n;
            }
            self.add_track(prev, n1);
        }
        self.refresh_lines(&BTreeSet::new());
        Ok(())
    }
}
