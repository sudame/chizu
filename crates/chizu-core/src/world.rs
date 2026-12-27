//! 街全体の状態。

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::building::Buildings;
use crate::car_place::{CarPlaces, LotFees};
use crate::environment::{BUS_STOP_BUSTLE, Environment, REFRESH_TICKS, STATION_BUSTLE};
use crate::service::Facility;

use crate::chunk::{Chunk, Layer, TileUse};
use crate::citizens::{CitizenChange, CitizenRow, Population};
use crate::command::{Command, Detail, Heading, NodeId, RoadKind, SimSpeed, Zone, ZoneKind};
use crate::happiness::{CitizenContext, update_citizen};
use crate::id::{BuildingId, CitizenId, TripId};
use crate::movement::{Mover, SidewalkPos, Trips};
use crate::network::{FlowChange, Line, Network, TILE_MM, TURN_LANE_COST, road_cost};
use crate::policy::{Policies, Policy};
use crate::public_service::PublicState;
use crate::rail::{LineId, Rail, RailPlan, StationId};
use crate::rng::{RngPurpose, mix_words};
use crate::routing::{AstarRouter, BAND_TICKS, Delays, GraphError, strands_cars};
use crate::schedule::bucket_at;
use crate::state_hash::{StateHash, StateHasher};
use crate::tile::{CHUNK_SIDE, ChunkCoord, TilePos, TileRect, WORLD_LIMIT, local_index};
use crate::units::{Mm, Money, Tick, WorldPos};
use crate::zone::{around, near_road, tiles_of};

/// 始めたときの所持金。
pub const INITIAL_MONEY: Money = Money(500_000);

/// 始めたときの税率（‰）。
pub const INITIAL_TAX_PERMILLE: u16 = 100;

/// 始めたときの共同の駐車場の料金（借りた枠 1 つあたりの 1 日の額）。
pub const INITIAL_PARKING_FEE: u16 = 10;

/// 始めたときに買ってあるチャンクの範囲。原点を中心とする 3×3 である。
pub const START_CHUNK_RADIUS: i32 = 1;

/// 最初に買うチャンクの値段。
pub const CHUNK_BASE_PRICE: Money = Money(50_000);

/// 1 つ買うごとに、次のチャンクの値段に足す額。
pub const CHUNK_PRICE_STEP: Money = Money(25_000);

/// 外部接続の高速道路が、始めたときに買ってある土地の端から外へ延びる長さ（マス）。
pub const HIGHWAY_OUTSIDE_TILES: u64 = 1_024;

/// コマンドを適用した結果。どの結果でも状態ハッシュには影響しない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// 状態に反映した。
    Applied,
    /// 一部だけ状態に反映した。理由は、反映できなかったマスがある理由である。
    /// 区画を塗るとき、塗れないマスが混ざっていて、塗れるマスだけを塗った場合に返す。塗れなかった理由は問わない
    /// （奥行きの外、買っていない土地、道路に面していない、建物があるなど）。
    AppliedPartly(DenyReason),
    /// 中核にまだ中身がない種類なので、何もしなかった。
    NotImplemented,
    /// 値が受け付ける範囲の外なので、何もしなかった。記録を通したコマンドは検証済みなので、
    /// 記録を通さずに直接渡された不正なコマンドだけがここに来る。
    Rejected,
    /// 値は正しいが、いまの状態では受け付けられないので、何もしなかった。
    Denied(DenyReason),
}

/// コマンドを受け付けなかった理由。値は数えるときの表の添え字である。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum DenyReason {
    /// 買っていない土地のマスを通る。
    NotOwned = 0,
    /// 水辺のマスを通る。
    Water = 1,
    /// 所持金が足りない。
    NotEnoughMoney = 2,
    /// 既存の区間と同じ 1 歩を通る。
    Overlap = 3,
    /// 斜めの区間とマスの角で交わる。
    CornerCrossing = 4,
    /// 高速道路の、内側の端のノード以外のマスを通る。
    HighwayMidway = 5,
    /// 範囲に、取り壊せる道路も施設も建物もない。
    NothingToBulldoze = 6,
    /// 買う土地が、買った土地と辺を接していない。
    NotAdjacent = 7,
    /// 買う土地をもう買ってある。
    AlreadyOwned = 8,
    /// 区画を塗る長方形に、塗れるマス（建物の建ちうる、道路に面した間口から奥へ途切れずに続く、買った陸の空きマス）がない。
    /// 塗れないマスが混ざっていて、塗れるマスだけを塗ったときは、[`ApplyOutcome::AppliedPartly`] に載せて返す。
    NoZonableTile = 9,
    /// 区画を塗っても消しても、変わるマスがない。
    ZoneUnchanged = 10,
    /// 施設か道路を置くマスを、ほかの施設か道路が使っている。
    /// 区画を塗るときは、塗れなかったマスの理由が、建物か施設のあるマスのほうが多いことを示す。
    Occupied = 11,
    /// 施設の間口が、歩道のある縦か横の道路に面していない。
    NoRoadAccess = 12,
    /// 買えるチャンクの枠を使い切っている。人口のマイルストーンに届くと枠が増える。
    NoChunkSlot = 13,
    /// 信号を置くノードが、3 本以上の区間が集まる交差点でない。
    NotJunction = 14,
    /// 信号がもう置いてあるか、外す信号がない。
    SignalUnchanged = 15,
    /// 種類を変える直線が、高速道路でない道路の区間を通らない。
    NoRoadToChange = 16,
    /// 直線が通る道路が、どれもすでにその種類である。
    RoadKindUnchanged = 17,
    /// 交差点の、その向きに、横断歩道を置ける腕（高速道路でない区間）がない。
    NoCrosswalkArm = 18,
    /// 腕の横断歩道が、もうその状態になっている。
    CrosswalkUnchanged = 19,
    /// 線路が、ノードで 45 度より大きく向きを変える。
    RailTooSharp = 20,
    /// 線路のノードに集まる線路が 3 本（分岐 1 つ）を超える。
    RailTooManyBranches = 21,
    /// 路線の駅へ、途中で向きを変えずに線路で届かない。
    RailNoRoute = 22,
    /// 指した駅がない。
    NoSuchStation = 23,
    /// 指した路線がない。
    NoSuchLine = 24,
    /// 路線の数（64）か、路線の駅の数（32）の上限に届いている。環状にした路線にも、もう駅を足せない。
    LineLimit = 25,
    /// 駅がもう路線に入っている（環状にするために最初の駅を指すときを除く）。
    StationInLine = 26,
    /// 路線を作るか延ばすと、共有の区画の待てる所の枠をほかの路線に分けきれず、その路線の本数の上限が 0 になる（走れなくなる）。
    LineStarvesOther = 27,
    /// 線路が高速道路を横切る。踏切は高速道路に置かない。
    HighwayCrossing = 28,
    /// 踏切が、道路に沿って 2 マス以内に交差点か曲がり角のノードを持つ。道路を引いて、既にある踏切の
    /// 2 マス以内に交差点か曲がり角ができるときも、これで断る。
    CrossingNearJunction = 29,
    /// 踏切のマスに、道路のノードか、線路の端、分岐、曲がりのノードを置くことになる。
    NodeOnCrossing = 30,
    /// 踏切のまわりの 8 マスに、ほかの踏切がある。
    CrossingTooClose = 31,
    /// 路線を作るか延ばすと、その路線の本数の上限が 0 になって走れないうえに、ほかの路線の上限を下げる。
    LineStarvesSelf = 32,
    /// マスに発電所も浄水場もないか、指した段がいまの段の 1 つ上でない（もう上げきっているときを含む）。
    NoFacilityToUpgrade = 33,
    /// 人口のマイルストーンに届いていないので、まだ使えない。
    NotUnlocked = 34,
    /// 料金を決めるマスに、共同の駐車場がない。
    NoSharedLot = 35,
    /// 名所は街に 1 つだけで、もう建っている。
    AlreadyBuilt = 36,
    /// バス停を置ける道路がない。
    NoBusRoad = 37,
    /// 交差点か踏切に近くて、バスが路肩に停まれない。
    NoBusStopSpace = 38,
    /// バスが停留所のあいだを走れる道がない。
    NoBusRoute = 39,
    /// 抜くと、停留所が 1 つになる路線がある。
    TooFewStops = 40,
    /// 直線が通る道路が、どれもすでにその向きの一方通行か、両方の向きに通れる道路である。
    OneWayUnchanged = 41,
    /// 一方通行にすると、車が出られないか、入れない所ができる（行き止まりや、街でただ 1 本の高速道路への道など）。
    OneWayTraps = 42,
    /// 交差点の、その向きの腕に、右折レーンを作れない。右へ曲がれる道がないか、腕が短いか、高速道路である。
    NoTurnLaneArm = 43,
    /// 腕の右折レーンが、もうその状態になっている。
    TurnLaneUnchanged = 44,
    /// 線路の坂を置く長さがない。
    RampTooShort = 45,
    /// 坂が、道路かほかの線路にかかる。坂の途中は、下も上も通れない。
    RampBlocked = 46,
    /// 借りられる額の上限を超えている。
    LoanLimit = 47,
}

impl DenyReason {
    pub const ALL: [DenyReason; 48] = [
        DenyReason::NotOwned,
        DenyReason::Water,
        DenyReason::NotEnoughMoney,
        DenyReason::Overlap,
        DenyReason::CornerCrossing,
        DenyReason::HighwayMidway,
        DenyReason::NothingToBulldoze,
        DenyReason::NotAdjacent,
        DenyReason::AlreadyOwned,
        DenyReason::NoZonableTile,
        DenyReason::ZoneUnchanged,
        DenyReason::Occupied,
        DenyReason::NoRoadAccess,
        DenyReason::NoChunkSlot,
        DenyReason::NotJunction,
        DenyReason::SignalUnchanged,
        DenyReason::NoRoadToChange,
        DenyReason::RoadKindUnchanged,
        DenyReason::NoCrosswalkArm,
        DenyReason::CrosswalkUnchanged,
        DenyReason::RailTooSharp,
        DenyReason::RailTooManyBranches,
        DenyReason::RailNoRoute,
        DenyReason::NoSuchStation,
        DenyReason::NoSuchLine,
        DenyReason::LineLimit,
        DenyReason::StationInLine,
        DenyReason::LineStarvesOther,
        DenyReason::HighwayCrossing,
        DenyReason::CrossingNearJunction,
        DenyReason::NodeOnCrossing,
        DenyReason::CrossingTooClose,
        DenyReason::LineStarvesSelf,
        DenyReason::NoFacilityToUpgrade,
        DenyReason::NotUnlocked,
        DenyReason::NoSharedLot,
        DenyReason::AlreadyBuilt,
        DenyReason::NoBusRoad,
        DenyReason::NoBusStopSpace,
        DenyReason::NoBusRoute,
        DenyReason::TooFewStops,
        DenyReason::OneWayUnchanged,
        DenyReason::OneWayTraps,
        DenyReason::NoTurnLaneArm,
        DenyReason::TurnLaneUnchanged,
        DenyReason::RampTooShort,
        DenyReason::RampBlocked,
        DenyReason::LoanLimit,
    ];

    pub fn index(self) -> usize {
        self as usize
    }
}

/// 時間帯の中で、車の経路の遅れを見積もり直す tick。住民の職場の割り当てなど、重い処理の重なる
/// 300 の倍数の tick を避け、時間帯の真ん中にする。
const DELAY_PHASE: u64 = BAND_TICKS / 2;

/// 粗い計算で、住民の組を 1 つ見直すたびに空ける tick 数。1 人あたりゲーム内の約 1 時間 40 分に 1 回になる。
const COARSE_BUCKET_TICKS: u64 = 8;

/// 街全体の状態の入れ物。
///
/// 状態を変えるのは [`World::apply`] と [`World::step`] だけである。
/// tick T の状態は、tick が T 以下のコマンドを番号順に適用し、`step` を T 回済ませたものである。
/// 記録したコマンドは [`World::apply_recorded`] で適用し、どの番号まで適用したかを状態に残す。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct World {
    seed: u64,
    /// 次に進める tick。tick 0 から始め、`step` のたびに 1 増える。
    tick: Tick,
    speed: SimSpeed,
    money: Money,
    tax_permille: [u16; 4],
    /// 共同の駐車場の、借りた枠 1 つあたりの 1 日の料金。
    lot_fees: LotFees,
    /// 入れている街の政策。
    policies: Policies,
    /// 公共サービスの求められ方。
    public: PublicState,
    /// メモリに置いているチャンク。いまは買った土地だけを置く。
    chunks: BTreeMap<ChunkCoord, Chunk>,
    /// 始めてから買ったチャンクの数。最初から買ってあるチャンクは数えない。
    chunks_bought: u32,
    /// 届いた人口のマイルストーンの段階。
    milestone: u32,
    /// マイルストーンによらず、チャンクをいくつでも買える。始める前にだけ決められる。
    unlimited_land: bool,
    /// 収支の 1 日あたりの見込みのうち、24 で割り切れずに次の時間へ持ち越した額。`0..24` である。
    ledger_carry: i64,
    /// 街が借りている額。
    #[serde(default)]
    loan: u32,
    /// 街の目標の進み具合。
    #[serde(default)]
    goals: goals::Goals,
    network: Network,
    population: Population,
    /// 世帯ごとの、車を置く枠。
    car_places: CarPlaces,
    buildings: Buildings,
    /// プレイヤーが置いた公共の施設。置いた順に並ぶ。駅は入れず、`rail` に持つ。
    facilities: Vec<Facility>,
    /// 線路の網と駅。
    rail: Rail,
    /// 建物の需要か施設が変わり、電気と水道の届き方を判定し直す必要がある。
    supply_dirty: bool,
    /// 騒音、汚染、公園の緑。
    environment: Environment,
    lots: growth::LotFronts,
    /// 適用済みの記録の次の番号。記録から続きを回すときは、この番号から適用する。
    next_seq: u64,
    trips: Trips,
    /// 車の経路の費用に足す、混み具合から見積もった遅れ。時間帯ごとに 1 回見積もり直す。
    delays: Delays,
    errands: errand::Errands,
    /// 物流のトラック。
    freight: freight::Freight,
    /// 宅配の車の、回る予定。
    delivery: delivery::Delivery,
    /// 通学の、これから始まる移動と、送り迎えの車。
    school_run: school_run::SchoolRun,
    /// 燃えている建物と、終わったばかりの火事。
    fires: fire::Fires,
    /// 通勤の移動の結果の集計。読み取り用で、状態ハッシュには入れない。
    traffic: traffic::TrafficTally,
    /// 始まりからの転入と転出の世帯と住民の数。読み取り用で、状態ハッシュには入れない。
    migration_totals: people::MigrationTotals,
    router: RouterSlot,
    /// 駅の組の表。路線か線路か道路が変わったら捨て、次に使うときに作り直す。状態に入れない。
    #[serde(skip)]
    planner: ride::PlannerSlot,
}

mod bulldoze;
mod bus;
pub mod carless;
mod catchment;
mod commute;
mod consistency;
mod crossing;
pub mod delivery;
pub mod economy;
mod errand;
pub mod fire;
pub mod freight;
pub mod goals;
pub mod growth;
pub mod happiness_causes;
pub mod life;
pub mod loan;
pub mod people;
pub mod public;
mod ride;
pub mod road_use;
pub mod savings;
pub mod school_run;
mod site;
mod traffic;

pub use bulldoze::BulldozePreview;
pub use bus::BusCall;
pub use catchment::Catchment;
pub use crossing::CrossingDenial;
pub use site::{SiteBlock, SitePreview};
pub use traffic::{
    CarSample, CitizenPlace, CitizenPlaces, CommuteDistances, CommuteTimes, DayTraffic, Traffic,
};

/// 網から作り直せる経路探索。状態に入れず、`World` どうしを比べるときも見ない。
///
/// 書き出すのはグラフを作ったときの網の版だけである。網を変えてからまだ作り直していないときに、
/// 読み戻した街でも次の `sync` で作り直し、通れなくなった移動を探し直すためである。
/// 読み戻したら [`World::rebuild_router`] でグラフを作る。
#[derive(Clone, Debug)]
struct RouterSlot {
    router: AstarRouter,
}

impl Serialize for RouterSlot {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.router.version().serialize(s)
    }
}

impl<'de> Deserialize<'de> for RouterSlot {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<RouterSlot, D::Error> {
        let version = u64::deserialize(d)?;
        Ok(RouterSlot {
            router: AstarRouter::new(&Network::new()).with_version(version),
        })
    }
}

impl PartialEq for RouterSlot {
    fn eq(&self, _: &RouterSlot) -> bool {
        true
    }
}

impl Eq for RouterSlot {}

/// 外部接続の高速道路の通り道。始めたときに買ってある土地の端のマスから外へ向かう。
/// どの辺から出るかと辺のどこから出るかは、種から決める。地形もこの通り道を見て水辺を抑える。
pub fn highway_line(seed: u64) -> Line {
    let side = CHUNK_SIDE as i64;
    let r = i64::from(START_CHUNK_RADIUS);
    let (min, max) = (-r * side, (r + 1) * side - 1);
    let h = mix_words(seed, RngPurpose::TrunkLine, &[0]);
    // 原点のチャンクの幅の中から出す。
    let along = (h >> 8) as i64 & (side - 1);
    let (start, step) = match h % 4 {
        0 => (TilePos::new(max, along), (1, 0)),
        1 => (TilePos::new(min, along), (-1, 0)),
        2 => (TilePos::new(along, max), (0, 1)),
        _ => (TilePos::new(along, min), (0, -1)),
    };
    Line {
        start,
        step,
        len: HIGHWAY_OUTSIDE_TILES,
    }
}

impl World {
    /// 所持金を `money` にして始める。テストとベンチマークで、広い土地を買い進めた街を作るのに使う。
    pub fn new_with_money(seed: u64, money: Money) -> World {
        World {
            money,
            ..World::new(seed)
        }
    }

    /// 買えるチャンクの枠をなくす。テストとベンチマークで、マイルストーンに届く前に広い土地を買うのに使う。
    pub fn with_unlimited_land(self) -> World {
        assert_eq!(self.tick, Tick::ZERO, "始めたあとでは決められない");
        World {
            unlimited_land: true,
            ..self
        }
    }

    pub fn new(seed: u64) -> World {
        let r = START_CHUNK_RADIUS;
        let chunks = (-r..=r)
            .flat_map(|cy| (-r..=r).map(move |cx| ChunkCoord::new(cx, cy)))
            .map(|coord| {
                let mut chunk = Chunk::generate(seed, coord);
                chunk.set_owned();
                (coord, chunk)
            })
            .collect();
        let mut network = Network::new();
        let highway = highway_line(seed);
        network.add_highway(highway.start, highway.end());
        let router = RouterSlot {
            router: AstarRouter::new(&network),
        };
        let mut world = World {
            seed,
            tick: Tick::ZERO,
            speed: SimSpeed::NORMAL,
            money: INITIAL_MONEY,
            tax_permille: [INITIAL_TAX_PERMILLE; 4],
            lot_fees: LotFees::new(INITIAL_PARKING_FEE),
            policies: Policies::default(),
            public: PublicState::default(),
            chunks,
            chunks_bought: 0,
            milestone: 0,
            unlimited_land: false,
            ledger_carry: 0,
            loan: 0,
            goals: goals::Goals::default(),
            network,
            population: Population::default(),
            car_places: CarPlaces::default(),
            buildings: Buildings::with_seed(seed),
            facilities: Vec::new(),
            rail: Rail::new(),
            supply_dirty: false,
            environment: Environment::default(),
            lots: Default::default(),
            next_seq: 0,
            trips: Trips::default(),
            delays: Delays::default(),
            errands: Default::default(),
            freight: Default::default(),
            delivery: Default::default(),
            school_run: Default::default(),
            fires: Default::default(),
            traffic: Default::default(),
            migration_totals: Default::default(),
            router,
            planner: Default::default(),
        };
        let coords: Vec<ChunkCoord> = world.chunks.keys().copied().collect();
        for coord in coords {
            world.sync_chunk_roads(coord);
        }
        world
    }

    /// マスの使い道を道路と線路の網に合わせて書き直し、変えたチャンクの版を上げる。メモリにないチャンクのマスは飛ばす。
    /// 道路と線路の両方が通れば踏切、道路だけなら道路、駅の敷地なら駅、線路だけなら線路、上を高架が通るだけなら
    /// 高架の下、どれでもなければ空きにする。
    /// 線路の網の踏切の一覧もそろえる。
    fn sync_road_tiles(&mut self, tiles: impl IntoIterator<Item = TilePos>) {
        let tiles: Vec<TilePos> = tiles.into_iter().collect();
        if !self.rail.is_unused() {
            self.sync_crossings(&tiles);
        }
        let mut edits = BTreeMap::<ChunkCoord, Vec<(usize, TileUse)>>::new();
        for t in tiles {
            let Some(coord) = t.chunk().filter(|c| self.chunks.contains_key(c)) else {
                continue;
            };
            let (lx, ly) = t.local();
            let u = if self.network.is_road_tile(t) {
                if !self.rail.is_unused() && self.rail.is_rail_tile(t) {
                    TileUse::Crossing
                } else {
                    TileUse::Road
                }
            } else if self.rail.is_unused() {
                TileUse::Empty
            } else if self.rail.station_at(t).is_some() {
                TileUse::Station
            } else if self.rail.is_rail_tile(t) {
                TileUse::Rail
            } else if self.rail.is_under_viaduct(t) {
                TileUse::Viaduct
            } else {
                TileUse::Empty
            };
            edits
                .entry(coord)
                .or_default()
                .push((local_index(lx, ly), u));
        }
        let touched = World::edited_tiles(&edits);
        for (coord, list) in edits {
            let chunk = self.chunks.get_mut(&coord).expect("チャンクがない");
            chunk.edit_layer(Layer::Ground, |tiles| {
                for (i, u) in list {
                    tiles.occupancy[i] = u;
                    // 道路か線路を引いたマスの区画は消える。
                    if u != TileUse::Empty {
                        tiles.zone[i] = None;
                    }
                }
            });
        }
        self.refresh_lot_fronts(touched);
    }

    /// マスの区画。メモリにないチャンクのマスは `None` である。
    pub fn zone_at(&self, t: TilePos) -> Option<Zone> {
        let chunk = self.chunks.get(&t.chunk()?)?;
        let (lx, ly) = t.local();
        chunk.layer(Layer::Ground)?.zone[local_index(lx, ly)]
    }

    /// 区画の表をまとめて書き換え、変えたチャンクの版を上げる。
    fn write_zones(&mut self, edits: BTreeMap<ChunkCoord, Vec<(usize, Option<Zone>)>>) {
        let touched = World::edited_tiles(&edits);
        for (coord, list) in edits {
            let chunk = self.chunks.get_mut(&coord).expect("チャンクがない");
            chunk.edit_layer(Layer::Ground, |tiles| {
                for (i, z) in list {
                    tiles.zone[i] = z;
                }
            });
        }
        self.refresh_lot_fronts(touched);
    }

    /// 長方形の中の、区画を塗れるマスに `zone` を塗る。`None` なら区画を消す。
    ///
    /// 塗るとき、塗れなかったマス（`zone` が載っていない、塗れないマス）が 1 つでもあれば、理由を問わず
    /// [`ApplyOutcome::AppliedPartly`] を返す。道路のマスは、区画を載せる所ではないので、塗れなかったマスに数えない。
    /// 1 マスも新しく塗れなければ断る。塗れなかったマスがあるときの理由は、建物か施設のマスのほうが、
    /// それ以外（道路を除く）のマスより多ければ [`DenyReason::Occupied`]、そうでなければ [`DenyReason::NoZonableTile`] である。
    /// 同じ区画がすでに載ったマスは、空きでも建物が建っていても、塗れたものとして同じに数える。
    /// 塗れなかったマス（道路を除く）が 1 つもなければ [`DenyReason::ZoneUnchanged`] である。
    fn paint_zone(&mut self, area: TileRect, zone: Option<Zone>) -> ApplyOutcome {
        // 塗れるのは、建物の建ちうるマス（道路に面した間口から奥へ途切れずに続くマス）だけである。
        // 道路から奥行きの範囲にあっても、間口との間に塗れないマスを挟んで切れたマスは塗らない。
        let near = zone.map(|z| self.buildable_mask(area, Some(z)));
        let mut edits = BTreeMap::<ChunkCoord, Vec<(usize, Option<Zone>)>>::new();
        // 塗れなかったマスのうち、建物か施設のマスと、道路でも建物でもないマスの数。
        let mut unpainted = false;
        let mut partly = false;
        let mut blocked_by_building = 0_u64;
        let mut blocked_otherwise = 0_u64;
        for (i, t) in tiles_of(area).enumerate() {
            let Some((coord, chunk)) = t.chunk().and_then(|c| self.chunks.get_key_value(&c)) else {
                // メモリにないチャンクは、買っていない土地である。
                if zone.is_some() {
                    unpainted = true;
                    partly = true;
                    blocked_otherwise += 1;
                }
                continue;
            };
            let tiles = chunk.layer(Layer::Ground).expect("地上の層がない");
            let (lx, ly) = t.local();
            let idx = local_index(lx, ly);
            if let Some(near) = &near {
                let can = near[i]
                    && tiles.occupancy[idx] == TileUse::Empty
                    && self.check_buildable(t).is_ok();
                if !can {
                    // すでに同じ区画が載っているマスは、塗り直す必要がないので、塗れたものとして数える。
                    if tiles.zone[idx] != zone {
                        unpainted = true;
                        match tiles.occupancy[idx] {
                            TileUse::Building | TileUse::Facility | TileUse::Station => {
                                partly = true;
                                blocked_by_building += 1;
                            }
                            // 線路と踏切と高架の下のマスも、道路のマスと同じく区画を載せる所ではない。
                            TileUse::Road
                            | TileUse::Rail
                            | TileUse::Crossing
                            | TileUse::Viaduct => {}
                            TileUse::Empty => {
                                partly = true;
                                blocked_otherwise += 1;
                            }
                        }
                    }
                    continue;
                }
            }
            if tiles.zone[idx] != zone {
                edits.entry(*coord).or_default().push((idx, zone));
            }
        }
        if edits.is_empty() {
            let reason = if zone.is_none() || !unpainted {
                DenyReason::ZoneUnchanged
            } else if blocked_by_building > blocked_otherwise {
                DenyReason::Occupied
            } else {
                DenyReason::NoZonableTile
            };
            return ApplyOutcome::Denied(reason);
        }
        self.write_zones(edits);
        self.refresh_buildings();
        if partly {
            ApplyOutcome::AppliedPartly(DenyReason::NoZonableTile)
        } else {
            ApplyOutcome::Applied
        }
    }

    /// 長方形の中で、道路から奥行きの範囲を外れた区画を消す。
    fn prune_zones(&mut self, area: TileRect) {
        let near = near_road(&self.network, area);
        let mut edits = BTreeMap::<ChunkCoord, Vec<(usize, Option<Zone>)>>::new();
        for (i, t) in tiles_of(area).enumerate() {
            if near[i] || self.zone_at(t).is_none() {
                continue;
            }
            let (lx, ly) = t.local();
            let coord = t.chunk().expect("区画のあるマスのチャンクがない");
            edits
                .entry(coord)
                .or_default()
                .push((local_index(lx, ly), None));
        }
        self.write_zones(edits);
    }

    /// メモリに置いたばかりのチャンクに、そこを通る道路を書く。
    fn sync_chunk_roads(&mut self, coord: ChunkCoord) {
        let tiles: Vec<TilePos> = self
            .network
            .segments_in_chunk(coord)
            .iter()
            .filter_map(|s| self.network.segment_line(*s))
            .flat_map(|l| l.tiles().collect::<Vec<_>>())
            .filter(|t| t.chunk() == Some(coord))
            .collect();
        self.sync_road_tiles(tiles);
    }

    pub fn network(&self) -> &Network {
        &self.network
    }

    /// 道路を引けるマスか。買った土地で、水辺でないマスである。
    pub fn is_buildable(&self, t: TilePos) -> bool {
        self.check_buildable(t).is_ok()
    }

    /// 道路を引けるマスか確かめ、引けないなら理由を返す。
    pub fn check_buildable(&self, t: TilePos) -> Result<(), DenyReason> {
        let chunk = t
            .chunk()
            .and_then(|c| self.chunks.get(&c))
            .filter(|c| c.owned())
            .ok_or(DenyReason::NotOwned)?;
        let (lx, ly) = t.local();
        if chunk.terrain().is_water(lx, ly) {
            return Err(DenyReason::Water);
        }
        Ok(())
    }

    /// 道路 `from` → `to` を、端のすぐ外にある既存の道路につなげた形にして返す。
    ///
    /// 始点か終点が道路のないマスで、引く向きの 1 歩外のマスに、つなげられる道路（高速道路の内側の端、
    /// ほかの道路の端や途中）があれば、そのマスまで 1 マス延ばす。延ばした先で交差点ができる。
    /// 向きが違う（横や平行に隣り合う）道路には延ばさない。延ばした道路が引けないとき
    /// （土地を買っていない、重なる、道路や線路と角で交わる、所持金が足りないなど）は延ばさない。
    pub fn joined_road(&self, from: TilePos, to: TilePos, kind: RoadKind) -> (TilePos, TilePos) {
        if Line::between(from, to).is_err() {
            return (from, to);
        }
        let (dx, dy) = ((to.x - from.x).signum(), (to.y - from.y).signum());
        let bare = |t: TilePos| self.network.segments_through(t).is_empty();
        let join = |t: TilePos| self.network.is_joinable(t) && self.check_buildable(t).is_ok();
        let before = TilePos::new(from.x - dx, from.y - dy);
        let after = TilePos::new(to.x + dx, to.y + dy);
        let start = bare(from) && join(before);
        let end = bare(to) && join(after);
        let tries = [(start, end), (start, false), (false, end)];
        for (s, e) in tries {
            if !(s || e) {
                continue;
            }
            let (f, t) = (if s { before } else { from }, if e { after } else { to });
            if let Ok(longer) = Line::between(f, t)
                && self.network.check_road(&longer).is_ok()
                && !self.rail.crosses_corner(&longer)
                && self.check_road_crossings(&longer).is_ok()
                && road_cost(kind, &longer) <= self.money
            {
                return (f, t);
            }
        }
        (from, to)
    }

    fn build_road(&mut self, from: TilePos, to: TilePos, kind: RoadKind) -> ApplyOutcome {
        let Ok(line) = Line::between(from, to) else {
            return ApplyOutcome::Rejected;
        };
        if let Err(reason) = line.tiles().try_for_each(|t| self.check_buildable(t)) {
            return ApplyOutcome::Denied(reason);
        }
        if line.tiles().any(|t| {
            self.tile_state(t)
                .is_some_and(|(_, u)| matches!(u, TileUse::Facility | TileUse::Station))
        }) {
            return ApplyOutcome::Denied(DenyReason::Occupied);
        }
        // 既にある踏切のマスを通ると、そこに道路のノードができる。
        if line.tiles().any(|t| {
            self.tile_state(t)
                .is_some_and(|(_, u)| u == TileUse::Crossing)
        }) {
            return ApplyOutcome::Denied(DenyReason::NodeOnCrossing);
        }
        // 線路とマスの角で交わる道路は、踏切にできないので断る。
        if self.rail.crosses_corner(&line) {
            return ApplyOutcome::Denied(DenyReason::CornerCrossing);
        }
        let crossings = match self.check_road_crossings(&line) {
            Ok(c) => c,
            Err(reason) => return ApplyOutcome::Denied(reason),
        };
        let cost = road_cost(kind, &line);
        if self.money < cost {
            return ApplyOutcome::Denied(DenyReason::NotEnoughMoney);
        }
        if let Err(reason) = self.network.check_road(&line) {
            return ApplyOutcome::Denied(reason);
        }
        self.trips
            .note_before_change(&self.network, &self.network.split_targets(&line));
        self.network
            .build_road(&line, kind)
            .expect("引けると確かめた道路が引けない");
        self.trips.leave_turn_lanes(&self.network);
        self.money = self.money - cost;
        for c in crossings {
            self.rail.split_for_crossing(c);
        }
        self.sync_road_tiles(line.tiles().collect::<Vec<_>>());
        self.refresh_buildings();
        ApplyOutcome::Applied
    }

    /// 線路を引く。土地と所持金は道路と同じく確かめる。道路のマスと、駅と施設のマスは通れない。
    /// 駅のマスは、駅の線路の端のマスで線路を始めるか終えるときだけ通れる。建物のマスを通れば、その建物は取り壊す。
    fn build_rail(&mut self, from: TilePos, to: TilePos, layer: Layer) -> ApplyOutcome {
        let Ok(line) = Line::between(from, to) else {
            return ApplyOutcome::Rejected;
        };
        let plan = self.rail.plan_rail(&line, layer);
        let cost = match self.check_rail_plan(&plan) {
            Ok(cost) => cost,
            Err(reason) => return ApplyOutcome::Denied(reason),
        };
        let extra = self
            .check_rail_crossings(&plan)
            .expect("確かめた踏切が置けない");
        if let Err(reason) = self.rail.build_plan(&plan, &extra) {
            return ApplyOutcome::Denied(reason);
        }
        self.money = self.money - cost;
        self.sync_road_tiles(line.tiles().collect::<Vec<_>>());
        self.refresh_buildings();
        ApplyOutcome::Applied
    }

    /// 線路を地上に引けるかを、状態を変えずに調べる。引けるなら建設費を返す。
    pub fn check_build_rail(&self, line: &Line) -> Result<Money, DenyReason> {
        self.check_rail_plan(&self.rail.plan_rail(line, Layer::Ground))
    }

    /// 計画のとおりに線路を引けるかを、状態を変えずに調べる。引けるなら建設費を返す。
    /// 画面が引く前に理由と費用を示すために公開してあり、`BuildRail` と `BuildElevatedRail` の適用と同じ順で調べる。
    ///
    /// 高架は、道路（高速道路と交差点も）、線路、水辺の上を越えられる。駅と施設の上は通れず、建物は地上の線路と
    /// 同じく取り壊す。道路の真上に沿って走ることはできない。下の道路が見えなくなるためである。
    pub fn check_rail_plan(&self, plan: &RailPlan) -> Result<Money, DenyReason> {
        let line = &plan.line;
        (0..=line.len).try_for_each(|k| match self.check_buildable(line.tile(k)) {
            Err(DenyReason::Water) if plan.is_overhead(k) => Ok(()),
            r => r,
        })?;
        if plan.level().is_none() {
            return Err(DenyReason::RampTooShort);
        }
        let blocked = (0..=line.len).any(|k| {
            let t = line.tile(k);
            match self.tile_state(t).map(|(_, u)| u) {
                Some(TileUse::Facility) => true,
                Some(TileUse::Station) => {
                    !((k == 0 || k == line.len) && self.rail.is_station_end(t))
                }
                Some(
                    TileUse::Empty
                    | TileUse::Building
                    | TileUse::Rail
                    | TileUse::Road
                    | TileUse::Crossing
                    | TileUse::Viaduct,
                )
                | None => false,
            }
        });
        if blocked {
            return Err(DenyReason::Occupied);
        }
        // 坂の途中は、道路を通さない。
        let on_road = |k: &u64| self.network.is_road_tile(line.tile(*k));
        if (0..=line.len).any(|k| plan.is_inside_ramp(k) && on_road(&k))
            || plan.ramp_lines().any(|l| self.network.crosses_corner(&l))
        {
            return Err(DenyReason::RampBlocked);
        }
        let extra = match plan.layer {
            Layer::Elevated => {
                if self.network.shares_steps(line) {
                    return Err(DenyReason::Occupied);
                }
                BTreeSet::new()
            }
            Layer::Ground | Layer::Underground => {
                // 道路とマスの角で交わる線路は、踏切にできないので断る。
                if plan
                    .level_line()
                    .is_some_and(|l| self.network.crosses_corner(&l))
                {
                    return Err(DenyReason::CornerCrossing);
                }
                // 道路を横切るマスは、踏切の決まりを満たすときだけ通れる。
                self.check_rail_crossings(plan)?
            }
        };
        let cost = plan.cost();
        if self.money < cost {
            return Err(DenyReason::NotEnoughMoney);
        }
        self.rail.check_plan(plan, &extra)?;
        Ok(cost)
    }

    /// 線路の網と駅。
    pub fn rail(&self) -> &Rail {
        &self.rail
    }

    /// 直線と同じ 1 歩を通る道路の区間を、区間ごと `kind` に変える。費用は区間ごとの建設費の差額で、
    /// 下げるときは払い戻さない。通るマスは変わらないので、区画、間口、建物はそのまま残る。
    /// 建物と施設の出入口は区間の ID を指しているので、付け直す。
    fn upgrade_road(&mut self, from: TilePos, to: TilePos, kind: RoadKind) -> ApplyOutcome {
        let Ok(line) = Line::between(from, to) else {
            return ApplyOutcome::Rejected;
        };
        let change = match self.network.plan_road_kind(&line, kind) {
            Ok(change) => change,
            Err(reason) => return ApplyOutcome::Denied(reason),
        };
        // 下げるだけなら費用がかからないので、借金があっても下げられる。
        if change.cost > Money::ZERO && self.money < change.cost {
            return ApplyOutcome::Denied(DenyReason::NotEnoughMoney);
        }
        self.money = self.money - change.cost;
        // 区間を消す前に、その区間を通る移動の車線の番号と描いていたずれを控え、その場で探し直す。
        self.trips
            .note_before_change(&self.network, &change.segments.iter().copied().collect());
        self.network.change_road_kind(&change);
        self.refresh_buildings();
        let lost = self.trips.reroute(&self.network, &mut self.router.router);
        self.end_commutes(lost);
        ApplyOutcome::Applied
    }

    fn set_one_way(&mut self, from: TilePos, to: TilePos, on: bool) -> ApplyOutcome {
        let Ok(line) = Line::between(from, to) else {
            return ApplyOutcome::Rejected;
        };
        let changes = match self.check_one_way(&line, on) {
            Ok(changes) => changes,
            Err(reason) => return ApplyOutcome::Denied(reason),
        };
        self.trips
            .note_before_change(&self.network, &changes.iter().map(|c| c.segment).collect());
        self.network.change_one_way(&changes);
        self.refresh_buildings();
        let lost = self.trips.reroute(&self.network, &mut self.router.router);
        self.end_commutes(lost);
        ApplyOutcome::Applied
    }

    /// 直線 `line` の道路を一方通行にするか戻すときに、変わる区間。できなければ断る理由を返す。状態は変えない。
    /// 画面が、選べる向きを示すために公開してある。
    pub fn check_one_way(&self, line: &Line, on: bool) -> Result<Vec<FlowChange>, DenyReason> {
        let changes = self.network.plan_one_way(line, on)?;
        if on && strands_cars(&self.network, &changes) {
            return Err(DenyReason::OneWayTraps);
        }
        Ok(changes)
    }

    // 消した道路の建設費は払い戻さない。
    // 施設と建物も道路と同じく、長方形にかかれば取り除く。建物の下の区画は残すので、需要があればまた建つ。
    fn bulldoze(&mut self, area: TileRect) -> ApplyOutcome {
        let cleared = self.bulldoze_facilities(area) + self.bulldoze_buildings(area);
        let rail = self.rail.bulldoze(area);
        self.trips
            .note_before_change(&self.network, &self.network.bulldoze_targets(area));
        let removed = match self.network.bulldoze(area) {
            Ok(removed) => removed,
            Err(_) if cleared > 0 || !rail.is_empty() => Vec::new(),
            Err(reason) => return ApplyOutcome::Denied(reason),
        };
        self.trips.leave_turn_lanes(&self.network);
        self.sync_road_tiles(
            removed
                .iter()
                .flat_map(|l| l.tiles().collect::<Vec<_>>())
                .chain(rail.tiles())
                .collect::<Vec<_>>(),
        );
        // 消した道路にだけ面していた区画も消える。
        for line in &removed {
            self.prune_zones(around(line.start, line.end()));
        }
        self.refresh_buildings();
        if cleared > 0 {
            self.refresh_environment();
            self.refresh_public();
        }
        ApplyOutcome::Applied
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// 書き出しに入れない、種から写した値と、状態から作り直せる値を作り直す。書き出しから読み戻したあとに呼ぶ。
    pub(crate) fn restore_derived(&mut self) {
        self.buildings.set_seed(self.seed);
        self.buildings.restore_zones();
        self.rail.restore_plans();
        self.trips.restore_due();
        self.car_places.restore();
    }

    /// 次に進める tick。これまでに進めた tick 数でもある。
    pub fn tick(&self) -> Tick {
        self.tick
    }

    pub fn speed(&self) -> SimSpeed {
        self.speed
    }

    pub fn money(&self) -> Money {
        self.money
    }

    pub fn tax_permille(&self, zone: ZoneKind) -> u16 {
        self.tax_permille[zone.index()]
    }

    /// 共同の駐車場の、借りた枠 1 つあたりの 1 日の街の料金。自分の料金を決めた駐車場は [`LotFees::of`] で引く。
    pub fn parking_fee(&self) -> u16 {
        self.lot_fees.city()
    }

    /// 共同の駐車場の料金。
    pub fn lot_fees(&self) -> &LotFees {
        &self.lot_fees
    }

    /// 入れている街の政策。
    pub fn policies(&self) -> Policies {
        self.policies
    }

    pub fn chunk(&self, coord: ChunkCoord) -> Option<&Chunk> {
        self.chunks.get(&coord)
    }

    /// メモリに置いているチャンクを座標の順に返す。
    pub fn chunks(&self) -> impl Iterator<Item = &Chunk> {
        self.chunks.values()
    }

    pub fn trips(&self) -> &Trips {
        &self.trips
    }

    /// 網が変わっていたら経路探索を作り直し、通れなくなった移動を探し直す。
    fn sync_router(&mut self) {
        if self.router.router.sync(&self.network) {
            let lost = self.trips.reroute(&self.network, &mut self.router.router);
            self.end_commutes(lost);
        }
    }

    /// `from` から `to` へ歩く移動を作る。住民の予定とつなぐまで、テストとシナリオから移動を作る入口にする。
    /// 出入口が歩道の上にないか、つながっていなければ `None`。
    pub fn spawn_walk(&mut self, from: SidewalkPos, to: SidewalkPos) -> Option<TripId> {
        self.sync_router();
        let now = self.tick;
        self.trips
            .spawn(&self.network, &mut self.router.router, from, to, now)
    }

    /// 建物 `from` から建物 `to` へ、歩く → 車 → 歩く で向かう移動を作る。`spawn_walk` と同じく、
    /// 住民の予定とつなぐまでの入口にする。行き先の近くがどこも満車か、つながっていなければ `None`。
    pub fn spawn_drive(&mut self, from: BuildingId, to: BuildingId) -> Option<TripId> {
        self.sync_router();
        let now = self.tick;
        let (net, router) = (&self.network, &mut self.router.router);
        let sites = (&self.buildings, self.facilities.as_slice());
        self.trips.spawn_drive(net, router, sites, (from, to), now)
    }

    /// マスの範囲 `rect` にいる移動体を ID の順に返す。状態は変えない。
    pub fn movers_in(&self, rect: TileRect) -> Vec<Mover> {
        // 範囲はコマンドで指せる広さに切り詰める。その外にマスはないので、結果は変わらない。
        let edge = |t: i64| {
            let t = t.clamp(-WORLD_LIMIT, WORLD_LIMIT + 1);
            Mm(t.checked_mul(TILE_MM).expect("座標があふれた"))
        };
        let min = WorldPos::new(edge(rect.min.x), edge(rect.min.y));
        let max = WorldPos::new(
            edge(rect.max.x.saturating_add(1)),
            edge(rect.max.y.saturating_add(1)),
        );
        let mut found = self.trips.movers_in(&self.network, min, max);
        let stopped = self.trips.curb_movers(&self.network, self.tick);
        if !stopped.is_empty() {
            let inside =
                |m: &Mover| (min.x..max.x).contains(&m.pos.x) && (min.y..max.y).contains(&m.pos.y);
            found.extend(stopped.into_iter().filter(inside));
            found.sort_by_key(|m| m.id);
        }
        found
    }

    /// 歩く人 `id` の、交差点の前後で歩道の角を回って描くための道筋（[`crate::WalkPath`]）。状態は変えない。
    pub fn walk_path(&self, id: TripId) -> Option<crate::WalkPath> {
        self.trips.walk_path(&self.network, id)
    }

    /// プレイヤーが置いた公共の施設。置いた順に並ぶ。
    pub fn facilities(&self) -> &[Facility] {
        &self.facilities
    }

    /// 区画に建った建物。
    pub fn buildings(&self) -> &Buildings {
        &self.buildings
    }

    /// 騒音、汚染、公園の緑。
    pub fn environment(&self) -> &Environment {
        &self.environment
    }

    pub fn population(&self) -> &Population {
        &self.population
    }

    #[cfg(any(test, feature = "test-util"))]
    pub(crate) fn network_mut(&mut self) -> &mut Network {
        &mut self.network
    }

    #[cfg(test)]
    pub(crate) fn population_mut(&mut self) -> &mut Population {
        &mut self.population
    }

    pub fn is_owned(&self, coord: ChunkCoord) -> bool {
        self.chunk(coord).is_some_and(|c| c.owned())
    }

    /// 次に買うチャンクの値段。買うたびに一定額ずつ上がる。
    pub fn next_chunk_price(&self) -> Money {
        CHUNK_BASE_PRICE + Money(CHUNK_PRICE_STEP.0 * i64::from(self.chunks_bought))
    }

    /// 買ったチャンクの数。始めたときに買ってあるチャンクは数えない。
    pub fn chunks_bought(&self) -> u32 {
        self.chunks_bought
    }

    /// まだ買っておらず、買った土地と辺を接するチャンクか。
    pub fn can_buy_chunk(&self, coord: ChunkCoord) -> bool {
        self.check_buy_chunk(coord).is_ok()
    }

    /// チャンクを買えるか確かめ、買えないなら理由を返す。所持金は見ない。
    pub fn check_buy_chunk(&self, coord: ChunkCoord) -> Result<(), DenyReason> {
        if self.is_owned(coord) {
            Err(DenyReason::AlreadyOwned)
        } else if !coord.edge_neighbors().any(|n| self.is_owned(n)) {
            Err(DenyReason::NotAdjacent)
        } else if self.chunks_bought >= self.chunk_slots() {
            Err(DenyReason::NoChunkSlot)
        } else {
            Ok(())
        }
    }

    fn buy_chunk(&mut self, coord: ChunkCoord) -> ApplyOutcome {
        let price = self.next_chunk_price();
        if let Err(reason) = self.check_buy_chunk(coord) {
            return ApplyOutcome::Denied(reason);
        }
        if self.money < price {
            return ApplyOutcome::Denied(DenyReason::NotEnoughMoney);
        }
        self.money = self.money - price;
        self.chunks_bought += 1;
        let fresh = !self.chunks.contains_key(&coord);
        let seed = self.seed;
        self.chunks
            .entry(coord)
            .or_insert_with(|| Chunk::generate(seed, coord))
            .set_owned();
        if fresh {
            self.sync_chunk_roads(coord);
        }
        self.refresh_environment();
        ApplyOutcome::Applied
    }

    /// 適用済みの記録の次の番号。
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// 記録の通し番号 `seq` のコマンドを適用し、適用済みの番号を進める。
    pub fn apply_recorded(&mut self, seq: u64, command: &Command) -> ApplyOutcome {
        assert!(seq >= self.next_seq, "記録 {seq} はもう適用してある");
        self.next_seq = seq.checked_add(1).expect("記録の番号があふれた");
        self.apply(command)
    }

    /// コマンドを 1 つ適用する。記録を通さないので、適用済みの番号は進めない。
    pub fn apply(&mut self, command: &Command) -> ApplyOutcome {
        if command.validate().is_err() {
            return ApplyOutcome::Rejected;
        }
        // 本数を変えても、上限で抑えられて走らせる本数が変わらなければ、駅の組の表は同じになる。本数で共有の区画の
        // 枠を分けるので、ほかの路線の走らせる本数も変わることがある。
        let allowed = |w: &World| -> Vec<(LineId, u8)> {
            let trains = w.rail.lines().map(|(id, l)| (id, l.allowed()));
            let buses = w.rail.bus_lines().map(|(id, l)| (id, l.buses));
            trains.chain(buses).collect()
        };
        let allowed_before = match command {
            Command::SetLineTrains { .. } => allowed(self),
            _ => Vec::new(),
        };
        let outcome = self.apply_valid(command);
        if outcome == ApplyOutcome::Applied
            && matches!(
                command,
                Command::BuildRoad { .. }
                    | Command::UpgradeRoad { .. }
                    | Command::SetOneWay { .. }
                    | Command::BuildRail { .. }
                    | Command::BuildElevatedRail { .. }
                    | Command::Bulldoze { .. }
                    // 停まれる所は停止線から測り、停止線の位置は横断歩道の有無で変わる。
                    | Command::SetCrosswalk { .. }
            )
        {
            self.prune_bus_lines();
        }
        self.trips.forget_lots(&self.buildings);
        // 路線か線路か道路か、路線の走らせる本数が変わったら、駅の組の表を作り直す。乗り換えの進路は、走らせる
        // 本数で待ちを見込んで絞るためである。
        match command {
            Command::SetSimSpeed { .. }
            | Command::SetTaxRate { .. }
            | Command::SetParkingFee { .. }
            | Command::SetLotFee { .. }
            | Command::SetFare { .. }
            | Command::SetLineFare { .. }
            | Command::PaintZone { .. }
            | Command::UpgradeFacility { .. }
            | Command::SetPolicy { .. }
            | Command::SetLoan { .. }
            | Command::SetSignal { .. }
            | Command::SetCrosswalk { .. }
            | Command::SetTurnLane { .. } => {}
            Command::BuyChunk { .. }
            | Command::BuildRoad { .. }
            | Command::UpgradeRoad { .. }
            | Command::SetOneWay { .. }
            | Command::BuildRail { .. }
            | Command::BuildElevatedRail { .. }
            | Command::CreateLine { .. }
            | Command::ExtendLine { .. }
            | Command::InsertLineStation { .. }
            | Command::CreateBusLine { .. }
            | Command::ExtendBusLine { .. }
            | Command::MoveBusStop { .. }
            | Command::InsertBusStop { .. }
            | Command::RemoveBusStop { .. }
            | Command::RemoveLine { .. }
            | Command::Bulldoze { .. }
            | Command::PlaceBuilding { .. } => self.planner.forget(),
            Command::SetLineTrains { .. } => {
                if allowed(self) != allowed_before {
                    self.planner.forget();
                }
            }
        }
        // 路線や駅がなくなって乗れなくなった人を、歩く移動に戻す。
        self.release_rail_exits();
        self.rail.forget_lost_lines();
        outcome
    }

    fn apply_valid(&mut self, command: &Command) -> ApplyOutcome {
        if matches!(
            command,
            Command::BuildRoad { .. }
                | Command::UpgradeRoad { .. }
                | Command::SetOneWay { .. }
                | Command::Bulldoze { .. }
        ) {
            self.trips.catch_up(&self.network);
        }
        match *command {
            Command::SetSimSpeed { speed } => {
                self.speed = speed;
                ApplyOutcome::Applied
            }
            Command::SetTaxRate { zone, permille } => {
                self.tax_permille[zone.index()] = permille;
                ApplyOutcome::Applied
            }
            // 上限を超えた世帯が枠を返すのは、1 日 1 回の見直しのときである。
            Command::SetParkingFee { fee } => {
                self.lot_fees.set_city(fee);
                ApplyOutcome::Applied
            }
            Command::SetLotFee { at, fee } => self.set_lot_fee(at, fee),
            Command::SetFare { fare } => {
                self.rail.set_fare(fare);
                ApplyOutcome::Applied
            }
            Command::SetLineFare { line, fare } => outcome(self.rail.set_line_fare(line, fare)),
            Command::BuyChunk { coord } => self.buy_chunk(coord),
            Command::BuildRoad { from, to, kind } => self.build_road(from, to, kind),
            Command::UpgradeRoad { from, to, kind } => self.upgrade_road(from, to, kind),
            Command::SetOneWay { from, to, on } => self.set_one_way(from, to, on),
            Command::BuildRail { from, to } => self.build_rail(from, to, Layer::Ground),
            Command::BuildElevatedRail { from, to } => self.build_rail(from, to, Layer::Elevated),
            Command::CreateLine { from, to } => {
                outcome(self.rail.create_line(from, to).map(|_| ()))
            }
            Command::ExtendLine { line, station } => outcome(self.rail.extend_line(line, station)),
            Command::InsertLineStation {
                line,
                after_index,
                station,
            } => outcome(self.rail.insert_line_station(line, after_index, station)),
            Command::CreateBusLine { from, to } => outcome(self.create_bus_line(from, to)),
            Command::ExtendBusLine { line, at } => outcome(self.extend_bus_line(line, at)),
            Command::MoveBusStop { stop, at } => outcome(self.move_bus_stop(stop, at)),
            Command::InsertBusStop {
                line,
                after_index,
                at,
            } => outcome(self.insert_bus_stop(line, after_index, at)),
            Command::RemoveBusStop { stop } => outcome(self.remove_bus_stop(stop)),
            Command::RemoveLine { line } if line.is_bus() => outcome(self.remove_bus_line(line)),
            Command::RemoveLine { line } => outcome(self.rail.remove_line(line)),
            Command::SetLineTrains { line, trains } if line.is_bus() => {
                outcome(self.rail.set_line_buses(line, trains))
            }
            Command::SetLineTrains { line, trains } => {
                outcome(self.rail.set_line_trains(line, trains))
            }
            Command::Bulldoze { area } => self.bulldoze(area),
            Command::PaintZone { area, zone } => self.paint_zone(area, zone),
            Command::PlaceBuilding { kind, at, rotation } => self.place_service(kind, at, rotation),
            Command::UpgradeFacility { at, level } => self.upgrade_facility(at, level),
            Command::SetPolicy { policy, on } => self.set_policy(policy, on),
            Command::SetLoan { amount } => self.set_loan(amount),
            Command::SetSignal { node, on } => match self.network.set_signal(node, on) {
                Ok(()) => {
                    self.router.router.set_signals(&self.network);
                    ApplyOutcome::Applied
                }
                Err(reason) => ApplyOutcome::Denied(reason),
            },
            Command::SetCrosswalk { node, arm, on } => {
                match self.network.set_crosswalk(node, arm, on) {
                    Ok(()) => {
                        self.trips.leave_turn_lanes(&self.network);
                        ApplyOutcome::Applied
                    }
                    Err(reason) => ApplyOutcome::Denied(reason),
                }
            }
            Command::SetTurnLane { node, arm, on } => self.set_turn_lane(node, arm, on),
        }
    }

    /// 右折レーンを足すか、なくす。足すときだけ費用がかかり、なくしても払い戻さない。
    fn set_turn_lane(&mut self, node: NodeId, arm: Heading, on: bool) -> ApplyOutcome {
        if let Err(reason) = self.network.check_turn_lane(node, arm, on) {
            return ApplyOutcome::Denied(reason);
        }
        if on {
            if self.money < TURN_LANE_COST {
                return ApplyOutcome::Denied(DenyReason::NotEnoughMoney);
            }
            self.money = self.money - TURN_LANE_COST;
        }
        self.network.set_turn_lane(node, arm, on);
        if !on {
            self.trips.leave_turn_lanes(&self.network);
        }
        ApplyOutcome::Applied
    }

    /// 1 tick 進める。
    pub fn step(&mut self) {
        self.step_with(update_citizen);
    }

    /// 住民の 1 人ぶんの処理を `update` にして 1 tick 進める。
    pub(crate) fn step_with<F>(&mut self, update: F)
    where
        F: Fn(&CitizenContext, CitizenId, CitizenRow) -> Option<CitizenChange> + Sync,
    {
        self.sync_router();
        // 計算を切り替えるのは tick の頭だけである。
        let detail = self.speed.detail();
        let coarse = detail != Detail::Fine;
        if let Some(delays) = self.trips.begin_tick(&self.network, self.tick, detail) {
            self.delays = delays;
            self.router.router.set_delays(&self.delays);
        }
        let (seed, tick, tax_permille) = (self.seed, self.tick, self.tax_permille);
        let buildings = &self.buildings;
        let (car_places, facilities, lot_fees) =
            (&self.car_places, &self.facilities[..], &self.lot_fees);
        let environment = &self.environment;
        let policies = self.policies;
        let public_need = self.public.need;
        // 点数は 1 日に少しずつしか動かないので、粗い計算では住民 1 人を見直す間を空ける。
        let bucket = if !coarse {
            Some(bucket_at(tick))
        } else {
            let turn = tick.0.is_multiple_of(COARSE_BUCKET_TICKS);
            turn.then(|| bucket_at(Tick(tick.0 / COARSE_BUCKET_TICKS)))
        };
        if let Some(bucket) = bucket {
            self.population
                .update_bucket(bucket, |population, id, row| {
                    let ctx = CitizenContext {
                        seed,
                        tick,
                        population,
                        buildings,
                        tax_permille,
                        car_places,
                        facilities,
                        lot_fees,
                        environment,
                        public_need,
                        policies,
                    };
                    update(&ctx, id, row)
                });
        }
        if tick.0 % BAND_TICKS == DELAY_PHASE {
            // 遅れを見積もると、抜けた車の数え上げが 0 に戻るので、その前に読む。
            self.count_road_traffic();
            if !coarse {
                self.estimate_delays();
            }
        }
        if tick.0 % REFRESH_TICKS == DELAY_PHASE {
            self.refresh_environment();
            self.refresh_public();
        }
        if coarse {
            // 粗い計算の車は、途中で経路を見直さない。
            self.look_ahead();
        } else {
            let router = &mut self.router.router;
            self.trips.divert(&self.network, router, &self.delays, tick);
        }
        self.update_people();
        self.update_freight();
        self.update_delivery();
        self.update_school_run();
        let crossings = self.crossings_at_tick_start();
        let (net, router) = (&self.network, &mut self.router.router);
        let ended = match &crossings {
            None => self.trips.step(net, router, tick),
            Some((_, rail)) => self.trips.step_with_rail(net, router, tick, rail),
        };
        self.end_commutes(ended);
        self.board_riders();
        self.step_trains(tick, crossings);
        self.update_buses();
        self.release_rail_exits();
        self.grow_buildings();
        self.update_economy();
        self.router.router.sweep();
        self.tick = tick.next();
    }

    /// 抜けた車の数を、環境の交通量に混ぜる。
    fn count_road_traffic(&mut self) {
        let chunks = &self.chunks;
        self.environment
            .count_traffic(&self.network, self.trips.passed_cars().into_iter(), |c| {
                chunks.contains_key(&c)
            });
    }

    /// 列車かバスの走る路線が通る駅とバス停の、場所と出すにぎわい。
    fn hubs(&self) -> Vec<(TilePos, u32)> {
        let trains = self
            .rail
            .lines()
            .filter(|(_, l)| !l.stopped && l.allowed() > 0)
            .flat_map(|(_, l)| &l.stations);
        let buses = self
            .rail
            .bus_lines()
            .filter(|(_, l)| l.buses > 0)
            .flat_map(|(_, l)| &l.stops);
        let trains: BTreeSet<StationId> = trains.copied().collect();
        let buses: BTreeSet<StationId> = buses.copied().collect();
        let stations = self
            .rail
            .stations()
            .filter(|(id, _)| trains.contains(id))
            .map(|(_, s)| (s.front, STATION_BUSTLE));
        let stops = self
            .rail
            .bus_stops()
            .filter(|(id, _)| buses.contains(id))
            .map(|(_, at)| (at.tile, BUS_STOP_BUSTLE));
        stations.chain(stops).collect()
    }

    /// 騒音、汚染、公園の緑、にぎわいを求め直す。
    pub(crate) fn refresh_environment(&mut self) {
        let hubs = self.hubs();
        self.environment.refresh(
            &self.buildings,
            &self.facilities,
            self.policies,
            &hubs,
            self.chunks.keys().copied(),
        );
    }

    /// 車線に並んでいる車から、車のリンクごとの遅れを見積もり直し、経路探索の費用に入れる。
    fn estimate_delays(&mut self) {
        self.delays = self.trips.queue_delays(&self.network, self.tick);
        self.router.router.set_delays(&self.delays);
    }

    /// 読み戻した街の経路探索を、網から作り直す。グラフを作ったときの網の版は書き出したときのままにする。
    /// 網の中身が食い違っていたら、経路探索を変えずに `Err` を返す。
    pub(crate) fn rebuild_router(&mut self) -> Result<(), GraphError> {
        let version = self.router.router.version();
        self.router.router = AstarRouter::try_new(&self.network)?.with_version(version);
        self.router.router.set_delays(&self.delays);
        Ok(())
    }

    /// 道路や線路のコマンドを試し打ちするための、軽い写し。
    /// 道路と線路の網、土地とマスの使い道、線路、所持金、施設だけを写し、住民、建物、移動、経路探索の表は空にする。
    /// 道路を引いたときの踏切と路線の上限は網と線路だけで決まるので、`apply` の結果の線路はこの写しでも `World` 全体を写したときと同じになる。
    /// 時間は進められず、建物や住民を見る問い合わせも正しくないので、`apply` した線路を読む以外には使わない。
    pub fn rail_probe_copy(&self) -> World {
        World {
            seed: self.seed,
            tick: self.tick,
            speed: self.speed,
            money: self.money,
            tax_permille: self.tax_permille,
            lot_fees: self.lot_fees.clone(),
            policies: self.policies,
            public: self.public,
            chunks: self.chunks.clone(),
            chunks_bought: self.chunks_bought,
            milestone: self.milestone,
            unlimited_land: self.unlimited_land,
            ledger_carry: 0,
            loan: 0,
            goals: self.goals,
            network: self.network.clone(),
            population: Population::default(),
            car_places: CarPlaces::default(),
            buildings: Buildings::with_seed(self.seed),
            facilities: self.facilities.clone(),
            rail: self.rail.clone(),
            supply_dirty: false,
            environment: Environment::default(),
            lots: Default::default(),
            next_seq: self.next_seq,
            trips: Trips::default(),
            delays: Delays::default(),
            errands: Default::default(),
            freight: Default::default(),
            delivery: Default::default(),
            school_run: Default::default(),
            fires: Default::default(),
            traffic: Default::default(),
            migration_totals: Default::default(),
            router: RouterSlot {
                router: AstarRouter::new(&Network::new()),
            },
            planner: Default::default(),
        }
    }

    /// 状態ハッシュ。表は決まった順番で書き出す。
    pub fn state_hash(&self) -> u64 {
        let mut h = StateHasher::new();
        self.write_state(&mut h);
        h.finish()
    }
}

/// 断る理由つきの結果を、コマンドの結果にする。
fn outcome(r: Result<(), DenyReason>) -> ApplyOutcome {
    match r {
        Ok(()) => ApplyOutcome::Applied,
        Err(reason) => ApplyOutcome::Denied(reason),
    }
}

impl StateHash for World {
    fn write_state(&self, h: &mut StateHasher) {
        self.write_state_without_rail(h);
        // 線路も駅も置いたことがなく、運賃も変えていない街は、鉄道を入れる前と同じハッシュになるよう、鉄道の欄を書かない。
        if !self.rail.is_blank() {
            h.write(&1_u8);
            h.write(&self.rail);
        }
        // 施設を改良していない街も同じく、段の欄を書かない。
        if self.facilities.iter().any(|f| f.level > 1) {
            h.write(&2_u8);
            for f in &self.facilities {
                h.write(&f.level);
            }
        }
        // 政策を入れていない街も同じである。
        if self.policies.any() {
            h.write(&3_u8);
            // 電気の買い足しと住まいの支援は後から足したので、入れている街でだけ書く。前からある街のハッシュを変えない。
            for p in Policy::ALL {
                match p {
                    Policy::ParkCare | Policy::QuietRoads | Policy::CleanIndustry => {
                        h.write(&self.policies.is_on(p));
                    }
                    Policy::BuyPower if self.policies.is_on(p) => h.write(&true),
                    // 番号で書き、電気の買い足しだけの街と区別する。
                    Policy::HousingAid if self.policies.is_on(p) => h.write(&(p as u8)),
                    Policy::BuyPower | Policy::HousingAid => {}
                }
            }
        }
        // 自分の料金を決めた駐車場のない街も同じである。
        if !self.lot_fees.overrides().is_empty() {
            h.write(&4_u8);
            h.write(self.lot_fees.overrides());
        }
        // 公共サービスを求めたことのない、小さい街も同じである。
        if self.uses_public() {
            h.write(&5_u8);
            self.write_public(h);
        }
        // 火事の起きていない街も同じである。
        if !self.fires.is_blank() {
            h.write(&6_u8);
            h.write(&self.fires);
        }
        // 借りていない街も同じである。
        if self.loan > 0 {
            h.write(&7_u8);
            h.write(&self.loan);
        }
        // 目標に向けて何も進んでいない街も同じである。
        if !self.goals.is_untouched() {
            h.write(&8_u8);
            h.write(&self.goals);
        }
    }
}

impl World {
    /// 状態ハッシュに書く欄のうち、鉄道のほかのもの。
    pub(crate) fn write_state_without_rail(&self, h: &mut StateHasher) {
        h.write(&self.seed);
        h.write(&self.tick);
        h.write(&self.speed.multiplier());
        h.write(&self.money);
        h.write(&self.tax_permille);
        h.write(&self.lot_fees.city());
        h.write(&self.chunks);
        h.write(&self.chunks_bought);
        h.write(&self.milestone);
        h.write(&self.unlimited_land);
        h.write(&self.ledger_carry);
        h.write(&self.network);
        h.write(&self.population);
        h.write(&self.car_places);
        h.write(&self.trips);
        h.write(&self.delays);
        h.write(&self.errands);
        // 人のいない街は、物流を入れる前と同じハッシュになるよう、トラックがなければ書かない。
        if !self.freight.is_empty() {
            h.write(&2_u8);
            h.write(&self.freight);
        }
        if !self.delivery.is_empty() {
            h.write(&3_u8);
            h.write(&self.delivery);
        }
        if !self.school_run.is_empty() {
            h.write(&4_u8);
            h.write(&self.school_run);
        }
        h.write(&self.buildings);
        h.write(&self.facilities);
        h.write(&self.supply_dirty);
        h.write(&self.environment);
        h.write(&self.next_seq);
    }
}

#[cfg(test)]
mod road_change_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deny_reason_all_matches_the_index_and_every_variant() {
        for (i, reason) in DenyReason::ALL.iter().enumerate() {
            assert_eq!(reason.index(), i);
        }
        // 種類を足したら、ここの match がコンパイルできなくなり、ALL にも足すことを思い出させる。
        let listed = |r: DenyReason| match r {
            DenyReason::NotOwned
            | DenyReason::Water
            | DenyReason::NotEnoughMoney
            | DenyReason::Overlap
            | DenyReason::CornerCrossing
            | DenyReason::HighwayMidway
            | DenyReason::NothingToBulldoze
            | DenyReason::NotAdjacent
            | DenyReason::AlreadyOwned
            | DenyReason::NoZonableTile
            | DenyReason::ZoneUnchanged
            | DenyReason::Occupied
            | DenyReason::NoRoadAccess
            | DenyReason::NoChunkSlot
            | DenyReason::NotJunction
            | DenyReason::SignalUnchanged
            | DenyReason::NoRoadToChange
            | DenyReason::RoadKindUnchanged
            | DenyReason::NoCrosswalkArm
            | DenyReason::CrosswalkUnchanged
            | DenyReason::RailTooSharp
            | DenyReason::RailTooManyBranches
            | DenyReason::RailNoRoute
            | DenyReason::NoSuchStation
            | DenyReason::NoSuchLine
            | DenyReason::LineLimit
            | DenyReason::StationInLine
            | DenyReason::LineStarvesOther
            | DenyReason::HighwayCrossing
            | DenyReason::CrossingNearJunction
            | DenyReason::NodeOnCrossing
            | DenyReason::CrossingTooClose
            | DenyReason::LineStarvesSelf
            | DenyReason::NoFacilityToUpgrade
            | DenyReason::NotUnlocked
            | DenyReason::NoSharedLot
            | DenyReason::AlreadyBuilt
            | DenyReason::NoBusRoad
            | DenyReason::NoBusStopSpace
            | DenyReason::NoBusRoute
            | DenyReason::TooFewStops
            | DenyReason::OneWayUnchanged
            | DenyReason::OneWayTraps
            | DenyReason::NoTurnLaneArm
            | DenyReason::TurnLaneUnchanged
            | DenyReason::RampTooShort
            | DenyReason::RampBlocked
            | DenyReason::LoanLimit => DenyReason::ALL.contains(&r),
        };
        assert!(DenyReason::ALL.into_iter().all(listed));
        assert_eq!(DenyReason::ALL.len(), 48);
    }
    use crate::command::MAX_TAX_PERMILLE;

    #[test]
    fn step_advances_tick() {
        let mut w = World::new(1);
        assert_eq!(w.tick(), Tick::ZERO);
        w.step();
        w.step();
        assert_eq!(w.tick(), Tick(2));
    }

    #[test]
    fn hash_depends_on_seed_and_tick() {
        let a = World::new(1);
        let b = World::new(2);
        assert_ne!(a.state_hash(), b.state_hash());
        let mut c = a.clone();
        c.step();
        assert_ne!(a.state_hash(), c.state_hash());
    }

    #[test]
    fn set_tax_rate() {
        let mut w = World::new(0);
        let before = w.state_hash();
        let cmd = Command::SetTaxRate {
            zone: ZoneKind::Office,
            permille: 150,
        };
        assert_eq!(w.apply(&cmd), ApplyOutcome::Applied);
        assert_eq!(w.tax_permille(ZoneKind::Office), 150);
        assert_eq!(w.tax_permille(ZoneKind::Residential), INITIAL_TAX_PERMILLE);
        assert_ne!(w.state_hash(), before);
    }

    #[test]
    fn set_parking_fee() {
        let mut w = World::new(0);
        assert_eq!(w.parking_fee(), INITIAL_PARKING_FEE);
        let before = w.state_hash();
        let cmd = Command::SetParkingFee { fee: 30 };
        assert_eq!(w.apply(&cmd), ApplyOutcome::Applied);
        assert_eq!(w.parking_fee(), 30);
        assert_ne!(w.state_hash(), before);
        let before = w.clone();
        let over = Command::SetParkingFee {
            fee: crate::command::MAX_PARKING_FEE + 1,
        };
        assert_eq!(w.apply(&over), ApplyOutcome::Rejected);
        assert_eq!(w, before);
    }

    #[test]
    fn out_of_range_tax_rate_is_rejected() {
        let mut w = World::new(0);
        let before = w.clone();
        let cmd = Command::SetTaxRate {
            zone: ZoneKind::Commercial,
            permille: MAX_TAX_PERMILLE + 1,
        };
        assert_eq!(w.apply(&cmd), ApplyOutcome::Rejected);
        assert_eq!(w, before);
    }

    #[test]
    fn set_sim_speed() {
        let mut w = World::new(0);
        let before = w.state_hash();
        let speed = SimSpeed::new(8).unwrap();
        assert_eq!(
            w.apply(&Command::SetSimSpeed { speed }),
            ApplyOutcome::Applied
        );
        assert_eq!(w.speed(), speed);
        assert_ne!(w.state_hash(), before);
    }

    #[test]
    fn signals_go_only_on_junctions() {
        let mut w = World::new(0);
        road(&mut w, (0, 5), (10, 5), RoadKind::Small);
        let signal = |w: &mut World, x, y, on| {
            let node = w.network().node_at(TilePos::new(x, y)).unwrap();
            w.apply(&Command::SetSignal { node, on })
        };
        let before = w.clone();
        // 2 本しか集まらないノードと、道路の端には置けない。
        assert_eq!(
            signal(&mut w, 0, 5, true),
            ApplyOutcome::Denied(DenyReason::NotJunction)
        );
        assert_eq!(w, before);
        road(&mut w, (5, 5), (5, 10), RoadKind::Small);
        let hash = w.state_hash();
        assert_eq!(signal(&mut w, 5, 5, true), ApplyOutcome::Applied);
        assert_ne!(w.state_hash(), hash);
        assert_eq!(
            signal(&mut w, 5, 5, true),
            ApplyOutcome::Denied(DenyReason::SignalUnchanged)
        );
        assert_eq!(signal(&mut w, 5, 5, false), ApplyOutcome::Applied);
        assert_eq!(w.state_hash(), hash);
        // 交差点でなくなったノードからは、信号が外れる。
        assert_eq!(signal(&mut w, 5, 5, true), ApplyOutcome::Applied);
        let node = w.network().node_at(TilePos::new(5, 5)).unwrap();
        w.apply(&Command::Bulldoze {
            area: TileRect {
                min: TilePos::new(5, 8),
                max: TilePos::new(5, 10),
            },
        });
        let n = w.network().node(node).unwrap();
        assert_eq!(n.segments.len(), 2);
        assert_eq!(n.control, crate::network::NodeControl::None);
    }

    #[test]
    fn signals_reach_the_route_costs_without_a_rebuild_and_survive_a_snapshot() {
        let mut w = World::new(0);
        road(&mut w, (0, 5), (10, 5), RoadKind::Small);
        road(&mut w, (5, 0), (5, 10), RoadKind::Small);
        w.step();
        let node = w.network().node_at(TilePos::new(5, 5)).unwrap();
        let version = w.router.router.version();
        assert_eq!(version, w.network().version());
        let free = w.router.router.graph(crate::network::LaneMode::Car).clone();
        let on = Command::SetSignal { node, on: true };
        assert_eq!(w.apply(&on), ApplyOutcome::Applied);
        // 網の版は上げず、グラフを作り直さずに費用だけを変える。網から作り直したグラフと同じになる。
        assert_eq!(w.router.router.version(), version);
        let lit = w.router.router.graph(crate::network::LaneMode::Car).clone();
        assert_ne!(lit, free);
        assert_eq!(
            &lit,
            AstarRouter::new(w.network()).graph(crate::network::LaneMode::Car)
        );
        // 書き出して読み戻した街も、同じ費用で探す。
        let back = World::from_snapshot(&w.to_snapshot()).unwrap();
        assert_eq!(
            back.router.router.graph(crate::network::LaneMode::Car),
            &lit
        );
        assert_eq!(back.state_hash(), w.state_hash());
        let off = Command::SetSignal { node, on: false };
        assert_eq!(w.apply(&off), ApplyOutcome::Applied);
        assert_eq!(w.router.router.graph(crate::network::LaneMode::Car), &free);
    }

    fn road(w: &mut World, from: (i64, i64), to: (i64, i64), kind: RoadKind) -> ApplyOutcome {
        w.apply(&Command::BuildRoad {
            from: TilePos::new(from.0, from.1),
            to: TilePos::new(to.0, to.1),
            kind,
        })
    }

    #[test]
    fn starts_with_a_highway_from_the_edge_of_the_owned_land() {
        let mut sides = std::collections::BTreeSet::new();
        for seed in 0..32 {
            let w = World::new(seed);
            let (_, seg) = w.network().segments().next().unwrap();
            let inner = w.network().node(seg.a).unwrap();
            let outer = w.network().node(seg.b).unwrap();
            assert!(!inner.outside && outer.outside);
            assert!(w.is_buildable(inner.tile()));
            let line = w
                .network()
                .segment_line(w.network().segments().next().unwrap().0);
            let line = line.unwrap();
            assert!(!w.is_buildable(line.tile(1)));
            assert_eq!(line, highway_line(seed));
            sides.insert(line.step);
        }
        assert_eq!(sides.len(), 4, "種によって出る辺が変わる");
    }

    /// 高速道路の内側の端と、そこから内側へ向かう向き（1 歩）。
    fn highway_inner(w: &World) -> (TilePos, (i64, i64)) {
        let (id, seg) = w.network().segments().next().unwrap();
        let step = w.network().segment_line(id).unwrap().step;
        (w.network().node(seg.a).unwrap().tile(), (-step.0, -step.1))
    }

    fn at(t: TilePos, (dx, dy): (i64, i64), k: i64) -> TilePos {
        TilePos::new(t.x + dx * k, t.y + dy * k)
    }

    #[test]
    fn a_road_started_next_to_the_highway_end_joins_it() {
        for seed in 0..8 {
            let mut w = World::new(seed);
            let (inner, inward) = highway_inner(&w);
            let (from, to) = (at(inner, inward, 1), at(inner, inward, 11));
            assert_eq!(
                w.joined_road(from, to, RoadKind::Small),
                (inner, to),
                "種 {seed}"
            );
            let before = w.money();
            assert_eq!(
                w.apply(&Command::BuildRoad {
                    from: inner,
                    to,
                    kind: RoadKind::Small
                }),
                ApplyOutcome::Applied
            );
            let cost = before - w.money();
            // 延ばした 1 マスぶんもふつうに払う。
            assert_eq!(cost, Money(2_750), "種 {seed}");
            assert_eq!(
                w.network()
                    .node_at(inner)
                    .map(|n| w.network().node(n).unwrap().segments.len()),
                Some(2)
            );
        }
    }

    #[test]
    fn a_road_started_next_to_a_road_makes_a_junction() {
        let mut w = World::new(0);
        assert_eq!(
            road(&mut w, (0, 0), (0, 20), RoadKind::Small),
            ApplyOutcome::Applied
        );
        let (from, to) = (TilePos::new(1, 10), TilePos::new(11, 10));
        assert_eq!(
            w.joined_road(from, to, RoadKind::Small),
            (TilePos::new(0, 10), to)
        );
        // 向こう側へ引くときは、終点の 1 歩先の道路につながる。
        let (from, to) = (TilePos::new(-10, 5), TilePos::new(-1, 5));
        assert_eq!(
            w.joined_road(from, to, RoadKind::Small),
            (from, TilePos::new(0, 5))
        );
        let (from, to) = (TilePos::new(1, 10), TilePos::new(11, 10));
        let (f, t) = w.joined_road(from, to, RoadKind::Small);
        assert_eq!(
            w.apply(&Command::BuildRoad {
                from: f,
                to: t,
                kind: RoadKind::Small
            }),
            ApplyOutcome::Applied
        );
        let node = w.network().node_at(TilePos::new(0, 10)).unwrap();
        assert_eq!(w.network().node(node).unwrap().segments.len(), 3);
    }

    #[test]
    fn roads_that_only_run_alongside_do_not_join() {
        let mut w = World::new(0);
        assert_eq!(
            road(&mut w, (0, 0), (0, 20), RoadKind::Small),
            ApplyOutcome::Applied
        );
        // 平行に隣を引く。
        let (from, to) = (TilePos::new(1, 0), TilePos::new(1, 20));
        assert_eq!(w.joined_road(from, to, RoadKind::Small), (from, to));
        // 1 マス離れていれば延ばさない。
        let (from, to) = (TilePos::new(2, 10), TilePos::new(12, 10));
        assert_eq!(w.joined_road(from, to, RoadKind::Small), (from, to));
        // 道路に離れる向きでも、始点がすでに道路の上なら延ばさない。
        let (from, to) = (TilePos::new(0, 10), TilePos::new(10, 10));
        assert_eq!(w.joined_road(from, to, RoadKind::Small), (from, to));
        // 斜めの角だけで接していても、引く向きの先が道路でなければ延ばさない。
        let (from, to) = (TilePos::new(1, 30), TilePos::new(11, 30));
        assert_eq!(w.joined_road(from, to, RoadKind::Small), (from, to));
    }

    #[test]
    fn joins_each_end_on_its_own_and_prefers_both_then_the_start() {
        let t = TilePos::new;
        let small = RoadKind::Small;
        // 左にだけ道路がある：始点だけ延びる。
        let mut w = World::new(0);
        road(&mut w, (0, 0), (0, 20), small);
        assert_eq!(
            w.joined_road(t(1, 10), t(11, 10), small),
            (t(0, 10), t(11, 10))
        );
        // 右にだけ道路がある：終点だけ延びる。
        let mut w = World::new(0);
        road(&mut w, (12, 0), (12, 20), small);
        assert_eq!(
            w.joined_road(t(1, 10), t(11, 10), small),
            (t(1, 10), t(12, 10))
        );
        // 両側にある：両方延びる。
        road(&mut w, (0, 0), (0, 20), small);
        assert_eq!(
            w.joined_road(t(1, 10), t(11, 10), small),
            (t(0, 10), t(12, 10))
        );
        // 所持金が両方延ばすぶんに足りないと、始点だけを先に試す。
        w.money = Money(2_750);
        assert_eq!(
            w.joined_road(t(1, 10), t(11, 10), small),
            (t(0, 10), t(11, 10))
        );
    }

    #[test]
    fn does_not_join_when_the_extra_tile_costs_more_than_the_money() {
        let mut w = World::new(0);
        road(&mut w, (0, 0), (0, 20), RoadKind::Small);
        let (from, to) = (TilePos::new(1, 10), TilePos::new(11, 10));
        // 延ばさなければ 2,500 で引ける。延ばすと 2,750 かかる。
        w.money = Money(2_500);
        assert_eq!(w.joined_road(from, to, RoadKind::Small), (from, to));
        assert_eq!(
            w.apply(&Command::BuildRoad {
                from,
                to,
                kind: RoadKind::Small
            }),
            ApplyOutcome::Applied
        );
        let mut w = World::new(0);
        road(&mut w, (0, 0), (0, 20), RoadKind::Small);
        w.money = Money(2_750);
        assert_eq!(
            w.joined_road(from, to, RoadKind::Small),
            (TilePos::new(0, 10), to)
        );
    }

    #[test]
    fn does_not_join_when_the_longer_line_crosses_a_corner() {
        let t = TilePos::new;
        let mut w = World::new(0);
        road(&mut w, (-5, 0), (0, 0), RoadKind::Small);
        // (0,1) と (1,0) を結ぶ斜めの道路。延ばした (0,0) → (1,1) の角と交わる。
        road(&mut w, (0, 1), (1, 0), RoadKind::Small);
        let (from, to) = (t(1, 1), t(6, 6));
        assert_eq!(w.joined_road(from, to, RoadKind::Small), (from, to));
    }

    /// 延ばした直線が斜めの線路と角で交わるなら延ばさず、延ばさない形のまま引ける。
    #[test]
    fn does_not_join_when_the_longer_line_crosses_a_rail_corner() {
        let t = TilePos::new;
        let mut w = World::new(0);
        assert_eq!(
            road(&mut w, (10, 20), (15, 25), RoadKind::Small),
            ApplyOutcome::Applied
        );
        let rail = Command::BuildRail {
            from: t(19, 22),
            to: t(14, 27),
        };
        assert_eq!(w.apply(&rail), ApplyOutcome::Applied);
        let (from, to) = (t(16, 26), t(20, 30));
        let (f, to2) = w.joined_road(from, to, RoadKind::Small);
        assert_eq!((f, to2), (from, to));
        assert_eq!(
            w.apply(&Command::BuildRoad {
                from: f,
                to: to2,
                kind: RoadKind::Small
            }),
            ApplyOutcome::Applied
        );
    }

    #[test]
    fn a_road_does_not_join_the_highway_midway_or_the_outside_end() {
        let w = World::new(0);
        let (inner, inward) = highway_inner(&w);
        // 高速道路の途中（外側）には延ばさない。
        let outward = (-inward.0, -inward.1);
        let mid = at(inner, outward, 2);
        assert!(!w.network().is_joinable(mid));
        assert!(w.network().is_joinable(inner));
    }

    #[test]
    fn building_a_road_charges_its_cost() {
        let mut w = World::new(0);
        let before = w.state_hash();
        assert_eq!(
            road(&mut w, (0, 0), (10, 0), RoadKind::Small),
            ApplyOutcome::Applied
        );
        assert_eq!(w.money(), INITIAL_MONEY - Money(2_500));
        assert_ne!(w.state_hash(), before);
        assert_eq!(w.network().segments().count(), 2);
        let area = TileRect::from_corners(TilePos::new(3, 0), TilePos::new(3, 0));
        let version = w.network().version();
        assert_eq!(w.apply(&Command::Bulldoze { area }), ApplyOutcome::Applied);
        assert_eq!(w.network().version(), version + 1);
        assert_eq!(
            w.apply(&Command::Bulldoze { area }),
            ApplyOutcome::Denied(DenyReason::NothingToBulldoze)
        );
        assert_eq!(w.network().version(), version + 1);
        assert_eq!(w.money(), INITIAL_MONEY - Money(2_500));
    }

    fn upgrade(w: &mut World, from: (i64, i64), to: (i64, i64), kind: RoadKind) -> ApplyOutcome {
        w.apply(&Command::UpgradeRoad {
            from: TilePos::new(from.0, from.1),
            to: TilePos::new(to.0, to.1),
            kind,
        })
    }

    #[test]
    fn upgrading_a_road_pays_the_difference_and_keeps_the_zones() {
        let mut w = World::new(0);
        road(&mut w, (0, 0), (10, 0), RoadKind::Small);
        let res = Some(ZoneKind::Residential);
        assert_eq!(paint(&mut w, (0, -6), (10, 6), res), ApplyOutcome::Applied);
        let zones: Vec<_> = tiles_of(TileRect::from_corners(
            TilePos::new(-2, -8),
            TilePos::new(12, 8),
        ))
        .map(|t| w.zone_at(t))
        .collect();
        let lots = w.lots.clone();
        let money = w.money();
        assert_eq!(
            upgrade(&mut w, (0, 0), (10, 0), RoadKind::Large),
            ApplyOutcome::Applied
        );
        // 小 250、大 750 の 1 マスあたりの差額を 10 マスぶん払う。
        assert_eq!(w.money(), money - Money(5_000));
        let after: Vec<_> = tiles_of(TileRect::from_corners(
            TilePos::new(-2, -8),
            TilePos::new(12, 8),
        ))
        .map(|t| w.zone_at(t))
        .collect();
        assert_eq!(after, zones);
        assert_eq!(w.lots, lots);
        assert_eq!(
            upgrade(&mut w, (0, 0), (10, 0), RoadKind::Large),
            ApplyOutcome::Denied(DenyReason::RoadKindUnchanged)
        );
        // 下げても払い戻さない。
        let money = w.money();
        assert_eq!(
            upgrade(&mut w, (3, 0), (4, 0), RoadKind::Small),
            ApplyOutcome::Applied
        );
        assert_eq!(w.money(), money);
        // 所持金が足りなければ、何も変えない。
        w.money = Money(4_999);
        let before = w.clone();
        assert_eq!(
            upgrade(&mut w, (0, 0), (10, 0), RoadKind::Large),
            ApplyOutcome::Denied(DenyReason::NotEnoughMoney)
        );
        assert_eq!(w, before);
        // 借金があっても、費用のかからない下げる操作はできる。
        w.money = Money(5_000);
        assert_eq!(
            upgrade(&mut w, (0, 0), (10, 0), RoadKind::Large),
            ApplyOutcome::Applied
        );
        w.money = Money(-100);
        assert_eq!(
            upgrade(&mut w, (0, 0), (10, 0), RoadKind::Medium),
            ApplyOutcome::Applied
        );
        assert_eq!(w.money(), Money(-100));
        let highway = highway_line(0);
        assert_eq!(
            upgrade(
                &mut w,
                (highway.start.x, highway.start.y),
                (highway.tile(5).x, highway.tile(5).y),
                RoadKind::Large
            ),
            ApplyOutcome::Denied(DenyReason::NoRoadToChange)
        );
    }

    fn tile_use(w: &World, x: i64, y: i64) -> TileUse {
        let t = TilePos::new(x, y);
        let (lx, ly) = t.local();
        let tiles = w.chunk(t.chunk().unwrap()).unwrap().layer(Layer::Ground);
        tiles.unwrap().occupancy[local_index(lx, ly)]
    }

    fn paint(w: &mut World, a: (i64, i64), b: (i64, i64), zone: Option<ZoneKind>) -> ApplyOutcome {
        let area = TileRect::from_corners(TilePos::new(a.0, a.1), TilePos::new(b.0, b.1));
        w.apply(&Command::PaintZone {
            area,
            zone: zone.map(Zone::from),
        })
    }

    #[test]
    fn zones_reach_six_tiles_from_roads() {
        let mut w = World::new(0);
        let res = Some(ZoneKind::Residential);
        assert_eq!(
            paint(&mut w, (0, 0), (10, 10), res),
            ApplyOutcome::Denied(DenyReason::NoZonableTile)
        );
        road(&mut w, (0, 0), (10, 0), RoadKind::Small);
        let origin = ChunkCoord::new(0, 0);
        let v = w.chunk(origin).unwrap().version();
        assert_eq!(
            paint(&mut w, (0, -10), (10, 10), res),
            ApplyOutcome::AppliedPartly(DenyReason::NoZonableTile),
            "道路から 6 マスを超えた奥は塗れない"
        );
        assert_eq!(w.chunk(origin).unwrap().version(), v + 1);
        assert_eq!(w.zone_at(TilePos::new(5, 6)), res.map(Zone::from));
        assert_eq!(w.zone_at(TilePos::new(10, 6)), res.map(Zone::from));
        assert_eq!(w.zone_at(TilePos::new(5, 7)), None);
        assert_eq!(
            w.zone_at(TilePos::new(5, 0)),
            None,
            "道路のマスには塗れない"
        );
        assert_eq!(
            paint(&mut w, (0, -10), (10, 10), res),
            ApplyOutcome::Denied(DenyReason::NoZonableTile),
            "奥行きの外のマスが残るので、塗り直しでも ZoneUnchanged ではない"
        );
        // 区画のあるマスに道路を引くと、そのマスの区画は消える。
        road(&mut w, (3, 0), (3, 4), RoadKind::Small);
        assert_eq!(w.zone_at(TilePos::new(3, 2)), None);
        // 消す。
        assert_eq!(paint(&mut w, (0, 1), (1, 6), None), ApplyOutcome::Applied);
        assert_eq!(w.zone_at(TilePos::new(0, 1)), None);
        assert_eq!(w.zone_at(TilePos::new(2, 1)), res.map(Zone::from));
        assert_eq!(
            paint(&mut w, (0, 1), (1, 6), None),
            ApplyOutcome::Denied(DenyReason::ZoneUnchanged)
        );
    }

    #[test]
    fn zones_are_not_painted_off_the_owned_land_or_on_water() {
        let mut w = World::new(42);
        road(&mut w, (120, 0), (127, 0), RoadKind::Small);
        assert_eq!(
            paint(&mut w, (120, 1), (133, 1), Some(ZoneKind::Office)),
            ApplyOutcome::AppliedPartly(DenyReason::NoZonableTile),
            "買っていない土地や水辺は塗れない"
        );
        assert_eq!(w.zone_at(TilePos::new(127, 1)), Some(Zone::Office));
        assert_eq!(w.zone_at(TilePos::new(128, 1)), None);
        // 水辺は is_buildable と同じ判定で弾く。
        assert!(w.check_buildable(TilePos::new(128, 1)).is_err());
    }

    #[test]
    fn bulldozing_a_road_removes_zones_that_only_faced_it() {
        let mut w = World::new(0);
        let res = Some(ZoneKind::Residential);
        road(&mut w, (0, 0), (20, 0), RoadKind::Small);
        road(&mut w, (0, 10), (20, 10), RoadKind::Small);
        assert_eq!(paint(&mut w, (0, -6), (20, 16), res), ApplyOutcome::Applied);
        let area = TileRect::from_corners(TilePos::new(5, 0), TilePos::new(5, 0));
        assert_eq!(w.apply(&Command::Bulldoze { area }), ApplyOutcome::Applied);
        // 消した道路にだけ面していたマスは消え、残った道路にも面するマスは残る。
        assert_eq!(w.zone_at(TilePos::new(5, -3)), None);
        assert_eq!(w.zone_at(TilePos::new(5, 3)), None);
        assert_eq!(w.zone_at(TilePos::new(5, 4)), res.map(Zone::from));
        assert_eq!(w.zone_at(TilePos::new(5, 14)), res.map(Zone::from));
    }

    #[test]
    fn road_tiles_follow_the_network_and_bump_the_chunk_version() {
        let mut w = World::new(0);
        let origin = ChunkCoord::new(0, 0);
        let v0 = w.chunk(origin).unwrap().version();
        road(&mut w, (0, 5), (10, 5), RoadKind::Small);
        road(&mut w, (5, 5), (5, 10), RoadKind::Small);
        assert_eq!(w.chunk(origin).unwrap().version(), v0 + 2);
        for (x, y) in [(0, 5), (7, 5), (5, 5), (5, 10)] {
            assert_eq!(tile_use(&w, x, y), TileUse::Road, "({x}, {y})");
        }
        assert_eq!(tile_use(&w, 6, 6), TileUse::Empty);
        let area = TileRect::from_corners(TilePos::new(5, 8), TilePos::new(5, 8));
        assert_eq!(w.apply(&Command::Bulldoze { area }), ApplyOutcome::Applied);
        assert_eq!(w.chunk(origin).unwrap().version(), v0 + 3);
        assert_eq!(tile_use(&w, 5, 8), TileUse::Empty);
        // 残った区間の端のマスは道路のままである。
        assert_eq!(tile_use(&w, 5, 5), TileUse::Road);
    }

    #[test]
    fn highway_tiles_are_written_when_their_chunk_is_bought() {
        let w = World::new(0);
        let (id, _) = w.network().segments().next().unwrap();
        let line = w.network().segment_line(id).unwrap();
        let inner = line.start;
        assert_eq!(tile_use(&w, inner.x, inner.y), TileUse::Road);
        // 高速道路が延びる先の隣のチャンクを買う。
        let next = line.tile(1);
        let coord = next.chunk().unwrap();
        let mut w = w;
        assert_eq!(buy(&mut w, coord.cx, coord.cy), ApplyOutcome::Applied);
        assert_eq!(tile_use(&w, next.x, next.y), TileUse::Road);
        assert_eq!(
            tile_use(&w, line.tile(64).x, line.tile(64).y),
            TileUse::Road
        );
    }

    proptest::proptest! {
        /// 引く・消すを任意に並べても、チャンクの境目のまわりのマスの使い道が網と一致する。
        #[test]
        fn road_tiles_match_the_network(
            edits in proptest::collection::vec(
                (0_u8..6, -8_i64..8, -8_i64..8, -1_i64..=1, -1_i64..=1, 1_i64..10),
                1..30,
            )
        ) {
            let mut w = World::new(0);
            for (op, x, y, sx, sy, len) in edits {
                if op == 0 {
                    let area = TileRect::from_corners(TilePos::new(x, y), TilePos::new(x + len / 2, y));
                    w.apply(&Command::Bulldoze { area });
                } else if op == 1 {
                    // 区画を塗るか消す。sx で種類を選ぶ。
                    let zone = [None, Some(ZoneKind::Residential), Some(ZoneKind::Office)][(sx + 1) as usize];
                    paint(&mut w, (x, y), (x + len, y + len), zone);
                } else if (sx, sy) != (0, 0) {
                    road(&mut w, (x, y), (x + sx * len, y + sy * len), RoadKind::Small);
                }
            }
            for x in -20..20 {
                for y in -20..20 {
                    let expected = if w.network().is_road_tile(TilePos::new(x, y)) {
                        TileUse::Road
                    } else {
                        TileUse::Empty
                    };
                    proptest::prop_assert_eq!(tile_use(&w, x, y), expected, "({}, {})", x, y);
                }
            }
            // 区画は、道路から奥行きの範囲にある道路でないマスにだけある。
            let area = TileRect::from_corners(TilePos::new(-20, -20), TilePos::new(19, 19));
            let near = near_road(w.network(), area);
            for (i, t) in tiles_of(area).enumerate() {
                if w.zone_at(t).is_some() {
                    proptest::prop_assert!(near[i] && !w.network().is_road_tile(t), "{:?}", t);
                }
            }
        }

        /// 高速道路の内側のノードのまわりで、引く・消す・高速道路の先のチャンクを買うを任意に並べても、
        /// メモリにあるマスの使い道が網と一致する。
        #[test]
        fn road_tiles_match_the_network_around_the_highway(
            seed in 0_u64..8,
            edits in proptest::collection::vec(
                (0_u8..6, -8_i64..8, -8_i64..8, -1_i64..=1, -1_i64..=1, 1_i64..10),
                1..30,
            )
        ) {
            let mut w = World::new(seed);
            w.money = Money(1_000_000_000);
            let highway = highway_line(seed);
            let (inner, (hx, hy)) = (highway.start, highway.step);
            for (op, dx, dy, sx, sy, len) in edits {
                let (x, y) = (inner.x + dx, inner.y + dy);
                match op {
                    0 => {
                        let area = TileRect::from_corners(TilePos::new(x, y), TilePos::new(x + len / 2, y + len / 2));
                        w.apply(&Command::Bulldoze { area });
                    }
                    1 => {
                        // 高速道路が通る、外側の k 番めのチャンクを買う。
                        let k = u64::try_from(dx.rem_euclid(3)).unwrap();
                        let c = highway.tile(1 + 64 * k).chunk().unwrap();
                        buy(&mut w, c.cx, c.cy);
                    }
                    2 => {
                        // 内側のノードから、土地の内へ引く。
                        let to = (inner.x - hx * len, inner.y - hy * len);
                        road(&mut w, (inner.x, inner.y), to, RoadKind::Medium);
                    }
                    _ if (sx, sy) != (0, 0) => {
                        road(&mut w, (x, y), (x + sx * len, y + sy * len), RoadKind::Small);
                    }
                    _ => {}
                }
            }
            let near = (-20..20).flat_map(|dx| (-20..20).map(move |dy| TilePos::new(inner.x + dx, inner.y + dy)));
            let along = (0..200).map(|k| highway.tile(k));
            for t in near.chain(along) {
                if t.chunk().and_then(|c| w.chunk(c)).is_none() {
                    continue;
                }
                let expected = if w.network().is_road_tile(t) {
                    TileUse::Road
                } else {
                    TileUse::Empty
                };
                proptest::prop_assert_eq!(tile_use(&w, t.x, t.y), expected, "{:?}", t);
            }
            let (id, _) = w.network().segments().next().unwrap();
            proptest::prop_assert_eq!(w.network().segment_line(id), Some(highway));
        }
    }

    #[test]
    fn roads_are_denied_off_the_owned_land_on_water_and_without_money() {
        let mut w = World::new(42);
        let before = w.clone();
        // 買った土地の端から 1 マスはみ出す。
        assert_eq!(
            road(&mut w, (100, 0), (128, 0), RoadKind::Small),
            ApplyOutcome::Denied(DenyReason::NotOwned)
        );
        // 1 本で所持金を超える。
        w.money = Money(2_999);
        assert_eq!(
            road(&mut w, (-60, 0), (-56, 0), RoadKind::Large),
            ApplyOutcome::Denied(DenyReason::NotEnoughMoney)
        );
        w.money = Money(3_000);
        assert_eq!(
            road(&mut w, (-60, 0), (-56, 0), RoadKind::Large),
            ApplyOutcome::Applied
        );
        assert_eq!(w.money(), Money::ZERO);
        w = before;

        // 水辺のある土地を買い、水辺のマスを通る道路を引こうとする。
        w.money = Money(1_000_000_000);
        w.unlimited_land = true;
        let coord = (2..40)
            .map(|cx| ChunkCoord::new(cx, 0))
            .find(|c| {
                assert_eq!(buy(&mut w, c.cx, c.cy), ApplyOutcome::Applied);
                w.chunk(*c).unwrap().terrain().water_count() > 0
            })
            .expect("水辺のある土地が見つからない");
        let o = coord.origin();
        let water = (0..CHUNK_SIDE * CHUNK_SIDE)
            .map(|i| (i % CHUNK_SIDE, i / CHUNK_SIDE))
            .find(|(lx, ly)| w.chunk(coord).unwrap().terrain().is_water(*lx, *ly))
            .unwrap();
        let t = (o.x + water.0 as i64, o.y + water.1 as i64);
        let before = w.clone();
        assert_eq!(
            road(&mut w, (t.0 - 1, t.1), (t.0, t.1), RoadKind::Small),
            ApplyOutcome::Denied(DenyReason::Water)
        );
        assert_eq!(w, before);
    }

    fn buy(w: &mut World, cx: i32, cy: i32) -> ApplyOutcome {
        w.apply(&Command::BuyChunk {
            coord: ChunkCoord::new(cx, cy),
        })
    }

    #[test]
    fn starts_with_the_chunks_around_the_origin() {
        let w = World::new(5);
        let owned: Vec<_> = w.chunks().filter(|c| c.owned()).collect();
        assert_eq!(owned.len(), 9);
        for cx in -1..=1 {
            for cy in -1..=1 {
                assert!(w.is_owned(ChunkCoord::new(cx, cy)));
            }
        }
        assert!(!w.is_owned(ChunkCoord::new(2, 0)));
        assert_eq!(w.next_chunk_price(), CHUNK_BASE_PRICE);
    }

    #[test]
    fn buying_an_adjacent_chunk_pays_and_generates_its_terrain() {
        let mut w = World::new(5);
        let before = w.state_hash();
        assert_eq!(buy(&mut w, 2, 0), ApplyOutcome::Applied);
        assert_eq!(w.money(), INITIAL_MONEY - CHUNK_BASE_PRICE);
        let coord = ChunkCoord::new(2, 0);
        let c = w.chunk(coord).unwrap();
        assert!(c.owned());
        assert_eq!(c.version(), 1);
        assert_eq!(*c.terrain(), crate::terrain::terrain(5, coord));
        assert_ne!(w.state_hash(), before);
        // 買った土地の隣は、さらに買える。
        assert_eq!(w.next_chunk_price(), CHUNK_BASE_PRICE + CHUNK_PRICE_STEP);
        assert_eq!(buy(&mut w, 3, 0), ApplyOutcome::Applied);
    }

    #[test]
    fn buying_is_denied_for_owned_detached_or_diagonal_chunks() {
        let mut w = World::new(5);
        let before = w.clone();
        let owned = DenyReason::AlreadyOwned;
        let detached = DenyReason::NotAdjacent;
        for (cx, cy, reason) in [
            (0, 0, owned),
            (1, 1, owned),
            (3, 0, detached),
            (2, 2, detached),
            (-2, -2, detached),
        ] {
            let outcome = buy(&mut w, cx, cy);
            assert_eq!(outcome, ApplyOutcome::Denied(reason), "({cx}, {cy})");
        }
        // 世界の座標の範囲の外は、検証で弾く。
        assert_eq!(buy(&mut w, i32::MIN, 0), ApplyOutcome::Rejected);
        assert_eq!(w, before);
    }

    #[test]
    fn buying_is_denied_without_enough_money() {
        let mut w = World::new(5);
        let mut spent = Money::ZERO;
        let mut bought = 0;
        // 原点から右へ一列に買い進め、所持金が尽きたところで止まる。
        for cx in 2..100 {
            let price = w.next_chunk_price();
            if w.money() < price {
                let before = w.clone();
                assert_eq!(
                    buy(&mut w, cx, 0),
                    ApplyOutcome::Denied(DenyReason::NotEnoughMoney)
                );
                assert_eq!(w, before);
                break;
            }
            assert_eq!(buy(&mut w, cx, 0), ApplyOutcome::Applied);
            spent = spent + price;
            bought += 1;
        }
        assert!(bought > 0);
        assert_eq!(w.money(), INITIAL_MONEY - spent);
        assert!(w.money() < w.next_chunk_price());
    }
}
