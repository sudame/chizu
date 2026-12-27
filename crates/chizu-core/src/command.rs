//! プレイヤーの操作を表すコマンド。
//!
//! 画面からの操作はすべて [`Command`] に直して中核へ渡す。値が受け付ける範囲にあるかは
//! [`Command::validate`] で確かめる。受け渡しの層も記録もこの関数を呼ぶので、
//! 範囲の決まりはここにしか書かない。
//!
//! 種類を表す enum の値は記録ファイルに書く番号である。既存の値を変えると古い記録が
//! 読めなくなるので、足すときは新しい値を使う。

use core::fmt;
use serde::{Deserialize, Serialize};

use crate::clock::TICKS_PER_SECOND_AT_NORMAL_SPEED;
use crate::network::{Line, MAX_ROAD_TILES};
use crate::policy::Policy;
use crate::rail::line::MAX_LINE_TRAINS;
use crate::rail::{LineId, MAX_FARE, StationId};
use crate::service::MAX_FACILITY_LEVEL;
use crate::tile::{ChunkCoord, TilePos, TileRect, WORLD_LIMIT};
use crate::zone::{MAX_ZONE_SIDE, rect_size};

/// 道路の種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum RoadKind {
    /// 片側 1 車線。
    Small = 1,
    /// 片側 2 車線。
    Medium = 2,
    /// 片側 3 車線。
    Large = 3,
    /// バス通り。片側 2 車線で、道路の端の車線は路線バスだけが走る。
    Bus = 4,
}

impl RoadKind {
    pub fn from_code(code: u8) -> Option<RoadKind> {
        match code {
            1 => Some(RoadKind::Small),
            2 => Some(RoadKind::Medium),
            3 => Some(RoadKind::Large),
            4 => Some(RoadKind::Bus),
            _ => None,
        }
    }
}

/// 区画の種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum ZoneKind {
    Residential = 1,
    Commercial = 2,
    Industrial = 3,
    Office = 4,
}

impl ZoneKind {
    pub const ALL: [ZoneKind; 4] = [
        ZoneKind::Residential,
        ZoneKind::Commercial,
        ZoneKind::Industrial,
        ZoneKind::Office,
    ];

    pub fn from_code(code: u8) -> Option<ZoneKind> {
        match code {
            1 => Some(ZoneKind::Residential),
            2 => Some(ZoneKind::Commercial),
            3 => Some(ZoneKind::Industrial),
            4 => Some(ZoneKind::Office),
            _ => None,
        }
    }

    /// `ALL` の中での位置。区画ごとの表の添え字に使う。
    pub fn index(self) -> usize {
        self as usize - 1
    }
}

/// 低密度の住宅が上がれる段階の上限。戸建ての段階（1〜2）で止め、集合住宅には上がらない。
pub const LOW_DENSITY_MAX_LEVEL: u8 = 2;

/// 塗る区画の種類。マスと建物はこれを持つ。税率、需要、職場、街の数字の表は [`ZoneKind`] で引く。
///
/// 番号と並びは [`ZoneKind`] とそろえ、低密度の住宅を最後に足した。低密度を塗らない街では、
/// 状態ハッシュもスナップショットのバイト列も、`ZoneKind` で持っていたときと変わらない。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum Zone {
    /// 高密度の住宅。段階 5 まで上がる。
    Residential = 1,
    Commercial = 2,
    Industrial = 3,
    Office = 4,
    /// 低密度の住宅。一軒家と私道の敷地が建ち、段階 [`LOW_DENSITY_MAX_LEVEL`] で止まる。
    ResidentialLow = 5,
}

/// 区画の密度。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    Low,
    High,
}

impl Zone {
    pub const ALL: [Zone; 5] = [
        Zone::Residential,
        Zone::Commercial,
        Zone::Industrial,
        Zone::Office,
        Zone::ResidentialLow,
    ];

    pub fn from_code(code: u8) -> Option<Zone> {
        match code {
            1 => Some(Zone::Residential),
            2 => Some(Zone::Commercial),
            3 => Some(Zone::Industrial),
            4 => Some(Zone::Office),
            5 => Some(Zone::ResidentialLow),
            _ => None,
        }
    }

    /// 税、需要、職場、街の数字で使う大きな種類。住宅の 2 つは [`ZoneKind::Residential`] である。
    pub fn kind(self) -> ZoneKind {
        match self {
            Zone::Residential | Zone::ResidentialLow => ZoneKind::Residential,
            Zone::Commercial => ZoneKind::Commercial,
            Zone::Industrial => ZoneKind::Industrial,
            Zone::Office => ZoneKind::Office,
        }
    }

    /// 密度。低密度の住宅だけが [`Density::Low`] である。
    pub fn density(self) -> Density {
        match self {
            Zone::ResidentialLow => Density::Low,
            Zone::Residential | Zone::Commercial | Zone::Industrial | Zone::Office => Density::High,
        }
    }

    /// 上がれる段階の上限。
    pub fn max_level(self) -> u8 {
        match self.density() {
            Density::Low => LOW_DENSITY_MAX_LEVEL,
            Density::High => crate::building::MAX_LEVEL,
        }
    }
}

impl From<ZoneKind> for Zone {
    /// 大きな種類の区画。住宅は高密度になる。
    fn from(kind: ZoneKind) -> Zone {
        match kind {
            ZoneKind::Residential => Zone::Residential,
            ZoneKind::Commercial => Zone::Commercial,
            ZoneKind::Industrial => Zone::Industrial,
            ZoneKind::Office => Zone::Office,
        }
    }
}

/// プレイヤーが置く公共の建物の種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum ServiceKind {
    PowerPlant = 1,
    WaterPump = 2,
    /// 平面の共同の駐車場。
    ParkingLot = 3,
    /// 共同の駐車場ビル（立体駐車場）。
    ParkingGarage = 4,
    /// 鉄道の駅。置くのは施設と同じ `PlaceBuilding` だが、施設の一覧には入れず、線路の網（`Rail`）に持つ。
    Station = 5,
    /// 小さな公園。
    SmallPark = 6,
    /// 大きな公園。
    LargePark = 7,
    /// 診療所。
    Clinic = 8,
    /// 病院。
    Hospital = 9,
    /// ゴミの埋立地。
    Landfill = 10,
    /// ゴミを燃やす清掃工場。
    Incinerator = 11,
    /// 小さな学校。
    SmallSchool = 12,
    /// 大きな学校。
    LargeSchool = 13,
    /// 消防分署。
    FireHouse = 14,
    /// 消防署。
    FireStation = 15,
    /// 交番。
    PoliceBox = 16,
    /// 警察署。
    PoliceStation = 17,
    /// 名所：植物園。
    BotanicalGarden = 18,
    /// 名所：展望タワー。
    ObservationTower = 19,
    /// 名所：大学。
    University = 20,
    /// 名所：見本市会場。
    ExhibitionHall = 21,
}

impl ServiceKind {
    pub fn from_code(code: u8) -> Option<ServiceKind> {
        match code {
            1 => Some(ServiceKind::PowerPlant),
            2 => Some(ServiceKind::WaterPump),
            3 => Some(ServiceKind::ParkingLot),
            4 => Some(ServiceKind::ParkingGarage),
            5 => Some(ServiceKind::Station),
            6 => Some(ServiceKind::SmallPark),
            7 => Some(ServiceKind::LargePark),
            8 => Some(ServiceKind::Clinic),
            9 => Some(ServiceKind::Hospital),
            10 => Some(ServiceKind::Landfill),
            11 => Some(ServiceKind::Incinerator),
            12 => Some(ServiceKind::SmallSchool),
            13 => Some(ServiceKind::LargeSchool),
            14 => Some(ServiceKind::FireHouse),
            15 => Some(ServiceKind::FireStation),
            16 => Some(ServiceKind::PoliceBox),
            17 => Some(ServiceKind::PoliceStation),
            18 => Some(ServiceKind::BotanicalGarden),
            19 => Some(ServiceKind::ObservationTower),
            20 => Some(ServiceKind::University),
            21 => Some(ServiceKind::ExhibitionHall),
            _ => None,
        }
    }
}

/// 道路網のノードの ID。添え字と、使い回したことを見分ける世代の組である。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NodeId {
    pub index: u32,
    pub generation: u16,
}

/// ノードから出ていく腕の向き。マスの x の正の向きを東、y の正の向きを南とし、東から南回りに 45 度ずつ並べる。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum Heading {
    E = 0,
    SE = 1,
    S = 2,
    SW = 3,
    W = 4,
    NW = 5,
    N = 6,
    NE = 7,
}

impl Heading {
    pub const ALL: [Heading; 8] = [
        Heading::E,
        Heading::SE,
        Heading::S,
        Heading::SW,
        Heading::W,
        Heading::NW,
        Heading::N,
        Heading::NE,
    ];

    pub fn from_code(code: u8) -> Option<Heading> {
        Heading::ALL.get(usize::from(code)).copied()
    }

    /// 1 歩の向き。x と y はそれぞれ -1、0、1 のどれかである。
    pub fn step(self) -> (i64, i64) {
        match self {
            Heading::E => (1, 0),
            Heading::SE => (1, 1),
            Heading::S => (0, 1),
            Heading::SW => (-1, 1),
            Heading::W => (-1, 0),
            Heading::NW => (-1, -1),
            Heading::N => (0, -1),
            Heading::NE => (1, -1),
        }
    }

    /// 1 歩の向き `step` の向き。8 方向でなければ `None`。
    pub fn of_step(step: (i64, i64)) -> Option<Heading> {
        Heading::ALL.into_iter().find(|h| h.step() == step)
    }
}

/// 移動の計算の細かさ（`docs/design.md` の 3.1）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Detail {
    /// 移動体が車線を走る、細かい計算。
    #[default]
    Fine,
    /// 車がリンクの待ち行列を移っていく、区間の計算。
    Links,
    /// 出発のときに着く tick まで決める、一括の計算。
    Whole,
}

/// シミュレーションの速度。等速の何倍で回すかを表す。
///
/// 一時停止は tick を進めないだけなので、速度には含めない。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SimSpeed(u16);

impl SimSpeed {
    pub const NORMAL: SimSpeed = SimSpeed(1);
    /// 最高速。1 日を 5 秒で回す。
    pub const MAX: SimSpeed = SimSpeed(288);

    /// 1 秒に進める tick 数がこれを超える速さでは、移動を細かい計算で回さない（`docs/design.md` の 3.1）。
    pub const FINE_MAX_TICKS_PER_SECOND: u32 = 120;

    /// 1 秒に進める tick 数がこれを超える速さでは、移動を一括の計算で回す。
    pub const LINKS_MAX_TICKS_PER_SECOND: u32 = 360;

    /// この速さで、移動をどの計算で回すか。
    pub fn detail(self) -> Detail {
        let rate = self.ticks_per_second();
        if rate <= SimSpeed::FINE_MAX_TICKS_PER_SECOND {
            Detail::Fine
        } else if rate <= SimSpeed::LINKS_MAX_TICKS_PER_SECOND {
            Detail::Links
        } else {
            Detail::Whole
        }
    }

    /// 等速の `multiplier` 倍。`1..=288` の外なら `None`。
    pub fn new(multiplier: u16) -> Option<SimSpeed> {
        (SimSpeed::NORMAL.0..=SimSpeed::MAX.0)
            .contains(&multiplier)
            .then_some(SimSpeed(multiplier))
    }

    pub fn multiplier(self) -> u16 {
        self.0
    }

    /// 実時間の 1 秒で進める tick 数。
    pub fn ticks_per_second(self) -> u32 {
        u32::from(self.0) * TICKS_PER_SECOND_AT_NORMAL_SPEED
    }
}

impl Default for SimSpeed {
    fn default() -> Self {
        SimSpeed::NORMAL
    }
}

/// 税率の上限（‰）。
pub const MAX_TAX_PERMILLE: u16 = 300;

/// 共同の駐車場の料金の上限（借りた枠 1 つあたりの 1 日の額）。
pub const MAX_PARKING_FEE: u16 = 50;

/// プレイヤーの操作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    BuildRoad {
        from: TilePos,
        to: TilePos,
        kind: RoadKind,
    },
    Bulldoze {
        area: TileRect,
    },
    /// 長方形の中の、塗れるマスに区画を塗る。`zone` が `None` なら区画を消す。
    PaintZone {
        area: TileRect,
        zone: Option<Zone>,
    },
    /// 公共の施設を置く。`at` は道路に面する角のマスで、`rotation` は 0〜3 で
    /// `at` から道路へ向かう向き（上、右、下、左）を表す。敷地は `at` から道路と反対へ延びる。
    PlaceBuilding {
        kind: ServiceKind,
        at: TilePos,
        rotation: u8,
    },
    SetSignal {
        node: NodeId,
        on: bool,
    },
    /// 交差点 `node` の、向き `arm` の腕の横断歩道を戻す（`on` が `true`）か、外す。
    SetCrosswalk {
        node: NodeId,
        arm: Heading,
        on: bool,
    },
    /// 交差点 `node` へ向き `arm` の腕から入る車のために、停止線の手前に右折レーンを足す（`on` が `true`）か、なくす。
    SetTurnLane {
        node: NodeId,
        arm: Heading,
        on: bool,
    },
    BuyChunk {
        coord: ChunkCoord,
    },
    /// 区画の種類ごとの税率を ‰ で決める。`0..=MAX_TAX_PERMILLE` の外は受け付けない。
    SetTaxRate {
        zone: ZoneKind,
        permille: u16,
    },
    SetSimSpeed {
        speed: SimSpeed,
    },
    /// 共同の駐車場の料金（借りた枠 1 つあたりの 1 日の額）を、街で 1 つ決める。`0..=MAX_PARKING_FEE` の外は受け付けない。
    SetParkingFee {
        fee: u16,
    },
    /// `from` から `to` への直線と同じ 1 歩を通る道路の区間を、区間ごと `kind` の種類に変える。
    /// 上げるのにも下げるのにも使う。形とノードは変えない。高速道路は変えない。
    UpgradeRoad {
        from: TilePos,
        to: TilePos,
        kind: RoadKind,
    },
    /// `from` から `to` への直線と同じ 1 歩を通る道路の区間を、区間ごと、`from` から `to` への一方通行にする
    /// （`on` が `true`）か、両方の向きに通すように戻す。道幅と車線の合計の本数は変えず、歩く人はどちらへも歩ける。
    /// 費用はかからない。高速道路は変えない。
    SetOneWay {
        from: TilePos,
        to: TilePos,
        on: bool,
    },
    /// `from` から `to` へ、複線の線路を引く。直線の形と長さの上限は道路と同じである。
    BuildRail {
        from: TilePos,
        to: TilePos,
    },
    /// `from` から `to` へ、複線の線路を高架で引く。端が地上の線路や駅に重なれば、そこを坂にしてつなぐ。
    BuildElevatedRail {
        from: TilePos,
        to: TilePos,
    },
    /// 駅 `from` から駅 `to` への路線を作る。列車の本数は 0 で始める。
    CreateLine {
        from: StationId,
        to: StationId,
    },
    /// 路線 `line` の終点の先に駅 `station` を足す。最初の駅を指せば環状の路線にする。
    ExtendLine {
        line: LineId,
        station: StationId,
    },
    /// 路線 `line` の `after_index` 番目（0 始まり）の駅の次に、駅 `station` を挿す。環状の路線にも挿せる。
    /// `after_index` が駅の並びの外なら断る。
    InsertLineStation {
        line: LineId,
        after_index: u8,
        station: StationId,
    },
    /// 道路のマス `from` と `to` のそばにバス停を置き、そのあいだを往復するバスの路線を作る。近くにバス停か駅があれば、
    /// 新しく置かずにそれを使う。
    CreateBusLine {
        from: TilePos,
        to: TilePos,
    },
    /// バスの路線 `line` の終点の先に、道路のマス `at` のそばのバス停か駅を足す。最初の停留所を指せば環状の路線にする。
    ExtendBusLine {
        line: LineId,
        at: TilePos,
    },
    /// バスの停留所 `stop` を、道路のマス `at` のそばへ動かす。停まるバスの路線は、みな新しい所に停まる。`at` の近くに
    /// ほかのバス停か駅があれば、そこにまとめる。`stop` が駅なら、バスだけがほかの所へ移る。
    MoveBusStop {
        stop: StationId,
        at: TilePos,
    },
    /// バスの路線 `line` の `after_index` 番目（0 始まり）の停留所の次に、道路のマス `at` のそばのバス停か駅を挿す。
    InsertBusStop {
        line: LineId,
        after_index: u8,
        at: TilePos,
    },
    /// 停留所 `stop` を、停まるすべてのバスの路線から抜く。
    RemoveBusStop {
        stop: StationId,
    },
    /// 路線をなくす。走っている列車も消える。鉄道とバスのどちらの路線も指せる。
    RemoveLine {
        line: LineId,
    },
    /// 路線を走らせる列車かバスの本数を決める。`0..=MAX_LINE_TRAINS` の外は受け付けない。
    SetLineTrains {
        line: LineId,
        trains: u8,
    },
    /// 鉄道とバスの街の運賃（1 回の乗車の額）を決める。自分の運賃を決めた路線（[`Command::SetLineFare`]）には効かない。
    /// `0..=MAX_FARE` の外は受け付けない。
    SetFare {
        fare: u16,
    },
    /// 路線 `line` の運賃を決める。`None` なら街の運賃（[`Command::SetFare`]）に従わせる。鉄道とバスのどちらの路線も
    /// 指せる。`0..=MAX_FARE` の外は受け付けない。
    SetLineFare {
        line: LineId,
        fare: Option<u16>,
    },
    /// マス `at` を敷地に含む発電所か浄水場を、同じ敷地のまま段 `level` に上げる。`level` はいまの段の 1 つ上で指す。
    /// 上げた先の段で指すので、同じコマンドが 2 度届いても 2 段は上がらない。
    UpgradeFacility {
        at: TilePos,
        level: u8,
    },
    /// マス `at` を敷地に含む共同の駐車場の料金（借りた枠 1 つの 1 日の額）を決める。`None` なら街の料金
    /// （[`Command::SetParkingFee`]）に従わせる。`0..=MAX_PARKING_FEE` の外は受け付けない。
    SetLotFee {
        at: TilePos,
        fee: Option<u16>,
    },
    /// 街の政策を入れるか（`on` が真）、切る。
    SetPolicy {
        policy: Policy,
        on: bool,
    },
    /// 街が借りている額を `amount` にする。いまより多ければ借り、少なければ所持金から返す。上限は人口の
    /// マイルストーンで決まる（[`crate::world::loan`]）。
    SetLoan {
        amount: u32,
    },
}

/// コマンドの値が受け付ける範囲の外にある。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvalidCommand {
    /// マスかチャンクが、コマンドで指せる範囲（`WORLD_LIMIT`）の外にある。
    OutOfWorld,
    /// 建物の向きが 0〜3 の外にある。
    BadRotation(u8),
    /// 長方形の `min` が `max` を超えている。
    UnorderedRect(TileRect),
    /// 税率が `MAX_TAX_PERMILLE` を超えている。
    TaxRateTooHigh(u16),
    /// 駐車場の料金が `MAX_PARKING_FEE` を超えている。
    ParkingFeeTooHigh(u16),
    /// 区画を塗る長方形の辺が `MAX_ZONE_SIDE` マスより長い。
    ZoneAreaTooLarge(TileRect),
    /// 道路の始点と終点が同じマスである。
    ZeroLengthRoad(TilePos),
    /// 道路が縦横と 45 度の斜めのどれでもない。
    RoadNotStraight { from: TilePos, to: TilePos },
    /// 道路が `MAX_ROAD_TILES` マスより長い。
    RoadTooLong { from: TilePos, to: TilePos },
    /// 路線の列車の本数が `MAX_LINE_TRAINS` を超えている。
    TooManyTrains(u8),
    /// 運賃が `MAX_FARE` を超えている。
    FareTooHigh(u16),
    /// 施設の段が、上げられる段（`2..=MAX_FACILITY_LEVEL`）の外にある。
    BadFacilityLevel(u8),
}

impl fmt::Display for InvalidCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InvalidCommand::UnorderedRect(r) => write!(
                f,
                "長方形の角の順番が逆になっている：min ({}, {})、max ({}, {})",
                r.min.x, r.min.y, r.max.x, r.max.y
            ),
            InvalidCommand::TaxRateTooHigh(p) => {
                write!(f, "税率 {p}‰ は上限の {MAX_TAX_PERMILLE}‰ を超えている")
            }
            InvalidCommand::ParkingFeeTooHigh(fee) => {
                write!(
                    f,
                    "駐車場の料金 {fee} は上限の {MAX_PARKING_FEE} を超えている"
                )
            }
            InvalidCommand::BadRotation(r) => write!(f, "建物の向き {r} は 0 から 3 の外にある"),
            InvalidCommand::OutOfWorld => {
                write!(f, "マスの座標の絶対値が上限の {WORLD_LIMIT} を超えている")
            }
            InvalidCommand::ZoneAreaTooLarge(r) => write!(
                f,
                "区画を塗る長方形 ({}, {})〜({}, {}) の辺が上限の {MAX_ZONE_SIDE} マスより長い",
                r.min.x, r.min.y, r.max.x, r.max.y
            ),
            InvalidCommand::ZeroLengthRoad(t) => {
                write!(f, "道路の始点と終点が同じマス ({}, {}) である", t.x, t.y)
            }
            InvalidCommand::RoadNotStraight { from, to } => write!(
                f,
                "道路 ({}, {}) → ({}, {}) が縦横と 45 度の斜めのどれでもない",
                from.x, from.y, to.x, to.y
            ),
            InvalidCommand::RoadTooLong { from, to } => write!(
                f,
                "道路 ({}, {}) → ({}, {}) が上限の {MAX_ROAD_TILES} マスより長い",
                from.x, from.y, to.x, to.y
            ),
            InvalidCommand::TooManyTrains(n) => {
                write!(f, "列車の本数 {n} は上限の {MAX_LINE_TRAINS} を超えている")
            }
            InvalidCommand::FareTooHigh(fare) => {
                write!(f, "運賃 {fare} は上限の {MAX_FARE} を超えている")
            }
            InvalidCommand::BadFacilityLevel(level) => {
                write!(
                    f,
                    "施設の段 {level} は 2 から {MAX_FACILITY_LEVEL} の外にある"
                )
            }
        }
    }
}

impl std::error::Error for InvalidCommand {}

impl Command {
    /// コマンドが指すマスとチャンクが、すべて [`WORLD_LIMIT`] の範囲の中か。
    fn in_world(&self) -> bool {
        match *self {
            Command::BuildRoad { from, to, .. }
            | Command::UpgradeRoad { from, to, .. }
            | Command::SetOneWay { from, to, .. }
            | Command::BuildRail { from, to }
            | Command::BuildElevatedRail { from, to }
            | Command::CreateBusLine { from, to } => from.in_world() && to.in_world(),
            Command::Bulldoze { area } | Command::PaintZone { area, .. } => area.in_world(),
            Command::PlaceBuilding { at, .. }
            | Command::UpgradeFacility { at, .. }
            | Command::ExtendBusLine { at, .. }
            | Command::MoveBusStop { at, .. }
            | Command::InsertBusStop { at, .. }
            | Command::SetLotFee { at, .. } => at.in_world(),
            Command::BuyChunk { coord } => coord.in_world(),
            Command::SetSignal { .. }
            | Command::SetCrosswalk { .. }
            | Command::SetTurnLane { .. }
            | Command::SetTaxRate { .. }
            | Command::SetParkingFee { .. }
            | Command::SetSimSpeed { .. }
            | Command::CreateLine { .. }
            | Command::ExtendLine { .. }
            | Command::InsertLineStation { .. }
            | Command::RemoveBusStop { .. }
            | Command::RemoveLine { .. }
            | Command::SetLineTrains { .. }
            | Command::SetFare { .. }
            | Command::SetLineFare { .. }
            | Command::SetPolicy { .. }
            | Command::SetLoan { .. } => true,
        }
    }

    /// 値が受け付ける範囲にあるか。範囲の外のコマンドは記録せず、適用もしない。
    pub fn validate(&self) -> Result<(), InvalidCommand> {
        if !self.in_world() {
            return Err(InvalidCommand::OutOfWorld);
        }
        match *self {
            Command::Bulldoze { area } => {
                if area.is_ordered() {
                    Ok(())
                } else {
                    Err(InvalidCommand::UnorderedRect(area))
                }
            }
            Command::PaintZone { area, .. } => {
                if !area.is_ordered() {
                    return Err(InvalidCommand::UnorderedRect(area));
                }
                match rect_size(area) {
                    Some((w, h)) if w <= MAX_ZONE_SIDE && h <= MAX_ZONE_SIDE => Ok(()),
                    _ => Err(InvalidCommand::ZoneAreaTooLarge(area)),
                }
            }
            Command::SetTaxRate { permille, .. } => {
                if permille <= MAX_TAX_PERMILLE {
                    Ok(())
                } else {
                    Err(InvalidCommand::TaxRateTooHigh(permille))
                }
            }
            Command::SetLotFee { fee: None, .. } => Ok(()),
            Command::SetParkingFee { fee } | Command::SetLotFee { fee: Some(fee), .. } => {
                if fee <= MAX_PARKING_FEE {
                    Ok(())
                } else {
                    Err(InvalidCommand::ParkingFeeTooHigh(fee))
                }
            }
            Command::BuildRoad { from, to, .. }
            | Command::UpgradeRoad { from, to, .. }
            | Command::SetOneWay { from, to, .. }
            | Command::BuildRail { from, to }
            | Command::BuildElevatedRail { from, to } => Line::between(from, to).map(|_| ()),
            Command::PlaceBuilding { rotation, .. } => {
                if rotation <= 3 {
                    Ok(())
                } else {
                    Err(InvalidCommand::BadRotation(rotation))
                }
            }
            Command::SetLineTrains { trains, .. } => {
                if trains <= MAX_LINE_TRAINS {
                    Ok(())
                } else {
                    Err(InvalidCommand::TooManyTrains(trains))
                }
            }
            Command::SetLineFare { fare: None, .. } => Ok(()),
            Command::SetFare { fare }
            | Command::SetLineFare {
                fare: Some(fare), ..
            } => {
                if fare <= MAX_FARE {
                    Ok(())
                } else {
                    Err(InvalidCommand::FareTooHigh(fare))
                }
            }
            Command::UpgradeFacility { level, .. } => {
                if (2..=MAX_FACILITY_LEVEL).contains(&level) {
                    Ok(())
                } else {
                    Err(InvalidCommand::BadFacilityLevel(level))
                }
            }
            // 種類の enum と `SimSpeed` は、型そのものが範囲の外の値を持てない。ID はどの値も指せる（ないものは断る）。
            Command::SetSignal { .. }
            | Command::SetCrosswalk { .. }
            | Command::SetTurnLane { .. }
            | Command::BuyChunk { .. }
            | Command::SetSimSpeed { .. }
            | Command::CreateLine { .. }
            | Command::ExtendLine { .. }
            | Command::InsertLineStation { .. }
            | Command::CreateBusLine { .. }
            | Command::ExtendBusLine { .. }
            | Command::MoveBusStop { .. }
            | Command::InsertBusStop { .. }
            | Command::RemoveBusStop { .. }
            | Command::RemoveLine { .. }
            | Command::SetPolicy { .. }
            | Command::SetLoan { .. } => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_kind_all_matches_the_index_and_every_variant() {
        for (i, zone) in ZoneKind::ALL.iter().enumerate() {
            assert_eq!(zone.index(), i);
            assert_eq!(ZoneKind::from_code(*zone as u8), Some(*zone));
        }
        // 種類を足したら、ここの match がコンパイルできなくなり、ALL にも足すことを思い出させる。
        let count = |z: ZoneKind| match z {
            ZoneKind::Residential
            | ZoneKind::Commercial
            | ZoneKind::Industrial
            | ZoneKind::Office => 4,
        };
        assert_eq!(ZoneKind::ALL.len(), count(ZoneKind::Office));
    }

    #[test]
    fn sim_speed_spans_one_day_in_24_minutes_to_5_seconds() {
        use crate::clock::TICKS_PER_DAY;
        assert_eq!(SimSpeed::NORMAL.ticks_per_second(), 5);
        assert_eq!(
            TICKS_PER_DAY / u64::from(SimSpeed::NORMAL.ticks_per_second()),
            24 * 60
        );
        assert_eq!(SimSpeed::MAX.ticks_per_second(), 1_440);
        assert_eq!(
            TICKS_PER_DAY / u64::from(SimSpeed::MAX.ticks_per_second()),
            5
        );
        assert_eq!(SimSpeed::new(0), None);
        assert_eq!(SimSpeed::new(289), None);
    }

    #[test]
    fn validate_checks_ranges() {
        let rect = TileRect {
            min: TilePos::new(1, 0),
            max: TilePos::new(0, 0),
        };
        assert_eq!(
            Command::Bulldoze { area: rect }.validate(),
            Err(InvalidCommand::UnorderedRect(rect))
        );
        let zone = ZoneKind::Office;
        let paint = |area| {
            Command::PaintZone {
                area,
                zone: Some(Zone::from(zone)),
            }
            .validate()
        };
        assert_eq!(paint(rect), Err(InvalidCommand::UnorderedRect(rect)));
        let ok = TileRect::from_corners(rect.min, rect.max);
        assert_eq!(paint(ok), Ok(()));
        let side = MAX_ZONE_SIDE as i64;
        let max = TileRect::from_corners(TilePos::new(0, 0), TilePos::new(side - 1, side - 1));
        assert_eq!(paint(max), Ok(()));
        let wide = TileRect::from_corners(TilePos::new(0, 0), TilePos::new(side, 0));
        assert_eq!(paint(wide), Err(InvalidCommand::ZoneAreaTooLarge(wide)));
        let huge = TileRect::from_corners(TilePos::new(i64::MIN, 0), TilePos::new(i64::MAX, 0));
        assert_eq!(paint(huge), Err(InvalidCommand::OutOfWorld));
        let clear = Command::PaintZone {
            area: ok,
            zone: None,
        };
        assert_eq!(clear.validate(), Ok(()));
        let tax = |permille| Command::SetTaxRate { zone, permille }.validate();
        assert_eq!(tax(MAX_TAX_PERMILLE), Ok(()));
        assert_eq!(
            tax(MAX_TAX_PERMILLE + 1),
            Err(InvalidCommand::TaxRateTooHigh(MAX_TAX_PERMILLE + 1))
        );
        let fee = |fee| Command::SetParkingFee { fee }.validate();
        assert_eq!(fee(0), Ok(()));
        assert_eq!(fee(MAX_PARKING_FEE), Ok(()));
        assert_eq!(
            fee(MAX_PARKING_FEE + 1),
            Err(InvalidCommand::ParkingFeeTooHigh(MAX_PARKING_FEE + 1))
        );
    }

    #[test]
    fn validate_checks_road_shape() {
        let road = |fx, fy, tx, ty| {
            let (from, to) = (TilePos::new(fx, fy), TilePos::new(tx, ty));
            let kind = RoadKind::Small;
            Command::BuildRoad { from, to, kind }.validate()
        };
        let max = MAX_ROAD_TILES as i64;
        for ok in [
            (0, 0, 5, 0),
            (0, 0, 0, -5),
            (3, 3, -2, -2),
            (0, 0, max, -max),
        ] {
            assert_eq!(road(ok.0, ok.1, ok.2, ok.3), Ok(()), "{ok:?}");
        }
        let at = |x, y| TilePos::new(x, y);
        assert_eq!(
            road(1, 2, 1, 2),
            Err(InvalidCommand::ZeroLengthRoad(at(1, 2)))
        );
        assert_eq!(
            road(0, 0, 2, 1),
            Err(InvalidCommand::RoadNotStraight {
                from: at(0, 0),
                to: at(2, 1)
            })
        );
        assert!(matches!(
            road(0, 0, max + 1, 0),
            Err(InvalidCommand::RoadTooLong { .. })
        ));
        // 種類を変える直線も、道路を引く直線と同じ決まりで確かめる。
        let upgrade = |fx, fy, tx, ty| {
            let (from, to) = (TilePos::new(fx, fy), TilePos::new(tx, ty));
            let kind = RoadKind::Large;
            Command::UpgradeRoad { from, to, kind }.validate()
        };
        assert_eq!(upgrade(3, 3, -2, -2), Ok(()));
        assert_eq!(upgrade(1, 2, 1, 2), road(1, 2, 1, 2));
        assert_eq!(upgrade(0, 0, 2, 1), road(0, 0, 2, 1));
        assert_eq!(upgrade(0, 0, max + 1, 0), road(0, 0, max + 1, 0));
        assert_eq!(upgrade(-3, 0, i64::MAX, 0), Err(InvalidCommand::OutOfWorld));
        // 線路も道路と同じ直線の決まりで確かめる。
        let rail = |fx, fy, tx, ty| {
            let (from, to) = (TilePos::new(fx, fy), TilePos::new(tx, ty));
            Command::BuildRail { from, to }.validate()
        };
        assert_eq!(rail(3, 3, -2, -2), Ok(()));
        assert_eq!(rail(1, 2, 1, 2), road(1, 2, 1, 2));
        assert_eq!(rail(0, 0, 2, 1), road(0, 0, 2, 1));
        assert_eq!(rail(0, 0, max + 1, 0), road(0, 0, max + 1, 0));
        assert_eq!(rail(-3, 0, i64::MAX, 0), Err(InvalidCommand::OutOfWorld));
        for (fx, tx) in [(-3, i64::MAX), (i64::MIN, i64::MAX)] {
            assert_eq!(
                road(fx, 0, tx, 0),
                Err(InvalidCommand::OutOfWorld),
                "{fx} → {tx}"
            );
        }
    }

    #[test]
    fn validate_keeps_commands_inside_the_world() {
        let lim = WORLD_LIMIT;
        let at = |x, y| TilePos::new(x, y);
        let rect = |a, b| TileRect::from_corners(a, b);
        let edge = rect(at(lim - 5, -lim), at(lim, -lim + 5));
        let over = rect(at(lim - 5, 0), at(lim + 1, 0));
        let road = |from, to| Command::BuildRoad {
            from,
            to,
            kind: RoadKind::Small,
        };
        let chunk = |cx| Command::BuyChunk {
            coord: ChunkCoord::new(cx, 0),
        };
        let paint = |area| Command::PaintZone { area, zone: None };
        let place = |at| Command::PlaceBuilding {
            kind: ServiceKind::PowerPlant,
            at,
            rotation: 0,
        };
        let chunk_lim = (lim / 64) as i32;
        for ok in [
            road(at(lim - 3, 0), at(lim, 0)),
            Command::Bulldoze { area: edge },
            paint(edge),
            chunk(chunk_lim - 1),
            chunk(-chunk_lim),
            place(at(-lim, lim)),
        ] {
            assert_eq!(ok.validate(), Ok(()), "{ok:?}");
        }
        for bad in [
            road(at(lim - 3, 0), at(lim + 1, 0)),
            Command::Bulldoze { area: over },
            paint(over),
            chunk(chunk_lim),
            chunk(-chunk_lim - 1),
            place(at(-lim - 1, 0)),
        ] {
            assert_eq!(bad.validate(), Err(InvalidCommand::OutOfWorld), "{bad:?}");
        }
    }
}
