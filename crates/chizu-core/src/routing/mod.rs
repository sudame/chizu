//! 経路探索。
//!
//! 網から車と歩行者のグラフを作り、A* か、根を共有する依頼を束ねた 1 対多の探索で解く。
//! 網が変わったら [`Router::rebuild`] でグラフを作り直し、覚えた結果も捨てる。探索の結果は状態に入れない。同じ網と同じ依頼からは、
//! 覚えた結果の有無やスレッドの数に関わらず同じ経路を返す。
//!
//! 碁盤の目の街には、費用の同じ経路がたくさんある。全員が同じ 1 本を選ぶと、その道だけが混む。そこで車の経路は、
//! 1 回の探索から費用の同じ経路を [`ROUTE_VARIANTS`] 本の候補として取り出し、依頼の `variant` で選ぶ。
//! 費用は変えないので、ヒューリスティックは下限のままで、覚える結果の数も探す回数も変わらない。

mod astar;
mod cache;
mod delay;
mod graph;
mod landmarks;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Arc;

use smallvec::SmallVec;

#[cfg(feature = "parallel")]
use rayon::prelude::*;

use astar::{Marks, astar_near, extract, search_many};
pub use astar::{Route, Scratch, Toward, astar, astar_variants, one_to_many, reach_within};
use cache::Cache;
pub use delay::{Delay, Delays};
pub(crate) use graph::check;
pub(crate) use graph::strands_cars;
pub use graph::{
    Connector, Connectors, Graph, GraphError, WALK_SPEED, connectors, speed_limit, try_connectors,
    walk_ms,
};
use landmarks::Landmarks;

use crate::movement::Ahead;
use crate::network::{LaneMode, LinkId, Network};
use crate::units::LaneOffset;

/// 1 日を分ける時間帯の数。重みは時間帯ごとに写す。
pub const TIME_BANDS: u8 = 96;

/// 1 つの時間帯の tick 数。
pub const BAND_TICKS: u64 = crate::clock::TICKS_PER_DAY / TIME_BANDS as u64;

/// 1 対多の探索に束ねる依頼の数の既定の下限。これより少ない組は A* で解く。
pub const DEFAULT_BUNDLE_MIN: usize = 4;

/// 1 つの組の経路を、スレッドに分けて取り出し始める依頼の数。
#[cfg(feature = "parallel")]
const PARALLEL_EXTRACT_MIN: usize = 256;

/// 探索をスレッドに分け始める仕事の数。1 件の探索は数十マイクロ秒なので、これより少ないと、待っている
/// スレッドを起こす手間のほうが大きい。
#[cfg(feature = "parallel")]
const PARALLEL_JOBS_MIN: usize = 4;

/// 覚えておく結果の大きさの既定の上限。経路のリンクの数の和で数え、鍵ごとに 1 を足す。共有した経路は 1 回だけ数える。
/// 超えそうになったら、新しい結果を入れる前に全部捨てる。鍵の数で数えないのは、車の鍵が最大で
/// [`ROUTE_VARIANTS`] 本の経路を持ち、鍵あたりの大きさが鍵によって大きく違うためである。
pub const DEFAULT_CACHE_LIMIT: usize = 1 << 22;

/// 費用が変わってから、目印の表（[`Landmarks`]）を作るまでに探す依頼の数。表を作るにはグラフ全体を何度も広げるので、
/// 道路を続けて引いているあいだのように、少し探しただけで費用が変わるときは作らない。
const LANDMARKS_AFTER: usize = 256;

/// 経路があるかを覚える数の上限。超えそうになったら、先に全部捨てる。
const REACH_LIMIT: usize = 1 << 18;

/// 車の経路の、費用の同じ経路から選ぶ候補の数。
pub const ROUTE_VARIANTS: u8 = 8;

/// 手段 `mode` の経路の候補の数。歩く経路は散らさず、1 本にする。
pub fn variants_of(mode: LaneMode) -> u8 {
    match mode {
        LaneMode::Car => ROUTE_VARIANTS,
        LaneMode::Sidewalk => 1,
    }
}

/// 探索の依頼。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RouteRequest {
    pub from: LinkId,
    pub to: LinkId,
    /// 車で探すなら `Car`、歩いて探すなら `Sidewalk`。
    pub mode: LaneMode,
    /// 費用の同じ経路のうち、どの候補を選ぶか。手段の候補の数（[`variants_of`]）で割った余りを使う。
    pub variant: u8,
}

impl RouteRequest {
    fn key(&self) -> Key {
        Key {
            from: self.from,
            to: self.to,
            mode: self.mode,
        }
    }
}

/// 探して覚える単位。候補は 1 回の探索からまとめて取り出すので、鍵に入れない。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    from: LinkId,
    to: LinkId,
    mode: LaneMode,
}

/// 1 つの鍵の、候補の順に並べた経路。同じ経路は 1 つを共有する。
type Variants = Arc<[Arc<Route>]>;

/// 候補の順に並べた経路から [`Variants`] を作る。
fn share(routes: Vec<Route>) -> Variants {
    let mut out: Vec<Arc<Route>> = Vec::with_capacity(routes.len());
    for r in routes {
        let same = out.iter().find(|o| ***o == r).cloned();
        out.push(same.unwrap_or_else(|| Arc::new(r)));
    }
    out.into()
}

/// 依頼 `r` の鍵の結果 `found` から、依頼の候補の経路を選ぶ。
fn pick(found: Option<&Option<Variants>>, r: &RouteRequest) -> Option<Arc<Route>> {
    let v = found?.as_ref()?;
    Some(v[usize::from(r.variant) % v.len()].clone())
}

/// 探索の方式。A* と結果の再利用のほか、出発地の束ねや CCH に差し替えられるようにする。
pub trait Router {
    /// 網からグラフを作り直す。覚えた結果も捨てる。
    fn rebuild(&mut self, net: &Network);

    /// 重みを写す時間帯を変える。時間帯が変わったら覚えた結果を捨てる。
    fn set_band(&mut self, band: u8);

    /// 依頼をまとめて解き、依頼の順に結果を返す。
    fn route_batch(&mut self, requests: &[RouteRequest]) -> Vec<Option<Arc<Route>>>;
}

/// 手段ごとの作業領域。車と歩行者でグラフの頂点の数が違うので、手段が替わるたびに作り直さないよう 1 組ずつ持つ。
#[derive(Clone, Debug, Default)]
struct Scratches {
    car: Scratch,
    walk: Scratch,
}

impl Scratches {
    fn get(&mut self, mode: LaneMode) -> &mut Scratch {
        match mode {
            LaneMode::Car => &mut self.car,
            LaneMode::Sidewalk => &mut self.walk,
        }
    }
}

/// 手段 1 つの目印の表。費用が変わってから探した数が [`LANDMARKS_AFTER`] に届いたら作る。
#[derive(Clone, Debug, Default)]
struct Guide {
    /// 費用が変わってから探した依頼の数。
    searched: usize,
    /// 作った表。作ってみて使えなかったときは `Some(None)`。
    marks: Option<Option<Landmarks>>,
}

/// 手段ごとの目印の表。表は探索の広がる範囲だけを変えるので、いつ作っても経路は変わらない。
#[derive(Clone, Debug, Default)]
struct Guides {
    car: Guide,
    walk: Guide,
}

impl Guides {
    fn get(&self, mode: LaneMode) -> Option<&Landmarks> {
        let guide = match mode {
            LaneMode::Car => &self.car,
            LaneMode::Sidewalk => &self.walk,
        };
        guide.marks.as_ref()?.as_ref()
    }
}

thread_local! {
    /// スレッドごとの作業領域。1 回の一括で探すのが数件でも、グラフの大きさの配列を作り直さずに済むようにする。
    static SCRATCHES: Cell<Scratches> = Cell::default();
}

/// このスレッドの作業領域を借りて `f` を呼ぶ。`f` の中でスレッドがほかの仕事を拾って重ねて借りたときは、
/// 空の作業領域を渡す。
fn with_scratches<R>(f: impl FnOnce(&mut Scratches) -> R) -> R {
    let mut s = SCRATCHES.take();
    let out = f(&mut s);
    SCRATCHES.set(s);
    out
}

/// A* か 1 対多の探索で解き、`(出発のリンク, 着くリンク, 手段)` ごとに結果を覚える方式。
/// 時間帯は覚える範囲を区切る。
#[derive(Clone, Debug)]
pub struct AstarRouter {
    /// グラフを作ったときの網の版。
    version: u64,
    car: Graph,
    walk: Graph,
    connectors: Connectors,
    band: u8,
    bundle_min: usize,
    cache: Cache,
    /// 車のグラフの費用に足している遅れ。グラフを作り直しても引き継ぐ。
    delays: Delays,
    /// 2 点のあいだに経路があるか。費用によらないので、遅れが変わっても捨てず、網を作り直すまで覚える。
    reach: BTreeMap<ReachKey, bool>,
    /// A* の下限に使う目印の表。いまのグラフの費用から求めたものだけを持つ。
    landmarks: Guides,
    /// 移動の側が先に探しておいた結果。覚えた車の結果と一緒に捨てる。
    pub(crate) ahead: Ahead,
    /// 路線バスの経路探索。バスだけの車線が網になければ `None` で、バスもほかの車と同じ費用で探す。
    bus: Option<Box<BusRouter>>,
}

/// 路線バスの経路探索。車のグラフの、バスだけの車線があるリンクの費用だけが違う。
#[derive(Clone, Debug)]
struct BusRouter {
    /// 歩くグラフは空で、車の経路だけを探す。
    router: AstarRouter,
    /// バスだけの車線があるリンク。リンクの順に並ぶ。
    lanes: Vec<LinkId>,
}

impl BusRouter {
    /// 網 `net` の車のグラフ `car` から作る。バスだけの車線がなければ `None`。
    fn of(net: &Network, car: &Graph, connectors: &Connectors) -> Option<Box<BusRouter>> {
        let mut lanes: Vec<LinkId> = net.links().filter(|l| net.has_bus_lane(*l)).collect();
        if lanes.is_empty() {
            return None;
        }
        lanes.sort_unstable();
        Some(Box::new(BusRouter {
            router: AstarRouter::with_graphs(
                net.version(),
                car.clone(),
                Graph::build(&Network::new(), LaneMode::Sidewalk),
                connectors.clone(),
            ),
            lanes,
        }))
    }

    /// ほかの車の遅れ `delays` から、バスの遅れを決める。バスだけの車線は車の列に並ばない。
    fn set_delays(&mut self, delays: &Delays) {
        let capped = delays.iter().map(|(link, d)| {
            let own = self.lanes.binary_search(&link).is_ok();
            (link, if own { d.on_own_lane() } else { d })
        });
        let own = Delays::from_rows(capped).with_busy(delays.busy());
        self.router.set_delays(&own);
    }
}

/// 経路があるかを覚える鍵。手段と、出発と行き先のリンクの上の位置。
pub type ReachKey = (LaneMode, (LinkId, LaneOffset), (LinkId, LaneOffset));

/// 一括の探索で、1 本のスレッドが解く単位。
enum Job {
    /// 出発が同じで、行き先が同じ区間のどちらかの向きの依頼。1 件か 2 件である。
    Near {
        mode: LaneMode,
        from: LinkId,
        goals: SmallVec<[LinkId; 2]>,
    },
    Bundle {
        mode: LaneMode,
        root: LinkId,
        toward: Toward,
        others: Vec<LinkId>,
    },
}

type Solved = Vec<(Key, Option<Variants>)>;

impl AstarRouter {
    /// 網からグラフを作る。網の中身が食い違っていたら panic する。
    pub fn new(net: &Network) -> AstarRouter {
        AstarRouter::try_new(net).expect("網の中身が食い違っている")
    }

    /// 網からグラフを作る。網の中身が食い違っていたら `Err` を返す。読み戻した街に使う。
    pub fn try_new(net: &Network) -> Result<AstarRouter, GraphError> {
        let car = || Graph::try_build(net, LaneMode::Car);
        let walk = || Graph::try_build(net, LaneMode::Sidewalk);
        let connectors = || Connectors::try_new(net);
        #[cfg(feature = "parallel")]
        let (car, (walk, connectors)) = rayon::join(car, || rayon::join(walk, connectors));
        #[cfg(not(feature = "parallel"))]
        let (car, (walk, connectors)) = (car(), (walk(), connectors()));
        let (car, walk, connectors) = (car?, walk?, connectors?);
        let bus = BusRouter::of(net, &car, &connectors);
        let router = AstarRouter::with_graphs(net.version(), car, walk, connectors);
        Ok(AstarRouter { bus, ..router })
    }

    fn with_graphs(version: u64, car: Graph, walk: Graph, connectors: Connectors) -> AstarRouter {
        AstarRouter {
            version,
            car,
            walk,
            connectors,
            band: 0,
            bundle_min: DEFAULT_BUNDLE_MIN,
            cache: Cache::new(DEFAULT_CACHE_LIMIT),
            delays: Delays::default(),
            reach: BTreeMap::new(),
            landmarks: Guides::default(),
            ahead: Ahead::default(),
            bus: None,
        }
    }

    /// 路線バスの経路を探すもの。費用は [`AstarRouter::set_delays`] と [`AstarRouter::set_signals`] でそろう。
    pub(crate) fn for_buses(&mut self) -> &mut AstarRouter {
        if self.bus.is_none() {
            return self;
        }
        let bus = self.bus.as_mut().expect("バスの経路探索がない");
        &mut bus.router
    }

    /// 路線バスの費用の、車のグラフ。
    pub(crate) fn bus_graph(&self) -> &Graph {
        self.bus.as_ref().map_or(&self.car, |b| &b.router.car)
    }

    /// 路線バスの費用が、ほかの車と違うか。
    pub(crate) fn has_bus_lanes(&self) -> bool {
        self.bus.is_some()
    }

    /// グラフを作ったときの網の版。
    pub fn version(&self) -> u64 {
        self.version
    }

    /// 網の版が変わっていたら作り直す。作り直したら `true`。
    pub fn sync(&mut self, net: &Network) -> bool {
        if self.version == net.version() {
            return false;
        }
        self.rebuild(net);
        true
    }

    /// グラフを作ったときの網の版を `version` にする。読み戻した街で、作り直しの要否を書き出す前と同じにするのに使う。
    pub(crate) fn with_version(mut self, version: u64) -> AstarRouter {
        self.version = version;
        if let Some(b) = self.bus.as_mut() {
            b.router.version = version;
        }
        self
    }

    /// 1 対多の探索に束ねる依頼の数の下限を変える。`usize::MAX` なら束ねずにすべて A* で解く。
    pub fn with_bundle_min(mut self, n: usize) -> AstarRouter {
        self.bundle_min = n.max(1);
        self
    }

    /// 覚えておく結果の大きさの上限を変える。数え方は [`DEFAULT_CACHE_LIMIT`] と同じである。
    pub fn with_cache_limit(mut self, n: usize) -> AstarRouter {
        self.cache = Cache::new(n);
        self
    }

    pub fn graph(&self, mode: LaneMode) -> &Graph {
        match mode {
            LaneMode::Car => &self.car,
            LaneMode::Sidewalk => &self.walk,
        }
    }

    /// ノードでの車線のつながり。ノード、元の車線、先の車線の順に並ぶ。
    pub fn connectors(&self) -> &Connectors {
        &self.connectors
    }

    pub fn band(&self) -> u8 {
        self.band
    }

    /// 車のリンクの費用に足す遅れを `delays` にする。費用が変わったら、覚えた車の結果を捨てる。
    /// 信号のない街では、リンクの忙しさ（[`Delays::busy`]）が変わっても費用は変わらないので、捨てない。
    pub fn set_delays(&mut self, delays: &Delays) {
        if *delays == self.delays {
            return;
        }
        self.delays.clone_from(delays);
        if let Some(b) = self.bus.as_mut() {
            b.set_delays(delays);
        }
        // 端のリンクの道のりは信号の待ちを除いて按分する。待ちの内訳は、費用が同じままでも変わる。
        self.ahead = Ahead::default();
        if self.car.set_delays(delays) {
            self.forget_cars();
        }
    }

    /// 網 `net` のいまの信号を、車のリンクの費用に入れ直す。信号は網の版を上げずに置いたり外したりするので、
    /// グラフは作り直さない。待ちの見込みが変わったら、遅れが変わったときと同じく覚えた車の結果を捨てる。
    /// 走っている車の経路はここでは探し直さず、次の見直しの番（`Trips::divert`）から新しい費用が効く。グラフが網より古ければ何もしない。次に作り直すときに網の信号を読む。
    pub fn set_signals(&mut self, net: &Network) {
        if let Some(b) = self.bus.as_mut() {
            b.router.set_signals(net);
        }
        if self.version != net.version() || !self.car.set_signals(net) {
            return;
        }
        self.ahead = Ahead::default();
        if self.car.set_delays(&self.delays) {
            self.forget_cars();
        }
    }

    /// 車の費用が変わったので、古い費用で求めた車の結果と目印の表を捨てる。
    fn forget_cars(&mut self) {
        self.cache.forget_cars();
        self.ahead = Ahead::default();
        self.landmarks.car = Guide::default();
    }

    /// 捨てた経路を少しだけ解放する。毎ステップ呼ぶ。
    pub(crate) fn sweep(&mut self) {
        self.cache.sweep();
        if let Some(b) = self.bus.as_mut() {
            b.router.sweep();
        }
    }

    /// これから `misses` を探す。費用が変わってから十分に探していたら、目印の表を作る。
    fn guide(&mut self, misses: &[Key]) {
        let cars = misses.iter().filter(|k| k.mode == LaneMode::Car).count();
        let walks = misses.len() - cars;
        for (guide, graph, n) in [
            (&mut self.landmarks.car, &self.car, cars),
            (&mut self.landmarks.walk, &self.walk, walks),
        ] {
            guide.searched = guide.searched.saturating_add(n);
            if n > 0 && guide.marks.is_none() && guide.searched >= LANDMARKS_AFTER {
                guide.marks = Some(Landmarks::of(graph));
            }
        }
    }

    /// 探した数によらず、いまの費用で目印の表を作る。テストで表のあるときとないときを比べるのに使う。
    #[cfg(test)]
    pub(crate) fn build_landmarks(&mut self) {
        for (guide, graph) in [
            (&mut self.landmarks.car, &self.car),
            (&mut self.landmarks.walk, &self.walk),
        ] {
            guide.marks = Some(Landmarks::of(graph));
        }
    }

    /// 手段 `mode` で、リンク `from` を出てからリンク `to` に入るまでの費用の下限。探さずに、目印の表から求める。
    /// 表がまだなければ `None` を返す。`from` と `to` が同じリンクのときは 0 である。
    pub fn cost_bound(&self, mode: LaneMode, from: LinkId, to: LinkId) -> Option<u64> {
        let (g, marks) = (self.graph(mode), self.landmarks.get(mode)?);
        let (a, b) = (g.vertex(from)?, g.vertex(to)?);
        Some(marks.bound(a, b).saturating_sub(g.cost(b)))
    }

    /// 手段 `mode` で、リンク `from` の終わりからリンク `to` へ必ず経路があると言えるか。
    /// 費用によらず網の形だけで決まるので、探さずに答えられる。`false` なら探して確かめる。
    pub fn surely_connected(&self, mode: LaneMode, from: LinkId, to: LinkId) -> bool {
        self.graph(mode).surely_connected(from, to)
    }

    /// 手段 `mode` で、リンク `from` からリンク `to` へ必ず経路がないと言えるか。`false` なら探して確かめる。
    pub fn surely_disconnected(&self, mode: LaneMode, from: LinkId, to: LinkId) -> bool {
        self.graph(mode).surely_disconnected(from, to)
    }

    /// 覚えている、`key` の 2 点のあいだに経路があるか。
    pub fn known_reach(&self, key: &ReachKey) -> Option<bool> {
        self.reach.get(key).copied()
    }

    /// `key` の 2 点のあいだに経路があるかを覚える。上限を超えそうなら、先に全部捨てる。
    pub fn remember_reach(&mut self, key: ReachKey, found: bool) {
        if self.reach.len() >= REACH_LIMIT {
            self.reach.clear();
        }
        self.reach.insert(key, found);
    }

    /// 車のリンクの費用に足している遅れ。
    pub fn delays(&self) -> &Delays {
        &self.delays
    }

    /// 覚えている結果の数。
    pub fn cached(&self) -> usize {
        self.cache.len()
    }

    /// 覚えている結果の大きさ。数え方は [`DEFAULT_CACHE_LIMIT`] と同じである。
    pub fn cached_size(&self) -> usize {
        self.cache.size()
    }

    /// 依頼を解く単位に分ける。手段ごとに、着くリンクと出発のリンクのどちらで束ねるかを決め、
    /// 下限に満たない組は 1 件ずつ A* で解く。
    fn plan(&self, misses: &[Key]) -> Vec<Job> {
        let mut jobs = Vec::new();
        let mut alone = Vec::new();
        for mode in [LaneMode::Car, LaneMode::Sidewalk] {
            let mut by_to = BTreeMap::<LinkId, Vec<LinkId>>::new();
            let mut by_from = BTreeMap::<LinkId, Vec<LinkId>>::new();
            for r in misses.iter().filter(|r| r.mode == mode) {
                by_to.entry(r.to).or_default().push(r.from);
                by_from.entry(r.from).or_default().push(r.to);
            }
            // 下限以上の組に入る依頼が多いほうの向きで束ねる。同じなら着くリンクで束ねる。
            let covered = |groups: &BTreeMap<LinkId, Vec<LinkId>>| -> usize {
                groups
                    .values()
                    .map(Vec::len)
                    .filter(|n| *n >= self.bundle_min)
                    .sum()
            };
            let (groups, toward) = if covered(&by_to) >= covered(&by_from) {
                (by_to, Toward::Backward)
            } else {
                (by_from, Toward::Forward)
            };
            for (root, others) in groups {
                if others.len() >= self.bundle_min {
                    jobs.push(Job::Bundle {
                        mode,
                        root,
                        toward,
                        others,
                    });
                    continue;
                }
                alone.extend(others.into_iter().map(|o| {
                    let (from, to) = match toward {
                        Toward::Backward => (o, root),
                        Toward::Forward => (root, o),
                    };
                    Key { from, to, mode }
                }));
            }
        }
        // 束ねなかった依頼は、行き先が同じ区間のものだけをまとめる。鍵の順では隣り合う。
        alone.sort_unstable();
        jobs.extend(
            alone
                .chunk_by(|a, b| (a.mode, a.from, a.to.segment) == (b.mode, b.from, b.to.segment))
                .map(|near| Job::Near {
                    mode: near[0].mode,
                    from: near[0].from,
                    goals: near.iter().map(|k| k.to).collect(),
                }),
        );
        jobs
    }

    fn solve(&self, job: &Job, s: &mut Scratches) -> Solved {
        match job {
            Job::Near { mode, from, goals } => {
                let marks = self.landmarks.get(*mode);
                let (g, sc) = (self.graph(*mode), s.get(*mode));
                let found = astar_near(g, marks, *from, goals, sc, variants_of(*mode));
                goals
                    .iter()
                    .zip(found)
                    .map(|(to, routes)| {
                        let key = Key {
                            from: *from,
                            to: *to,
                            mode: *mode,
                        };
                        (key, routes.map(share))
                    })
                    .collect()
            }
            Job::Bundle {
                mode,
                root,
                toward,
                others,
            } => {
                let g = self.graph(*mode);
                let sc = s.get(*mode);
                let n = variants_of(*mode);
                let routes: Vec<Option<Vec<Route>>> =
                    match search_many(g, *root, others, *toward, sc) {
                        None => vec![None; others.len()],
                        Some(r) => extract_all(g, sc, r, others, *toward, n),
                    };
                others
                    .iter()
                    .zip(routes)
                    .map(|(o, route)| {
                        let (from, to) = match toward {
                            Toward::Backward => (*o, *root),
                            Toward::Forward => (*root, *o),
                        };
                        let r = Key {
                            from,
                            to,
                            mode: *mode,
                        };
                        (r, route.map(share))
                    })
                    .collect()
            }
        }
    }
}

/// 1 つの探索から、組の経路を候補ごとにすべて取り出す。組が大きければスレッドに分ける。
/// 取り出しは探索の結果を読むだけなので、分け方で結果は変わらない。
fn extract_all(
    g: &Graph,
    s: &mut Scratch,
    root: u32,
    others: &[LinkId],
    toward: Toward,
    variants: u8,
) -> Vec<Option<Vec<Route>>> {
    let mut m = s.take_marks();
    let sc = &*s;
    let one = |m: &mut Marks, o: &LinkId| extract(g, sc, m, root, *o, toward, variants);
    #[cfg(feature = "parallel")]
    let out = if others.len() >= PARALLEL_EXTRACT_MIN {
        others.par_iter().map_init(Marks::default, one).collect()
    } else {
        others.iter().map(|o| one(&mut m, o)).collect()
    };
    #[cfg(not(feature = "parallel"))]
    let out = others.iter().map(|o| one(&mut m, o)).collect();
    s.put_marks(m);
    out
}

impl Router for AstarRouter {
    fn rebuild(&mut self, net: &Network) {
        let delays = core::mem::take(&mut self.delays);
        *self = AstarRouter {
            band: self.band,
            bundle_min: self.bundle_min,
            cache: Cache::new(self.cache.limit()),
            ..AstarRouter::new(net)
        };
        self.set_delays(&delays);
    }

    fn set_band(&mut self, band: u8) {
        assert!(band < TIME_BANDS, "時間帯 {band} が範囲の外");
        if band != self.band {
            self.band = band;
            self.cache.clear();
        }
        if let Some(b) = self.bus.as_mut() {
            b.router.set_band(band);
        }
    }

    fn route_batch(&mut self, requests: &[RouteRequest]) -> Vec<Option<Arc<Route>>> {
        // 覚えていない依頼を、重複を除いて依頼の鍵の順に並べてから解く。網の形から経路がないと言える依頼は、
        // 探さずに `None` を返し、覚えもしない。
        let mut misses: Vec<Key> = requests
            .iter()
            .map(RouteRequest::key)
            .filter(|k| self.cache.get(k).is_none())
            .filter(|k| !self.graph(k.mode).surely_disconnected(k.from, k.to))
            .collect();
        misses.sort_unstable();
        misses.dedup();
        if misses.is_empty() {
            let known = |r: &RouteRequest| pick(self.cache.get(&r.key()), r);
            return requests.iter().map(known).collect();
        }
        self.guide(&misses);
        let jobs = self.plan(&misses);
        let this = &*self;
        let one = |j: &Job| with_scratches(|s| this.solve(j, s));
        #[cfg(feature = "parallel")]
        let solved: Vec<Solved> = if jobs.len() >= PARALLEL_JOBS_MIN {
            jobs.par_iter().map(one).collect()
        } else {
            jobs.iter().map(one).collect()
        };
        #[cfg(not(feature = "parallel"))]
        let solved: Vec<Solved> = jobs.iter().map(one).collect();
        let mut fresh: Solved = solved.into_iter().flatten().collect();
        fresh.sort_unstable_by_key(|(k, _)| *k);
        let find = |k: &Key| {
            self.cache.get(k).or_else(|| {
                let i = fresh.binary_search_by_key(k, |(f, _)| *f).ok()?;
                Some(&fresh[i].1)
            })
        };
        let out = requests.iter().map(|r| pick(find(&r.key()), r)).collect();
        self.cache.extend(fresh);
        out
    }
}
