//! 押された建物や施設の様子。画面の「見る」道具のパネルに出す。
//!
//! 押された 1 つについてだけ集計し、毎 tick 全体を集計することはしない。

use chizu_core::building::Building;
use chizu_core::clock::GAME_SECONDS_PER_TICK;
use chizu_core::happiness::{commute_time, rent_penalty, total};
use chizu_core::public_service::{PublicLevels, PublicService};
use chizu_core::rail::choice::walk_radius;
use chizu_core::service::FacilityLevel;
use chizu_core::world::economy::{earnings_percent, milestone_population};
use chizu_core::{
    BuildingId, CarPlace, Congestion, Money, Reading, SegmentId, SegmentKind, StationId, TilePos,
    TileRect, World, Zone, ZoneKind,
};

/// 住宅の住民の様子。住民が 1 人もいなければ `None` にする項目が多い。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Residents {
    /// 住民の数。
    pub count: u64,
    /// 住民の幸福度の平均。
    pub happiness: u8,
    /// 幸福度の要素のうち、通勤、生活サービス、暮らし向きの平均。
    pub parts: [u8; 3],
    /// 幸福度の要素のうち、駐車場の平均。
    pub parking: u8,
    /// 職場のある住民の通勤の所要時間の平均を、時計の秒にしたもの。幸福度の通勤の点と同じく、測った通勤の時間を
    /// 均した値で、まだ測っていない住民は直線距離からの見積もりを使う（[`commute_time`]）。移動の 1 秒（1 tick）は
    /// 時計の 12 秒にあたるので、[`GAME_SECONDS_PER_TICK`] を掛ける。observe の `commute.time` と同じ物差しである。
    /// 職場のある住民がいなければ `None`。
    pub commute_seconds: Option<u64>,
}

/// 押された建物の様子。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildingInfo {
    /// 区画の種類。低密度の住宅は高密度の住宅と別の値になる。
    pub zone: Zone,
    pub level: u8,
    pub power: bool,
    pub water: bool,
    /// 住宅なら世帯の上限、職場なら職場の上限。
    pub capacity: u64,
    /// 住宅なら住んでいる世帯の数、職場なら働いている人の数。
    pub occupied: u64,
    /// 住宅だけ。住民がいなければ `None`。
    pub residents: Option<Residents>,
    /// 住宅だけ。車を置く枠の様子。
    pub car_places: Option<CarPlaceInfo>,
    /// 正面のマスの、騒音、汚染、公園の緑。住民の幸福度に使う値と同じである。
    pub environment: Reading,
    /// 住宅だけ。公共サービスごとの届き方の質（0〜100）。
    pub public: Option<PublicLevels>,
    /// 次の段階に上がるのに要る、住む人の幸福度の平均。住宅でないか、上がりきっていれば `None`。
    pub next_level_happiness: Option<u8>,
    /// 家賃で下がる暮らし向きの点の、住む世帯の平均。だれも住んでいなければ、蓄えのない世帯で求める。住宅でなければ `None`。
    pub rent: Option<u8>,
    /// 荷が着くまでの時間を均した値（時計の秒）と、荷の遅れで減る売り上げの割合（%）。
    /// 荷の着く工場と店だけで、まだ 1 便も着いていなければ `None`。
    pub haul: Option<(u64, u8)>,
    pub lot: LotInfo,
}

/// 建物の駐車場の台数と、停めてある台数。平面の枠を先に埋めるものとして分ける。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LotInfo {
    pub surface: u64,
    pub indoor: u64,
    pub surface_parked: u64,
    pub indoor_parked: u64,
}

impl LotInfo {
    fn of(world: &World, id: BuildingId, b: &Building) -> LotInfo {
        let layout = b.parking_layout(world.seed());
        let parked = u64::from(world.trips().lot(id).parked);
        LotInfo {
            surface: layout.surface,
            indoor: layout.indoor,
            surface_parked: parked.min(layout.surface),
            indoor_parked: parked.saturating_sub(layout.surface).min(layout.indoor),
        }
    }
}

/// 住宅の車を置く枠の様子。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CarPlaceInfo {
    /// 建物の駐車場の台数。自宅の枠の数である。
    pub home_spaces: u64,
    /// 自宅の枠を持つ世帯の数。
    pub home: u64,
    /// 共同の駐車場の枠を借りている世帯の数。
    pub shared: u64,
    /// 車を持つ世帯のうち、枠を持たない世帯の数。車を持てない世帯である。車を持たない世帯は、残りの数になる。
    pub none: u64,
}

/// 押された施設の様子。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FacilityInfo {
    pub kind: chizu_core::ServiceKind,
    /// 電気か水道の供給量。共同の駐車場は 0 である。
    pub capacity: u64,
    pub upkeep_per_day: i64,
    /// 共同の駐車場だけ。
    pub parking: Option<ParkingInfo>,
    /// 改良できる種類の施設（発電所と浄水場）だけ。
    pub upgrade: Option<UpgradeInfo>,
    /// 公共サービスの施設だけ。
    pub public: Option<PublicInfo>,
}

/// 公共サービスの施設の受け持ち。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PublicInfo {
    /// 受け持っている住民の数と、受け持てる住民の数。
    pub served: u64,
    pub capacity: u64,
    /// 届く範囲（道のりのマス）。
    pub reach: u64,
}

/// 施設の段と、次の段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpgradeInfo {
    pub level: u8,
    /// 次の段の値と、その段に上げられるようになる人口（もう上げられるなら 0）。上げきっていれば `None`。
    pub next: Option<(FacilityLevel, u64)>,
}

/// 共同の駐車場の埋まり具合。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParkingInfo {
    /// 台数。
    pub spaces: u64,
    /// 世帯に貸した枠の数。
    pub rented: u64,
    /// 停まっている車の台数。借りた世帯の車と、借りていない車（外来）の和である。
    pub parked: u64,
    /// 外来の車が停まっているか、向かっていて押さえている台数。
    pub visitors: u64,
    /// 借りた枠 1 つあたりの 1 日の料金。
    pub fee: u16,
    /// 街の料金でなく、自分の料金を決めているか。
    pub own_fee: bool,
}

/// 押された駅かバス停の様子。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StationInfo {
    /// 駅で待っている人。
    pub waiting: u64,
    /// 直近 24 時間に乗った人と降りた人。
    pub boarded: u64,
    pub alighted: u64,
    /// 出入口の徒歩圏の世帯の数、そのうち車を持てない世帯の数、職場が徒歩圏にある住民の数。出入口がなければ `None`。
    pub catchment: Option<(u32, u32, u32)>,
    /// 待っている人のうち、直前の列車に乗り損ねた人と、直近 24 時間に乗り損ねた人の数。
    pub missed: u64,
    pub missed_day: u64,
    /// 止まる鉄道の路線とバスの路線の添え字。
    pub lines: Vec<u32>,
    /// 始まりからこの駅まで歩いて着いた人と、その人たちが駅まで歩いた時間の平均と、見積もりの平均とのずれ
    /// （実際 − 見積もり）。時間は時計の秒である。歩いて着いた人がいなければ時間は `None`。
    pub walked_in: u64,
    pub walk: Option<(u64, i64)>,
}

/// 押された道路の区間の様子。時間帯ごとの交通量と行き先は [`crate::inspect_road`] が出す。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoadInfo {
    pub kind: SegmentKind,
    /// いまの混み具合。
    pub congestion: Congestion,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inspected {
    Building(BuildingInfo),
    Facility(FacilityInfo),
    Station(StationInfo),
    Road(RoadInfo),
}

fn contains(r: TileRect, t: TilePos) -> bool {
    (r.min.x..=r.max.x).contains(&t.x) && (r.min.y..=r.max.y).contains(&t.y)
}

/// 押したものの識別子。押したあとはマスではなくこれで追う。同じマスに別のものが建っても取り違えない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// 世代つきの ID で、建て直された建物とは区別できる。
    Building(BuildingId),
    /// 施設には ID がないので、占めるマスの min で見分ける。
    Facility(TilePos),
    /// 駅かバス停。世代つきの ID で、置き直された駅とは区別できる。
    Station(StationId),
    /// 道路の区間。世代つきの ID で、交差点を足して分けると別の区間になる。
    Road(SegmentId),
}

/// 見つけたものと、その識別子。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub target: Target,
    pub info: Inspected,
}

fn facility_info(world: &World, f: &chizu_core::service::Facility) -> Found {
    let parking = f.kind.is_parking().then(|| {
        let lot = world.trips().shared_lot(f.area.min);
        ParkingInfo {
            spaces: u64::from(f.kind.parking_spaces()),
            rented: u64::from(lot.rented),
            parked: lot.parked(),
            visitors: u64::from(lot.visitors.parked) + u64::from(lot.visitors.reserved),
            fee: world.lot_fees().of(f.area.min),
            own_fee: world.lot_fees().own(f.area.min).is_some(),
        }
    });
    let public = f.kind.public().map(|p| {
        let loads = world.public_loads(p.service);
        let own = |i: usize| world.facilities()[i].area.min == f.area.min;
        PublicInfo {
            served: loads.iter().find(|(i, _)| own(*i)).map_or(0, |(_, n)| *n),
            capacity: p.capacity,
            reach: p.reach,
        }
    });
    Found {
        target: Target::Facility(f.area.min),
        info: Inspected::Facility(FacilityInfo {
            kind: f.kind,
            capacity: f.stats().capacity,
            upkeep_per_day: f.stats().upkeep.0,
            parking,
            public,
            upgrade: f.kind.level(2).map(|_| UpgradeInfo {
                level: f.level,
                next: f.next_level().map(|(_, next)| {
                    let locked = world.milestone() < next.milestone;
                    let population = if locked {
                        milestone_population(next.milestone)
                    } else {
                        0
                    };
                    (next, population)
                }),
            }),
        }),
    }
}

fn station_info(world: &World, id: StationId) -> Option<Found> {
    let rail = world.rail();
    if id.is_bus() {
        rail.bus_stops().find(|(s, _)| *s == id)?;
    } else {
        rail.station(id)?;
    }
    let (boarded, alighted) = rail.ride_tally().station_last_day(id, world.tick());
    let doors = world.station_doors(id);
    let catchment = (!doors.is_empty())
        .then(|| world.catchments_within(&[doors], walk_radius(id))[0])
        .map(|c| (c.households, c.carless, c.workers));
    let walks = rail
        .ride_tally()
        .station_walks
        .get(&id)
        .copied()
        .unwrap_or_default();
    let bus_lines = rail.bus_lines().filter(|(_, l)| l.stops.contains(&id));
    let clock = u64::from(GAME_SECONDS_PER_TICK);
    let walk = walks
        .average_walked()
        .zip(walks.average_gap())
        .map(|(w, g)| {
            let g = g
                .checked_mul(i64::from(GAME_SECONDS_PER_TICK))
                .expect("ずれがあふれた");
            (w * clock, g)
        });
    Some(Found {
        target: Target::Station(id),
        info: Inspected::Station(StationInfo {
            waiting: rail.waiting_at(id) as u64,
            boarded,
            alighted,
            catchment,
            missed: rail.missed_at(id) as u64,
            missed_day: rail.ride_tally().missed_last_day(id, world.tick()),
            lines: rail
                .lines()
                .filter(|(_, l)| l.stations.contains(&id))
                .map(|(lid, _)| lid.index)
                .chain(bus_lines.map(|(lid, _)| lid.index))
                .collect(),
            walked_in: walks.walks,
            walk,
        }),
    })
}

fn found_building(world: &World, id: BuildingId) -> Option<Found> {
    building_info(world, id).map(|b| Found {
        target: Target::Building(id),
        info: Inspected::Building(b),
    })
}

fn road_info(world: &World, id: SegmentId) -> Option<Found> {
    let kind = world.network().segment(id)?.kind;
    Some(Found {
        target: Target::Road(id),
        info: Inspected::Road(RoadInfo {
            kind,
            congestion: world
                .road_congestion()
                .get(&id)
                .copied()
                .unwrap_or_default(),
        }),
    })
}

/// マス `at` にバスの停まるバス停。
fn bus_stop_at(world: &World, at: TilePos) -> Option<StationId> {
    let mut stops = world.rail().bus_stops();
    stops.find(|(_, p)| p.tile == at).map(|(id, _)| id)
}

/// マス `at` にある建物、施設、駅かバス停、道路を、この順に調べる。何もなければ `None`。
pub fn inspect(world: &World, at: TilePos) -> Option<Found> {
    if let Some((id, _)) = world.buildings().iter().find(|(_, b)| contains(b.area, at)) {
        return found_building(world, id);
    }
    if let Some(f) = world.facilities().iter().find(|f| contains(f.area, at)) {
        return Some(facility_info(world, f));
    }
    world
        .rail()
        .station_at(at)
        .or_else(|| bus_stop_at(world, at))
        .and_then(|id| station_info(world, id))
        .or_else(|| road_info(world, crate::inspect_road::road_at(world, at)?))
}

/// 識別子で調べる。消えていれば `None`。
pub fn inspect_target(world: &World, target: Target) -> Option<Found> {
    match target {
        Target::Building(id) => found_building(world, id),
        Target::Facility(min) => world
            .facilities()
            .iter()
            .find(|f| f.area.min == min)
            .map(|f| facility_info(world, f)),
        Target::Station(id) => station_info(world, id),
        Target::Road(id) => road_info(world, id),
    }
}

/// 画面から届いた識別子 `[種類, a, b]` を読む。種類 1 は建物（a が添え字、b が世代）、2 は施設（a, b が min のマス）、3 は駅、4 は道路の区間（どちらも a が添え字、b が世代）。
pub fn decode_target(kind: f64, a: f64, b: f64) -> Option<Target> {
    let int = |v: f64| (v.fract() == 0.0 && v.abs() <= 9_007_199_254_740_991.0).then_some(v as i64);
    match kind as i64 {
        1 => Some(Target::Building(BuildingId {
            index: u32::try_from(int(a)?).ok()?,
            generation: u16::try_from(int(b)?).ok()?,
        })),
        2 => Some(Target::Facility(TilePos::new(int(a)?, int(b)?))),
        3 => Some(Target::Station(StationId {
            index: u32::try_from(int(a)?).ok()?,
            generation: u16::try_from(int(b)?).ok()?,
        })),
        4 => Some(Target::Road(SegmentId {
            index: u32::try_from(int(a)?).ok()?,
            generation: u16::try_from(int(b)?).ok()?,
        })),
        _ => None,
    }
}

fn building_info(world: &World, id: BuildingId) -> Option<BuildingInfo> {
    let buildings = world.buildings();
    let pop = world.population();
    let b = buildings.get(id)?;
    let mut info = BuildingInfo {
        zone: b.zone,
        level: b.level,
        power: b.supply.power,
        water: b.supply.water,
        capacity: 0,
        occupied: 0,
        residents: None,
        car_places: None,
        environment: world.environment().at(b.front),
        public: (b.zone.kind() == ZoneKind::Residential).then_some(b.public),
        next_level_happiness: b.next_level_happiness(),
        rent: None,
        haul: world.haul_time(id).map(|ticks| {
            let seconds = u64::from(ticks) * u64::from(GAME_SECONDS_PER_TICK);
            (seconds, world.late_loss(id))
        }),
        lot: LotInfo::of(world, id, b),
    };
    if b.zone.kind() != ZoneKind::Residential {
        info.capacity = b.workplaces_at(world.tax_permille(b.zone.kind()));
        // 税率を上げた直後は、職の割り当て直しまで勤め人が枠を超えている。枠で頭打ちにして出す。
        info.occupied = (pop
            .citizen_ids()
            .filter(|c| pop.citizen(*c).and_then(|r| r.workplace) == Some(id))
            .count() as u64)
            .min(info.capacity);
        return Some(info);
    }
    info.capacity = b.households();
    let mut count = 0u64;
    let mut sums = [0u64; 3];
    let mut parking = 0u64;
    let mut happiness = 0u64;
    let policies = world.policies();
    let rent = |savings| policies.housing_loss(rent_penalty(b.zone, info.environment, savings));
    let mut rents = 0u64;
    let (mut commute_total, mut commuters) = (0u64, 0u64);
    let mut places = CarPlaceInfo {
        home_spaces: b.parking_spaces(world.seed()),
        home: 0,
        shared: 0,
        none: 0,
    };
    for household in pop.household_ids() {
        if pop.home(household).flatten() != Some(id) {
            continue;
        }
        info.occupied += 1;
        rents += u64::from(rent(pop.household_money(household).unwrap_or(Money::ZERO)));
        match world.car_places().get(household) {
            Some(CarPlace::Home) => places.home += 1,
            Some(CarPlace::Shared(_)) => places.shared += 1,
            None if world.owns_car(household) => places.none += 1,
            None => {}
        }
        for member in pop.members(household).unwrap_or(&[]) {
            let Some(row) = pop.citizen(*member) else {
                continue;
            };
            count += 1;
            let h = row.happiness;
            happiness += u64::from(total(h));
            for (sum, v) in sums.iter_mut().zip([h.commute, h.services, h.wealth]) {
                *sum += u64::from(v);
            }
            parking += u64::from(h.parking);
            if let Some(work) = row.workplace.and_then(|w| buildings.get(w)) {
                commute_total += commute_time(&row, b, work);
                commuters += 1;
            }
        }
    }
    info.rent = Some(match info.occupied {
        0 => rent(Money::ZERO),
        n => (rents / n) as u8,
    });
    info.car_places = Some(places);
    if count > 0 {
        info.residents = Some(Residents {
            count,
            happiness: (happiness / count) as u8,
            parts: sums.map(|s| (s / count) as u8),
            parking: (parking / count) as u8,
            commute_seconds: (commuters > 0)
                .then(|| commute_total / commuters * u64::from(GAME_SECONDS_PER_TICK)),
        });
    }
    Some(info)
}

/// 画面に渡す数の個数。
pub const INSPECT_LENGTH: usize = 34 + PublicService::ALL.len();

/// 駅の欄に並べる、止まる路線の数の上限。
pub const STATION_LINES: usize = 10;

/// 駅の欄の、歩いて着いた人の数の位置。止まる路線の並びのあとに、駅まで歩いた時間の平均と、見積もりとのずれ、徒歩圏に職場のある住民の数が続く。
const STATION_WALK_AT: usize = 8 + STATION_LINES;

/// 数に直す。要素がないものは -1 にする。なければ空の配列。
///
/// 建物：`[1, 区画の種類, 段階, 電気, 水道, 上限, 埋まっている数, 住民の数, 幸福度, 通勤の点数,
/// 生活サービスの点数, 暮らし向きの点数, 通勤の所要時間（時計の秒）, 自宅の枠の数, 自宅の枠を持つ世帯,
/// 共同の駐車場の枠を借りている世帯, 車を持つ世帯のうち枠を持たない世帯, 駐車場の点数, 駐車場の平面の台数,
/// 建物の中の台数, 平面に停めてある台数, 建物の中に停めてある台数, 環境の点数, 騒音, 汚染, 公園の緑, 医療の届き方の質, ゴミ処理の届き方の質, 教育の届き方の質, 消防の届き方の質, 警察の届き方の質,
/// 次の段階に上がるのに要る幸福度, 地価, 地価と一軒家の上乗せで決まる稼ぎの割合（%）, 家賃で下がる暮らし向きの点,
/// 荷が着くまでの時間（時計の秒）, 荷の遅れで減る売り上げの割合（%）]`。自宅の枠の数から枠を持たない世帯までの 4 つは
/// 住宅だけで、ほかは -1 である。駐車場の点数は、住民のいる住宅だけで、ほかは -1 である。
/// 環境の点数からあとの 4 つ（22〜25 番目）は、その建物の場所のいまの値（どれも 0〜100）で、住民がいなくても、住宅でなくても入る。
/// サービスの届き方の質（26〜30 番目）は住宅だけで、ほかは -1 である。
/// 次の段階に上がるのに要る幸福度（31 番目）は、上がりきっていない住宅だけで、ほかは -1 である。
/// 地価（32 番目）はどの建物にも入り、稼ぎの割合（33 番目）は、地価が稼ぎに効かない工業では -1 である。
/// 家賃の分（34 番目）は住宅だけで、ほかは -1 である。
/// 荷の 2 つ（35 と 36 番目）は、荷の着いた工場と店だけで、ほかは -1 である。
/// 施設：`[2, 施設の種類, 供給量, 1 日の維持費, 台数, 貸した枠, 停まっている台数, 外来の車,
/// 段, 次の段に上げる費用, その供給量, その維持費, その騒音と汚染の割合（%）, 上げられるようになる人口（もう上げられるなら 0）,
/// 料金（借りた枠 1 つの 1 日の額）, 自分の料金を決めているか（0 か 1）, 料金の上限,
/// 受け持っている住民の数, 受け持てる住民の数, 届く範囲, -1, ...]`。受け持ちの 3 つ（17〜19 番目）は公共サービスの施設だけである。
/// 台数からの 4 つと料金からの 3 つは共同の駐車場だけ、段からの 6 つは改良できる施設だけで、ほかの施設は -1 である。上げきった施設は段だけを持つ。
/// 駅かバス停：`[3, 待っている人, 乗った人（積み上げ）, 降りた人（積み上げ）, 徒歩圏の世帯（出入口がなければ -1）, そのうち車を持てない世帯,
/// 待っている人のうち直前の列車に乗り損ねた人, 止まる路線の数 n（最大 [`STATION_LINES`]）, 路線の添え字 × n, -1, ...,
/// 歩いて着いた人（18 番目）, 駅まで歩いた時間の平均（時計の秒。着いた人がいなければ -1）, 見積もりとのずれ（時計の秒。
/// 実際 − 見積もりで、負にもなる。着いた人がいなければ 0）, 徒歩圏で働く人, 直近 24 時間に乗り損ねた人]`。
/// 道路は `[4, 片側の車線の数（高速道路は 0）, いまの混み具合（0〜3）]`。
/// どれも最後の 2 つは識別子の a と b で、建物なら ID の添え字と世代、施設なら min のマスの x と y、駅と道路なら ID の添え字と世代である。
/// 先頭の値が識別子の種類を兼ねる。
pub fn encode(found: Option<Found>) -> Vec<f64> {
    let mut out = vec![-1.0; INSPECT_LENGTH];
    let Some(found) = found else {
        return Vec::new();
    };
    let (a, b) = match found.target {
        Target::Building(id) => (f64::from(id.index), f64::from(id.generation)),
        Target::Facility(min) => (min.x as f64, min.y as f64),
        Target::Station(id) => (f64::from(id.index), f64::from(id.generation)),
        Target::Road(id) => (f64::from(id.index), f64::from(id.generation)),
    };
    out[INSPECT_LENGTH - 2] = a;
    out[INSPECT_LENGTH - 1] = b;
    match found.info {
        Inspected::Road(r) => {
            out[0] = 4.0;
            // 道路は `RoadKind` の値、高速道路は 0
            out[1] = match r.kind {
                SegmentKind::Road(k) => f64::from(k as u8),
                SegmentKind::Highway => 0.0,
            };
            out[2] = f64::from(r.congestion as u8);
        }
        Inspected::Station(st) => {
            out[0] = 3.0;
            out[1] = st.waiting as f64;
            out[2] = st.boarded as f64;
            out[3] = st.alighted as f64;
            if let Some((households, carless, workers)) = st.catchment {
                out[4] = f64::from(households);
                out[5] = f64::from(carless);
                out[STATION_WALK_AT + 3] = f64::from(workers);
            }
            out[6] = st.missed as f64;
            out[STATION_WALK_AT + 4] = st.missed_day as f64;
            let lines = &st.lines[..st.lines.len().min(STATION_LINES)];
            out[7] = lines.len() as f64;
            for (slot, index) in out[8..8 + STATION_LINES].iter_mut().zip(lines) {
                *slot = f64::from(*index);
            }
            out[STATION_WALK_AT] = st.walked_in as f64;
            let (walked, gap) = st.walk.map_or((-1.0, 0.0), |(w, g)| (w as f64, g as f64));
            out[STATION_WALK_AT + 1] = walked;
            out[STATION_WALK_AT + 2] = gap;
        }
        Inspected::Facility(f) => {
            out[0] = 2.0;
            out[1] = f64::from(f.kind as u8);
            out[2] = f.capacity as f64;
            out[3] = f.upkeep_per_day as f64;
            if let Some(p) = f.parking {
                out[4..8].copy_from_slice(&[
                    p.spaces as f64,
                    p.rented as f64,
                    p.parked as f64,
                    p.visitors as f64,
                ]);
                out[14..17].copy_from_slice(&[
                    f64::from(p.fee),
                    f64::from(u8::from(p.own_fee)),
                    f64::from(chizu_core::command::MAX_PARKING_FEE),
                ]);
            }
            if let Some(p) = f.public {
                out[17..20].copy_from_slice(&[p.served, p.capacity, p.reach].map(|v| v as f64));
            }
            if let Some(u) = f.upgrade {
                out[8] = f64::from(u.level);
                if let Some((next, population)) = u.next {
                    out[9..14].copy_from_slice(&[
                        next.cost.0 as f64,
                        next.capacity as f64,
                        next.upkeep.0 as f64,
                        f64::from(next.emission_percent),
                        population as f64,
                    ]);
                }
            }
        }
        Inspected::Building(b) => {
            if let Some(levels) = b.public {
                for (slot, q) in out[26..].iter_mut().zip(levels) {
                    *slot = f64::from(q);
                }
            }
            if let Some(h) = b.next_level_happiness {
                out[26 + PublicService::ALL.len()] = f64::from(h);
            }
            out[27 + PublicService::ALL.len()] = f64::from(b.environment.land_value());
            if b.zone.kind() != ZoneKind::Industrial {
                out[28 + PublicService::ALL.len()] =
                    f64::from(earnings_percent(b.zone, b.environment));
            }
            if let Some(rent) = b.rent {
                out[29 + PublicService::ALL.len()] = f64::from(rent);
            }
            if let Some((seconds, loss)) = b.haul {
                out[30 + PublicService::ALL.len()] = seconds as f64;
                out[31 + PublicService::ALL.len()] = f64::from(loss);
            }
            out[..7].copy_from_slice(&[
                1.0,
                f64::from(b.zone as u8),
                f64::from(b.level),
                f64::from(u8::from(b.power)),
                f64::from(u8::from(b.water)),
                b.capacity as f64,
                b.occupied as f64,
            ]);
            if let Some(r) = b.residents {
                out[7] = r.count as f64;
                out[8] = f64::from(r.happiness);
                for (slot, v) in out[9..12].iter_mut().zip(r.parts) {
                    *slot = f64::from(v);
                }
                if let Some(s) = r.commute_seconds {
                    out[12] = s as f64;
                }
                out[17] = f64::from(r.parking);
            } else if b.zone.kind() == ZoneKind::Residential {
                out[7] = 0.0;
            }
            let e = b.environment;
            out[22..26].copy_from_slice(&[e.score(), e.noise, e.pollution, e.green].map(f64::from));
            out[18..22].copy_from_slice(&[
                b.lot.surface as f64,
                b.lot.indoor as f64,
                b.lot.surface_parked as f64,
                b.lot.indoor_parked as f64,
            ]);
            if let Some(c) = b.car_places {
                out[13..17].copy_from_slice(&[
                    c.home_spaces as f64,
                    c.home as f64,
                    c.shared as f64,
                    c.none as f64,
                ]);
            }
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sim::Sim;
    use chizu_core::world::growth::GROWTH_INTERVAL;
    use chizu_core::{CitizenRow, Command, RoadKind, ServiceKind, TICKS_PER_DAY, Zone};

    fn road(from: (i64, i64), to: (i64, i64)) -> Command {
        Command::BuildRoad {
            from: TilePos::new(from.0, from.1),
            to: TilePos::new(to.0, to.1),
            kind: RoadKind::Small,
        }
    }

    fn paint(sim: &mut Sim, x: (i64, i64), zone: ZoneKind) {
        sim.submit(Command::PaintZone {
            area: TileRect::from_corners(TilePos::new(x.0, 11), TilePos::new(x.1, 15)),
            zone: Some(Zone::from(zone)),
        })
        .unwrap();
    }

    /// 外の世界とつながった道路の南側に住宅を塗り、発電所と浄水場を置いた街。商業を塗るかは選べる。
    fn new_town(commercial: bool) -> Sim {
        new_town_with(Zone::Residential, commercial)
    }

    /// [`new_town`] の、住宅の区画を選べる版。
    fn new_town_with(home: Zone, commercial: bool) -> Sim {
        let mut sim = Sim::new(0);
        sim.submit(road((10, 10), (30, 10))).unwrap();
        let inner = chizu_core::world::highway_line(0).start;
        let corner = (inner.x, 10);
        for (from, to) in [
            ((inner.x, inner.y), corner),
            (corner, (inner.x.clamp(10, 30), 10)),
        ] {
            if from != to {
                sim.submit(road(from, to)).unwrap();
            }
        }
        for (kind, x) in [(ServiceKind::PowerPlant, 16), (ServiceKind::WaterPump, 20)] {
            sim.submit(Command::PlaceBuilding {
                kind,
                at: TilePos::new(x, 9),
                rotation: 2,
            })
            .unwrap();
        }
        sim.submit(Command::PaintZone {
            area: TileRect::from_corners(TilePos::new(10, 11), TilePos::new(20, 15)),
            zone: Some(home),
        })
        .unwrap();
        if commercial {
            paint(&mut sim, (21, 30), ZoneKind::Commercial);
        }
        sim
    }

    pub(crate) fn town(commercial: bool) -> Sim {
        let mut sim = new_town(commercial);
        sim.advance((TICKS_PER_DAY * 3) as u32);
        sim
    }

    fn building(world: &World, at: TilePos) -> (BuildingId, BuildingInfo) {
        let found = inspect(world, at).expect("建物が見つからない");
        let (Target::Building(id), Inspected::Building(info)) = (found.target, found.info) else {
            panic!("建物でない");
        };
        (id, info)
    }

    fn area_min(world: &World, id: BuildingId) -> TilePos {
        world.buildings().get(id).unwrap().area.min
    }

    /// 家の住民の行。
    fn rows_of(world: &World, id: BuildingId) -> Vec<CitizenRow> {
        let pop = world.population();
        pop.household_ids()
            .filter(|h| pop.home(*h).flatten() == Some(id))
            .flat_map(|h| pop.members(h).unwrap().to_vec())
            .map(|m| pop.citizen(m).unwrap())
            .collect()
    }

    fn homes(world: &World) -> Vec<BuildingId> {
        world
            .buildings()
            .iter()
            .filter(|(_, b)| b.zone == Zone::Residential)
            .map(|(id, _)| id)
            .collect()
    }

    fn households_in(world: &World, id: BuildingId) -> u64 {
        let pop = world.population();
        pop.household_ids()
            .filter(|h| pop.home(*h).flatten() == Some(id))
            .count() as u64
    }

    /// 検査の答えの区画は `Zone` の値で送り、低密度の住宅（5）を高密度の住宅（1）と見分けさせる。
    #[test]
    fn a_home_reports_its_density_in_the_zone_code() {
        for (zone, code) in [(Zone::ResidentialLow, 5.0), (Zone::Residential, 1.0)] {
            let mut sim = new_town_with(zone, false);
            sim.advance((TICKS_PER_DAY * 3) as u32);
            let world = sim.world();
            let (id, _) = world
                .buildings()
                .iter()
                .find(|(_, b)| b.zone == zone)
                .expect("住宅が建たない");
            let (_, info) = building(world, area_min(world, id));
            assert_eq!(info.zone, zone);
            let encoded = encode(inspect(world, area_min(world, id)));
            assert_eq!(encoded[1], code);
            // 低密度でも住宅なので、世帯の欄が出る
            assert!(info.capacity > 0);
        }
    }

    #[test]
    fn nothing_there_gives_nothing() {
        let sim = town(true);
        assert!(sim.inspect(TilePos::new(0, 0)).is_empty());
    }

    #[test]
    fn a_facility_shows_its_kind_supply_and_upkeep() {
        let sim = town(true);
        let found = sim.inspect(TilePos::new(16, 8));
        let kind = ServiceKind::PowerPlant;
        assert_eq!(found.len(), INSPECT_LENGTH);
        assert_eq!(
            found[..4],
            [
                2.0,
                f64::from(kind as u8),
                kind.capacity() as f64,
                kind.upkeep_per_day().0 as f64
            ]
        );
        // 末尾の識別子で引き直すと同じ答えが返り、ずれた識別子では空になる
        let (a, b) = (found[INSPECT_LENGTH - 2], found[INSPECT_LENGTH - 1]);
        assert_eq!(sim.inspect_target(2.0, a, b), found);
        assert!(sim.inspect_target(2.0, a + 1.0, b).is_empty());
        // 段 1 で、次の段の値と、まだ届いていない人口が並ぶ
        let next = kind.level(2).unwrap();
        let needed = milestone_population(next.milestone) as f64;
        assert_eq!(
            found[8..15],
            [
                1.0,
                next.cost.0 as f64,
                next.capacity as f64,
                next.upkeep.0 as f64,
                f64::from(next.emission_percent),
                needed,
                -1.0
            ]
        );
    }

    #[test]
    fn a_home_sums_only_its_own_residents() {
        let sim = town(true);
        let world = sim.world();
        // 職のある住民とない住民が混ざる家があれば、それを選ぶ
        let mixed = |id: &BuildingId| {
            let rows = rows_of(world, *id);
            let jobs = rows.iter().filter(|r| r.workplace.is_some()).count();
            (jobs > 0 && jobs < rows.len(), rows.len())
        };
        let id = homes(world)
            .into_iter()
            .max_by_key(mixed)
            .expect("住宅が建たない");
        let (_, info) = building(world, area_min(world, id));
        let rows = rows_of(world, id);
        assert!(!rows.is_empty(), "住民が越してこない");
        assert_eq!(info.occupied, households_in(world, id));
        assert!(info.occupied <= info.capacity);
        let r = info.residents.expect("住民がいる");
        let n = rows.len() as u64;
        assert_eq!(r.count, n);
        let mean = |f: &dyn Fn(&CitizenRow) -> u64| rows.iter().map(f).sum::<u64>() / n;
        assert_eq!(
            u64::from(r.happiness),
            mean(&|c| u64::from(total(c.happiness)))
        );
        assert_eq!(
            u64::from(r.parts[0]),
            mean(&|c| u64::from(c.happiness.commute))
        );
        assert_eq!(
            u64::from(r.parts[1]),
            mean(&|c| u64::from(c.happiness.services))
        );
        assert_eq!(
            u64::from(r.parts[2]),
            mean(&|c| u64::from(c.happiness.wealth))
        );
        // 通勤の所要時間は、職のある住民だけで割り、時計の秒（移動の秒の 12 倍）で出す
        let home = world.buildings().get(id).unwrap();
        let times: Vec<u64> = rows
            .iter()
            .filter_map(|c| c.workplace.map(|w| (c, w)))
            .map(|(c, w)| commute_time(c, home, world.buildings().get(w).unwrap()))
            .collect();
        assert!(!times.is_empty(), "職に就いた住民がいない");
        assert_eq!(
            r.commute_seconds,
            Some(times.iter().sum::<u64>() / times.len() as u64 * 12)
        );
        let encoded = encode(inspect(world, area_min(world, id)));
        assert_eq!(encoded[0], 1.0);
        assert_eq!(encoded[7], r.count as f64);
        assert_eq!(encoded[8], f64::from(r.happiness));
        assert_eq!(encoded[9], f64::from(r.parts[0]));
        assert_eq!(encoded[10], f64::from(r.parts[1]));
        assert_eq!(
            u64::from(r.parking),
            mean(&|c| u64::from(c.happiness.parking))
        );
        assert_eq!(encoded[17], f64::from(r.parking));
        assert_eq!(encoded[12], r.commute_seconds.unwrap() as f64);
    }

    #[test]
    fn without_jobs_the_commute_time_is_none() {
        let sim = town(false);
        let world = sim.world();
        let mut checked = 0;
        for id in homes(world) {
            let (_, info) = building(world, area_min(world, id));
            if let Some(r) = info.residents {
                assert_eq!(r.commute_seconds, None);
                assert_eq!(encode(inspect(world, area_min(world, id)))[12], -1.0);
                checked += 1;
            }
        }
        assert!(checked > 0, "住民のいる住宅がない");
    }

    #[test]
    fn a_home_nobody_lives_in_has_no_residents() {
        let mut sim = new_town(true);
        // 住宅が建った直後で、まだ誰も越してきていない tick を探す
        let empty = (0..GROWTH_INTERVAL * 3).find_map(|_| {
            sim.advance(1);
            let world = sim.world();
            homes(world)
                .into_iter()
                .find(|id| households_in(world, *id) == 0)
        });
        let id = empty.expect("空き家が見つからない");
        let world = sim.world();
        let found = inspect(world, area_min(world, id));
        let (_, info) = building(world, area_min(world, id));
        assert_eq!(info.residents, None);
        assert_eq!(info.occupied, 0);
        let out = encode(found);
        assert_eq!(out[7], 0.0);
        assert_eq!(out[8..13], [-1.0; 5]);
    }

    #[test]
    fn a_workplace_counts_the_people_working_there() {
        let sim = town(true);
        let world = sim.world();
        let pop = world.population();
        let (id, _) = world
            .buildings()
            .iter()
            .find(|(_, b)| b.zone == Zone::Commercial)
            .expect("商業が建たない");
        let (_, info) = building(world, area_min(world, id));
        let workers = pop
            .citizen_ids()
            .filter(|c| pop.citizen(*c).unwrap().workplace == Some(id))
            .count() as u64;
        assert_eq!(info.occupied, workers);
        assert!(workers <= info.capacity);
        assert_eq!(info.residents, None);
        let encoded = encode(inspect(world, area_min(world, id)));
        assert_eq!(encoded[7..13], [-1.0; 6]);
        // 荷が着いていれば、かかった時間と減る売り上げを出す
        let haul = world.haul_time(id).map_or([-1.0; 2], |ticks| {
            let seconds = u64::from(ticks) * u64::from(GAME_SECONDS_PER_TICK);
            [seconds as f64, f64::from(world.late_loss(id))]
        });
        assert_eq!(encoded[35..37], haul);
    }

    #[test]
    fn a_target_follows_the_building_and_not_the_tile() {
        let mut sim = town(true);
        let world = sim.world();
        let id = homes(world)[0];
        let at = area_min(world, id);
        let pressed = encode(inspect(world, at));
        let (a, b) = (pressed[INSPECT_LENGTH - 2], pressed[INSPECT_LENGTH - 1]);
        assert_eq!(sim.inspect_target(1.0, a, b), pressed);
        // 世代の違う ID は、同じ添え字でも別のものとして断る
        assert!(sim.inspect_target(1.0, a, b + 1.0).is_empty());
        // 建物が消えたら、同じ ID では何も返らない
        sim.submit(Command::Bulldoze {
            area: TileRect::from_corners(TilePos::new(10, 10), TilePos::new(30, 10)),
        })
        .unwrap();
        assert!(sim.world().buildings().get(id).is_none());
        assert!(sim.inspect_target(1.0, a, b).is_empty());
    }

    #[test]
    fn unreadable_targets_are_refused() {
        assert_eq!(decode_target(0.0, 1.0, 1.0), None);
        assert_eq!(decode_target(1.0, -1.0, 0.0), None);
        assert_eq!(decode_target(1.0, 0.0, 70_000.0), None);
        assert_eq!(decode_target(1.0, 0.5, 0.0), None);
        assert_eq!(decode_target(f64::NAN, 0.0, 0.0), None);
        assert_eq!(
            decode_target(2.0, -3.0, 4.0),
            Some(Target::Facility(TilePos::new(-3, 4)))
        );
    }

    /// 平面と建物の中の台数の和は建物の台数で、停めてある台数の和は中核の台数と同じになる。
    #[test]
    fn a_building_shows_its_lot_and_parked_cars() {
        use chizu_core::{CommandLog, replay};
        // 14 日目の昼まで再生すると、職場の建物の中の駐車場にも車が停まっている。
        let log = CommandLog::decode(include_bytes!("../tests/fixtures/town.rec"))
            .expect("記録が読めない");
        let mut world = World::new(0);
        replay(&mut world, &log, 104_400);
        let mut parked = [0; 2];
        for (id, b) in world.buildings().iter() {
            let lot = building_info(&world, id).unwrap().lot;
            assert_eq!(lot.surface + lot.indoor, b.parking_spaces(world.seed()));
            assert!(lot.surface_parked <= lot.surface && lot.indoor_parked <= lot.indoor);
            assert_eq!(
                lot.surface_parked + lot.indoor_parked,
                u64::from(world.trips().lot(id).parked)
            );
            let encoded = encode(inspect(&world, b.area.min));
            assert_eq!(
                encoded[18..22],
                [
                    lot.surface,
                    lot.indoor,
                    lot.surface_parked,
                    lot.indoor_parked
                ]
                .map(|v| v as f64)
            );
            parked[0] += lot.surface_parked;
            parked[1] += lot.indoor_parked;
        }
        assert!(parked.iter().all(|n| *n > 0), "{parked:?}");
    }

    /// 住宅は、自宅の枠の数と、枠を持つ世帯、共同の駐車場を借りた世帯、枠のない世帯の数を出す。
    /// 数はどれも、世帯ごとの枠から数えた値と合う。
    #[test]
    fn a_home_shows_how_its_households_keep_cars() {
        let (mut sim, _guard) = crate::test_town::carless_town(2);
        let world = sim.world();
        let id = homes(world)
            .into_iter()
            .max_by_key(|id| households_in(world, *id))
            .expect("住宅が建たない");
        let at = area_min(world, id);
        let (_, info) = building(world, at);
        let places = info.car_places.expect("住宅の枠の様子がない");
        let spaces = world.buildings().parking_spaces(id);
        assert!(info.occupied > 0 && spaces > 0);
        assert_eq!(
            places.home_spaces, spaces,
            "自宅の枠の数は建物の駐車場の台数"
        );
        // 自宅の枠を 0 にしてあるので、車を持つ世帯が車を持てない
        let owners = |id| {
            let pop = world.population();
            pop.household_ids()
                .filter(|h| pop.home(*h).flatten() == Some(id) && world.owns_car(*h))
                .count() as u64
        };
        assert_eq!(
            (places.home, places.shared, places.none),
            (0, 0, owners(id))
        );
        let out = encode(inspect(world, at));
        assert_eq!(out[13..17], [spaces as f64, 0.0, 0.0, owners(id) as f64]);

        // 駐車場を置いて次の決め直しを過ぎると、借りた世帯は枠を持つ側に移る
        crate::test_town::place_lot(&mut sim, ServiceKind::ParkingLot, 24);
        sim.advance(chizu_core::world::people::MIGRATION_INTERVAL as u32);
        let world = sim.world();
        let (mut shared, mut none, mut housed) = (0, 0, 0);
        for id in homes(world) {
            let (_, info) = building(world, area_min(world, id));
            let p = info.car_places.unwrap();
            let pop = world.population();
            let owners = pop
                .household_ids()
                .filter(|h| pop.home(*h).flatten() == Some(id) && world.owns_car(*h))
                .count() as u64;
            assert_eq!(p.home + p.shared + p.none, owners);
            shared += p.shared;
            none += p.none;
            housed += owners;
        }
        assert_eq!(shared, 12);
        assert_eq!(none + shared, housed);
    }

    /// 共同の駐車場は、供給量ではなく、台数と貸した枠、停まっている台数を出す。
    #[test]
    fn a_shared_lot_shows_spaces_rented_and_parked() {
        let (mut sim, _guard) = crate::test_town::carless_town(1);
        crate::test_town::place_lot(&mut sim, ServiceKind::ParkingLot, 24);
        sim.advance(TICKS_PER_DAY as u32);
        let found = sim.inspect(TilePos::new(24, 9));
        let kind = ServiceKind::ParkingLot;
        assert_eq!(found.len(), INSPECT_LENGTH);
        let lot = sim.world().trips().shared_lot(TilePos::new(23, 8));
        assert_eq!(lot.rented, 12, "枠がすべて借りられていない");
        let parked = f64::from(lot.rented_parked + lot.visitors.parked);
        let visitors = f64::from(lot.visitors.parked + lot.visitors.reserved);
        assert_eq!(
            found[..8],
            [
                2.0,
                f64::from(kind as u8),
                0.0,
                kind.upkeep_per_day().0 as f64,
                12.0,
                12.0,
                parked,
                visitors
            ]
        );
        assert_eq!(found[14..17], [10.0, 0.0, 50.0]);
        sim.submit(Command::SetLotFee {
            at: TilePos::new(24, 9),
            fee: Some(0),
        })
        .unwrap();
        assert_eq!(sim.inspect(TilePos::new(24, 9))[14..17], [0.0, 1.0, 50.0]);
        // 発電所は、供給量を出し、台数の欄は空
        let plant = sim.inspect(TilePos::new(16, 8));
        assert_eq!(plant[2], ServiceKind::PowerPlant.capacity() as f64);
        assert_eq!(plant[4..8], [-1.0; 4]);
    }

    /// 診療所は受け持っている住民の数を、住宅は医療の届き方を出す。
    #[test]
    fn a_clinic_shows_the_people_it_serves() {
        let (mut sim, _guard) = crate::test_town::carless_town(1);
        let house = area_min(sim.world(), homes(sim.world())[0]);
        assert_eq!(sim.inspect(house)[26], 0.0);
        crate::test_town::place_lot(&mut sim, ServiceKind::Clinic, 28);
        let found = sim.inspect(TilePos::new(28, 9));
        let clinic = ServiceKind::Clinic.public().unwrap();
        let people = sim.world().housed_citizens();
        assert!(people > 0);
        assert_eq!(
            found[17..20],
            [people, clinic.capacity, clinic.reach].map(|v| v as f64)
        );
        assert_eq!(sim.inspect(house)[26], 100.0);
        // ほかの施設の受け持ちの欄は空
        assert_eq!(sim.inspect(TilePos::new(16, 8))[17..20], [-1.0; 3]);
    }

    /// 駅は、待っている人、乗り降りの数、徒歩圏の世帯、止まる路線を出す。識別子で引き直せる。
    #[test]
    fn a_station_shows_its_waiting_riders_catchment_and_lines() {
        let mut sim = Sim::new(0);
        sim.submit(road((0, 10), (70, 10))).unwrap();
        for x in [12, 62] {
            sim.submit(Command::PlaceBuilding {
                kind: ServiceKind::Station,
                at: TilePos::new(x, 9),
                rotation: 2,
            })
            .unwrap();
        }
        sim.submit(Command::BuildRail {
            from: TilePos::new(12, 8),
            to: TilePos::new(53, 8),
        })
        .unwrap();
        let ids: Vec<_> = sim.world().rail().stations().map(|(id, _)| id).collect();
        sim.submit(Command::CreateLine {
            from: ids[0],
            to: ids[1],
        })
        .unwrap();
        let line = sim.world().rail().lines().next().unwrap().0;
        let found = sim.inspect(TilePos::new(12, 8));
        assert_eq!(found.len(), INSPECT_LENGTH);
        assert_eq!(found[0], 3.0);
        // 待つ人も乗り降りもなく、徒歩圏に世帯もなく、路線は 1 本
        assert_eq!(found[1..7], [0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(found[7], 1.0);
        assert_eq!(found[8], f64::from(line.index));
        assert_eq!(found[9], -1.0);
        // 歩いて着いた人はまだいないので、歩いた時間は -1、ずれは 0
        assert_eq!(found[18..22], [0.0, -1.0, 0.0, 0.0]);
        // 識別子（最後の 2 つ）で引き直すと同じ答えになる
        let again = sim.inspect_target(
            found[0],
            found[INSPECT_LENGTH - 2],
            found[INSPECT_LENGTH - 1],
        );
        assert_eq!(again, found);
        // 駅のない所は空
        assert!(sim.inspect(TilePos::new(40, 30)).is_empty());
    }

    /// バス停は、駅と同じ数を出す。停まるマスを押しても、識別子でも引ける。
    #[test]
    fn a_bus_stop_is_inspected_like_a_station() {
        let mut sim = Sim::new(0);
        sim.submit(road((0, 10), (70, 10))).unwrap();
        let (from, to) = (TilePos::new(8, 10), TilePos::new(50, 10));
        sim.submit(Command::CreateBusLine { from, to }).unwrap();
        let (stop, _) = sim.world().rail().bus_stops().next().unwrap();
        let line = sim.world().rail().bus_lines().next().unwrap().0;
        let found = sim.inspect(from);
        assert_eq!((found[0], found[4]), (3.0, 0.0));
        assert_eq!(found[7..10], [1.0, f64::from(line.index), -1.0]);
        let id = [stop.index.into(), stop.generation.into()];
        assert_eq!(found[INSPECT_LENGTH - 2..], id);
        assert_eq!(sim.inspect_target(3.0, id[0], id[1]), found);
        let detail = crate::inspect_station::encode(sim.world(), stop);
        assert_eq!(detail[..4], [8.0, 10.0, 9.0, 11.0]);
        // となりのマスは道路である
        assert_eq!(sim.inspect(TilePos::new(12, 10))[0], 4.0);
        sim.submit(Command::RemoveLine { line }).unwrap();
        assert!(sim.inspect_target(3.0, id[0], id[1]).is_empty());
    }
}
