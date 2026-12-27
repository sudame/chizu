//! 街の環境：騒音、汚染、公園の緑、にぎわいと、それで決まる地価。
//!
//! 値は [`CELL_SIDE`] マス四方の区切りごとに 0〜[`ENV_MAX`] で持ち、買った土地のチャンクにだけ置く。
//! - 騒音：工業の建物、発電所、ゴミの施設、車の多い道路から出て、[`NOISE_RADIUS`] マス先まで弱まりながら届く。
//! - 汚染：工業の建物、発電所、ゴミの施設から出て、[`POLLUTION_RADIUS`] マス先まで弱まりながら届く。
//! - 緑：公園（[`ServiceKind::park`]）から届く。
//! - にぎわい：店、オフィス、路線の通る駅とバス停から出て、[`BUSTLE_RADIUS`] マス先まで弱まりながら届く。
//!
//! 地価（[`Reading::land_value`]）は 4 つの値から決まり、その場所の稼ぎ（[`Reading::earnings_percent`]）に効く。
//!
//! 街の政策（[`Policy`]）は、出どころの強さに割合をかけて効く。
//!
//! 道路の騒音は、いま走っている車ではなく、ならした 1 日の交通量で決める。朝夕だけ値が跳ねて、幸福度が
//! 揺れないようにするためである。交通量は区間ではなく区切りごとに持つので、道路が分かれて区間の ID が
//! 変わっても引き継がれる。
//!
//! 値は [`REFRESH_TICKS`] ごとと、施設を置いたとき、施設を改良したとき、施設か建物を取り壊したとき、土地を買ったとき、政策を入れるか切ったときに求め直す。住民の幸福度の「環境」の点
//! （[`Reading::score`]）は、家の正面のマスの値から決める。

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::building::{Building, Buildings};
use crate::citizens::HAPPINESS_MAX;
use crate::command::{ServiceKind, ZoneKind};
use crate::network::{Dir, LinkId, Network};
use crate::policy::{Policies, Policy};
use crate::routing::{BAND_TICKS, TIME_BANDS};
use crate::service::Facility;
use crate::state_hash::{StateHash, StateHasher};
use crate::tile::{CHUNK_AREA, CHUNK_SIDE, ChunkCoord, TilePos, local_index};

/// 値を持つ区切りの 1 辺（マス）。32m 四方である。
pub const CELL_SIDE: usize = 4;

/// チャンクの 1 辺の区切りの数。
const CELLS: usize = CHUNK_SIDE / CELL_SIDE;

/// チャンクの区切りの数。
const CELL_AREA: usize = CELLS * CELLS;

/// 騒音、汚染、緑の上限。
pub const ENV_MAX: u8 = 100;

/// 騒音の届く範囲（マス）。
pub const NOISE_RADIUS: usize = 12;

/// 汚染の届く範囲（マス）。
pub const POLLUTION_RADIUS: usize = 24;

/// 騒音も汚染も緑もない所の、環境の点数。
pub const CLEAN_SCORE: u8 = 60;

/// 緑が上限のときに環境の点数に足す値。
pub const GREEN_BONUS: i32 = 40;

/// 騒音が上限のときに環境の点数から引く値。
pub const NOISE_PENALTY: i32 = 35;

/// 汚染が上限のときに環境の点数から引く値。
pub const POLLUTION_PENALTY: i32 = 50;

/// にぎわいの届く範囲（マス）。
pub const BUSTLE_RADIUS: usize = 32;

/// 段階 1 の店とオフィスの 1 マスが出すにぎわい。
const SHOP_BUSTLE: u32 = POINT * 3 / 10;
const OFFICE_BUSTLE: u32 = POINT * 2 / 10;

/// 路線の通る駅とバス停が出すにぎわい。
pub(crate) const STATION_BUSTLE: u32 = 40 * POINT;
pub(crate) const BUS_STOP_BUSTLE: u32 = 10 * POINT;

/// 何もない所の地価。
const BASE_LAND_VALUE: i32 = 25;

/// にぎわい、緑、騒音、汚染が上限のときに、地価に足す値と地価から引く値。
const BUSTLE_LAND: i32 = 50;
const GREEN_LAND: i32 = 30;
const NOISE_LAND: i32 = 15;
const POLLUTION_LAND: i32 = 50;

/// 地価が 0 の所の稼ぎの割合（%）。
const LEAST_EARNINGS_PERCENT: u8 = 70;

/// 値を求め直す間隔（tick）。ゲーム内の 1 時間である。
pub const REFRESH_TICKS: u64 = 4 * BAND_TICKS;

/// 出どころの強さの単位。1 点を 1,000 で表す。
const POINT: u32 = 1_000;

/// 段階 1 の工業の建物の 1 マスが出す騒音と汚染。
const INDUSTRY_NOISE: u32 = POINT * 3 / 2;
const INDUSTRY_POLLUTION: u32 = POINT;

/// 段階 1 の施設の 1 マスが出す騒音と汚染。何も出さない施設は `None`。
///
/// 埋立地は安いかわりに、広い敷地から汚染を出す。清掃工場の汚染は少ない。
fn facility_emission(kind: ServiceKind) -> Option<[u32; 2]> {
    match kind {
        ServiceKind::PowerPlant => Some([3 * POINT, 4 * POINT]),
        ServiceKind::Landfill => Some([POINT, 2 * POINT]),
        ServiceKind::Incinerator => Some([2 * POINT, POINT]),
        ServiceKind::WaterPump
        | ServiceKind::ParkingLot
        | ServiceKind::ParkingGarage
        | ServiceKind::Station
        | ServiceKind::SmallPark
        | ServiceKind::LargePark
        | ServiceKind::Clinic
        | ServiceKind::Hospital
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

/// 1 日にこの台数の車が通る道路は、区切り 1 つあたり騒音を 1 点出す。
pub const CARS_PER_NOISE_POINT: u32 = 30;

/// 道路の区切り 1 つが出す騒音の上限（点）。交通量がいくら多くても、道路だけで街じゅうがうるさくならないようにする。
const ROAD_NOISE_CAP: u32 = 40;

/// 公園の効き目。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Park {
    /// 近くに足す緑。
    pub green: u8,
    /// 敷地の中心から届く範囲（マス）。半分までは `green` がそのまま届き、そこから端の 0 まで一様に弱まる。
    pub radius: u32,
}

/// ある所の騒音、汚染、緑、にぎわい。どれも 0〜[`ENV_MAX`]。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub noise: u8,
    pub pollution: u8,
    pub green: u8,
    /// 店、オフィス、駅の近さ。
    pub bustle: u8,
}

impl Reading {
    /// 地価（0〜[`ENV_MAX`]）。何もない所は [`BASE_LAND_VALUE`] で、にぎわいと緑が上げ、騒音と汚染が下げる。
    pub fn land_value(self) -> u8 {
        let share = |v: u8, full: i32| i32::from(v) * full / i32::from(ENV_MAX);
        let v = BASE_LAND_VALUE + share(self.bustle, BUSTLE_LAND) + share(self.green, GREEN_LAND)
            - share(self.noise, NOISE_LAND)
            - share(self.pollution, POLLUTION_LAND);
        v.clamp(0, i32::from(ENV_MAX)) as u8
    }

    /// この場所の住宅、店、オフィスの稼ぎが、地価 30 の所の何 % か。
    pub fn earnings_percent(self) -> u8 {
        LEAST_EARNINGS_PERCENT + self.land_value()
    }

    /// 環境の点数（0〜[`HAPPINESS_MAX`]）。何もない所は [`CLEAN_SCORE`] で、緑が上げ、騒音と汚染が下げる。
    pub fn score(self) -> u8 {
        let share = |v: u8, full: i32| i32::from(v) * full / i32::from(ENV_MAX);
        let s = i32::from(CLEAN_SCORE) + share(self.green, GREEN_BONUS)
            - share(self.noise, NOISE_PENALTY)
            - share(self.pollution, POLLUTION_PENALTY);
        s.clamp(0, i32::from(HAPPINESS_MAX)) as u8
    }
}

/// チャンク 1 つの、区切りごとの値。行ごとに並べる。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct EnvChunk {
    #[serde(with = "crate::snapshot::big_array")]
    noise: [u8; CELL_AREA],
    #[serde(with = "crate::snapshot::big_array")]
    pollution: [u8; CELL_AREA],
    #[serde(with = "crate::snapshot::big_array")]
    green: [u8; CELL_AREA],
    #[serde(with = "crate::snapshot::big_array")]
    bustle: [u8; CELL_AREA],
}

impl EnvChunk {
    fn cell(&self, i: usize) -> Reading {
        Reading {
            noise: self.noise[i],
            pollution: self.pollution[i],
            green: self.green[i],
            bustle: self.bustle[i],
        }
    }
}

/// 街の環境。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Environment {
    /// 区切りごとの、ならした 1 日の交通量（通った車の台数 × 区切りの中を走ったマスの数）。0 の区切りは持たない。
    /// 鍵は区切りの座標（マスの座標を [`CELL_SIDE`] で割った値）である。
    traffic: BTreeMap<(i64, i64), u32>,
    /// 買った土地のチャンクの値。街じゅうの値が 0 なら空にする。
    chunks: BTreeMap<ChunkCoord, EnvChunk>,
    /// 値を求め直した回数。画面が、値が変わったかを見分けるのに使う。
    version: u64,
}

impl StateHash for Environment {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.traffic);
        h.write_len(self.chunks.len());
        for (c, e) in &self.chunks {
            h.write(c);
            h.write_bytes(&e.noise);
            h.write_bytes(&e.pollution);
            h.write_bytes(&e.green);
            h.write_bytes(&e.bustle);
        }
        h.write(&self.version);
    }
}

/// マスの入る区切りの座標。
fn cell_of(t: TilePos) -> (i64, i64) {
    let side = CELL_SIDE as i64;
    (t.x.div_euclid(side), t.y.div_euclid(side))
}

/// 区切りの入るチャンクと、その中での添え字。
fn chunk_of((x, y): (i64, i64)) -> Option<(ChunkCoord, usize)> {
    let side = CELLS as i64;
    let c = |v: i64| i32::try_from(v.div_euclid(side)).ok();
    let i = y.rem_euclid(side) * side + x.rem_euclid(side);
    Some((ChunkCoord::new(c(x)?, c(y)?), i as usize))
}

/// 出どころから `(dx, dy)` 区切り離れた所に届く割合（256 分率）。`radius` 区切りで 0 になるまで一様に弱まる。
fn falloff(dx: usize, dy: usize, radius: usize) -> u32 {
    let d = ((dx * dx + dy * dy) as u32 * 65_536).isqrt();
    256_u32.saturating_sub(d / radius as u32)
}

/// 出どころの強さの表。値は区切りごとの強さで、鍵はチャンクである。
type Sources = BTreeMap<ChunkCoord, Box<[u32; CELL_AREA]>>;

fn emit(sources: &mut Sources, cell: (i64, i64), strength: u32) {
    if let Some((c, i)) = chunk_of(cell) {
        let s = &mut sources.entry(c).or_insert_with(|| Box::new([0; CELL_AREA]))[i];
        *s = s.checked_add(strength).expect("環境の出どころがあふれた");
    }
}

/// 出どころ `sources` から、チャンク `at` の区切りごとに届く強さ。`radius` の単位は区切りである。
fn spread(sources: &Sources, at: ChunkCoord, radius: usize) -> [u8; CELL_AREA] {
    const {
        assert!(
            POLLUTION_RADIUS <= CHUNK_SIDE
                && NOISE_RADIUS <= CHUNK_SIDE
                && BUSTLE_RADIUS <= CHUNK_SIDE
        )
    };
    let mut weights = vec![0; (radius + 1) * (radius + 1)];
    for dy in 0..=radius {
        for dx in 0..=radius {
            weights[dy * (radius + 1) + dx] = falloff(dx, dy, radius);
        }
    }
    let (side, r) = (CELLS as i64, radius as i64);
    let mut sum = [0_u64; CELL_AREA];
    for ny in -1..=1 {
        for nx in -1..=1 {
            let near = at
                .cx
                .checked_add(nx)
                .zip(at.cy.checked_add(ny))
                .and_then(|(cx, cy)| sources.get(&ChunkCoord::new(cx, cy)));
            let Some(near) = near else {
                continue;
            };
            for (i, strength) in near.iter().enumerate().filter(|(_, s)| **s > 0) {
                // チャンク `at` の左上から測った、出どころの区切りの位置。
                let sx = i64::from(nx) * side + (i % CELLS) as i64;
                let sy = i64::from(ny) * side + (i / CELLS) as i64;
                for y in (sy - r).max(0)..(sy + r + 1).min(side) {
                    for x in (sx - r).max(0)..(sx + r + 1).min(side) {
                        let (dx, dy) = (x.abs_diff(sx) as usize, y.abs_diff(sy) as usize);
                        sum[y as usize * CELLS + x as usize] +=
                            u64::from(*strength) * u64::from(weights[dy * (radius + 1) + dx]);
                    }
                }
            }
        }
    }
    let full = u64::from(POINT) * 256;
    sum.map(|s| (s / full).min(u64::from(ENV_MAX)) as u8)
}

/// 公園 `f` の緑が、中心が `(x, y)` の区切りに届く強さ。
fn green_at(f: &Facility, park: Park, (x, y): (i64, i64)) -> u32 {
    // 真ん中が半端な位置に来るので、マスの半分を単位にして測る。
    let side = CELL_SIDE as i64;
    let d = |min: i64, max: i64, cell: i64| (min + max + 1).abs_diff((2 * cell + 1) * side);
    let (dx, dy) = (
        d(f.area.min.x, f.area.max.x, x),
        d(f.area.min.y, f.area.max.y, y),
    );
    let reach = u64::from(park.radius) * 2;
    let left = reach.saturating_sub((dx * dx + dy * dy).isqrt());
    (u64::from(park.green) * (left * 2).min(reach) / reach) as u32
}

impl Environment {
    /// 前に呼んでからリンクを抜けた車の数 `passed`（リンクと台数）を、区切りごとの 1 日の交通量に混ぜる。
    /// 時間帯（[`BAND_TICKS`]）ごとに 1 回呼ぶ。`has` は、値を持つチャンク（メモリにあるチャンク）かを答える。
    /// リンクの途中で着いて終わる車は抜けないので数えない。
    pub(crate) fn count_traffic(
        &mut self,
        net: &Network,
        passed: impl Iterator<Item = (LinkId, u32)>,
        has: impl Fn(ChunkCoord) -> bool,
    ) {
        self.traffic.retain(|_, v| {
            *v -= v.div_ceil(u32::from(TIME_BANDS));
            *v > 0
        });
        let mut by_link = BTreeMap::<_, u32>::new();
        for (s, n) in passed {
            let e = by_link.entry((s.segment, s.dir)).or_default();
            *e = e.checked_add(n).expect("交通量があふれた");
        }
        for ((s, dir), n) in by_link {
            // 数えたあとに消えた区間は飛ばす。
            let Some(line) = net.segment_line(s) else {
                continue;
            };
            // 交差点を通り抜ける車を手前と先のリンクで二重に数えないよう、リンクの始まりのノードのマスを除く。
            let start = match dir {
                Dir::Forward => line.start,
                Dir::Backward => line.end(),
            };
            // 続くマスは同じ区切りに入るので、区切りごとにまとめて足す。チャンクは区切りの集まりなので、一緒に確かめられる。
            let mut tiles = line.tiles().filter(|t| *t != start).peekable();
            while let Some(t) = tiles.next() {
                let cell = cell_of(t);
                let mut sum = n;
                while tiles.next_if(|t| cell_of(*t) == cell).is_some() {
                    sum = sum.checked_add(n).expect("交通量があふれた");
                }
                if t.chunk().is_some_and(&has) {
                    let e = self.traffic.entry(cell).or_default();
                    *e = e.checked_add(sum).expect("交通量があふれた");
                }
            }
        }
    }

    /// 建物、施設、交通量と、入れている政策から、`chunks` の値を求め直す。`hubs` は、駅とバス停の場所と、出すにぎわいである。
    pub(crate) fn refresh(
        &mut self,
        buildings: &Buildings,
        facilities: &[Facility],
        policies: Policies,
        hubs: &[(TilePos, u32)],
        chunks: impl Iterator<Item = ChunkCoord>,
    ) {
        let (mut noise, mut pollution) = (Sources::new(), Sources::new());
        let clean = policies.percent(Policy::CleanIndustry);
        for (_, b) in buildings.iter() {
            let Some([n, p]) = building_emission(b) else {
                continue;
            };
            for t in crate::zone::tiles_of(b.area) {
                emit(&mut noise, cell_of(t), n * clean / 100);
                emit(&mut pollution, cell_of(t), p * clean / 100);
            }
        }
        for f in facilities {
            let Some([n, p]) = facility_emission(f.kind) else {
                continue;
            };
            let share = f.stats().emission_percent * clean / 100;
            for t in crate::zone::tiles_of(f.area) {
                emit(&mut noise, cell_of(t), n * share / 100);
                emit(&mut pollution, cell_of(t), p * share / 100);
            }
        }
        let mut bustle = Sources::new();
        for (_, b) in buildings.iter() {
            let strength = match b.zone.kind() {
                ZoneKind::Commercial => SHOP_BUSTLE,
                ZoneKind::Office => OFFICE_BUSTLE,
                ZoneKind::Residential | ZoneKind::Industrial => continue,
            };
            for t in crate::zone::tiles_of(b.area) {
                emit(
                    &mut bustle,
                    cell_of(t),
                    strength * (3 + u32::from(b.level)) / 4,
                );
            }
        }
        for (at, strength) in hubs {
            emit(&mut bustle, cell_of(*at), *strength);
        }
        let quiet = policies.percent(Policy::QuietRoads);
        for (cell, v) in &self.traffic {
            emit(&mut noise, *cell, road_noise(*v) * quiet / 100);
        }
        let care = policies.percent(Policy::ParkCare);
        let mut green = BTreeMap::<(i64, i64), u32>::new();
        for f in facilities {
            let Some(park) = f.kind.park() else {
                continue;
            };
            let r = i64::from(park.radius);
            let lo = cell_of(TilePos::new(f.area.min.x - r, f.area.min.y - r));
            let hi = cell_of(TilePos::new(f.area.max.x + r, f.area.max.y + r));
            for y in lo.1..=hi.1 {
                for x in lo.0..=hi.0 {
                    let g = green_at(f, park, (x, y)) * care / 100;
                    if g > 0 {
                        *green.entry((x, y)).or_default() += g;
                    }
                }
            }
        }
        let owned: BTreeSet<ChunkCoord> = chunks.collect();
        self.chunks = owned
            .iter()
            .map(|c| {
                let e = EnvChunk {
                    noise: spread(&noise, *c, NOISE_RADIUS / CELL_SIDE),
                    pollution: spread(&pollution, *c, POLLUTION_RADIUS / CELL_SIDE),
                    green: [0; CELL_AREA],
                    bustle: spread(&bustle, *c, BUSTLE_RADIUS / CELL_SIDE),
                };
                (*c, e)
            })
            .collect();
        for (cell, g) in green {
            if let Some((c, i)) = chunk_of(cell)
                && let Some(e) = self.chunks.get_mut(&c)
            {
                e.green[i] = g.min(u32::from(ENV_MAX)) as u8;
            }
        }
        // 値を持つチャンクかで買った土地かを見分けるので（[`Self::at`]）、値が 0 のチャンクも残す。
        let blank = self.chunks.values().all(|e| {
            [&e.noise, &e.pollution, &e.green, &e.bustle]
                .iter()
                .all(|v| v.iter().all(|x| *x == 0))
        });
        if blank {
            self.chunks.clear();
        }
        self.version += 1;
    }

    /// 値を求め直した回数。値が変わったかを見分けるのに使う。
    pub fn version(&self) -> u64 {
        self.version
    }

    /// 区切りの値。値を持たない（買っていない）所は、チャンク `home` の中でいちばん近い区切りの値にする。
    /// そうしないと、買った土地の端で値が 0 に引かれて低く出る。
    fn cell(&self, cell: (i64, i64), home: ChunkCoord) -> Reading {
        let get = |cell| chunk_of(cell).and_then(|(c, i)| Some(self.chunks.get(&c)?.cell(i)));
        get(cell).unwrap_or_else(|| {
            let (x, y) = cell_of(home.origin());
            let last = CELLS as i64 - 1;
            get((cell.0.clamp(x, x + last), cell.1.clamp(y, y + last))).unwrap_or_default()
        })
    }

    /// マス `t` の値。区切りの真ん中のあいだを、縦横に一様につないで求める。
    pub fn at(&self, t: TilePos) -> Reading {
        let Some(home) = t.chunk() else {
            return Reading::default();
        };
        // 囲む 4 つの区切りは、ふつうは同じチャンクにあるので、チャンクは一度だけ探す。
        let here = self.chunks.get(&home);
        blend(t, |c| match (chunk_of(c), here) {
            (Some((at, i)), Some(e)) if at == home => e.cell(i),
            _ => self.cell(c, home),
        })
    }

    /// チャンク `at` のマスごとの値。行ごとに並べ、どのマスも [`Environment::at`] と同じ値になる。
    /// 値がすべて 0 なら `None`。
    pub fn chunk_readings(&self, at: ChunkCoord) -> Option<Vec<Reading>> {
        let (ox, oy) = cell_of(at.origin());
        // まわりの 1 区切りずつを足した表に写してから、マスごとにつなぐ。
        let side = CELLS as i64 + 2;
        let around: Vec<Reading> = (0..side * side)
            .map(|i| self.cell((ox - 1 + i % side, oy - 1 + i / side), at))
            .collect();
        if around.iter().all(|r| *r == Reading::default()) {
            return None;
        }
        let mut out = vec![Reading::default(); CHUNK_AREA];
        let o = at.origin();
        for ly in 0..CHUNK_SIDE {
            for lx in 0..CHUNK_SIDE {
                let t = TilePos::new(o.x + lx as i64, o.y + ly as i64);
                out[local_index(lx, ly)] = blend(t, |(x, y)| {
                    around[((y - oy + 1) * side + (x - ox + 1)) as usize]
                });
            }
        }
        Some(out)
    }

    /// マス `t` の区切りを 1 日に通る車の、ならした台数。区切りを端から端まで通る車を 1 台と数える。
    #[cfg(test)]
    fn cars_per_day(&self, t: TilePos) -> u32 {
        self.traffic
            .get(&cell_of(t))
            .map_or(0, |v| v / CELL_SIDE as u32)
    }
}

/// 建物の 1 マスが出す騒音と汚染。何も出さない建物は `None`。段階 1 を 1 倍、段階 5 を 2 倍とする。
fn building_emission(b: &Building) -> Option<[u32; 2]> {
    (b.zone.kind() == ZoneKind::Industrial)
        .then(|| [INDUSTRY_NOISE, INDUSTRY_POLLUTION].map(|v| v * (3 + u32::from(b.level)) / 4))
}

/// 1 日の交通量 `v`（台数 × マス）の区切りが出す騒音。
fn road_noise(v: u32) -> u32 {
    let per_point = CARS_PER_NOISE_POINT * CELL_SIDE as u32;
    (u64::from(v) * u64::from(POINT) / u64::from(per_point)).min(u64::from(ROAD_NOISE_CAP * POINT))
        as u32
}

/// マス `t` を囲む 4 つの区切りの値を、真ん中どうしの距離でつなぐ。
fn blend(t: TilePos, cell: impl Fn((i64, i64)) -> Reading) -> Reading {
    // マスの半分を単位にする。区切りの真ん中は CELL_SIDE、マスの真ん中は 1 だけ、それぞれの角から離れている。
    let step = 2 * CELL_SIDE as i64;
    let split = |v: i64| {
        let p = 2 * v + 1 - CELL_SIDE as i64;
        (p.div_euclid(step), p.rem_euclid(step) as u32)
    };
    let ((x, fx), (y, fy)) = (split(t.x), split(t.y));
    let full = step as u32;
    let corners = [
        ((x, y), (full - fx) * (full - fy)),
        ((x + 1, y), fx * (full - fy)),
        ((x, y + 1), (full - fx) * fy),
        ((x + 1, y + 1), fx * fy),
    ]
    .map(|(c, w)| (cell(c), w));
    let mix = |f: fn(&Reading) -> u8| {
        let sum: u32 = corners.iter().map(|(r, w)| u32::from(f(r)) * w).sum();
        (sum / (full * full)) as u8
    };
    Reading {
        noise: mix(|r| r.noise),
        pollution: mix(|r| r.pollution),
        green: mix(|r| r.green),
        bustle: mix(|r| r.bustle),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 地価は駅の近くほど高く、公園で上がり、発電所のそばで下がる。
    #[test]
    fn land_value_follows_the_neighborhood() {
        let read = |f: &[Facility], hubs: &[(TilePos, u32)], x| {
            let mut e = Environment::default();
            e.refresh(
                &Buildings::with_seed(1),
                f,
                Policies::default(),
                hubs,
                chunks(),
            );
            e.at(TilePos::new(x, 4)).land_value()
        };
        let base = BASE_LAND_VALUE as u8;
        let station = [(TilePos::new(8, 4), STATION_BUSTLE)];
        let (near, far) = (read(&[], &station, 9), read(&[], &station, 28));
        assert!(near > far && far > base, "{near} {far}");
        assert_eq!(read(&[], &station, 50), base);
        assert!(read(&[facility(ServiceKind::LargePark, 1, 1)], &[], 9) > base);
        assert!(read(&[facility(ServiceKind::PowerPlant, 1, 1)], &[], 9) < base);
    }

    #[test]
    fn earnings_follow_the_land_value() {
        let at = |bustle, pollution| Reading {
            bustle,
            pollution,
            ..Reading::default()
        };
        assert_eq!(at(0, 0).earnings_percent(), 95);
        assert_eq!(at(100, 0).earnings_percent(), 145);
        assert_eq!(at(0, 100).earnings_percent(), 70);
    }
    use crate::network::LaneMode;
    use crate::tile::TileRect;

    fn facility(kind: ServiceKind, x: i64, y: i64) -> Facility {
        let (w, d) = kind.size();
        let at = TilePos::new(x, y);
        Facility {
            kind,
            area: TileRect::from_corners(at, TilePos::new(x + w as i64 - 1, y + d as i64 - 1)),
            front: at,
            toward_road: (0, -1),
            entrance: None,
            level: 1,
        }
    }

    #[test]
    fn a_top_level_power_plant_pollutes_less() {
        let mut plant = facility(ServiceKind::PowerPlant, 0, 0);
        let at = TilePos::new(1, 1);
        let read = |f: Facility| with(&[f]).at(at);
        let first = read(plant);
        plant.level = 2;
        assert_eq!(read(plant), first);
        plant.level = 3;
        let top = read(plant);
        assert!(top.pollution * 2 < first.pollution, "{first:?} {top:?}");
        assert!(top.noise * 2 < first.noise, "{first:?} {top:?}");
    }

    /// 埋立地は、敷地の外まで汚す。清掃工場の脇は、ずっときれいである。
    #[test]
    fn a_landfill_pollutes_more_than_an_incinerator() {
        let read = |kind| {
            with(&[facility(kind, 0, 0)])
                .at(TilePos::new(-6, 2))
                .pollution
        };
        let (landfill, incinerator) = (read(ServiceKind::Landfill), read(ServiceKind::Incinerator));
        assert!(
            landfill >= 40 && incinerator * 3 < landfill,
            "{landfill} {incinerator}"
        );
    }

    #[test]
    fn policies_change_only_their_own_sources() {
        let plant = [facility(ServiceKind::PowerPlant, 1, 1)];
        let park = [facility(ServiceKind::SmallPark, 1, 1)];
        let read = |f: &[Facility], on: Option<Policy>| {
            let mut policies = Policies::default();
            if let Some(p) = on {
                policies.set(p, true);
            }
            let mut e = Environment::default();
            e.refresh(&Buildings::with_seed(1), f, policies, &[], chunks());
            e.at(TilePos::new(9, 4))
        };
        let (dirty, green) = (read(&plant, None), read(&park, None));
        for p in Policy::ALL {
            let (d, g) = (read(&plant, Some(p)), read(&park, Some(p)));
            if p == Policy::CleanIndustry {
                assert!(
                    d.noise < dirty.noise && d.pollution < dirty.pollution,
                    "{d:?}"
                );
            } else {
                assert_eq!(d, dirty, "{p:?}");
            }
            if p == Policy::ParkCare {
                assert!(g.green > green.green, "{g:?}");
            } else {
                assert_eq!(g, green, "{p:?}");
            }
        }
    }

    fn chunks() -> impl Iterator<Item = ChunkCoord> {
        (-1..=1).flat_map(|cy| (-1..=1).map(move |cx| ChunkCoord::new(cx, cy)))
    }

    fn with(facilities: &[Facility]) -> Environment {
        let mut e = Environment::default();
        e.refresh(
            &Buildings::with_seed(1),
            facilities,
            Policies::default(),
            &[],
            chunks(),
        );
        e
    }

    #[test]
    fn the_score_rises_with_green_and_falls_with_noise_and_pollution() {
        let r = |noise, pollution, green| {
            Reading {
                noise,
                pollution,
                green,
                bustle: 0,
            }
            .score()
        };
        assert_eq!(r(0, 0, 0), CLEAN_SCORE);
        assert_eq!(r(0, 0, 100), 100);
        assert_eq!(r(100, 0, 0), 25);
        assert_eq!(r(0, 100, 0), 10);
        assert_eq!(r(100, 100, 0), 0);
        assert_eq!(r(40, 20, 50), 60 + 20 - 14 - 10);
    }

    #[test]
    fn pollution_fades_with_distance_and_ends_at_the_radius() {
        // 敷地が 1 つの区切りにちょうど重なる発電所。チャンクの境目をまたいでも同じに弱まる
        let e = with(&[facility(ServiceKind::PowerPlant, 0, 0)]);
        let at = |x: i64, y: i64| e.at(TilePos::new(x, y));
        assert!(at(1, 1).pollution >= 60, "{:?}", at(1, 1));
        let mut last = at(2, 2);
        for x in 3..40 {
            let r = at(x, 2);
            assert!(r.pollution <= last.pollution && r.noise <= last.noise);
            assert_eq!(r, at(3 - x, 2), "左右で違う: {x}");
            assert_eq!(r, at(2, x), "縦横で違う: {x}");
            last = r;
        }
        assert!(at(10, 2).pollution > 0);
        assert_eq!(at(2 + POLLUTION_RADIUS as i64 + 4, 2), Reading::default());
        assert_eq!(at(2 + NOISE_RADIUS as i64 + 4, 2).noise, 0);
        assert_eq!(at(1, 1).green, 0);
    }

    #[test]
    fn parks_add_up_to_the_limit() {
        let park = ServiceKind::SmallPark.park().unwrap();
        let one = with(&[facility(ServiceKind::SmallPark, 1, 1)]);
        let near = one.at(TilePos::new(2, 2));
        assert_eq!(near.green, park.green);
        assert_eq!(near.score(), CLEAN_SCORE + 16);
        assert_eq!(one.at(TilePos::new(2 + 24, 2)).green, 0);
        let many: Vec<_> = (0..4)
            .map(|i| facility(ServiceKind::SmallPark, 1 + 2 * i, 1))
            .collect();
        assert_eq!(with(&many).at(TilePos::new(4, 2)).green, ENV_MAX);
        let large = with(&[facility(ServiceKind::LargePark, 1, 1)]);
        let r = ServiceKind::LargePark.park().unwrap().radius as i64;
        assert_eq!(large.at(TilePos::new(4 + r / 2 - 4, 4)).green, ENV_MAX);
        assert!(large.at(TilePos::new(4 + r - 6, 4)).green > 0);
    }

    /// 植物園の緑は、隣のチャンクの先まで届く。
    #[test]
    fn the_garden_reaches_beyond_the_next_chunk() {
        let mut e = Environment::default();
        e.refresh(
            &Buildings::with_seed(1),
            &[facility(ServiceKind::BotanicalGarden, 54, 1)],
            Policies::default(),
            &[],
            (0..=2).map(|cx| ChunkCoord::new(cx, 0)),
        );
        let (_, depth) = ServiceKind::BotanicalGarden.size();
        let at = |x| e.at(TilePos::new(x, 1 + depth as i64 / 2)).green;
        // 敷地の真ん中から、半分の 40 マスまではそのまま、80 マスで 0 になる。
        assert_eq!(at(59 + 32), ENV_MAX);
        assert!(at(59 + 72) > 0);
        assert_eq!(at(59 + 88), 0);
    }

    #[test]
    fn the_edge_of_the_owned_land_is_not_diluted() {
        // 買った土地の角の発電所。隣を買っていてもいなくても、発電所の脇の値は同じである
        let plant = [facility(ServiceKind::PowerPlant, 60, 60)];
        let refresh = |owned: &[ChunkCoord]| {
            let mut e = Environment::default();
            e.refresh(
                &Buildings::with_seed(1),
                &plant,
                Policies::default(),
                &[],
                owned.iter().copied(),
            );
            e
        };
        let alone = refresh(&[ChunkCoord::new(0, 0)]);
        let corner = TilePos::new(63, 63);
        assert_eq!(alone.at(corner), alone.at(TilePos::new(62, 62)));
        assert_eq!(
            alone.chunk_readings(ChunkCoord::new(0, 0)).unwrap()[CHUNK_AREA - 1],
            alone.at(corner)
        );
        let around: Vec<_> = (0..=1)
            .flat_map(|cy| (0..=1).map(move |cx| ChunkCoord::new(cx, cy)))
            .collect();
        let joined = refresh(&around).at(corner);
        let gap = alone.at(corner).pollution.abs_diff(joined.pollution);
        assert!(gap <= 10, "{:?} {joined:?}", alone.at(corner));
    }

    #[test]
    fn chunk_readings_match_the_reading_of_each_tile() {
        let e = with(&[
            facility(ServiceKind::PowerPlant, -3, 60),
            facility(ServiceKind::SmallPark, 63, 5),
        ]);
        for c in chunks() {
            let o = c.origin();
            let got = e.chunk_readings(c);
            for ly in 0..CHUNK_SIDE {
                for lx in 0..CHUNK_SIDE {
                    let t = TilePos::new(o.x + lx as i64, o.y + ly as i64);
                    let want = got
                        .as_ref()
                        .map_or(Reading::default(), |v| v[local_index(lx, ly)]);
                    assert_eq!(e.at(t), want, "{t:?}");
                }
            }
        }
        assert!(
            Environment::default()
                .chunk_readings(ChunkCoord::new(0, 0))
                .is_none()
        );
    }

    #[test]
    fn traffic_settles_at_the_daily_volume_and_fades_away() {
        let mut net = Network::new();
        let line = crate::network::Line::between(TilePos::new(0, 2), TilePos::new(40, 2)).unwrap();
        net.build_road(&line, crate::command::RoadKind::Small)
            .unwrap();
        let s = LinkId {
            segment: net.segments_through(TilePos::new(0, 2))[0],
            dir: Dir::Forward,
            mode: LaneMode::Car,
        };
        let mut e = Environment::default();
        // 時間帯ごとに 20 台が通る道路。1 日では 1,920 台になる
        for _ in 0..u32::from(TIME_BANDS) * 10 {
            e.count_traffic(&net, [(s, 20)].into_iter(), |c| c.cx == 0);
        }
        let cars = e.cars_per_day(TilePos::new(20, 2));
        assert!((1_880..=1_920).contains(&cars), "{cars}");
        e.refresh(
            &Buildings::with_seed(1),
            &[],
            Policies::default(),
            &[],
            chunks(),
        );
        let beside = e.at(TilePos::new(20, 5)).noise;
        assert!((60..=95).contains(&beside), "{beside}");
        assert_eq!(e.at(TilePos::new(20, 20)).noise, 0);
        assert_eq!(e.at(TilePos::new(20, 5)).pollution, 0);
        // 静かな舗装は、道路の騒音を減らす
        let mut quiet = Policies::default();
        quiet.set(Policy::QuietRoads, true);
        e.refresh(&Buildings::with_seed(1), &[], quiet, &[], chunks());
        let calmer = e.at(TilePos::new(20, 5)).noise;
        assert!(
            (beside / 3..=beside / 2).contains(&calmer),
            "{beside} {calmer}"
        );
        for _ in 0..u32::from(TIME_BANDS) * 20 {
            e.count_traffic(&net, [].into_iter(), |_| true);
        }
        assert!(e.traffic.is_empty());
        e.refresh(
            &Buildings::with_seed(1),
            &[],
            Policies::default(),
            &[],
            chunks(),
        );
        assert!(e.chunks.is_empty());
        // 買っていない土地の交通は数えない
        e.count_traffic(&net, [(s, 20)].into_iter(), |_| false);
        assert!(e.traffic.is_empty());
    }
}
