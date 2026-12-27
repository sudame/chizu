//! 路線の進路がない（`DenyReason::RailNoRoute`）ときに、線路のどこを直せばよいかを求める。読み取り用で、状態を変えない。

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use super::line::Vertex;
use super::{Rail, RailNodeId};
use crate::chunk::Layer;
use crate::command::Command;
use crate::network::Dir;
use crate::tile::TilePos;

/// 進路がない理由になった所。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteBlock {
    /// 線路が途切れている。つなげば届く所の、手前の端と先の端のマスを、出発の駅の側から順に並べる。
    Gaps(Vec<(TilePos, TilePos)>),
    /// 線路はつながっているが、列車が向きを変えるか、45 度より大きく曲がらないと通れない。その所のマス。
    Turns(Vec<TilePos>),
}

/// まっすぐ延ばしてつなげない端 1 つを、これだけ離れているのと同じに数える（1,000 分の 1 マス）。
/// 近くを並んで走る線路を渡り継ぐより、行き止まりどうしをまっすぐ結ぶほうを選ばせる。
const BEND_COST: i64 = 50_000;

/// 線路の組（つながった線路の集まり）2 つのあいだの、いちばんつなぎやすい所。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Joint {
    /// 離れている長さ（1,000 分の 1 マス）。まっすぐ延ばせない端には、その分を足す。
    cost: i64,
    from: TilePos,
    to: TilePos,
}

impl Rail {
    /// `command`（`CreateLine`、`ExtendLine`、`InsertLineStation`）が、進路がないので断られるなら、その理由になった所。
    /// 進路があるときと、ほかのコマンドは `None`。
    pub fn route_block(&self, command: &Command) -> Option<RouteBlock> {
        let (stations, looped) = self.command_stations(command)?;
        if stations.iter().any(|s| self.stations.get(*s).is_none()) {
            return None;
        }
        let leg = self.legs(&stations, looped).err()?;
        let groups = self.node_groups();
        let from = groups[&self.tracks[leg.starts[0].0].a];
        let to = groups[&self.tracks[leg.goal].a];
        if from == to {
            self.turns(&leg.starts, |v| {
                v.0 == leg.goal && leg.goal_dir.is_none_or(|d| d == v.1)
            })
            .map(RouteBlock::Turns)
        } else {
            self.gaps(&groups, from, to).map(RouteBlock::Gaps)
        }
    }

    /// ノードごとの、線路でつながった組の番号。
    fn node_groups(&self) -> BTreeMap<RailNodeId, usize> {
        let mut groups = BTreeMap::new();
        for (id, _) in self.nodes.iter() {
            if groups.contains_key(&id) {
                continue;
            }
            let group = groups.len();
            let mut stack = vec![id];
            while let Some(n) = stack.pop() {
                if groups.insert(n, group).is_none() {
                    for t in &self.nodes[n].tracks {
                        let t = &self.tracks[*t];
                        stack.extend([t.a, t.b]);
                    }
                }
            }
        }
        groups
    }

    /// 組 `from` から組 `to` まで、足す線路がいちばん短くなるように組を渡っていくときの、途切れた所。
    fn gaps(
        &self,
        groups: &BTreeMap<RailNodeId, usize>,
        from: usize,
        to: usize,
    ) -> Option<Vec<(TilePos, TilePos)>> {
        let mut joints = BTreeMap::<usize, BTreeMap<usize, Joint>>::new();
        // 交わらない 2 本の線路がいちばん近づく所の片方は、必ず線路の端（ノード）である
        for (n, node) in self.nodes.iter() {
            for (id, track) in self.tracks.iter() {
                let (g, h) = (groups[&n], groups[&track.a]);
                if g == h {
                    continue;
                }
                let line = self.track_line(id).expect("線路がない");
                let (sx, sy) = line.step;
                let along = (node.tile.x - line.start.x) * sx + (node.tile.y - line.start.y) * sy;
                let k = u64::try_from(along / (sx * sx + sy * sy)).unwrap_or(0);
                let at = line.tile(k.min(line.len));
                let (dx, dy) = (at.x - node.tile.x, at.y - node.tile.y);
                let apart = ((dx * dx + dy * dy) * 1_000_000).isqrt();
                if joints
                    .get(&g)
                    .and_then(|m| m.get(&h))
                    .is_some_and(|j| j.cost < apart)
                {
                    continue;
                }
                let bends = i64::from(!self.opens_toward(node.tile, at))
                    + i64::from(!self.opens_toward(at, node.tile));
                let cost = apart + bends * BEND_COST;
                for (g, h, from, to) in [(g, h, node.tile, at), (h, g, at, node.tile)] {
                    let joint = Joint { cost, from, to };
                    joints
                        .entry(g)
                        .or_default()
                        .entry(h)
                        .and_modify(|j| *j = (*j).min(joint))
                        .or_insert(joint);
                }
            }
        }
        let mut best = BTreeMap::from([(from, 0_i64)]);
        let mut came = BTreeMap::<usize, usize>::new();
        let mut heap = BinaryHeap::from([Reverse((0_i64, from))]);
        while let Some(Reverse((cost, g))) = heap.pop() {
            if g == to {
                break;
            }
            if best[&g] < cost {
                continue;
            }
            for (h, joint) in joints.get(&g).into_iter().flatten() {
                let next = cost + joint.cost;
                if best.get(h).is_none_or(|b| next < *b) {
                    best.insert(*h, next);
                    came.insert(*h, g);
                    heap.push(Reverse((next, *h)));
                }
            }
        }
        let mut out = Vec::new();
        let mut at = to;
        while at != from {
            let before = *came.get(&at)?;
            let joint = joints[&before][&at];
            out.push((joint.from, joint.to));
            at = before;
        }
        out.reverse();
        Some(out)
    }

    /// マス `end` が線路の行き止まりで、45 度までの曲がりで `toward` のほうへ延ばせるか。
    fn opens_toward(&self, end: TilePos, toward: TilePos) -> bool {
        [Layer::Ground, Layer::Elevated]
            .into_iter()
            .filter_map(|layer| self.node_on(layer, end))
            .any(|n| self.node_opens_toward(n, toward))
    }

    fn node_opens_toward(&self, n: RailNodeId, toward: TilePos) -> bool {
        let [only] = self.nodes[n].tracks[..] else {
            return false;
        };
        let end = self.nodes[n].tile;
        let track = &self.tracks[only];
        let other = self.nodes[if track.a == n { track.b } else { track.a }].tile;
        let (ox, oy) = ((end.x - other.x).signum(), (end.y - other.y).signum());
        let (vx, vy) = (toward.x - end.x, toward.y - end.y);
        let dot = ox * vx + oy * vy;
        dot > 0 && (ox * vy - oy * vx).abs() <= dot
    }

    /// `starts` から `goal` に当たる所まで、向きを変えてよいことにしてたどり、向きを変えるのがいちばん少ない
    /// （同じなら短い）進路で、向きを変えた所のマス。駅の線路で折り返すなら、駅の真ん中のマスにする。
    fn turns(&self, starts: &[Vertex], goal: impl Fn(Vertex) -> bool) -> Option<Vec<TilePos>> {
        let mut best = BTreeMap::<Vertex, (u32, i64)>::new();
        let mut came = BTreeMap::<Vertex, (Vertex, Option<TilePos>)>::new();
        let mut heap = BinaryHeap::new();
        for s in starts {
            best.insert(*s, (0, 0));
            heap.push(Reverse(((0, 0), s.0, s.1)));
        }
        while let Some(Reverse((cost, t, d))) = heap.pop() {
            let v = (t, d);
            if best[&v] < cost {
                continue;
            }
            if goal(v) && !starts.contains(&v) {
                let mut out = Vec::new();
                let mut cur = v;
                while let Some((p, turn)) = came.get(&cur) {
                    out.extend(*turn);
                    cur = *p;
                }
                out.reverse();
                return Some(out);
            }
            let (_, n) = self.ends(v);
            let through = self.successors(v);
            for next in &self.nodes[n].tracks {
                let dir = if self.tracks[*next].a == n {
                    Dir::Forward
                } else {
                    Dir::Backward
                };
                let w = (*next, dir);
                let turn = (!through.contains(&w)).then(|| self.turn_tile(n, v, w));
                let c = (
                    cost.0 + u32::from(turn.is_some()),
                    cost.1 + self.length(w.0),
                );
                if best.get(&w).is_none_or(|b| c < *b) {
                    best.insert(w, c);
                    came.insert(w, (v, turn));
                    heap.push(Reverse((c, w.0, w.1)));
                }
            }
        }
        None
    }

    fn turn_tile(&self, n: RailNodeId, from: Vertex, to: Vertex) -> TilePos {
        match self.tracks[from.0].station {
            Some(s) if from.0 == to.0 => {
                let area = self.stations.get(s).expect("駅がない").area;
                TilePos::new(
                    area.min.x.midpoint(area.max.x),
                    area.min.y.midpoint(area.max.y),
                )
            }
            _ => self.nodes[n].tile,
        }
    }
}
