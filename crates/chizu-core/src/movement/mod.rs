//! 移動の主体（`Trips`）と、歩道を歩く人と車線を走る車の細かい計算。
//!
//! 移動の主体は、経路と、いまのリンクの上の位置（リンクの始まりからの距離）を持つ。
//! 1 tick に移動の 1 秒ぶん進み、行き先に着いたら消える。歩行者どうしはぶつからない。
//! 歩行者は交差点の横断歩道と、区間の途中の横切りで車道を渡り、渡るあいだは車を止める（`crossing`）。
//! 車は同じ車線の前の車との車間で速さを決め、ノードで次のリンクの車線へ移る。
//! 交差点では、衝突する向きの車に譲って停止線で待ち、停止線からノードの中心を通って出ていく腕の横断歩道を
//! 抜けるまでを、交差点の中の通り抜けの区間として進む（`junction`、`stop_line`）。
//! 建物から建物へ車で向かう移動は、歩く → 車 → 歩く の 3 つの区切りを順に進む（`parking`）。

mod car;
mod car_pace;
#[cfg(test)]
mod car_tests;
mod coarse;
mod commute;
mod congestion;
pub(crate) use congestion::QUEUE_MS_PER_CAR;
#[cfg(test)]
mod consistency_tests;
pub mod crossing;
#[cfg(test)]
mod crossing_tests;
mod crowds;
#[cfg(test)]
mod crowds_tests;
pub mod curb;
mod divert;
mod junction;
#[cfg(test)]
mod junction_tests;
pub mod lane_shift;
mod link_stats;
mod parking;
#[cfg(test)]
mod parking_tests;
mod pos;
mod queue;
mod rail_crossing;
#[cfg(test)]
mod rail_crossing_tests;
pub mod signal;
#[cfg(test)]
mod signal_tests;
pub mod stop_line;
#[cfg(test)]
mod stop_line_tests;
#[cfg(test)]
mod tests;
pub mod turn_lane;
#[cfg(test)]
mod turn_lane_tests;
#[cfg(test)]
mod upgrade_tests;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use smallvec::SmallVec;

#[cfg(feature = "parallel")]
use rayon::prelude::*;

pub use car::{CAR_ACCEL, CAR_DECEL, CAR_LENGTH, MIN_GAP};
pub use commute::{CommuteRequest, Commuter, DRIVE_MIN_MM, HouseholdCar, OWNER_DRIVE_MIN_MM};
pub use congestion::{Congestion, classify as classify_congestion};
pub use crowds::{CROWD_LEVELS, crowd_level};
pub use junction::Rescues;
pub use link_stats::RoadHours;
pub(crate) use parking::lot_near;
pub use parking::{
    CurbWait, DailyLotMisses, Lot, LotEnd, LotId, LotMisses, PARK_RADIUS, ParkingTally, Place,
    SHORTAGE_LOTS_FULL, SharedLot, building_spot, facility_end, facility_spot, lane_tiles, lot_end,
    lot_spot, lot_tiles, park_facility, shared_facility,
};
pub use pos::SidewalkPos;
pub use rail_crossing::RailCrossings;

use crate::command::{Detail, NodeId};
use crate::id::{Slots, TripId};
use crate::network::{Dir, LaneId, LaneMode, LinkId, Network, SegmentId};
use crate::rng::{RngPurpose, mix_words};
use crate::routing::{
    AstarRouter, Connectors, Graph, Route, RouteRequest, Router, Scratch, Toward, WALK_SPEED,
    one_to_many,
};
use crate::state_hash::{StateHash, StateHasher};
use crate::tile::TilePos;
use crate::units::{LaneOffset, Mm, MmPerTick, Tick, WorldPos};

/// 歩く人を並列に進めるときに、1 本のスレッドが受け持つ行の数の下限。行がこの 2 倍に満たなければ
/// 1 本のスレッドで回す。1 行は数ナノ秒で済むので、これより小さく分けると、スレッドを起こして
/// 待ち合わせる時間のほうが長くなる。
///
/// 分け方で結果は変わらない。単体テストでは、小さな街でも分けた道を通してスレッド数に依らないことを
/// 確かめられるように 1 にする。
#[cfg(feature = "parallel")]
const PAR_MIN_WALKS: usize = if cfg!(test) { 1 } else { 8_192 };

/// 車の前を見て速さを決めるのを並列に回すときに、1 本のスレッドが受け持つ車の数の下限。
/// 単体テストで 1 にするのは [`PAR_MIN_WALKS`] と同じ理由である。
#[cfg(feature = "parallel")]
const PAR_MIN_CARS: usize = if cfg!(test) { 1 } else { 256 };

/// 歩くか車で走って移動している主体。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trip {
    mode: LaneMode,
    route: Arc<Route>,
    /// いまいる車線。歩くときは歩道の車線である。
    lane: LaneId,
    /// 車の速さ。歩くときは使わない。
    speed: MmPerTick,
    /// 出発の位置の車線に空きがなく、車線の上に出るのを待っている車か。
    waiting: bool,
    /// `waiting` の車のうち、道路の種類が変わって走っていた車線がなくなり、区間の途中で車線に戻るのを
    /// 待っている車か。建物の前から出発を待つ車とは分けて数える。
    rejoining: bool,
    /// 車なら、交差点の手前で、ほかの車や横断歩道の人に譲って待った tick 数。ノードを抜けたら 0 に戻す。
    /// 歩く人なら、車道を渡り始めるのを続けて待った tick 数。歩き出したら 0 に戻す。
    waited: u32,
    /// 車が交差点の手前で、横断歩道の人だけのために待った tick 数。ノードを抜けたら 0 に戻す。
    /// 歩く人が渡り始めてよいかを決めるのに使う（`crossing`）。
    yielded: u32,
    /// 車線の上で、位置が変わらないまま過ぎた tick 数。動いたら 0 に戻す。
    stalled: u32,
    /// 車が終わりのノードの通り抜けの区間に入ったとき（`stop_line`）に決めた、次のリンクで入る車線の番号
    /// （`Network::link_lanes` の並び）。区間の中にいるあいだだけ持ち、次のリンクへ移ったら `None` に戻す。
    bound: Option<u8>,
    /// いま歩いているリンクの、経路の中での番号。
    leg: u32,
    offset: LaneOffset,
    /// いまのリンクの長さ。
    link_len: LaneOffset,
    /// いまのリンクの始まりのマスと、1 歩の向き。網が変わっても位置を求め直せるように持つ。
    start: TilePos,
    step: (i8, i8),
    /// 行き先の出入口と、経路の最後のリンクの上でのその位置。
    dest: SidewalkPos,
    dest_offset: LaneOffset,
    /// いまの区切りが終わったあとにすること。
    then: parking::Then,
    /// 歩道の側と、区間の途中の横切り。歩くときだけ使う。
    walk: crossing::Walk,
    /// 交差点で車道を渡り始めた人の、次のリンクでの側と渡る腕。渡り終えるまで変えない。渡っている途中で
    /// 横断歩道を外したり戻したりしても、いまの位置が別の腕の上へ移らないようにするためである。
    across: Option<(bool, crossing::Arms)>,
    departed: Tick,
    /// 移動の手段。車で走り始めた移動は車、鉄道に乗った移動は鉄道で、着いた移動を手段ごとに数えるのに使う。
    /// 読み取り用で、状態ハッシュには入れない。
    via: Via,
    /// いまのリンクに、始まりのノードから入った tick。リンクの途中から出た主体は `None` で、所要時間を測らない。
    entered: Option<Tick>,
    /// 粗い計算での、リンクを抜ける tick。`leg` と `offset` は、予定を立てたときの位置のままにする。
    schedule: Option<coarse::Schedule>,
    /// 車線や歩道が変わった直後の、描くずれの移り変わり。描画のためだけの値で、状態ハッシュには入れない。
    blend: Option<lane_shift::Blend>,
    /// 経路の最初のリンクのどこから歩き出したか。描画のためだけの値で、状態ハッシュにも保存データにも
    /// 入れず、比べるときも無視する。
    #[serde(skip)]
    origin: Origin,
    /// 経路のうち、いまのリンクと次のリンクの控え。
    #[serde(skip)]
    near: Near,
}

/// [`Trip::link`] と [`Trip::next_link`] の控え。1 tick に何度も読むので、経路をたどらずに済むよう行に持つ。
/// リンクに入るとき（[`Trip::enter`]）と、経路を差し替えたときに求め直す。読み戻した直後は `None` で、
/// そのあいだは経路から読む。経路から決まる値なので、比べると常に等しい。
#[derive(Clone, Copy, Debug, Default)]
struct Near(Option<(LinkId, Option<LinkId>)>);

impl PartialEq for Near {
    fn eq(&self, _: &Near) -> bool {
        true
    }
}

impl Eq for Near {}

/// 移動の手段。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Via {
    #[default]
    Walk,
    Car,
    Rail,
    /// 路線バス。バスと鉄道を乗り継いだ移動は鉄道に数える。
    Bus,
}

/// 駅の出入口に着いて、休ませた移動。`World` が駅の待ち行列に入れる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Boarding {
    pub trip: TripId,
    pub plan: crate::rail::RidePlan,
    /// 何回目の乗車か（0 から数える）。
    pub leg: u8,
    /// 最初の区切りの出発の tick。
    pub started: Tick,
    /// 着いた駅の出入口。
    pub door: SidewalkPos,
}

/// 駅を離れて、歩く移動に戻す人（[`Trips::resume_walks`]）。
#[derive(Clone, Copy, Debug)]
pub struct ResumedWalk {
    pub trip: TripId,
    pub from: SidewalkPos,
    pub to: SidewalkPos,
    /// 最初の区切りの出発の tick。
    pub started: Tick,
    pub via: Via,
    /// 別の駅まで歩いて乗り換える人の、鉄道の計画。
    pub change: Option<crate::rail::RidePlan>,
}

/// [`Trip::origin`]。比べると常に等しい。
#[derive(Clone, Copy, Debug)]
enum Origin {
    /// 出入口から歩き出した。値は、その出入口の、リンクの始まりからの距離である。
    Door(LaneOffset),
    /// リンクの始まりのノードを抜けてきた。探し直す前の経路で、ノードを抜けていまのリンクに入っていた人である。
    Entered,
}

impl Default for Origin {
    fn default() -> Origin {
        Origin::Door(LaneOffset(0))
    }
}

impl PartialEq for Origin {
    fn eq(&self, _: &Origin) -> bool {
        true
    }
}

impl Eq for Origin {}

impl Trip {
    pub fn route(&self) -> &Route {
        &self.route
    }

    pub fn mode(&self) -> LaneMode {
        self.mode
    }

    /// 車が、出発の位置 `from` のある側と反対の向きの車線から出るかを `walk.far` に覚える。車から歩きに切り替えるときに、
    /// 建物の側から歩き出すのに使う。一方通行の道路では、リンクが `from` の側によらず決まるので、[`rate`] では分からない。
    fn note_driving_side(&mut self, net: &Network, from: SidewalkPos) {
        if self.mode == LaneMode::Car
            && let Some((_, step, _)) = pos::link_geometry(net, self.link())
        {
            self.walk.far = step != from.step;
        }
    }

    /// いまの経路の終わりの位置。
    pub fn destination(&self) -> SidewalkPos {
        self.dest
    }

    pub fn lane(&self) -> LaneId {
        self.lane
    }

    /// 車が終わりのノードの通り抜けの区間に入っているか。交差点では、停止線を越えてノードを越えるまでのあいだである。
    pub fn past_stop_line(&self) -> bool {
        self.bound.is_some()
    }

    /// 車線に出るのを待っている車か。車線に戻るのを待つ車も含む。
    pub fn waiting(&self) -> bool {
        self.waiting
    }

    /// 駐車場の中で、車線に出る順番を待っている車か。
    pub fn waiting_to_depart(&self) -> bool {
        self.mode == LaneMode::Car && self.waiting && !self.rejoining
    }

    /// 駐車場の中で車線に出るのを待ち始めてから数えた tick 数。車線に出るのを待っていない車は 0。
    /// 読み取り用で、`RESCUE` を越えると歩きに切り替わる。
    pub fn curb_wait_ticks(&self) -> u32 {
        if self.waiting_to_depart() {
            self.stalled
        } else {
            0
        }
    }

    /// 行き先の建物の駐車場に停められず、近くのほかの建物の駐車場か、共同の駐車場の外来の枠に停めに
    /// 向かっているか。押さえた駐車場の建物の出入口が、行き先の出入口と違えば、ほかの建物の駐車場である。
    /// 世帯が借りた枠は、家に帰って停める車（行き先が運転する人の家 `home`）だけ数えない。職場などが満車で
    /// 借りた枠に回る車は数える（`Trips` の `parked_elsewhere` の数え方と同じ決まり）。
    /// 駐車場が取り壊されていれば、もう向かう先の駐車場はないので数えない。
    pub fn parks_elsewhere(
        &self,
        net: &Network,
        buildings: &crate::building::Buildings,
        facilities: &[crate::service::Facility],
        home: Option<crate::id::BuildingId>,
    ) -> bool {
        let Some((lot, to)) = (match self.then {
            parking::Then::Arrive
            | parking::Then::Ride { .. }
            | parking::Then::Unload
            | parking::Then::Curb
            | parking::Then::Base
            | parking::Then::SchoolCurb
            | parking::Then::SchoolHome
            | parking::Then::Bus => None,
            parking::Then::Drive { lot, to, .. } | parking::Then::Walk { lot, to } => {
                lot.map(|lot| (lot, to))
            }
        }) else {
            return false;
        };
        match lot {
            parking::LotId::Building(lot) => buildings
                .get(lot)
                .is_some_and(|b| building_spot(net, b) != Some(to)),
            // 共同の駐車場の外来の枠は、建物の駐車場ではない所である。
            parking::LotId::Shared(c) => parking::shared_facility(facilities, c).is_some(),
            // 家に帰って借りた枠に停めるのは、行き先の駐車場に停められなかったのではない。
            parking::LotId::Rented(c) => {
                parking::shared_facility(facilities, c).is_some()
                    && !home
                        .and_then(|h| buildings.get(h))
                        .is_some_and(|b| building_spot(net, b) == Some(to))
            }
        }
    }

    pub fn speed(&self) -> MmPerTick {
        self.speed
    }

    pub fn link(&self) -> LinkId {
        match self.near.0 {
            Some((link, _)) => link,
            None => self.route.links[self.leg as usize],
        }
    }

    /// 経路の次のリンク。いまのリンクが最後なら `None`。
    fn next_link(&self) -> Option<LinkId> {
        match self.near.0 {
            Some((_, next)) => next,
            None => self.route.links.get(self.leg as usize + 1).copied(),
        }
    }

    /// いまのリンクと次のリンクの控えを、経路から求め直す。
    fn note_near(&mut self) {
        let leg = self.leg as usize;
        let links = &self.route.links;
        self.near = Near(Some((links[leg], links.get(leg + 1).copied())));
    }

    /// 読み戻した主体の経路、位置、車線が、網 `net` と合うか。
    fn is_consistent(&self, net: &Network, synced: bool) -> bool {
        let Some(rest) = self.route.links.get(self.leg as usize..) else {
            return false;
        };
        let Some(link) = rest.first() else {
            return false;
        };
        let ends = |l: LinkId| {
            let s = net.segment(l.segment)?;
            Some(match l.dir {
                Dir::Forward => (s.a, s.b),
                Dir::Backward => (s.b, s.a),
            })
        };
        // 区間が消えたリンクは、探し直すまでのあいだだけあってよい。
        let here = match pos::link_geometry(net, *link) {
            Some((start, step, len)) => {
                (self.start, self.step, self.link_len) == (start, step, len)
                    && (net.link_lanes(*link).any(|l| l == self.lane)
                        || net.turn_lane(*link) == Some(self.lane))
            }
            None => !synced,
        };
        // 横断歩道を渡っている人は、リンクの終わりを越えた位置で表す。
        here && (self.offset <= self.link_len || self.across.is_some())
            && self.route.links.iter().all(|l| l.mode == self.mode)
            && rest
                .iter()
                .all(|l| !synced || net.segment(l.segment).is_some())
            && rest.windows(2).all(|w| match (ends(w[0]), ends(w[1])) {
                (Some((_, a)), Some((b, _))) => a == b,
                _ => !synced,
            })
    }

    /// いまのリンクの始まりからの距離。
    pub fn offset(&self) -> LaneOffset {
        self.offset
    }

    pub fn departed(&self) -> Tick {
        self.departed
    }

    /// 移動の手段。
    pub fn via(&self) -> Via {
        self.via
    }

    /// 物流のトラックか。
    pub fn is_truck(&self) -> bool {
        self.then == parking::Then::Unload
    }

    /// 宅配の車か。
    pub fn is_van(&self) -> bool {
        matches!(self.then, parking::Then::Curb | parking::Then::Base)
    }

    /// 子どもの送り迎えの車か。
    pub fn is_school_car(&self) -> bool {
        matches!(
            self.then,
            parking::Then::SchoolCurb | parking::Then::SchoolHome
        )
    }

    /// 路線バスか。
    pub fn is_bus(&self) -> bool {
        self.then == parking::Then::Bus
    }

    /// 描くときの車の形。
    fn vehicle(&self) -> VehicleKind {
        if self.is_truck() {
            VehicleKind::Truck
        } else if self.is_van() {
            VehicleKind::Van
        } else if self.is_bus() {
            VehicleKind::Bus
        } else {
            VehicleKind::Car
        }
    }

    /// 駅へ歩いている移動の、鉄道の計画。
    pub fn ride_plan(&self) -> Option<crate::rail::RidePlan> {
        match self.then {
            parking::Then::Ride { plan, .. } => Some(plan),
            _ => None,
        }
    }

    /// いまの位置。歩く人が交差点で車道を渡っているあいだは、リンクの終わりにいるものとする。
    pub fn position(&self) -> SidewalkPos {
        let at = if self.mode == LaneMode::Sidewalk {
            self.offset.min(self.link_len)
        } else {
            self.offset
        };
        SidewalkPos::along(self.start, self.step, at)
    }

    /// 歩く人が、交差点の横断歩道か区間の途中の横切りで、車道を渡っているか渡るのを待っているか。
    /// 区間の途中なら `Some(true)`、横断歩道なら `Some(false)`。
    pub fn crossing(&self) -> Option<bool> {
        if self.mode != LaneMode::Sidewalk || self.schedule.is_some() {
            return None;
        }
        if self.walk.jay.is_some() {
            return Some(true);
        }
        (!self.last_leg() && self.offset >= self.link_len).then_some(false)
    }

    /// リンク `link` のいまの車線のずれ。車線を移る前のずれからの移り変わりは含まない。
    fn lane_target(&self, net: &Network, link: LinkId) -> (i64, i64) {
        let index = match self.mode {
            LaneMode::Car => net
                .link_lanes(link)
                .position(|l| l == self.lane)
                .unwrap_or_else(|| {
                    // 右折レーンは、中央寄りの車線の次の番号とみなす。
                    if net.turn_lane(link) == Some(self.lane) {
                        net.link_lanes(link).count()
                    } else {
                        0
                    }
                }),
            LaneMode::Sidewalk => 0,
        };
        let (x, y) = lane_shift::target(net, link, self.step, index);
        if self.mode == LaneMode::Sidewalk && self.walk.far {
            (-x, -y)
        } else {
            (x, y)
        }
    }

    /// 経路の `leg` 番めのリンクの上にいるときの、描くずれ。
    fn shift_on_leg(&self, net: &Network, leg: usize) -> (i64, i64) {
        let Some(&link) = self.route.links.get(leg) else {
            return (0, 0);
        };
        lane_shift::blended(self.lane_target(net, link), self.blend, self.offset.0)
    }

    /// いまのリンクの上の位置 `at` での、描くずれ。
    fn shift_at(&self, net: &Network, at: LaneOffset) -> (i64, i64) {
        lane_shift::blended(self.lane_target(net, self.link()), self.blend, at.0)
    }

    /// 描くときに位置へ足す、車線や歩道に寄せるずれ。
    fn shift(&self, net: &Network) -> (Mm, Mm) {
        let (x, y) = self.shift_on_leg(net, self.leg as usize);
        (Mm(x), Mm(y))
    }

    /// 車の描くための道筋（[`CarPath`]）。歩く人と、描いている道筋の区間がなくなった車は `None`。
    fn car_path(&self, net: &Network) -> Option<CarPath> {
        if self.mode != LaneMode::Car {
            return None;
        }
        let mm = |(x, y): (i64, i64)| (Mm(x), Mm(y));
        let link = self.link();
        let entering = self.bound.map_or(0, |_| 1);
        if self.route.links[self.leg as usize..]
            .iter()
            .take(1 + entering)
            .any(|l| net.segment(l.segment).is_none())
        {
            return None;
        }
        // 通り抜けの区間に入った車は、次のリンクの道筋の上に描く。入った所のずれから、決めた車線のずれへ移る。
        if let Some(index) = self.bound
            && let Some(&next) = self.route.links.get(self.leg as usize + 1)
            && let Some((_, step, len)) = pos::link_geometry(net, next)
        {
            let lanes = net.link_lanes(next).count();
            let index = usize::from(index).min(lanes.saturating_sub(1));
            return Some(CarPath {
                link: next,
                along: i64::from(self.offset.0) - i64::from(self.link_len.0),
                len,
                prev: Some((
                    link,
                    mm(self.shift_at(net, stop_line::stop_line(net, link))),
                )),
                lane_shift: mm(lane_shift::target(net, next, step, index)),
                merge: None,
                curb: None,
            });
        }
        let prev = (self.leg as usize)
            .checked_sub(1)
            .map(|k| self.route.links[k])
            .and_then(|l| {
                let (_, step, _) = pos::link_geometry(net, l)?;
                // ノードを越えたときに、通り抜けの区間に入った所のずれを移り変わりの始まりとして控えてある。
                let shown = self
                    .blend
                    .map_or_else(|| lane_shift::target(net, l, step, 0), |b| b.from);
                Some((l, mm(shown)))
            });
        Some(CarPath {
            link,
            along: i64::from(self.offset.0),
            len: self.link_len,
            prev,
            lane_shift: mm(self.lane_target(net, link)),
            merge: self
                .blend
                .filter(|b| self.leg == 0 || b.start > 0)
                .map(|b| (mm(b.from), LaneOffset(b.start))),
            curb: self.curb_end(net).map(|at| Shoulder {
                at,
                shift: mm(lane_shift::curb(net, link, self.step)),
            }),
        })
    }

    /// 歩く人の描くための道筋（[`WalkPath`]）。車なら `None`。区間の途中を横切っているあいだと、
    /// リンクの両端から離れているあいだも `None` で、中核の位置のまま描く。ただし、網が変わって探し直すのを
    /// 待っている人は、どこにいても値を返す（[`WalkPath::stale`]）。
    fn walk_path(&self, net: &Network) -> Option<WalkPath> {
        if self.mode != LaneMode::Sidewalk || self.walk.jay.is_some() {
            return None;
        }
        let door = match self.origin {
            Origin::Door(at) if self.leg == 0 => Some(at),
            _ => None,
        };
        let entered = door.is_none();
        let len = self.link_len.0;
        let stale = self.stale(net);
        let near_start = entered && self.offset.0 < WALK_WINDOW_MM;
        let near_end = !self.last_leg() && self.offset.0.saturating_add(WALK_WINDOW_MM) >= len;
        if !stale && !near_start && !near_end {
            return None;
        }
        let ahead = (near_end && !stale).then(|| self.walk_ahead(net)).flatten();
        // 渡っているあいだは、道筋が求められなくても、画面が交差点の中心に描かないよう値を返す。
        if !stale && !near_start && ahead.is_none() && self.offset.0 <= len {
            return None;
        }
        let (x, y) = self.lane_target(net, self.link());
        Some(WalkPath {
            link: self.link(),
            offset: self.offset,
            len: self.link_len,
            end: SidewalkPos::along(self.start, self.step, self.link_len),
            lane_shift: (Mm(x), Mm(y)),
            entered,
            from: door.unwrap_or(LaneOffset(0)),
            to: self.last_leg().then_some(self.dest_offset),
            ahead,
            stale,
        })
    }

    /// 探し直す前の、歩き出した所。最初のリンクの上にいて出入口から歩き出していれば、その出入口の位置
    /// （`Ok`）、ノードを抜けてきたなら、いまのリンクの始まりのマスと 1 歩の向き（`Err`）。
    fn walk_start(&self) -> Result<SidewalkPos, (TilePos, (i8, i8))> {
        match self.origin {
            Origin::Door(at) if self.leg == 0 => Ok(SidewalkPos::along(self.start, self.step, at)),
            _ => Err((self.start, self.step)),
        }
    }

    /// 探し直して作った移動の、[`Trip::origin`]。前の出入口がいまのリンクの上の、いまの位置より手前に
    /// 残っていればそれを、前にノードを抜けて入ったリンクと同じ所から始まるリンクにいれば `Entered` を引き継ぐ。
    /// どちらでもなければ、リンクの始まりから歩き出したものとする。描く位置がいまのリンクの始まりから
    /// 交差点まで続くので、道筋なしにならない。
    fn rerouted_origin(
        &self,
        net: &Network,
        before: Result<SidewalkPos, (TilePos, (i8, i8))>,
    ) -> Origin {
        match before {
            Ok(door) => match door.resolve_on(net, self.mode) {
                Some((link, at)) if link == self.link() && at <= self.offset => Origin::Door(at),
                _ => Origin::default(),
            },
            Err(start) if start == (self.start, self.step) => Origin::Entered,
            Err(_) => Origin::default(),
        }
    }

    /// 網が変わって、いまのリンク、次のリンク、渡っている腕のどれかの区間がなくなったか。
    /// 次の `step` で探し直すまでのあいだである。
    fn stale(&self, net: &Network) -> bool {
        let gone = |s: SegmentId| net.segment(s).is_none();
        self.route.links[self.leg as usize..]
            .iter()
            .take(2)
            .any(|l| gone(l.segment))
            || self
                .across
                .as_ref()
                .is_some_and(|(_, arms)| arms.iter().any(|&s| gone(s)))
    }

    /// リンクの終わりのノードを抜ける道筋。網が変わって区間やノードがなくなっていれば `None`。
    fn walk_ahead(&self, net: &Network) -> Option<WalkAhead> {
        let link = self.link();
        let next = *self.route.links.get(self.leg as usize + 1)?;
        // 網を変えた直後は、次の `step` で経路を直すまで、経路のリンクが網にないことがある。
        net.segment(next.segment)?;
        let node = crossing::end_node(net, link)?;
        let (_, _, next_len) = pos::link_geometry(net, next)?;
        let (arms, corners) = match &self.across {
            // 渡り始めた人は、固定した腕から角の並びを作る。
            Some((far, arms)) => {
                let corners = crossing::corner_route(
                    net,
                    node,
                    (link, self.walk.far),
                    (next, *far),
                    Some(arms.as_slice()),
                );
                (arms.clone(), corners)
            }
            None => {
                let len = self.route.links.len();
                let need = (self.leg as usize + 2 == len).then_some(self.walk.far_end);
                let then = self.route.links.get(self.leg as usize + 2).map(|l| {
                    let need = (self.leg as usize + 3 == len).then_some(self.walk.far_end);
                    (*l, need)
                });
                let (_, arms, corners) = crossing::depart_route(
                    net,
                    node,
                    (link, self.walk.far),
                    next,
                    need,
                    then,
                    true,
                );
                (arms, corners)
            }
        };
        let next_end = if self.leg as usize + 2 == self.route.links.len() {
            self.dest_offset
        } else {
            next_len
        };
        (corners.len() >= 2).then_some(WalkAhead {
            node,
            corners,
            arms,
            next_len,
            next_end,
        })
    }

    fn last_leg(&self) -> bool {
        self.next_link().is_none()
    }

    /// 歩く人を 1 tick 進める。着いたかと、この tick の終わりに渡っている所を返す。
    ///
    /// 交差点を通るときは、リンクの終わりを越えた距離を、渡る腕の横断歩道を順に並べた道のりの上の位置とみなす。
    /// 渡り始めるところで `gate` が許さなければ、その手前（歩道の端）で待つ。
    fn advance(
        &mut self,
        net: &Network,
        gate: &crossing::Gate,
        rail: &RailCrossings,
        now: Tick,
        passed: &mut SmallVec<[(LinkId, u64); 1]>,
    ) -> (bool, Option<crossing::Occ>) {
        let speed = u32::try_from(WALK_SPEED.0).expect("歩く速さが負");
        let waited = core::mem::take(&mut self.waited);
        if let Some(done) = self.walk.jay {
            let spot = (self.link(), self.offset.0);
            let w = crossing::width(net, spot.0.segment);
            let start = if done == 0 {
                gate.jaywalk(net, spot.0, spot.1, waited)
            } else {
                crossing::Jaywalk::Cross
            };
            let next = if start == crossing::Jaywalk::Cross {
                done.saturating_add(speed)
            } else {
                self.waited = waited.saturating_add(1);
                0
            };
            self.walk.hold = start == crossing::Jaywalk::Hold;
            if next < w {
                self.walk.jay = Some(next);
                let occ = match start {
                    crossing::Jaywalk::Cross => Some(crossing::Occ::Jay(spot.0, spot.1)),
                    crossing::Jaywalk::Hold => Some(crossing::Occ::Hold(spot.0, spot.1)),
                    crossing::Jaywalk::Wait => None,
                };
                return (false, occ);
            }
            // 渡り終えた。反対の側の歩道から、少しずつ寄せて歩き出す。
            let shown = self.shift_on_leg(net, self.leg as usize);
            self.walk.far = !self.walk.far;
            self.walk.jay = None;
            self.blend = Some(lane_shift::Blend {
                from: shown,
                start: self.offset.0,
            });
            return (false, None);
        }
        let mut p0 = self.offset.0;
        let mut p1 = p0.saturating_add(speed);
        // 閉じた踏切の手前で待つ。待つ所より手前で着く人は、そのまま着く。
        let arrives_before = |s: u32| self.last_leg() && self.dest_offset.0 <= s;
        if let Some(stop) = rail
            .walk_limit(self.link(), self.link_len.0, p0)
            .filter(|s| *s < p1 && !arrives_before(*s))
        {
            self.offset = LaneOffset(stop);
            return (false, None);
        }
        loop {
            if self.last_leg() {
                self.offset = LaneOffset(p1);
                return (p1 >= self.dest_offset.0, None);
            }
            let end = self.link_len.0;
            if p1 < end {
                self.offset = LaneOffset(p1);
                return (false, None);
            }
            let (far, arms) = self.departure(net);
            let fixed = (far, arms.clone());
            // 渡る所を、リンクの上の位置の区間 [始まり, 終わり) で並べる。
            let node = car::end_node(net, self.link());
            let mut spans: SmallVec<[(u32, u32, crossing::Occ); 4]> = SmallVec::new();
            let mut at = end;
            for s in arms {
                let w = crossing::width(net, s);
                spans.push((at, at + w, crossing::Occ::Crosswalk(node, s)));
                at += w;
            }
            for &(s, _, occ) in &spans {
                let crossing::Occ::Crosswalk(n, seg) = occ else {
                    continue;
                };
                if p0 <= s && s < p1 && !gate.may_cross(net, n, seg) {
                    p1 = s;
                    self.waited = waited.saturating_add(1);
                    break;
                }
            }
            if p1 < at {
                self.offset = LaneOffset(p1);
                if p1 > end {
                    self.across = Some(fixed);
                }
                let occ = spans
                    .iter()
                    .find(|(s, e, _)| *s < p1 && p1 < *e)
                    .map(|x| x.2);
                return (false, occ);
            }
            let rest = p1 - at;
            self.across = None;
            if let Some(from) = self.entered.replace(now) {
                passed.push((self.link(), now.0 - from.0));
            }
            self.leg += 1;
            self.enter(net, LaneOffset(rest), None);
            self.walk.far = far;
            (p0, p1) = (0, rest);
        }
    }

    /// 歩く人が、いまのリンクの終わりのノードから次のリンクへ移るときの、次のリンクでの歩道の側と、
    /// 渡る腕。次のリンクが経路の最後なら、行き先の建物の側へ出る。そうでなければ、その次の交差点で
    /// 横断歩道を外した腕を越えずに済む側を選ぶ。
    fn departure(&self, net: &Network) -> (bool, crossing::Arms) {
        if let Some((far, arms)) = &self.across {
            return (*far, arms.clone());
        }
        let link = self.link();
        let next = self.next_link().expect("次のリンクがない");
        let len = self.route.links.len();
        let need = (self.leg as usize + 2 == len).then_some(self.walk.far_end);
        let then = self.route.links.get(self.leg as usize + 2).map(|l| {
            let need = (self.leg as usize + 3 == len).then_some(self.walk.far_end);
            (*l, need)
        });
        crossing::depart(
            net,
            car::end_node(net, link),
            (link, self.walk.far),
            next,
            need,
            then,
        )
    }

    /// 区切り `then` を決めたあとで、いまのリンクの車線を、この車が走れる車線にする。
    fn take_lane(&mut self, net: &Network) {
        if let Some(l) = net.lanes_for(self.link(), self.is_bus()).next() {
            self.lane = l;
        }
    }

    /// いまの経路の番号のリンクに入る。車線を指定しなければ、この車が走れる最初の車線に入る。
    fn enter(&mut self, net: &Network, offset: LaneOffset, lane: Option<LaneId>) {
        self.note_near();
        // 呼ぶ側は `leg` を進めてから呼ぶ。直前のリンクでのずれを、新しいリンクへ移すために覚える。
        let from = (self.leg > 0).then(|| self.shift_on_leg(net, self.leg as usize - 1));
        let link = self.link();
        let (start, step, len) = pos::link_geometry(net, link).expect("経路のリンクがない");
        let lane = lane.unwrap_or_else(|| {
            let mut lanes = net.lanes_for(link, self.is_bus());
            lanes.next().expect("リンクに車線がない")
        });
        (self.start, self.step, self.link_len, self.offset, self.lane) =
            (start, step, len, offset, lane);
        self.blend = from.map(|from| lane_shift::Blend {
            from,
            start: offset.0,
        });
    }
}

/// 歩く人を 1 tick 進めた結果。行、着いたか、渡っている所、抜けたリンクとかかった tick である。
type Walked = (
    usize,
    bool,
    Option<crossing::Occ>,
    SmallVec<[(LinkId, u64); 1]>,
);

/// 移動の主体の表。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trips {
    slots: Slots,
    rows: Vec<Option<Trip>>,
    parking: parking::Parking,
    commuters: commute::Commuters,
    /// 交差点の詰まりをほどく救済が働いた回数。状態ハッシュには入れない。
    rescues: junction::Rescues,
    /// 車で向かおうとした移動の、駐車場の決まり方の数。状態ハッシュには入れない。
    parking_tally: parking::ParkingTally,
    /// 建物ごとの、行き先にした車が駐車場で困った数。状態ハッシュには入れない。
    lot_misses: parking::MissTable,
    /// 直前の `step` と `reroute` で消えた移動の結果。状態ハッシュには入れない。
    finished: BTreeMap<TripId, Finished>,
    /// 直前の `step` の信号を決めた様子。画面に灯火を出すために控える。状態ハッシュには入れない。
    lights: signal::Lights,
    /// 前に遅れを見積もってから、車がリンクの終わりを抜けて次のリンクへ移った台数。リンクごとに数え、
    /// 遅れを見積もるたびに 0 に戻す（[`Trips::queue_delays`]）。時間帯の途中で書き出した街を読み戻しても
    /// 同じ遅れになるよう、状態に入れる。
    exits: BTreeMap<LinkId, u32>,
    /// 同じく、自分だけの車線を走って抜けた路線バスの台数。車の列が進む速さには関わらないので、`exits` と分けて数える。
    bus_exits: BTreeMap<LinkId, u32>,
    /// `exits` を数え始めた tick。前に遅れを見積もった tick で、まだ見積もっていなければ街の始まりである。
    counted_since: Tick,
    /// `exits` を数え始めたときの網の版。これより後に足した区間は、数え始めた tick より後から数えている。
    counted_version: u64,
    /// リンクごとの所要時間の表。
    stats: link_stats::LinkStats,
    /// どの計算で動かしているか。
    detail: Detail,
    /// 区間の計算の車の、リンクごとの待ち行列。
    queues: queue::Queues,
    /// 進めている tick。粗い計算で、位置と予定を求めるのに使う。
    clock: Tick,
    /// 計算を切り替えた tick。時間帯の途中で切り替えたら、その時間帯に数えた値は使わない。
    switched_at: Tick,
    /// 粗い計算の主体の、区切りの終わりに着く tick と行。区間の計算の車は、最後のリンクに入ってから載せる。主体の予定から作り直せるので、書き出さない。
    #[serde(skip)]
    due: BTreeSet<(Tick, u32)>,
    /// 駅の出入口に着いて休ませた移動。`World` が同じ tick のうちに取り出すので、書き出さない。
    #[serde(skip)]
    boarding: Vec<Boarding>,
    /// 網から区間を消す前に控えた、その区間を通る主体の車線の番号と描いていたずれ（[`Trips::note_before_change`]）。
    /// 次に探し直すときに使って空にする。止めているあいだに書き出しても続きが同じになるよう、状態に入れる。
    noted: BTreeMap<TripId, Noted>,
    /// 路肩に停まっている移動。行は休ませてある。
    curb: BTreeMap<TripId, curb::CurbStop>,
}

/// 網を変える前に控えた、主体のリンクの中の車線の番号と描いていたずれ。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Noted {
    lane: Option<u32>,
    shift: (i64, i64),
}

/// 消えた移動の結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finished {
    /// 行き先に着いたか。次の区切りの経路が見つからず消えた移動と、通れなくなって消えた移動は `false`。
    pub reached: bool,
    /// 走る途中で止まったままになり、行き先に着いたことにした車か。
    #[serde(default)]
    pub rescued: bool,
    pub departed: Tick,
    /// 移動の手段。
    pub via: Via,
}

/// 描くときの車の形。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VehicleKind {
    #[default]
    Car,
    /// 物流のトラック。
    Truck,
    /// 宅配の車。
    Van,
    /// 路線バス。
    Bus,
}

/// 画面に描く移動体。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mover {
    pub id: TripId,
    pub pos: WorldPos,
    /// 進む向き。x と y はそれぞれ -1、0、1 のどれかである。
    pub heading: (i8, i8),
    /// 歩いているなら `Sidewalk`、車なら `Car`。
    pub mode: LaneMode,
    /// 車の形。歩く人では使わない。
    pub vehicle: VehicleKind,
    /// 路肩に停まっている車か。
    pub stopped: bool,
    /// 描くときに `pos` へ足す、車線や歩道に寄せるずれ（mm）。進む向きの左へずれる。
    /// 描画のためだけの値で、状態にも状態ハッシュにも入らない。
    pub shift: (Mm, Mm),
    /// 車なら、ノードの前後を曲線でつないで描くための道筋。歩く人は `None`。車でも、網が変わって
    /// いま描いている道筋の区間がなくなり、次の `step` で探し直すのを待っているあいだは `None` である。
    pub path: Option<CarPath>,
}

/// 歩く人の、ノードの前後で `WalkPath` を求める距離（mm）。リンクの両端からこの距離の中にいる人だけが
/// 道筋を持つ。画面は、この中でだけ位置を写し替える。
pub const WALK_WINDOW_MM: u32 = 10_000;

/// 歩く人の、いまのリンクの上の位置と、リンクの終わりのノードを通る道筋。画面は、交差点の手前の人を
/// 歩道の角を回る道筋の上に、横断歩道を渡る人を縞の上に描くのに使う。
/// 描画のためだけの値で、状態にも状態ハッシュにも入らない。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalkPath {
    pub link: LinkId,
    /// いまのリンクの始まりからの距離と、リンクの長さ。交差点で車道を渡っているあいだは、
    /// `offset` が `len` を超え、超えた分が渡る腕の横断歩道を順に並べた道のりの上の位置を表す。
    pub offset: LaneOffset,
    pub len: LaneOffset,
    /// リンクの終わりのノードの位置と、そこへ向かう向き。リンクの区間がなくなっていても求められる。
    pub end: SidewalkPos,
    /// いまの歩道の、中心線からのずれ。歩道に寄せる移り変わりは含まない。
    pub lane_shift: (Mm, Mm),
    /// 前のリンクからノードを抜けてきたか。出入口から歩き出して、まだ経路の最初のリンクにいるなら `false`。
    /// 経路を探し直した人も、前の経路でノードを抜けていまのリンクに入っていたなら `true` である。
    pub entered: bool,
    /// 歩き出した出入口の、リンクの始まりからの距離。ノードを抜けてきたなら 0 である。保存データから
    /// 読み込んだ直後と、経路を探し直して前の出入口がいまのリンクの上になくなったときは、0 になる。
    pub from: LaneOffset,
    /// 経路の最後のリンクなら、行き先の出入口の、リンクの始まりからの距離。
    pub to: Option<LaneOffset>,
    /// リンクの終わりのノードを抜ける道筋。終わりの近くにいないか、最後のリンクなら `None`。
    pub ahead: Option<WalkAhead>,
    /// 網が変わって、いまのリンク、次のリンク、渡っている腕のどれかの区間がなくなり、次の `step` で
    /// 探し直すのを待っているか。そのあいだは、網から描く位置を求められない。
    pub stale: bool,
}

/// 歩く人がノードを抜けるときの道筋。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalkAhead {
    pub node: NodeId,
    /// 回る角を通る順に並べたもの（[`crossing::corner_route`]）。
    pub corners: SmallVec<[(SegmentId, bool); 8]>,
    /// 渡る腕の区間。渡る順に並ぶ。
    pub arms: crossing::Arms,
    /// 次のリンクの長さと、そこで歩き終わる距離（最後のリンクなら行き先の出入口、そうでなければリンクの長さ）。
    pub next_len: LaneOffset,
    pub next_end: LaneOffset,
}

/// 車を描く道筋のリンクと、その上の位置。画面は、ノードの通り抜けの区間（[`stop_line`]）にいる車を、
/// 入ってきたリンクの停止線から、出ていくリンクの通り抜けの区間を抜ける所までの曲線の上に描く。
/// 停止線を越えてまだノードの手前にいる車は、次のリンクの道筋の上に描くので、`link` は次のリンクになる。
/// 描画のためだけの値で、状態にも状態ハッシュにも入らない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CarPath {
    pub link: LinkId,
    /// `link` の始まりからの距離。停止線を越えてまだノードの手前にいる車は負になる。
    pub along: i64,
    /// `link` の長さ。
    pub len: LaneOffset,
    /// 入ってきたリンクと、その通り抜けの区間に入った所で描いていたずれ。経路の最初のリンクにいるか、
    /// 入ってきたリンクが網から消えていれば `None`。
    pub prev: Option<(LinkId, (Mm, Mm))>,
    /// `link` の車線のずれ。車線を移る前のずれからの移り変わりは含まない。
    pub lane_shift: (Mm, Mm),
    /// `link` の途中で、路肩や駐車場から出たか、車線を移ったなら、その前のずれと、移り始めた所。移り終えたあとも残る。
    pub merge: Option<((Mm, Mm), LaneOffset)>,
    /// `link` の路肩に停まる車と停まっている車の、停まる所。
    pub curb: Option<Shoulder>,
}

/// 車が路肩に停まる所。描画のためだけの値である。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shoulder {
    /// 路肩に寄せ終わって止まる所の、リンクの始まりからの距離。
    pub at: LaneOffset,
    /// 路肩に停まった車のずれ。
    pub shift: (Mm, Mm),
}

/// リンクと、その始まりからの距離。
type Spot = (LinkId, LaneOffset);

/// 出発の位置と行き先の位置。
type Ends = (Spot, Spot);

/// 歩道の位置 `(link, offset)` を、同じ区間の逆向きの歩道のリンクの上で表したもの。
fn flip(net: &Network, (link, offset): Spot) -> Option<Spot> {
    let back = LinkId {
        dir: link.dir.reversed(),
        ..link
    };
    let len = pos::link_geometry(net, back)?.2;
    net.link_lanes(back).next()?;
    Some((back, LaneOffset(len.0.checked_sub(offset.0)?)))
}

/// 歩道の上の位置 `spot` を、歩き出せる両方の向きの歩道のリンクの上で表したもの。値は（リンク、リンクの始まりから
/// その位置まで歩く時間、その位置からリンクの終わりまで歩く時間）で、時間は歩道のグラフのリンクの費用と同じ
/// 求め方の ms である（[`crate::routing::walk_ms`]）。歩く移動は、どちらの向きからでも歩き出せる（[`plan`]）。
/// 歩道がなければ空である。
pub fn walk_spots(net: &Network, spot: SidewalkPos) -> SmallVec<[(LinkId, u64, u64); 2]> {
    match spot.resolve_on(net, LaneMode::Sidewalk) {
        Some((link, offset)) => walk_spots_on_link(net, link, offset),
        None => SmallVec::new(),
    }
}

/// [`walk_spots`] と同じだが、位置を歩道か車のリンク `link` の始まりからの距離 `offset` で渡す。車のリンクなら、
/// 同じ区間の同じ向きの歩道の位置にする（[`SidewalkPos::on_any_link`] と同じ）。マスから位置を探し直さないので、
/// リンクが分かっているときは速い。
pub fn walk_spots_on_link(
    net: &Network,
    link: LinkId,
    offset: LaneOffset,
) -> SmallVec<[(LinkId, u64, u64); 2]> {
    let mut out = SmallVec::new();
    let link = LinkId {
        mode: LaneMode::Sidewalk,
        ..link
    };
    let Some((_, _, len)) = pos::link_geometry(net, link) else {
        return out;
    };
    if offset > len || net.link_lanes(link).next().is_none() {
        return out;
    }
    // 逆向きのリンクは同じ区間の上にあり、長さも同じである（[`flip`]）。
    let (before, after) = (
        u64::from(offset.0),
        u64::from(len.0.saturating_sub(offset.0)),
    );
    let ms = crate::routing::walk_ms;
    out.push((link, ms(before), ms(after)));
    let back = LinkId {
        dir: match link.dir {
            Dir::Forward => Dir::Backward,
            Dir::Backward => Dir::Forward,
        },
        ..link
    };
    if net.link_lanes(back).next().is_some() {
        out.push((back, ms(after), ms(before)));
    }
    out
}

/// 経路 `route` で `from` から `to` まで歩く距離。
fn walked_mm(g: &Graph, route: &Route, (from, to): Ends) -> Option<u64> {
    let len = |l: &LinkId| g.link_length(*l);
    let total = route
        .links
        .iter()
        .try_fold(0_u64, |acc, l| acc.checked_add(len(l)?))?;
    let rest = len(route.links.last()?)?.checked_sub(u64::from(to.1.0))?;
    total.checked_sub(u64::from(from.1.0))?.checked_sub(rest)
}

/// 経路 `route` で `from` から `to` まで車で走る費用（ms）。リンクの費用を、走る長さの割合で按分する。
/// 信号の待ちの見込みはリンクの終わりでだけかかるので按分せず、終わりまで走るリンクでは全部を足し、
/// 途中で着く最後のリンクでは足さない。
fn driven_ms(g: &Graph, route: &Route, (from, to): Ends) -> Option<u64> {
    let last = route.links.len().checked_sub(1)?;
    route
        .links
        .iter()
        .enumerate()
        .try_fold(0_u64, |acc, (i, l)| {
            let len = g.link_length(*l)?;
            let start = if i == 0 { u64::from(from.1.0) } else { 0 };
            let end = if i == last { u64::from(to.1.0) } else { len };
            let wait = g.signal_wait(*l)?;
            let part = g
                .link_cost(*l)?
                .checked_sub(wait)?
                .checked_mul(end.checked_sub(start)?)?
                .checked_div(len)?;
            acc.checked_add(part)?
                .checked_add(if i == last { 0 } else { wait })
        })
}

/// 2 点の組ごとに、いまの遅れを入れて路線バスで走る時間（tick）を見込む。道がなければ `None`。
pub(crate) fn drive_ticks(
    net: &Network,
    router: &mut AstarRouter,
    pairs: &[(SidewalkPos, SidewalkPos)],
) -> Vec<Option<u64>> {
    let router = router.for_buses();
    pairs
        .iter()
        .map(|(a, b)| {
            let a = a.resolve_on(net, LaneMode::Car)?;
            let b = b.resolve_on(net, LaneMode::Car)?;
            let (route, ends, _) = plan(router, net, LaneMode::Car, &[(a, b)], false).remove(0)?;
            Some(driven_ms(router.graph(LaneMode::Car), &route, ends)?.div_ceil(1_000))
        })
        .collect()
}

/// 2 点の組ごとに、車で走る道の端と、通る交差点のマスを順に並べる。道がなければ空にする。描くために使い、状態は変えない。
pub(crate) fn drive_paths(
    net: &Network,
    g: &Graph,
    pairs: &[Option<(SidewalkPos, SidewalkPos)>],
) -> Vec<Vec<TilePos>> {
    let mut s = Scratch::default();
    let mut path = |(a, b): (SidewalkPos, SidewalkPos)| -> Option<Vec<TilePos>> {
        let ends = (
            a.resolve_on(net, LaneMode::Car)?,
            b.resolve_on(net, LaneMode::Car)?,
        );
        let mut best: Option<(u64, Route)> = None;
        for e in candidates(net, ends, false)
            .into_iter()
            .filter(|e| !behind(e))
        {
            let found = one_to_many(g, e.0.0, &[e.1.0], Toward::Forward, &mut s).remove(0);
            if let Some((ms, r)) = found.and_then(|r| Some((driven_ms(g, &r, e)?, r)))
                && best.as_ref().is_none_or(|(old, _)| ms < *old)
            {
                best = Some((ms, r));
            }
        }
        let turns = best?.1.links.into_iter().skip(1);
        let turns = turns.filter_map(|l| Some(pos::link_geometry(net, l)?.0));
        Some([a.tile].into_iter().chain(turns).chain([b.tile]).collect())
    };
    pairs
        .iter()
        .map(|p| p.and_then(&mut path).unwrap_or_default())
        .collect()
}

/// 組を選ぶ計算をスレッドに分け始める依頼の数。1 件は数マイクロ秒である。
#[cfg(feature = "parallel")]
const PAR_MIN_PLANS: usize = 64;

/// 手段 `mode` で 2 点を結ぶ経路を、まとめて探し、経路と、使った出発と行き先の位置を返す。
///
/// 歩道は 1 本の歩道を 2 つの向きに歩けるものとし、区間の 2 本の歩道のリンクを、その 2 つの向きとして使う。
/// 歩くときは、出発と行き先のそれぞれで 2 つの向きを試し、歩く距離のいちばん短い組を選ぶ。
/// 距離の同じ組は、位置を表したままの向きを先に選ぶ。同じリンクの手前へ戻る組は、向きを入れ替えた
/// まっすぐの組に必ず負けるので、ほかの組があれば探さない。
/// 歩く人は、どちらの向きに歩いても建物の側の歩道を歩き、交差点の横断歩道で側を変える（`crossing`）。
/// 出発と行き先が同じリンクの上にあり、建物が反対の側どうしなら、出発の位置で道路を横切る。そのときは
/// 歩く距離に [`crossing::JAYWALK_DETOUR_MM`] を足して比べるので、横断歩道までの遠回りがそれより短ければ横切らない。
///
/// 車も手本のゲームと同じく、建物の前からどちらの向きの車線へも出られ、どちらの向きからも着ける。
/// 出発と行き先のそれぞれで 2 つの向きを試し、走る費用のいちばん小さい組を選ぶ。こうしないと、
/// 道路の向こう側へ向かう車が、行き止まりや区画をぐるりと回って余計な車線を埋める。
/// `fixed_start` なら出発の向きは変えない。走っている車の経路を探し直すときに使う。
///
/// 目印の表があれば、組ごとの値の下限（[`key_bound`]）を先に求め、見つけた値を超える組は探さない。
/// 超える組は選ばれないので、選ぶ組も経路も、全部を探したときと変わらない。
///
/// 先に探した結果（[`Ahead`]）があれば、それを返す。同じ網と同じ費用なら同じ結果になるので、有無で結果は変わらない。
fn plan(
    router: &mut AstarRouter,
    net: &Network,
    mode: LaneMode,
    ends: &[Ends],
    fixed_start: bool,
) -> Vec<Option<Chosen>> {
    if fixed_start || router.ahead.0.is_empty() {
        return plan_now(router, net, mode, ends, fixed_start);
    }
    let known: Vec<Option<Option<Chosen>>> = ends
        .iter()
        .map(|e| router.ahead.get(mode, e).cloned())
        .collect();
    let missing = ends.iter().zip(&known).filter(|(_, k)| k.is_none());
    let missing: Vec<Ends> = missing.map(|(e, _)| *e).collect();
    let mut found = plan_now(router, net, mode, &missing, fixed_start).into_iter();
    known
        .into_iter()
        .map(|k| k.unwrap_or_else(|| found.next().expect("探した経路の数が合わない")))
        .collect()
}

/// これから始まる移動のために [`plan`] で先に探した結果。手段と位置の順に並ぶ。
/// いまの網と費用で求めたものだけを持つので、経路探索と一緒に持ち、費用が変わったら捨てる。
#[derive(Clone, Debug, Default)]
pub(crate) struct Ahead(Vec<((LaneMode, Ends), Option<Chosen>)>);

impl Ahead {
    fn get(&self, mode: LaneMode, ends: &Ends) -> Option<&Option<Chosen>> {
        let i = self
            .0
            .binary_search_by_key(&(mode, *ends), |(k, _)| *k)
            .ok()?;
        Some(&self.0[i].1)
    }

    /// 前の結果を捨て、`found` に替える。
    fn replace(&mut self, mut found: Vec<((LaneMode, Ends), Option<Chosen>)>) {
        found.sort_unstable_by_key(|(k, _)| *k);
        found.dedup_by_key(|(k, _)| *k);
        self.0 = found;
    }
}

/// [`plan`] の、先に探した結果を使わないもの。
fn plan_now(
    router: &mut AstarRouter,
    net: &Network,
    mode: LaneMode,
    ends: &[Ends],
    fixed_start: bool,
) -> Vec<Option<Chosen>> {
    // 組ごとの、選ぶときに比べる値の下限。目印の表がなければ、どれも 0 にして全部の組を探す。
    let bounded = {
        let router = &*router;
        move |e: &Ends| -> (Vec<Ends>, Vec<u64>) {
            candidates(net, *e, fixed_start)
                .into_iter()
                .map(|e| (e, key_bound(router, mode, e).unwrap_or(0)))
                .unzip()
        }
    };
    let (candidates, bounds): (Vec<Vec<Ends>>, Vec<Vec<u64>>) =
        map_many(ends, bounded).into_iter().unzip();
    let guided = |b: &Vec<u64>| b.iter().any(|x| *x > 0);
    // 先に、下限のいちばん小さい組だけを探す。ほかの組は、下限が見つけた値を超えなければ探す。
    let first: Vec<Option<usize>> = bounds
        .iter()
        .map(|b| (0..b.len()).min_by_key(|i| b[*i]).filter(|_| guided(b)))
        .collect();
    let mut best: Vec<Option<Found>> = vec![None; ends.len()];
    let mut turn = |wanted: Vec<(usize, usize)>, best: &mut Vec<Option<Found>>| {
        let flat: Vec<(Ends, u8)> = wanted
            .iter()
            .map(|(i, k)| (candidates[*i][*k], variant(ends[*i])))
            .collect();
        let found = plan_exact(router, mode, &flat);
        let g = router.graph(mode);
        let found: Vec<_> = wanted.into_iter().zip(found).collect();
        let rated = map_many(&found, |((i, k), r)| {
            rate(g, mode, ends[*i], candidates[*i][*k], r.clone()?)
        });
        for (((i, k), _), new) in found.into_iter().zip(rated) {
            let Some((key, chosen)) = new else {
                continue;
            };
            if best[i].as_ref().is_none_or(|o| (key, k) < (o.0, o.1)) {
                best[i] = Some((key, k, chosen));
            }
        }
    };
    let wanted = (0..ends.len()).flat_map(|i| {
        let all = first[i].map_or(0..bounds[i].len(), |k| k..k + 1);
        all.map(move |k| (i, k))
    });
    turn(wanted.collect(), &mut best);
    let rest: Vec<(usize, usize)> = (0..ends.len())
        .filter_map(|i| Some((i, first[i]?)))
        .flat_map(|(i, done)| {
            let limit = best[i].as_ref().map_or(u64::MAX, |b| b.0);
            let bounds = &bounds[i];
            (0..bounds.len())
                .filter(move |k| *k != done && bounds[*k] <= limit)
                .map(move |k| (i, k))
        })
        .collect();
    turn(rest, &mut best);
    best.into_iter().map(|b| b.map(|(_, _, c)| c)).collect()
}

/// `items` のそれぞれに `f` を当て、並びの順に返す。多ければスレッドに分ける。
pub(crate) fn map_many<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Send + Sync) -> Vec<R> {
    #[cfg(feature = "parallel")]
    if items.len() >= PAR_MIN_PLANS {
        return items.par_iter().map(f).collect();
    }
    items.iter().map(f).collect()
}

/// [`plan`] が選んだ経路と、使った出発と行き先の位置、歩き方。
type Chosen = (Arc<Route>, Ends, crossing::Walk);

/// [`plan`] が 1 つの組で見つけた経路。比べる値、組の番号、経路の順に持つ。
type Found = (u64, usize, Chosen);

/// 組 `e` で見つけた経路 `r` の、選ぶときに比べる値を求める。歩くときは歩く距離、車では走る費用である。
/// `(a, b)` は向きを変える前の位置である。
fn rate(g: &Graph, mode: LaneMode, (a, b): Ends, e: Ends, r: Arc<Route>) -> Option<(u64, Chosen)> {
    // 出発と行き先の建物が、選んだリンクの進む向きの左にあるか。同じリンクの上で
    // 側が違えば、出発の位置で道路を横切る。
    let (far, far_end) = (e.0.0 != a.0, e.1.0 != b.0);
    let jay = mode == LaneMode::Sidewalk && r.links.len() == 1 && far != far_end;
    let walk = crossing::Walk {
        far,
        jay: jay.then_some(0),
        far_end,
        hold: false,
    };
    let key = match mode {
        LaneMode::Car => driven_ms(g, &r, e)?,
        LaneMode::Sidewalk => {
            walked_mm(g, &r, e)?.checked_add(u64::from(jay) * crossing::JAYWALK_DETOUR_MM)?
        }
    };
    Some((key, (r, e, walk)))
}

/// 組 `((a, ao), (b, bo))` で探したときに [`rate`] が求める値の下限。探さずに求める。分からなければ `None`。
fn key_bound(router: &AstarRouter, mode: LaneMode, ((a, ao), (b, bo)): Ends) -> Option<u64> {
    if a == b {
        return None;
    }
    let g = router.graph(mode);
    let between = router.cost_bound(mode, a, b)?;
    let len = |l: LinkId| g.link_length(l);
    let left = len(a)?.checked_sub(u64::from(ao.0))?;
    let bo = u64::from(bo.0);
    match mode {
        LaneMode::Car => {
            let part = |l: LinkId, mm: u64| {
                let moving = g.link_cost(l)?.checked_sub(g.signal_wait(l)?)?;
                moving.checked_mul(mm)?.checked_div(len(l)?)
            };
            part(a, left)?
                .checked_add(g.signal_wait(a)?)?
                .checked_add(between)?
                .checked_add(part(b, bo)?)
        }
        LaneMode::Sidewalk if g.has_turn_costs() => None,
        LaneMode::Sidewalk => walked_at_least(between)?.checked_add(left)?.checked_add(bo),
    }
}

/// 費用が `ms` 以上の、端から端まで歩くリンクの並びの長さ（mm）の下限。リンクの費用はリンクごとに切り上げるので、
/// 長さ `l` のリンクの費用は `l * 1000 / 速さ + 1` より小さい。リンクは 1 マスより短くならないので、
/// 切り上げの分は長さの `1 / TILE_MM` 倍で抑えられる。
fn walked_at_least(ms: u64) -> Option<u64> {
    let speed = u64::try_from(crate::routing::WALK_SPEED.0).ok()?;
    let tile = u64::try_from(crate::network::TILE_MM).ok()?;
    ms.checked_mul(speed)?
        .checked_mul(tile)?
        .checked_div(1_000 * tile + speed)
}

/// 2 点を結ぶ経路で、費用の同じ経路のどの候補を選ぶか。出発と行き先の位置だけから決めるので、同じ 2 点のあいだは
/// いつも同じ経路を通り、同じ道に面した隣の家からは別の経路に分かれる。
fn variant(((a, ao), (b, bo)): Ends) -> u8 {
    let link =
        |l: LinkId| (u64::from(l.segment.index) << 2) | ((l.dir as u64) << 1) | l.mode as u64;
    let h = mix_words(
        0,
        RngPurpose::RouteVariant,
        &[link(a), u64::from(ao.0), link(b), u64::from(bo.0)],
    );
    (h % u64::from(crate::routing::ROUTE_VARIANTS)) as u8
}

/// [`plan`] が試す、出発と行き先の向きの組。同じリンクの手前へ戻る組は、ほかの組があれば除く。
fn candidates(net: &Network, (a, b): Ends, fixed_start: bool) -> Vec<Ends> {
    let starts = [Some(a), flip(net, a).filter(|_| !fixed_start)];
    let goals = [Some(b), flip(net, b)];
    let all: Vec<Ends> = starts
        .iter()
        .flatten()
        .flat_map(|s| goals.iter().flatten().map(|g| (*s, *g)))
        .collect();
    let ahead: Vec<Ends> = all.iter().filter(|e| !behind(e)).copied().collect();
    if ahead.is_empty() { all } else { ahead }
}

/// 行き先が出発と同じリンクの、出発より手前にあるか。
fn behind(((a, ao), (b, bo)): &Ends) -> bool {
    a == b && bo < ao
}

/// 手段 `mode` で 2 点を結ぶ経路を、それぞれの候補でまとめて探す。行き先が同じリンクの手前にあるときは、
/// 次のリンクへ出て戻ってくる経路にする。
fn plan_exact(
    router: &mut AstarRouter,
    mode: LaneMode,
    ends: &[(Ends, u8)],
) -> Vec<Option<Arc<Route>>> {
    let reqs: Vec<RouteRequest> = ends
        .iter()
        .filter(|(e, _)| !behind(e))
        .map(|(((a, _), (b, _)), variant)| RouteRequest {
            from: *a,
            to: *b,
            mode,
            variant: *variant,
        })
        .collect();
    let mut found = router.route_batch(&reqs).into_iter();
    let g = router.graph(mode);
    let mut s = Scratch::default();
    ends.iter()
        .map(|(e, _)| {
            if !behind(e) {
                return found.next().expect("探した経路の数が合わない");
            }
            let link = e.0.0;
            let v = g.vertex(link)?;
            let next: Vec<LinkId> = g.edges(v).iter().map(|x| g.link(x.to)).collect();
            let back = one_to_many(g, link, &next, Toward::Backward, &mut s);
            // 費用の同じ戻り道は、先に並ぶ（番号の小さい）リンクを選ぶ。
            let best = back.into_iter().flatten().min_by_key(|r| r.cost)?;
            let mut links = vec![link];
            links.extend(best.links);
            Some(Arc::new(Route {
                links,
                cost: best.cost.checked_add(g.link_cost(link)?)?,
            }))
        })
        .collect()
}

impl Trips {
    pub fn len(&self) -> usize {
        self.slots.live_count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 交差点の詰まりをほどく救済が働いた回数。
    pub fn rescues(&self) -> Rescues {
        self.rescues
    }

    /// 直前の `step` で信号の灯火を決めた tick と様子。画面とテストは、ここから効いた灯火を求める。
    pub fn lights(&self) -> &signal::Lights {
        &self.lights
    }

    /// 直前の `step` と `reroute` で消えた移動 `id` の結果。
    pub fn finished(&self, id: TripId) -> Option<Finished> {
        self.finished.get(&id).copied()
    }

    /// 駅の出入口に着いて休ませた移動を取り出す。休ませた順に並ぶ。
    pub fn take_boarding(&mut self) -> Vec<Boarding> {
        std::mem::take(&mut self.boarding)
    }

    /// 休ませている移動の数。
    pub(crate) fn suspended_count(&self) -> usize {
        self.slots.live_count() - self.rows.iter().flatten().count() - self.curb.len()
    }

    /// 移動 `id` が、駅で休ませている移動か。
    pub fn is_suspended(&self, id: TripId) -> bool {
        self.slots.contains(id.index, id.generation)
            && self.rows[id.slot()].is_none()
            && !self.curb.contains_key(&id)
    }

    /// 休ませている移動を、`from` から `to` へ歩く移動として作り直す。出発の tick は `started` にする。鉄道の計画が
    /// あれば、`to` は乗り換える駅の出入口で、着いたら 2 回目の乗車を待つ。
    /// まとめて経路を探し、作り直せたかを依頼の順に返す。休ませていない移動と、経路のない移動は作り直さない。
    pub fn resume_walks(
        &mut self,
        net: &Network,
        router: &mut AstarRouter,
        walks: &[ResumedWalk],
    ) -> Vec<bool> {
        router.sync(net);
        let resolved: Vec<Option<Ends>> = walks
            .iter()
            .map(|w| {
                let ResumedWalk { from: a, to: b, .. } = w;
                if !self.is_suspended(w.trip) {
                    return None;
                }
                Some((
                    a.resolve_on(net, LaneMode::Sidewalk)?,
                    b.resolve_on(net, LaneMode::Sidewalk)?,
                ))
            })
            .collect();
        let ends: Vec<Ends> = resolved.iter().flatten().copied().collect();
        let mut routes = plan(router, net, LaneMode::Sidewalk, &ends, false).into_iter();
        resolved
            .iter()
            .zip(walks)
            .map(|(e, w)| {
                if e.is_none() {
                    return false;
                }
                let Some((route, e, jay)) = routes.next().expect("探した経路の数が合わない")
                else {
                    return false;
                };
                let mut t = make_trip(net, route, e, w.to, w.started, jay);
                t.via = w.via;
                if let Some(plan) = w.change {
                    t.then = parking::Then::Ride { plan, leg: 1 };
                }
                self.rows[w.trip.slot()] = Some(t);
                if self.is_coarse() {
                    self.schedule(net, w.trip.slot());
                }
                true
            })
            .collect()
    }

    /// 走っている移動を、いま着いたことにして消す。
    #[cfg(test)]
    pub(crate) fn finish_for_test(&mut self, id: TripId, rescued: bool) {
        let t = self.get(id).expect("走っている移動がない");
        let done = Finished {
            reached: true,
            rescued,
            departed: t.departed,
            via: t.via,
        };
        self.finished.insert(id, done);
        self.remove(id);
    }

    /// 休ませている移動を終える。結果は `reached`（行き先に着いたか）で残す。
    pub fn finish_suspended(&mut self, id: TripId, reached: bool, started: Tick, via: Via) {
        if !self.is_suspended(id) {
            return;
        }
        self.finished.insert(
            id,
            Finished {
                reached,
                rescued: false,
                departed: started,
                via,
            },
        );
        self.remove(id);
    }

    pub fn get(&self, id: TripId) -> Option<&Trip> {
        self.slots
            .contains(id.index, id.generation)
            .then(|| self.rows[id.slot()].as_ref())
            .flatten()
    }

    /// 区間 `segment` の、直近 24 時間の車の交通量。状態は変えない。
    pub fn road_hours(&self, segment: SegmentId) -> RoadHours {
        self.stats.road_hours(segment)
    }

    /// 区間 `segment` の時間帯ごとの、ふだん車が余計に待たされる時間（ms）。長いほうの向きを返す。状態は変えない。
    pub fn road_waits(&self, segment: SegmentId) -> [u64; 24] {
        self.stats.road_waits(segment)
    }

    /// リンク `link` の、[`Trips::road_waits`] と同じ値。
    pub fn link_waits(&self, link: LinkId) -> [u64; 24] {
        self.stats.link_waits(link)
    }

    /// 移動の主体を ID の順に返す。
    pub fn iter(&self) -> impl Iterator<Item = (TripId, &Trip)> {
        self.rows.iter().enumerate().filter_map(|(i, t)| {
            let (index, generation) = self.slots.current(i)?;
            Some((TripId { index, generation }, t.as_ref()?))
        })
    }

    fn insert(&mut self, trip: Trip) -> TripId {
        let ((index, generation), new) = self.slots.alloc();
        if new {
            self.rows.push(Some(trip));
        } else {
            self.rows[index as usize] = Some(trip);
        }
        TripId { index, generation }
    }

    /// `from` から `to` へ歩く主体を作る。出入口が歩道の上にないか、つながっていなければ `None`。
    pub fn spawn(
        &mut self,
        net: &Network,
        router: &mut AstarRouter,
        from: SidewalkPos,
        to: SidewalkPos,
        now: Tick,
    ) -> Option<TripId> {
        self.spawn_many(net, router, &[(from, to)], now)
            .pop()
            .flatten()
    }

    /// 歩く主体をまとめて作り、依頼の順に ID を返す。経路はまとめて探す。経路探索が古い網のままなら、
    /// 先に作り直す。
    pub fn spawn_many(
        &mut self,
        net: &Network,
        router: &mut AstarRouter,
        walks: &[(SidewalkPos, SidewalkPos)],
        now: Tick,
    ) -> Vec<Option<TripId>> {
        self.spawn_mode(net, router, LaneMode::Sidewalk, walks, now)
    }

    /// 車で走る主体をまとめて作り、依頼の順に ID を返す。位置は、同じ区間の同じ向きの車のリンクの上に置く。
    /// 車は止まった状態で、リンクの最初の車線から走り出す。
    pub fn spawn_drives(
        &mut self,
        net: &Network,
        router: &mut AstarRouter,
        drives: &[(SidewalkPos, SidewalkPos)],
        now: Tick,
    ) -> Vec<Option<TripId>> {
        self.spawn_mode(net, router, LaneMode::Car, drives, now)
    }

    /// 物流のトラックをまとめて作り、依頼の順に ID を返す。[`Trips::spawn_drives`] と同じく車線を走り、行き先に着くと
    /// 車のまま敷地に入って消える。
    pub fn spawn_trucks(
        &mut self,
        net: &Network,
        router: &mut AstarRouter,
        drives: &[(SidewalkPos, SidewalkPos)],
        now: Tick,
    ) -> Vec<Option<TripId>> {
        self.spawn_vehicles(net, router, drives, parking::Then::Unload, now)
    }

    /// 宅配の車をまとめて作り、依頼の順に ID を返す。行き先に着くと、路肩に停まる（[`Trips::curb_stops`]）。
    pub fn spawn_vans(
        &mut self,
        net: &Network,
        router: &mut AstarRouter,
        drives: &[(SidewalkPos, SidewalkPos)],
        now: Tick,
    ) -> Vec<Option<TripId>> {
        self.spawn_vehicles(net, router, drives, parking::Then::Curb, now)
    }

    /// 送り迎えの車をまとめて作る。宅配の車と同じく、行き先に着くと路肩に停まる。
    pub fn spawn_school_cars(
        &mut self,
        net: &Network,
        router: &mut AstarRouter,
        drives: &[(SidewalkPos, SidewalkPos)],
        now: Tick,
    ) -> Vec<Option<TripId>> {
        self.spawn_vehicles(net, router, drives, parking::Then::SchoolCurb, now)
    }

    fn spawn_vehicles(
        &mut self,
        net: &Network,
        router: &mut AstarRouter,
        drives: &[(SidewalkPos, SidewalkPos)],
        then: parking::Then,
        now: Tick,
    ) -> Vec<Option<TripId>> {
        let ids = self.spawn_drives(net, router, drives, now);
        for id in ids.iter().flatten() {
            let t = self.rows[id.slot()].as_mut().expect("作った主体がない");
            t.then = then;
            t.via = Via::Car;
        }
        ids
    }

    /// 経路 `routes` の始まりに車を置くのに要る、車線の様子と、横切る人の衝突区間。
    fn curbside(
        &self,
        net: &Network,
        connectors: &Connectors,
        routes: &[Option<Chosen>],
    ) -> (car::Curbside, BTreeMap<LinkId, Vec<u32>>) {
        let mut links = routes
            .iter()
            .flatten()
            .map(|(r, _, _)| r.links[0])
            .peekable();
        if links.peek().is_none() {
            return Default::default();
        }
        (
            car::Curbside::of(&self.rows, net, connectors, links),
            crossing::jay_zones(net, &self.rows),
        )
    }

    fn spawn_mode(
        &mut self,
        net: &Network,
        router: &mut AstarRouter,
        mode: LaneMode,
        walks: &[(SidewalkPos, SidewalkPos)],
        now: Tick,
    ) -> Vec<Option<TripId>> {
        router.sync(net);
        let resolved: Vec<Option<Ends>> = walks
            .iter()
            .map(|(a, b)| Some((a.resolve_on(net, mode)?, b.resolve_on(net, mode)?)))
            .collect();
        let ends: Vec<Ends> = resolved.iter().flatten().copied().collect();
        let routes = plan(router, net, mode, &ends, false);
        // 車は、出発のリンクの車線のうち車の少ない車線に置く。前の車と重なるなら、その後ろの空いた
        // 位置まで下げる。どの車線にも空きがなければ、空くまで待たせる。
        // 歩く主体は車線に置かないので、車線の様子を調べない。
        let (mut side, zones) = if mode == LaneMode::Car && !self.is_coarse() {
            self.curbside(net, router.connectors(), &routes)
        } else {
            Default::default()
        };
        let mut routes = routes.into_iter();
        resolved
            .iter()
            .zip(walks)
            .map(|(e, (from, to))| {
                (*e)?;
                let (route, e, jay) = routes.next().expect("探した経路の数が合わない")?;
                let mut t = make_trip(net, route, e, *to, now, jay);
                t.note_driving_side(net, *from);
                let id = self.insert(t);
                if self.is_coarse() {
                    self.schedule(net, id.slot());
                } else if mode == LaneMode::Car {
                    car::place(
                        &mut self.rows,
                        net,
                        &mut side,
                        id.slot(),
                        &zones,
                        &RailCrossings::default(),
                    );
                }
                Some(id)
            })
            .collect()
    }

    /// tick `now` から 1 tick 進め、移動を終えた主体を消して、その ID の順に返す。区切りの終わりに着いた主体は、
    /// その場で次の区切りの経路を探して進む。経路が見つからなかった主体も消して返す。
    /// `router` は `net` に合わせてあること。`now` は信号の段階を決めるのに使う。
    pub fn step(&mut self, net: &Network, router: &mut AstarRouter, now: Tick) -> Vec<TripId> {
        self.step_with_rail(net, router, now, &RailCrossings::default())
    }

    /// [`Trips::step`] と同じく進める。`rail` の閉じた踏切の手前では、車と歩く人が止まる。
    pub fn step_with_rail(
        &mut self,
        net: &Network,
        router: &mut AstarRouter,
        now: Tick,
        rail: &RailCrossings,
    ) -> Vec<TripId> {
        self.finished.clear();
        let done = if self.is_coarse() {
            self.advance_coarse(net, router)
        } else {
            self.advance(net, router.connectors(), now, rail)
        };
        self.count_partial_links(&done);
        let mut ended = self.next_legs(net, router, done, (rail, now));
        if !self.is_coarse() {
            self.stop_waiting(net, router, &mut ended);
        }
        ended.sort_unstable();
        self.finish(ended)
    }

    /// 区切りの終わりに着いた車を、走り始めたリンクと着いたリンクの交通量に数える。どちらも途中までしか走らないので、
    /// 所要時間の表が抜けた車として数えていない。宅配の車と、送り迎えから家へ帰る車は、前に停まったリンクから
    /// 続けて走るので、走り始めたリンクは数えない。
    fn count_partial_links(&mut self, done: &[usize]) {
        for i in done {
            let Some(t) = self.rows[*i].as_ref().filter(|t| t.mode == LaneMode::Car) else {
                continue;
            };
            let links = &t.route.links;
            let (Some(first), Some(last)) = (links.first(), links.last()) else {
                continue;
            };
            if links.len() > 1 {
                self.stats.passed_partly(*last);
            }
            if !t.is_van() && !t.is_bus() && t.then != parking::Then::SchoolHome {
                self.stats.passed_partly(*first);
            }
        }
    }

    /// 車線に出られないまま待ち続けた車を、歩きに切り替える。
    fn stop_waiting(&mut self, net: &Network, router: &mut AstarRouter, ended: &mut Vec<usize>) {
        let give_up: Vec<usize> = (0..self.rows.len())
            .filter(|i| self.rows[*i].as_ref().is_some_and(car::given_up))
            .collect();
        self.walk_instead(net, router, give_up, ended);
    }

    /// 移動を終えた行 `ended` の主体を消し、結果を控えて ID を返す。
    fn finish(&mut self, ended: Vec<usize>) -> Vec<TripId> {
        ended
            .into_iter()
            .map(|i| {
                let (index, generation) = self.slots.current(i).expect("着いた主体がない");
                let id = TripId { index, generation };
                let t = self.rows[i].as_ref().expect("着いた主体がない");
                // 最後の歩く区切りを終えたときだけ着いたことになる。経路がなくなって消えた主体は、
                // 区切りの途中の手段と次にすることが残っている。
                // トラックは車のまま着く。車線に出られずにやめたトラックは着いていない。
                let reached = match t.then {
                    parking::Then::Arrive => t.mode == LaneMode::Sidewalk,
                    parking::Then::Unload | parking::Then::Base | parking::Then::SchoolHome => {
                        !t.waiting
                    }
                    _ => false,
                };
                self.finished.insert(
                    id,
                    Finished {
                        reached,
                        rescued: t.mode == LaneMode::Car
                            && !t.waiting
                            && t.stalled > junction::RESCUE,
                        departed: t.departed,
                        via: t.via,
                    },
                );
                self.remove(id);
                id
            })
            .collect()
    }

    /// 歩く人と車を 1 tick 進め、区切りの終わりに着いた行を番号の順に返す。
    fn advance(
        &mut self,
        net: &Network,
        connectors: &Connectors,
        now: Tick,
        rail: &RailCrossings,
    ) -> Vec<usize> {
        // 信号の灯火と、歩く人が渡り始めてよいかは、前の tick の車と歩く人の様子だけから決める。
        // 車は `car::step` まで動かないので、車線の様子は一度だけ求める。
        let lanes = car::LaneState::of(&self.rows, net);
        let gate = car::gate(
            &self.rows,
            net,
            connectors,
            now,
            car::signal_demand(&self.rows, net),
            &lanes,
        );
        let advance = |(i, t): (usize, &mut Option<Trip>)| {
            let t = t.as_mut().filter(|t| t.mode == LaneMode::Sidewalk)?;
            let mut passed = SmallVec::new();
            let (arrived, occ) = t.advance(net, &gate, rail, now, &mut passed);
            (arrived || occ.is_some() || !passed.is_empty()).then_some((i, arrived, occ, passed))
        };
        #[cfg(feature = "parallel")]
        let walked: Vec<Walked> = self
            .rows
            .par_iter_mut()
            .with_min_len(PAR_MIN_WALKS)
            .enumerate()
            .filter_map(advance)
            .collect();
        #[cfg(not(feature = "parallel"))]
        let walked: Vec<Walked> = self
            .rows
            .iter_mut()
            .enumerate()
            .filter_map(advance)
            .collect();
        let mut passed: Vec<(LinkId, u64, bool)> = walked
            .iter()
            .flat_map(|w| w.3.iter().map(|(l, t)| (*l, *t, false)))
            .collect();
        let mut arrived: Vec<usize> = walked.iter().filter(|w| w.1).map(|w| w.0).collect();
        let mut occupied = crossing::Occupied::of(net, walked.iter().filter_map(|w| w.2));
        // 長く待った人のいる横断歩道でも、止まりきれる車を止めて、人が渡り始められるようにする。
        occupied.crosswalks.extend(gate.claimed.iter().copied());
        rail.add_closed_zones(net, &mut occupied);
        arrived.extend(car::step(
            &mut self.rows,
            net,
            connectors,
            lanes,
            &mut self.rescues,
            now,
            &occupied,
            &gate.signals,
            rail,
            (&mut self.exits, &mut self.bus_exits),
            &mut passed,
        ));
        for (link, ticks, bus) in passed {
            self.note_passed(net, link, ticks, bus);
        }
        self.lights = signal::Lights {
            now,
            demand: gate.signals,
        };
        arrived.sort_unstable();
        arrived
    }

    /// 読み戻した移動の表、経路、車線、通勤の表のあいだの参照が食い違っていないか。`synced` は、網を変えた
    /// あとの探し直しが済んでいるかで、済んでいなければ、残りの経路に消えた区間があってもよい。
    pub(crate) fn is_consistent(&self, net: &Network, synced: bool) -> bool {
        if !(self.slots.is_consistent() && self.rows.len() == self.slots.len()) {
            return false;
        }
        // 行のない使用中の番号は、駅で待つか列車に乗って休ませている移動か、路肩に停まっている車である。
        let rows = self.rows.iter().enumerate().all(|(slot, row)| {
            row.as_ref()
                .is_none_or(|t| self.slots.is_live(slot) && t.is_consistent(net, synced))
        });
        rows && self.schedules_are_consistent(net)
            && self.stats.covers(net)
            && self
                .commuters
                .is_consistent(|id| self.slots.contains(id.index, id.generation))
            && self
                .parking
                .covers(self.rows.iter().flatten().filter_map(|t| t.then.lot()))
            && self.curb.iter().all(|(id, s)| {
                self.slots.contains(id.index, id.generation)
                    && self.rows[id.slot()].is_none()
                    && (!synced || s.at.resolve_on(net, LaneMode::Car).is_some())
            })
    }

    /// 網から区間 `segments` を消す前に呼ぶ。その区間を残りの経路に持つ主体の、リンクの中の車線の番号と
    /// 描いていたずれを控える。区間を消したあとの網では、どちらも求められないためである。
    /// 探し直す前に続けて消すときは、先に控えた値を残す。
    pub fn note_before_change(&mut self, net: &Network, segments: &BTreeSet<SegmentId>) {
        if segments.is_empty() {
            return;
        }
        let rows: Vec<(TripId, Noted)> = self
            .iter()
            .filter(|(id, t)| {
                !self.noted.contains_key(id)
                    && t.route.links[t.leg as usize..]
                        .iter()
                        .any(|l| segments.contains(&l.segment))
            })
            .map(|(id, t)| {
                let lane = turn_lane::index_of(net, t);
                let noted = Noted {
                    lane: lane.map(|k| u32::try_from(k).expect("車線の番号があふれた")),
                    shift: t.shift_on_leg(net, t.leg as usize),
                };
                (id, noted)
            })
            .collect();
        self.noted.extend(rows);
    }

    /// 網が変わったあとに呼ぶ。残りの経路に消えたリンクがある主体を、いまの位置から探し直す。
    /// いまの位置か行き先が歩道の上になくなったか、つながらなくなった主体は消し、その ID を返す。
    /// 経路探索が古い網のままなら、先に作り直す。
    /// [`Trips::note_before_change`] で控えた主体は、控えた車線の番号と描いていたずれを使う。
    pub fn reroute(&mut self, net: &Network, router: &mut AstarRouter) -> Vec<TripId> {
        self.leave_turn_lanes(net);
        let noted = std::mem::take(&mut self.noted);
        router.sync(net);
        // 予定を立て直すのに、新しい区間の所要時間も要る。
        self.stats.sync(net);
        self.finished.clear();
        let broken: Vec<(TripId, LaneMode, SidewalkPos, SidewalkPos)> = self
            .iter()
            .filter(|(_, t)| {
                t.route.links[t.leg as usize..]
                    .iter()
                    .any(|l| net.segment(l.segment).is_none())
            })
            .map(|(id, t)| (id, t.mode, t.position(), t.dest))
            .collect();
        let mut lost = Vec::new();
        for mode in [LaneMode::Car, LaneMode::Sidewalk] {
            let mut found = Vec::new();
            for (id, _, at, dest) in broken.iter().filter(|b| b.1 == mode) {
                match (at.resolve_on(net, mode), dest.resolve_on(net, mode)) {
                    (Some(a), Some(b)) => found.push((*id, (a, b), (*at, *dest))),
                    _ => lost.push(*id),
                }
            }
            let ends: Vec<_> = found.iter().map(|f| f.1).collect();
            let fixed = mode == LaneMode::Car;
            let mut routes = plan(router, net, mode, &ends, fixed);
            if fixed && router.has_bus_lanes() {
                for ((id, ends, _), route) in found.iter().zip(&mut routes) {
                    if self.get(*id).is_some_and(Trip::is_bus) {
                        *route = plan(router.for_buses(), net, mode, &[*ends], fixed).remove(0);
                    }
                }
            }
            // 車線の上の車。1 台ごとに作り直すと全車を数え直すので、一度だけ作り、置き直した車の分だけ直す。
            let mut ix = (mode == LaneMode::Car && !self.is_coarse() && !found.is_empty())
                .then(|| car::LaneIndex::of(&self.rows, net));
            for ((id, _, (at, dest)), route) in found.into_iter().zip(routes) {
                let Some((route, ends, jay)) = route else {
                    lost.push(id);
                    continue;
                };
                let old = self.get(id).expect("探し直す主体がない");
                let (departed, speed, waiting, rejoining, waited, yielded, stalled, then) = (
                    old.departed,
                    old.speed,
                    old.waiting,
                    old.rejoining,
                    old.waited,
                    old.yielded,
                    old.stalled,
                    old.then,
                );
                let via = old.via;
                // 探し直す前の、リンクの中の車線の番号。網が変わると車線の ID も変わるので番号で覚える。
                // 探し直す前に描いていたずれ。車線や経路が変わっても、そこから少しずつ移す。
                // いまのリンクの区間が消えていると、どちらも網からは求められないので、控えた値を使う。
                let (index, shown) = match noted.get(&id) {
                    Some(n) => (n.lane.unwrap_or(0) as usize, n.shift),
                    None => (
                        turn_lane::index_of(net, old).unwrap_or(0),
                        old.shift_on_leg(net, old.leg as usize),
                    ),
                };
                let old_lane = old.lane;
                let old_far = old.walk.far;
                let start = old.walk_start();
                let mut t = make_trip(net, route, ends, dest, departed, jay);
                t.note_driving_side(net, at);
                // 探し直しても、描く位置は前の出入口かノードから続ける（描画のためだけの値）。
                t.origin = t.rerouted_origin(net, start);
                (
                    t.speed,
                    t.waiting,
                    t.rejoining,
                    t.waited,
                    t.yielded,
                    t.stalled,
                    t.then,
                ) = (speed, waiting, rejoining, waited, yielded, stalled, then);
                t.via = via;
                t.take_lane(net);
                // いまの位置は、いまのリンクと同じ向きのリンクで表してあるので、そのリンクから
                // 向きを変えたなら、側も入れ替わる。
                t.walk.far ^= old_far;
                if mode == LaneMode::Sidewalk {
                    // 渡りかけていた横切りは、歩道の端からやり直す。
                    let mismatch = t.route.links.len() == 1 && t.walk.far != t.walk.far_end;
                    t.walk.jay = mismatch.then_some(0);
                    t.walk.hold = false;
                }
                self.unschedule(id.slot());
                let old = self.rows[id.slot()].replace(t);
                if self.is_coarse() {
                    self.schedule(net, id.slot());
                } else if let Some(ix) = &mut ix {
                    ix.remove(net, &old.expect("探し直す主体がない"));
                    let t = self.rows[id.slot()].as_mut().expect("置いた車がない");
                    if !waiting && turn_lane::wanted(net, t) == Some(old_lane) {
                        // いまのリンクが変わらず、次も右へ曲がるなら、右折レーンに残る。
                        t.lane = old_lane;
                    } else if !waiting {
                        car::keep_lane(&mut self.rows, net, ix, id.slot(), index);
                    }
                    ix.add(net, self.rows[id.slot()].as_ref().expect("置いた車がない"));
                }
                let coarse = self.is_coarse();
                if let Some(t) = self.rows[id.slot()].as_mut().filter(|_| !coarse) {
                    t.blend = Some(lane_shift::Blend {
                        from: shown,
                        start: t.offset.0,
                    });
                }
            }
            if let Some(ix) = &ix {
                debug_assert_eq!(*ix, car::LaneIndex::of(&self.rows, net));
            }
        }
        let curbs = self.drop_curbs_off_road(net);
        lost.sort();
        for id in &lost {
            if let Some(t) = self.get(*id) {
                let (departed, via) = (t.departed, t.via);
                self.finished.insert(
                    *id,
                    Finished {
                        reached: false,
                        rescued: false,
                        departed,
                        via,
                    },
                );
            }
            self.remove(*id);
        }
        lost.extend(curbs);
        lost.sort();
        lost
    }

    /// 描くときに位置へ足すずれ。いまのリンクの区間が消えて探し直すのを待っている主体は、網からは
    /// 求められないので、消える前に控えた値を使う。
    fn shift_of(&self, net: &Network, id: TripId, t: &Trip) -> (Mm, Mm) {
        match self.noted.get(&id) {
            Some(n) if net.segment(t.link().segment).is_none() => (Mm(n.shift.0), Mm(n.shift.1)),
            _ => t.shift(net),
        }
    }

    /// ワールド座標の範囲 `[min, max)` にいる移動体を ID の順に返す。路肩に停まっている車は含まない
    /// （[`Trips::curb_movers`]）。
    pub fn movers_in(&self, net: &Network, min: WorldPos, max: WorldPos) -> Vec<Mover> {
        self.iter()
            .filter(|(_, t)| !t.waiting)
            .filter_map(|(id, t)| {
                let pos = self.position_of(net, t).world();
                let inside = (min.x..max.x).contains(&pos.x) && (min.y..max.y).contains(&pos.y);
                if !inside {
                    return None;
                }
                let placed = t.schedule.is_some().then(|| self.placed(net, t));
                let t = placed.as_ref().unwrap_or(t);
                Some(Mover {
                    id,
                    pos,
                    heading: t.step,
                    mode: t.mode,
                    vehicle: t.vehicle(),
                    stopped: false,
                    shift: self.shift_of(net, id, t),
                    path: t.car_path(net),
                })
            })
            .collect()
    }

    /// 歩く人 `id` の、交差点の前後で歩道の角を回って描くための道筋。車と、交差点の近くにいない人は `None`。
    /// 角の並びを求めるので軽くない。画面に描く人だけに呼ぶ。
    pub fn walk_path(&self, net: &Network, id: TripId) -> Option<WalkPath> {
        let t = self.get(id)?;
        let placed = t.schedule.is_some().then(|| self.placed(net, t));
        let t = placed.as_ref().unwrap_or(t);
        let mut path = t.walk_path(net)?;
        if net.segment(path.link.segment).is_none() {
            path.lane_shift = self.shift_of(net, id, t);
        }
        Some(path)
    }
}

fn make_trip(
    net: &Network,
    route: Arc<Route>,
    ((_, from), (_, to)): Ends,
    dest: SidewalkPos,
    now: Tick,
    walk: crossing::Walk,
) -> Trip {
    let mode = route.links[0].mode;
    let first = route.links[0];
    let mut t = Trip {
        mode,
        lane: net
            .lanes_for(first, false)
            .next()
            .expect("リンクに車線がない"),
        speed: MmPerTick::ZERO,
        waiting: false,
        rejoining: false,
        waited: 0,
        yielded: 0,
        stalled: 0,
        bound: None,
        route,
        leg: 0,
        offset: from,
        link_len: LaneOffset::START,
        start: TilePos::default(),
        step: (0, 0),
        dest,
        dest_offset: to,
        then: parking::Then::Arrive,
        walk,
        across: None,
        departed: now,
        via: Via::Walk,
        entered: None,
        schedule: None,
        blend: None,
        origin: Origin::Door(from),
        near: Near::default(),
    };
    t.enter(net, from, None);
    t
}

impl StateHash for Trip {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&(self.mode as u8));
        h.write(&self.lane);
        h.write(&self.speed);
        h.write(&self.waiting);
        h.write(&self.rejoining);
        h.write(&self.waited);
        h.write(&self.yielded);
        h.write(&self.stalled);
        h.write(&self.bound);
        h.write_len(self.route.links.len());
        for l in &self.route.links {
            h.write(&l.segment);
            h.write(&(l.dir as u8));
            h.write(&(l.mode as u8));
        }
        h.write(&self.route.cost);
        h.write(&self.leg);
        h.write(&self.offset);
        h.write(&self.link_len);
        h.write(&(self.start.x, self.start.y));
        h.write(&self.step);
        h.write(&self.dest);
        h.write(&self.dest_offset);
        h.write(&self.then);
        h.write(&self.walk.far);
        h.write(&self.walk.jay);
        h.write(&self.walk.far_end);
        h.write(&self.walk.hold);
        h.write(&self.across.is_some());
        if let Some((far, arms)) = &self.across {
            h.write(far);
            h.write_len(arms.len());
            for s in arms {
                h.write(s);
            }
        }
        h.write(&self.departed);
        h.write(&self.entered);
        h.write(&self.schedule);
    }
}

impl StateHash for Trips {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.slots);
        h.write(&self.rows);
        h.write(&self.parking);
        h.write(&self.commuters);
        h.write_len(self.exits.len());
        for (l, n) in &self.exits {
            h.write(&l.segment);
            h.write(&(l.dir as u8));
            h.write(&(l.mode as u8));
            h.write(n);
        }
        // バスだけの車線がない街のハッシュは変えない。
        for (l, n) in &self.bus_exits {
            h.write(&l.segment);
            h.write(&(l.dir as u8));
            h.write(n);
        }
        h.write(&self.counted_since.0);
        h.write(&self.counted_version);
        h.write(&self.stats);
        h.write(&self.is_coarse());
        if self.detail == Detail::Links {
            h.write(&self.queues);
        }
        h.write(&self.clock);
        h.write(&self.switched_at);
        // 控えがあるのは、網を変えてから次に進めるまでのあいだだけである。
        if !self.noted.is_empty() {
            h.write_len(self.noted.len());
            for (id, n) in &self.noted {
                h.write(id);
                h.write(&n.lane);
                h.write(&n.shift.0);
                h.write(&n.shift.1);
            }
        }
        // 宅配の車を入れる前と同じハッシュになるよう、停まっている車がなければ書かない。控えとは印で分ける。
        if !self.curb.is_empty() {
            h.write(&3_u8);
            h.write(&self.curb);
        }
    }
}
