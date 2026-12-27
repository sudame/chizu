//! プレイヤーが置く施設と、電気と水道の供給の判定。
//!
//! 供給の判定は [`evaluate_supply`] の 1 つに閉じ込める。いまの判定は次のとおりである。
//! - 道路網でつながった範囲（連結成分）ごとに、施設の供給量と建物の需要を足す。
//! - 範囲の中の建物を、同じ種類の施設の入口から道路網の上で近い順に並べ、供給量の残りに
//!   収まるあいだ届ける。収まらない建物が出たら、そこから先の建物には届かない。
//!   道のりが同じなら建物の ID の小さい順にする。電気と水道は別々に配る。
//!
//! 道のりは、施設の入口を始点にした多始点の最短距離で求める。道路の向きは見ない。
//! 電気と水道で 1 回ずつ、区間の数を S、建物の数を B として O(S log S + B log B) で済む。
//!
//! 区画に新しい建物が建つのは、その範囲の電気と水道に余りがあるときだけである（[`Headroom`]）。
//! 余りが供給量の 1 割を切ると、新築と段階の上昇を間引き、余りが減るほど間を空ける（[`Headroom::open`]）。
//! 施設のない範囲にも [`UNSUPPLIED_ALLOWANCE`] までは建つので、施設を置く前に家が数軒建つ。

use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use crate::building::{Building, Buildings};
use crate::command::{ServiceKind, ZoneKind};
use crate::environment::Park;
use crate::id::BuildingId;
use crate::network::{Dir, LinkId, Network, SegmentId};
use crate::state_hash::{StateHash, StateHasher};
use crate::tile::{TilePos, TileRect};
use crate::units::Money;

/// 名所。人口のマイルストーンに届くと、街に 1 つだけ建てられる。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Landmark {
    /// 建てられるようになる、人口のマイルストーンの段階。
    pub milestone: u32,
    /// 街にあるあいだ稼ぎが増える区画と、その稼ぎの割合（%）。区画の税収にかかる。
    pub earnings: Option<(ZoneKind, i64)>,
}

impl ServiceKind {
    /// 施設の一覧（`World::facilities`）に入る種類。駅（[`ServiceKind::Station`]）は線路の網に持つので入れない。
    /// 施設の種類ごとの表は、この長さで作り、[`ServiceKind::index`] で引く。
    pub const ALL: [ServiceKind; 20] = [
        ServiceKind::PowerPlant,
        ServiceKind::WaterPump,
        ServiceKind::ParkingLot,
        ServiceKind::ParkingGarage,
        ServiceKind::SmallPark,
        ServiceKind::LargePark,
        ServiceKind::Clinic,
        ServiceKind::Hospital,
        ServiceKind::Landfill,
        ServiceKind::Incinerator,
        ServiceKind::SmallSchool,
        ServiceKind::LargeSchool,
        ServiceKind::FireHouse,
        ServiceKind::FireStation,
        ServiceKind::PoliceBox,
        ServiceKind::PoliceStation,
        ServiceKind::BotanicalGarden,
        ServiceKind::ObservationTower,
        ServiceKind::University,
        ServiceKind::ExhibitionHall,
    ];

    /// 電気と水道を供給する施設。並びは [`ServiceKind::utility_slot`] の順である。
    pub const UTILITIES: [ServiceKind; 2] = [ServiceKind::PowerPlant, ServiceKind::WaterPump];

    /// 共同の駐車場。
    pub const PARKING: [ServiceKind; 2] = [ServiceKind::ParkingLot, ServiceKind::ParkingGarage];

    /// `ALL` の中での位置。施設の種類ごとの表の添え字に使う。駅は `ALL` に入らないので、`ALL.len()` になる。
    pub fn index(self) -> usize {
        match self {
            ServiceKind::PowerPlant => 0,
            ServiceKind::WaterPump => 1,
            ServiceKind::ParkingLot => 2,
            ServiceKind::ParkingGarage => 3,
            ServiceKind::SmallPark => 4,
            ServiceKind::LargePark => 5,
            ServiceKind::Clinic => 6,
            ServiceKind::Hospital => 7,
            ServiceKind::Landfill => 8,
            ServiceKind::Incinerator => 9,
            ServiceKind::SmallSchool => 10,
            ServiceKind::LargeSchool => 11,
            ServiceKind::FireHouse => 12,
            ServiceKind::FireStation => 13,
            ServiceKind::PoliceBox => 14,
            ServiceKind::PoliceStation => 15,
            ServiceKind::BotanicalGarden => 16,
            ServiceKind::ObservationTower => 17,
            ServiceKind::University => 18,
            ServiceKind::ExhibitionHall => 19,
            ServiceKind::Station => ServiceKind::ALL.len(),
        }
    }

    /// 電気なら 0、水道なら 1。ほかの施設は電気も水道も供給しないので `None`。
    pub fn utility_slot(self) -> Option<usize> {
        match self {
            ServiceKind::PowerPlant => Some(0),
            ServiceKind::WaterPump => Some(1),
            ServiceKind::ParkingLot
            | ServiceKind::ParkingGarage
            | ServiceKind::Station
            | ServiceKind::SmallPark
            | ServiceKind::LargePark
            | ServiceKind::Clinic
            | ServiceKind::Hospital
            | ServiceKind::Landfill
            | ServiceKind::Incinerator
            | ServiceKind::SmallSchool
            | ServiceKind::LargeSchool
            | ServiceKind::FireHouse
            | ServiceKind::FireStation
            | ServiceKind::PoliceBox
            | ServiceKind::PoliceStation
            | ServiceKind::BotanicalGarden
            | ServiceKind::ObservationTower
            | ServiceKind::University
            | ServiceKind::ExhibitionHall => None,
        }
    }

    /// 共同の駐車場か。
    pub fn is_parking(self) -> bool {
        self.parking_spaces() > 0
    }

    /// 公園の効き目。公園でなければ `None`。
    pub fn park(self) -> Option<Park> {
        match self {
            ServiceKind::SmallPark => Some(Park {
                green: 40,
                radius: 16,
            }),
            ServiceKind::LargePark => Some(Park {
                green: 100,
                radius: 32,
            }),
            ServiceKind::BotanicalGarden => Some(Park {
                green: 100,
                radius: 80,
            }),
            ServiceKind::PowerPlant
            | ServiceKind::WaterPump
            | ServiceKind::ParkingLot
            | ServiceKind::ParkingGarage
            | ServiceKind::Station
            | ServiceKind::Clinic
            | ServiceKind::Hospital
            | ServiceKind::Landfill
            | ServiceKind::Incinerator
            | ServiceKind::SmallSchool
            | ServiceKind::LargeSchool
            | ServiceKind::FireHouse
            | ServiceKind::FireStation
            | ServiceKind::PoliceBox
            | ServiceKind::PoliceStation
            | ServiceKind::ObservationTower
            | ServiceKind::University
            | ServiceKind::ExhibitionHall => None,
        }
    }

    /// 名所の効き目。名所でなければ `None`。
    pub fn landmark(self) -> Option<Landmark> {
        match self {
            ServiceKind::BotanicalGarden => Some(Landmark {
                milestone: 6,
                earnings: None,
            }),
            ServiceKind::ObservationTower => Some(Landmark {
                milestone: 7,
                earnings: Some((ZoneKind::Commercial, 200)),
            }),
            ServiceKind::University => Some(Landmark {
                milestone: 8,
                earnings: Some((ZoneKind::Office, 300)),
            }),
            ServiceKind::ExhibitionHall => Some(Landmark {
                milestone: 9,
                earnings: Some((ZoneKind::Industrial, 200)),
            }),
            ServiceKind::PowerPlant
            | ServiceKind::WaterPump
            | ServiceKind::ParkingLot
            | ServiceKind::ParkingGarage
            | ServiceKind::Station
            | ServiceKind::SmallPark
            | ServiceKind::LargePark
            | ServiceKind::Clinic
            | ServiceKind::Hospital
            | ServiceKind::Landfill
            | ServiceKind::Incinerator
            | ServiceKind::SmallSchool
            | ServiceKind::LargeSchool
            | ServiceKind::FireHouse
            | ServiceKind::FireStation
            | ServiceKind::PoliceBox
            | ServiceKind::PoliceStation => None,
        }
    }

    /// 建設費。
    pub fn cost(self) -> Money {
        match self {
            ServiceKind::PowerPlant => Money(60_000),
            ServiceKind::WaterPump => Money(25_000),
            ServiceKind::ParkingLot => Money(3_000),
            ServiceKind::ParkingGarage => Money(72_000),
            ServiceKind::Station => Money(25_000),
            ServiceKind::SmallPark => Money(6_000),
            ServiceKind::LargePark => Money(80_000),
            ServiceKind::Clinic => Money(25_000),
            ServiceKind::Hospital => Money(250_000),
            ServiceKind::Landfill => Money(40_000),
            ServiceKind::Incinerator => Money(300_000),
            ServiceKind::SmallSchool => Money(45_000),
            ServiceKind::LargeSchool => Money(280_000),
            ServiceKind::FireHouse => Money(35_000),
            ServiceKind::FireStation => Money(240_000),
            ServiceKind::PoliceBox => Money(15_000),
            ServiceKind::PoliceStation => Money(260_000),
            ServiceKind::BotanicalGarden => Money(600_000),
            ServiceKind::ObservationTower => Money(1_000_000),
            ServiceKind::University => Money(2_000_000),
            ServiceKind::ExhibitionHall => Money(3_000_000),
        }
    }

    /// 1 日あたりの維持費。
    pub fn upkeep_per_day(self) -> Money {
        match self {
            ServiceKind::PowerPlant => Money(1_200),
            ServiceKind::WaterPump => Money(600),
            ServiceKind::ParkingLot => Money(96),
            ServiceKind::ParkingGarage => Money(2_400),
            ServiceKind::Station => Money(400),
            ServiceKind::SmallPark => Money(150),
            ServiceKind::LargePark => Money(2_000),
            ServiceKind::Clinic => Money(1_800),
            ServiceKind::Hospital => Money(8_800),
            ServiceKind::Landfill => Money(3_200),
            ServiceKind::Incinerator => Money(12_600),
            ServiceKind::SmallSchool => Money(3_200),
            ServiceKind::LargeSchool => Money(12_000),
            ServiceKind::FireHouse => Money(2_400),
            ServiceKind::FireStation => Money(9_000),
            ServiceKind::PoliceBox => Money(1_300),
            ServiceKind::PoliceStation => Money(9_800),
            ServiceKind::BotanicalGarden => Money(10_000),
            ServiceKind::ObservationTower => Money(10_000),
            ServiceKind::University => Money(20_000),
            ServiceKind::ExhibitionHall => Money(30_000),
        }
    }

    /// 間口と奥行き（マス）。
    pub fn size(self) -> (u64, u64) {
        match self {
            ServiceKind::PowerPlant | ServiceKind::ParkingGarage => (4, 4),
            ServiceKind::WaterPump | ServiceKind::ParkingLot | ServiceKind::SmallPark => (2, 2),
            ServiceKind::Clinic => (3, 3),
            ServiceKind::LargePark | ServiceKind::Hospital => (6, 6),
            ServiceKind::Landfill => (8, 8),
            ServiceKind::Incinerator => (5, 5),
            ServiceKind::SmallSchool => (4, 4),
            ServiceKind::LargeSchool => (8, 6),
            ServiceKind::FireHouse => (3, 3),
            ServiceKind::FireStation => (6, 5),
            ServiceKind::PoliceBox => (2, 2),
            ServiceKind::PoliceStation => (6, 5),
            ServiceKind::BotanicalGarden => (10, 8),
            ServiceKind::ObservationTower => (4, 4),
            ServiceKind::University => (10, 8),
            ServiceKind::ExhibitionHall => (12, 8),
            ServiceKind::Station => (crate::rail::STATION_FRONTAGE, crate::rail::STATION_DEPTH),
        }
    }

    /// 電気か水道の供給量。建物の需要と同じ単位である。ほかの施設は 0。
    pub fn capacity(self) -> u64 {
        match self {
            ServiceKind::PowerPlant => 3_600,
            ServiceKind::WaterPump => 3_000,
            ServiceKind::ParkingLot
            | ServiceKind::ParkingGarage
            | ServiceKind::Station
            | ServiceKind::SmallPark
            | ServiceKind::LargePark
            | ServiceKind::Clinic
            | ServiceKind::Hospital
            | ServiceKind::Landfill
            | ServiceKind::Incinerator
            | ServiceKind::SmallSchool
            | ServiceKind::LargeSchool
            | ServiceKind::FireHouse
            | ServiceKind::FireStation
            | ServiceKind::PoliceBox
            | ServiceKind::PoliceStation
            | ServiceKind::BotanicalGarden
            | ServiceKind::ObservationTower
            | ServiceKind::University
            | ServiceKind::ExhibitionHall => 0,
        }
    }

    /// 共同の駐車場の台数。平面は 1 マスに 3 台、駐車場ビルはそれを 5 層に積む。ほかの施設は 0。
    pub fn parking_spaces(self) -> u32 {
        match self {
            ServiceKind::PowerPlant
            | ServiceKind::WaterPump
            | ServiceKind::Station
            | ServiceKind::SmallPark
            | ServiceKind::LargePark
            | ServiceKind::Clinic
            | ServiceKind::Hospital
            | ServiceKind::Landfill
            | ServiceKind::Incinerator
            | ServiceKind::SmallSchool
            | ServiceKind::LargeSchool
            | ServiceKind::FireHouse
            | ServiceKind::FireStation
            | ServiceKind::PoliceBox
            | ServiceKind::PoliceStation
            | ServiceKind::BotanicalGarden
            | ServiceKind::ObservationTower
            | ServiceKind::University
            | ServiceKind::ExhibitionHall => 0,
            ServiceKind::ParkingLot => 12,
            ServiceKind::ParkingGarage => 240,
        }
    }
}

/// 施設の段の上限。1 が置いたときの段である。
pub const MAX_FACILITY_LEVEL: u8 = 3;

/// 発電所と浄水場の、段ごとの値。改良しても敷地は変わらない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FacilityLevel {
    /// 1 つ下の段からこの段に上げる費用。段 1 では建設費。
    pub cost: Money,
    /// 1 日あたりの維持費。
    pub upkeep: Money,
    /// 供給量。
    pub capacity: u64,
    /// 敷地から出る騒音と汚染の、段 1 に対する割合（%）。
    pub emission_percent: u32,
    /// この段に上げられるようになる、人口のマイルストーンの段階。0 なら始めから使える。
    pub milestone: u32,
}

impl ServiceKind {
    /// 段 `level` の値。改良できない種類の施設は段 1 だけを持つ。ない段なら `None`。
    ///
    /// 増える供給量あたりの費用は、段 2 では同じ施設を足すのと同じで、段 3 では少し安い。1 回に要るお金は大きいが、
    /// 敷地も新しい汚染の出どころも増えない。
    pub fn level(self, level: u8) -> Option<FacilityLevel> {
        let upgraded = |cost, upkeep, capacity, emission_percent, milestone| {
            Some(FacilityLevel {
                cost: Money(cost),
                upkeep: Money(upkeep),
                capacity,
                emission_percent,
                milestone,
            })
        };
        match (self, level) {
            (_, 1) => Some(FacilityLevel {
                cost: self.cost(),
                upkeep: self.upkeep_per_day(),
                capacity: self.capacity(),
                emission_percent: 100,
                milestone: 0,
            }),
            (ServiceKind::PowerPlant, 2) => upgraded(120_000, 3_600, 10_800, 100, 2),
            (ServiceKind::PowerPlant, 3) => upgraded(220_000, 7_200, 25_200, 40, 5),
            (ServiceKind::WaterPump, 2) => upgraded(50_000, 1_800, 9_000, 100, 2),
            (ServiceKind::WaterPump, 3) => upgraded(90_000, 3_600, 21_000, 100, 5),
            _ => None,
        }
    }
}

/// 建物 1 つの電気と水道の需要。占めるマスの数と段階に比例する。
pub fn building_demand(b: &Building) -> u64 {
    b.tile_count() * u64::from(b.level)
}

/// プレイヤーが置いた公共の施設。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facility {
    pub kind: ServiceKind,
    pub area: TileRect,
    pub front: TilePos,
    pub toward_road: (i64, i64),
    /// 面した道路の歩道のリンク。道路が分かれると付け直し、道路がなくなると `None` になる。
    pub entrance: Option<LinkId>,
    /// 段。1 から始まり、[`MAX_FACILITY_LEVEL`] まで上げられる。
    pub level: u8,
}

impl Facility {
    /// いまの段の値。
    pub fn stats(&self) -> FacilityLevel {
        self.kind.level(self.level).expect("施設にない段")
    }

    /// 次の段と、その値。もう上げられなければ `None`。
    pub fn next_level(&self) -> Option<(u8, FacilityLevel)> {
        let next = self.level + 1;
        self.kind.level(next).map(|l| (next, l))
    }
}

impl StateHash for Supply {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.power);
        h.write(&self.water);
    }
}

impl StateHash for Facility {
    // 段は、改良した施設があるときだけ `World` がまとめて書く。
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&(self.kind as u8));
        for t in [self.area.min, self.area.max, self.front] {
            h.write(&t.x);
            h.write(&t.y);
        }
        h.write(&self.toward_road);
        h.write(
            &self
                .entrance
                .map(|e| (e.segment, e.dir as u8, e.mode as u8)),
        );
    }
}

/// 建物 1 つに電気と水道が届いているか。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Supply {
    pub power: bool,
    pub water: bool,
}

/// 街の外から買える電気の量の、同じ網の発電所の供給量に対する割合（%）。
///
/// 発電所の量に合わせるのは、発電所のない網には売らず、大きな街でも 1 度に買い足せる量が見劣りしないようにするためである。
pub const BOUGHT_POWER_PERCENT: u64 = 100;

/// 道路網の連結成分。ノードの添え字ごとに、成分の代表の添え字を持つ。
pub(crate) struct Components {
    parent: Vec<usize>,
}

impl Components {
    pub(crate) fn of(network: &Network) -> Components {
        let len = network
            .nodes()
            .map(|(id, _)| id.index as usize + 1)
            .max()
            .unwrap_or(0);
        let mut c = Components {
            parent: (0..len).collect(),
        };
        for (_, s) in network.segments() {
            let (a, b) = (c.find(s.a.index as usize), c.find(s.b.index as usize));
            // 小さい添え字を代表にすると、つなぐ順番によらず代表が決まる。
            let (lo, hi) = (a.min(b), a.max(b));
            c.parent[hi] = lo;
        }
        c
    }

    pub(crate) fn find(&mut self, mut i: usize) -> usize {
        while self.parent[i] != i {
            self.parent[i] = self.parent[self.parent[i]];
            i = self.parent[i];
        }
        i
    }

    /// リンクのある区間の成分。区間が消えていれば `None`。
    pub(crate) fn of_link(&mut self, network: &Network, link: LinkId) -> Option<usize> {
        let s = network.segment(link.segment)?;
        Some(self.find(s.a.index as usize))
    }
}

/// 連結成分 1 つの、電気か水道の供給量と需要。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Balance {
    pub capacity: u64,
    pub demand: u64,
}

impl Balance {
    /// この成分の建物すべてに届くか。偽なら、施設から遠い建物の一部か全部に届かない。
    pub fn enough(self) -> bool {
        self.capacity > 0 && self.capacity >= self.demand
    }

    /// 余りが負か、供給量の 1 割未満か。需要があって供給量が 0 のときも真。画面の前もっての知らせと同じ基準である。
    pub fn is_tight(self) -> bool {
        self.capacity <= self.demand && self.demand > 0
            || self.capacity > self.demand && (self.capacity - self.demand) * 10 < self.capacity
    }
}

/// 余りが住民の何人分にあたるか。読み取り用で、状態には入れない。
///
/// 住民 1 人あたりの需要は、街の需要の合計（`total_demand`。住宅だけでなく、商業・工業・オフィスの職場の分も含む）を
/// 家に住んでいる人の数（`citizens`。家のない人は需要を生まないので数えない）で割ったものとする。人数は `headroom × citizens ÷ total_demand` を整数で求め、小数は切り捨てる
/// （余りが負のときは、足りない人数を多めに数える向きに丸める）。
/// 余りが負なら、足りない人数が負の値で返る。
/// 人口が 0、または需要の合計が 0 で 1 人あたりの需要が決まらないときは `None`。
pub fn headroom_people(headroom: i128, total_demand: u64, citizens: u64) -> Option<i128> {
    if citizens == 0 || total_demand == 0 {
        return None;
    }
    Some((headroom * i128::from(citizens)).div_euclid(i128::from(total_demand)))
}

/// 施設 1 基で増える住民の数。読み取り用で、状態には入れない。
///
/// 施設 1 基の供給量（[`ServiceKind::capacity`]）を、[`headroom_people`] と同じ 1 人あたりの需要で割る。
/// 式は `capacity × citizens ÷ total_demand` で、小数は切り捨てる。人口か需要の合計が 0 のときは `None`。
pub fn facility_people(kind: ServiceKind, total_demand: u64, citizens: u64) -> Option<u64> {
    let people = headroom_people(i128::from(kind.capacity()), total_demand, citizens)?;
    Some(u64::try_from(people).expect("供給量は正なので人数は負にならない"))
}

/// 余りが、このペースでどう動くか。量の単位は呼び出し側が決める（供給量と同じ単位でも、人数でもよい）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadroomTrend {
    /// すでに足りない（余りが負）。
    Short,
    /// 需要が増えていない（減ったか、同じ）。`per_day` は 1 日あたりの余りの増え（0 以上）。
    NotShrinking { per_day: i128 },
    /// 需要が増えて、余りが減っている。`drop_per_day` は 1 日あたりの余りの減り（正）、
    /// `ticks_until_out` は同じ伸びが続くとして、余りが 0 を割るまでの tick の数。
    Shrinking {
        drop_per_day: i128,
        ticks_until_out: u64,
    },
}

/// 減り方を求めるのに要る最短の間隔（tick）。ゲーム内の 1 時間である。画面が見積もりを出し始める最短の控えにも使う。
pub const MIN_TREND_TICKS: u64 = crate::clock::TICKS_PER_DAY / 24;

/// 需要の伸びから、余りの先を見積もる。読み取り用で、状態には入れない。
///
/// `headroom` はいまの余り（供給量 − 需要）、`demand_growth_per_day` は 1 日前の同じ時刻からの需要の伸びである。
/// 同じ時刻どうしで比べるので、朝の建設の波を 1 日の伸びと取り違えない。供給量の変化は伸びに入らないので、施設を足した直後でも見積もれる。
/// 余りが負なら [`HeadroomTrend::Short`]、伸びが 0 以下なら [`HeadroomTrend::NotShrinking`]、
/// 正なら尽きるまでを `headroom × TICKS_PER_DAY ÷ 伸び`（tick、小数は切り捨て）で求める。どれも整数で求める。
pub fn demand_trend(headroom: i128, demand_growth_per_day: i128) -> HeadroomTrend {
    if headroom < 0 {
        return HeadroomTrend::Short;
    }
    if demand_growth_per_day <= 0 {
        return HeadroomTrend::NotShrinking {
            per_day: -demand_growth_per_day,
        };
    }
    let day = i128::from(crate::clock::TICKS_PER_DAY);
    let ticks = headroom * day / demand_growth_per_day;
    HeadroomTrend::Shrinking {
        drop_per_day: demand_growth_per_day,
        ticks_until_out: u64::try_from(ticks).unwrap_or(u64::MAX),
    }
}

/// 2 つの控え `(tick, 需要)` のあいだの `at` の需要を、直線でつないで求める。`lo` からの増減の小数は 0 向きに切り捨てる。
/// `lo.0 <= at <= hi.0` でないとき、`lo.0 >= hi.0` で間が決まらないときは、`lo.0 == hi.0 == at` を除いて `None`。
pub fn interpolate_demand(lo: (u64, u64), hi: (u64, u64), at: u64) -> Option<u64> {
    if at < lo.0 || at > hi.0 {
        return None;
    }
    if lo.0 == hi.0 {
        return (lo.1 == hi.1).then_some(lo.1);
    }
    let span = i128::from(hi.0 - lo.0);
    let off = i128::from(at - lo.0);
    let v = i128::from(lo.1) + (i128::from(hi.1) - i128::from(lo.1)) * off / span;
    u64::try_from(v).ok()
}

/// 道路網の連結成分ごとの、電気と水道の釣り合い。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SupplyBalance {
    /// 成分ごとの `[電気, 水道]`。成分の代表のノードの添え字の順に並ぶ。
    pub components: Vec<[Balance; 2]>,
    /// 区間ごとの、`components` の添え字。区間の ID の順に並ぶ。
    pub segments: Vec<(SegmentId, usize)>,
    /// 成分ごとの代表のマス。成分の中で需要が最も大きい建物の、道路に面したマスである
    /// （需要が同じなら ID の小さい建物）。建物のない成分は `None`。
    pub spots: Vec<Option<TilePos>>,
}

impl SupplyBalance {
    /// `slot`（電気が 0、水道が 1）の主の網の `components` の添え字。
    /// 需要がいちばん大きい網で、同じなら添え字の小さいほう。どの網にも需要がなければ `None`。
    pub fn main_network(&self, slot: usize) -> Option<usize> {
        let mut best: Option<(u64, usize)> = None;
        for (i, c) in self.components.iter().enumerate() {
            let d = c[slot].demand;
            if d > 0 && best.is_none_or(|(b, _)| d > b) {
                best = Some((d, i));
            }
        }
        best.map(|(_, i)| i)
    }

    /// 成分 `component` を見分ける印。成分の中でいちばん小さい区間の ID を、0 にならない 1 つの数にしたもの。
    /// 読み取り用で、状態には入れない。道路を足しても、いちばん小さい区間が消えなければ変わらない。
    /// 主の網が別の網に替わったかを見分けるのに使う。区間のない成分は `None`。
    pub fn network_mark(&self, component: usize) -> Option<u64> {
        self.segments
            .iter()
            .filter(|(_, c)| *c == component)
            .map(|(id, _)| id)
            .min()
            .map(|id| ((u64::from(id.index) + 1) << 16) | u64::from(id.generation))
    }
}

/// 街の道路網につながっていない施設（定義は [`isolated_facilities`]）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IsolatedFacility {
    pub kind: ServiceKind,
    /// 施設の道路に面したマス。
    pub front: TilePos,
}

/// 孤立した施設を、施設の並びの順に返す。状態は変えない。
///
/// 次のどちらかに当たる施設である。
/// - 入口がない（面した道路が消えた）。
/// - 主の網ではない網にあり、その網の余りが正で、主の網の余りが少ないか足りない
///   （余りが供給量の 1 割未満か負、供給量 0 で需要があるときも足りない）。
///
/// 主の網に十分な余りがあるあいだは、ほかの網に施設があっても数えない。別の町を作る遊び方で、
/// 誤った知らせを出さないためである。切れた道路に区画を塗って家が建っても、主の網が足りないあいだは数える。
pub fn isolated_facilities(
    network: &Network,
    facilities: &[Facility],
    buildings: &Buildings,
    buys_power: bool,
) -> Vec<IsolatedFacility> {
    let balance = supply_balance(network, facilities, buildings, buys_power);
    let of_segment: BTreeMap<SegmentId, usize> = balance.segments.iter().copied().collect();
    facilities
        .iter()
        .filter(|f| {
            // 共同の駐車場と公園は電気も水道も供給しないので、網につながっていなくても知らせない。
            let Some(slot) = f.kind.utility_slot() else {
                return false;
            };
            let Some(&c) = f.entrance.and_then(|e| of_segment.get(&e.segment)) else {
                return true;
            };
            let Some(main) = balance.main_network(slot) else {
                return false;
            };
            let (here, top) = (balance.components[c][slot], balance.components[main][slot]);
            c != main && here.capacity > here.demand && top.is_tight()
        })
        .map(|f| IsolatedFacility {
            kind: f.kind,
            front: f.front,
        })
        .collect()
}

/// 成分ごとに施設の供給量と建物の需要を足したもの。
struct Tally {
    comps: Components,
    /// ノードの添え字ごとの `[電気, 水道]`。成分の代表の添え字のところにだけ値が入る。
    balance: Vec<[Balance; 2]>,
    placed: Vec<(BuildingId, Option<usize>)>,
}

fn tally(
    network: &Network,
    facilities: &[Facility],
    buildings: &Buildings,
    buys_power: bool,
) -> Tally {
    let mut comps = Components::of(network);
    let mut balance = vec![[Balance::default(); 2]; comps.parent.len()];
    for f in facilities {
        if let Some(c) = f.entrance.and_then(|e| comps.of_link(network, e))
            && let Some(slot) = f.kind.utility_slot()
        {
            balance[c][slot].capacity += f.stats().capacity;
        }
    }
    if buys_power {
        for c in outside_components(network, &mut comps) {
            let own = balance[c][0].capacity;
            balance[c][0].capacity += own * BOUGHT_POWER_PERCENT / 100;
        }
    }
    let placed = buildings
        .iter()
        .map(|(id, b)| {
            let c = comps.of_link(network, b.entrance);
            if let Some(c) = c {
                let d = building_demand(b);
                balance[c][0].demand += d;
                balance[c][1].demand += d;
            }
            (id, c)
        })
        .collect();
    Tally {
        comps,
        balance,
        placed,
    }
}

/// 街の外につながっている成分。
fn outside_components(network: &Network, comps: &mut Components) -> BTreeSet<usize> {
    network
        .nodes()
        .filter(|(_, node)| node.outside)
        .map(|(id, _)| comps.find(id.index as usize))
        .collect()
}

/// 街の外から買っている電気の量。需要のうち、街の発電所でまかなえない分である。
///
/// 買っていなくても、いま買い始めたらどれだけになるかを答える。
pub fn bought_power(network: &Network, facilities: &[Facility], buildings: &Buildings) -> u64 {
    let mut t = tally(network, facilities, buildings, false);
    outside_components(network, &mut t.comps)
        .into_iter()
        .map(|c| {
            let Balance { capacity, demand } = t.balance[c][0];
            demand
                .saturating_sub(capacity)
                .min(capacity * BOUGHT_POWER_PERCENT / 100)
        })
        .sum()
}

/// 街の外へ売っている電気の量。街の外につながった網ごとの、需要を満たしたあとの余りである。
///
/// 売れるのは、その網の需要と同じ量までである。家も店もない所に発電所だけを並べても稼げない。
pub fn sold_power(network: &Network, facilities: &[Facility], buildings: &Buildings) -> u64 {
    let mut t = tally(network, facilities, buildings, false);
    outside_components(network, &mut t.comps)
        .into_iter()
        .map(|c| {
            let Balance { capacity, demand } = t.balance[c][0];
            capacity.saturating_sub(demand).min(demand)
        })
        .sum()
}

/// 区間の上の点。区間の `a` の端からの道のり（mm）で表す。
#[derive(Clone, Copy)]
pub(crate) struct OnSegment {
    pub(crate) segment: SegmentId,
    pub(crate) from_a: u64,
}

/// 区間ごとの、両端のノードの添え字と長さ（mm）。
pub(crate) struct Roads {
    /// 区間の添え字で引く。
    ends: Vec<Option<(SegmentId, usize, usize, u64)>>,
    /// ノードの添え字ごとの、隣のノードの添え字と区間の長さ。
    adjacent: Vec<Vec<(usize, u64)>>,
}

impl Roads {
    pub(crate) fn of(network: &Network, nodes: usize) -> Roads {
        let mut ends = Vec::new();
        let mut adjacent = vec![Vec::new(); nodes];
        for (id, s) in network.segments() {
            let line = network.segment_line(id).expect("区間の線がない");
            let len = u64::try_from(line.length().0).expect("区間の長さが負");
            let (a, b) = (s.a.index as usize, s.b.index as usize);
            let slot = id.index as usize;
            if ends.len() <= slot {
                ends.resize(slot + 1, None);
            }
            ends[slot] = Some((id, a, b, len));
            adjacent[a].push((b, len));
            adjacent[b].push((a, len));
        }
        Roads { ends, adjacent }
    }

    /// 区間の両端のノードの添え字と長さ。
    pub(crate) fn segment(&self, id: SegmentId) -> Option<(usize, usize, u64)> {
        let (found, a, b, len) = (*self.ends.get(id.index as usize)?)?;
        (found == id).then_some((a, b, len))
    }

    /// ノード `node` の隣のノードの添え字と、そこまでの区間の長さ。
    pub(crate) fn neighbors(&self, node: usize) -> &[(usize, u64)] {
        &self.adjacent[node]
    }

    /// 始点の集まりから各ノードまでの最短の道のり。届かないノードは `None`。
    fn distances(&self, sources: &[OnSegment]) -> Vec<Option<u64>> {
        let mut dist: Vec<Option<u64>> = vec![None; self.adjacent.len()];
        let mut heap = BinaryHeap::new();
        fn reach(
            dist: &mut [Option<u64>],
            heap: &mut BinaryHeap<Reverse<(u64, usize)>>,
            n: usize,
            d: u64,
        ) {
            if dist[n].is_none_or(|old| d < old) {
                dist[n] = Some(d);
                heap.push(Reverse((d, n)));
            }
        }
        for p in sources {
            let Some((a, b, len)) = self.segment(p.segment) else {
                continue;
            };
            reach(&mut dist, &mut heap, a, p.from_a);
            reach(&mut dist, &mut heap, b, len - p.from_a);
        }
        while let Some(Reverse((d, n))) = heap.pop() {
            if dist[n] != Some(d) {
                continue;
            }
            for &(m, len) in &self.adjacent[n] {
                let next = d.checked_add(len).expect("道のりがあふれた");
                reach(&mut dist, &mut heap, m, next);
            }
        }
        dist
    }

    /// 点 `p` までの最短の道のり。`dist` は [`Roads::distances`] の結果で、`same` は `p` と同じ区間にある始点である。
    fn distance_to(&self, dist: &[Option<u64>], same: &[u64], p: OnSegment) -> Option<u64> {
        let (a, b, len) = self.segment(p.segment)?;
        let via_a = dist[a].map(|d| d.checked_add(p.from_a).expect("道のりがあふれた"));
        let via_b = dist[b].map(|d| d.checked_add(len - p.from_a).expect("道のりがあふれた"));
        let direct = same.iter().map(|s| s.abs_diff(p.from_a)).min();
        [via_a, via_b, direct].into_iter().flatten().min()
    }
}

/// 建物の出入口の位置。
pub(crate) fn building_point(network: &Network, b: &Building) -> Option<OnSegment> {
    let len = u64::try_from(network.segment_line(b.entrance.segment)?.length().0).ok()?;
    let at = u64::from(b.entrance_at.0).min(len);
    let from_a = match b.entrance.dir {
        Dir::Forward => at,
        Dir::Backward => len - at,
    };
    Some(OnSegment {
        segment: b.entrance.segment,
        from_a,
    })
}

/// 施設の入口の位置。間口の端のマスの前の道路のマスにする。
pub(crate) fn facility_point(network: &Network, f: &Facility) -> Option<OnSegment> {
    let segment = f.entrance?.segment;
    let line = network.segment_line(segment)?;
    let road = TilePos::new(f.front.x + f.toward_road.0, f.front.y + f.toward_road.1);
    let len = u64::try_from(line.length().0).ok()?;
    // 施設の間口は縦か横の道路に面するので、ふつうは前のマスが区間の上にある。なければ区間の `a` の端とみなす。
    let from_a = line.position_of(road).map_or(0, |k| {
        (len / line.len).checked_mul(k).expect("道のりがあふれた")
    });
    Some(OnSegment { segment, from_a })
}

/// 建物ごとに、電気と水道が届いているかを決める。結果は建物の ID の順に並ぶ。
pub fn evaluate_supply(
    network: &Network,
    facilities: &[Facility],
    buildings: &Buildings,
    buys_power: bool,
) -> Vec<(BuildingId, Supply)> {
    let t = tally(network, facilities, buildings, buys_power);
    // 供給量が需要の合計に足りる成分では、近い順によらずすべての建物に届き、施設のない成分ではどれにも届かない
    // （建物の需要は 0 にならない）。施設があって足りない成分が 1 つでもあれば、道のりで並べて配る。
    let partly = |s: &Balance| s.capacity > 0 && s.demand > s.capacity;
    if !t.balance.iter().flatten().any(partly) {
        let reaches =
            |c: &Option<usize>, slot: usize| c.is_some_and(|c| t.balance[c][slot].capacity > 0);
        let supply = |c: &Option<usize>| Supply {
            power: reaches(c, 0),
            water: reaches(c, 1),
        };
        return t.placed.iter().map(|(id, c)| (*id, supply(c))).collect();
    }
    supply_by_distance(network, facilities, buildings, &t)
}

/// 成分ごとに、施設に近い建物から供給量の尽きるまで配る。
fn supply_by_distance(
    network: &Network,
    facilities: &[Facility],
    buildings: &Buildings,
    t: &Tally,
) -> Vec<(BuildingId, Supply)> {
    let roads = Roads::of(network, t.balance.len());
    let mut out: Vec<(BuildingId, Supply)> = t
        .placed
        .iter()
        .map(|(id, _)| (*id, Supply::default()))
        .collect();
    // 電気と水道で同じなので、先に 1 回だけ求める。
    let points: Vec<(Option<OnSegment>, u64)> = t
        .placed
        .iter()
        .map(|(id, _)| {
            let b = buildings.get(*id).expect("建物がない");
            (building_point(network, b), building_demand(b))
        })
        .collect();
    for (slot, kind) in ServiceKind::UTILITIES.into_iter().enumerate() {
        let sources: Vec<OnSegment> = facilities
            .iter()
            .filter(|f| f.kind == kind)
            .filter_map(|f| facility_point(network, f))
            .collect();
        let mut on_segment: BTreeMap<SegmentId, Vec<u64>> = BTreeMap::new();
        for p in &sources {
            on_segment.entry(p.segment).or_default().push(p.from_a);
        }
        let dist = roads.distances(&sources);
        // 成分、道のり、建物の ID の順に並べる。`placed` は建物の ID の順なので、添え字の順は ID の順である。
        let mut order: Vec<(usize, u64, usize, u64)> = t
            .placed
            .iter()
            .enumerate()
            .zip(&points)
            .filter_map(|((i, (_, c)), (point, demand))| {
                let d = point
                    .and_then(|p| {
                        let same = on_segment.get(&p.segment).map_or(&[][..], Vec::as_slice);
                        roads.distance_to(&dist, same, p)
                    })
                    .unwrap_or(u64::MAX);
                Some(((*c)?, d, i, *demand))
            })
            .collect();
        order.sort_unstable();
        let mut left: Vec<Option<u64>> = t.balance.iter().map(|b| Some(b[slot].capacity)).collect();
        for (c, _, i, demand) in order {
            match left[c] {
                Some(rest) if demand <= rest => {
                    left[c] = Some(rest - demand);
                    let s = &mut out[i].1;
                    if slot == 0 {
                        s.power = true;
                    } else {
                        s.water = true;
                    }
                }
                // 収まらない建物が出たら、この成分のそれより遠い建物には配らない。
                _ => left[c] = None,
            }
        }
    }
    out
}

/// 施設のない網にも、施設を置く前に建ってよい建物の需要の合計。小さな家が数軒建つ程度にする。
/// 施設のある網には足さない。足すと、成長がいつも供給量をこの分だけ超えて止まり、電気か水道の届かない建物が残る。
pub const UNSUPPLIED_ALLOWANCE: u64 = 48;

/// 余りが供給量のこの分の 1 を切ったら、成長を間引く。画面が前もって知らせる境目（1 割）と同じである。
pub const LOW_HEADROOM_DIVISOR: u64 = 10;

/// 成長を間引くあいだ、残りの余りをおよそ何回の成長で使うか。120 回はゲーム内の半日である。
/// 残りに比例した速さで使うので、余りが減るほど遅くなり、尽きる前に知らせが何日も出る。
const LOW_HEADROOM_STEPS: u64 = 120;

/// 間を決めるときに見込む、1 棟が増やす需要。いちばん大きな敷地（4×6 マス）が建つか段階を 1 つ上げる分である。
/// 建てる大きさによらず同じ間にするのは、小さい建物ほど通りやすくなって敷地が細切れにならないようにするためである。
const GROWTH_UNIT: u64 = 24;

/// 余りを使う成長の種類。間引くあいだは 2 つに交互に番を回し、片方だけが余りを使い切らないようにする。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GrowthTurn {
    LevelUp = 0,
    Build = 1,
}

/// 連結成分ごとの、新しい建物に回せる電気と水道の残り。区画に建物を建てるときに使う。
pub(crate) struct Headroom {
    comps: Components,
    /// ノードの添え字ごとの `[電気, 水道]` の残り。負なら足りない。成分の代表の添え字のところにだけ値が入る。
    left: Vec<[i64; 2]>,
    /// `left` と同じ並びの、成長を間引きはじめる余りの境目。施設のない網では 0 で、間引かない。
    low: Vec<[i64; 2]>,
    /// `left` と同じ並びの、この回に成長した数。
    pub(crate) grown: Vec<u64>,
}

impl Headroom {
    pub(crate) fn of(
        network: &Network,
        facilities: &[Facility],
        buildings: &Buildings,
        buys_power: bool,
    ) -> Headroom {
        let t = tally(network, facilities, buildings, buys_power);
        let allowance = i64::try_from(UNSUPPLIED_ALLOWANCE).expect("余地があふれた");
        let to_i64 = |v: u64| i64::try_from(v).expect("供給量か需要があふれた");
        let left = t
            .balance
            .iter()
            .map(|b| {
                b.map(|s| {
                    let cap = if s.capacity == 0 {
                        allowance
                    } else {
                        to_i64(s.capacity)
                    };
                    cap.checked_sub(to_i64(s.demand)).expect("余地があふれた")
                })
            })
            .collect();
        let low = t
            .balance
            .iter()
            .map(|b| b.map(|s| to_i64(s.capacity / LOW_HEADROOM_DIVISOR)))
            .collect();
        Headroom {
            grown: vec![0; t.balance.len()],
            comps: t.comps,
            left,
            low,
        }
    }

    /// 余りが 1 割を切って、成長を間引いている網があるか。
    pub(crate) fn any_tight(&self) -> bool {
        self.left
            .iter()
            .zip(&self.low)
            .any(|(left, low)| left[0] < low[0] || left[1] < low[1])
    }

    /// 出入口が `link` の網で、`step` 回めの成長に `turn` の番が回っているか。
    ///
    /// 電気と水道の余りがどちらも供給量の 1 割以上なら、いつも真である。どちらかが 1 割を切った網では、
    /// 余りに反比例した間を空けて 1 回に 1 つだけ通す（余りが
    /// 大きく、毎回通しても足りないときは、1 回に通す数を増やす）。残りに比例した速さで余りを使うので、なめらかに遅くなる。
    pub(crate) fn open(
        &mut self,
        network: &Network,
        link: LinkId,
        step: u64,
        turn: GrowthTurn,
    ) -> bool {
        let Some(c) = self.comps.of_link(network, link) else {
            return false;
        };
        let tight = (0..2)
            .filter(|s| self.left[c][*s] < self.low[c][*s])
            .map(|s| self.left[c][s])
            .min();
        let Some(left) = tight else {
            return true;
        };
        let Some(left) = u64::try_from(left).ok().filter(|l| *l > 0) else {
            return false;
        };
        let every = (GROWTH_UNIT * LOW_HEADROOM_STEPS)
            .div_ceil(left)
            .clamp(1, LOW_HEADROOM_STEPS);
        let count = (left / (GROWTH_UNIT * LOW_HEADROOM_STEPS)).max(1);
        self.grown[c] < count && step.is_multiple_of(every) && (step / every) % 2 == turn as u64
    }

    /// 出入口が `link` の網に建てられる建物の需要の上限。電気と水道の少ないほうで、余裕がなければ `None`。
    pub(crate) fn room(&mut self, network: &Network, link: LinkId) -> Option<u64> {
        let c = self.comps.of_link(network, link)?;
        u64::try_from(self.left[c].into_iter().min()?)
            .ok()
            .filter(|r| *r > 0)
    }

    /// 出入口が `link` の網に、需要 1 の建物を建てる余地が `[電気, 水道]` のそれぞれにないか。区間が消えていれば `None`。
    pub(crate) fn lacks(&mut self, network: &Network, link: LinkId) -> Option<[bool; 2]> {
        let c = self.comps.of_link(network, link)?;
        Some(self.left[c].map(|r| r < 1))
    }

    /// 出入口が `link` の網の識別子。同じ網なら同じ値で、網の中の最小のノードの添え字である。区間が消えていれば `None`。
    pub(crate) fn network_of(&mut self, network: &Network, link: LinkId) -> Option<usize> {
        self.comps.of_link(network, link)
    }

    /// 出入口が `link` の、需要 `demand` の建物を建てる余地が電気にも水道にもあれば、その分を差し引いて真を返す。
    pub(crate) fn take(&mut self, network: &Network, link: LinkId, demand: u64) -> bool {
        let Some(c) = self.comps.of_link(network, link) else {
            return false;
        };
        let d = i64::try_from(demand).expect("需要があふれた");
        if self.left[c].iter().any(|r| *r < d) {
            return false;
        }
        self.grown[c] += 1;
        for r in &mut self.left[c] {
            *r -= d;
        }
        true
    }
}

/// 道路網の連結成分ごとの供給量と需要。[`evaluate_supply`] と同じ足し方で、状態は変えない。
pub fn supply_balance(
    network: &Network,
    facilities: &[Facility],
    buildings: &Buildings,
    buys_power: bool,
) -> SupplyBalance {
    let mut t = tally(network, facilities, buildings, buys_power);
    let roots: Vec<(SegmentId, usize)> = network
        .segments()
        .map(|(id, s)| (id, t.comps.find(s.a.index as usize)))
        .collect();
    let order: BTreeMap<usize, usize> = roots
        .iter()
        .map(|(_, r)| *r)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .enumerate()
        .map(|(i, r)| (r, i))
        .collect();
    let mut spots: Vec<Option<(u64, TilePos)>> = vec![None; order.len()];
    for (id, root) in &t.placed {
        let (Some(root), Some(b)) = (root, buildings.get(*id)) else {
            continue;
        };
        let Some(&slot) = order.get(root) else {
            continue;
        };
        let d = building_demand(b);
        // 建物は ID の順に来るので、需要が等しいときは先に来た小さい ID を残す。
        if spots[slot].is_none_or(|(best, _)| d > best) {
            spots[slot] = Some((d, b.front));
        }
    }
    SupplyBalance {
        spots: spots.into_iter().map(|s| s.map(|(_, p)| p)).collect(),
        components: order.keys().map(|r| t.balance[*r]).collect(),
        segments: roots.into_iter().map(|(id, r)| (id, order[&r])).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::MAX_FACILITY_LEVEL;
    use super::{
        Facility, HeadroomTrend, demand_trend, evaluate_supply, facility_people, headroom_people,
        interpolate_demand, supply_by_distance, tally,
    };
    use crate::clock::TICKS_PER_DAY;
    use crate::command::{ServiceKind, ZoneKind};
    use crate::world::people::tests::{city, run_days};

    #[test]
    fn one_facility_is_its_capacity_divided_by_demand_per_citizen() {
        // 需要の合計 2,300 を 1,000 人で使う街（1 人あたり 2.3）。発電所 3,600 は 1,565 人分、浄水場はその分だけ。
        assert_eq!(
            facility_people(ServiceKind::PowerPlant, 2300, 1000),
            Some(3600 * 1000 / 2300)
        );
        assert_eq!(
            facility_people(ServiceKind::WaterPump, 2300, 1000),
            Some(ServiceKind::WaterPump.capacity() * 1000 / 2300)
        );
        // 余りの人数と同じ式で、供給量を余りとして渡した値に等しい
        let cap = i128::from(ServiceKind::PowerPlant.capacity());
        assert_eq!(
            facility_people(ServiceKind::PowerPlant, 2300, 1000).map(i128::from),
            headroom_people(cap, 2300, 1000)
        );
        assert_eq!(facility_people(ServiceKind::PowerPlant, 2300, 0), None);
        assert_eq!(facility_people(ServiceKind::PowerPlant, 0, 1000), None);
    }

    #[test]
    fn growing_demand_gives_time_until_out() {
        // 余り 1,000 で、需要が 1 日に 500 伸びる。あと 2 日で尽きる。
        assert_eq!(
            demand_trend(1000, 500),
            HeadroomTrend::Shrinking {
                drop_per_day: 500,
                ticks_until_out: 2 * TICKS_PER_DAY,
            }
        );
        // 余りが同じでも、伸びが倍なら尽きるのは半分の時間
        assert_eq!(
            demand_trend(1000, 1000),
            HeadroomTrend::Shrinking {
                drop_per_day: 1000,
                ticks_until_out: TICKS_PER_DAY,
            }
        );
        // 余りが 0 ちょうどで伸びていれば、すぐ尽きる
        assert_eq!(
            demand_trend(0, 10),
            HeadroomTrend::Shrinking {
                drop_per_day: 10,
                ticks_until_out: 0,
            }
        );
    }

    #[test]
    fn flat_or_falling_demand_does_not_run_out() {
        assert_eq!(
            demand_trend(1000, 0),
            HeadroomTrend::NotShrinking { per_day: 0 }
        );
        assert_eq!(
            demand_trend(1000, -300),
            HeadroomTrend::NotShrinking { per_day: 300 }
        );
    }

    /// 供給量の足りる街では、道のりで並べずに決めても、近い順に配ったときと同じになる。足りない街では届かない建物が出る。
    #[test]
    fn enough_supply_reaches_everyone_without_sorting_by_distance() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 1);
        let (net, buildings) = (w.network(), w.buildings());
        assert!(buildings.len() > 10);
        let sorted = |f: &[Facility]| {
            supply_by_distance(net, f, buildings, &tally(net, f, buildings, false))
        };
        let all = evaluate_supply(net, w.facilities(), buildings, false);
        assert!(all.iter().all(|(_, s)| s.power && s.water));
        assert_eq!(all, sorted(w.facilities()));
        // 発電所だけがある街では、電気だけが届く。
        let mut power = w.facilities().to_vec();
        power.retain(|f| f.kind == ServiceKind::PowerPlant);
        let only = evaluate_supply(net, &power, buildings, false);
        assert!(only.iter().all(|(_, s)| s.power && !s.water));
        assert_eq!(only, sorted(&power));
        let none = evaluate_supply(net, &[], buildings, false);
        assert!(none.iter().all(|(_, s)| !s.power && !s.water));
        assert_eq!(none, sorted(&[]));
    }

    #[test]
    fn a_shortage_is_short_whatever_the_growth() {
        assert_eq!(demand_trend(-1, 500), HeadroomTrend::Short);
        assert_eq!(demand_trend(-1, -500), HeadroomTrend::Short);
    }

    #[test]
    fn the_estimate_does_not_depend_on_how_much_supply_was_added() {
        // 施設を足すと余りは増えるが、需要の伸びは変わらない。尽きるまでは余りに比例して延びるだけ。
        let before = demand_trend(300, 600);
        let after = demand_trend(300 + 3600, 600);
        let (
            HeadroomTrend::Shrinking {
                drop_per_day: a, ..
            },
            HeadroomTrend::Shrinking {
                drop_per_day: b, ..
            },
        ) = (before, after)
        else {
            panic!("どちらも減っている");
        };
        assert_eq!(a, b);
    }

    #[test]
    fn demand_is_interpolated_between_two_samples() {
        assert_eq!(
            interpolate_demand((100, 1000), (300, 1200), 200),
            Some(1100)
        );
        // 端はその値、切り捨ては 0 向き
        assert_eq!(
            interpolate_demand((100, 1000), (300, 1200), 100),
            Some(1000)
        );
        assert_eq!(
            interpolate_demand((100, 1000), (400, 1001), 200),
            Some(1000)
        );
        assert_eq!(interpolate_demand((100, 1000), (400, 998), 200), Some(1000));
        assert_eq!(interpolate_demand((100, 1000), (400, 995), 200), Some(999));
        // 減る向きでもよい
        assert_eq!(interpolate_demand((0, 100), (10, 0), 5), Some(50));
        // 外は求めない。同じ tick は、値が同じときだけ
        assert_eq!(interpolate_demand((100, 1000), (300, 1200), 99), None);
        assert_eq!(interpolate_demand((100, 1000), (300, 1200), 301), None);
        assert_eq!(
            interpolate_demand((100, 1000), (100, 1000), 100),
            Some(1000)
        );
        assert_eq!(interpolate_demand((100, 1000), (100, 1001), 100), None);
    }

    #[test]
    fn headroom_is_divided_by_demand_per_citizen() {
        // 需要の合計 2,300 を 1,000 人で使う街（1 人あたり 2.3）。余り 920 は 400 人分。
        assert_eq!(headroom_people(920, 2300, 1000), Some(400));
    }

    #[test]
    fn fractions_round_down() {
        // 920 / 2.3 = 400。余り 919 は 399.56 人なので 399 人。
        assert_eq!(headroom_people(919, 2300, 1000), Some(399));
        assert_eq!(headroom_people(0, 2300, 1000), Some(0));
    }

    #[test]
    fn a_shortage_is_a_negative_number_of_people() {
        assert_eq!(headroom_people(-230, 2300, 1000), Some(-100));
        // 足りない人数は多めに数える
        assert_eq!(headroom_people(-1, 2300, 1000), Some(-1));
    }

    #[test]
    fn unknown_without_people_or_demand() {
        assert_eq!(headroom_people(500, 2300, 0), None);
        assert_eq!(headroom_people(500, 0, 1000), None);
        assert_eq!(headroom_people(500, 0, 0), None);
    }

    /// 改良は、供給量あたりの費用と維持費が同じ施設を足すより高くならない。代わりに 1 回に要るお金は大きい。
    /// 安すぎると足す意味がなくなるので、供給量あたりの費用は足すときの 8 割より下げない。
    #[test]
    fn upgrading_is_worth_the_larger_outlay() {
        for kind in ServiceKind::UTILITIES {
            let first = kind.level(1).unwrap();
            for l in 2..=MAX_FACILITY_LEVEL {
                let (prev, now) = (kind.level(l - 1).unwrap(), kind.level(l).unwrap());
                let extra = now.capacity.checked_sub(prev.capacity).unwrap() as i64;
                let base = first.capacity as i64;
                assert!(extra > 0);
                let (cost, added) = (now.cost.0 * base, first.cost.0 * extra);
                assert!(cost <= added && cost * 5 >= added * 4, "{kind:?} {l}");
                assert!(now.cost.0 > first.cost.0, "{kind:?} {l}");
                assert!(
                    (now.upkeep.0 - prev.upkeep.0) * base <= first.upkeep.0 * extra,
                    "{kind:?} {l}"
                );
            }
        }
        assert_eq!(ServiceKind::PowerPlant.level(MAX_FACILITY_LEVEL + 1), None);
        assert_eq!(ServiceKind::SmallPark.level(2), None);
    }
}
