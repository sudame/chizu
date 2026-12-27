//! 区画の上に建つ建物の表。
//!
//! 建物は区画の上に、需要に応じて自然に建ち、時間がたつと段階が上がる。建つ・育つ処理は
//! `world::growth` にある。ここには表と、大きさと段階から決まる値だけを置く。

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::command::{Density, Zone, ZoneKind};
use crate::happiness::REFERENCE_TAX_PERMILLE;
use crate::id::{BuildingId, Slots};
use crate::network::LinkId;
use crate::public_service::PublicLevels;
use crate::service::Supply;
use crate::state_hash::{StateHash, StateHasher};
use crate::tile::{TilePos, TileRect};
use crate::units::{LaneOffset, Tick};

mod parking;

pub use parking::{
    APARTMENT_HOME_LOTS, HOUSE_GAP_MM, LANE_FRONTAGE, LANE_MIN_DEPTH, LANE_WIDTH_MM, LanePlan,
    NO_HOME_LOT_ONE_IN, ParkingCut, ParkingLayout, SLOT_DEPTH_MM, SLOT_WIDTH_MM, SLOTS_PER_TILE,
};

/// 建物の段階の上限。
pub const MAX_LEVEL: u8 = 5;

/// 住宅が段階 2〜5 に上がるのに要る、住む人の幸福度の平均。並びは段階の順である。
///
/// 段階 2 は、世帯が出ていき始める境目（`world::people::LEAVE_BELOW`）と同じで、ふつうの家なら越える。
/// 上の段階ほど、騒音や汚染を避けた場所、短い通勤、職、街が大きくなってからは公共サービスが要る。
pub const LEVEL_HAPPINESS: [u8; MAX_LEVEL as usize - 1] = [52, 64, 68, 72];

/// 区画に建つ建物の、間口と奥行きの上限（マス）。
pub const MAX_LOT_SIDE: u64 = 4;

/// 斜めの道路に面して建つ建物の 1 辺の上限（マス）。斜めの道路沿いには正方形の小さな建物を
/// 階段状に並べる。2 マスまでにすると、2×2 と 1×1 が交互に並んで隙間なく埋まる。
pub const DIAGONAL_LOT_SIDE: u64 = 2;

/// 建物の敷地の形。建物が建つときに決め、あとから変えない。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LotForm {
    /// 通りに面した 1 つの棟。
    #[default]
    Street,
    /// 行き止まりの私道の脇に、世帯ごとの一軒家を並べた敷地。効くのは [`Building::lane_plan`] の条件を
    /// 満たすあいだ（段階 1〜2）だけである。
    Lane,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Building {
    pub zone: Zone,
    /// 建物が占めるマス。
    pub area: TileRect,
    /// 道路に面したマスの 1 つ。
    pub front: TilePos,
    /// `front` から道路へ向かう向き。縦か横なら、1 歩先が縦か横の道路のマスである。
    /// 斜め `(dx, dy)` なら、`(dx, 0)` と `(0, dy)` の 1 歩先がどちらも同じ斜めの区間のマスで、
    /// 敷地は `(-dx, -dy)` の側へ延びる。
    pub toward_road: (i64, i64),
    /// 出入口。面した道路の、建物の側の歩道のリンク。道路が分かれて ID が変わると付け直す。
    pub entrance: LinkId,
    /// 出入口の、`entrance` の始まりからの距離。`front` に最も近い歩道の上の点である。
    pub entrance_at: LaneOffset,
    /// 1 から `MAX_LEVEL` まで。
    pub level: u8,
    /// いまの段階になった tick。
    pub leveled_at: Tick,
    /// 電気と水道が届いているか。供給の判定のたびに書き換える。
    pub supply: Supply,
    /// 公共サービスの届き方の質。住民のいない住宅と、住宅でない建物は 0 である。
    pub public: PublicLevels,
    /// 敷地の形。
    pub form: LotForm,
}

impl Building {
    /// 占めるマスの数。
    pub fn tile_count(&self) -> u64 {
        let w = self.area.max.x.abs_diff(self.area.min.x) + 1;
        let h = self.area.max.y.abs_diff(self.area.min.y) + 1;
        w * h
    }

    /// 住める世帯の数の上限。4 マスあたり段階ぶんの世帯で、端数は切り上げる。住宅でなければ 0 である。
    pub fn households(&self) -> u64 {
        match self.zone.kind() {
            ZoneKind::Residential => (self.tile_count() * u64::from(self.level)).div_ceil(4),
            _ => 0,
        }
    }

    /// 次の段階に上がるのに要る、住む人の幸福度の平均。住宅でないか、上がりきっていれば `None` である。
    pub fn next_level_happiness(&self) -> Option<u8> {
        (self.zone.kind() == ZoneKind::Residential && self.level < self.zone.max_level())
            .then(|| LEVEL_HAPPINESS[usize::from(self.level) - 1])
    }

    /// 職場の数の上限。住宅なら 0 である。
    pub fn workplaces(&self) -> u64 {
        let per_four_tiles = match self.zone.kind() {
            ZoneKind::Residential => return 0,
            ZoneKind::Commercial => 2,
            ZoneKind::Industrial => 3,
            ZoneKind::Office => 4,
        };
        (self.tile_count() * per_four_tiles * u64::from(self.level)).div_ceil(4)
    }

    /// 税率 `tax_permille` のもとで実際に働き手を雇える職場の数。基準の税率までは [`Building::workplaces`] のままで、
    /// それより高いと [`jobs_kept_permille`] の割合まで減る。
    ///
    /// 端数は、建物の出入口のマスから決まる値で切り上げるか切り捨てるかを決める。職場の少ない建物が
    /// 四捨五入で同じ向きにそろってずれないよう、街全体の合計が式に近くなる。同じ建物には同じ値を返す。
    pub fn workplaces_at(&self, tax_permille: u16) -> u64 {
        let scaled = self.workplaces() * jobs_kept_permille(tax_permille);
        let (whole, rest) = (scaled / 1_000, scaled % 1_000);
        whole + u64::from(rest > self.rounding_threshold())
    }

    /// `0..1000` の値で、建物ごとに決まる。出入口のマスの座標を混ぜて作る。
    fn rounding_threshold(&self) -> u64 {
        let x = self.front.x as u64;
        let y = self.front.y as u64;
        let h = x.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ y.wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        let h = (h ^ (h >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        (h >> 32) % 1_000
    }

    /// 駐車場の台数。平面と建物の中の駐車場の台数の和である（[`Building::parking_layout`]）。`seed` は街の種である。
    pub fn parking_spaces(&self, seed: u64) -> u64 {
        self.parking_layout(seed).total()
    }
}

impl StateHash for Building {
    // 公共サービスの届き方は、サービスを求める街でだけ `World` がまとめて書く。
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&(self.zone as u8));
        h.write(&self.area.min.x);
        h.write(&self.area.min.y);
        h.write(&self.area.max.x);
        h.write(&self.area.max.y);
        h.write(&self.front.x);
        h.write(&self.front.y);
        h.write(&self.toward_road);
        h.write(&self.entrance.segment);
        h.write(&(self.entrance.dir as u8));
        h.write(&(self.entrance.mode as u8));
        h.write(&self.entrance_at);
        h.write(&self.level);
        h.write(&self.leveled_at);
        h.write(&self.supply);
        h.write(&(self.form as u8));
    }
}

/// 区画の種類ごとの建物の索引の、升の 1 辺のマス数。
const ZONE_CELL: i64 = 32;

/// 1 つの種類の区画の建物と `front` を、升ごとに ID の順に並べた索引。
type ZoneCells = BTreeMap<(i64, i64), Vec<(BuildingId, TilePos)>>;

/// マス `t` のある、区画の種類ごとの建物の索引の升。(y, x) の順である。
fn zone_cell(t: TilePos) -> (i64, i64) {
    (t.y.div_euclid(ZONE_CELL), t.x.div_euclid(ZONE_CELL))
}

/// 建物の表。行は ID の添え字の順に並ぶ。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Buildings {
    slots: Slots,
    rows: Vec<Option<Building>>,
    /// `front` の (y, x) で引く索引。行から作り直せるので状態ハッシュには入れない。
    by_front: BTreeSet<(i64, i64, BuildingId)>,
    /// 区画の種類ごとに、建物の `front` を [`ZONE_CELL`] マス四方の升ごとに分けた索引。外出の行き先は何万回も選ぶので、
    /// `by_front` から種類の合うものをより分けない。行から作り直せるので、状態ハッシュにも書き出しにも入れない。
    #[serde(skip)]
    by_zone: [ZoneCells; ZoneKind::ALL.len()],
    /// 街の種。建物の駐車場の台数（[`Building::parking_layout`]）を求めるのに使う。`World` の種を写したもので、
    /// 状態ハッシュにも書き出しにも入れない。読み戻したときは `World` が写し直す。
    #[serde(skip)]
    seed: u64,
}

/// 数えるのをスレッドに分けるときの、1 つの仕事の行の数。分けるたびに建物の数だけの並びを作って足し合わせるので、
/// 小さくしすぎない。単体テストでは、小さな街でも分けて回るように小さくする。
#[cfg(feature = "parallel")]
const TALLY_CHUNK: usize = if cfg!(test) { 16 } else { 16_384 };

/// 建物ごとの数。建物の添え字で引ける並びで持つ。住民や世帯を何万回も数えるときに、`BTreeMap` の代わりに使う。
#[derive(Clone, Debug)]
pub struct BuildingCounts<'a> {
    buildings: &'a Buildings,
    counts: Vec<u64>,
}

impl<'a> BuildingCounts<'a> {
    /// `buildings` のどの建物も 0 から数え始める。
    pub fn new(buildings: &'a Buildings) -> Self {
        BuildingCounts {
            buildings,
            counts: vec![0; buildings.slots.len()],
        }
    }

    /// 行 `0..len` が指す建物 `of` を数える。行が多ければスレッドに分ける。整数の和なので、分け方で結果は変わらない。
    pub(crate) fn tally(
        buildings: &'a Buildings,
        len: usize,
        of: impl Fn(usize) -> Option<BuildingId> + Sync,
    ) -> Self {
        let count = |mut out: Self, row: usize| {
            if let Some(id) = of(row) {
                out.add(id);
            }
            out
        };
        #[cfg(feature = "parallel")]
        if len > TALLY_CHUNK {
            use rayon::prelude::*;
            return (0..len)
                .into_par_iter()
                .with_min_len(TALLY_CHUNK)
                .fold(|| BuildingCounts::new(buildings), count)
                .reduce_with(Self::plus)
                .expect("行がない");
        }
        (0..len).fold(BuildingCounts::new(buildings), count)
    }

    /// 建物 `id` に 1 を足す。消えた建物は数えない。
    pub fn add(&mut self, id: BuildingId) {
        if self.buildings.slots.contains(id.index, id.generation) {
            self.counts[id.slot()] += 1;
        }
    }

    /// 同じ街の建物の数を足し合わせる。
    pub(crate) fn plus(mut self, other: Self) -> Self {
        for (a, b) in self.counts.iter_mut().zip(other.counts) {
            *a += b;
        }
        self
    }

    /// 建物 `id` の数。消えた建物は 0 である。
    pub fn get(&self, id: BuildingId) -> u64 {
        if self.buildings.slots.contains(id.index, id.generation) {
            self.counts[id.slot()]
        } else {
            0
        }
    }

    /// 建物の添え字ごとの数だけを取り出す。
    pub(crate) fn into_slots(self) -> Vec<u64> {
        self.counts
    }
}

impl Buildings {
    /// 種 `seed` の街の、空の表。
    pub(crate) fn with_seed(seed: u64) -> Buildings {
        Buildings {
            seed,
            ..Buildings::default()
        }
    }

    /// 街の種。
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// 街の種を写し直す。書き出しから読み戻したあとに使う。
    pub(crate) fn set_seed(&mut self, seed: u64) {
        self.seed = seed;
    }

    /// 建物 `id` の駐車場の台数。建物がなければ 0 である。
    pub fn parking_spaces(&self, id: BuildingId) -> u64 {
        self.get(id).map_or(0, |b| b.parking_spaces(self.seed))
    }

    /// `front` が `area` の中にある建物を、`front` の (y, x) の順に返す。
    pub fn fronts_in(&self, area: TileRect) -> impl Iterator<Item = BuildingId> + '_ {
        let (lo, hi) = (
            BuildingId {
                index: 0,
                generation: 0,
            },
            BuildingId {
                index: u32::MAX,
                generation: u16::MAX,
            },
        );
        (area.min.y..=area.max.y).flat_map(move |y| {
            self.by_front
                .range((y, area.min.x, lo)..=(y, area.max.x, hi))
                .map(|k| k.2)
        })
    }

    /// `front` が `area` の中にある、区画の種類が `zone` の建物と、その `front`。順番は決まっていない。
    pub fn zone_in(
        &self,
        zone: ZoneKind,
        area: TileRect,
    ) -> impl Iterator<Item = (BuildingId, TilePos)> + '_ {
        let (lo, hi) = (zone_cell(area.min), zone_cell(area.max));
        let cells = &self.by_zone[zone.index()];
        (lo.0..=hi.0)
            .flat_map(move |y| cells.range((y, lo.1)..=(y, hi.1)))
            .flat_map(|(_, list)| list.iter().copied())
            .filter(move |(_, t)| {
                (area.min.x..=area.max.x).contains(&t.x) && (area.min.y..=area.max.y).contains(&t.y)
            })
    }

    /// 区画の種類ごとの建物の索引を、行から作り直す。書き出しから読み戻したあとに使う。
    pub(crate) fn restore_zones(&mut self) {
        let mut zones: [ZoneCells; ZoneKind::ALL.len()] = Default::default();
        for (id, b) in self.iter() {
            zones[b.zone.kind().index()]
                .entry(zone_cell(b.front))
                .or_default()
                .push((id, b.front));
        }
        self.by_zone = zones;
    }

    pub fn get(&self, id: BuildingId) -> Option<&Building> {
        if !self.slots.contains(id.index, id.generation) {
            return None;
        }
        self.rows[id.slot()].as_ref()
    }

    pub(crate) fn get_mut(&mut self, id: BuildingId) -> Option<&mut Building> {
        if !self.slots.contains(id.index, id.generation) {
            return None;
        }
        self.rows[id.slot()].as_mut()
    }

    /// 行の数。消した建物の行も含む。
    pub(crate) fn slots(&self) -> usize {
        self.rows.len()
    }

    /// 建物の ID の添え字ごとの、公共サービスの届き方を書き込む。
    pub(crate) fn set_public(&mut self, levels: &[PublicLevels]) {
        for (row, level) in self.rows.iter_mut().zip(levels) {
            if let Some(b) = row {
                b.public = *level;
            }
        }
    }

    /// 建物を ID の順に返す。
    pub fn iter(&self) -> impl Iterator<Item = (BuildingId, &Building)> {
        self.rows.iter().enumerate().filter_map(|(slot, row)| {
            let (index, generation) = self.slots.current(slot)?;
            row.as_ref().map(|b| (BuildingId { index, generation }, b))
        })
    }

    pub fn len(&self) -> usize {
        self.slots.live_count()
    }

    /// 読み戻した表の行と索引が食い違っていないか。
    pub(crate) fn is_consistent(&self) -> bool {
        self.slots.is_consistent()
            && self.rows.len() == self.slots.len()
            && self
                .rows
                .iter()
                .enumerate()
                .all(|(slot, row)| row.is_some() == self.slots.is_live(slot))
            && self.by_front.len() == self.len()
            && self
                .iter()
                .all(|(id, b)| self.by_front.contains(&(b.front.y, b.front.x, id)))
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn insert(&mut self, b: Building) -> BuildingId {
        let ((index, generation), fresh) = self.slots.alloc();
        self.by_front
            .insert((b.front.y, b.front.x, BuildingId { index, generation }));
        let list = self.by_zone[b.zone.kind().index()]
            .entry(zone_cell(b.front))
            .or_default();
        // 読み戻して作り直した索引と同じ、ID の順に保つ。
        let id = BuildingId { index, generation };
        let at = list.partition_point(|(i, _)| *i < id);
        list.insert(at, (id, b.front));
        if fresh {
            self.rows.push(Some(b));
        } else {
            self.rows[index as usize] = Some(b);
        }
        BuildingId { index, generation }
    }

    pub(crate) fn remove(&mut self, id: BuildingId) -> Option<Building> {
        if !self.slots.release(id.index, id.generation) {
            return None;
        }
        let b = self.rows[id.slot()].take()?;
        self.by_front.remove(&(b.front.y, b.front.x, id));
        let cell = zone_cell(b.front);
        let cells = &mut self.by_zone[b.zone.kind().index()];
        if let Some(list) = cells.get_mut(&cell) {
            list.retain(|(i, _)| *i != id);
            if list.is_empty() {
                cells.remove(&cell);
            }
        }
        Some(b)
    }

    /// 区画の種類ごとの、世帯の数と職場の数の合計。
    pub fn capacity(&self) -> ZoneTotals {
        let mut t = ZoneTotals::default();
        for (_, b) in self.iter() {
            t.households += b.households();
            t.workplaces[b.zone.kind().index()] += b.workplaces();
        }
        t
    }

    /// 区画の種類ごとの、税率のもとで雇える職場の数の合計。添え字は [`ZoneKind::index`]。
    pub fn job_slots(&self, tax_permille: [u16; 4]) -> [u64; 4] {
        let mut slots = [0; 4];
        for (_, b) in self.iter() {
            slots[b.zone.kind().index()] += b.workplaces_at(tax_permille[b.zone.kind().index()]);
        }
        slots
    }
}

impl StateHash for Buildings {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.slots);
        h.write(&self.rows);
    }
}

/// 世帯の数と、区画の種類ごとの職場の数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ZoneTotals {
    pub households: u64,
    /// 添え字は [`ZoneKind::index`]。住宅の欄は 0 のままである。
    pub workplaces: [u64; 4],
}

/// 街の外から住みたい人が来る、いつもある需要。空き家が埋まっていれば、街はこの需要で育ち続ける。
pub const BASE_RESIDENTIAL_DEMAND: i64 = 30;

/// 住宅の需要に幸福度を効かせる強さ。平均の幸福度と中立の値との差をこの数で割って足す。
const HAPPINESS_DEMAND_DIVISOR: i64 = 4;

/// 住宅の需要のうち、幸福度から来る分。平均の幸福度が中立より高ければ正、低ければ負である。
pub fn happiness_pull(happiness: u8) -> i64 {
    let neutral = i64::from(crate::happiness::total(
        crate::citizens::HappinessParts::NEUTRAL,
    ));
    crate::round::div_floor(i64::from(happiness) - neutral, HAPPINESS_DEMAND_DIVISOR)
}

/// 雇える職場の割合の下がり方を決める値（‰）。基準を超えた分がこれと等しいとき、割合は半分になる。
/// 高い税率では企業が人を雇えなくなり、職のない住民が増えて、幸福度と税収が下がる。
const JOBS_HALF_TAX_PERMILLE: u64 = 140;

/// 住宅の需要に、税率の基準との差を効かせる強さ。基準より 2‰ 高いごとに 1 引き、2‰ 低いごとに 1 足す。
/// これより強いと、[`BASE_RESIDENTIAL_DEMAND`] を十数 % で打ち消し、高めの税率で始めた街に人が来なくなる。
const TAX_DEMAND_DIVISOR: i64 = 2;

/// 税率 `tax_permille` のもとで、職場のうち雇える割合（‰）。基準までは 1000 で、それより高いと
/// `1000 × K² / (K² + 基準を超えた分²)`（K は [`JOBS_HALF_TAX_PERMILLE`]）に従って、なだらかに 0 へ近づく。
/// 2 乗にするのは、基準を少し超えただけでは雇える数がほとんど減らず、上げるほど急に減るようにするためである。
/// 数 % の上げでは収入が増え、上げすぎると職を失う人の分の税が消えて、かえって減る。
pub fn jobs_kept_permille(tax_permille: u16) -> u64 {
    let over = u64::from(tax_permille).saturating_sub(REFERENCE_TAX_PERMILLE as u64);
    let half = JOBS_HALF_TAX_PERMILLE * JOBS_HALF_TAX_PERMILLE;
    1_000 * half / (half + over * over)
}

/// 税率 `tax_permille` のもとで、企業が置きたがる職場の数の割合（‰）。基準で 1000 で、基準より 1‰ 低いごとに
/// 1‰ 増え、高いごとに 1‰ 減る。税率を少し動かしただけでも、その区画の需要がすぐに動く。
///
/// 雇える割合（[`jobs_kept_permille`]）は掛けない。建った職場はそちらでも減るので、掛けると税が 2 重に効き、
/// 高めの税率で始めた街では、職が足りないまま育たなくなる。
fn jobs_wanted_permille(tax_permille: u16) -> u64 {
    1_000 + REFERENCE_TAX_PERMILLE as u64 - u64::from(tax_permille)
}

/// 住宅の需要のうち、住宅の税率から来る分。基準より高ければ負、低ければ正である。
pub fn residential_tax_pull(tax_permille: u16) -> i64 {
    crate::round::div_floor(
        REFERENCE_TAX_PERMILLE - i64::from(tax_permille),
        TAX_DEMAND_DIVISOR,
    )
}

/// 働き手がいないうちから、工業が建ち始めるための需要。
const BASE_INDUSTRIAL_DEMAND: i64 = 10;

/// 商業の職場 1 つが、何人ぶんの住民の買い物をまかなうか。
const CITIZENS_PER_SHOP_JOB: u64 = 4;

/// 商業を除く働き口のうち、工業の割合（‰）。残りがオフィスになる。
const INDUSTRIAL_SHARE_PERMILLE: u64 = 600;

/// 学校がまったく足りない街で、オフィスに回る働き手（‰）。学校が足りている街（400‰）の 4 分の 1 である。
/// 0 にしないのは、学校を建てる前のオフィスが急に無駄にならないようにするためである。
const UNSCHOOLED_OFFICE_PERMILLE: u64 = 100;

/// 学校の足り方（[`CityStats::schooled`]）が `schooled` の街で、工業に回る働き手の割合（‰）。
fn industrial_share(schooled: u8) -> u64 {
    let (least, most) = (
        UNSCHOOLED_OFFICE_PERMILLE,
        1_000 - INDUSTRIAL_SHARE_PERMILLE,
    );
    1_000 - least - (most - least) * u64::from(schooled) / 100
}

/// 工業とオフィスの割合を決まった割合へ寄せる分の、働き手に対する割合（分母）。
const REBALANCE_DIVISOR: u64 = 20;

/// 割合を寄せる分の下限と上限。上限は画面の需要の棒が端まで届く値である。大きな街でも、片方を塗った直後に
/// 需要が跳ねず、偏りは街が育つあいだに少しずつ直る。
const REBALANCE_RANGE: (u64, u64) = (10, 100);

/// 工業とオフィスの需要の、働き手から来る分（税を引く前）と、税から来る分。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WorkerDemand {
    workers: i64,
    tax: i64,
}

/// 工業とオフィスに要る職場の数を、働き手から来る分と税から来る分に分けて返す。
///
/// 目標は、働き手 `workers` を決まった割合で分け、それぞれの税の分を引いた数である。いまの職場との差を、
/// 足りない職場（多すぎれば負）を割合で分けた分と、2 つの間の偏りを直す分とに分ける。偏りを直す分は
/// [`REBALANCE_RANGE`] で抑えるので、偏った街で片方を塗った直後にも値が跳ねない。税率の違いから来る偏りは
/// 抑えない。片方の税だけを上げたときに、減った分がもう片方へ回らないようにするためである。
///
/// 片方だけが塗られていれば、塗った区画が働き手をすべて受ける。塗っていないほうには、塗ったときに出る需要と
/// 同じ値を出す。塗る前から要ることが分かる。
fn industry_and_office_demand(s: &CityStats, workers: u64) -> [WorkerDemand; 2] {
    let n = |v: u64| i64::try_from(v).expect("街の数があふれた");
    let zones = [ZoneKind::Industrial, ZoneKind::Office];
    let per_mille = zones.map(|z| n(jobs_wanted_permille(s.tax_permille[z.index()])));
    // 工業には、働き手がいないうちから建ち始めるための分があり、税はそれにも掛かる。
    let base = [BASE_INDUSTRIAL_DEMAND, 0];
    let tax = |z: usize, raw: i64| (base[z] + raw) * per_mille[z] / 1_000 - base[z] - raw;
    let existing = zones.map(|z| n(s.workplaces[z.index()]));
    let limit = n((workers / REBALANCE_DIVISOR).clamp(REBALANCE_RANGE.0, REBALANCE_RANGE.1));
    // 学校の足り方が schooled のときの、税の分と、足りない職場を分けたもの。
    let split = |schooled: u8| {
        let part = |v: i64| crate::round::div_floor(v * n(industrial_share(schooled)), 1_000);
        let wanted = [part(n(workers)), n(workers) - part(n(workers))];
        let taxes = [tax(0, wanted[0]), tax(1, wanted[1])];
        let gap = [0, 1].map(|z| wanted[z] + taxes[z] - existing[z]);
        let missing = gap[0] + gap[1];
        // 偏り。正なら工業へ、負ならオフィスへ寄せる。
        let from_tax = taxes[0] - part(taxes[0] + taxes[1]);
        let shift =
            (gap[0] - part(missing)).clamp(from_tax.min(0) - limit, from_tax.max(0) + limit);
        let demand = [part(missing) + shift, missing - part(missing) - shift];
        (taxes, demand, missing)
    };
    let (taxes, mut demand, missing) = split(s.schooled);
    if s.schooled < 100 {
        // 学校が足りないために余ったオフィスの分まで工業を建てると、働き手より職場が多くなり、空いた職場に
        // 引かれて人が増える。足りない職場の分だけを工業に回し、余った分は街が育つあいだに薄まるのを待つ。
        // オフィスも、職場が余った街で工業が余りをかぶる分だけ、学校が足りる街より多く要ることがないようにする。
        let full = split(100).1;
        demand[0] = demand[0].min(full[0].max(missing));
        demand[1] = demand[1].min(full[1]);
    }

    [0, 1].map(|z| {
        if s.zoned[zones[z].index()] && !s.zoned[zones[1 - z].index()] {
            // オフィスだけの街でも、学校が足りなければ、勤められる働き手の分しか職場は要らない。
            let schooled = 1_000 - industrial_share(s.schooled);
            let workers = match zones[z] {
                ZoneKind::Office => n(workers * schooled / (1_000 - INDUSTRIAL_SHARE_PERMILLE)),
                _ => n(workers),
            };
            return WorkerDemand {
                workers,
                tax: tax(z, workers),
            };
        }
        // 職場が多すぎて要る数が 0 に近ければ、税で増える分もそこまでにして、働き手の分を負にしない。
        let needed = (existing[z] + demand[z]).max(0);
        let tax = taxes[z].min(needed);
        WorkerDemand {
            workers: needed - tax,
            tax,
        }
    })
}

/// 需要の式に使う、街の人口と働き口の数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CityStats {
    pub citizens: u64,
    pub households: u64,
    /// 働く年齢の住民の数。
    pub working_age: u64,
    /// 職場のある住民の数。
    pub employed: u64,
    /// 家のある世帯のうち、子どものいる世帯の数。
    pub families: u64,
    /// 住宅に住める世帯の数の合計。
    pub homes: u64,
    /// `homes` のうち、低密度の住宅の分。
    pub low_homes: u64,
    /// 区画の種類ごとの職場の数。添え字は [`ZoneKind::index`]。
    pub workplaces: [u64; 4],
    /// 区画の種類ごとの、税率のもとで雇える職場の数。税率が基準以下なら `workplaces` と同じである。
    pub job_slots: [u64; 4],
    /// 区画の種類ごとの税率（‰）。
    pub tax_permille: [u16; 4],
    /// 区画の種類ごとの、埋まっている職場の数。
    pub filled: [u64; 4],
    /// 区画の種類ごとの、塗られていて建てる空きがあるか、建物があるか。
    pub zoned: [bool; 4],
    /// 家のある住民の幸福度（[`crate::happiness::total`]）の平均。家のある住民がいなければ中立の値である。
    pub happiness: u8,
    /// 学校の足り方（0〜100）。街が求める教育が、家のある住民にどれだけ届いているかの平均である。
    /// 学校を求めない小さい街では 100 になる。
    pub schooled: u8,
}

impl Default for CityStats {
    fn default() -> CityStats {
        CityStats {
            citizens: 0,
            households: 0,
            working_age: 0,
            employed: 0,
            families: 0,
            homes: 0,
            low_homes: 0,
            workplaces: [0; 4],
            job_slots: [0; 4],
            tax_permille: [REFERENCE_TAX_PERMILLE as u16; 4],
            filled: [0; 4],
            zoned: [false; 4],
            happiness: 0,
            schooled: 100,
        }
    }
}

/// 建物 `b` に住める世帯の数。低密度の住宅でなければ 0 である。
fn low_households(b: &Building) -> u64 {
    u64::from(b.zone.density() == Density::Low) * b.households()
}

/// 子どものいる世帯の割合と、低密度の家の割合の差が 100% のときに、低密度と高密度の需要に付ける差の半分。
const HOUSE_SHIFT: i64 = 80;

/// 低密度と高密度の住宅の需要に付ける差。正なら低密度の、負なら高密度の家が足りない。
///
/// 子どものいる世帯の割合だけ、低密度の家があれば釣り合う。家がその割合より少なければ正に、多ければ負になる。
/// 割合で決めるので、街の大きさによらない。
pub fn house_shift(s: &CityStats) -> i64 {
    if s.homes == 0 || s.households == 0 {
        return 0;
    }
    let n = |v: u64| i64::try_from(v).expect("世帯の数があふれた");
    let (homes, households) = (n(s.homes), n(s.households));
    HOUSE_SHIFT * n(s.families) / households - HOUSE_SHIFT * n(s.low_homes) / homes
}

/// 塗る区画の種類ごとの需要。住宅は、街全体の住宅の需要を [`house_shift`] で低密度と高密度に分ける。
///
/// 足りないほうには差を足し、もう一方からは引く。引くのは街全体の需要の半分までにする。片方しか塗らない街でも、
/// 街全体の需要が正のあいだは育つようにするためである。
pub fn zone_demand(s: &CityStats, zone: Zone) -> i64 {
    let whole = demand(s)[zone.kind().index()];
    let shift = match zone {
        Zone::ResidentialLow => house_shift(s),
        Zone::Residential => -house_shift(s),
        Zone::Commercial | Zone::Industrial | Zone::Office => 0,
    };
    whole + shift.max(-whole.max(0) / 2)
}

impl CityStats {
    /// 建物を 1 つ除いたときの値。
    pub fn without(mut self, b: &Building) -> CityStats {
        let i = b.zone.kind().index();
        self.homes -= b.households();
        self.low_homes -= low_households(b);
        self.workplaces[i] -= b.workplaces();
        self.job_slots[i] -= b.workplaces_at(self.tax_permille[i]);
        self
    }

    /// 建物を 1 つ足したときの値。
    pub fn with(mut self, b: &Building) -> CityStats {
        let i = b.zone.kind().index();
        self.homes += b.households();
        self.low_homes += low_households(b);
        self.workplaces[i] += b.workplaces();
        self.job_slots[i] += b.workplaces_at(self.tax_permille[i]);
        self
    }
}

/// 区画の種類ごとの需要。正なら建物が建つ。添え字は [`ZoneKind::index`]。
///
/// 手本のゲームにならい、次のように決める。どれも差の式なので、街が釣り合えば 0 のまわりに収まる。
/// - 住宅：いつもある需要に、働き口の空きと幸福度の分（[`happiness_pull`]）、税率の分
///   （[`residential_tax_pull`]）を足し、空き家の 2 倍と、職のない住民の 1/4 を引く。税で減った職場の分は、
///   人数でなく割合で引く（[`jobless_drag`]）。
/// - 商業：住民の数の 1/[`CITIZENS_PER_SHOP_JOB`] が買い物に要る職場で、いまの商業の職場との差。
/// - 商業・工業・オフィスは、必要な職場の数に税率の分（[`jobs_wanted_permille`]）をかける。
/// - 工業とオフィス：働く年齢の住民のうち、商業で働かない人に要る職場を 2 つの間で分けたもの
///   （[`industry_and_office_demand`]）と、いまの職場との差。商業が塗られていなければ、買い物の職場の分も
///   工業とオフィスに回す。
pub fn demand(s: &CityStats) -> [i64; 4] {
    demand_factors(s).totals()
}

/// 需要を足し引きする要因の種類。値は画面との受け渡しに使うので、並びを変えない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DemandFactorKind {
    /// 働き手がいないうちからある需要（住宅と工業）。
    Base = 0,
    /// 住宅：働き口の空き。
    VacantJobs = 1,
    /// 住宅：幸福度。
    Happiness = 2,
    /// 税率。住宅では税率そのもの、職場の区画では要る職場が増減する分である。
    Tax = 3,
    /// 住宅：空き家（2 倍で引く）。
    VacantHomes = 4,
    /// 住宅：職のない住民（1/4 を引く。税で減った職場の分は、割合で引く）。
    Jobless = 5,
    /// 商業：住民の買い物に要る職場。
    Shoppers = 6,
    /// 工業とオフィス：商業で働かない働き手に要る職場。
    Workers = 7,
    /// 商業・工業・オフィス：いまある職場（引く）。
    Existing = 8,
    /// オフィス：学校が足りないために、オフィスに勤められない働き手（引く）。
    Schooling = 9,
}

impl DemandFactorKind {
    /// すべての種類。番号の順に並ぶ。
    pub const ALL: [DemandFactorKind; 10] = [
        DemandFactorKind::Base,
        DemandFactorKind::VacantJobs,
        DemandFactorKind::Happiness,
        DemandFactorKind::Tax,
        DemandFactorKind::VacantHomes,
        DemandFactorKind::Jobless,
        DemandFactorKind::Shoppers,
        DemandFactorKind::Workers,
        DemandFactorKind::Existing,
        DemandFactorKind::Schooling,
    ];

    /// observe に出す名前。
    pub fn name(self) -> &'static str {
        match self {
            DemandFactorKind::Base => "base",
            DemandFactorKind::VacantJobs => "vacantJobs",
            DemandFactorKind::Happiness => "happiness",
            DemandFactorKind::Tax => "tax",
            DemandFactorKind::VacantHomes => "vacantHomes",
            DemandFactorKind::Jobless => "jobless",
            DemandFactorKind::Shoppers => "shoppers",
            DemandFactorKind::Workers => "workers",
            DemandFactorKind::Existing => "existing",
            DemandFactorKind::Schooling => "schooling",
        }
    }
}

/// 需要への寄与 1 つ。`value` が需要の値に足される。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DemandFactor {
    pub kind: DemandFactorKind,
    pub value: i64,
}

/// 区画の種類ごとの、需要の内訳。確保をしない固定長の並びで持つ（育ちの判定が建物ごとに [`demand`] を呼ぶため）。
/// 並びは種類ごとに決まっていて、値は 0 でも省かない。値の合計が [`demand`] である。
/// 読み取り用で、状態には入れない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DemandBreakdown {
    pub residential: [DemandFactor; 6],
    pub commercial: [DemandFactor; 3],
    pub industrial: [DemandFactor; 4],
    pub office: [DemandFactor; 4],
}

impl DemandBreakdown {
    /// 区画の種類（添え字は [`ZoneKind::index`]）の要因の並び。
    pub fn zone(&self, index: usize) -> &[DemandFactor] {
        match index {
            0 => &self.residential,
            1 => &self.commercial,
            2 => &self.industrial,
            3 => &self.office,
            _ => &[],
        }
    }

    /// 区画の種類ごとの寄与の合計。[`demand`] と同じ値である。
    pub fn totals(&self) -> [i64; 4] {
        let sum = |f: &[DemandFactor]| f.iter().map(|f| f.value).sum();
        [
            sum(&self.residential),
            sum(&self.commercial),
            sum(&self.industrial),
            sum(&self.office),
        ]
    }
}

/// 税で職が減った住民の割合を、住宅の需要に効かせる強さ。割合の 2 乗にこの値を掛けて引く。
/// 2 乗にするのは、基準を少し超えただけではほとんど効かず、上げるほど急に効くようにするためである。
/// 職場の税率だけが高いとき、20% でいつもある需要（[`BASE_RESIDENTIAL_DEMAND`]）の 3 分の 2 を打ち消す。
const TAX_JOBLESS_WEIGHT: u64 = 120;

/// 職のない住民が、住宅の需要から引く値。`unwanted` は、税で企業が置きたがらない職場の数である。
///
/// 職場が足りないために職のない住民は、その 1/4 を引く。税で減った職場の分は、働く年齢の住民に対する割合で引く。
/// こちらは街の大きさに比例して増えるのに、いつもある需要は増えないので、人数のまま引くと、税率ごとに人口の
/// 上限ができてしまうためである。
fn jobless_drag(s: &CityStats, unwanted: u64) -> u64 {
    let sum = |v: &[u64; 4]| v.iter().sum::<u64>();
    let closed = sum(&s.workplaces).saturating_sub(sum(&s.job_slots));
    let jobless = s.working_age.saturating_sub(s.employed);
    let by_tax = jobless.min(closed + unwanted);
    let all = s.working_age.max(1);
    (jobless - by_tax) / 4 + TAX_JOBLESS_WEIGHT * by_tax * by_tax / (all * all)
}

/// 需要の内訳を求める。
pub fn demand_factors(s: &CityStats) -> DemandBreakdown {
    use DemandFactorKind as K;
    let n = |v: u64| i64::try_from(v).expect("街の数があふれた");
    let zoned = |z: ZoneKind| s.zoned[z.index()];
    let jobs: u64 = s.job_slots.iter().sum();
    let filled: u64 = s.filled.iter().sum();
    let vacant_jobs = n(jobs.saturating_sub(filled));
    // 税率が高い区画は、必要な職場の数が減り、低い区画は増える。
    let shop_wanted = jobs_wanted_permille(s.tax_permille[ZoneKind::Commercial.index()]);
    let vacant_homes = n(s.homes.saturating_sub(s.households));
    let shop_jobs = s.citizens / CITIZENS_PER_SHOP_JOB;
    let shop_workers = if zoned(ZoneKind::Commercial) {
        shop_jobs
    } else {
        0
    };
    let other_jobs = s.working_age.saturating_sub(shop_workers);
    let [industry, office] = industry_and_office_demand(s, other_jobs);
    // 学校が足りていれば、オフィスに回っていた働き手の分との差。
    let schooled = CityStats {
        schooled: 100,
        ..*s
    };
    let [_, office_if_schooled] = industry_and_office_demand(&schooled, other_jobs);
    let shop_tax = n(shop_jobs * shop_wanted / 1_000) - n(shop_jobs);
    // 税で企業が置きたがらない職場。塗っていない区画の分は、塗った区画が受けるので数えない。
    let unwanted: u64 = [
        (ZoneKind::Commercial, shop_tax),
        (ZoneKind::Industrial, industry.tax),
        (ZoneKind::Office, office.tax),
    ]
    .into_iter()
    .filter(|(z, tax)| zoned(*z) && *tax < 0)
    .map(|(_, tax)| tax.unsigned_abs())
    .sum();
    let jobless = jobless_drag(s, unwanted);
    let w = |z: ZoneKind| n(s.workplaces[z.index()]);
    let f = |kind, value| DemandFactor { kind, value };
    DemandBreakdown {
        residential: [
            f(K::Base, BASE_RESIDENTIAL_DEMAND),
            f(K::VacantJobs, vacant_jobs),
            f(K::Happiness, happiness_pull(s.happiness)),
            f(
                K::Tax,
                residential_tax_pull(s.tax_permille[ZoneKind::Residential.index()]),
            ),
            f(K::VacantHomes, -2 * vacant_homes),
            f(K::Jobless, -n(jobless)),
        ],
        commercial: [
            f(K::Shoppers, n(shop_jobs)),
            f(K::Tax, shop_tax),
            f(K::Existing, -w(ZoneKind::Commercial)),
        ],
        industrial: [
            f(K::Base, BASE_INDUSTRIAL_DEMAND),
            f(K::Workers, industry.workers),
            f(K::Tax, industry.tax),
            f(K::Existing, -w(ZoneKind::Industrial)),
        ],
        office: [
            f(K::Workers, office_if_schooled.workers),
            f(
                K::Schooling,
                office.workers + office.tax - office_if_schooled.workers - office_if_schooled.tax,
            ),
            f(K::Tax, office_if_schooled.tax),
            f(K::Existing, -w(ZoneKind::Office)),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::Supply;
    use crate::tile::{TilePos, TileRect};
    use crate::units::Tick;

    fn stats(zoned: [bool; 4]) -> CityStats {
        CityStats {
            citizens: 1_000,
            working_age: 600,
            zoned,
            happiness: 50,
            ..CityStats::default()
        }
    }

    /// 職場が 1〜2 の小さな建物ばかりの街でも、雇える数の合計は式どおりに減る。
    #[test]
    fn rounding_keeps_the_total_close_to_the_formula() {
        use crate::network::{Dir, LaneMode, LinkId, SegmentId};
        use crate::units::LaneOffset;
        let shop = |x: i64, y: i64, tiles: i64| Building {
            zone: Zone::Commercial,
            area: TileRect::from_corners(TilePos::new(x, y), TilePos::new(x + tiles - 1, y)),
            front: TilePos::new(x, y),
            toward_road: (0, -1),
            entrance: LinkId {
                segment: SegmentId {
                    index: 0,
                    generation: 0,
                },
                dir: Dir::Forward,
                mode: LaneMode::Sidewalk,
            },
            entrance_at: LaneOffset(0),
            level: 1,
            leveled_at: Tick(0),
            supply: Supply::default(),
            public: Default::default(),
            form: crate::building::LotForm::Street,
        };
        // 職場が 1 つの建物（1 マス）と 2 つの建物（4 マス）を並べる。
        let shops: Vec<Building> = (0..400)
            .map(|i| shop(i * 3, 10 + i % 7, if i % 2 == 0 { 1 } else { 4 }))
            .collect();
        let nominal: u64 = shops.iter().map(Building::workplaces).sum();
        assert_eq!(nominal, 600);
        for tax in [100, 105, 130, 150, 186, 250, 300] {
            let slots: u64 = shops.iter().map(|b| b.workplaces_at(tax)).sum();
            let expected = nominal * jobs_kept_permille(tax) / 1_000;
            assert!(
                slots.abs_diff(expected) * 10 <= nominal,
                "{tax}‰：{slots} と {expected}"
            );
        }
        // 足し引きが合う。
        let stats = CityStats {
            tax_permille: [150; 4],
            ..CityStats::default()
        };
        let with: CityStats = shops.iter().fold(stats, |s, b| s.with(b));
        assert_eq!(
            with.job_slots[ZoneKind::Commercial.index()],
            shops.iter().map(|b| b.workplaces_at(150)).sum::<u64>()
        );
        let without = shops.iter().fold(with, |s, b| s.without(b));
        assert_eq!(without.job_slots, [0; 4]);
    }

    /// 子どものいる世帯の割合だけ低密度の家があれば、2 つの住宅の需要は同じになる。割合で決め、街の大きさによらない。
    /// 足りているほうも、街全体の需要が正なら正のまま残る。
    #[test]
    fn homes_demand_follows_the_share_of_families() {
        let of = |low_homes: u64, scale: u64, vacant: u64| {
            let s = CityStats {
                households: 100 * scale - vacant,
                families: 40 * scale,
                homes: 100 * scale,
                low_homes: low_homes * scale,
                happiness: 60,
                ..CityStats::default()
            };
            let whole = demand(&s)[ZoneKind::Residential.index()];
            let split = [Zone::ResidentialLow, Zone::Residential].map(|z| zone_demand(&s, z));
            (whole, split.map(|d| d - whole))
        };
        for scale in [1, 100] {
            let (whole, even) = of(40, scale, 0);
            assert!(whole > 0);
            assert_eq!(even, [0, 0]);
            assert_eq!(of(0, scale, 0).1, [32, -(whole / 2).min(32)]);
            assert_eq!(of(100, scale, 0).1, [-(whole / 2).min(48), 48]);
        }
        // 街全体の需要が負なら、足りないほうにだけ差を足す。
        let (whole, split) = of(0, 100, 1_000);
        assert!(whole < 0);
        assert!(split[0] > 0 && split[1] == 0, "{split:?}");
        assert_eq!(house_shift(&CityStats::default()), 0);
    }

    #[test]
    fn a_high_tax_cuts_jobs_and_demand() {
        assert_eq!(jobs_kept_permille(0), 1_000);
        assert_eq!(jobs_kept_permille(100), 1_000);
        assert_eq!(jobs_kept_permille(150), 886);
        assert_eq!(jobs_kept_permille(190), 707);
        // 税率が上がるほど減るが、どこにも崖はない。
        let kept: Vec<u64> = (100..=300).map(jobs_kept_permille).collect();
        assert!(kept.windows(2).all(|p| p[0] >= p[1] && p[0] - p[1] <= 12));
        assert!(kept[200] > 200);
        assert_eq!(residential_tax_pull(100), 0);
        assert_eq!(residential_tax_pull(150), -25);
        assert_eq!(residential_tax_pull(80), 10);
        let mut taxed = stats([true; 4]);
        taxed.tax_permille = [150; 4];
        let base = demand(&stats([true; 4]));
        let high = demand(&taxed);
        // 住宅は税率の分だけ下がり、税で企業が置きたがらない職場の分（33）は職のない人数から除く。
        // 職場は、必要な数が 95% に減る。
        assert_eq!(high[0], base[0] - 25 + 33 / 4);
        assert_eq!(jobs_wanted_permille(150), 950);
        assert_eq!(high[1..], [237, 209, 133]);
        // 基準より低い税率では、雇える割合は変わらず、どの区画の需要も増える。
        taxed.tax_permille = [50; 4];
        let low = demand(&taxed);
        assert!(low.iter().zip(base).all(|(l, b)| *l > b), "{low:?}");
        // 1% 動かすごとの変わり方は、基準の上でも下でもなだらかである。
        let wanted: Vec<u64> = (0..=300).map(jobs_wanted_permille).collect();
        assert!(wanted.windows(2).all(|p| p[0] >= p[1] && p[0] - p[1] == 1));
    }

    /// 税で職が減って釣り合った街では、街がどれだけ大きくなっても、住宅の需要が税のせいで負にならない。
    /// 職場が足りないために職がないときは、同じ税率でも需要が下がる。
    #[test]
    fn a_higher_tax_does_not_cap_the_population() {
        for tax in [110, 120, 130, 150] {
            for citizens in [1_000, 10_000, 100_000] {
                let working_age = citizens * 65 / 100;
                let mut s = CityStats {
                    citizens,
                    working_age,
                    tax_permille: [tax; 4],
                    zoned: [true; 4],
                    happiness: 62,
                    ..CityStats::default()
                };
                let wanted = demand(&s);
                for z in 1..4 {
                    s.workplaces[z] = wanted[z] as u64;
                    s.job_slots[z] = s.workplaces[z] * jobs_kept_permille(tax) / 1_000;
                }
                s.employed = s.job_slots.iter().sum::<u64>().min(working_age);
                s.filled = s.job_slots;
                assert!(demand(&s)[0] > 0, "{tax}‰、{citizens} 人：{s:?}");
                let short = CityStats {
                    workplaces: [0; 4],
                    job_slots: [0; 4],
                    filled: [0; 4],
                    employed: 0,
                    ..s
                };
                assert!(demand(&short)[0] < 0, "{tax}‰、{citizens} 人：{short:?}");
            }
        }
    }

    /// 職場の税率だけを上げても、職のない住民の割合が増えるほど住宅の需要は下がる。
    #[test]
    fn taxing_only_the_workplaces_slows_the_homes() {
        let residential = |tax: u16| {
            let mut s = stats([true; 4]);
            s.tax_permille = [100, tax, tax, tax];
            let wanted = demand(&s);
            for z in 1..4 {
                s.workplaces[z] = wanted[z] as u64;
                s.job_slots[z] = s.workplaces[z] * jobs_kept_permille(tax) / 1_000;
            }
            s.employed = s.job_slots.iter().sum::<u64>().min(s.working_age);
            s.filled = [0, s.employed, 0, 0];
            demand(&s)[0]
        };
        let demands = [130, 150, 200, 250, 300].map(residential);
        assert!(demands.is_sorted_by(|a, b| a > b), "{demands:?}");
        assert!(demands[1] > 15 && demands[4] < 0, "{demands:?}");
    }

    fn factor(f: &[DemandFactor], kind: DemandFactorKind) -> i64 {
        f.iter().find(|f| f.kind == kind).expect("要因がない").value
    }

    /// 要因に分けずに、街の数から直に求めた需要。工業とオフィスは、片方だけが塗られていればその需要を、
    /// そうでなければ 2 つの合計を工業の所に入れ、オフィスの所を 0 にする。
    fn demand_without_factors(s: &CityStats) -> [i64; 4] {
        let n = |v: u64| i64::try_from(v).unwrap();
        let zoned = |z: ZoneKind| s.zoned[z.index()];
        let jobs: u64 = s.job_slots.iter().sum();
        let filled: u64 = s.filled.iter().sum();
        let vacant_jobs = n(jobs.saturating_sub(filled));
        let kept = |z: ZoneKind| jobs_wanted_permille(s.tax_permille[z.index()]);
        let scaled = |v: u64, z: ZoneKind| n(v * kept(z) / 1_000);
        let vacant_homes = n(s.homes.saturating_sub(s.households));
        let shop_jobs = s.citizens / CITIZENS_PER_SHOP_JOB;
        let shop_workers = if zoned(ZoneKind::Commercial) {
            shop_jobs
        } else {
            0
        };
        let other_jobs = s.working_age.saturating_sub(shop_workers);
        let (i, o) = (ZoneKind::Industrial, ZoneKind::Office);
        let split = other_jobs * INDUSTRIAL_SHARE_PERMILLE / 1_000;
        let base = BASE_INDUSTRIAL_DEMAND as u64;
        let own = |z: ZoneKind, jobs: u64| scaled(jobs, z) - n(s.workplaces[z.index()]);
        let [industry, office] = match (zoned(i), zoned(o)) {
            (true, false) => [own(i, base + other_jobs), 0],
            (false, true) => [0, own(o, other_jobs)],
            _ => [own(i, base + split) + own(o, other_jobs - split), 0],
        };
        let w = |z: ZoneKind| n(s.workplaces[z.index()]);
        // 税で雇えない職場と、塗った区画で税のために要らなくなった職場の分は、割合で引く。
        let cut = |z: ZoneKind, jobs: u64| (n(jobs) - scaled(jobs, z)).max(0);
        let mut by_tax = (n(s.workplaces.iter().sum()) - n(jobs)).max(0);
        if zoned(ZoneKind::Commercial) {
            by_tax += cut(ZoneKind::Commercial, shop_jobs);
        }
        by_tax += match (zoned(i), zoned(o)) {
            (true, false) => cut(i, base + other_jobs),
            (false, true) => cut(o, other_jobs),
            (true, true) => cut(i, base + split) + cut(o, other_jobs - split),
            (false, false) => 0,
        };
        let jobless = (n(s.working_age) - n(s.employed)).max(0);
        let by_tax = by_tax.min(jobless);
        let all = n(s.working_age).max(1);
        let jobless_drag = (jobless - by_tax) / 4 + 120 * by_tax * by_tax / (all * all);
        [
            BASE_RESIDENTIAL_DEMAND
                + vacant_jobs
                + happiness_pull(s.happiness)
                + residential_tax_pull(s.tax_permille[ZoneKind::Residential.index()])
                - 2 * vacant_homes
                - jobless_drag,
            scaled(shop_jobs, ZoneKind::Commercial) - w(ZoneKind::Commercial),
            industry,
            office,
        ]
    }

    /// 乱数で作った街で、`demand` と内訳の合計が、要因に分けずに求めた値と同じになる。種類ごとの並びは変わらない。
    #[test]
    fn demand_is_the_sum_of_the_factors() {
        use DemandFactorKind as K;
        let kinds = |f: &[DemandFactor]| f.iter().map(|f| f.kind).collect::<Vec<_>>();
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = |m: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % m
        };
        for _ in 0..5_000 {
            let slots = [0, next(5_000), next(5_000), next(5_000)];
            let s = CityStats {
                citizens: next(40_000),
                households: next(10_000),
                working_age: next(30_000),
                employed: next(30_000),
                families: 0,
                low_homes: 0,
                homes: next(12_000),
                workplaces: [0, next(6_000), next(6_000), next(6_000)],
                job_slots: slots,
                tax_permille: std::array::from_fn(|_| next(301) as u16),
                filled: [0, next(5_000), next(5_000), next(5_000)],
                zoned: std::array::from_fn(|_| next(2) == 0),
                happiness: next(101) as u8,
                schooled: 100,
            };
            let before = demand_without_factors(&s);
            let now = demand(&s);
            assert_eq!(now[..2], before[..2], "{s:?}");
            match (s.zoned[2], s.zoned[3]) {
                (true, false) => assert_eq!(now[2], before[2], "{s:?}"),
                (false, true) => assert_eq!(now[3], before[3], "{s:?}"),
                // 職場が要らなくなっても 0 より下には減らないので、多すぎる区画があれば合計は大きくなる。
                _ => {
                    let floor = [2, 3].map(|z| -i64::try_from(s.workplaces[z]).unwrap());
                    let floored = now[2] <= floor[0] + BASE_INDUSTRIAL_DEMAND || now[3] <= floor[1];
                    let sum = now[2] + now[3];
                    assert!(sum == before[2] || floored && sum > before[2], "{s:?}");
                }
            }
            // 学校が足りなければ、オフィスの需要は足りるときより増えず、減った分がそのまま内訳に出る。
            let lacking = CityStats {
                schooled: next(100) as u8,
                ..s
            };
            let f = demand_factors(&lacking);
            let schooling = factor(f.zone(3), K::Schooling);
            assert!(schooling <= 0, "{lacking:?}");
            assert_eq!(f.totals(), demand(&lacking), "{lacking:?}");
            assert_eq!(f.totals()[3], now[3] + schooling, "{lacking:?}");

            let f = demand_factors(&s);
            assert_eq!(f.totals(), now, "{s:?}");
            for z in [2, 3] {
                assert!(factor(f.zone(z), K::Workers) >= 0, "{s:?}");
            }
            assert_eq!(
                kinds(f.zone(0)),
                [
                    K::Base,
                    K::VacantJobs,
                    K::Happiness,
                    K::Tax,
                    K::VacantHomes,
                    K::Jobless
                ]
            );
            assert_eq!(kinds(f.zone(1)), [K::Shoppers, K::Tax, K::Existing]);
            assert_eq!(kinds(f.zone(2)), [K::Base, K::Workers, K::Tax, K::Existing]);
            assert_eq!(
                kinds(f.zone(3)),
                [K::Workers, K::Schooling, K::Tax, K::Existing]
            );
        }
    }

    /// 要因の向きは、式の足し引きに合う。失業者の有無はオフィスの需要に入らない。
    #[test]
    fn factors_point_the_way_the_formula_does() {
        use DemandFactorKind as K;
        let office = ZoneKind::Office.index();
        let res = ZoneKind::Residential.index();
        let mut s = CityStats {
            households: 100,
            homes: 150,
            employed: 600,
            tax_permille: [150; 4],
            workplaces: [0, 0, 210, 200],
            job_slots: [0, 0, 210, 200],
            filled: [0, 0, 210, 200],
            ..stats([true; 4])
        };
        let f = demand_factors(&s);
        // 職場が働き手の分より多ければ、いまの職場が負に効いて需要も負になる。
        let wanted = factor(f.zone(office), K::Workers);
        assert!((1..200).contains(&wanted), "{wanted}");
        assert_eq!(factor(f.zone(office), K::Existing), -200);
        assert!(factor(f.zone(office), K::Tax) < 0);
        assert!(demand(&s)[office] < 0);
        // 空き家は住宅を、空き職場は住宅を押し上げる。税が高ければ住宅は負に効く。
        assert_eq!(factor(f.zone(res), K::VacantHomes), -100);
        assert_eq!(factor(f.zone(res), K::VacantJobs), 0);
        assert_eq!(factor(f.zone(res), K::Jobless), 0);
        assert_eq!(factor(f.zone(res), K::Tax), -25);
        s.job_slots[ZoneKind::Commercial.index()] = 80;
        s.working_age = 900;
        let f = demand_factors(&s);
        assert_eq!(factor(f.zone(res), K::VacantJobs), 80);
        // 職のない 300 人のうち、税で企業が置きたがらない職場の分は、人数から除く。
        assert_eq!(factor(f.zone(res), K::Jobless), -63);
        // 職の有無ではなく、働く年齢の住民の数が、オフィスの働き手の寄与を決める。
        assert!(factor(f.zone(office), K::Workers) > wanted + 50);
    }

    #[test]
    fn workers_go_to_the_zones_that_are_painted() {
        let all = demand(&stats([true; 4]));
        assert_eq!(all[1..], [250, 10 + 210, 140]);
        // 工業だけなら、商業の分も含めて工業がすべて受ける。
        // 塗っていないオフィスにも、塗ったときと同じ需要が出る。
        let industry = demand(&stats([true, false, true, false]));
        assert_eq!(industry[2..], [10 + 600, 240]);
        // オフィスだけでも同じである。
        let office = demand(&stats([true, true, false, true]));
        assert_eq!(office[2..], [10 + 210, 350]);
    }

    /// 工業だけで釣り合った街でも、オフィスの需要が見える。塗っても、どちらの需要も大きくは動かない。
    #[test]
    fn painting_the_first_office_does_not_make_demand_jump() {
        let (industry, office) = (ZoneKind::Industrial.index(), ZoneKind::Office.index());
        for size in [1, 10, 100, 1_000] {
            let workers = 350 * size;
            let mut s = CityStats {
                citizens: 1_000 * size,
                working_age: 600 * size,
                workplaces: [0, 250 * size, workers, 0],
                ..stats([true, true, true, false])
            };
            let before = demand(&s);
            assert_eq!(before[industry], 10);
            assert!(
                (10..=100).contains(&before[office]),
                "{size}：{}",
                before[office]
            );
            s.zoned[office] = true;
            let after = demand(&s);
            assert_eq!(after[office], before[office], "{size}");
            assert!(before[industry] - after[industry] <= 100, "{size}");
            // 逆に、オフィスだけの街に工業を塗っても跳ねない。
            s.workplaces = [0, 250 * size, 0, workers];
            s.zoned[industry] = false;
            let before = demand(&s);
            assert!((20..=110).contains(&before[industry]), "{size}");
            s.zoned[industry] = true;
            assert_eq!(demand(&s)[industry], before[industry], "{size}");
        }
    }

    /// 税率が 2 つの間で違っても、上げた区画だけが減り、もう片方へは回らない。育っていく街でも同じである。
    #[test]
    fn a_tax_on_one_zone_does_not_feed_the_other() {
        let (i, o) = (ZoneKind::Industrial.index(), ZoneKind::Office.index());
        for (taxed, other) in [(i, o), (o, i)] {
            let mut s = CityStats {
                citizens: 20_000,
                working_age: 15_000,
                workplaces: [0, 5_000, 6_000, 4_000],
                ..stats([true; 4])
            };
            let before = demand(&s);
            s.tax_permille[taxed] = 150;
            let after = demand(&s);
            let full = s.workplaces[taxed] * jobs_wanted_permille(150) / 1_000;
            let lost = i64::try_from(s.workplaces[taxed] - full).unwrap();
            assert!((before[taxed] - after[taxed]).abs_diff(lost) <= 10);
            assert!(before[other].abs_diff(after[other]) <= 10, "{after:?}");

            s.workplaces = [0, 5_000, 0, 0];
            s.working_age = 5_000;
            while s.working_age < 15_000 {
                s.working_age += 10;
                let d = demand(&s);
                for z in [i, o] {
                    s.workplaces[z] += d[z].clamp(0, 20).unsigned_abs();
                }
            }
            let share = [6_000, 4_000][usize::from(taxed == i)];
            assert!(s.workplaces[taxed].abs_diff(full) <= 300, "{s:?}");
            assert!(s.workplaces[other].abs_diff(share) <= 300, "{s:?}");
        }
    }

    /// 職場が余っていても足りなくても、塗る前に見えるオフィスの需要は、塗った直後の需要と同じである。
    #[test]
    fn the_demand_shown_before_painting_is_the_demand_after() {
        let office = ZoneKind::Office.index();
        for (workers, shown) in [(500, -175), (950, 27), (1_000, 50), (3_000, 900)] {
            let mut s = CityStats {
                citizens: 0,
                working_age: workers,
                workplaces: [0, 0, 1_000, 0],
                ..stats([true, true, true, false])
            };
            let before = demand(&s)[office];
            s.zoned[office] = true;
            assert_eq!(before, demand(&s)[office]);
            assert_eq!(before, shown.max(0), "{workers}");
        }
    }

    /// 需要に従って職場を足していくと、偏った街も決まった割合へ近づく。
    #[test]
    fn a_growing_city_drifts_to_the_fixed_share() {
        let mut s = CityStats {
            citizens: 1_000,
            working_age: 600,
            workplaces: [0, 250, 350, 0],
            ..stats([true; 4])
        };
        for _ in 0..200 {
            s.citizens += 100;
            s.working_age += 60;
            let d = demand(&s);
            for (z, wanted) in d.iter().enumerate().skip(1) {
                s.workplaces[z] += wanted.max(&0).unsigned_abs().min(60);
            }
        }
        let (i, o) = (s.workplaces[2], s.workplaces[3]);
        let share = i * 1_000 / (i + o);
        assert!((580..=620).contains(&share), "{share}‰");
    }

    /// 学校が足りない街では、足りない職場がオフィスでなく工業に回る。建てる職場の合計は変わらない。
    #[test]
    fn offices_need_schools() {
        let (industrial, office) = (ZoneKind::Industrial.index(), ZoneKind::Office.index());
        let at = |schooled, workplaces: [u64; 4]| {
            demand(&CityStats {
                citizens: 16_000,
                working_age: 10_000,
                workplaces,
                job_slots: workplaces,
                schooled,
                ..stats([true; 4])
            })
        };
        // 商業の 4,000 人を除いた 6,000 人のうち、500 人分の職場が足りない。
        let short = [0, 4_000, 3_300, 2_200];
        let full = at(100, short);
        let mut last = full;
        for schooled in (0..100).rev() {
            let d = at(schooled, short);
            assert!(d[office] <= last[office], "{schooled}：{d:?}");
            assert!(d[industrial] >= last[industrial], "{schooled}：{d:?}");
            // 足りない職場の分より多くは建てない。
            let wanted = d[office].max(0) + d[industrial];
            assert_eq!(wanted, full[office] + full[industrial], "{schooled}");
            last = d;
        }
        assert!(last[office] < full[office] && full[office] > 0, "{last:?}");

        // 職場が足りていれば、余ったオフィスの分まで工業を建てない。
        let enough = [0, 4_000, 3_600, 2_400];
        assert!(at(0, enough)[industrial] <= at(100, enough)[industrial]);
        assert!(at(0, enough)[office] < 0);
    }

    /// オフィスだけを塗った街でも、学校がなければ、要る職場は 4 分の 1 になる。
    #[test]
    fn an_office_only_city_needs_schools_too() {
        let office = ZoneKind::Office.index();
        let at = |schooled| {
            demand(&CityStats {
                schooled,
                ..stats([true, false, false, true])
            })[office]
        };
        assert_eq!([at(100), at(0)], [600, 150]);
    }
}
