//! 鉄道の候補の見積もり（設計 3.10 の 4 と 7）。
//!
//! 移動の出発と行き先の建物の正面のマスから [`STATION_WALK_RADIUS`] マス以内の駅を、それぞれ歩く時間の短い順に
//! [`NEAR_STATIONS`] つと、それぞれの路線にとっていちばん近い駅を選び、その組のうちいちばん費用の小さいものを
//! 鉄道の候補にする。費用は移動の秒で、駅まで歩く時間、待ち、乗る時間、駅から歩く時間に、運賃を
//! [`FARE_SECONDS`] 倍して足す。
//!
//! - 出入口が 2 つある駅は、建物ごとに、歩く時間の短いほうの出入口を使う。
//! - 駅の空間索引（[`RailPlanner`]）は、駅の出入口のマスを [`STATION_WALK_RADIUS`] マス四方の区切りごとに並べた表である。
//! - 駅まで歩く時間と駅から歩く時間は、駅ごとに出入口から歩道のグラフを [`STATION_WALK_LIMIT_MM`] の道のりまで
//!   広げた表（[`DoorWalks`]）から引く。歩く移動が経路を探すのと同じグラフなので、建物から駅への道が遠回りなら、
//!   見積もりも同じだけ長くなる。この道のりの中に建物の歩道がない駅は、候補にしない。
//! - 駅の組の表は、（乗る駅、降りる駅）の組ごとに、乗り換えなしで結ぶ路線と向きと、乗る所と降りる所
//!   （止まる要素の順の番号）を、路線の ID の順に並べて持つ。乗り換え 1 回の進路も、組ごとに 1 つまで持つ
//!   （[`TransferRoute`]）。路線の形と走らせる本数だけから作るので、路線か線路か道路か本数が変わったときだけ
//!   作り直す。時間はこの表に持たず、引くたびに路線ごとの区間の時間（測った値を混ぜたもの）の和と、その時点の
//!   走っている本数から求める（[`RideChoice`]）。
//! - 候補になる路線は、止まっておらず、走っている列車が 1 本以上あるものに限る。乗り換えるときは両方の路線が
//!   これを満たすものに限る。
//! - 乗り換えの費用は、乗り換える路線の待ちに、乗り換えの手間 [`TRANSFER_SECONDS`] を足したものである。

use std::collections::BTreeMap;
use std::ops::Range;

use smallvec::SmallVec;

#[cfg(feature = "parallel")]
use rayon::prelude::*;

use super::bus::{BUS_WALK_RADIUS, capacity};
use super::crowd::{CROWD_SLOT_TICKS, LineCrowd, crowd_slot, felt_extra};
use super::fare::{Fares, journey_fare};
use super::line::{RailLine, StepKind};
use super::rider::{FARE_SECONDS, QueueKey, Transfer, estimate_segments, money_seconds};
use super::{LineId, Rail, StationId};
use crate::movement::{SidewalkPos, walk_spots, walk_spots_on_link};
use crate::network::{LinkId, Network, SegmentId, TILE_MM};
use crate::routing::{Graph, Scratch, Toward, WALK_SPEED, reach_within, walk_ms};
use crate::tile::TilePos;
use crate::units::{LaneOffset, Money, Tick};

/// 駅まで歩く範囲（マス）。乗る駅と降りる駅の候補を探す範囲である。
pub const STATION_WALK_RADIUS: i64 = 64;

/// 家の正面のマス `at` が、出入口のマス `door` の徒歩圏（直線で [`STATION_WALK_RADIUS`] マス以内）に入るか。
/// 候補の駅の探し方（[`RailPlanner`]）と、画面の主題図の円と世帯の数が、同じ物差しを使うためにある。
pub fn in_walk_range(at: TilePos, door: TilePos) -> bool {
    within(at, door, STATION_WALK_RADIUS)
}

/// マス `a` と `b` の直線の距離が `radius` マス以内か。
pub fn within(a: TilePos, b: TilePos, radius: i64) -> bool {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    dx * dx + dy * dy <= radius * radius
}

/// 停留所 `id` まで歩く範囲（マス）。バス停は駅より狭い。
pub fn walk_radius(id: StationId) -> i64 {
    if id.is_bus() {
        BUS_WALK_RADIUS
    } else {
        STATION_WALK_RADIUS
    }
}

/// 停留所 `id` の出入口から歩道のグラフを広げる道のりの上限（mm）。
fn walk_limit_mm(id: StationId) -> u64 {
    walk_radius(id).unsigned_abs() * TILE_MM.unsigned_abs() * 3 / 2
}

/// 出発の側と行き先の側で、路線を問わずに候補にする駅の数。バス停も、駅とは別にこの数だけ候補にする。これより遠い
/// 駅も、そこに止まる路線のどれかにとっていちばん近ければ候補にする。そうしないと、近くに別の路線のバス停が
/// 並ぶ建物から、行き先まで 1 本で行ける路線が見えない。
pub const NEAR_STATIONS: usize = 3;

/// 駅の出入口から歩道のグラフを広げる道のりの上限（mm）。徒歩圏（直線で [`STATION_WALK_RADIUS`] マス）の 1.5 倍で
/// ある。直線では徒歩圏に入っても、これより長く回らないと駅に着かない建物からは、その駅を候補にしない。
pub const STATION_WALK_LIMIT_MM: u64 =
    STATION_WALK_RADIUS.unsigned_abs() * TILE_MM.unsigned_abs() * 3 / 2;

/// 乗り換えの手間（移動の秒）。乗り換える駅での待ちとは別に、乗り換え 1 回ごとに費用へ足す。同じ駅の中で
/// ホームを移る手間と、待ちの見積もりが外れる備えである（設計 3.10 の「作る順の 7 で決めた細部」）。
pub const TRANSFER_SECONDS: u64 = 60;

/// 降りた駅から歩いて乗り換えられる、駅の出入口のあいだの直線の距離（マス）。200m である。交わる通りの停留所が
/// 交差点の手前と先に離れていても、乗り換えられる広さにする。
pub const CHANGE_WALK_RADIUS: i64 = 25;

/// 乗り換えで歩く道のりの上限（mm）。直線の 1.5 倍で、駅まで歩く上限と同じ決め方である。
const CHANGE_WALK_LIMIT_MM: u64 =
    CHANGE_WALK_RADIUS.unsigned_abs() * TILE_MM.unsigned_abs() * 3 / 2;

/// 歩く道のりを、直線の距離から見積もる割合（分子、分母）。碁盤の目の街で直線より遠回りする分である。
pub const WALK_DETOUR: (u64, u64) = (13, 10);

/// 車の移動の時間を直線の距離から見積もる速さ（mm/秒）。車で通勤した人だけの「直線距離 ÷ 測った通勤の時間」の
/// 中央値で決めた（設計 3.10 の「作る順の 6 で決めた細部」）。
pub const CAR_STRAIGHT_LINE_MM_PER_SECOND: u64 = 2_800;

/// 車で行く費用に足す、停めて出す手間（移動の秒）。手本のゲームの経路の費用が車に駐車の手間を足すのと同じく、鉄道と比べるときに
/// 車の側に足す（設計 3.10 の「釣り合いの決め直し（#342）」）。
pub const PARK_SECONDS: u64 = 60;

/// 直線の距離 `mm` を歩く時間の見積もり（移動の秒）。歩きの手段の費用と、歩く表を持たない [`RailPlanner`]
/// （ベンチマークとテストで、駅の出入口と路線の形だけから作ったもの）の駅まで歩く時間に使う。
pub fn walk_seconds(mm: u64) -> u64 {
    mm * WALK_DETOUR.0 / WALK_DETOUR.1 / u64::from(WALK_SPEED.0.unsigned_abs())
}

/// 直線の距離 `mm` を車で行く時間の見積もり（移動の秒）。
pub fn car_seconds(mm: u64) -> u64 {
    mm / CAR_STRAIGHT_LINE_MM_PER_SECOND
}

/// マス `a` と `b` の中心どうしの直線の距離（mm）。
pub fn tile_distance_mm(a: TilePos, b: TilePos) -> u64 {
    let dx = a.x.abs_diff(b.x);
    let dy = a.y.abs_diff(b.y);
    let sq = dx
        .checked_mul(dx)
        .and_then(|x| dy.checked_mul(dy).and_then(|y| x.checked_add(y)))
        .expect("距離があふれた");
    sq.isqrt()
        .checked_mul(TILE_MM.unsigned_abs())
        .expect("距離があふれた")
}

/// 路線の止まる所。進路の止まる要素の順に並べる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopInfo {
    pub station: StationId,
    /// ここに着いた列車に乗る人の向き。
    pub board_dir: u8,
    /// 往復する路線の終点か。終点の先へは乗ったまま進まない。
    pub terminal: bool,
}

/// 路線 `line` の止まる所。
pub fn line_stops(line: &RailLine) -> Vec<StopInfo> {
    line.stops()
        .into_iter()
        .filter_map(|i| {
            let s = line.step(i);
            Some(StopInfo {
                station: s.station?,
                board_dir: line.board_dir_at_arrival(i),
                terminal: s.kind == StepKind::Terminal,
            })
        })
        .collect()
}

/// 駅の並び `stations` の路線の止まる所。進路から求める [`line_stops`] と同じ並びになる。ベンチマークで、
/// 線路を引かずに路線の形だけを作るのに使う。
pub fn line_stops_of(stations: &[StationId], looped: bool) -> Vec<StopInfo> {
    let stop = |station, board_dir, terminal| StopInfo {
        station,
        board_dir,
        terminal,
    };
    if looped {
        return stations.iter().map(|s| stop(*s, 0, false)).collect();
    }
    let n = stations.len();
    let mut out: Vec<StopInfo> = stations[1..n - 1]
        .iter()
        .map(|s| stop(*s, 0, false))
        .collect();
    out.push(stop(stations[n - 1], 1, true));
    out.extend(stations[1..n - 1].iter().rev().map(|s| stop(*s, 1, false)));
    out.push(stop(stations[0], 0, true));
    out
}

/// 乗り換えなしで駅の組を結ぶ路線。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Direct {
    pub line: LineId,
    pub dir: u8,
    /// 乗る所と降りる所の、止まる要素の順の番号。
    pub board: u16,
    pub alight: u16,
}

/// 乗り換え 1 回の進路。乗る駅から `first` に乗って駅 `at` で降り、駅 `then` まで `walk` 秒歩き（同じ駅なら 0）、
/// `second` に乗り換えて降りる駅へ向かう。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransferRoute {
    pub first: Direct,
    pub at: StationId,
    pub then: StationId,
    pub walk: u32,
    pub second: Direct,
}

/// 駅の組を結ぶ進路。乗り換えなしの路線を ID の順にすべてと、乗り換え 1 回の進路を 1 つまで持つ。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PairRoutes {
    pub direct: SmallVec<[Direct; 2]>,
    pub transfer: Option<TransferRoute>,
}

/// 駅の組の表を作るのに使う、路線の形。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineShape {
    pub line: LineId,
    /// 止まる所。進路の止まる要素の順に並べる。
    pub stops: Vec<StopInfo>,
    /// 止まる要素ごとの区間の時間の見込み（tick）。進路の形だけから求めた値で、乗り換えの進路を組ごとに 1 つへ
    /// 絞るのに使う。数が `stops` と違えば、その路線を乗り換えに使わない。
    pub segments: Vec<u32>,
    /// 走らせる本数。0 の路線（止まった路線も）は乗り換えに使わない。
    pub trains: u32,
}

impl LineShape {
    /// 区間の時間をすべて `segment` tick とし、本数 1 で走らせる形。
    pub fn uniform(line: LineId, stops: Vec<StopInfo>, segment: u32) -> LineShape {
        let segments = vec![segment; stops.len()];
        LineShape {
            line,
            stops,
            segments,
            trains: 1,
        }
    }
}

/// 歩道の上の建物の出入口。駅を探す正面のマスと、歩き出せる向きごとの位置（[`walk_spots`]）を持つ。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WalkEnd {
    /// 建物の正面のマス。徒歩圏（[`in_walk_range`]）と、歩く表のない索引の直線の距離に使う。
    pub tile: TilePos,
    /// 出入口のある歩道の区間（[`segment_key`]）。歩道の上になければ `None`。
    segment: Option<u64>,
    /// 区間の向き（[`crate::network::Dir`] の番号）ごとの、（リンクの始まりからここまで歩く時間、ここからリンクの終わりまで
    /// 歩く時間）。時間は ms である。その向きに歩けなければ `None`。
    dirs: [Option<(u32, u32)>; 2],
}

/// 区間の ID を、[`SegmentId`] の順と同じ順に並ぶ 1 つの整数にしたもの。
fn segment_key(s: SegmentId) -> u64 {
    (u64::from(s.index) << 16) | u64::from(s.generation)
}

fn narrow(ms: u64) -> u32 {
    u32::try_from(ms).expect("歩く時間があふれた")
}

impl WalkEnd {
    /// 正面のマスが `tile` で、出入口が歩道の上の `spot` にある建物。
    pub fn new(net: &Network, tile: TilePos, spot: SidewalkPos) -> WalkEnd {
        WalkEnd::from_spots(tile, walk_spots(net, spot))
    }

    /// 正面のマスが `tile` で、出入口がリンク `link` の始まりから `offset` の所にある建物（[`walk_spots_on_link`]）。
    pub fn on_link(net: &Network, tile: TilePos, link: LinkId, offset: LaneOffset) -> WalkEnd {
        WalkEnd::from_spots(tile, walk_spots_on_link(net, link, offset))
    }

    fn from_spots(tile: TilePos, spots: SmallVec<[(LinkId, u64, u64); 2]>) -> WalkEnd {
        let mut end = WalkEnd::at(tile);
        for (link, before, after) in spots {
            end.segment = Some(segment_key(link.segment));
            end.dirs[link.dir as usize] = Some((narrow(before), narrow(after)));
        }
        end
    }

    /// 歩道の上の位置を持たない、正面のマスだけの出入口。歩く表を持たない索引で使う。
    pub fn at(tile: TilePos) -> WalkEnd {
        WalkEnd {
            tile,
            segment: None,
            dirs: [None; 2],
        }
    }
}

/// 表の値がないことを表す時間。
const NO_WALK: u32 = u32::MAX;

/// 1 つの駅の出入口から、歩道のグラフを [`STATION_WALK_LIMIT_MM`] の道のりまで広げた表。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DoorWalks {
    /// 区間（[`segment_key`]）の順に、区間の向きごとの（リンクの始まりから出入口まで歩く時間、出入口から
    /// リンクの終わりまで歩く時間）を並べる。並びは [前向き、後向き、前向き、後向き] で、時間は ms である。
    /// 道のりの中になければ [`NO_WALK`]。出入口へ歩く時間は、辺を逆にたどって広げる。
    rows: Vec<(u64, [u32; 4])>,
}

impl DoorWalks {
    /// 出入口 `door` から作る。出入口が歩道の上になければ空で、どの建物からも歩いて着かない。
    pub fn build(net: &Network, walk: &Graph, door: SidewalkPos, s: &mut Scratch) -> DoorWalks {
        DoorWalks::build_within(net, walk, door, STATION_WALK_LIMIT_MM, s)
    }

    /// [`DoorWalks::build`] と同じだが、`limit_mm` の道のりまで広げる。
    fn build_within(
        net: &Network,
        walk: &Graph,
        door: SidewalkPos,
        limit_mm: u64,
        s: &mut Scratch,
    ) -> DoorWalks {
        let spots = walk_spots(net, door);
        let limit = walk_ms(limit_mm);
        let to: Vec<(LinkId, u64)> = spots.iter().map(|(l, before, _)| (*l, *before)).collect();
        let from: Vec<(LinkId, u64)> = spots.iter().map(|(l, _, after)| (*l, *after)).collect();
        let mut cells: Vec<(u64, usize, u32)> = Vec::new();
        for (base, roots, toward) in [(0, to, Toward::Backward), (2, from, Toward::Forward)] {
            for (l, d) in reach_within(walk, &roots, toward, limit, s) {
                cells.push((segment_key(l.segment), base + l.dir as usize, narrow(d)));
            }
        }
        cells.sort_unstable();
        let mut rows: Vec<(u64, [u32; 4])> = Vec::new();
        for (key, slot, d) in cells {
            if rows.last().is_none_or(|(k, _)| *k != key) {
                rows.push((key, [NO_WALK; 4]));
            }
            if let Some((_, row)) = rows.last_mut() {
                row[slot] = d;
            }
        }
        DoorWalks { rows }
    }

    fn row(&self, at: &WalkEnd) -> Option<&[u32; 4]> {
        let key = at.segment?;
        let i = self.rows.binary_search_by_key(&key, |(k, _)| *k).ok()?;
        Some(&self.rows[i].1)
    }

    /// 建物の出入口 `at` から、この出入口まで歩く時間（ms）。歩き出せる向きのうち短いほうである。
    /// 表の道のりの中に `at` の歩道がなければ `None`。
    pub fn to_door(&self, at: &WalkEnd) -> Option<u64> {
        let row = self.row(at)?;
        (0..2)
            .filter(|d| row[*d] != NO_WALK)
            .filter_map(|d| row[d].checked_sub(at.dirs[d]?.0))
            .min()
            .map(u64::from)
    }

    /// この出入口から、建物の出入口 `at` まで歩く時間（ms）。
    pub fn from_door(&self, at: &WalkEnd) -> Option<u64> {
        let row = self.row(at)?;
        (0..2)
            .filter(|d| row[2 + d] != NO_WALK)
            .filter_map(|d| row[2 + d].checked_sub(at.dirs[d]?.1))
            .min()
            .map(u64::from)
    }

    /// 表に入っている区間の数。
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// 駅ごとの、出入口から歩く表（[`DoorWalks`]）。道路の網と駅の出入口だけから決まるので、網の版と出入口が同じなら、
/// 路線を変えて駅の組の表を作り直すときに使い回せる（[`RailPlanner::reuse_walks`]）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalkTables {
    /// 表を作ったときの道路の網の版。
    net_version: u64,
    /// 駅の ID の順の、出入口。[`RailPlanner`] の `doors` と同じ並びである。
    doors: Vec<(StationId, SidewalkPos)>,
    /// `doors` の順の、出入口から歩く表。
    walks: Vec<DoorWalks>,
    /// 歩いて乗り換えられる駅の組。
    changes: Vec<ChangeWalk>,
}

/// 降りた駅 `from` から、歩いて乗り換える駅 `to` まで歩く時間（移動の秒）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ChangeWalk {
    from: StationId,
    to: StationId,
    seconds: u32,
}

impl WalkTables {
    /// 表を作ったときの道路の網の版。
    pub fn net_version(&self) -> u64 {
        self.net_version
    }
}

/// 駅の空間索引と、駅の組の表。路線の形と駅の出入口と道路の網から作り直せるので、状態には入れない。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RailPlanner {
    /// 駅の出入口。駅の ID の順に並べ、出入口のマスと位置を添える。出入口が 2 つある駅は、続けて 2 つ入る。
    doors: Vec<(StationId, TilePos, SidewalkPos)>,
    /// `doors` の順の、駅に止まる路線と、その [`near_stops`]。路線の ID の順に並べる。
    serves: Vec<SmallVec<[(LineId, usize); 2]>>,
    /// [`STATION_WALK_RADIUS`] マス四方の区切りごとの、`doors` の添え字。
    cells: BTreeMap<(i64, i64), Vec<u32>>,
    /// 路線の形。歩く表が決まってから `table` を作るために持つ。
    lines: Vec<LineShape>,
    /// （乗る駅、降りる駅）の順に並べた、駅の組の表。
    table: Vec<((StationId, StationId), PairRoutes)>,
    /// 出入口から歩く表。`None` なら、駅まで歩く時間を直線の距離から見積もる。
    walks: Option<WalkTables>,
}

/// 駅を探す側。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    /// 建物から駅へ歩く（乗る駅）。
    Board,
    /// 駅から建物へ歩く（降りる駅）。
    Alight,
}

/// 路線 `l` の駅を、近いほうからいくつまで必ず候補にするか。環状の路線は一方向にしか進まず、道の両側に駅が
/// あると、近いほうが遠回りの向きのことがある。もう一方も見えるよう、2 つにする。
fn near_stops(l: &LineShape) -> usize {
    if l.stops.iter().any(|s| s.terminal) {
        1
    } else {
        2
    }
}

/// `doors` のうち、駅 `id` の出入口の添え字。
fn doors_of(doors: &[(StationId, TilePos, SidewalkPos)], id: StationId) -> Range<usize> {
    let start = doors.partition_point(|(s, _, _)| *s < id);
    let len = doors[start..].iter().take_while(|(s, _, _)| *s == id);
    start..start + len.count()
}

fn cell_of(t: TilePos) -> (i64, i64) {
    (
        t.x.div_euclid(STATION_WALK_RADIUS),
        t.y.div_euclid(STATION_WALK_RADIUS),
    )
}

impl RailPlanner {
    /// いまの鉄道と道路の網から作る。`walk` は網の歩道のグラフである。出入口のない駅（道路に面していない駅）は
    /// 候補にしない。
    pub fn build(rail: &Rail, net: &Network, walk: &Graph) -> RailPlanner {
        RailPlanner::build_with(rail, net, true).with_walks(net, walk)
    }

    /// 駅の空間索引だけを作る。駅まで歩く表と駅の組の表は、[`RailPlanner::with_walks`] か
    /// [`RailPlanner::reuse_walks`] で足す。`transfers` が偽なら乗り換えの進路を表に入れない。
    pub fn build_with(rail: &Rail, net: &Network, transfers: bool) -> RailPlanner {
        let doors: Vec<(StationId, TilePos, SidewalkPos)> = rail
            .stations()
            .map(|(id, _)| id)
            .chain(rail.bus_stops().map(|(id, _)| id))
            .flat_map(|id| {
                let doors = rail.stop_doors(net, id);
                doors.into_iter().map(move |door| (id, door.tile, door))
            })
            .collect();
        let lines: Vec<LineShape> = rail
            .lines()
            .map(|(id, line)| LineShape {
                line: id,
                stops: line_stops(line),
                segments: estimate_segments(line),
                trains: if line.stopped || !transfers {
                    0
                } else {
                    u32::from(line.allowed())
                },
            })
            .chain(rail.bus_lines().map(|(id, line)| LineShape {
                line: id,
                stops: line.calls(),
                segments: line.free_ticks().to_vec(),
                trains: if transfers { u32::from(line.buses) } else { 0 },
            }))
            .collect();
        RailPlanner::without_table(doors, &lines)
    }

    /// 駅ごとに、出入口から歩く表（[`DoorWalks`]）を作って持つ。`walk` は `net` の歩道のグラフである。駅ごとに
    /// 別々に広げるので、スレッドに分けても同じ表になる。
    pub fn with_walks(mut self, net: &Network, walk: &Graph) -> RailPlanner {
        let one = |s: &mut Scratch, id: &StationId, door: &SidewalkPos| {
            DoorWalks::build_within(net, walk, *door, walk_limit_mm(*id), s)
        };
        #[cfg(feature = "parallel")]
        let walks: Vec<DoorWalks> = self
            .doors
            .par_iter()
            .map_init(Scratch::default, |s, (id, _, d)| one(s, id, d))
            .collect();
        #[cfg(not(feature = "parallel"))]
        let walks: Vec<DoorWalks> = {
            let mut s = Scratch::default();
            self.doors
                .iter()
                .map(|(id, _, d)| one(&mut s, id, d))
                .collect()
        };
        let changes = self.change_walks(net, &walks);
        self.hold_walks(WalkTables {
            net_version: net.version(),
            doors: self.doors.iter().map(|(id, _, d)| (*id, *d)).collect(),
            walks,
            changes,
        });
        self
    }

    /// 歩いて乗り換えられる駅の組を、（降りる駅、乗る駅）の ID の順に返す。`walks` は出入口ごとの歩く表である。
    /// 出入口が 2 つある駅は、いちばん近い出入口どうしで測る。
    fn change_walks(&self, net: &Network, walks: &[DoorWalks]) -> Vec<ChangeWalk> {
        let limit = walk_ms(CHANGE_WALK_LIMIT_MM);
        let mut out = Vec::new();
        for (from, tile, door) in &self.doors {
            let end = WalkEnd::new(net, *tile, *door);
            for j in self.doors_around(*tile) {
                let (to, t, _) = self.doors[j as usize];
                if to == *from || !within(*tile, t, CHANGE_WALK_RADIUS) {
                    continue;
                }
                if let Some(ms) = walks[j as usize].to_door(&end).filter(|ms| *ms <= limit) {
                    let seconds = narrow(ms.div_ceil(1_000));
                    out.push(ChangeWalk {
                        from: *from,
                        to,
                        seconds,
                    });
                }
            }
        }
        out.sort_unstable();
        out.dedup_by_key(|c| (c.from, c.to));
        out
    }

    /// マス `t` から [`STATION_WALK_RADIUS`] マス以内にありうる駅の、`doors` の添え字。
    fn doors_around(&self, t: TilePos) -> impl Iterator<Item = u32> + '_ {
        let (cx, cy) = cell_of(t);
        (cx - 1..=cx + 1)
            .flat_map(move |x| (cy - 1..=cy + 1).map(move |y| (x, y)))
            .filter_map(|c| self.cells.get(&c))
            .flatten()
            .copied()
    }

    /// 歩く表 `tables` を持ち、駅の組の表を作る。表がもうあって、歩いて乗り換えられる組もなければ、そのまま使う。
    fn hold_walks(&mut self, tables: WalkTables) {
        if self.table.is_empty() || !tables.changes.is_empty() {
            self.table = build_table(&self.lines, &tables.changes);
        }
        self.walks = Some(tables);
    }

    /// 前に作った歩く表 `tables` を、道路の網の版が `net_version` のままで、駅の出入口も同じなら持って `Ok` を返す。
    /// 使えなければ、表を `Err` で返す。
    pub fn reuse_walks(&mut self, tables: WalkTables, net_version: u64) -> Result<(), WalkTables> {
        let same = tables.net_version == net_version
            && tables.doors.len() == self.doors.len()
            && tables
                .doors
                .iter()
                .zip(&self.doors)
                .all(|((a, da), (b, _, db))| a == b && da == db);
        if !same {
            return Err(tables);
        }
        self.hold_walks(tables);
        Ok(())
    }

    /// 歩く表を外して返す。駅の組の表を捨てるときに、使い回せるよう取っておく。
    pub fn into_walks(self) -> Option<WalkTables> {
        self.walks
    }

    /// 歩く表を作ったときの道路の網の版。歩く表を持たなければ `None`。
    pub fn net_version(&self) -> Option<u64> {
        self.walks.as_ref().map(|w| w.net_version)
    }

    /// 駅 `id` の 1 つ目の出入口から歩く表。
    pub fn door_walks(&self, id: StationId) -> Option<&DoorWalks> {
        let i = doors_of(&self.doors, id).next()?;
        self.walks.as_ref()?.walks.get(i)
    }

    /// 駅 `id` の出入口 `door` から、建物の出入口 `to` まで歩く時間（ms）。歩く表を持たないか、表の道のりの中になければ
    /// `None`。
    pub fn walk_from(&self, id: StationId, door: SidewalkPos, to: &WalkEnd) -> Option<u64> {
        let i = doors_of(&self.doors, id).find(|i| self.doors[*i].2 == door)?;
        self.walks.as_ref()?.walks.get(i)?.from_door(to)
    }

    /// 駅の出入口と、路線ごとの止まる所から作る。`doors` は駅の ID の順に並べ、出入口が 2 つある駅は続けて並べる。乗り換えの進路は、
    /// どの路線も区間の時間を 100 tick、本数を 1 とみて絞る。
    pub fn from_parts(
        doors: Vec<(StationId, TilePos, SidewalkPos)>,
        lines: &[(LineId, Vec<StopInfo>)],
    ) -> RailPlanner {
        let shapes: Vec<LineShape> = lines
            .iter()
            .map(|(id, stops)| LineShape::uniform(*id, stops.clone(), 100))
            .collect();
        RailPlanner::from_shapes(doors, &shapes)
    }

    /// 駅の出入口と、路線の形から作る。`doors` は駅の ID の順に、`lines` は路線の ID の順に並べる。歩いて乗り換える
    /// 進路は、歩く表を足すまで入らない。
    pub fn from_shapes(
        doors: Vec<(StationId, TilePos, SidewalkPos)>,
        lines: &[LineShape],
    ) -> RailPlanner {
        let mut planner = RailPlanner::without_table(doors, lines);
        planner.table = build_table(lines, &[]);
        planner
    }

    fn without_table(
        doors: Vec<(StationId, TilePos, SidewalkPos)>,
        lines: &[LineShape],
    ) -> RailPlanner {
        let mut cells: BTreeMap<(i64, i64), Vec<u32>> = BTreeMap::new();
        for (i, (_, t, _)) in doors.iter().enumerate() {
            let i = u32::try_from(i).expect("駅が多すぎる");
            cells.entry(cell_of(*t)).or_default().push(i);
        }
        let mut serves: Vec<SmallVec<[(LineId, usize); 2]>> = vec![SmallVec::new(); doors.len()];
        for l in lines {
            for s in &l.stops {
                for i in doors_of(&doors, s.station) {
                    if serves[i].last().is_none_or(|(line, _)| *line != l.line) {
                        serves[i].push((l.line, near_stops(l)));
                    }
                }
            }
        }
        RailPlanner {
            doors,
            serves,
            cells,
            lines: lines.to_vec(),
            table: Vec::new(),
            walks: None,
        }
    }

    /// 歩いて乗り換えられる駅の組。走っている路線が同じでない組だけを、ID の小さいほうを
    /// 先にして 1 度ずつ返す。
    pub fn change_pairs(&self) -> Vec<(StationId, StationId)> {
        let lines = |id: StationId| {
            let i = doors_of(&self.doors, id).next();
            let on = &self.serves[i.expect("出入口のない駅")];
            on.iter()
                .map(|(l, _)| *l)
                .filter(|l| self.lines.iter().any(|s| s.line == *l && s.trains > 0))
                .collect::<SmallVec<[LineId; 2]>>()
        };
        let mut pairs: Vec<(StationId, StationId)> = self
            .walks
            .iter()
            .flat_map(|w| &w.changes)
            .map(|c| (c.from.min(c.to), c.from.max(c.to)))
            .filter(|(a, b)| {
                let (a, b) = (lines(*a), lines(*b));
                a != b && !a.is_empty() && !b.is_empty()
            })
            .collect();
        pairs.sort_unstable();
        pairs.dedup();
        pairs
    }

    /// 列車やバスを走らせている路線と、止まる所。
    pub fn running_lines(&self) -> impl Iterator<Item = &LineShape> {
        self.lines.iter().filter(|l| l.trains > 0)
    }

    /// 駅の組の表の、組の数。
    pub fn pairs(&self) -> usize {
        self.table.len()
    }

    /// 駅の組の表のうち、乗り換え 1 回の進路を持つ組の数。
    pub fn transfer_pairs(&self) -> usize {
        self.table
            .iter()
            .filter(|(_, r)| r.transfer.is_some())
            .count()
    }

    /// 駅 `from` から駅 `to` への進路。
    pub fn routes(&self, from: StationId, to: StationId) -> Option<&PairRoutes> {
        let i = self
            .table
            .binary_search_by_key(&(from, to), |(k, _)| *k)
            .ok()?;
        Some(&self.table[i].1)
    }

    /// 建物の出入口 `at` の正面のマスから [`STATION_WALK_RADIUS`] マス以内の出入口の駅を、歩く時間の短い順
    /// （同じなら ID の順）に [`NEAR_STATIONS`] つと、それより遠くても、止まる路線のどれかにとって近いほうから
    /// [`near_stops`] つに入る駅を返す。値は `doors` の添え字と、歩く時間（移動の秒）である。
    /// 歩く表を持てば、`side` の向きに歩道を歩く時間で、歩いて着けないか、[`STATION_WALK_LIMIT_MM`] を歩く時間より
    /// 長くかかる駅は除く。表を持たなければ、直線の距離からの見積もり（[`walk_seconds`]）である。
    fn near(&self, at: &WalkEnd, side: Side) -> SmallVec<[(u32, u64); 2 * NEAR_STATIONS]> {
        let (cx, cy) = cell_of(at.tile);
        let mut found: SmallVec<[(u64, StationId, u32); 8]> = SmallVec::new();
        for x in cx - 1..=cx + 1 {
            for y in cy - 1..=cy + 1 {
                let Some(list) = self.cells.get(&(x, y)) else {
                    continue;
                };
                for i in list {
                    let (id, t, _) = self.doors[*i as usize];
                    if !within(at.tile, t, walk_radius(id)) {
                        continue;
                    }
                    let seconds = match &self.walks {
                        None => walk_seconds(tile_distance_mm(at.tile, t)),
                        Some(w) => {
                            let w = &w.walks[*i as usize];
                            let ms = match side {
                                Side::Board => w.to_door(at),
                                Side::Alight => w.from_door(at),
                            };
                            let limit = walk_ms(walk_limit_mm(id));
                            let Some(ms) = ms.filter(|ms| *ms <= limit) else {
                                continue;
                            };
                            ms / 1_000
                        }
                    };
                    found.push((seconds, id, *i));
                }
            }
        }
        found.sort_unstable();
        // 出入口が 2 つある駅は、近いほうの出入口だけを残す。
        let mut seen: SmallVec<[StationId; 8]> = SmallVec::new();
        found.retain(|(_, id, _)| {
            let new = !seen.contains(id);
            if new {
                seen.push(*id);
            }
            new
        });
        // 駅とバス停を別に数える。近くのバス停が多くても、駅が候補から外れないようにする。
        let mut taken = [0; 2];
        // 路線ごとの、ここまでに見た駅の数。
        let mut reached: SmallVec<[(LineId, usize); 8]> = SmallVec::new();
        found
            .into_iter()
            .filter(|(_, id, i)| {
                let n = &mut taken[usize::from(id.is_bus())];
                *n += 1;
                let mut wanted = *n <= NEAR_STATIONS;
                for (line, stops) in &self.serves[*i as usize] {
                    match reached.iter_mut().find(|(l, _)| l == line) {
                        None => {
                            reached.push((*line, 1));
                            wanted = true;
                        }
                        Some((_, seen)) => {
                            wanted |= *seen < *stops;
                            *seen += 1;
                        }
                    }
                }
                wanted
            })
            .map(|(seconds, _, i)| (i, seconds))
            .collect()
    }
}

/// 乗り換えの進路を絞るときの、1 つの路線に乗る区切りと、その費用の見込み（待ちと乗る時間の tick）。
#[derive(Clone, Copy, Debug)]
struct Hop {
    direct: Direct,
    /// 路線の添え字（路線の ID の順）。
    li: u16,
    cost: u64,
}

impl Hop {
    fn key(&self) -> (u64, LineId) {
        (self.cost, self.direct.line)
    }
}

/// 歩いて乗り換えられる所まで含めた、乗り換え先に乗る駅ごとの、乗り換える前の（費用、路線の添え字、降りる駅の番号）。
/// 路線の違う安いものを 2 つまで持つ。
type Into2 = [(i64, u16, u32); 2];

const NO_INTO: Into2 = [(i64::MAX, NO_LINE, u32::MAX); 2];

/// `best` に `c` を入れる。同じ路線は安いほうだけを残し、小さい順に並べる。
fn keep_into(best: &mut Into2, c: (i64, u16, u32)) {
    if best[0].1 == c.1 {
        best[0] = best[0].min(c);
    } else if c < best[0] {
        best[1] = best[0];
        best[0] = c;
    } else if c < best[1] {
        best[1] = c;
    }
}

/// 行き先ごとの、路線の違う安い区切りを 2 つまで。乗り換える前と後で同じ路線を選ばないよう、2 つ持つ。
type Best2 = [Option<Hop>; 2];

/// `best` に区切り `h` を入れる。同じ路線は安いほうだけを残す。
fn keep_best2(best: &mut Best2, h: Hop) {
    match *best {
        [None, _] => best[0] = Some(h),
        [Some(b0), _] if b0.direct.line == h.direct.line => {
            if h.key() < b0.key() {
                best[0] = Some(h);
            }
        }
        [Some(b0), _] if h.key() < b0.key() => {
            // 前のいちばん安い区切りは 2 つ目に下げる。前の 2 つ目は、`h` と同じ路線でも違う路線でも、
            // どちらより高いので捨てる。
            best[1] = Some(b0);
            best[0] = Some(h);
        }
        [Some(_), None] => best[1] = Some(h),
        [Some(_), Some(b1)] => {
            if h.key() < b1.key() {
                best[1] = Some(h);
            }
        }
    }
}

/// 路線ごとの、止まる所の駅の番号、区間の時間の累積の和、待ちの見込み。
struct LineInfo {
    at: Vec<usize>,
    prefix: Vec<u64>,
    /// 運転間隔の見込みの半分。`None` の路線は乗り換えに使わない。
    wait: Option<u64>,
}

impl LineInfo {
    /// 止まる所の番号 `k` から、進む向きに `j` まで乗る時間の見込み。
    fn ride(&self, k: usize, j: usize) -> u64 {
        let (a, b) = (self.prefix[k], self.prefix[j]);
        if j > k {
            b - a
        } else {
            self.prefix[self.prefix.len() - 1] - a + b
        }
    }
}

/// 路線ごとの止まる所と、歩いて乗り換えられる駅の組 `changes` から、駅の組の表を作る。路線は ID の順に、`changes` は
/// 降りる駅の ID の順に渡す。
///
/// 乗り換えなしの路線は、組ごとにすべて持つ。乗り換え 1 回の進路は、組ごとに見込みの費用（両方の路線の待ちと
/// 乗る時間）がいちばん小さいもの 1 つを持つ。乗る駅ごとに、1 本で行ける駅（乗り換える駅）へは路線の違う安い
/// 区切りを 2 つだけ残し、乗り換え先の路線ごとに止まる所を進む順に 1 度たどって選ぶ。手間は「駅の数 × 路線の
/// 止まる所の数の和」で、組ごとに乗り換える駅をすべて試す S² × S にはならない。歩いて乗り換えられる駅へは、
/// 乗り換える駅から歩く時間を足して安い区切りを広げておく。費用の同じ進路は（乗る路線、最初に降りる駅、乗り換え先の
/// 路線）の ID の小さい順に選ぶ。
fn build_table(
    lines: &[LineShape],
    changes: &[ChangeWalk],
) -> Vec<((StationId, StationId), PairRoutes)> {
    let mut ids: Vec<StationId> = lines
        .iter()
        .flat_map(|l| l.stops.iter().map(|s| s.station))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let n = ids.len();
    let dense = |s: StationId| ids.binary_search(&s).expect("駅の番号がない");
    // 駅ごとの、歩いて乗り換えられる駅の番号と、歩く時間。どの路線も止まらない駅は使わない。
    let mut near: Vec<SmallVec<[(usize, u32); 4]>> = vec![SmallVec::new(); n];
    for c in changes {
        if let (Ok(x), Ok(y)) = (ids.binary_search(&c.from), ids.binary_search(&c.to)) {
            near[x].push((y, c.seconds));
        }
    }
    let infos: Vec<LineInfo> = lines
        .iter()
        .map(|l| {
            let usable = l.trains > 0 && l.segments.len() == l.stops.len();
            let live = LineLive::new(l.trains, &l.segments);
            LineInfo {
                at: l.stops.iter().map(|s| dense(s.station)).collect(),
                wait: usable.then(|| live.headway(0) / 2),
                prefix: live.prefix,
            }
        })
        .collect();
    // 駅ごとの止まる所。（路線の添え字、止まる所の番号）を、路線の ID の順、番号の順に並べる。
    let mut at: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    for (li, info) in infos.iter().enumerate() {
        for (k, x) in info.at.iter().enumerate() {
            at[*x].push((li, k));
        }
    }
    let order = |v: usize| u16::try_from(v).expect("駅が多すぎる");
    // 駅ごとの、1 本で行ける駅への乗り換えなしの路線（すべて）と、乗り換えに使える安い区切り（2 つまで）。
    // どちらも行き先の駅の番号の順に並べる。
    let mut rows: Vec<Vec<(usize, SmallVec<[Direct; 2]>)>> = Vec::with_capacity(n);
    let mut reach: Vec<Vec<(usize, Best2)>> = Vec::with_capacity(n);
    let mut directs: Vec<SmallVec<[Direct; 2]>> = vec![SmallVec::new(); n];
    let mut best: Vec<Best2> = vec![[None, None]; n];
    let mut seen = vec![false; n];
    let mut touched: Vec<usize> = Vec::new();
    for from in &at {
        for &(li, k) in from {
            let (shape, info) = (&lines[li], &infos[li]);
            let m = shape.stops.len();
            let src = shape.stops[k];
            for d in 1..m {
                let j = (k + d) % m;
                let to = shape.stops[j];
                if to.station != src.station {
                    let b = info.at[j];
                    if !seen[b] {
                        seen[b] = true;
                        touched.push(b);
                    }
                    let direct = Direct {
                        line: shape.line,
                        dir: src.board_dir,
                        board: order(k),
                        alight: order(j),
                    };
                    directs[b].push(direct);
                    if let Some(wait) = info.wait {
                        let cost = wait + info.ride(k, j);
                        let li = u16::try_from(li).expect("路線が多すぎる");
                        keep_best2(&mut best[b], Hop { direct, li, cost });
                    }
                }
                if to.terminal {
                    break;
                }
            }
        }
        touched.sort_unstable();
        let mut row = Vec::with_capacity(touched.len());
        let mut hops = Vec::new();
        for b in touched.drain(..) {
            seen[b] = false;
            row.push((b, std::mem::take(&mut directs[b])));
            let h = std::mem::take(&mut best[b]);
            if h[0].is_some() {
                hops.push((b, h));
            }
        }
        rows.push(row);
        reach.push(hops);
    }
    // 乗る駅ごとに、乗り換え 1 回の進路を、降りる駅ごとに 1 つ選ぶ。乗り換え先の路線ごとに、止まる所を進む順に
    // たどり、そこまでに乗り換えられた所のうち、いちばん安く乗れる所を覚えながら進む。路線の止まる所の数の和に
    // 比例する手間で、乗る駅 1 つぶんが済む。
    let runs: Vec<Option<Runs>> = lines
        .iter()
        .zip(&infos)
        .map(|(l, info)| info.wait.map(|w| Runs::new(l, info, w)))
        .collect();
    let mut into: Vec<Into2> = vec![NO_INTO; n];
    // 降りる駅ごとの、いちばんよい進路の選ぶ順（[`pack_key`]）と、乗り換え先の路線の乗る所と降りる所。
    let mut picks: Vec<u128> = vec![u128::MAX; n];
    let mut seconds: Vec<(u16, u16)> = vec![(0, 0); n];
    let mut table = Vec::new();
    for (a, row) in rows.into_iter().enumerate() {
        for (x, h) in &reach[a] {
            let from = u32::try_from(*x).expect("駅が多すぎる");
            for hop in h.iter().flatten() {
                let cost = i64::try_from(hop.cost).expect("費用があふれた");
                keep_into(&mut into[*x], (cost, hop.li, from));
                // 乗った駅へ歩いて戻って乗り換えるくらいなら、はじめから乗り換え先に乗る。
                for (y, walk) in near[*x].iter().filter(|(y, _)| *y != a) {
                    keep_into(&mut into[*y], (cost + i64::from(*walk), hop.li, from));
                }
            }
        }
        for (li2, line_runs) in runs.iter().enumerate() {
            let Some(r) = line_runs else {
                continue;
            };
            let l2 = u16::try_from(li2).expect("路線が多すぎる");
            // 駅 `x` で乗り換え先に乗るときの、乗り換える前の費用と路線と降りる駅。乗り換え先と同じ路線は使わない。
            let board = |x: u32| -> (i64, u16, u32) {
                let h = &into[x as usize];
                h[usize::from(h[0].1 == l2)]
            };
            let offer = |b: &RunStop, cost: i64, by: &Boarding| {
                if b.x as usize == a {
                    return;
                }
                let cost = u64::try_from(cost).expect("費用が負");
                let key = pack_key(cost, by.l1, by.x, l2);
                if key < picks[b.x as usize] {
                    picks[b.x as usize] = key;
                    seconds[b.x as usize] = (by.j, b.j);
                }
            };
            r.sweep(board, offer);
        }
        for (x, _) in &reach[a] {
            into[*x] = NO_INTO;
            for (y, _) in &near[*x] {
                into[*y] = NO_INTO;
            }
        }
        // 乗り換えなしの行と乗り換えの行を、降りる駅の番号の順に合わせて並べる。
        let mut direct = row.into_iter().peekable();
        for (b, pick) in picks.iter_mut().enumerate() {
            let mut routes = PairRoutes::default();
            if direct.peek().is_some_and(|(d, _)| *d == b) {
                routes.direct = direct.next().expect("行がない").1;
            }
            let key = std::mem::replace(pick, u128::MAX);
            if key != u128::MAX {
                let (l1, x, l2) = unpack_key(key);
                let x = x as usize;
                let k = reach[a]
                    .binary_search_by_key(&x, |(t, _)| *t)
                    .expect("乗り換える駅への区切りがない");
                let first = reach[a][k]
                    .1
                    .iter()
                    .flatten()
                    .find(|h| h.li == l1)
                    .expect("乗り換える前の路線がない")
                    .direct;
                let shape = &lines[usize::from(l2)];
                let (board, alight) = seconds[b];
                let y = infos[usize::from(l2)].at[usize::from(board)];
                let walk = if y == x {
                    0
                } else {
                    let hit = near[x].iter().find(|(t, _)| *t == y);
                    hit.expect("歩いて乗り換えられない駅を選んだ").1
                };
                routes.transfer = Some(TransferRoute {
                    first,
                    at: ids[x],
                    then: ids[y],
                    walk,
                    second: Direct {
                        line: shape.line,
                        dir: shape.stops[usize::from(board)].board_dir,
                        board,
                        alight,
                    },
                });
            }
            if !routes.direct.is_empty() || routes.transfer.is_some() {
                table.push(((ids[a], ids[b]), routes));
            }
        }
    }
    table
}

/// 区切りの路線がないことを表す路線の添え字。
const NO_LINE: u16 = u16::MAX;

/// 乗り換えの進路を選ぶ順を 1 つの整数に詰める。（費用、乗る路線、最初に降りる駅、乗り換え先の路線）の小さい順で、
/// 路線の添え字は路線の ID の順、駅の番号は駅の ID の順なので、ID の代わりに比べてよい。
fn pack_key(cost: u64, l1: u16, x: u32, l2: u16) -> u128 {
    (u128::from(cost) << 64) | (u128::from(l1) << 48) | (u128::from(x) << 16) | u128::from(l2)
}

/// [`pack_key`] で詰めた（乗る路線、最初に降りる駅、乗り換え先の路線）。
fn unpack_key(key: u128) -> (u16, u32, u16) {
    let l1 = u16::try_from((key >> 48) & 0xffff).expect("路線の添え字");
    let x = u32::try_from((key >> 16) & 0xffff_ffff).expect("駅の番号");
    let l2 = u16::try_from(key & 0xffff).expect("路線の添え字");
    (l1, x, l2)
}

/// 乗り換え先の路線の止まる所を、乗ったまま進める並びに分けたもの。往復の路線は、終点から次の終点までの並びが
/// 2 つある。並びの先頭の終点で乗った人は、並びの終わりまで進める。環状の路線は、どこで乗っても 1 周の手前まで
/// 進める。
struct Runs {
    /// 止まる所。往復の路線は並びを続けて持ち、並びの終わりを `ends` に持つ。環状の路線は進路の順に 1 周ぶん持つ。
    stops: Vec<RunStop>,
    ends: Vec<usize>,
    looped: bool,
    /// 1 周の時間と、待ちの見込み。
    total: i64,
    wait: i64,
}

/// [`Runs`] の止まる所。
#[derive(Clone, Copy, Debug)]
struct RunStop {
    /// 駅の番号。
    x: u32,
    /// 止まる所の番号。
    j: u16,
    /// 次の止まる所までの区間の時間。
    seg: i64,
    /// 進路の先頭の止まる所から、ここまでの区間の時間の和。
    before: i64,
}

/// 乗り換えの候補。乗り換える前の費用から乗る所までの区間の時間の和を引いた値 `val` と、乗る路線、最初に降りる駅、
/// 乗り換え先の路線に乗る止まる所の番号。（`val`、乗る路線、最初に降りる駅）の小さい順に選ぶ。
#[derive(Clone, Copy, Debug)]
struct Boarding {
    val: i64,
    l1: u16,
    x: u32,
    j: u16,
}

impl Boarding {
    const NONE: Boarding = Boarding {
        val: i64::MAX,
        l1: NO_LINE,
        x: u32::MAX,
        j: 0,
    };

    fn key(&self) -> (i64, u16, u32) {
        (self.val, self.l1, self.x)
    }

    fn min(self, other: Boarding) -> Boarding {
        if other.key() < self.key() {
            other
        } else {
            self
        }
    }
}

impl Runs {
    fn new(shape: &LineShape, info: &LineInfo, wait: u64) -> Runs {
        let signed = |v: u64| i64::try_from(v).expect("区間の時間があふれた");
        let m = shape.stops.len();
        let stop = |k: usize| RunStop {
            x: u32::try_from(info.at[k]).expect("駅が多すぎる"),
            j: u16::try_from(k).expect("駅が多すぎる"),
            seg: signed(info.prefix[k + 1] - info.prefix[k]),
            before: signed(info.prefix[k]),
        };
        let mut stops = Vec::new();
        let mut ends = Vec::new();
        for t in (0..m).filter(|k| shape.stops[*k].terminal) {
            stops.push(stop(t));
            let mut k = t;
            for _ in 1..m {
                k = (k + 1) % m;
                stops.push(stop(k));
                if shape.stops[k].terminal {
                    break;
                }
            }
            ends.push(stops.len());
        }
        let looped = ends.is_empty();
        if looped {
            stops = (0..m).map(stop).collect();
        }
        Runs {
            stops,
            ends,
            looped,
            total: signed(info.prefix[m]),
            wait: signed(wait),
        }
    }

    /// 乗り換えられる駅（`board` が乗り換える前の費用と路線と降りる駅を返す駅。路線が [`NO_LINE`] なら乗り換えられない）から、
    /// 乗ったまま行ける止まる所 `b` ごとに、いちばん安く乗れる候補を `offer(b, 費用, 候補)` で渡す。費用は、
    /// 乗り換える前の費用と、この路線の待ちと乗る時間の和である。
    fn sweep(
        &self,
        board: impl Fn(u32) -> (i64, u16, u32),
        mut offer: impl FnMut(&RunStop, i64, &Boarding),
    ) {
        let cand = |s: &RunStop, base: i64| -> Boarding {
            let (c, l1, x) = board(s.x);
            if l1 == NO_LINE {
                Boarding::NONE
            } else {
                Boarding {
                    val: c - base,
                    l1,
                    x,
                    j: s.j,
                }
            }
        };
        if self.looped {
            // `k` より前の止まる所で乗れば before[k] − before[j]、後で乗れば 1 周を足した時間で着く。
            let m = self.stops.len();
            let mut after = vec![Boarding::NONE; m + 1];
            for j in (0..m).rev() {
                after[j] = after[j + 1].min(cand(&self.stops[j], self.stops[j].before));
            }
            let mut before = Boarding::NONE;
            for (k, s) in self.stops.iter().enumerate() {
                let mut late = after[k + 1];
                if late.l1 != NO_LINE {
                    late.val += self.total;
                }
                let b = before.min(late);
                if b.l1 != NO_LINE {
                    offer(s, b.val + s.before + self.wait, &b);
                }
                before = before.min(cand(s, s.before));
            }
            return;
        }
        let mut start = 0;
        for &end in &self.ends {
            let run = &self.stops[start..end];
            start = end;
            let mut acc = 0_i64;
            let mut best = Boarding::NONE;
            for w in 0..run.len() - 1 {
                best = best.min(cand(&run[w], acc));
                acc += run[w].seg;
                if best.l1 != NO_LINE {
                    offer(&run[w + 1], best.val + acc + self.wait, &best);
                }
            }
        }
    }
}

/// 路線の、いまの走っている本数と区間の時間。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineLive {
    /// 走っている列車の数。0 の路線は候補にしない。
    pub running: u32,
    /// 止まる要素の順の、区間の時間の累積の和。先頭は 0 で、最後は 1 周の時間である。
    pub prefix: Vec<u64>,
    /// `prefix` と同じ形の、混んでいるために長く感じる分を足した時間の累積の和。いまの時間帯から先の
    /// [`AHEAD_SLOTS`] つぶんを、時間帯の順に持つ。
    felt: [Vec<u64>; AHEAD_SLOTS],
    /// 同じ時間帯の順の、1 周の時間。
    laps: [u64; AHEAD_SLOTS],
}

/// 混み具合の見込みを持つ、いまから先の時間帯の数。家を出てから列車に乗るまでに、駅まで歩いて待つので、
/// 乗るころの時間帯の見込みを使う。
const AHEAD_SLOTS: usize = 3;

impl LineLive {
    /// 止まる要素ごとの区間の時間 `segments` から作る。
    pub fn new(running: u32, segments: &[u32]) -> LineLive {
        let mut prefix = Vec::with_capacity(segments.len() + 1);
        let mut acc = 0_u64;
        prefix.push(0);
        for s in segments {
            acc += u64::from(*s);
            prefix.push(acc);
        }
        let felt = core::array::from_fn(|_| prefix.clone());
        LineLive {
            running,
            laps: [acc; AHEAD_SLOTS],
            prefix,
            felt,
        }
    }

    /// [`LineLive::new`] に、tick `now` から先の混み具合の見込み `crowd` を足したもの。
    pub fn with_crowd(running: u32, segments: &[u32], crowd: &LineCrowd, now: u64) -> LineLive {
        LineLive::by_slot(running, segments, |_| segments.to_vec(), crowd, now)
    }

    /// [`LineLive::with_crowd`] と同じだが、区間の時間も時間帯ごとの見込み `ticks_at` を使う。
    fn by_slot(
        running: u32,
        segments: &[u32],
        ticks_at: impl Fn(usize) -> Vec<u32>,
        crowd: &LineCrowd,
        now: u64,
    ) -> LineLive {
        let mut live = LineLive::new(running, segments);
        for ahead in 0..AHEAD_SLOTS {
            let slot = crowd_slot(now + ahead as u64 * CROWD_SLOT_TICKS);
            let (mut felt, mut lap) = (0, 0);
            for (k, s) in ticks_at(slot).into_iter().map(u64::from).enumerate() {
                lap += s;
                felt += s + felt_extra(s, crowd.load_permille(k, slot, running));
                live.felt[ahead][k + 1] = felt;
            }
            live.laps[ahead] = lap;
        }
        live
    }

    /// 止まる要素の順の番号 `from` から、進む向きに `to` まで乗る時間。`ahead` 番目の時間帯の混み具合で長く感じる分を
    /// 含む。番号が区間の時間の数を超えれば `None`。
    fn ride(&self, from: u16, to: u16, ahead: usize) -> Option<u64> {
        let felt = &self.felt[ahead.min(AHEAD_SLOTS - 1)];
        let a = *felt.get(usize::from(from))?;
        let b = *felt.get(usize::from(to))?;
        Some(if to > from {
            b - a
        } else {
            felt.last()? - a + b
        })
    }

    /// `ahead` 番目の時間帯の運転間隔。
    fn headway(&self, ahead: usize) -> u64 {
        self.laps[ahead.min(AHEAD_SLOTS - 1)] / u64::from(self.running.max(1))
    }
}

/// 鉄道の候補。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RideOffer {
    /// 費用（移動の秒）。
    pub cost: u64,
    pub board: StationId,
    pub line: LineId,
    pub dir: u8,
    pub alight: StationId,
    /// 乗る駅の出入口。
    pub door: SidewalkPos,
    /// 乗り換え。`alight` は乗り換える駅になる。
    pub transfer: Option<Transfer>,
    /// 乗る駅まで歩く時間の見積もり（移動の秒）。
    pub walk_to_board: u64,
}

/// 費用の同じ候補を選ぶ順。（費用、乗る駅、降りる駅、乗り換えるか、路線、乗り換える駅、乗り換え先の路線）。
/// 乗り換えるかを路線より先に比べるので、費用が同じなら、路線の ID にかかわらず乗り換えない進路を選ぶ。
type OfferKey = (
    u64,
    StationId,
    StationId,
    bool,
    LineId,
    Option<StationId>,
    Option<LineId>,
);

/// 1 tick の移動の選び方に使う、駅の組の表といまの路線の様子。
#[derive(Clone, Debug)]
pub struct RideChoice<'a> {
    planner: &'a RailPlanner,
    live: BTreeMap<LineId, LineLive>,
    /// 待ち行列ごとの、いま並ぶ人を運びきるまでに見送る列車の数。0 なら載せない。
    passed_up: BTreeMap<QueueKey, u64>,
    fares: Fares,
    /// いまの tick。時間帯の始まりからの長さで、乗るころの時間帯を求める。
    now: u64,
}

impl<'a> RideChoice<'a> {
    /// いまの鉄道から作る。
    pub fn new(planner: &'a RailPlanner, rail: &Rail, now: Tick) -> RideChoice<'a> {
        let mut running = BTreeMap::<LineId, u32>::new();
        for (_, t) in rail.trains() {
            *running.entry(t.line).or_default() += 1;
        }
        for (_, b) in rail.buses() {
            *running.entry(b.line).or_default() += 1;
        }
        let count = |id: LineId| running.get(&id).copied().filter(|n| *n > 0);
        let trains = rail.lines().filter(|(_, l)| !l.stopped);
        let trains = trains.filter_map(|(id, l)| {
            let live = LineLive::with_crowd(count(id)?, l.segment_ticks(), l.crowd(), now.0);
            Some((id, live))
        });
        let buses = rail.bus_lines().filter_map(|(id, l)| {
            let ticks = |slot| l.ticks_at(slot);
            let live = LineLive::by_slot(count(id)?, l.segment_ticks(), ticks, l.crowd(), now.0);
            Some((id, live))
        });
        let live = trains.chain(buses).collect();
        // 直前の列車に乗りきれずに人が残った所では、少なくとも 1 本見送る。
        let mut passed_up: BTreeMap<QueueKey, u64> =
            rail.left_behind().iter().map(|k| (*k, 1)).collect();
        for (key, q) in rail.queues() {
            let trains = (q.len() / capacity(key.1)) as u64;
            if trains > 0 {
                let n = passed_up.entry(*key).or_default();
                *n = trains.max(*n);
            }
        }
        RideChoice {
            now: now.0,
            ..RideChoice::from_parts(planner, live, passed_up, rail.fares().clone())
        }
    }

    /// 路線の様子を直接渡して作る。ベンチマークで使う。
    pub fn from_parts(
        planner: &'a RailPlanner,
        live: BTreeMap<LineId, LineLive>,
        passed_up: BTreeMap<QueueKey, u64>,
        fares: Fares,
    ) -> RideChoice<'a> {
        RideChoice {
            planner,
            live,
            passed_up,
            fares,
            now: 0,
        }
    }

    /// 候補になる路線が 1 本もないか。
    pub fn is_empty(&self) -> bool {
        self.live.is_empty() || self.planner.doors.is_empty()
    }

    /// 駅 `at` から `d` に乗る区切りの、待ちと、`ahead` 番目の時間帯の混み具合で感じる乗る時間。路線が候補にならないか、表を作ったあとに路線の形が
    /// 変わっていれば `None`（表は路線が変わるたびに作り直す）。
    fn leg_cost(&self, at: StationId, d: &Direct, ahead: usize) -> Option<u64> {
        let live = self.live.get(&d.line)?;
        let ride = live.ride(d.board, d.alight, ahead)?;
        let headway = live.headway(ahead);
        let passed_up = self
            .passed_up
            .get(&(at, d.line, d.dir))
            .copied()
            .unwrap_or(0);
        Some(headway / 2 + passed_up * headway + ride)
    }

    /// 出入口が `from` の建物から、出入口が `to` の建物へ向かう鉄道の候補。運賃は基準の重み（[`FARE_SECONDS`]）で
    /// 費用に足す。世帯の蓄えで運賃の重さを変えるときは [`RideChoice::offer_for`] を使う。
    pub fn offer(&self, from: &WalkEnd, to: &WalkEnd) -> Option<RideOffer> {
        self.offer_paying(from, to, |fare| u64::from(fare) * FARE_SECONDS)
    }

    /// [`RideChoice::offer`] と同じだが、運賃を蓄え `savings` の世帯の重さ（[`money_seconds`]）で費用に足す。
    pub fn offer_for(&self, from: &WalkEnd, to: &WalkEnd, savings: Money) -> Option<RideOffer> {
        self.offer_paying(from, to, |fare| money_seconds(u64::from(fare), savings))
    }

    /// 出入口が `from` の建物から、出入口が `to` の建物へ向かう鉄道の候補。路線の運賃を `seconds` で秒に直して費用に
    /// 足す。乗り換えるときは、2 本の路線で払う運賃（[`journey_fare`]）を足す。乗り換え 1 回の進路も比べる。費用の同じ組は、乗る駅、降りる駅の ID の小さい順に選び、同じ組なら
    /// 乗り換えない進路を先にして、そのあとは（路線、乗り換える駅、乗り換え先の路線）の ID の小さい順に選ぶ。
    /// 乗り換えの進路は、運賃を見ずに組ごとに 1 つへ絞ったもの（[`PairRoutes`]）である。
    fn offer_paying(
        &self,
        from: &WalkEnd,
        to: &WalkEnd,
        seconds: impl Fn(u16) -> u64,
    ) -> Option<RideOffer> {
        if self.is_empty() {
            return None;
        }
        let starts = self.planner.near(from, Side::Board);
        if starts.is_empty() {
            return None;
        }
        let goals = self.planner.near(to, Side::Alight);
        let mut best: Option<(OfferKey, RideOffer)> = None;
        let mut consider = |key: OfferKey, offer: RideOffer| {
            if best.as_ref().is_none_or(|(k, _)| key < *k) {
                best = Some((key, offer));
            }
        };
        // `starts` と `goals` は歩く時間の短い順なので、歩く時間といちばん安い運賃だけで今のいちばんを超えたら、残りは見ない。
        let lowest = seconds(self.fares.lowest());
        let mut bound = u64::MAX;
        for (a, wa) in &starts {
            if goals.first().is_none_or(|(_, wb)| wa + wb + lowest > bound) {
                break;
            }
            let (sa, _, door) = self.planner.doors[*a as usize];
            // 駅に着くころが、いまから何番目の時間帯か。
            let ahead = ((self.now % CROWD_SLOT_TICKS + wa) / CROWD_SLOT_TICKS) as usize;
            for (b, wb) in &goals {
                let walk = wa + wb;
                if walk + lowest > bound {
                    break;
                }
                let (sb, _, _) = self.planner.doors[*b as usize];
                let Some(routes) = self.planner.routes(sa, sb) else {
                    continue;
                };
                for d in &routes.direct {
                    let Some(leg) = self.leg_cost(sa, d, ahead) else {
                        continue;
                    };
                    let cost = walk + leg + seconds(self.fares.of(d.line));
                    bound = bound.min(cost);
                    consider(
                        (cost, sa, sb, false, d.line, None, None),
                        RideOffer {
                            cost,
                            board: sa,
                            line: d.line,
                            dir: d.dir,
                            alight: sb,
                            door,
                            transfer: None,
                            walk_to_board: *wa,
                        },
                    );
                }
                let Some(t) = &routes.transfer else {
                    continue;
                };
                let (Some(first), Some(second)) = (
                    self.leg_cost(sa, &t.first, ahead),
                    self.leg_cost(t.then, &t.second, ahead),
                ) else {
                    continue;
                };
                let fare = journey_fare(self.fares.of(t.first.line), self.fares.of(t.second.line));
                let cost =
                    walk + first + TRANSFER_SECONDS + u64::from(t.walk) + second + seconds(fare);
                bound = bound.min(cost);
                consider(
                    (
                        cost,
                        sa,
                        sb,
                        true,
                        t.first.line,
                        Some(t.at),
                        Some(t.second.line),
                    ),
                    RideOffer {
                        cost,
                        board: sa,
                        line: t.first.line,
                        dir: t.first.dir,
                        alight: t.at,
                        door,
                        transfer: Some(Transfer {
                            board: t.then,
                            line: t.second.line,
                            dir: t.second.dir,
                            alight: sb,
                        }),
                        walk_to_board: *wa,
                    },
                );
            }
        }
        best.map(|(_, o)| o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rail::TRAIN_CAPACITY;
    use crate::units::LaneOffset;
    use std::collections::BTreeMap;

    fn station(index: u32) -> StationId {
        StationId {
            index,
            generation: 0,
        }
    }

    fn line(index: u32) -> LineId {
        LineId {
            index,
            generation: 0,
        }
    }

    /// 駅 `i` の出入口を、マス (`x`, 0) に置く。
    fn door(i: u32, x: i64) -> (StationId, TilePos, SidewalkPos) {
        let t = TilePos::new(x, 0);
        let pos = SidewalkPos {
            tile: t,
            step: (1, 0),
            along: LaneOffset(0),
        };
        (station(i), t, pos)
    }

    /// 駅の並び `stations` の往復の路線を、区間の時間 `segment` で 1 本走らせる形。
    fn shape(id: u32, stations: &[u32], segment: u32) -> LineShape {
        let s: Vec<StationId> = stations.iter().map(|i| station(*i)).collect();
        LineShape::uniform(line(id), line_stops_of(&s, false), segment)
    }

    fn choice<'a>(planner: &'a RailPlanner, lines: &[LineShape]) -> RideChoice<'a> {
        let live = lines
            .iter()
            .map(|l| (l.line, LineLive::new(l.trains, &l.segments)))
            .collect::<BTreeMap<_, _>>();
        RideChoice::from_parts(planner, live, BTreeMap::new(), Fares::new(5))
    }

    /// 同じ駅を結ぶ路線が 2 本あれば、少し遅くても運賃の安いほうを選ぶ。蓄えの多い世帯は、運賃を軽く見て速いほうに
    /// 乗る。
    #[test]
    fn a_cheaper_line_wins_over_a_slightly_faster_one() {
        let lines = [shape(0, &[0, 3], 100), shape(1, &[0, 3], 150)];
        let planner = RailPlanner::from_shapes(far_doors(), &lines);
        let mut c = choice(&planner, &lines);
        let (from, to) = (
            WalkEnd::at(TilePos::new(0, 0)),
            WalkEnd::at(TilePos::new(1_000, 0)),
        );
        assert_eq!(c.offer(&from, &to).unwrap().line, line(0));
        c.fares.set(line(0), Some(15));
        let o = c.offer(&from, &to).unwrap();
        assert_eq!((o.line, o.cost), (line(1), 300 + 5 * FARE_SECONDS));
        let rich = crate::happiness::SAVINGS_FOR_FULL_BONUS;
        assert_eq!(c.offer_for(&from, &to, rich).unwrap().line, line(0));
    }

    /// 乗り換える進路には、2 本の路線の高いほうの運賃を 1 回だけ足す。
    #[test]
    fn a_transfer_costs_the_dearer_fare_once() {
        let lines = [shape(0, &[0, 1], 100), shape(1, &[1, 3], 100)];
        let planner = RailPlanner::from_shapes(far_doors(), &lines);
        for (first, second) in [(2, 9), (9, 2)] {
            let mut c = choice(&planner, &lines);
            c.fares.set(line(0), Some(first));
            c.fares.set(line(1), Some(second));
            let o = c
                .offer(
                    &WalkEnd::at(TilePos::new(0, 0)),
                    &WalkEnd::at(TilePos::new(1_000, 0)),
                )
                .unwrap();
            assert_eq!(o.cost, 400 + TRANSFER_SECONDS + 9 * FARE_SECONDS);
        }
    }

    /// 遠い駅の路線の運賃が安ければ、近い駅の候補が見つかったあとも見落とさない。
    #[test]
    fn a_farther_station_with_a_cheaper_line_is_seen() {
        let doors = vec![door(0, 0), door(1, 20), door(2, 1_000)];
        let lines = [shape(0, &[0, 2], 100), shape(1, &[1, 2], 100)];
        let planner = RailPlanner::from_shapes(doors, &lines);
        let mut c = choice(&planner, &lines);
        c.fares.set(line(0), Some(20));
        c.fares.set(line(1), Some(0));
        let o = c
            .offer(
                &WalkEnd::at(TilePos::new(0, 0)),
                &WalkEnd::at(TilePos::new(1_000, 0)),
            )
            .unwrap();
        assert_eq!((o.board, o.line), (station(1), line(1)));
    }

    /// 駅 0 と駅 3 の出入口だけを、遠く離して置く。乗り換える駅（1、2）は、どちらの建物からも遠い。
    fn far_doors() -> Vec<(StationId, TilePos, SidewalkPos)> {
        vec![door(0, 0), door(1, 500), door(2, 600), door(3, 1_000)]
    }

    /// 直接行ける路線がない組は、乗り換え 1 回で結ぶ。費用は、両方の路線の待ちと乗る時間に、乗り換えの手間と
    /// 駅まで歩く時間と運賃を足したものである。
    #[test]
    fn a_pair_without_a_direct_line_is_joined_by_one_transfer() {
        let lines = [shape(0, &[0, 1], 100), shape(1, &[1, 3], 100)];
        let planner = RailPlanner::from_shapes(far_doors(), &lines);
        let o = choice(&planner, &lines)
            .offer(
                &WalkEnd::at(TilePos::new(0, 0)),
                &WalkEnd::at(TilePos::new(1_000, 0)),
            )
            .expect("乗り換えの候補がない");
        assert_eq!(
            (o.board, o.line, o.alight),
            (station(0), line(0), station(1))
        );
        assert_eq!(
            o.transfer,
            Some(Transfer {
                board: station(1),
                line: line(1),
                dir: 0,
                alight: station(3),
            })
        );
        // 往復の 1 周は 200 tick で、1 本なので待ちは 100。乗るのは 100。
        assert_eq!(
            o.cost,
            (100 + 100) * 2 + TRANSFER_SECONDS + 5 * FARE_SECONDS
        );
    }

    /// 出入口が 2 つある駅は、出発と行き先のそれぞれに近いほうの出入口を使い、候補の数には 1 つと数える。
    #[test]
    fn a_station_with_two_doors_is_one_candidate_through_the_nearer_door() {
        let doors = vec![
            door(0, 0),
            door(0, 30),
            door(1, 32),
            door(2, 33),
            door(3, 1_000),
            door(3, 1_030),
        ];
        let lines = [
            shape(0, &[0, 3], 100),
            shape(1, &[1, 3], 100),
            shape(2, &[2, 3], 100),
        ];
        let planner = RailPlanner::from_shapes(doors, &lines);
        let c = choice(&planner, &lines);
        let end = |x| WalkEnd::at(TilePos::new(x, 0));
        for (x, near) in [(1, 0), (29, 30)] {
            let o = c.offer(&end(x), &end(1_029)).expect("候補がない");
            assert_eq!((o.board, o.alight), (station(0), station(3)));
            assert_eq!(o.door.tile.x, near);
            assert_eq!(o.walk_to_board, walk_seconds(TILE_MM.unsigned_abs()));
            let ride = 100 + 100 + 5 * FARE_SECONDS;
            assert_eq!(o.cost, 2 * o.walk_to_board + ride);
        }
        let near = planner.near(&end(31), Side::Board);
        let ids: Vec<_> = near
            .iter()
            .map(|(i, _)| planner.doors[*i as usize].0)
            .collect();
        assert_eq!(ids, [station(0), station(1), station(2)]);
    }

    /// 建物のすぐ前に別の路線の駅が [`NEAR_STATIONS`] つ並んでいても、その先にある、行き先まで行ける路線の駅を
    /// 見落とさない。乗る側でも降りる側でも同じである。
    #[test]
    fn a_line_is_seen_past_nearer_stations_of_other_lines() {
        let doors = vec![
            door(0, 1),
            door(1, 2),
            door(2, 3),
            door(3, 10),
            door(4, 500),
            door(5, 1_000),
        ];
        let lines = [
            shape(0, &[0, 4], 100),
            shape(1, &[1, 4], 100),
            shape(2, &[2, 4], 100),
            shape(3, &[3, 5], 100),
        ];
        let planner = RailPlanner::from_shapes(doors, &lines);
        let (here, there) = (
            WalkEnd::at(TilePos::new(0, 0)),
            WalkEnd::at(TilePos::new(1_000, 0)),
        );
        for (from, to, board, alight) in [(&here, &there, 3, 5), (&there, &here, 5, 3)] {
            let o = choice(&planner, &lines)
                .offer(from, to)
                .expect("行き先まで行ける路線を見落とした");
            assert_eq!(
                (o.board, o.line, o.alight, o.transfer),
                (station(board), line(3), station(alight), None)
            );
        }
    }

    /// 環状の路線は、近いほうの駅が遠回りの向きなら、次に近い駅から乗る。別の路線の駅が手前に並んでいても同じで
    /// ある。
    #[test]
    fn a_loop_is_boarded_on_the_shorter_way_round() {
        let doors = vec![
            door(0, 1),
            door(1, 2),
            door(2, 3),
            door(3, 10),
            door(4, 12),
            door(5, 500),
            door(6, 1_000),
        ];
        let around: Vec<StationId> = [3, 5, 4, 6].map(station).to_vec();
        let lines = [
            shape(0, &[0, 5], 100),
            shape(1, &[1, 5], 100),
            shape(2, &[2, 5], 100),
            LineShape::uniform(line(3), line_stops_of(&around, true), 1_000),
        ];
        let planner = RailPlanner::from_shapes(doors, &lines);
        let o = choice(&planner, &lines)
            .offer(
                &WalkEnd::at(TilePos::new(0, 0)),
                &WalkEnd::at(TilePos::new(1_000, 0)),
            )
            .expect("環状の路線を見落とした");
        assert_eq!(
            (o.board, o.line, o.alight),
            (station(4), line(3), station(6))
        );
    }

    /// 残りの組を見ずに終わるのは、歩く時間だけで今のいちばんを超えたときに限る。同じ費用の組は、駅の ID の
    /// 小さいほうを選ぶ。
    #[test]
    fn stopping_early_keeps_the_id_order_of_ties() {
        // 家のすぐ前の駅 4 からは職場から 1 マスの駅 5 へ、家から 1 マスの駅 0 からは職場のすぐ前の駅 6 へ行ける。
        // 待ちも乗る時間も 0 なので、どちらも歩く時間だけの同じ費用になる。
        let doors = vec![door(0, 1), door(4, 0), door(5, 1_001), door(6, 1_000)];
        let lines = [shape(0, &[4, 5], 0), shape(1, &[0, 6], 0)];
        let planner = RailPlanner::from_shapes(doors, &lines);
        let o = choice(&planner, &lines)
            .offer(
                &WalkEnd::at(TilePos::new(0, 0)),
                &WalkEnd::at(TilePos::new(1_000, 0)),
            )
            .unwrap();
        assert_eq!((o.board, o.line), (station(0), line(1)));
    }

    /// 直接行ける路線があっても、乗り換えたほうが安いときだけ乗り換える。
    #[test]
    fn transfers_only_when_cheaper_than_the_direct_line() {
        for (slow, transfer) in [(100, false), (220, false), (300, true)] {
            let lines = [
                shape(0, &[0, 3], slow),
                shape(1, &[0, 1], 100),
                shape(2, &[1, 3], 100),
            ];
            let planner = RailPlanner::from_shapes(far_doors(), &lines);
            let o = choice(&planner, &lines)
                .offer(
                    &WalkEnd::at(TilePos::new(0, 0)),
                    &WalkEnd::at(TilePos::new(1_000, 0)),
                )
                .unwrap();
            assert_eq!(o.transfer.is_some(), transfer, "直接の区間 {slow} tick");
            let direct = slow * 2 + 5 * FARE_SECONDS as u32;
            let via = 400 + TRANSFER_SECONDS as u32 + 5 * FARE_SECONDS as u32;
            assert_eq!(o.cost, u64::from(direct.min(via)));
            if !transfer {
                assert_eq!((o.line, o.alight), (line(0), station(3)));
            }
        }
    }

    /// 同じ駅を結ぶ路線が 2 本あれば、混んだほうを避け、空いたほうに乗る。乗るころの時間帯の混み具合だけを見る。
    #[test]
    fn a_crowded_line_loses_to_an_empty_parallel_line() {
        let lines = [shape(0, &[0, 3], 200), shape(1, &[0, 3], 230)];
        let planner = RailPlanner::from_shapes(far_doors(), &lines);
        let seven = 7 * CROWD_SLOT_TICKS;
        let mut crowd = LineCrowd::new(2);
        for _ in 0..12 {
            // 止まる要素は、駅 3、駅 0 の順に並ぶ。駅 0 を出る区間は 1 番目である。
            crowd.measure(1, seven, TRAIN_CAPACITY, 1);
            crowd.end_day();
        }
        let picked = |now: u64| {
            let live = [
                (
                    line(0),
                    LineLive::with_crowd(1, &lines[0].segments, &crowd, now),
                ),
                (line(1), LineLive::new(1, &lines[1].segments)),
            ];
            RideChoice::from_parts(&planner, live.into(), BTreeMap::new(), Fares::new(5))
                .offer(
                    &WalkEnd::at(TilePos::new(0, 0)),
                    &WalkEnd::at(TilePos::new(1_000, 0)),
                )
                .unwrap()
                .line
        };
        assert_eq!(picked(seven), line(1));
        assert_eq!(picked(12 * CROWD_SLOT_TICKS), line(0));
    }

    /// 費用が同じなら、乗り換えない進路を選び、乗り換える進路どうしは（路線、乗り換える駅、乗り換え先の路線）の
    /// ID の小さい順に選ぶ。
    #[test]
    fn ties_follow_the_id_order() {
        // 路線 0 は駅 0、1、2 を、駅 1 と 2 のあいだを 0 tick で結ぶ。駅 1 で路線 2 に、駅 2 で路線 1 に
        // 乗り換えても同じ費用になる。乗り換える駅の ID が先に比べられ、駅 1 を選ぶ。
        let mut first = shape(0, &[0, 1, 2], 100);
        first.segments = vec![0, 0, 100, 100];
        let lines = [first, shape(1, &[2, 3], 100), shape(2, &[1, 3], 100)];
        let planner = RailPlanner::from_shapes(far_doors(), &lines);
        let o = choice(&planner, &lines)
            .offer(
                &WalkEnd::at(TilePos::new(0, 0)),
                &WalkEnd::at(TilePos::new(1_000, 0)),
            )
            .unwrap();
        assert_eq!((o.line, o.alight), (line(0), station(1)));
        assert_eq!(o.transfer.map(|t| t.line), Some(line(2)));
        // 乗り換える駅が同じなら、路線の ID の小さいほうに乗る。
        let lines = [
            shape(0, &[0, 1], 100),
            shape(1, &[0, 1], 100),
            shape(2, &[1, 3], 100),
        ];
        let planner = RailPlanner::from_shapes(far_doors(), &lines);
        let o = choice(&planner, &lines)
            .offer(
                &WalkEnd::at(TilePos::new(0, 0)),
                &WalkEnd::at(TilePos::new(1_000, 0)),
            )
            .unwrap();
        assert_eq!(o.line, line(0));
        // 乗り換えない進路と同じ費用なら、乗り換えない。直接の路線の区間を、乗り換えの費用と同じにする。
        let via = 400 + TRANSFER_SECONDS;
        let lines = [
            shape(0, &[0, 3], u32::try_from(via / 2).unwrap()),
            shape(1, &[0, 1], 100),
            shape(2, &[1, 3], 100),
        ];
        let planner = RailPlanner::from_shapes(far_doors(), &lines);
        let o = choice(&planner, &lines)
            .offer(
                &WalkEnd::at(TilePos::new(0, 0)),
                &WalkEnd::at(TilePos::new(1_000, 0)),
            )
            .unwrap();
        assert_eq!(o.cost, via + 5 * FARE_SECONDS);
        assert_eq!(o.transfer, None);
        // 直接の路線の ID が、乗り換える進路の路線の ID より大きくても、同じ費用なら乗り換えない。
        let lines = [
            shape(0, &[0, 1], 100),
            shape(1, &[1, 3], 100),
            shape(2, &[0, 3], u32::try_from(via / 2).unwrap()),
        ];
        let planner = RailPlanner::from_shapes(far_doors(), &lines);
        let o = choice(&planner, &lines)
            .offer(
                &WalkEnd::at(TilePos::new(0, 0)),
                &WalkEnd::at(TilePos::new(1_000, 0)),
            )
            .unwrap();
        assert_eq!(o.cost, via + 5 * FARE_SECONDS);
        assert_eq!((o.line, o.transfer), (line(2), None));
    }

    /// 乗り換えの進路を絞っても、組ごとの見込みの費用は、すべての（乗る路線、乗り換える駅、乗り換え先の路線）を
    /// 試したときのいちばん小さい値と同じになる。
    #[test]
    fn the_pruned_transfer_table_matches_a_full_search() {
        let mut r = crate::rng::rng(
            7,
            crate::rng::RngPurpose::JobAssignment,
            0,
            crate::units::Tick(0),
        );
        for _ in 0..40 {
            let stations = 6 + r.below(10);
            let lines: Vec<LineShape> = (0..2 + r.below(6))
                .map(|k| {
                    let mut seq: Vec<u32> = (0..stations).collect();
                    for i in (1..seq.len()).rev() {
                        let j = r.below(u32::try_from(i + 1).unwrap()) as usize;
                        seq.swap(i, j);
                    }
                    seq.truncate(2 + r.below(stations - 1) as usize);
                    let s: Vec<StationId> = seq.iter().map(|i| station(*i)).collect();
                    let looped = s.len() > 2 && r.below(3) == 0;
                    let stops = line_stops_of(&s, looped);
                    let segments = stops.iter().map(|_| 10 + r.below(200)).collect();
                    LineShape {
                        line: line(k),
                        stops,
                        segments,
                        trains: r.below(4),
                    }
                })
                .collect();
            let mut changes: Vec<ChangeWalk> = (0..r.below(2) * stations)
                .map(|_| ChangeWalk {
                    from: station(r.below(stations)),
                    to: station(r.below(stations)),
                    seconds: r.below(150),
                })
                .filter(|c| c.from != c.to)
                .collect();
            changes.sort_unstable();
            changes.dedup_by_key(|c| (c.from, c.to));
            let table = build_table(&lines, &changes);
            // すべてを試す見込みの費用。
            let hop = |l: &LineShape, from: StationId| -> Vec<(StationId, u64)> {
                if l.trains == 0 {
                    return Vec::new();
                }
                let live = LineLive::new(l.trains, &l.segments);
                let m = l.stops.len();
                let mut out = Vec::new();
                for k in 0..m {
                    if l.stops[k].station != from {
                        continue;
                    }
                    for d in 1..m {
                        let j = (k + d) % m;
                        let to = l.stops[j];
                        if to.station != from {
                            let ride = live.ride(k as u16, j as u16, 0).unwrap();
                            out.push((to.station, live.headway(0) / 2 + ride));
                        }
                        if to.terminal {
                            break;
                        }
                    }
                }
                out
            };
            for a in 0..stations {
                for b in 0..stations {
                    if a == b {
                        continue;
                    }
                    // 費用の同じ進路は、（乗る路線、乗り換える駅、乗り換え先の路線）の ID の小さい順に選ぶ。
                    // [`RideChoice::offer`] の選ぶ順のうち、乗り換える進路どうしを比べる部分と同じである。
                    let mut want: Option<(u64, LineId, StationId, LineId)> = None;
                    for l1 in &lines {
                        for (x, c1) in hop(l1, station(a)) {
                            let by_foot = changes
                                .iter()
                                .filter(|c| c.from == x && c.to != station(a))
                                .map(|c| (c.to, u64::from(c.seconds)));
                            for (y, walk) in by_foot.chain([(x, 0)]) {
                                for l2 in lines.iter().filter(|l| l.line != l1.line) {
                                    for (to, c2) in hop(l2, y) {
                                        let key = (c1 + walk + c2, l1.line, x, l2.line);
                                        if to == station(b) && want.is_none_or(|w| key < w) {
                                            want = Some(key);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let got = table
                        .iter()
                        .find(|(k, _)| *k == (station(a), station(b)))
                        .and_then(|(_, r)| r.transfer)
                        .map(|t| {
                            let cost = |d: &Direct| {
                                let l = lines.iter().find(|l| l.line == d.line).unwrap();
                                let live = LineLive::new(l.trains, &l.segments);
                                live.headway(0) / 2 + live.ride(d.board, d.alight, 0).unwrap()
                            };
                            // 乗り換え先には、歩いて着いた駅から乗る。
                            let l2 = lines.iter().find(|l| l.line == t.second.line).unwrap();
                            assert_eq!(l2.stops[usize::from(t.second.board)].station, t.then);
                            (
                                cost(&t.first) + u64::from(t.walk) + cost(&t.second),
                                t.first.line,
                                t.at,
                                t.second.line,
                            )
                        });
                    assert_eq!(got, want, "駅 {a} から {b}");
                }
            }
            // 表は（乗る駅、降りる駅）の順に並ぶ。
            assert!(table.windows(2).all(|w| w[0].0 < w[1].0));
        }
    }
}
