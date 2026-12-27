//! データレイヤー。地図の上に重ねて描く、マスごとの値の面を作る。
//!
//! レイヤーは [`DataLayer`] の 1 つの型で表す。値の面を作る関数と、その値が変わったかを見分ける版の関数を
//! 差し替えれば、交通量や幸福度のレイヤーも同じ形で足せる。値の意味（色）は画面の側の
//! `web/src/map/layers.ts` が決める。

use std::collections::{BTreeMap, BTreeSet};

use chizu_core::public_service::PublicService;
use chizu_core::service::{Balance, SupplyBalance, supply_balance};
use chizu_core::zone::tiles_of;
use chizu_core::{
    BuildingId, CHUNK_AREA, CHUNK_SIDE, ChunkCoord, Congestion, Reading, SegmentId, SegmentKind,
    ServiceKind, StateHasher, TilePos, World, crowd_level,
};
use wasm_bindgen::prelude::*;

use crate::Simulation;
use crate::sim::Sim;

// 電気と水道のレイヤーの値。0 は何も塗らない
/// 届いている建物。
pub const SUPPLY_BUILDING_ON: u8 = 1;
/// 届いていない建物。
pub const SUPPLY_BUILDING_OFF: u8 = 2;
/// 供給量が需要に足りている網の道路。
pub const SUPPLY_ROAD_ENOUGH: u8 = 3;
/// 施設はあるが、供給量が需要に足りない網の道路。
pub const SUPPLY_ROAD_SHORT: u8 = 4;
/// 施設のない網の道路。
pub const SUPPLY_ROAD_NONE: u8 = 5;
/// そのレイヤーの施設（電気なら発電所）。
pub const SUPPLY_FACILITY: u8 = 6;

/// データレイヤー 1 枚。
pub struct DataLayer {
    /// 画面とやりとりする番号。
    pub code: u8,
    /// 値の面が変わりうるときに変わる版。
    pub version: fn(&Sim) -> u64,
    /// 値の面を作る。版が変わったときだけ呼ぶ。
    pub values: fn(&World) -> LayerGrid,
}

pub const LAYERS: &[DataLayer] = &[
    DataLayer {
        code: 1,
        version: supply_version,
        values: |w| supply_values(w, ServiceKind::PowerPlant),
    },
    DataLayer {
        code: 2,
        version: supply_version,
        values: |w| supply_values(w, ServiceKind::WaterPump),
    },
    DataLayer {
        code: 3,
        version: traffic_version,
        values: traffic_values,
    },
    DataLayer {
        code: 4,
        version: parking_version,
        values: parking_values,
    },
    DataLayer {
        code: 5,
        version: environment_version,
        values: |w| environment_values(w, |r| r.noise),
    },
    DataLayer {
        code: 6,
        version: environment_version,
        values: |w| environment_values(w, |r| r.pollution),
    },
    DataLayer {
        code: 7,
        version: environment_version,
        values: |w| environment_values(w, |r| r.green),
    },
    DataLayer {
        code: 8,
        version: traffic_version,
        values: walker_values,
    },
    DataLayer {
        code: 9,
        version: public_version,
        values: |w| public_values(w, PublicService::Health),
    },
    DataLayer {
        code: 10,
        version: public_version,
        values: |w| public_values(w, PublicService::Garbage),
    },
    DataLayer {
        code: 11,
        version: public_version,
        values: |w| public_values(w, PublicService::Education),
    },
    DataLayer {
        code: 12,
        version: public_version,
        values: |w| public_values(w, PublicService::Fire),
    },
    DataLayer {
        code: 13,
        version: public_version,
        values: |w| public_values(w, PublicService::Police),
    },
    DataLayer {
        code: 14,
        version: environment_version,
        // 地価のない土地はないので、いちばん安い土地も最初の段で塗る。
        values: |w| environment_values(w, |r| r.land_value().max(ENVIRONMENT_LEVELS[0])),
    },
];

/// 騒音、汚染、公園のレイヤーの段階の下の端。0〜100 の値を、下回る段階から順に 0（塗らない）、1、2、3、4 にする。
pub const ENVIRONMENT_LEVELS: [u8; 4] = [10, 30, 50, 70];

// 公共サービスのレイヤー（医療、ゴミ処理、教育、消防、警察）の値。0 は何も塗らない
/// 住民がいて、まったく届いていない家。
pub const PUBLIC_HOME_NONE: u8 = 1;
/// 届き方の質が、[`PUBLIC_LEVELS`] の 1 つ目に満たない家。
pub const PUBLIC_HOME_WEAK: u8 = 2;
/// 1 つ目以上、2 つ目に満たない家。
pub const PUBLIC_HOME_FAIR: u8 = 3;
/// 2 つ目以上の家。
pub const PUBLIC_HOME_GOOD: u8 = 4;
/// そのサービスの施設。
pub const PUBLIC_FACILITY: u8 = 5;

/// 公共サービスのレイヤーで、届いている家の段階の境目。
pub const PUBLIC_LEVELS: [u8; 2] = [40, 80];

// 駐車場のレイヤーの値。0 は何も塗らない
/// 車を持てない世帯のいる家で、まわりの車を持てない世帯が、[`PARKING_CARLESS_LEVELS`] の 1 つ目に満たない。
pub const PARKING_CARLESS_FEW: u8 = 1;
/// 1 つ目以上、2 つ目に満たない家。
pub const PARKING_CARLESS_SOME: u8 = 2;
/// 2 つ目以上の家。
pub const PARKING_CARLESS_MANY: u8 = 3;
/// 共同の駐車場で、借りられた枠と外来の車が台数の半分に満たない。
pub const PARKING_LOT_FREE: u8 = 4;
/// 共同の駐車場で、台数の半分以上、8 割に満たない。
pub const PARKING_LOT_BUSY: u8 = 5;
/// 共同の駐車場で、台数の 8 割以上、空きが残っている。
pub const PARKING_LOT_NEARLY_FULL: u8 = 6;
/// 満車の共同の駐車場。
pub const PARKING_LOT_FULL: u8 = 7;

/// 車を持てない世帯の段階の境目。家のまわりの、車を持てない世帯の数。
/// 建物 1 棟で数えると、1 世帯だけの小さな家と大きな集合住宅を見比べられないので、近所でまとめて数える。
pub const PARKING_CARLESS_LEVELS: [u32; 2] = [50, 100];
/// 近所の世帯を数えるときの、マス目の一辺（マス）と、家のマス目から上下左右に見る数。合わせて 20 マス四方になる。
const CARLESS_CELL: i64 = 4;
const CARLESS_CELLS_AROUND: i64 = 2;

/// 駐車場のレイヤーを作り直す間隔（tick）。世帯の枠は移住を見る間隔（60 tick）ごとに動くので、それに合わせる。
pub const PARKING_REFRESH_TICKS: u64 = 60;

// 交通のレイヤーの値。0 は何も塗らない。中核の `Congestion` の段階に 1 を足した値である
/// 空いている道路。
pub const TRAFFIC_FREE: u8 = 1;
/// やや混んでいる道路。
pub const TRAFFIC_BUSY: u8 = 2;
/// 混んでいる道路。
pub const TRAFFIC_HEAVY: u8 = 3;
/// 詰まっている道路。
pub const TRAFFIC_JAMMED: u8 = 4;

/// 交通のレイヤーを作り直す間隔（tick）。毎 tick は数えず、この間隔ごとに車の位置から区間の混み具合を数え直す。
pub const TRAFFIC_REFRESH_TICKS: u64 = 10;

/// マスごとの 1 バイトの値を、値のあるチャンクにだけ持つ。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayerGrid {
    chunks: BTreeMap<ChunkCoord, Vec<u8>>,
}

impl LayerGrid {
    pub fn set(&mut self, t: TilePos, value: u8) {
        let Some(c) = t.chunk() else {
            return;
        };
        let side = CHUNK_SIDE as i64;
        let i = (t.y - i64::from(c.cy) * side) * side + (t.x - i64::from(c.cx) * side);
        let tiles = self.chunks.entry(c).or_insert_with(|| vec![0; CHUNK_AREA]);
        tiles[i as usize] = value;
    }

    /// チャンクの 64×64 の値を行ごとに並べて返す。値のないチャンクはすべて 0 にする。
    pub fn chunk(&self, c: ChunkCoord) -> Vec<u8> {
        self.chunks
            .get(&c)
            .cloned()
            .unwrap_or_else(|| vec![0; CHUNK_AREA])
    }
}

/// 建物の表（供給の有無を含む）か道路網か、街の外から電気を買うかが変わると変わる。HUD の街の数字も、この版が変わったときに送り直す。
pub fn supply_version(sim: &Sim) -> u64 {
    let mut h = StateHasher::new();
    h.write(&sim.buildings_version().to_bits());
    h.write(&sim.network_version());
    h.write(&sim.world().buys_power());
    h.finish()
}

/// 建物は中核が判定して持っている供給の有無で、道路は網ごとの供給量と需要の釣り合いで塗る。
// 建物が建った tick は、中核が次の tick の頭まで供給を判定し直さないので、道路は足りていても新しい建物は赤になる
fn supply_values(world: &World, kind: ServiceKind) -> LayerGrid {
    let slot = kind.utility_slot().expect("電気か水道の施設でない");
    let mut grid = LayerGrid::default();
    let network = world.network();
    let balance = supply_balance(
        network,
        world.facilities(),
        world.buildings(),
        world.buys_power(),
    );
    for (id, comp) in &balance.segments {
        // 高速道路は買った範囲の外へ長く続くので塗らない
        if network
            .segment(*id)
            .is_none_or(|s| s.kind == SegmentKind::Highway)
        {
            continue;
        }
        let Some(line) = network.segment_line(*id) else {
            continue;
        };
        let value = road_value(balance.components[*comp][slot]);
        for t in line.tiles() {
            grid.set(t, value);
        }
    }
    for f in world.facilities().iter().filter(|f| f.kind == kind) {
        for t in tiles_of(f.area) {
            grid.set(t, SUPPLY_FACILITY);
        }
    }
    for (_, b) in world.buildings().iter() {
        let on = if slot == 0 {
            b.supply.power
        } else {
            b.supply.water
        };
        let value = if on {
            SUPPLY_BUILDING_ON
        } else {
            SUPPLY_BUILDING_OFF
        };
        for t in tiles_of(b.area) {
            grid.set(t, value);
        }
    }
    grid
}

/// 道路網が変わるか、`TRAFFIC_REFRESH_TICKS` が過ぎると変わる。歩く人の溜まり場も、同じ間隔で数え直す。
fn traffic_version(sim: &Sim) -> u64 {
    let mut h = StateHasher::new();
    h.write(&sim.network_version());
    h.write(&(sim.world().tick().0 / TRAFFIC_REFRESH_TICKS));
    h.finish()
}

/// 建物の表か施設、道路網が変わるか、`PARKING_REFRESH_TICKS` が過ぎると変わる。
fn parking_version(sim: &Sim) -> u64 {
    let mut h = StateHasher::new();
    h.write(&sim.buildings_version().to_bits());
    h.write(&sim.network_version());
    h.write(&(sim.world().tick().0 / PARKING_REFRESH_TICKS));
    h.finish()
}

/// 公共サービスの届き方を求め直すか、建物の表か施設、道路網が変わると変わる。
fn public_version(sim: &Sim) -> u64 {
    let mut h = StateHasher::new();
    h.write(&supply_version(sim));
    h.write(&sim.world().public_state().version);
    h.finish()
}

fn public_home_value(quality: u8) -> u8 {
    if quality == 0 {
        PUBLIC_HOME_NONE
    } else {
        PUBLIC_HOME_WEAK + PUBLIC_LEVELS.iter().filter(|l| quality >= **l).count() as u8
    }
}

/// 住民のいる家を届き方の質の段階で、サービスの施設をそのまま塗る。
/// 建ったばかりの家は、中核が次に求め直すまで届いていない家になる。
fn public_values(world: &World, service: PublicService) -> LayerGrid {
    let mut grid = LayerGrid::default();
    for f in world.facilities() {
        if f.kind.public().is_some_and(|p| p.service == service) {
            for t in tiles_of(f.area) {
                grid.set(t, PUBLIC_FACILITY);
            }
        }
    }
    let pop = world.population();
    let homes: BTreeSet<_> = pop
        .household_ids()
        .filter_map(|h| pop.home(h).flatten())
        .collect();
    for id in homes {
        let Some(b) = world.buildings().get(id) else {
            continue;
        };
        let value = public_home_value(b.public[service.index()]);
        for t in tiles_of(b.area) {
            grid.set(t, value);
        }
    }
    grid
}

/// 騒音と汚染と緑を求め直すと変わる。
fn environment_version(sim: &Sim) -> u64 {
    sim.screen_version(sim.world().environment().version())
}

/// 住民の幸福度や建物の稼ぎに使うのと同じ、マスごとの環境の値を段階に直して塗る。
fn environment_values(world: &World, pick: fn(&Reading) -> u8) -> LayerGrid {
    let mut grid = LayerGrid::default();
    let blank = environment_level(pick(&Reading::default()));
    for c in world.chunks().filter(|c| c.owned()) {
        let values: Vec<u8> = match world.environment().chunk_readings(c.coord()) {
            Some(readings) => readings
                .iter()
                .map(|r| environment_level(pick(r)))
                .collect(),
            None => vec![blank; CHUNK_AREA],
        };
        if values.iter().any(|v| *v != 0) {
            grid.chunks.insert(c.coord(), values);
        }
    }
    grid
}

fn environment_level(value: u8) -> u8 {
    ENVIRONMENT_LEVELS.iter().filter(|l| value >= **l).count() as u8
}

/// 溜まり場の丸の半径（マス、平方で比べる）。段階 1〜4 の順で、人の多い所ほど大きく描き、引いても見つけられるようにする。
const CROWD_RADIUS_SQ: [i64; 4] = [5, 10, 20, 40];

/// 渡るのを待つ歩く人の溜まり場を、待っている所を真ん中にした丸で塗る。値は [`crowd_level`] の段階（1〜4）で、
/// 重なる所は段階の高いほうにする。
fn walker_values(world: &World) -> LayerGrid {
    crowd_grid(&world.walker_crowds())
}

fn crowd_grid(crowds: &BTreeMap<TilePos, u32>) -> LayerGrid {
    let mut tiles = BTreeMap::<TilePos, u8>::new();
    for (at, waiting) in crowds {
        let level = crowd_level(*waiting);
        if level == 0 {
            continue;
        }
        let r2 = CROWD_RADIUS_SQ[usize::from(level) - 1];
        let r = r2.isqrt();
        for dy in -r..=r {
            for dx in (-r..=r).filter(|dx| dx * dx + dy * dy <= r2) {
                let v = tiles.entry(TilePos::new(at.x + dx, at.y + dy)).or_insert(0);
                *v = (*v).max(level);
            }
        }
    }
    let mut grid = LayerGrid::default();
    for (t, v) in tiles {
        grid.set(t, v);
    }
    grid
}

/// 共同の駐車場の埋まり具合の値。台数に対する、借りられた枠と外来の車（停まっているか押さえているか）の和の割合で決める。
pub fn parking_lot_value(spaces: u32, taken: u32) -> u8 {
    if taken >= spaces {
        PARKING_LOT_FULL
    } else if u64::from(taken) * 10 >= u64::from(spaces) * 8 {
        PARKING_LOT_NEARLY_FULL
    } else if u64::from(taken) * 2 >= u64::from(spaces) {
        PARKING_LOT_BUSY
    } else {
        PARKING_LOT_FREE
    }
}

/// 車を持てない世帯のいる家の値。`around` は、まわりの車を持てない世帯の数。
pub fn parking_home_value(around: u32) -> u8 {
    match PARKING_CARLESS_LEVELS
        .iter()
        .filter(|l| around >= **l)
        .count()
    {
        0 => PARKING_CARLESS_FEW,
        1 => PARKING_CARLESS_SOME,
        _ => PARKING_CARLESS_MANY,
    }
}

/// 車を持てない世帯のいる家ごとの、まわりの車を持てない世帯の数。家は敷地の真ん中のマスで数える。
fn carless_around(world: &World) -> BTreeMap<BuildingId, u32> {
    let mut homes: BTreeMap<BuildingId, (i64, i64)> = BTreeMap::new();
    let mut cells: BTreeMap<(i64, i64), u32> = BTreeMap::new();
    for c in world.carless_households() {
        let Some(b) = world.buildings().get(c.home) else {
            continue;
        };
        let cell = (
            ((b.area.min.x + b.area.max.x) / 2).div_euclid(CARLESS_CELL),
            ((b.area.min.y + b.area.max.y) / 2).div_euclid(CARLESS_CELL),
        );
        homes.insert(c.home, cell);
        *cells.entry(cell).or_insert(0) += 1;
    }
    let near = -CARLESS_CELLS_AROUND..=CARLESS_CELLS_AROUND;
    homes
        .into_iter()
        .map(|(id, (x, y))| {
            let around = near
                .clone()
                .flat_map(|dx| near.clone().map(move |dy| (x + dx, y + dy)))
                .filter_map(|cell| cells.get(&cell))
                .sum();
            (id, around)
        })
        .collect()
}

/// 車を持てない世帯のいる家のマスをまわりの世帯の多さで、共同の駐車場を埋まり具合で塗る。
fn parking_values(world: &World) -> LayerGrid {
    let mut grid = LayerGrid::default();
    for f in world.facilities().iter().filter(|f| f.kind.is_parking()) {
        let lot = world.trips().shared_lot(f.area.min);
        let taken = lot.rented + lot.visitors.parked + lot.visitors.reserved;
        let value = parking_lot_value(f.kind.parking_spaces(), taken);
        for t in tiles_of(f.area) {
            grid.set(t, value);
        }
    }
    for (id, around) in carless_around(world) {
        let Some(b) = world.buildings().get(id) else {
            continue;
        };
        let value = parking_home_value(around);
        for t in tiles_of(b.area) {
            grid.set(t, value);
        }
    }
    grid
}

/// 高速道路を除くすべての区間を、混み具合の段階で塗る。車のいない区間は「空いている」になる。
/// 区間が交わるマスは、混んでいるほうの段階にする。
fn traffic_values(world: &World) -> LayerGrid {
    let network = world.network();
    let congestion = world.road_congestion();
    let mut segments: Vec<(u8, SegmentId)> = network
        .segments()
        .filter(|(_, s)| s.kind != SegmentKind::Highway)
        .map(|(id, _)| (traffic_value(congestion.get(&id).copied()), id))
        .collect();
    // 段階の低いものから塗り、あとから塗る高い段階が上書きする
    segments.sort();
    let mut grid = LayerGrid::default();
    for (value, id) in segments {
        let Some(line) = network.segment_line(id) else {
            continue;
        };
        for t in line.tiles() {
            grid.set(t, value);
        }
    }
    grid
}

/// 区間ごとの交通の値。並びは `Sim::road_segments` と同じ（`network.segments()` の順）で、
/// 高速道路は混み具合を数えないので 0 にする。マスの値と違い、交わるマスで隣の区間の値に上書きされない。
pub fn traffic_segment_values(world: &World) -> Vec<u8> {
    let congestion = world.road_congestion();
    world
        .network()
        .segments()
        .map(|(id, s)| {
            if s.kind == SegmentKind::Highway {
                0
            } else {
                traffic_value(congestion.get(&id).copied())
            }
        })
        .collect()
}

/// 軸が 2 つの信号の 1 周（ms）。交差点を抜けるのにこれより長くかかる車は、1 回の青では抜けられない列に並んでいる。
const SIGNAL_CYCLE_MS: u64 = 2 * chizu_core::movement::signal::PHASE * 1_000;

/// 区間ごとの、1 日のうち混むときに車が待たされる長さの段階。1 は短い、2 は信号 1 周の半分以上、
/// 3 は 1 周以上、0 は高速道路である。並びは `Sim::road_segments` と同じである。
/// いまの待ちだけで見ると、夜には混む道が分からないので、ふだんの 1 日で決める。
/// 1 時間だけの長い待ちは続かないので、2 番めに長い時間帯で見る。交通量で決めると、信号で待つだけで流れている道まで
/// 入り、そこをバス通りにしても移動は速くならない。
pub fn day_waiting(world: &World) -> Vec<u8> {
    world
        .network()
        .segments()
        .map(|(id, s)| {
            if s.kind == SegmentKind::Highway {
                return 0;
            }
            waiting_level(world.trips().road_waits(id))
        })
        .collect()
}

pub(crate) fn waiting_level(mut waits: [u64; 24]) -> u8 {
    waits.sort_unstable();
    match waits[waits.len() - 2] {
        SIGNAL_CYCLE_MS.. => 3,
        w if w * 2 >= SIGNAL_CYCLE_MS => 2,
        _ => 1,
    }
}

fn traffic_value(level: Option<Congestion>) -> u8 {
    match level.unwrap_or_default() {
        Congestion::Free => TRAFFIC_FREE,
        Congestion::Busy => TRAFFIC_BUSY,
        Congestion::Heavy => TRAFFIC_HEAVY,
        Congestion::Jammed => TRAFFIC_JAMMED,
    }
}

fn road_value(b: Balance) -> u8 {
    if b.capacity == 0 {
        SUPPLY_ROAD_NONE
    } else if b.enough() {
        SUPPLY_ROAD_ENOUGH
    } else {
        SUPPLY_ROAD_SHORT
    }
}

/// 電気と水道の、道路網につながった施設の供給量の合計と、需要に足りない網の数。
/// `[電気の供給量, 水道の供給量, 電気の足りない網, 水道の足りない網]`。
pub fn utility_totals(world: &World) -> [u64; 4] {
    totals_of(&supply_balance(
        world.network(),
        world.facilities(),
        world.buildings(),
        world.buys_power(),
    ))
}

fn totals_of(balance: &SupplyBalance) -> [u64; 4] {
    let mut out = [0; 4];
    for c in &balance.components {
        for slot in 0..2 {
            out[slot] += c[slot].capacity;
            out[2 + slot] += u64::from(c[slot].demand > 0 && !c[slot].enough());
        }
    }
    out
}

/// 電気と水道の、主の網（需要がいちばん大きい網）の供給量と需要、主の網以外で施設か建物のある網の数。
/// `[電気の供給量, 水道の供給量, 需要, 電気のほかの網の数, 水道のほかの網の数]`。
/// どの網にも需要がなければ、主の網はなく、供給量と需要は 0 で、ほかの網は施設のある網すべてである。
pub fn utility_main(world: &World) -> [u64; 5] {
    main_of(&supply_balance(
        world.network(),
        world.facilities(),
        world.buildings(),
        world.buys_power(),
    ))
}

fn main_of(balance: &SupplyBalance) -> [u64; 5] {
    let mut out = [0; 5];
    let main = balance.main_network(0);
    if let Some(i) = main {
        out[0] = balance.components[i][0].capacity;
        out[1] = balance.components[i][1].capacity;
        out[2] = balance.components[i][0].demand;
    }
    for (i, c) in balance.components.iter().enumerate() {
        for slot in 0..2 {
            out[3 + slot] +=
                u64::from(Some(i) != main && (c[slot].capacity > 0 || c[slot].demand > 0));
        }
    }
    out
}

/// 電気と水道の不足の中身。`[電気の施設のない網, 水道の施設のない網, 電気の不足量, 水道の不足量]`。
/// 施設のない網は、建物があるのに供給量が 0 の網の数である。
/// 不足量は、施設のある網で需要が供給量を上回った分の合計である。
pub fn utility_gaps(world: &World) -> [u64; 4] {
    let balance = supply_balance(
        world.network(),
        world.facilities(),
        world.buildings(),
        world.buys_power(),
    );
    gaps_of(&balance.components)
}

/// [`utility_totals`]、[`utility_main`]、[`utility_gaps`] を、供給の釣り合いを 1 回だけ作って求める。
/// 釣り合いは全道路と全建物をたどるので、3 つ続けて求めるときはこちらを使う。
/// 4 つ目は、主の網（電気の側）を見分ける印（[`SupplyBalance::network_mark`]）。主の網がないときは 0。
/// 5 つ目は、主の網以外で、余りが少ないか尽きて成長が鈍っている施設のある網の数（電気、水道）。
pub fn utility_summary(world: &World) -> ([u64; 4], [u64; 5], [u64; 4], u64, [u64; 2]) {
    let balance = supply_balance(
        world.network(),
        world.facilities(),
        world.buildings(),
        world.buys_power(),
    );
    let mark = balance
        .main_network(0)
        .and_then(|i| balance.network_mark(i))
        .unwrap_or(0);
    (
        totals_of(&balance),
        main_of(&balance),
        gaps_of(&balance.components),
        mark,
        tight_others(&balance),
    )
}

/// 主の網以外で、需要が供給量以下でも余りが 1 割を切っている網の数（電気、水道）。
/// 需要が供給量を超えた網は、不足量（[`utility_gaps`]）で知らせるので数えない。
fn tight_others(balance: &SupplyBalance) -> [u64; 2] {
    [0, 1].map(|slot| {
        let main = balance.main_network(slot);
        balance
            .components
            .iter()
            .enumerate()
            .filter(|(i, c)| {
                Some(*i) != main && c[slot].demand <= c[slot].capacity && c[slot].is_tight()
            })
            .count() as u64
    })
}

fn gaps_of(components: &[[Balance; 2]]) -> [u64; 4] {
    let mut out = [0; 4];
    for c in components {
        for slot in 0..2 {
            let b = c[slot];
            if b.demand > 0 && b.capacity == 0 {
                out[slot] += 1;
            } else {
                out[2 + slot] += b.demand.saturating_sub(b.capacity);
            }
        }
    }
    out
}

/// レイヤーごとに、最後に作った値の面を版と一緒に持つ。
#[derive(Default)]
pub struct LayerCache {
    built: BTreeMap<u8, (u64, LayerGrid)>,
}

fn layer(code: u8) -> Result<&'static DataLayer, JsError> {
    LAYERS
        .iter()
        .find(|l| l.code == code)
        .ok_or_else(|| JsError::new("知らないデータレイヤー"))
}

impl LayerCache {
    /// いまの版の値の面。版が変わっていれば作り直す。
    pub fn grid(&mut self, sim: &Sim, layer: &DataLayer) -> &LayerGrid {
        let version = (layer.version)(sim);
        if self
            .built
            .get(&layer.code)
            .is_none_or(|(v, _)| *v != version)
        {
            let grid = (layer.values)(sim.world());
            self.built.insert(layer.code, (version, grid));
        }
        &self.built[&layer.code].1
    }
}

#[wasm_bindgen]
impl Simulation {
    /// 建物と施設の表と、道路網の版。街の数字（`city_stats`）はこの版が変わったときだけ送り直す。
    pub fn supply_version(&self) -> f64 {
        (supply_version(&self.0) & ((1 << 52) - 1)) as f64
    }

    /// データレイヤーの版。レイヤーの番号も混ぜ、JS の数で誤差なく表せる下位 52 ビットにする。
    pub fn layer_version(&self, code: u8) -> Result<f64, JsError> {
        let layer = layer(code)?;
        let mut h = StateHasher::new();
        h.write(&code);
        h.write(&(layer.version)(&self.0));
        Ok((h.finish() & ((1 << 52) - 1)) as f64)
    }

    /// 交通の、区間ごとの値。並びは `road_segments` と同じで、版は `layer_version(3)` で見分ける。
    pub fn traffic_segments(&self) -> Vec<u8> {
        traffic_segment_values(self.0.world())
    }

    /// 区間ごとの、1 日のうち混むときに車が待たされる長さの段階。並びは `road_segments` と同じである。
    pub fn day_waiting(&self) -> Vec<u8> {
        day_waiting(self.0.world())
    }

    /// データレイヤーの、チャンクの 64×64 の値。
    pub fn layer_chunk(&mut self, code: u8, cx: i32, cy: i32) -> Result<Vec<u8>, JsError> {
        let layer = layer(code)?;
        Ok(self.1.grid(&self.0, layer).chunk(ChunkCoord::new(cx, cy)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chizu_core::ServiceKind;
    use chizu_core::world::growth::GROWTH_INTERVAL;
    use chizu_core::{ApplyOutcome, Command, RoadKind, TileRect, Zone, ZoneKind};

    fn value_at(cache: &mut LayerCache, sim: &Sim, layer: &DataLayer, t: TilePos) -> u8 {
        let c = t.chunk().unwrap();
        let side = CHUNK_SIDE as i64;
        let i = (t.y - i64::from(c.cy) * side) * side + (t.x - i64::from(c.cx) * side);
        cache.grid(sim, layer).chunk(c)[i as usize]
    }

    /// 騒音などのまったくない土地にも地価はある。騒音の主題図では塗らない。
    #[test]
    fn untouched_land_has_a_value_but_no_noise() {
        let sim = Sim::new(0);
        let of = |code| {
            let layer = LAYERS.iter().find(|l| l.code == code).unwrap();
            value_at(&mut LayerCache::default(), &sim, layer, TilePos::new(5, 5))
        };
        assert_eq!(of(14), 1);
        assert_eq!(of(5), 0);
    }

    #[test]
    fn power_layer_follows_the_core_supply() {
        let mut sim = Sim::new(0);
        sim.submit(Command::BuildRoad {
            from: TilePos::new(10, 10),
            to: TilePos::new(30, 10),
            kind: RoadKind::Small,
        })
        .unwrap();
        sim.submit(Command::PaintZone {
            area: TileRect::from_corners(TilePos::new(10, 11), TilePos::new(30, 16)),
            zone: Some(Zone::Residential),
        })
        .unwrap();
        sim.advance(GROWTH_INTERVAL as u32 + 1);
        let (_, house) = sim
            .world()
            .buildings()
            .iter()
            .next()
            .expect("住宅が建たない");
        let house = house.area.min;
        let power = &LAYERS[0];
        let mut cache = LayerCache::default();
        let road = TilePos::new(20, 10);
        assert_eq!(
            value_at(&mut cache, &sim, power, house),
            SUPPLY_BUILDING_OFF
        );
        assert_eq!(value_at(&mut cache, &sim, power, road), SUPPLY_ROAD_NONE);
        assert_eq!(value_at(&mut cache, &sim, power, TilePos::new(20, 5)), 0);
        assert_eq!(utility_totals(sim.world()), [0, 0, 1, 1]);
        assert_eq!(utility_gaps(sim.world()), [1, 1, 0, 0]);
        let before = sim.buildings_version();
        sim.submit(Command::PlaceBuilding {
            kind: ServiceKind::PowerPlant,
            at: TilePos::new(16, 9),
            rotation: 2,
        })
        .unwrap();
        assert_eq!(sim.take_reports()[2].outcome, ApplyOutcome::Applied);
        assert_ne!(sim.buildings_version(), before);
        assert_eq!(value_at(&mut cache, &sim, power, house), SUPPLY_BUILDING_ON);
        assert_eq!(value_at(&mut cache, &sim, power, road), SUPPLY_ROAD_ENOUGH);
        assert_eq!(
            value_at(&mut cache, &sim, power, TilePos::new(16, 9)),
            SUPPLY_FACILITY
        );
        // 水道のレイヤーでは、浄水場がないので届いていない
        let water = &LAYERS[1];
        assert_eq!(
            value_at(&mut cache, &sim, water, house),
            SUPPLY_BUILDING_OFF
        );
        assert_eq!(value_at(&mut cache, &sim, water, TilePos::new(16, 9)), 0);
        assert_eq!(
            utility_totals(sim.world()),
            [ServiceKind::PowerPlant.capacity(), 0, 0, 1]
        );
        // 発電所は足り、浄水場のない網だけが残る
        assert_eq!(utility_gaps(sim.world()), [0, 1, 0, 0]);
        assert_eq!(sim.city_stats()[12..16], [0.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn waiting_level_needs_two_long_hours() {
        let level = |hours: &[u64]| {
            let mut waits = [0; 24];
            waits[7..7 + hours.len()].copy_from_slice(hours);
            waiting_level(waits)
        };
        assert_eq!(level(&[200_000]), 1);
        assert_eq!(level(&[200_000, 34_999]), 1);
        assert_eq!(level(&[200_000, 35_000]), 2);
        assert_eq!(level(&[200_000, 69_999]), 2);
        assert_eq!(level(&[70_000, 0, 200_000]), 3);
    }

    #[test]
    fn traffic_segment_values_follow_the_road_segments_order() {
        let mut sim = Sim::new(0);
        sim.submit(Command::BuildRoad {
            from: TilePos::new(10, 10),
            to: TilePos::new(30, 10),
            kind: RoadKind::Small,
        })
        .unwrap();
        sim.submit(Command::BuildRoad {
            from: TilePos::new(20, 10),
            to: TilePos::new(20, 20),
            kind: RoadKind::Medium,
        })
        .unwrap();
        let values = traffic_segment_values(sim.world());
        let segments = sim.road_segments();
        assert_eq!(values.len() * 6, segments.len());
        let highways = segments
            .chunks(6)
            .filter(|s| s[4] == f64::from(crate::sim::segment_kind_code(SegmentKind::Highway)))
            .count();
        // 高速道路は 0、ほかの区間は車がいなければ「空いている」
        assert_eq!(values.iter().filter(|v| **v == 0).count(), highways);
        assert_eq!(
            values.iter().filter(|v| **v == TRAFFIC_FREE).count(),
            values.len() - highways
        );
        // 1 日の待ちの段階も同じ並びで、車の通ったことのない道では待たされない
        assert_eq!(day_waiting(sim.world()), values);
    }

    #[test]
    fn traffic_layer_paints_roads_and_refreshes_on_an_interval() {
        let mut sim = Sim::new(0);
        sim.submit(Command::BuildRoad {
            from: TilePos::new(10, 10),
            to: TilePos::new(30, 10),
            kind: RoadKind::Small,
        })
        .unwrap();
        let traffic = &LAYERS[2];
        let mut cache = LayerCache::default();
        assert_eq!(
            value_at(&mut cache, &sim, traffic, TilePos::new(20, 10)),
            TRAFFIC_FREE
        );
        assert_eq!(value_at(&mut cache, &sim, traffic, TilePos::new(20, 9)), 0);
        // 同じ間隔の中では版が変わらず、間隔をまたぐと変わる
        let to_boundary = TRAFFIC_REFRESH_TICKS - sim.world().tick().0 % TRAFFIC_REFRESH_TICKS;
        sim.advance(to_boundary as u32);
        let v = (traffic.version)(&sim);
        sim.advance(TRAFFIC_REFRESH_TICKS as u32 - 1);
        assert_eq!((traffic.version)(&sim), v);
        sim.advance(1);
        assert_ne!((traffic.version)(&sim), v);
    }

    #[test]
    fn crowds_are_discs_that_grow_with_the_people_and_keep_the_higher_level() {
        let t = TilePos::new;
        let at = |grid: &LayerGrid, x: i64, y: i64| {
            let c = t(x, y).chunk().unwrap();
            let side = CHUNK_SIDE as i64;
            let i = (y - i64::from(c.cy) * side) * side + (x - i64::from(c.cx) * side);
            grid.chunk(c)[i as usize]
        };
        // 段階に届かない所は塗らない
        assert_eq!(
            crowd_grid(&BTreeMap::from([(t(10, 10), 4)])),
            LayerGrid::default()
        );
        // チャンクの境目（x = 64）をまたいでも、丸が欠けない
        let small = crowd_grid(&BTreeMap::from([(t(63, 10), 5)]));
        assert_eq!([at(&small, 61, 9), at(&small, 65, 11)], [1, 1]);
        assert_eq!([at(&small, 66, 10), at(&small, 65, 12)], [0, 0]);
        let large = crowd_grid(&BTreeMap::from([(t(63, 10), 100)]));
        assert_eq!([at(&large, 69, 10), at(&large, 67, 14)], [4, 4]);
        assert_eq!([at(&large, 70, 10), at(&large, 68, 14)], [0, 0]);
        // 隣り合う溜まり場が重なる所は、人の多いほうの段階になる
        let both = crowd_grid(&BTreeMap::from([(t(10, 10), 100), (t(16, 10), 5)]));
        assert_eq!([at(&both, 16, 10), at(&both, 17, 10)], [4, 1]);
        assert_eq!(at(&both, 19, 10), 0);
    }

    #[test]
    fn congestion_levels_map_to_values() {
        assert_eq!(traffic_value(None), TRAFFIC_FREE);
        assert_eq!(traffic_value(Some(Congestion::Busy)), TRAFFIC_BUSY);
        assert_eq!(traffic_value(Some(Congestion::Heavy)), TRAFFIC_HEAVY);
        assert_eq!(traffic_value(Some(Congestion::Jammed)), TRAFFIC_JAMMED);
    }

    #[test]
    fn joining_and_splitting_networks_changes_the_stats_version() {
        let mut sim = Sim::new(0);
        let road = |from: (i64, i64), to: (i64, i64)| Command::BuildRoad {
            from: TilePos::new(from.0, from.1),
            to: TilePos::new(to.0, to.1),
            kind: RoadKind::Small,
        };
        for (y, zone) in [(10, ZoneKind::Residential), (20, ZoneKind::Industrial)] {
            sim.submit(road((10, y), (30, y))).unwrap();
            sim.submit(Command::PaintZone {
                area: TileRect::from_corners(TilePos::new(10, y + 1), TilePos::new(25, y + 4)),
                zone: Some(Zone::from(zone)),
            })
            .unwrap();
        }
        // 2 本の道路の両方に建物が建つまで進める
        for _ in 0..20 {
            sim.advance(GROWTH_INTERVAL as u32);
            let ys: Vec<i64> = sim
                .world()
                .buildings()
                .iter()
                .map(|(_, b)| b.area.min.y)
                .collect();
            if ys.iter().any(|y| *y < 20) && ys.iter().any(|y| *y > 20) {
                break;
            }
        }
        sim.advance(1);
        let short = |sim: &Sim| sim.city_stats()[10..12].to_vec();
        assert_eq!(short(&sim), [2.0, 2.0], "施設のない網が 2 つある");
        let (buildings, version) = (sim.buildings_version(), supply_version(&sim));
        // 2 本の端をつなぐと網は 1 つになる。建物の表は変わらないが、版は変わる
        sim.submit(road((30, 10), (30, 20))).unwrap();
        assert_eq!(short(&sim), [1.0, 1.0]);
        assert_eq!(sim.buildings_version(), buildings);
        assert_ne!(supply_version(&sim), version);
        // つなぎの区間を消すと、また 2 つに分かれ、版も変わる
        let joined = supply_version(&sim);
        sim.submit(Command::Bulldoze {
            area: TileRect::from_corners(TilePos::new(30, 12), TilePos::new(30, 18)),
        })
        .unwrap();
        assert_eq!(short(&sim), [2.0, 2.0]);
        assert_ne!(supply_version(&sim), joined);
    }

    #[test]
    fn gaps_count_isolated_networks_and_short_amounts() {
        let b = |capacity, demand| Balance { capacity, demand };
        let nets = [
            // 施設のない網（電気）と、水道は需要なし
            [b(0, 5), b(0, 0)],
            // 施設はあるが足りない網：電気は 30 - 10、水道は 7 - 4
            [b(10, 30), b(4, 7)],
            // 足りている網
            [b(10, 4), b(9, 9)],
            // 別の足りない網：電気は 8 - 5
            [b(5, 8), b(1, 0)],
        ];
        assert_eq!(gaps_of(&nets), [1, 0, 23, 3]);
        assert_eq!(gaps_of(&[]), [0; 4]);
    }

    #[test]
    fn short_network_counts_as_short() {
        let b = Balance {
            capacity: 10,
            demand: 11,
        };
        assert_eq!(road_value(b), SUPPLY_ROAD_SHORT);
        assert_eq!(road_value(Balance::default()), SUPPLY_ROAD_NONE);
    }

    /// 車を持てない世帯のいる家と、総当たりで数えた、まわりの世帯の多さの値。
    fn carless_homes(world: &World) -> BTreeMap<BuildingId, u8> {
        let cell = |id: BuildingId| {
            let a = world.buildings().get(id).unwrap().area;
            let at = |lo: i64, hi: i64| ((lo + hi) / 2).div_euclid(CARLESS_CELL);
            (at(a.min.x, a.max.x), at(a.min.y, a.max.y))
        };
        let homes: Vec<_> = world
            .carless_households()
            .into_iter()
            .map(|c| (c.home, cell(c.home)))
            .collect();
        homes
            .iter()
            .map(|(id, (x, y))| {
                let near = |(_, (ox, oy)): &&(BuildingId, (i64, i64))| {
                    (ox - x).abs() <= CARLESS_CELLS_AROUND && (oy - y).abs() <= CARLESS_CELLS_AROUND
                };
                let around = homes.iter().filter(near).count();
                (*id, parking_home_value(around as u32))
            })
            .collect()
    }

    #[test]
    fn parking_home_values_step_with_the_households_around() {
        assert_eq!(parking_home_value(1), PARKING_CARLESS_FEW);
        assert_eq!(parking_home_value(49), PARKING_CARLESS_FEW);
        assert_eq!(parking_home_value(50), PARKING_CARLESS_SOME);
        assert_eq!(parking_home_value(99), PARKING_CARLESS_SOME);
        assert_eq!(parking_home_value(100), PARKING_CARLESS_MANY);
    }

    /// 駐車場のレイヤーは、車を持てない世帯のいる家と、共同の駐車場の埋まり具合を塗る。
    #[test]
    fn parking_layer_marks_carless_homes_and_the_fill_of_shared_lots() {
        let (mut sim, _guard) = crate::test_town::carless_town(2);
        let layer = LAYERS
            .iter()
            .find(|l| l.code == 4)
            .expect("駐車場の層がない");
        let mut cache = LayerCache::default();
        // 駐車場がないうちは、世帯のいる家がすべて塗られ、塗られない建物はない
        let world = sim.world();
        let homes = carless_homes(world);
        assert!(!homes.is_empty());
        for (id, value) in &homes {
            let b = world.buildings().get(*id).unwrap();
            for t in tiles_of(b.area) {
                assert_eq!(value_at(&mut cache, &sim, layer, t), *value);
            }
        }
        // 駐車場を置くと、その敷地が埋まり具合で塗られ、借りた分だけ車を持てない家が減る
        let before = sim.world().carless_households().len();
        crate::test_town::place_lot(&mut sim, ServiceKind::ParkingLot, 24);
        sim.advance(chizu_core::world::people::MIGRATION_INTERVAL as u32 * 2);
        let world = sim.world();
        let lot = world.facilities().last().unwrap();
        assert_eq!(world.trips().shared_lot(lot.area.min).rented, 12);
        for t in tiles_of(lot.area) {
            assert_eq!(
                value_at(&mut cache, &sim, layer, t),
                PARKING_LOT_FULL,
                "{t:?}"
            );
        }
        assert!(sim.world().carless_households().len() + 12 >= before);
        // 借りた世帯だけの家は塗られず、車を持てない世帯が残る家は塗られる
        let still = carless_homes(sim.world());
        for (id, b) in sim.world().buildings().iter() {
            let want = still.get(&id).copied().unwrap_or(0);
            let t = b.area.min;
            assert_eq!(value_at(&mut cache, &sim, layer, t), want, "{t:?}");
        }
    }

    #[test]
    fn health_layer_follows_the_quality_at_each_home() {
        let layer = layer(9).ok().unwrap();
        let (mut sim, _guard) = crate::test_town::carless_town(1);
        let mut cache = LayerCache::default();
        let homes: Vec<_> = sim
            .world()
            .population()
            .household_ids()
            .filter_map(|h| sim.world().population().home(h).flatten())
            .map(|id| sim.world().buildings().get(id).unwrap().area.min)
            .collect();
        assert!(!homes.is_empty());
        for t in &homes {
            assert_eq!(value_at(&mut cache, &sim, layer, *t), PUBLIC_HOME_NONE);
        }
        // 置いた tick のうちに、届いた家の色が変わる
        crate::test_town::place_lot(&mut sim, ServiceKind::Clinic, 28);
        for t in &homes {
            assert_eq!(value_at(&mut cache, &sim, layer, *t), PUBLIC_HOME_GOOD);
        }
        let site = TilePos::new(28, 9);
        assert_eq!(value_at(&mut cache, &sim, layer, site), PUBLIC_FACILITY);
    }

    #[test]
    fn public_home_values_step_with_the_quality() {
        let values = [0, 1, 39, 40, 79, 80, 100].map(public_home_value);
        assert_eq!(values, [1, 2, 2, 3, 3, 4, 4]);
    }

    #[test]
    fn parking_lot_values_step_with_the_share_taken() {
        assert_eq!(parking_lot_value(10, 0), PARKING_LOT_FREE);
        assert_eq!(parking_lot_value(10, 4), PARKING_LOT_FREE);
        assert_eq!(parking_lot_value(10, 5), PARKING_LOT_BUSY);
        assert_eq!(parking_lot_value(10, 7), PARKING_LOT_BUSY);
        assert_eq!(parking_lot_value(10, 8), PARKING_LOT_NEARLY_FULL);
        assert_eq!(parking_lot_value(10, 9), PARKING_LOT_NEARLY_FULL);
        assert_eq!(parking_lot_value(10, 10), PARKING_LOT_FULL);
        assert_eq!(parking_lot_value(10, 11), PARKING_LOT_FULL);
    }
}
