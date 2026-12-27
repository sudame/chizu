//! 通勤でない用の外出。
//!
//! 住民は、買い物や食事、通院などの用事、近所の人に会う、仕事の相手を訪ねるなど、いろいろな用で出かける。
//! 行き先は建物か公園で、短くいて、ときどき近くの次の用に回ってから、出てきた所へ戻る。
//!
//! - 仕事中の住民：昼に、職場の近くの店へ昼食に出るか（[`LUNCH_CHANCE`]）、ほかの職場を訪ねて回り（外回り、[`call_percent`]）、
//!   職場へ戻る。勤めが終わったら、[`WORKER_SHOP_CHANCE`] の確率で帰りに店へ寄る。
//! - 昼の勤めを終えて家に帰った住民：[`EVENING_FROM`] から [`EVENING_UNTIL`] のあいだに家に着き、帰りに店へ
//!   寄っていなければ、[`EVENING_CHANCE`] の確率で、少し休んでから食事や買い物に出かける予定にする。
//! - その日に仕事のない住民（働いていない人と、休みの人）：毎朝 [`PLAN_AT`] から [`PLAN_SPREAD`] のあいだに、
//!   住民の添え字で散らして 1 人ずつ見る。家にいる住民は [`IDLE_CHANCE`] の確率で出かける予定にする。
//!   帰ったあとも、昼のうちなら [`AGAIN_CHANCE`] の確率でもう一度出かける。
//!   学校に通う年の子どもは放課後にだけ出かけ、それより小さい子どもは 1 人では出かけない。
//!
//! その日に仕事のない住民の行き先は、近い店、遠めの店、オフィス（通院や役所などの用事）、近所の家（人に会う）、
//! 公園から選ぶ（[`Aim`]）。公園へは、[`park_reach`] の中に住む人が歩いて行く。近くに公園がなければ、近い店にする。子どもは公園へよく行く。
//! 遠くへ行くのは、使える車が手もとにある住民だけである。移動は通勤と同じもの（`world::commute`）を使う。
//! 仕事のある住民が家や職場から店へ出るのは、店が開いているあいだ（[`SHOP_OPENS`] から [`SHOP_CLOSES`]）だけである。
//!
//! 行く先の建物が消えたら、そこへ向かう移動をやめさせて、出てきた所（家か職場）に着いたものとする。
//! 職場の割り当てや建物の消滅で予定が立て直され、用の予定と合わなくなった住民の用は消す。

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use super::World;
use super::school_run::SCHOOL_AGES;
use crate::citizens::{Activity, CitizenRow, ScheduleState};
use crate::clock::TICKS_PER_DAY;
use crate::command::ZoneKind;
use crate::environment::Park;
use crate::id::{BuildingId, CitizenId};
use crate::movement::{HouseholdCar, Place, lot_near, park_facility};
use crate::rng::{Pcg32, RngPurpose, rng};
use crate::state_hash::{StateHash, StateHasher};
use crate::tile::{TilePos, TileRect};
use crate::units::Tick;

/// 働く住民が、仕事の帰りに店へ寄る確率（分子, 分母）。
pub const WORKER_SHOP_CHANCE: (u32, u32) = (1, 4);

/// 店が開く時刻（1 日の中の tick）。9 時である。仕事のある住民は、これより早く店へ出ない。
pub const SHOP_OPENS: u64 = TICKS_PER_DAY * 9 / 24;

/// 店が閉まる時刻（1 日の中の tick）。22 時である。仕事のある住民は、これより遅く店へ出ない。
pub const SHOP_CLOSES: u64 = TICKS_PER_DAY * 22 / 24;

/// 夜の外出を考える、家に着いた時刻の早いほうの端（1 日の中の tick）。17 時である。
pub const EVENING_FROM: u64 = TICKS_PER_DAY * 17 / 24;

/// 夜の外出を考える、家に着いた時刻の遅いほうの端（1 日の中の tick）。21 時である。
pub const EVENING_UNTIL: u64 = TICKS_PER_DAY * 21 / 24;

/// 夕方に家へ帰った働く住民が、夜の外出に出る確率（分子, 分母）。
pub const EVENING_CHANCE: (u32, u32) = (1, 4);

/// 夜の外出まで家で休む時間の下限（tick）。30 分である。
pub const EVENING_REST_MIN: u64 = TICKS_PER_DAY / 48;

/// 夜の外出まで家で休む時間の幅（tick）。1 時間半で、長くても 2 時間で出る。
pub const EVENING_REST_SPREAD: u32 = (TICKS_PER_DAY / 16) as u32;

/// 夜の外出に出てから、次に仕事へ出るまでに空ける時間の下限（tick）。8 時間である。
pub const EVENING_BEFORE_WORK: u64 = TICKS_PER_DAY / 3;

/// その日に仕事のない住民が、昼に出かける確率（分子, 分母）。
pub const IDLE_CHANCE: (u32, u32) = (3, 5);

/// 用を済ませて昼のうちに家に帰った、その日に仕事のない住民が、もう一度出かける確率（分子, 分母）。
pub const AGAIN_CHANCE: (u32, u32) = (1, 4);

/// 仕事中の住民が、職場の近くへ昼食に出る確率（分子, 分母）。職場に着くか戻るたびに引く。
pub const LUNCH_CHANCE: (u32, u32) = (1, 5);

/// 昼食に出る時刻の早いほうの端（1 日の中の tick）。11 時半である。
pub const LUNCH_FROM: u64 = TICKS_PER_DAY * 23 / 48;

/// 昼食に出る時刻の幅（tick）。1 時間半で、13 時までに出る。
pub const LUNCH_SPREAD: u32 = (TICKS_PER_DAY / 16) as u32;

/// 外回りに出てよい時間帯（1 日の中の tick）。9 時から 15 時である。
/// 遅く出ると、夕方の帰りの混む時間に重なるためである。
pub const CALLS: std::ops::Range<u64> = TICKS_PER_DAY * 9 / 24..TICKS_PER_DAY * 15 / 24;

/// 外回りや昼食に出てから、勤めの終わりまでに空ける時間の下限（tick）。2 時間である。
pub const OUT_BEFORE_LEAVING: u64 = TICKS_PER_DAY / 12;

/// 職場に着いてから、外回りに出るまでの時間の下限（tick）。20 分である。
pub const CALL_AFTER: u64 = TICKS_PER_DAY / 72;

/// 用を済ませた住民が、戻らずに次の用に回る確率（分子, 分母）。
pub const NEXT_CHANCE: (u32, u32) = (1, 4);

/// 車で外回りをしている住民が、戻らずに次の相手へ回る確率（分子, 分母）。
pub const NEXT_CALL_CHANCE: (u32, u32) = (3, 5);

/// 仕事中の用の行き先にいる時間の下限（tick）。20 分である。
pub const CALL_STAY_MIN: u64 = TICKS_PER_DAY / 72;

/// 仕事中の用の行き先にいる時間の幅（tick）。30 分で、長くても 50 分でたつ。
pub const CALL_STAY_SPREAD: u32 = (TICKS_PER_DAY / 48) as u32;

/// 学校に通う年の子どもが出かける時刻の早いほうの端（1 日の中の tick）。16 時である。
pub const AFTER_SCHOOL: u64 = TICKS_PER_DAY * 16 / 24;

/// 学校に通う年の子どもが出かける時刻の幅（tick）。2 時間である。
pub const AFTER_SCHOOL_SPREAD: u32 = (TICKS_PER_DAY / 12) as u32;

/// その日に仕事のない住民の外出の予定を立て始める時刻（1 日の中の tick）。6 時である。
pub const PLAN_AT: u64 = TICKS_PER_DAY / 4;

/// 予定を立てる住民を散らす幅（tick）。3 時間で、添え字をこの数で割った余りの tick にその住民を見る。
pub const PLAN_SPREAD: u64 = TICKS_PER_DAY / 8;

/// その日に仕事のない住民が出かける時刻の早いほうの端（1 日の中の tick）。9 時で、予定を立て終えたあとである。
pub const IDLE_LEAVE_FROM: u64 = TICKS_PER_DAY * 9 / 24;

/// その日に仕事のない住民が出かける時刻の幅（tick）。5 時間で、14 時までに出る。
pub const IDLE_LEAVE_SPREAD: u32 = (TICKS_PER_DAY * 5 / 24) as u32;

/// 店にいる時間の下限（tick）。30 分である。
pub const STAY_MIN: u64 = TICKS_PER_DAY / 48;

/// 店にいる時間の幅（tick）。30 分で、長くても 1 時間でたつ。
pub const STAY_SPREAD: u32 = (TICKS_PER_DAY / 48) as u32;

/// 行き先の店を選ぶ候補の数。家から近い順にこの数だけ取り、近いほど重くする。
pub const SHOP_CANDIDATES: usize = 8;

/// 行き先を探す、家か職場の正面のマスからの範囲（マス）。近い店は、狭いほうで見つからなければ広いほうで探す。
pub const SHOP_SEARCH_TILES: [i64; 2] = [32, 128];

/// 住民が歩いて遊びに来る、公園の正面のマスからの範囲（マス）。緑の届く範囲の 2 倍で、広い公園ほど遠くから来る。
/// 縦と横の大きいほうの差で測り、いちばん広い公園でも 800m ほどまでにする。
pub fn park_reach(park: Park) -> u64 {
    u64::from(park.radius).saturating_mul(2).min(96)
}

/// 仕事中の住民が外回りに出る確率（%）。職場に着くか戻るたびに引く。職場の区画の種類と、車が職場に停めてあるか（`drives`）で違う。
/// 外回りの多い人ほど車で通うので、車のある人を多くする。
pub const fn call_percent(zone: ZoneKind, drives: bool) -> u32 {
    match (zone, drives) {
        (ZoneKind::Office | ZoneKind::Residential, true) => 80,
        (ZoneKind::Office | ZoneKind::Residential, false) => 25,
        (ZoneKind::Commercial | ZoneKind::Industrial, true) => 50,
        (ZoneKind::Commercial | ZoneKind::Industrial, false) => 10,
    }
}

/// 用のために選ぶ行き先。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Aim {
    /// 近くの店。
    NearShop,
    /// 広い範囲の店のどれか。車のない住民は近くの店にする。
    FarShop,
    /// 通院や役所などの用事のあるオフィス。
    Office,
    /// 近所の人の家。
    Neighbor,
    /// 歩いて行ける公園。
    Park,
    /// 仕事の相手のいる、ほかの職場。
    Client,
}

/// 用を済ませたあとに戻る所。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Base {
    /// 家から出た。
    Home,
    /// 職場から出た。`until` は勤めの終わる tick で、過ぎていれば職場に戻らずに家へ帰る。
    Work { until: Tick },
}

/// 用で出かける住民の行き先。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Errand {
    base: Base,
    /// 用の行き先に着いているなら、その場所。そこを出て移動しているあいだは、出てきた場所である。
    here: Option<Place>,
    /// 次に向かう行き先。戻るところなら `None`。
    next: Option<Place>,
}

impl StateHash for Errand {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&match self.base {
            Base::Home => None,
            Base::Work { until } => Some(until),
        });
        h.write(&self.here);
        h.write(&self.next);
    }
}

/// 用で出かける住民ごとの行き先。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Errands {
    by_citizen: BTreeMap<CitizenId, Errand>,
}

impl StateHash for Errands {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.by_citizen);
    }
}

impl Errands {
    /// 住民 `id` が次に向かう行き先。
    pub(super) fn next(&self, id: CitizenId) -> Option<Place> {
        self.by_citizen.get(&id)?.next
    }

    /// 住民 `id` の用が、家から出る外出か。
    pub(super) fn leaves_home(&self, id: CitizenId) -> bool {
        self.by_citizen
            .get(&id)
            .is_some_and(|e| e.base == Base::Home)
    }

    /// 住民 `id` がいる用の行き先。移動しているあいだは、出てきた行き先である。
    pub(super) fn here(&self, id: CitizenId) -> Option<Place> {
        self.by_citizen.get(&id)?.here
    }

    /// 住民 `id` が職場から出ているなら、勤めの終わる tick。
    pub(super) fn work_until(&self, id: CitizenId) -> Option<Tick> {
        match self.by_citizen.get(&id)?.base {
            Base::Work { until } => Some(until),
            Base::Home => None,
        }
    }

    /// 住民 `id` の用を消す。用があれば `true`。
    pub(super) fn forget(&mut self, id: CitizenId) -> bool {
        self.by_citizen.remove(&id).is_some()
    }
}

/// 店が開いている時刻か。
fn shops_open(at: Tick) -> bool {
    (SHOP_OPENS..SHOP_CLOSES).contains(&(at.0 % TICKS_PER_DAY))
}

/// 2 つのマスの距離の 2 乗。
fn dist_sq(a: TilePos, b: TilePos) -> i128 {
    let d = |p: i64, q: i64| i128::from(p.checked_sub(q).expect("距離があふれた"));
    let (x, y) = (d(a.x, b.x), d(a.y, b.y));
    x.checked_mul(x)
        .zip(y.checked_mul(y))
        .and_then(|(x, y)| x.checked_add(y))
        .expect("距離があふれた")
}

/// `shops` のうち `from` に近い [`SHOP_CANDIDATES`] 件から、近いほど選ばれやすく 1 件を選ぶ。
/// 近い順に [`SHOP_CANDIDATES`]、…、1 の重みを付ける。距離が同じなら建物の ID の小さいほうを近いとする。
fn pick_shop(
    shops: impl IntoIterator<Item = (BuildingId, TilePos)>,
    from: TilePos,
    r: &mut Pcg32,
) -> Option<BuildingId> {
    let mut near: Vec<(i128, BuildingId)> = Vec::with_capacity(SHOP_CANDIDATES + 1);
    for (id, at) in shops {
        let key = (dist_sq(from, at), id);
        let pos = near.partition_point(|k| *k < key);
        if pos < SHOP_CANDIDATES {
            near.insert(pos, key);
            near.truncate(SHOP_CANDIDATES);
        }
    }
    let n = u32::try_from(near.len()).expect("候補の数があふれた");
    if n == 0 {
        return None;
    }
    let total = n.checked_mul(n.checked_add(1)?)? / 2;
    let mut roll = r.below(total);
    for (rank, (_, id)) in (0_u32..).zip(&near) {
        let weight = n.checked_sub(rank)?;
        if roll < weight {
            return Some(*id);
        }
        roll = roll.checked_sub(weight)?;
    }
    None
}

/// `places` から同じ確率で 1 件を選ぶ。
fn pick_any(
    places: impl IntoIterator<Item = (BuildingId, TilePos)>,
    r: &mut Pcg32,
) -> Option<BuildingId> {
    let ids: Vec<BuildingId> = places.into_iter().map(|(id, _)| id).collect();
    let n = u32::try_from(ids.len()).expect("候補の数があふれた");
    let at = usize::try_from(r.below(n.max(1))).expect("候補の数があふれた");
    ids.get(at).copied()
}

impl World {
    /// 用で出かける住民と、向かう先か、いる所。戻る途中の住民は入らない。住民の ID の順に並ぶ。
    pub fn errands(&self) -> impl Iterator<Item = (CitizenId, Place)> + '_ {
        self.errands
            .by_citizen
            .iter()
            .filter_map(|(id, e)| Some((*id, e.next.or_else(|| self.errand_place(*id))?)))
    }

    /// いま公園にいる住民の数を、公園の角のマスごとに数えたもの。1 人もいない公園は載らない。
    pub fn park_visitors(&self) -> BTreeMap<TilePos, u64> {
        let mut out = BTreeMap::new();
        for id in self.errands.by_citizen.keys() {
            if let Some(Place::Park(at)) = self.errand_place(*id) {
                *out.entry(at).or_default() += 1;
            }
        }
        out
    }

    /// 住民 `id` が用の行き先に着いているなら、その場所。移動しているあいだは `None`。
    pub fn errand_place(&self, id: CitizenId) -> Option<Place> {
        let row = self.population.citizen(id)?;
        self.errands.here(id).filter(|_| row.trip.is_none())
    }

    /// 場所 `p` の正面のマス。
    fn place_front(&self, p: Place) -> Option<TilePos> {
        match p {
            Place::Building(b) => self.buildings.get(b).map(|b| b.front),
            Place::Park(c) => park_facility(&self.facilities, c).map(|f| f.front),
        }
    }

    /// 場所 `from` に住む人が歩いて行ける公園。道路につながっていない公園は入らない。
    fn parks_near(&self, from: Place) -> Option<impl Iterator<Item = TilePos> + '_> {
        let at = self.place_front(from)?;
        Some(self.facilities.iter().filter_map(move |f| {
            let reach = park_reach(f.kind.park()?);
            let far = f.front.x.abs_diff(at.x).max(f.front.y.abs_diff(at.y));
            (far <= reach && f.entrance.is_some()).then_some(f.area.min)
        }))
    }

    /// 場所 `from` の正面のマスから `reach` マスまでの範囲にある、区画の種類が `zone` の建物。`from` は入らない。
    fn places_near(
        &self,
        from: Place,
        zone: ZoneKind,
        reach: i64,
    ) -> Option<impl Iterator<Item = (BuildingId, TilePos)> + '_> {
        let at = self.place_front(from)?;
        let corner = |s: i64| {
            let x = at.x.checked_add(s.checked_mul(reach)?)?;
            let y = at.y.checked_add(s.checked_mul(reach)?)?;
            Some(TilePos::new(x, y))
        };
        let area = TileRect::from_corners(corner(-1)?, corner(1)?);
        Some(
            self.buildings
                .zone_in(zone, area)
                .filter(move |(id, _)| Some(*id) != from.building()),
        )
    }

    /// 場所 `from` のまわりの店から、近いほど選ばれやすく 1 件を選ぶ。
    fn near_shop(&self, from: Place, reaches: &[i64], r: &mut Pcg32) -> Option<BuildingId> {
        let at = self.place_front(from)?;
        reaches.iter().find_map(|reach| {
            let shops = self.places_near(from, ZoneKind::Commercial, *reach)?;
            pick_shop(shops, at, r)
        })
    }

    /// 場所 `from` から、用 `aim` の行き先を選ぶ。`far` なら車で行く遠さまで探す。
    fn pick_place(&self, from: Place, aim: Aim, far: bool, r: &mut Pcg32) -> Option<Place> {
        let [near, wide] = SHOP_SEARCH_TILES;
        let reach = if far { wide } else { near };
        match aim {
            Aim::NearShop => None,
            Aim::Park => {
                let parks: Vec<TilePos> = self.parks_near(from)?.collect();
                if !parks.is_empty() {
                    let n = u32::try_from(parks.len()).expect("公園の数があふれた");
                    let at = usize::try_from(r.below(n)).expect("公園の数があふれた");
                    return Some(Place::Park(parks[at]));
                }
                None
            }
            Aim::FarShop if !far => None,
            Aim::FarShop => pick_any(self.places_near(from, ZoneKind::Commercial, reach)?, r),
            Aim::Office => pick_any(self.places_near(from, ZoneKind::Office, reach)?, r),
            Aim::Neighbor => pick_any(self.places_near(from, ZoneKind::Residential, near)?, r),
            Aim::Client => {
                let zones = [ZoneKind::Commercial, ZoneKind::Industrial, ZoneKind::Office];
                let all = zones
                    .into_iter()
                    .filter_map(|z| self.places_near(from, z, reach))
                    .flatten();
                return pick_any(all, r).map(Place::Building);
            }
        }
        .or_else(|| self.near_shop(from, &SHOP_SEARCH_TILES, r))
        .map(Place::Building)
    }

    /// 住民 `row` の家。
    fn home_of(&self, row: &CitizenRow) -> Option<BuildingId> {
        self.population.home(row.household).flatten()
    }

    /// 世帯の車を持ち、その車が手もとにあるか。家にいる住民（`out` が `None`）なら世帯の枠に、出ている住民なら、
    /// 自分で停めた車がいまいる建物の近くにあるときである。
    fn has_car(&self, row: &CitizenRow, out: Option<(CitizenId, BuildingId)>) -> bool {
        self.owns_car(row.household)
            && match self.trips.household_car(row.household) {
                Some(HouseholdCar::Parked { lot, by: who }) => match out {
                    Some((id, at)) => {
                        who == id
                            && Some(lot) != self.own_lot(row.household)
                            && lot_near(lot, at, &self.buildings, &self.facilities)
                    }
                    None => Some(lot) == self.own_lot(row.household),
                },
                _ => false,
            }
    }

    fn errand_rng(&self, id: CitizenId) -> Pcg32 {
        rng(
            self.seed,
            RngPurpose::Errand,
            u64::from(id.index),
            self.tick,
        )
    }

    /// 住民 `id` が `at` に `base` を出て `to` へ向かう予定。行き先を覚える。
    fn set_out(&mut self, id: CitizenId, base: Base, to: Place, at: Tick) -> ScheduleState {
        self.errands.by_citizen.insert(
            id,
            Errand {
                base,
                here: None,
                next: Some(to),
            },
        );
        ScheduleState {
            next: Activity::Out,
            depart_at: Some(at),
        }
    }

    /// 行き先に着いた住民 `id` の次の予定。`planned` は通勤だけを見て立てた予定である。
    /// 用の行き先に着いたら、しばらくして次の用へ回るか、出てきた所へ戻る。家に着いたら用を終え、
    /// 仕事から帰った人はときどき夜の外出の、その日に仕事のない人はときどきもう一度の外出の予定にする。
    /// 職場に着いたら、ときどき外回りや昼食に出るか、帰りに店へ寄る予定にする。
    pub(super) fn plan_errand(
        &mut self,
        id: CitizenId,
        row: &CitizenRow,
        planned: ScheduleState,
    ) -> ScheduleState {
        match row.schedule.next {
            Activity::Out => self.plan_stay(id, row).unwrap_or(planned),
            Activity::Home => {
                let from_home = self.errands.leaves_home(id);
                if !self.errands.forget(id) {
                    return self.plan_evening_errand(id, row, planned);
                }
                self.return_stranded_car(id);
                if from_home {
                    self.plan_again(id, row, planned)
                } else {
                    planned
                }
            }
            Activity::Work | Activity::Resume => {
                if self.errands.forget(id) {
                    self.return_stranded_car(id);
                }
                self.plan_work_errand(id, row, planned)
            }
        }
    }

    /// 用の行き先に着いた住民 `id` が、そこを出る時刻と、次に向かう所を決める。用を覚えていなければ `None`。
    fn plan_stay(&mut self, id: CitizenId, row: &CitizenRow) -> Option<ScheduleState> {
        let e = *self.errands.by_citizen.get(&id)?;
        let place = e.next?;
        let mut r = self.errand_rng(id);
        let working = matches!(e.base, Base::Work { until } if self.tick < until);
        let stay = if working {
            CALL_STAY_MIN + u64::from(r.below(CALL_STAY_SPREAD))
        } else {
            STAY_MIN + u64::from(r.below(STAY_SPREAD))
        };
        let at = self.tick + stay;
        let drives = working
            && place
                .building()
                .is_some_and(|b| self.has_car(row, Some((id, b))));
        let (num, den) = if drives {
            NEXT_CALL_CHANCE
        } else {
            NEXT_CHANCE
        };
        let fits = match e.base {
            Base::Work { until } if working => at + OUT_BEFORE_LEAVING <= until,
            Base::Work { .. } => false,
            Base::Home => shops_open(at) && at.0 % TICKS_PER_DAY < EVENING_FROM,
        };
        let next = if r.chance(num, den) && fits && !super::people::daytime_only() {
            let aim = if working { Aim::Client } else { Aim::NearShop };
            // 自分の職場に当たったら、次へは回らずに戻る
            self.pick_place(place, aim, drives, &mut r)
                .filter(|to| to.building() != row.workplace)
        } else {
            None
        };
        let back = match e.base {
            Base::Work { until } if at < until => Activity::Resume,
            _ => Activity::Home,
        };
        self.errands.by_citizen.insert(
            id,
            Errand {
                here: Some(place),
                next,
                ..e
            },
        );
        Some(ScheduleState {
            next: if next.is_some() { Activity::Out } else { back },
            depart_at: Some(at),
        })
    }

    /// 職場に着いた住民 `id` の、仕事中の用か、帰りの買い物を決める。`planned` は勤めの終わりに家へ帰る予定である。
    fn plan_work_errand(
        &mut self,
        id: CitizenId,
        row: &CitizenRow,
        planned: ScheduleState,
    ) -> ScheduleState {
        let (Activity::Home, Some(until), Some(work)) =
            (planned.next, planned.depart_at, row.workplace)
        else {
            return planned;
        };
        let mut r = self.errand_rng(id);
        if !super::people::daytime_only()
            && let Some((to, at)) = self.pick_work_outing(id, row, (work, until), &mut r)
        {
            return self.set_out(id, Base::Work { until }, to, at);
        }
        let (num, den) = WORKER_SHOP_CHANCE;
        if !r.chance(num, den) || !shops_open(until) {
            return planned;
        }
        let shop = self
            .home_of(row)
            .and_then(|home| self.near_shop(home.into(), &SHOP_SEARCH_TILES, &mut r));
        match shop {
            Some(shop) => self.set_out(id, Base::Work { until }, shop.into(), until),
            None => planned,
        }
    }

    /// 仕事中の住民 `id` が職場 `work` から次に出る用の行き先と時刻。昼食と外回りのうち、早いほうにする。
    /// 勤めの終わる `until` の近くには出ない。
    fn pick_work_outing(
        &self,
        id: CitizenId,
        row: &CitizenRow,
        (work, until): (BuildingId, Tick),
        r: &mut Pcg32,
    ) -> Option<(Place, Tick)> {
        let now = self.tick;
        let day = Tick(now.0 - now.0 % TICKS_PER_DAY);
        let last = until.0.checked_sub(OUT_BEFORE_LEAVING)?;
        let (num, den) = LUNCH_CHANCE;
        let lunch = r.chance(num, den).then(|| {
            let at = day + LUNCH_FROM + u64::from(r.below(LUNCH_SPREAD));
            (at, true)
        });
        let drives = self.has_car(row, Some((id, work)));
        let percent = call_percent(self.buildings.get(work)?.zone.kind(), drives);
        let from = (day + CALLS.start).max(now + CALL_AFTER);
        let span = (day + CALLS.end).0.min(last).checked_sub(from.0);
        let call = r.chance(percent, 100).then_some(()).and(span).map(|span| {
            let span = u32::try_from(span.max(1)).expect("時間の幅があふれた");
            (from + u64::from(r.below(span)), false)
        });
        let (at, eats) = lunch
            .into_iter()
            .chain(call)
            .filter(|(at, _)| *at > now && at.0 <= last)
            .min()?;
        let to = if eats {
            self.near_shop(work.into(), &SHOP_SEARCH_TILES[..1], r)
                .map(Place::Building)
        } else {
            self.pick_place(work.into(), Aim::Client, drives, r)
        };
        Some((to?, at))
    }

    /// 仕事から家に着いた住民 `id` の夜の外出を決める。出かけるなら、店へ出る予定を返して店を覚える。
    /// `planned` は次に仕事へ出る予定で、仕事まで間がなければ出かけない。
    fn plan_evening_errand(
        &mut self,
        id: CitizenId,
        row: &CitizenRow,
        planned: ScheduleState,
    ) -> ScheduleState {
        let hour = self.tick.0 % TICKS_PER_DAY;
        if !(EVENING_FROM..EVENING_UNTIL).contains(&hour)
            || planned.next != Activity::Work
            || super::people::daytime_only()
        {
            return planned;
        }
        self.plan_from_home(id, row, planned, (EVENING_CHANCE, Aim::NearShop))
    }

    /// 用を済ませて家に着いた住民 `id` が、もう一度出かけるかを決める。昼のうちで、その日に仕事がないときだけ出かける。
    fn plan_again(
        &mut self,
        id: CitizenId,
        row: &CitizenRow,
        planned: ScheduleState,
    ) -> ScheduleState {
        let hour = self.tick.0 % TICKS_PER_DAY;
        if hour >= EVENING_FROM || self.works_today(planned) || super::people::daytime_only() {
            return planned;
        }
        let aim = Self::draw_aim(&mut self.errand_rng(id), row.age);
        self.plan_from_home(id, row, planned, (AGAIN_CHANCE, aim))
    }

    /// 家にいる住民 `id` が、確率 `chance` で、少し休んでから用 `aim` に出かける予定。出かけなければ `planned` のままにする。
    fn plan_from_home(
        &mut self,
        id: CitizenId,
        row: &CitizenRow,
        planned: ScheduleState,
        ((num, den), aim): ((u32, u32), Aim),
    ) -> ScheduleState {
        let mut r = self.errand_rng(id);
        if !r.chance(num, den) {
            return planned;
        }
        let at = self.tick + EVENING_REST_MIN + u64::from(r.below(EVENING_REST_SPREAD));
        let soon = planned
            .depart_at
            .is_some_and(|work| work < at + EVENING_BEFORE_WORK);
        if !shops_open(at) || soon {
            return planned;
        }
        let far = !SCHOOL_AGES.contains(&row.age) && self.has_car(row, None);
        let to = self
            .home_of(row)
            .and_then(|home| self.pick_place(home.into(), aim, far, &mut r));
        match to {
            Some(to) => self.set_out(id, Base::Home, to, at),
            None => planned,
        }
    }

    /// 次の予定 `s` が、今日のうちに仕事へ出るものか。
    fn works_today(&self, s: ScheduleState) -> bool {
        let day = |t: Tick| t.0 / TICKS_PER_DAY;
        s.next == Activity::Work && s.depart_at.is_some_and(|t| day(t) == day(self.tick))
    }

    /// その日に仕事のない、`age` 歳の住民の用を引く。学校に通う年の子どもは、公園と友だちの家が多い。
    fn draw_aim(r: &mut Pcg32, age: u8) -> Aim {
        let roll = r.below(100);
        if SCHOOL_AGES.contains(&age) {
            return match roll {
                0..50 => Aim::Park,
                50..75 => Aim::Neighbor,
                _ => Aim::NearShop,
            };
        }
        match roll {
            0..30 => Aim::NearShop,
            30..50 => Aim::FarShop,
            50..65 => Aim::Office,
            65..80 => Aim::Neighbor,
            _ => Aim::Park,
        }
    }

    /// 朝の [`PLAN_AT`] から [`PLAN_SPREAD`] のあいだ、添え字をその幅で割った余りがいまの tick に当たる住民のうち、
    /// 家にいて、今日は仕事のない住民の外出の予定を立てる。
    pub(super) fn plan_daytime_errands(&mut self) {
        let Some(offset) = (self.tick.0 % TICKS_PER_DAY).checked_sub(PLAN_AT) else {
            return;
        };
        if offset >= PLAN_SPREAD {
            return;
        }
        let day = Tick(self.tick.0 - self.tick.0 % TICKS_PER_DAY);
        let slots = &self.population.citizens.slots;
        let stride = usize::try_from(PLAN_SPREAD).expect("幅があふれた");
        let first = usize::try_from(offset).expect("添え字があふれた");
        let mut plans = Vec::new();
        for slot in (first..slots.len()).step_by(stride) {
            let Some((index, generation)) = slots.current(slot) else {
                continue;
            };
            let id = CitizenId { index, generation };
            let Some(row) = self.population.citizen(id) else {
                continue;
            };
            let free = row.schedule == ScheduleState::default()
                || row.schedule.next == Activity::Work && !self.works_today(row.schedule);
            if row.trip.is_some() || !free || row.age < *SCHOOL_AGES.start() {
                continue;
            }
            let mut r = self.errand_rng(id);
            let (num, den) = IDLE_CHANCE;
            if !r.chance(num, den) {
                continue;
            }
            let (from, spread) = if SCHOOL_AGES.contains(&row.age) {
                (AFTER_SCHOOL, AFTER_SCHOOL_SPREAD)
            } else {
                (IDLE_LEAVE_FROM, IDLE_LEAVE_SPREAD)
            };
            let at = day + from + u64::from(r.below(spread));
            let aim = Self::draw_aim(&mut r, row.age);
            let adult = !SCHOOL_AGES.contains(&row.age);
            let far = adult && self.has_car(&row, None);
            let to = self
                .home_of(&row)
                .and_then(|home| self.pick_place(home.into(), aim, far, &mut r));
            if let Some(to) = to {
                plans.push((id, to, at));
            }
        }
        for (id, to, at) in plans {
            let schedule = self.set_out(id, Base::Home, to, at);
            self.population.set_schedule(id, schedule);
        }
    }

    /// 消えた場所 `removed` を行き先にしていた住民の用をやめさせ、予定と合わなくなった用を消す。
    ///
    /// 消えた場所へ向かって移動している住民と、消えた場所にいる住民は、出てきた所（家か職場）に着いたものとする。
    /// 勤めが終わっていれば家とする。消えた場所へ出るのを待っている住民は、寄らずに戻る（職場から出る住民は
    /// 勤めの終わりに家へ帰り、家から出る住民は次の仕事へ出るのを待つか、家にいるままにする。ほかの行き先に
    /// いる住民は、同じ時刻に戻る）。消えた場所から移動しているだけの住民は、そのまま行かせる。
    /// 判定は住民の予定と移動の向かう先だけで決めるので、同じ tick に家や職場が消えて予定が立て直されていても食い違わない。
    pub(super) fn vacate_errands(&mut self, removed: &[Place]) {
        self.drop_stale_errands();
        let removed: BTreeSet<Place> = removed.iter().copied().collect();
        let gone = |p: Option<Place>| p.is_some_and(|p| removed.contains(&p));
        let lost: Vec<(CitizenId, Errand)> = self
            .errands
            .by_citizen
            .iter()
            .filter(|(_, e)| gone(e.here) || gone(e.next))
            .map(|(id, e)| (*id, *e))
            .collect();
        let mut arrived = Vec::new();
        for (id, e) in lost {
            let row = self.population.citizen(id).expect("用のある住民がいない");
            let moving = row.trip.is_some();
            let back = match e.base {
                Base::Work { until } if self.tick < until => Activity::Resume,
                _ => Activity::Home,
            };
            if moving && gone(e.next) || !moving && gone(e.here) {
                if let Some(t) = row.trip {
                    self.cancel_trip(t);
                    self.population.set_trip(id, None);
                }
                self.population.set_schedule(
                    id,
                    ScheduleState {
                        next: back,
                        depart_at: None,
                    },
                );
                arrived.push(id);
            } else if !moving && gone(e.next) {
                let schedule = match (e.here, e.base) {
                    (Some(_), _) => {
                        let at = row.schedule.depart_at;
                        self.errands
                            .by_citizen
                            .insert(id, Errand { next: None, ..e });
                        ScheduleState {
                            next: match e.base {
                                Base::Work { until } if at.is_some_and(|t| t < until) => {
                                    Activity::Resume
                                }
                                _ => Activity::Home,
                            },
                            depart_at: at,
                        }
                    }
                    (None, Base::Work { until }) => {
                        self.errands.forget(id);
                        ScheduleState {
                            next: Activity::Home,
                            depart_at: Some(until),
                        }
                    }
                    (None, Base::Home) => {
                        self.errands.forget(id);
                        match row.workplace {
                            Some(w) => ScheduleState {
                                next: Activity::Work,
                                depart_at: Some(self.next_leave_home(id, w)),
                            },
                            None => ScheduleState::default(),
                        }
                    }
                };
                self.population.set_schedule(id, schedule);
            }
        }
        for id in &arrived {
            self.return_stranded_car(*id);
        }
        self.switch_places(arrived);
    }

    /// 予定と合わなくなった用を消す。次の行き先のある用は、予定がそこへ向かうものであるときだけ残す。
    /// 戻るところの用は、次の行き先が家か職場で、帰りの出発を待っているか移動しているときだけ残す。
    pub(super) fn drop_stale_errands(&mut self) {
        let p = &self.population;
        self.errands.by_citizen.retain(|id, e| {
            p.citizen(*id)
                .is_some_and(|row| match (row.schedule.next, e.next) {
                    (Activity::Out, Some(_)) => true,
                    (Activity::Home | Activity::Resume, None) => {
                        row.schedule.depart_at.is_some() || row.trip.is_some()
                    }
                    _ => false,
                })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shops(n: u32) -> Vec<(BuildingId, TilePos)> {
        (0..n)
            .map(|i| {
                let id = BuildingId {
                    index: i,
                    generation: 0,
                };
                (id, TilePos::new(i64::from(i) * 10, 0))
            })
            .collect()
    }

    #[test]
    fn nearer_shops_are_picked_more_often() {
        let shops = shops(20);
        let mut count = [0_u32; 20];
        for k in 0..4_000 {
            let mut r = rng(1, RngPurpose::Errand, k, Tick(0));
            let id = pick_shop(shops.iter().copied(), TilePos::new(0, 0), &mut r).unwrap();
            count[id.index as usize] += 1;
        }
        assert!(
            count[SHOP_CANDIDATES..].iter().all(|c| *c == 0),
            "{count:?}"
        );
        assert!(count[0] > count[3] && count[3] > count[7], "{count:?}");
        assert!(count[7] > 0, "{count:?}");
    }

    #[test]
    fn no_shop_no_errand() {
        let mut r = rng(1, RngPurpose::Errand, 0, Tick(0));
        assert_eq!(pick_shop([], TilePos::new(0, 0), &mut r), None);
        let one = shops(1);
        assert_eq!(
            pick_shop(one.iter().copied(), TilePos::new(5, 5), &mut r),
            Some(one[0].0)
        );
    }
}

#[cfg(test)]
mod evening_tests {
    use super::*;
    use crate::command::ZoneKind;
    use crate::movement::LotId;
    use crate::world::CitizenPlace;
    use crate::world::people::tests::{city, run_days};

    const HOUR: u64 = TICKS_PER_DAY / 24;

    /// 仕事から帰った住民の一部が、家から店へ出かけて帰る。出るのは店が開いているあいだだけで、
    /// 出かける前は家にいると数え、次の仕事に間に合うように帰る。
    #[test]
    fn workers_go_out_in_the_evening_and_come_back() {
        let mut w = city(&[
            ZoneKind::Residential,
            ZoneKind::Commercial,
            ZoneKind::Industrial,
        ]);
        run_days(&mut w, 1);
        let going_out = |w: &World| -> Vec<CitizenId> {
            w.errands()
                .map(|(id, _)| id)
                .filter(|id| {
                    w.errands.leaves_home(*id)
                        && w.population.citizen(*id).unwrap().workplace.is_some()
                })
                .collect()
        };
        let mut seen = BTreeSet::new();
        while w.tick.0 < 2 * TICKS_PER_DAY + 4 * HOUR {
            w.step();
            for id in going_out(&w) {
                let row = w.population.citizen(id).unwrap();
                if let (Activity::Out, Some(at)) = (row.schedule.next, row.schedule.depart_at) {
                    assert!(shops_open(at), "店の閉まった {at:?} に出かける");
                }
                seen.insert(id);
            }
        }
        assert!(seen.len() > 5, "夜に出かける住民が少ない：{}", seen.len());
        assert!(going_out(&w).is_empty(), "朝の 4 時まで帰らない住民がいる");
        for id in seen {
            if let Some(row) = w.population.citizen(id)
                && row.workplace.is_some()
            {
                assert!(
                    row.schedule.depart_at.is_some() || row.trip.is_some(),
                    "出かけたあとの予定がない"
                );
            }
        }
    }

    /// 家、店、工場、オフィスのある街を 2 日回し、働く住民の休みと外出の落ち着いた 3 日目の始まりにする。
    fn town() -> World {
        let mut w = city(&[
            ZoneKind::Residential,
            ZoneKind::Commercial,
            ZoneKind::Office,
        ]);
        run_days(&mut w, 2);
        w
    }

    /// [`town`] の住宅の近くに、公園を 1 つ置いた街。
    fn park_town() -> (World, TilePos) {
        let mut w = town();
        let kind = crate::command::ServiceKind::SmallPark;
        let homes = w.buildings.iter();
        let home = homes.filter(|(_, b)| b.zone.kind() == ZoneKind::Residential);
        let home = home.map(|(_, b)| b.front).next().expect("住宅がない");
        let near = |d: i64| (-d..=d).flat_map(move |x| (-d..=d).map(move |y| (x, y)));
        let (at, rotation) = near(24)
            .map(|(x, y)| TilePos::new(home.x + x, home.y + y))
            .flat_map(|at| [0, 1, 2, 3].map(|rotation| (at, rotation)))
            .find(|(at, r)| w.check_service(kind, *at, *r).is_ok())
            .expect("公園を置く場所がない");
        let c = crate::command::Command::PlaceBuilding { kind, at, rotation };
        assert_eq!(w.apply(&c), crate::world::ApplyOutcome::Applied);
        let corner = w.facilities.last().unwrap().area.min;
        (w, corner)
    }

    /// 近くの住民が、歩いて公園へ行き、しばらくいて、歩いて帰る。
    #[test]
    fn neighbors_walk_to_the_park_and_back() {
        let (mut w, park) = park_town();
        let front = park_facility(&w.facilities, park).unwrap().front;
        let mut seen = BTreeSet::new();
        for _ in 0..TICKS_PER_DAY {
            w.step();
            for (id, e) in &w.errands.by_citizen {
                if e.next != Some(Place::Park(park)) && e.here != Some(Place::Park(park)) {
                    continue;
                }
                assert_eq!(e.base, Base::Home, "公園へは家から出る");
                let row = w.population.citizen(*id).unwrap();
                if let Some(t) = row.trip.and_then(|t| w.trips.get(t)) {
                    assert_eq!(t.mode(), crate::network::LaneMode::Sidewalk);
                }
                let home = w.buildings.get(w.home_of(&row).unwrap()).unwrap().front;
                if w.errand_place(*id) == Some(Place::Park(park)) && e.next.is_none() {
                    let far = home.x.abs_diff(front.x).max(home.y.abs_diff(front.y));
                    seen.insert((*id, far));
                }
            }
        }
        let small = crate::command::ServiceKind::SmallPark.park().unwrap();
        assert!(seen.len() > 5, "公園に来た住民 {}", seen.len());
        assert!(seen.iter().all(|(_, far)| *far <= park_reach(small)));
        assert!(w.check_refs().is_ok());
    }

    /// 公園の前の道路だけを取り壊しても、公園へ行く予定の人は、道のない公園に着いたことにならない。
    #[test]
    fn a_park_cut_off_from_the_road_gets_no_visitors() {
        let (mut w, park) = park_town();
        let waiting = |w: &World| w.errands().any(|(_, p)| p == Place::Park(park));
        while !waiting(&w) {
            w.step();
            assert!(w.tick.0 < 4 * TICKS_PER_DAY, "公園へ行く予定の人がいない");
        }
        let f = *park_facility(&w.facilities, park).unwrap();
        let road = |d: i64| {
            let (x, y) = f.toward_road;
            TilePos::new(f.front.x + x * d, f.front.y + y * d)
        };
        let area = TileRect::from_corners(road(1), road(2));
        let c = crate::command::Command::Bulldoze { area };
        assert_eq!(w.apply(&c), crate::world::ApplyOutcome::Applied);
        let left = park_facility(&w.facilities, park).expect("公園まで消えた");
        assert!(left.entrance.is_none(), "公園の前の道路が残っている");
        for _ in 0..TICKS_PER_DAY {
            assert!(!waiting(&w) && w.park_visitors().is_empty());
            w.step();
        }
    }

    /// 公園を取り壊すと、公園にいる人も向かう人も用をやめ、街の表は食い違わない。
    #[test]
    fn a_removed_park_sends_its_visitors_home() {
        let (mut w, park) = park_town();
        while w.park_visitors().is_empty() {
            w.step();
            assert!(w.tick.0 < 4 * TICKS_PER_DAY, "公園に誰も来ない");
        }
        let back = World::from_snapshot(&w.to_snapshot()).unwrap();
        assert_eq!(back.park_visitors(), w.park_visitors());
        let mut broken = w.clone();
        let at = broken.facilities.iter().position(|f| f.area.min == park);
        broken.facilities.remove(at.unwrap());
        assert!(broken.check_refs().is_err(), "ない公園への用");
        let area = TileRect::from_corners(park, park);
        let c = crate::command::Command::Bulldoze { area };
        assert_eq!(w.apply(&c), crate::world::ApplyOutcome::Applied);
        assert!(w.errands().all(|(_, p)| p.park().is_none()) && w.park_visitors().is_empty());
        assert_eq!(w.check_refs(), Ok(()));
        let back = World::from_snapshot(&w.to_snapshot()).unwrap();
        assert_eq!(back.state_hash(), w.state_hash());
    }

    /// 仕事中の住民が職場から用に出て、勤めの終わる前に職場へ戻る。戻った住民の帰りの時刻は、出る前と変わらない。
    /// 用のある住民の予定と行き先は、いつも食い違わない。
    #[test]
    fn workers_go_out_at_noon_and_return_to_work() {
        let mut w = town();
        let mut leaving: BTreeMap<CitizenId, Tick> = BTreeMap::new();
        let (mut returned, mut chained) = (0, 0);
        for _ in 0..TICKS_PER_DAY {
            let mut returning = Vec::new();
            for (id, e) in &w.errands.by_citizen {
                let row = w.population.citizen(*id).unwrap();
                if let Base::Work { until } = e.base {
                    leaving.insert(*id, until);
                    chained += u32::from(e.here.is_some() && e.next.is_some());
                }
                if row.schedule.next == Activity::Resume && row.trip.is_some() {
                    returning.push(*id);
                }
            }
            w.step();
            let kept = w.errands.clone();
            w.drop_stale_errands();
            assert_eq!(w.errands, kept, "予定と合わない用が残っている");
            for id in returning {
                let Some(row) = w.population.citizen(id) else {
                    continue;
                };
                let retired = row.workplace.is_none();
                if row.trip.is_some() || w.errands.next(id).is_some() || retired {
                    continue;
                }
                assert_eq!(row.schedule.next, Activity::Home, "職場に戻った住民の予定");
                let until = leaving[&id].max(w.tick);
                assert_eq!(row.schedule.depart_at, Some(until), "帰りの時刻が変わった");
                returned += 1;
            }
        }
        assert!(returned > 20, "職場へ戻った回数 {returned}");
        assert!(chained > 0, "続けて次の相手へ回る人がいない");
    }

    /// 休みの日の住民は仕事へ出ず、1 週間で決めた日数だけ休む。休む日は人によって違う。
    #[test]
    fn workers_take_days_off_in_turn() {
        use crate::world::people::{DAYS_OFF, WEEK_DAYS, day_off};
        let w = town();
        let mut resting = BTreeSet::new();
        for id in w.population.citizen_ids().take(200) {
            let days: Vec<u64> = (0..WEEK_DAYS)
                .filter(|d| day_off(w.seed, id, Tick(d * TICKS_PER_DAY)))
                .collect();
            assert_eq!(days.len() as u64, DAYS_OFF);
            resting.extend(days);
            let row = w.population.citizen(id).unwrap();
            if let (Activity::Work, Some(at)) = (row.schedule.next, row.schedule.depart_at) {
                assert!(!day_off(w.seed, id, at), "休みの日に仕事へ出る");
            }
        }
        assert_eq!(resting.len() as u64, WEEK_DAYS);
    }

    /// 学校に通う年の子どもは放課後にだけ出かけ、それより小さい子どもは出かけない。
    #[test]
    fn children_go_out_only_after_school() {
        let mut w = town();
        let mut seen = 0;
        for _ in 0..TICKS_PER_DAY {
            w.step();
            for id in w.errands.by_citizen.keys() {
                let row = w.population.citizen(*id).unwrap();
                assert!(row.age >= *SCHOOL_AGES.start(), "小さい子どもが出かける");
                if let (true, Activity::Out, Some(at)) = (
                    SCHOOL_AGES.contains(&row.age),
                    row.schedule.next,
                    row.schedule.depart_at,
                ) {
                    assert!(
                        at.0 % TICKS_PER_DAY >= AFTER_SCHOOL,
                        "学校のある時間に出かける"
                    );
                    seen += 1;
                }
            }
        }
        assert!(seen > 0, "出かける子どもがいない");
    }

    /// 用の行き先が消えたら、仕事中の住民は、向かっている人も着いている人も職場に戻ったものとし、
    /// 出るのを待っている人は勤めの終わりまで働く。
    #[test]
    fn workers_whose_destination_is_gone_go_back_to_work() {
        type Case = (&'static str, fn(&Errand, bool) -> bool);
        let cases: [Case; 4] = [
            ("出るのを待つ", |e, moving| {
                !moving && e.here.is_none()
            }),
            ("向かっている", |e, moving| moving && e.next.is_some()),
            ("着いている", |e, moving| {
                !moving && e.here.is_some() && e.next.is_none()
            }),
            ("次を待つ", |e, moving| {
                !moving && e.here.is_some() && e.next.is_some()
            }),
        ];
        for (name, wanted) in cases {
            let mut w = town();
            let (id, e, until) = loop {
                w.step();
                let found = w.errands.by_citizen.iter().find_map(|(id, e)| {
                    let Base::Work { until } = e.base else {
                        return None;
                    };
                    let moving = w.population.citizen(*id)?.trip.is_some();
                    (w.tick + 600 < until && wanted(e, moving)).then_some((*id, *e, until))
                });
                if let Some(found) = found {
                    break found;
                }
                assert!(w.tick.0 < 3 * TICKS_PER_DAY, "{name}住民がいない");
            };
            assert_eq!(w.check_refs(), Ok(()), "{name}");
            let gone = e.next.or(e.here).unwrap();
            let mut broken = w.clone();
            let errand = broken.errands.by_citizen.get_mut(&id).unwrap();
            *errand.next.as_mut().or(errand.here.as_mut()).unwrap() = Place::Building(BuildingId {
                index: u32::MAX,
                ..gone.building().unwrap()
            });
            assert!(broken.check_refs().is_err(), "{name}：ない建物への用");
            w.vacate_errands(&[gone]);
            let row = w.population.citizen(id).unwrap();
            assert!(row.trip.is_none(), "{name}");
            if e.here.is_some() && e.next.is_some() {
                assert_eq!(row.schedule.next, Activity::Resume, "{name}");
                continue;
            }
            // 職場に着いたとみなした住民は、また次の用に出ることがある。
            let at = row.schedule.depart_at.unwrap();
            assert!(at > w.tick && at <= until, "{name}");
            assert!(w.errands.here(id).is_none(), "{name}");
            assert!(w.population.citizen(id).unwrap().schedule.next != Activity::Work);
        }
    }

    /// 用から歩いて戻った住民の車が、家からも職場からも遠い所に残っていれば、世帯の枠に戻る。
    #[test]
    fn a_car_left_at_an_errand_goes_back_when_its_driver_does() {
        for next in [Activity::Resume, Activity::Home] {
            let mut w = town();
            let (id, h, lot) = w
                .population
                .citizen_ids()
                .find_map(|id| {
                    let row = w.population.citizen(id)?;
                    let (h, work) = (row.household, row.workplace?);
                    let home = w.home_of(&row)?;
                    let near = |lot, at| lot_near(lot, at, &w.buildings, &w.facilities);
                    let lot = w.buildings.iter().find_map(|(b, _)| {
                        let lot = LotId::Building(b);
                        let far = !near(lot, home) && !near(lot, work);
                        (far && w.buildings.parking_spaces(b) > 0).then_some(b)
                    })?;
                    let ready = row.trip.is_none() && w.owns_car(h) && w.own_lot(h).is_some();
                    ready.then_some((id, h, lot))
                })
                .expect("車を置き去りにできる住民がいない");
            w.trips.forget_car(h);
            w.trips.place_car(h, id, LotId::Building(lot));
            let until = w.tick + TICKS_PER_DAY;
            w.errands.by_citizen.insert(
                id,
                Errand {
                    base: Base::Work { until },
                    here: Some(lot.into()),
                    next: None,
                },
            );
            w.population.set_schedule(
                id,
                ScheduleState {
                    next,
                    depart_at: None,
                },
            );
            w.switch_places(vec![id]);
            let own = w.own_lot(h).unwrap();
            assert_eq!(
                w.trips.household_car(h),
                Some(HouseholdCar::Parked { lot: own, by: id }),
                "{next:?}"
            );
        }
    }

    /// 職場へ戻る途中で職をなくした住民は、着いたら用が消え、家にいることになる。
    #[test]
    fn losing_the_job_on_the_way_back_ends_the_errand() {
        let mut w = town();
        let id = loop {
            w.step();
            let back = w.errands.by_citizen.keys().copied().find(|id| {
                let row = w.population.citizen(*id).unwrap();
                row.schedule.next == Activity::Resume && row.trip.is_some()
            });
            if let Some(id) = back {
                break id;
            }
            assert!(w.tick.0 < 3 * TICKS_PER_DAY, "職場へ戻る住民がいない");
        };
        w.population.set_workplace(id, None);
        w.population.set_schedule(id, ScheduleState::default());
        while w.population.citizen(id).unwrap().trip.is_some() {
            w.step();
        }
        assert_eq!(w.errands.here(id), None);
        assert_eq!(w.citizen_place(id), Some(CitizenPlace::Home));
    }

    /// 区画の種類ごとの建物の索引は、建物が増えても減っても、保存から読み戻しても、全部の建物から選び出したものと同じである。
    #[test]
    fn the_shop_index_matches_the_buildings() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Commercial]);
        let check = |w: &World, at: TilePos| {
            for reach in SHOP_SEARCH_TILES {
                let area = TileRect::from_corners(
                    TilePos::new(at.x - reach, at.y - reach),
                    TilePos::new(at.x + reach, at.y + reach),
                );
                let mut shops: Vec<_> = w.buildings.zone_in(ZoneKind::Commercial, area).collect();
                shops.sort_unstable();
                let mut all: Vec<_> = w
                    .buildings
                    .fronts_in(area)
                    .map(|id| (id, w.buildings.get(id).unwrap()))
                    .filter(|(_, b)| b.zone.kind() == ZoneKind::Commercial)
                    .map(|(id, b)| (id, b.front))
                    .collect();
                all.sort_unstable();
                assert_eq!(shops, all);
            }
        };
        run_days(&mut w, 1);
        let fronts: Vec<_> = w.buildings.iter().map(|(_, b)| b.front).collect();
        let shops: Vec<_> = w.buildings.iter().map(|(id, _)| id).step_by(3).collect();
        fronts.iter().for_each(|at| check(&w, *at));
        let loaded = World::from_snapshot(&w.to_snapshot()).unwrap();
        assert_eq!(loaded.buildings, w.buildings);
        for id in shops {
            w.buildings.remove(id);
        }
        fronts.iter().for_each(|at| check(&w, *at));
    }

    /// 夜の外出を待っているあいだに店が消えたら、家にいるまま、次の仕事へ出る予定に戻る。
    #[test]
    fn a_lost_shop_sends_waiting_workers_back_to_the_next_shift() {
        let mut w = city(&[
            ZoneKind::Residential,
            ZoneKind::Commercial,
            ZoneKind::Industrial,
        ]);
        run_days(&mut w, 1);
        let waiting = |w: &World| {
            w.errands().find(|(id, _)| {
                let row = w.population.citizen(*id).unwrap();
                w.errands.leaves_home(*id)
                    && row.workplace.is_some()
                    && row.trip.is_none()
                    && row.schedule.next == Activity::Out
            })
        };
        let (id, shop) = loop {
            w.step();
            if let Some(found) = waiting(&w) {
                break found;
            }
            assert!(w.tick.0 < 3 * TICKS_PER_DAY, "夜に出かける住民がいない");
        };
        w.vacate_errands(&[shop]);
        let row = w.population.citizen(id).unwrap();
        assert_eq!(row.schedule.next, Activity::Work);
        assert!(row.schedule.depart_at.is_some_and(|t| t > w.tick));
        assert!(w.errands.next(id).is_none());
    }
}

#[cfg(all(test, feature = "parallel"))]
mod thread_tests {
    use crate::citizens::Activity;
    use crate::clock::TICKS_PER_DAY;
    use crate::command::ZoneKind;
    use crate::world::people::tests::{city, run_days};

    /// 2 日目の正午まで回した街の状態ハッシュと、店へ向かう移動の延べの数。
    fn noon(threads: usize) -> (u64, usize) {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| {
            let zones = [
                ZoneKind::Residential,
                ZoneKind::Commercial,
                ZoneKind::Industrial,
            ];
            let mut w = city(&zones);
            run_days(&mut w, 1);
            let mut shopping = 0;
            while w.tick().0 < TICKS_PER_DAY + TICKS_PER_DAY / 2 {
                w.step();
                let trips = w.trips();
                shopping += trips
                    .iter()
                    .filter(|(id, _)| trips.commuter(*id).is_some_and(|c| c.to == Activity::Out))
                    .count();
            }
            (w.state_hash(), shopping)
        })
    }

    #[test]
    fn errands_do_not_depend_on_the_thread_count() {
        let (one, shopping) = noon(1);
        assert!(shopping > 0, "昼に誰も店へ向かわない");
        assert_eq!(noon(4).0, one);
        assert_eq!(noon(8).0, one);
    }
}
