//! 経路探索のグラフ。リンクを頂点、ノードでのつながりを辺にする。

use core::fmt;
use std::collections::BTreeMap;

use crate::command::{NodeId, RoadKind};
use crate::movement::crossing::{self, JAYWALK_DETOUR_MM};
use crate::movement::signal;
use crate::movement::turn_lane;
use crate::network::{
    Dir, FlowChange, LaneId, LaneMode, Line, LinkId, Network, NodeControl, SegmentId, SegmentKind,
};
use crate::rng::{GOLDEN_GAMMA, RngPurpose, mix_words, mix64};
use crate::tile::TilePos;
use crate::units::MmPerTick;

use super::Delays;

/// 歩く速さ（時速 5km）。
pub const WALK_SPEED: MmPerTick = MmPerTick(1_389);

/// 区間の種類ごとの車の最高速度。
pub fn speed_limit(kind: SegmentKind) -> MmPerTick {
    match kind {
        // 時速 40km、50km、60km、100km。
        SegmentKind::Road(RoadKind::Small) => MmPerTick(11_111),
        SegmentKind::Road(RoadKind::Medium | RoadKind::Bus) => MmPerTick(13_889),
        SegmentKind::Road(RoadKind::Large) => MmPerTick(16_667),
        SegmentKind::Highway => MmPerTick(27_778),
    }
}

/// 遅れを足したリンクの費用の上限が、自由に走れたときの所要時間の何倍か。
pub const DELAY_CAP_TIMES: u64 = 10;

/// 長さ `mm` を速さ `speed` で進む時間（ms）。端数は切り上げる。あふれたら `None` を返す。
fn travel_ms(mm: u64, speed: MmPerTick) -> Option<u64> {
    let speed = u64::try_from(speed.0).ok().filter(|s| *s > 0)?;
    Some(mm.checked_mul(1_000)?.div_ceil(speed))
}

/// `mm` を歩く時間（ms）。歩道のグラフのリンクの費用と同じ求め方である。
pub fn walk_ms(mm: u64) -> u64 {
    travel_ms(mm, WALK_SPEED).expect("歩く時間があふれた")
}

/// 網の中身が食い違っていて、グラフを作れない理由。
///
/// 道路を引く・消すコマンドで変えた網では起きない。読み戻した街の状態が、検査の値を通ったまま
/// 中身の整合を崩していたときに返す。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphError {
    /// ノードかリンクが指すノードがない。
    MissingNode(NodeId),
    /// ノードかリンクが指す区間がない。
    MissingSegment(SegmentId),
    /// 区間が指す車線がない。
    MissingLane(LaneId),
    /// ノードが、そのノードを端に持たない区間を指す。
    NodeNotOnSegment { node: NodeId, segment: SegmentId },
    /// 区間の両端が 8 方向の直線で結べない。
    NotStraight(SegmentId),
    /// 長さや所要時間、頂点や辺の数が収まらない。
    Overflow,
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GraphError::MissingNode(n) => write!(f, "ノード {n:?} がない"),
            GraphError::MissingSegment(s) => write!(f, "区間 {s:?} がない"),
            GraphError::MissingLane(l) => write!(f, "車線 {l:?} がない"),
            GraphError::NodeNotOnSegment { node, segment } => {
                write!(f, "ノード {node:?} は区間 {segment:?} の端でない")
            }
            GraphError::NotStraight(s) => write!(f, "区間 {s:?} の両端が 8 方向の直線で結べない"),
            GraphError::Overflow => write!(f, "グラフの大きさか費用があふれた"),
        }
    }
}

/// グラフを作る前に、[`Network`] の読み出しが panic しない網かを確かめる。
///
/// [`Network::links`] や [`Network::segment_line`] は網の整合を前提にしているので、
/// 先に区間の端のノード、区間の車線、ノードの区間を見ておく。
pub(crate) fn check(net: &Network) -> Result<(), GraphError> {
    for (id, seg) in net.segments() {
        segment_line(net, id)?;
        for l in &seg.lanes {
            net.lane(*l).ok_or(GraphError::MissingLane(*l))?;
        }
    }
    for (id, node) in net.nodes() {
        for s in &node.segments {
            let seg = net.segment(*s).ok_or(GraphError::MissingSegment(*s))?;
            if seg.a != id && seg.b != id {
                return Err(GraphError::NodeNotOnSegment {
                    node: id,
                    segment: *s,
                });
            }
        }
    }
    Ok(())
}

/// 区間の直線。[`Network::segment_line`] と同じだが、食い違いを `Err` で返す。
fn segment_line(net: &Network, id: SegmentId) -> Result<Line, GraphError> {
    let s = net.segment(id).ok_or(GraphError::MissingSegment(id))?;
    let tile = |n: NodeId| {
        net.node(n)
            .map(|n| n.tile())
            .ok_or(GraphError::MissingNode(n))
    };
    Line::straight(tile(s.a)?, tile(s.b)?).map_err(|_| GraphError::NotStraight(id))
}

fn to_u32(v: usize) -> Result<u32, GraphError> {
    u32::try_from(v).map_err(|_| GraphError::Overflow)
}

/// ノードでの車線どうしのつながり。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Connector {
    pub node: NodeId,
    pub from: LaneId,
    pub to: LaneId,
    /// 信号の段階。信号を入れるまでは 0 である。
    pub signal_group: u8,
}

/// 網の車線のつながりを、元の車線で引ける形にしたもの。並びは [`connectors`] と同じである。
#[derive(Clone, Debug)]
pub struct Connectors {
    all: Vec<Connector>,
    /// 車線の添え字ごとの、そこから出るつながりの始まりと終わり。車線は 1 つのノードにだけ着くので、
    /// 1 本の車線から出るつながりは並びの中で続いている。
    of_lane: Vec<(u32, u32)>,
}

impl Connectors {
    pub(crate) fn try_new(net: &Network) -> Result<Connectors, GraphError> {
        Connectors::of(try_connectors(net)?)
    }

    /// 並べてあるつながり `all` から作る。
    pub(crate) fn of(all: Vec<Connector>) -> Result<Connectors, GraphError> {
        debug_assert!(all.is_sorted());
        let mut of_lane = Vec::new();
        for (i, c) in all.iter().enumerate() {
            let slot = c.from.index as usize;
            if of_lane.len() <= slot {
                of_lane.resize(slot + 1, (0, 0));
            }
            let i = to_u32(i)?;
            let (start, end) = &mut of_lane[slot];
            if start == end {
                *start = i;
            }
            *end = i + 1;
        }
        Ok(Connectors { all, of_lane })
    }

    /// 車線 `from` から、それが着くノード `node` で出るつながり。
    pub fn from_lane(&self, node: NodeId, from: LaneId) -> &[Connector] {
        let (start, end) = self
            .of_lane
            .get(from.index as usize)
            .copied()
            .unwrap_or_default();
        let found = &self.all[start as usize..end as usize];
        // 網を変えたあとに添え字を使い回した、別の車線のつながりは返さない。
        match found.first() {
            Some(c) if (c.node, c.from) == (node, from) => found,
            _ => &[],
        }
    }
}

impl core::ops::Deref for Connectors {
    type Target = [Connector];

    fn deref(&self) -> &[Connector] {
        &self.all
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Edge {
    pub to: u32,
    /// 曲がるのにかかる費用（ms）。歩道で横断歩道を外した腕を越えるときのほかは 0 である（[`turn_cost`]）。
    pub cost: u64,
}

/// 1 つの手段のグラフ。頂点の番号はリンクの ID の順に振る。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Graph {
    mode: LaneMode,
    links: Vec<LinkId>,
    /// 区間の添え字と向き（[`link_slot`]）で引く頂点の番号。リンクのない所は `u32::MAX` である。
    by_segment: Vec<u32>,
    /// リンクの長さ（mm）。
    length: Vec<u64>,
    /// リンクを端から端まで通る費用（ms）。自由に走れたときの所要時間に、混み具合の遅れと信号の待ちの見込みを
    /// 足したもの（[`Graph::set_delays`]）。
    cost: Vec<u64>,
    /// 自由に走れたときの、リンクを端から端まで通る所要時間（ms）。
    free: Vec<u64>,
    /// 費用のうち、リンクの終わりの交差点の信号で待つ時間の見込み（ms）。信号がなければ 0 である。歩道では 0 にする。
    /// 測った遅れのあるリンクでは、見込みが遅れを超えた分だけにする。遅れと一緒に求め直す（[`Graph::set_delays`]）。
    signal_wait: Vec<u64>,
    /// 頂点ごとの、終わりの交差点（`junctions` の番号）と、その交差点に入る腕の軸。車のリンクで、終わりのノードが
    /// 交差点のときだけ持つ。
    arm: Vec<Option<(u32, u8)>>,
    /// 交差点ごとの、腕のある軸と、信号があるか。信号は網の版を上げずに置いたり外したりするので、グラフを
    /// 作り直さずに書き換える（[`Graph::set_signals`]）。
    junctions: Vec<Junction>,
    /// 頂点ごとの、強く連結な成分の番号。
    component: Vec<u32>,
    /// 成分ごとの頂点の数。
    component_len: Vec<u32>,
    /// 頂点ごとの、辺の向きを見ずにつながる成分の番号。離れた道路どうしは違う番号になる。
    island: Vec<u32>,
    /// リンクの終わりのノードのマス。ヒューリスティックに使う。
    end_tile: Vec<TilePos>,
    /// リンクの通る直線の向きと位置を混ぜた値。同じ直線の上のリンクは、区間や進む向きが違っても同じ値になる。
    /// 費用の同じ経路から 1 本を選ぶときの順に使う（[`Graph::rank`]）。
    street: Vec<u64>,
    /// 頂点 `v` から出る辺は `edges[edge_start[v]..edge_start[v + 1]]` で、行き先の番号の順に並ぶ。
    edge_start: Vec<u32>,
    edges: Vec<Edge>,
    /// 曲がるのに費用のかかる辺があるか。
    turn_costs: bool,
    /// 頂点 `v` に入る辺。`to` は元の頂点で、元の頂点の番号の順に並ぶ。
    rev_start: Vec<u32>,
    rev_edges: Vec<Edge>,
    /// グラフの中でいちばん速いリンクの速さ。
    max_speed: MmPerTick,
}

/// 信号の待ちの見込みを求めるための、交差点の様子。
#[derive(Clone, Debug, PartialEq, Eq)]
struct Junction {
    node: NodeId,
    axes: [bool; 4],
    signal: bool,
}

/// [`Graph::by_segment`] の中の、リンクの場所。
fn link_slot(link: LinkId) -> usize {
    link.segment.index as usize * 2 + link.dir as usize
}

/// リンクの始まりと終わりのノード。
fn link_ends(net: &Network, link: LinkId) -> Result<(NodeId, NodeId), GraphError> {
    let s = net
        .segment(link.segment)
        .ok_or(GraphError::MissingSegment(link.segment))?;
    Ok(match link.dir {
        Dir::Forward => (s.a, s.b),
        Dir::Backward => (s.b, s.a),
    })
}

/// ノード `n` から出る、手段 `mode` のリンク。区間の ID の順に並ぶ。
fn departures(net: &Network, n: NodeId, mode: LaneMode) -> Result<Vec<LinkId>, GraphError> {
    let node = net.node(n).ok_or(GraphError::MissingNode(n))?;
    let mut out = Vec::new();
    for s in &node.segments {
        let seg = net.segment(*s).ok_or(GraphError::MissingSegment(*s))?;
        let dir = if seg.a == n {
            Dir::Forward
        } else {
            Dir::Backward
        };
        let link = LinkId {
            segment: *s,
            dir,
            mode,
        };
        if net.link_lanes(link).next().is_some() {
            out.push(link);
        }
    }
    Ok(out)
}

/// ノード `n` で、`from` から `to` へ曲がる費用（ms）。歩道では、横断歩道を外した腕を、ほかに回れずに越える
/// 1 本ごとに、[`JAYWALK_DETOUR_MM`] を歩く時間を足す（`movement::crossing`）。車は 0 である。
fn turn_cost(net: &Network, n: NodeId, from: LinkId, to: LinkId) -> Result<u64, GraphError> {
    if from.mode != LaneMode::Sidewalk {
        return Ok(0);
    }
    let count = crossing::removed_crossings(net, n, from.segment, None, to.segment);
    let per = travel_ms(JAYWALK_DETOUR_MM, WALK_SPEED).ok_or(GraphError::Overflow)?;
    u64::try_from(count)
        .ok()
        .and_then(|c| c.checked_mul(per))
        .ok_or(GraphError::Overflow)
}

/// ノード `n` で、`from` から曲がり先 `to` に進めるか。車は行き止まりでだけ折り返せる。
/// ただし「外の世界」ノードは出入りする所なので、車はそこで折り返さない。歩行者はどこでも折り返せる。
fn may_turn(
    net: &Network,
    n: NodeId,
    from: LinkId,
    to: LinkId,
    out_count: usize,
) -> Result<bool, GraphError> {
    let outside = net.node(n).ok_or(GraphError::MissingNode(n))?.outside;
    let dead_end = out_count == 1 && !outside;
    Ok(from.segment != to.segment || from.mode == LaneMode::Sidewalk || dead_end)
}

impl Graph {
    /// 網から手段 `mode` のグラフを作る。網の中身が食い違っていたら panic する。
    /// 道路を引く・消すコマンドで変えた網は食い違わないので、ふだんはこちらを使う。
    pub fn build(net: &Network, mode: LaneMode) -> Graph {
        Graph::try_build(net, mode).expect("網の中身が食い違っている")
    }

    /// 網から手段 `mode` のグラフを作る。網の中身が食い違っていたら `Err` を返す。
    pub fn try_build(net: &Network, mode: LaneMode) -> Result<Graph, GraphError> {
        check(net)?;
        let links: Vec<LinkId> = net.links().filter(|l| l.mode == mode).collect();
        let mut cost = Vec::with_capacity(links.len());
        let mut lengths = Vec::with_capacity(links.len());
        let mut end_tile = Vec::with_capacity(links.len());
        let mut street = Vec::with_capacity(links.len());
        let mut max_speed = MmPerTick(1);
        for l in &links {
            let seg = net
                .segment(l.segment)
                .ok_or(GraphError::MissingSegment(l.segment))?;
            let speed = match mode {
                LaneMode::Car => speed_limit(seg.kind),
                LaneMode::Sidewalk => WALK_SPEED,
            };
            max_speed = max_speed.max(speed);
            let line = segment_line(net, l.segment)?;
            street.push(street_of(&line));
            let length = line
                .checked_length()
                .and_then(|m| u64::try_from(m.0).ok())
                .ok_or(GraphError::Overflow)?;
            lengths.push(length);
            cost.push(travel_ms(length, speed).ok_or(GraphError::Overflow)?);
            let end = link_ends(net, *l)?.1;
            end_tile.push(net.node(end).ok_or(GraphError::MissingNode(end))?.tile());
        }
        let mut edge_start = Vec::with_capacity(links.len() + 1);
        let mut edges = Vec::new();
        edge_start.push(0);
        for l in &links {
            let node = link_ends(net, *l)?.1;
            let out = departures(net, node, mode)?;
            for to in &out {
                if may_turn(net, node, *l, *to, out.len())? {
                    let cost = turn_cost(net, node, *l, *to)?;
                    let to = links
                        .binary_search(to)
                        .map_err(|_| GraphError::MissingSegment(to.segment))?;
                    edges.push(Edge {
                        to: to_u32(to)?,
                        cost,
                    });
                }
            }
            edge_start.push(to_u32(edges.len())?);
        }
        let (rev_start, rev_edges) = reverse(&edge_start, &edges);
        let (component, component_len) = components(&edge_start, &edges);
        let island = islands(&edge_start, &edges);
        let (arm, junctions) = junction_arms(net, mode, &links)?;
        let signal_wait = vec![0; links.len()];
        let mut by_segment = Vec::new();
        for (v, l) in links.iter().enumerate() {
            let slot = link_slot(*l);
            if by_segment.len() <= slot {
                by_segment.resize(slot + 1, u32::MAX);
            }
            by_segment[slot] = to_u32(v)?;
        }
        let mut g = Graph {
            by_segment,
            length: lengths,
            component,
            component_len,
            island,
            mode,
            links,
            free: cost.clone(),
            cost,
            signal_wait,
            arm,
            junctions,
            end_tile,
            street,
            edge_start,
            turn_costs: edges.iter().any(|e| e.cost > 0),
            edges,
            rev_start,
            rev_edges,
            max_speed,
        };
        g.set_delays(&Delays::default());
        Ok(g)
    }

    pub fn mode(&self) -> LaneMode {
        self.mode
    }

    pub fn vertex_count(&self) -> usize {
        self.links.len()
    }

    pub(crate) fn vertex(&self, link: LinkId) -> Option<u32> {
        let v = *self.by_segment.get(link_slot(link))?;
        (*self.links.get(v as usize)? == link).then_some(v)
    }

    pub(crate) fn link(&self, v: u32) -> LinkId {
        self.links[v as usize]
    }

    /// 経路の候補 `variant` で、費用の同じ経路から 1 本を選ぶときの頂点 `v` の順。小さいほうを選ぶ。
    /// 同じ直線の上のリンクは同じ順になるので、まっすぐ進む経路が選ばれやすい。
    pub(crate) fn rank(&self, variant: u8, v: u32) -> u64 {
        // 直線の値はすでに混ぜてあるので、候補ごとの値を 1 回混ぜるだけにする。経路を取り出すたびに呼ぶため軽くしておく。
        let salt = (u64::from(variant) + 1).wrapping_mul(GOLDEN_GAMMA);
        mix64(self.street[v as usize] ^ salt)
    }

    /// リンクの費用を、自由に走れたときの所要時間に、`delays` の遅れと信号の待ちの見込みを足したものにする（設計 5.3）。
    /// 自由に走れたときの所要時間と遅れの和は、自由に走れたときの [`DELAY_CAP_TIMES`] 倍までに収める（設計 3.4）。信号の待ちの見込みは、
    /// ほかの軸の腕の忙しさ（[`Delays::busy`]）から求め（[`signal::expected_wait_ms`]）、この上限の外で足す。
    /// ただし、抜けた台数から測った遅れ（[`Delay::measured`](super::Delay::measured)）は信号で待った時間を含むので、
    /// 見込みと長いほうだけにする。グラフにないリンクの遅れは捨てる。費用は下がらないので、ヒューリスティックは
    /// 下限のままである。
    /// 費用が変わったら `true` を返す。
    pub(crate) fn set_delays(&mut self, delays: &Delays) -> bool {
        let before = self.cost.clone();
        self.set_signal_waits(delays);
        for v in 0..self.cost.len() {
            self.cost[v] = self.free[v].saturating_add(self.signal_wait[v]);
        }
        for (link, d) in delays.iter() {
            if let Some(v) = self.vertex(link) {
                let v = v as usize;
                let cap = self.free[v].saturating_mul(DELAY_CAP_TIMES - 1);
                let queue = d.ms.min(cap);
                if d.measured {
                    self.signal_wait[v] = self.signal_wait[v].saturating_sub(queue);
                }
                self.cost[v] = self.free[v]
                    .saturating_add(queue)
                    .saturating_add(self.signal_wait[v]);
            }
        }
        self.cost != before
    }

    /// 信号のある交差点へ向かうリンクの、信号の待ちの見込みを `delays` の忙しさから求め直す。
    /// 向き合う 2 つの腕は同じ青で進み、感応式の信号は、どちらかの腕に車が来ているあいだ青を続ける。そこで、
    /// 軸の忙しさは、腕に車の来る時間が互いに関わりないとして、どちらかの腕に車が来ている割合
    /// `1 − (1 − a)(1 − b)` にする。
    fn set_signal_waits(&mut self, delays: &Delays) {
        let mut need = vec![[0_u64; 4]; self.junctions.len()];
        for (link, busy) in delays.busy() {
            let Some((j, axis)) = self.vertex(link).and_then(|v| self.arm[v as usize]) else {
                continue;
            };
            // 読み戻した保存データの値が 1000 を超えていても、引き算が下にあふれないよう千分率に収める。
            let busy = busy.min(1_000);
            let n = &mut need[j as usize][usize::from(axis)];
            *n = *n + busy - *n * busy / 1_000;
        }
        for (v, arm) in self.arm.iter().enumerate() {
            self.signal_wait[v] = match arm {
                Some((j, axis)) if self.junctions[*j as usize].signal => {
                    let j = *j as usize;
                    signal::expected_wait_ms(self.junctions[j].axes, *axis, need[j])
                }
                _ => 0,
            };
        }
    }

    /// 網 `net` のいまの信号を読み直す。変わったら `true` を返す。費用は変えないので、続けて
    /// [`Graph::set_delays`] を呼ぶ。グラフを作ったときと同じ版の網に使う。
    pub(crate) fn set_signals(&mut self, net: &Network) -> bool {
        let mut changed = false;
        for j in &mut self.junctions {
            let signal = net
                .node(j.node)
                .is_some_and(|n| n.control == NodeControl::Signal);
            changed |= signal != j.signal;
            j.signal = signal;
        }
        changed
    }

    /// リンク `link` の費用（[`Graph::link_cost`]）のうち、終わりの交差点の信号で待つ時間の見込み（ms）。
    pub fn signal_wait(&self, link: LinkId) -> Option<u64> {
        self.vertex(link).map(|v| self.signal_wait[v as usize])
    }

    /// リンク `from` の終わりからリンク `to` へ、必ず経路があると言えるか。同じ強く連結な成分にあれば
    /// 経路がある。`from` と `to` が同じなら、出て戻ってくる輪があるときだけ `true` を返す。
    /// `false` は「ない」ではなく「ここでは分からない」で、探して確かめる。
    pub(crate) fn surely_connected(&self, from: LinkId, to: LinkId) -> bool {
        let (Some(a), Some(b)) = (self.vertex(from), self.vertex(to)) else {
            return false;
        };
        let c = self.component[a as usize];
        c == self.component[b as usize] && (a != b || self.component_len[c as usize] > 1)
    }

    /// リンク `from` からリンク `to` へ、必ず経路がないと言えるか。`false` は「ある」ではなく
    /// 「ここでは分からない」で、探して確かめる。
    ///
    /// 経路のない組を探すと、出発からたどれる頂点をすべて広げてから諦めるので、ある組を探すよりずっと重い。
    /// 離れた道路どうしなら経路はない。強く連結な成分の番号は、たどった先の成分ほど小さく付くので
    /// （[`components`]）、番号が大きい成分へもたどり着けない。
    pub(crate) fn surely_disconnected(&self, from: LinkId, to: LinkId) -> bool {
        let (Some(a), Some(b)) = (self.vertex(from), self.vertex(to)) else {
            return false;
        };
        let (a, b) = (a as usize, b as usize);
        self.island[a] != self.island[b] || self.component[b] > self.component[a]
    }

    /// リンクの長さ（mm）。
    pub(crate) fn link_length(&self, link: LinkId) -> Option<u64> {
        self.vertex(link).map(|v| self.length[v as usize])
    }

    /// リンクを端から端まで通る費用（ms）。
    pub fn link_cost(&self, link: LinkId) -> Option<u64> {
        self.vertex(link).map(|v| self.cost[v as usize])
    }

    /// 曲がるのに費用のかかる辺があるか。なければ、経路の費用はリンクの費用の和である。
    pub(crate) fn has_turn_costs(&self) -> bool {
        self.turn_costs
    }

    pub(crate) fn cost(&self, v: u32) -> u64 {
        self.cost[v as usize]
    }

    pub(crate) fn edges(&self, v: u32) -> &[Edge] {
        let v = v as usize;
        &self.edges[self.edge_start[v] as usize..self.edge_start[v + 1] as usize]
    }

    /// 頂点 `v` に入る辺。`to` は元の頂点である。
    pub(crate) fn rev_edges(&self, v: u32) -> &[Edge] {
        let v = v as usize;
        &self.rev_edges[self.rev_start[v] as usize..self.rev_start[v + 1] as usize]
    }

    /// いちばん大きい、強く連結な成分の頂点を、番号の順に返す。
    pub(crate) fn main_component(&self) -> Vec<u32> {
        let sizes = (0_u32..).zip(&self.component_len);
        let main = sizes.max_by_key(|(_, n)| **n).map(|(c, _)| c);
        (0..)
            .zip(&self.component)
            .filter(|(_, c)| Some(**c) == main)
            .map(|(v, _)| v)
            .collect()
    }

    /// 頂点 `v` を出てから頂点 `target` を通り終えるまでの費用の下限。
    ///
    /// 区間は 8 方向の直線なので、2 つのノードのあいだの道のりは 8 方向の距離（オクタイル）より
    /// 短くならない。それをいちばん速いリンクの速さで割り、切り捨てる。
    pub(crate) fn heuristic(&self, v: u32, target: u32) -> u64 {
        let (p, q) = (self.end_tile[v as usize], self.end_tile[target as usize]);
        let dx = p.x.abs_diff(q.x);
        let dy = p.y.abs_diff(q.y);
        let (diag, straight) = (dx.min(dy), dx.max(dy) - dx.min(dy));
        let mm = diag
            .checked_mul(crate::network::DIAGONAL_TILE_MM as u64)
            .and_then(|d| {
                straight
                    .checked_mul(crate::network::TILE_MM as u64)
                    .and_then(|s| s.checked_add(d))
            })
            .expect("距離があふれた");
        let speed = u64::try_from(self.max_speed.0).expect("速さが負");
        mm.checked_mul(1_000).expect("所要時間があふれた") / speed
    }
}

/// 網 `net` の区間を `changes` のとおりに変えると、車で行き来できなくなる所ができるか。
///
/// 車で互いに行き来できた区間どうしと、街の外から来られた区間、街の外へ出られた区間が、変えたあともそうであるかを
/// 見る（[`Reach`]）。向きがなくなるリンクは、同じ区間に残る逆向きのリンクに置き換えて見るので、その区間に面した
/// 建物に出入りできなくなることも見つかる。
pub fn strands_cars(net: &Network, changes: &[FlowChange]) -> bool {
    let mut after = net.clone();
    let ids = after.change_one_way(changes);
    let renamed: BTreeMap<SegmentId, SegmentId> =
        changes.iter().map(|c| c.segment).zip(ids).collect();
    let (old, new) = (Reach::of(net), Reach::of(&after));
    let mut kept = BTreeMap::new();
    old.graph.links.iter().enumerate().any(|(v, l)| {
        let segment = renamed.get(&l.segment).copied().unwrap_or(l.segment);
        let dir = after.one_way(segment).unwrap_or(l.dir);
        let moved = new.graph.vertex(LinkId { segment, dir, ..*l });
        let w = moved.expect("変えたあとの車のリンクがない") as usize;
        let now = new.component[w];
        *kept.entry(old.component[v]).or_insert(now) != now
            || old.from_outside[v] && !new.from_outside[w]
            || old.to_outside[v] && !new.to_outside[w]
    })
}

/// 車のリンクどうしの行き来。道路に面した建物に停まった車は、どちらの向きにも出られるので、両方の向きに通る道路の
/// 2 本のリンクは、互いに行き来できるとみなす。
struct Reach {
    graph: Graph,
    /// 頂点ごとの、互いに行き来できるリンクの集まりの番号。
    component: Vec<u32>,
    /// 頂点ごとの、街の外から来られるか。
    from_outside: Vec<bool>,
    /// 頂点ごとの、街の外へ出られるか。
    to_outside: Vec<bool>,
}

impl Reach {
    fn of(net: &Network) -> Reach {
        let graph = Graph::build(net, LaneMode::Car);
        let mut start = vec![0];
        let mut edges = Vec::new();
        for (v, l) in (0..).zip(&graph.links) {
            edges.extend_from_slice(graph.edges(v));
            let road = net
                .segment(l.segment)
                .is_some_and(|s| s.kind != SegmentKind::Highway);
            let back = LinkId {
                dir: l.dir.reversed(),
                ..*l
            };
            let back = graph.vertex(back).filter(|_| road);
            edges.extend(back.map(|to| Edge { to, cost: 0 }));
            start.push(u32::try_from(edges.len()).expect("辺が u32 に収まらない"));
        }
        let (rev_start, rev_edges) = reverse(&start, &edges);
        let outside = |inward: bool| -> Vec<bool> {
            let at = |l: &LinkId| {
                let (from, to) = link_ends(net, *l).expect("網の中身が食い違っている");
                let end = if inward { from } else { to };
                net.node(end).is_some_and(|n| n.outside)
            };
            graph.links.iter().map(at).collect()
        };
        Reach {
            component: components(&start, &edges).0,
            from_outside: spread(&start, &edges, outside(true)),
            to_outside: spread(&rev_start, &rev_edges, outside(false)),
            graph,
        }
    }
}

/// `seen` の頂点から辺をたどって着ける頂点を、すべて `seen` に足す。
fn spread(start: &[u32], edges: &[Edge], mut seen: Vec<bool>) -> Vec<bool> {
    let mut work: Vec<usize> = (0..seen.len()).filter(|v| seen[*v]).collect();
    while let Some(v) = work.pop() {
        for e in &edges[start[v] as usize..start[v + 1] as usize] {
            let to = e.to as usize;
            if !std::mem::replace(&mut seen[to], true) {
                work.push(to);
            }
        }
    }
    seen
}

/// リンク `links` ごとの、終わりの交差点と、その交差点に入る腕の軸。交差点はノードの順に並べる。
/// 歩道は信号の待ちを費用に入れないので、どのリンクも持たない。
#[allow(clippy::type_complexity)]
fn junction_arms(
    net: &Network,
    mode: LaneMode,
    links: &[LinkId],
) -> Result<(Vec<Option<(u32, u8)>>, Vec<Junction>), GraphError> {
    let mut arm = vec![None; links.len()];
    let mut junctions: Vec<Junction> = Vec::new();
    if mode != LaneMode::Car {
        return Ok((arm, junctions));
    }
    for (id, node) in net.nodes() {
        if let Some(axes) = signal::junction_axes(net, id) {
            junctions.push(Junction {
                node: id,
                axes,
                signal: node.control == NodeControl::Signal,
            });
        }
    }
    junctions.sort_unstable_by_key(|j| j.node);
    for (v, l) in links.iter().enumerate() {
        let end = link_ends(net, *l)?.1;
        let Ok(j) = junctions.binary_search_by_key(&end, |j| j.node) else {
            continue;
        };
        let axis =
            signal::arm_axis(net, end, l.segment).ok_or(GraphError::NotStraight(l.segment))?;
        arm[v] = Some((to_u32(j)?, axis));
    }
    Ok((arm, junctions))
}

/// 直線 `line` の向きと位置を混ぜた値。逆向きに引いた直線と、同じ直線の上にある別の区間も同じ値になる。
fn street_of(line: &Line) -> u64 {
    // 向きを x が正（x が 0 なら y が正）にそろえ、向きに直交する座標を位置にする。
    let (sx, sy) = if line.step.0 < 0 || (line.step.0 == 0 && line.step.1 < 0) {
        (-line.step.0, -line.step.1)
    } else {
        line.step
    };
    let p = line.start;
    let at = match (sx, sy) {
        (0, _) => p.x,
        (_, 0) => p.y,
        (_, 1) => p.y - p.x,
        _ => p.y + p.x,
    };
    // 2 の補数のビットをそのまま使う。
    let (dir, at) = ((sx + 1) * 3 + (sy + 1), at as u64);
    mix_words(0, RngPurpose::RouteVariant, &[dir as u64, at])
}

/// 辺の向きを逆にした CSR。元の頂点を番号の順になめるので、入る辺は元の頂点の順に並ぶ。
fn reverse(start: &[u32], edges: &[Edge]) -> (Vec<u32>, Vec<Edge>) {
    let n = start.len() - 1;
    let mut rev_start = vec![0_u32; n + 1];
    for e in edges {
        rev_start[e.to as usize + 1] += 1;
    }
    for v in 0..n {
        rev_start[v + 1] += rev_start[v];
    }
    let mut fill: Vec<u32> = rev_start[..n].to_vec();
    let mut rev = vec![Edge { to: 0, cost: 0 }; edges.len()];
    for u in 0..n {
        for e in &edges[start[u] as usize..start[u + 1] as usize] {
            let at = &mut fill[e.to as usize];
            rev[*at as usize] = Edge {
                to: u32::try_from(u).expect("頂点が u32 に収まらない"),
                cost: e.cost,
            };
            *at += 1;
        }
    }
    (rev_start, rev)
}

/// ノードでの車線のつながりを作る。ノード、元の車線、先の車線の順に並ぶ。
///
/// リンクの車線は区間に並べた順に番号を振り、先の車線 `j` には元の車線 `min(j, 元の数 - 1)` を、
/// 先の車線より多い元の車線には先の最後の車線をつなぐ。どの車線も 1 本以上につながる。
/// 網の中身が食い違っていたら panic する。
pub fn connectors(net: &Network) -> Vec<Connector> {
    try_connectors(net).expect("網の中身が食い違っている")
}

/// [`connectors`] と同じだが、網の中身が食い違っていたら `Err` を返す。
pub fn try_connectors(net: &Network) -> Result<Vec<Connector>, GraphError> {
    check(net)?;
    let mut out = Vec::new();
    for mode in [LaneMode::Car, LaneMode::Sidewalk] {
        for from in net.links().filter(|l| l.mode == mode) {
            let node = link_ends(net, from)?.1;
            let next = departures(net, node, mode)?;
            let from_lanes: Vec<LaneId> = net.link_lanes(from).collect();
            let turn = net.turn_lane(from);
            for to in &next {
                if !may_turn(net, node, from, *to, next.len())? {
                    continue;
                }
                let to_lanes: Vec<LaneId> = net.link_lanes(*to).collect();
                // 右折レーンのある腕では、右折レーンと、そこへ移る中央寄りの車線からだけ右へ曲がる。
                let side = turn.filter(|_| turn_lane::is_right(net, from, *to));
                let from_lanes = match side {
                    // バスだけの車線からは、バスがそのまま曲がる。
                    Some(_) if !net.has_bus_lane(from) => &from_lanes[from_lanes.len() - 1..],
                    _ => &from_lanes[..],
                };
                out.extend(side.into_iter().flat_map(|l| {
                    to_lanes.iter().map(move |j| Connector {
                        node,
                        from: l,
                        to: *j,
                        signal_group: 0,
                    })
                }));
                let last_from = from_lanes.len() - 1;
                let last_to = to_lanes.len() - 1;
                let pairs = (0..to_lanes.len())
                    .map(|j| (j.min(last_from), j))
                    .chain((to_lanes.len()..from_lanes.len()).map(|i| (i, last_to)));
                out.extend(pairs.map(|(i, j)| Connector {
                    node,
                    from: from_lanes[i],
                    to: to_lanes[j],
                    signal_group: 0,
                }));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// 辺の向きを見ずにつながる成分の番号を、頂点ごとに求める。
fn islands(edge_start: &[u32], edges: &[Edge]) -> Vec<u32> {
    let mut parent: Vec<u32> = (0..edge_start.len() as u32 - 1).collect();
    fn root(parent: &mut [u32], mut v: u32) -> u32 {
        while parent[v as usize] != v {
            parent[v as usize] = parent[parent[v as usize] as usize];
            v = parent[v as usize];
        }
        v
    }
    for v in 0..parent.len() {
        for e in &edges[edge_start[v] as usize..edge_start[v + 1] as usize] {
            let (a, b) = (root(&mut parent, v as u32), root(&mut parent, e.to));
            // 番号の大きいほうを小さいほうへつなぐ。
            parent[a.max(b) as usize] = a.min(b);
        }
    }
    (0..parent.len() as u32)
        .map(|v| root(&mut parent, v))
        .collect()
}

/// 強く連結な成分を、Tarjan の方法で求める。再帰を使わず、頂点の番号の順に始める。
/// 頂点ごとの成分の番号と、成分ごとの頂点の数を返す。
fn components(edge_start: &[u32], edges: &[Edge]) -> (Vec<u32>, Vec<u32>) {
    let n = edge_start.len() - 1;
    const NONE: u32 = u32::MAX;
    let mut index = vec![NONE; n];
    let mut low = vec![0_u32; n];
    let mut on_stack = vec![false; n];
    let mut stack: Vec<u32> = Vec::new();
    let mut component = vec![NONE; n];
    let mut lens: Vec<u32> = Vec::new();
    let mut next = 0_u32;
    // (頂点, 次に見る辺の位置)
    let mut work: Vec<(u32, u32)> = Vec::new();
    for root in 0..n {
        if index[root] != NONE {
            continue;
        }
        work.push((root as u32, edge_start[root]));
        index[root] = next;
        low[root] = next;
        next += 1;
        stack.push(root as u32);
        on_stack[root] = true;
        while let Some(&mut (v, ref mut e)) = work.last_mut() {
            let vu = v as usize;
            if *e < edge_start[vu + 1] {
                let w = edges[*e as usize].to as usize;
                *e += 1;
                if index[w] == NONE {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w as u32);
                    on_stack[w] = true;
                    work.push((w as u32, edge_start[w]));
                } else if on_stack[w] {
                    low[vu] = low[vu].min(index[w]);
                }
                continue;
            }
            work.pop();
            if let Some(&(p, _)) = work.last() {
                low[p as usize] = low[p as usize].min(low[vu]);
            }
            if low[vu] == index[vu] {
                let id = u32::try_from(lens.len()).expect("成分の数が u32 に収まらない");
                let mut len = 0_u32;
                loop {
                    let w = stack.pop().expect("成分の頂点がない") as usize;
                    on_stack[w] = false;
                    component[w] = id;
                    len += 1;
                    if w == vu {
                        break;
                    }
                }
                lens.push(len);
            }
        }
    }
    (component, lens)
}
