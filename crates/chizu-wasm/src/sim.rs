//! Worker が持つシミュレーションの本体。実時間は持たず、進める tick 数は呼び出し側が決める。

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use chizu_core::building::{DemandFactorKind, demand_factors, zone_demand};
use chizu_core::policy::Policy;
use chizu_core::record::RecordError;
use chizu_core::service::building_demand;
use chizu_core::world::economy::{
    Unlock, chunk_slots, milestone_population, milestone_rewards, unlocks,
};
use chizu_core::world::growth::GROWTH_INTERVAL;
use chizu_core::world::happiness_causes::HappinessCause;
use chizu_core::zone::ZONE_DEPTH;
use chizu_core::{
    ApplyOutcome, BuildingId, CHUNK_AREA, CHUNK_SIDE, ChunkCoord, Command, CommandLog, DenyReason,
    Dir, GameTime, Heading, Layer, Line, LineFinance, LineId, NodeControl, RouteBlock, SegmentId,
    SegmentKind, ServiceKind, SiteBlock, SitePreview, StateHasher, TerrainTiles, Tick, TilePos,
    TileRect, TileUse, World, Zone, terrain,
};

use crate::rail_course::RailCourse;
use crate::snapshot::{Header, Mover, TripleBuffer};
use crate::undo::{History, Moved, Step};

/// [`Sim::overview`] が返す数のうち、固定の並びの個数。そのあとに止まっている道路網の並びが続く。画面の側の `OVERVIEW_LENGTH` と合わせる。
pub const OVERVIEW_LENGTH: usize = 33;

/// [`Sim::goals`] が分野 1 つに並べる数の個数。画面の側の `GOAL_LENGTH` と合わせる。
const GOAL_LENGTH: usize = 10;

/// [`Sim::overview`] のうち、駐車場の点数の平均の位置。次が環境の点数で、そのあとに土地の値段、買ったチャンクの数、公共サービスの点数が続く。
#[cfg(test)]
const PARKING_AT: usize = OVERVIEW_LENGTH - 12;

/// [`Sim::carless`] が返す数のうち、固定の並びの個数。そのあとに世帯の多い区切りの並びが続く。画面の側の `CARLESS_FIXED` と合わせる。
pub const CARLESS_FIXED: usize = 6;

/// [`Sim::carless`] が並べる、世帯の多い区切りの数の上限。
pub const CARLESS_AREAS: usize = 10;

/// [`Sim::rail_stats`] の先頭の見出しの数と、駅 1 つ、路線 1 本の数の個数。画面の側の `RAIL_STATS_*` と合わせる。
pub const RAIL_STATS_HEADER: usize = 4;
pub const RAIL_STATS_STATION: usize = 18;
pub const RAIL_STATS_LINE: usize = 14;

/// [`Sim::city_stats`] が返す数のうち、固定の並びの個数。そのあとに需要の内訳が続く。
/// 画面の側は `city-stats-layout.json` から読むので、変えたら `CHIZU_UPDATE_LAYOUT=1 cargo test -p chizu-wasm` で書き直す。
pub const CITY_STATS_FIXED: usize = 31;

/// 画面の側が読む、街の数字の並びと、需要の要因と幸福度が下がる理由の番号の表。
pub fn city_stats_layout_json() -> String {
    let kinds: Vec<String> = DemandFactorKind::ALL
        .iter()
        .map(|k| format!("    \"{}\": {}", k.name(), *k as u8))
        .collect();
    let causes: Vec<String> = HappinessCause::ALL
        .iter()
        .map(|c| format!("    \"{}\": {}", c.name(), *c as u8))
        .collect();
    format!(
        "{{\n  \"fixedLength\": {CITY_STATS_FIXED},\n  \"zones\": 4,\n  \"factorKinds\": {{\n{}\n  }},\n  \"happinessCauses\": {{\n{}\n  }}\n}}\n",
        kinds.join(",\n"),
        causes.join(",\n")
    )
}

/// 画面の側が読む、人口のマイルストーンで使えるようになるものの一覧。段階の小さい順に並ぶ。
pub fn unlocks_json() -> String {
    let rows: Vec<String> = unlocks()
        .into_iter()
        .map(|(milestone, unlock)| {
            let what = match unlock {
                Unlock::FacilityLevel(level) => {
                    format!("\"kind\": \"facilityLevel\", \"level\": {level}")
                }
                Unlock::Policy(p) => format!("\"kind\": \"policy\", \"policy\": \"{p:?}\""),
                Unlock::Landmark(k) => format!(
                    "\"kind\": \"landmark\", \"service\": \"{k:?}\", \"population\": {}",
                    milestone_population(milestone)
                ),
            };
            format!("  {{ \"milestone\": {milestone}, {what} }}")
        })
        .collect();
    format!("[\n{}\n]\n", rows.join(",\n"))
}

/// 火事を消し止める割合を求め直す時の区切り。道路網の版、施設の数、時である。
type CoverKey = (u64, usize, u64, u64);

pub struct Sim {
    world: World,
    log: CommandLog,
    paused: bool,
    snapshot: TripleBuffer,
    /// 適用したが、まだ画面に渡していない結果。
    reports: Vec<Report>,
    /// 道路網が変わって、区画を塗れるマスが変わりうるチャンクに足していく数。画面向けの版に混ぜる。
    near_road_changes: BTreeMap<ChunkCoord, u32>,
    /// チャンクごとの、辺の近くの建物と施設のマスの控え。`(チャンクの版, 署名)` で、版が変わったときだけ計算し直す。
    edge_signatures: BTreeMap<ChunkCoord, (u32, u64)>,
    /// 移動体を描く範囲。画面だけが決め、中核には渡さない。`None` なら移動体を書かない。
    mover_view: Option<TileRect>,
    /// 最後に集めた移動体と、その基準のチャンク。
    movers: Vec<Mover>,
    movers_base: ChunkCoord,
    /// 公開のたびに集め直す列車の車両と、その基準のチャンク。範囲によらず全部書く。
    cars: Vec<Mover>,
    cars_base: ChunkCoord,
    /// ホームごとの、列車から降りた人の数。描画のためだけに数え、状態には入れない。
    alighting: crate::alighting::Alighting,
    /// その前の回に集めた移動体。集め直すたびに `movers` と入れ替える。
    movers_before: Vec<Mover>,
    /// 移動体を描くために覚えておく、車ごとの覚え書きと道筋。描画のためだけに覚え、状態には入れない。
    mover_memory: crate::movers::Memory,
    /// `movers` を集めたときの（tick、記録の件数、範囲、記録に入らない操作の回数）。どれも変わらなければ集め直さない。
    movers_key: Option<(Tick, usize, Option<TileRect>, u32)>,
    /// 記録に入らない操作（開発用の道具）をした回数。1 回でもあれば、記録を再生しても同じ状態にならない。
    unrecorded_ops: u32,
    /// 建物の表の版の控え。`(記録の件数, 建つ・育つが走った回数, 版)` で、前の 2 つが変わったときだけ計算し直す。
    buildings_version: Cell<Option<(usize, u64, f64)>>,
    /// 街の数字の電気と水道の分の控え。`(供給の版, 値)` で、版が変わったときだけ計算し直す。
    utility_cache: Cell<Option<(u64, [f64; 17])>>,
    /// 燃えている建物の、消し止める割合の控え。`((道路網の版, 施設の数, 時), 割合)` で、画面に何度も送る値を、
    /// 街じゅうの消防をたどって毎回求め直さないためにある。
    fire_covers: std::cell::RefCell<(CoverKey, BTreeMap<BuildingId, u8>)>,
    /// 線路と駅の版。線路や駅を変えうるコマンドを受けるたびに上げる。画面向けで、状態には入れない。
    rail_revision: u64,
    /// 線路の曲線と列車の道筋。描画のためだけに求める。`rail_course_key` のどれかが変わったときに求め直し、
    /// 中身が変わったときだけ `rail_course_version` を上げる。
    rail_course: RailCourse,
    rail_course_key: Option<((u64, u64), u64)>,
    rail_course_version: u64,
    /// バスの路線が通る道の控え。`(線路と駅の版, 道)` で、版が変わったときだけ求め直す。
    bus_routes: std::cell::RefCell<Option<(u64, crate::buses::Routes)>>,
    /// 欄を開いている道路の、変えられる向きの控え。`((道路網の版, 区間), 向き)` で、どちらかが変わったときだけ求め直す。
    road_ways: Cell<Option<((u64, SegmentId), crate::inspect_road::Ways)>>,
    /// 取り消しとやり直しのための控え。状態にも保存データにも入れない。
    history: History,
    /// 取り消しとやり直しで街を差し替えた回数。中核の版は差し替えると前の値に戻りうるので、画面向けの版に混ぜる。
    epoch: u32,
}

/// 記録したコマンドを適用した結果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub seq: u64,
    pub outcome: ApplyOutcome,
    /// 画面に添える文。断った理由か、塗り残しの理由か、施設を置いて消えた建物の数。
    pub note: Option<String>,
    /// 路線を引けなかったときの、線路が途切れた所か、向きを変えないと通れない所。
    pub route_block: Option<RouteBlock>,
}

/// 路線 `id` の `[運賃, 自分の運賃を決めているか（0 か 1）, 直近 24 時間の運賃の収入, 1 日の維持費, 直近 24 時間に乗った人]`。
pub(crate) fn line_money(world: &World, finances: &[LineFinance], id: LineId) -> [f64; 5] {
    let rail = world.rail();
    let money = finances.iter().find(|f| f.line == id);
    let [fares, upkeep] = money.map_or([0; 2], |f| [f.fares.0, f.upkeep.0]);
    [
        f64::from(rail.fares().of(id)),
        f64::from(u8::from(rail.fares().own(id).is_some())),
        fares as f64,
        upkeep as f64,
        rail.ride_tally().line_last_day(id, world.tick()).0 as f64,
    ]
}

impl Sim {
    pub fn new(seed: u64) -> Sim {
        Sim::from_parts(World::new(seed), CommandLog::new())
    }

    /// 記録をすべて適用し終えた `world` から作る。保存データを読み込んだときに使う。
    pub(crate) fn from_parts(world: World, log: CommandLog) -> Sim {
        let mut sim = Sim {
            world,
            log,
            paused: false,
            snapshot: TripleBuffer::new(),
            reports: Vec::new(),
            near_road_changes: BTreeMap::new(),
            mover_view: None,
            movers: Vec::new(),
            movers_base: ChunkCoord::default(),
            cars: Vec::new(),
            cars_base: ChunkCoord::default(),
            alighting: crate::alighting::Alighting::default(),
            movers_before: Vec::new(),
            mover_memory: crate::movers::Memory::default(),
            movers_key: None,
            unrecorded_ops: 0,
            buildings_version: Cell::new(None),
            utility_cache: Cell::new(None),
            fire_covers: std::cell::RefCell::default(),
            rail_revision: 0,
            rail_course: RailCourse::default(),
            rail_course_key: None,
            rail_course_version: 0,
            bus_routes: std::cell::RefCell::new(None),
            road_ways: Cell::new(None),
            history: History::default(),
            epoch: 0,
            edge_signatures: BTreeMap::new(),
        };
        sim.note_edge_changes();
        sim
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn log(&self) -> &CommandLog {
        &self.log
    }

    #[cfg(test)]
    pub(crate) fn alighting(&self) -> &crate::alighting::Alighting {
        &self.alighting
    }

    pub fn snapshot(&self) -> &TripleBuffer {
        &self.snapshot
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// 一時停止は tick を進めないだけなので、記録しない。
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// 検証したコマンドを、いまの tick（まだ `step` していない tick）に記録し、その場で適用する。
    ///
    /// tick T の状態は tick が T 以下のコマンドを適用したものなので、`chizu_core::replay` で
    /// T tick 進めた状態と、ここで受けてすぐ適用した状態は一致する。
    /// 一時停止のあいだも tick T のままなので、止めたまま建てられる。
    pub fn submit(&mut self, command: Command) -> Result<u64, RecordError> {
        command.validate().map_err(RecordError::Invalid)?;
        let before = self.history.before(&self.world, &self.log, &command);
        let seq = self.log.record(self.world.tick(), command)?;
        let touched = self.lines_touched_by(&command);
        let site = if let Command::PlaceBuilding { kind, at, rotation } = command {
            Some(self.world.site_preview(kind, at, rotation))
        } else {
            None
        };
        // 道路が変わると、バスの路線は通る道が変わるか、なくなる。駅は出入口が付くか、なくなる。
        let rail = self.world.rail();
        let follows_roads = rail.bus_lines().next().is_some() || rail.stations().next().is_some();
        let outcome = self.world.apply_recorded(seq, &command);
        if matches!(
            command,
            Command::BuildRail { .. }
                | Command::BuildElevatedRail { .. }
                | Command::Bulldoze { .. }
                | Command::PlaceBuilding { .. }
                | Command::CreateLine { .. }
                | Command::ExtendLine { .. }
                | Command::InsertLineStation { .. }
                | Command::RemoveLine { .. }
                | Command::SetLineTrains { .. }
                | Command::CreateBusLine { .. }
                | Command::ExtendBusLine { .. }
                | Command::MoveBusStop { .. }
                | Command::InsertBusStop { .. }
                | Command::RemoveBusStop { .. }
        ) || follows_roads
            && matches!(
                command,
                Command::BuildRoad { .. }
                    | Command::UpgradeRoad { .. }
                    | Command::SetOneWay { .. }
                    | Command::SetCrosswalk { .. }
                    | Command::SetTurnLane { .. }
            )
        {
            self.rail_revision += 1;
        }
        if outcome == ApplyOutcome::Applied {
            self.mark_near_road_changes(&touched);
            // 隣のチャンクを買うと、辺の近くの塗れるマスが変わる。
            if let Command::BuyChunk { coord } = command {
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let n = ChunkCoord::new(
                            coord.cx.saturating_add(dx),
                            coord.cy.saturating_add(dy),
                        );
                        if (dx, dy) != (0, 0) && self.world.chunk(n).is_some() {
                            let c = self.near_road_changes.entry(n).or_insert(0);
                            *c = c.wrapping_add(1);
                        }
                    }
                }
            }
        }
        self.note_edge_changes();
        if let Some(before) = before
            && matches!(
                outcome,
                ApplyOutcome::Applied | ApplyOutcome::AppliedPartly(_)
            )
        {
            self.history.push(before);
        }
        let site = site.unwrap_or_default();
        let route_block = (outcome == ApplyOutcome::Denied(DenyReason::RailNoRoute))
            .then(|| self.world.rail().route_block(&command))
            .flatten();
        let note = match outcome {
            ApplyOutcome::Applied => demolished_text(&site),
            ApplyOutcome::Denied(DenyReason::RailNoRoute) => {
                Some(route_block_text(route_block.as_ref()).to_string())
            }
            ApplyOutcome::Denied(reason) | ApplyOutcome::AppliedPartly(reason) => {
                Some(deny_text_on(reason, &site))
            }
            ApplyOutcome::Rejected | ApplyOutcome::NotImplemented => None,
        };
        self.reports.push(Report {
            seq,
            outcome,
            note,
            route_block,
        });
        Ok(seq)
    }

    /// 次に取り消す操作と、次にやり直す操作の、種類と移る先の tick。なければ `None` である。
    pub fn next_steps(&self) -> (Option<Step>, Option<Step>) {
        (self.history.next_undo(), self.history.next_redo())
    }

    /// 最後の操作を取り消し、街をその直前に戻す。取り消した操作の種類を返す。
    /// 時刻も戻る。速度と一時停止はいまのままにする。
    pub fn undo(&mut self) -> Option<&'static str> {
        let moved = self.history.undo(&self.world, &self.log)?;
        Some(self.replace(moved))
    }

    /// 最後に取り消した操作をやり直し、街を取り消す直前に戻す。やり直した操作の種類を返す。
    pub fn redo(&mut self) -> Option<&'static str> {
        let moved = self.history.redo(&self.log)?;
        Some(self.replace(moved))
    }

    /// 取り消しとやり直しで街を差し替えた回数。
    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    /// 街と記録を差し替え、前の街から求めた控えを捨てる。
    fn replace(&mut self, moved: Moved) -> &'static str {
        let speed = self.world.speed();
        let before = std::mem::replace(&mut self.world, moved.world);
        self.log = moved.log;
        self.epoch = self.epoch.wrapping_add(1);
        self.rail_revision += 1;
        // どちらかの街でメモリにあるチャンクの版を、どちらの街でも使ったことのない値にする。
        let coords: BTreeSet<ChunkCoord> = before
            .chunks()
            .chain(self.world.chunks())
            .map(|c| c.coord())
            .chain(self.near_road_changes.keys().copied())
            .collect();
        for coord in coords {
            let n = self.near_road_changes.entry(coord).or_insert(0);
            *n = n.wrapping_add(1);
        }
        self.edge_signatures.clear();
        self.note_edge_changes();
        self.buildings_version.set(None);
        self.utility_cache.set(None);
        self.fire_covers.take();
        // 時刻が同じなら移動体の位置も同じなので、前に描いたものを使い続ける。
        let same_tick = before.tick() == self.world.tick();
        self.movers_key = None;
        self.mover_memory.world_replaced(same_tick);
        if !same_tick {
            self.movers.clear();
        }
        if self.world.speed() != speed {
            self.submit(Command::SetSimSpeed { speed })
                .expect("速度のコマンドを記録できない");
        }
        moved.kind
    }

    /// 中核の版に、街を差し替えた回数を混ぜる。JS の数で誤差なく表せるよう、回数は下位 20 ビットだけを使う。
    pub(crate) fn screen_version(&self, version: u64) -> u64 {
        (u64::from(self.epoch) & ((1 << 20) - 1)) << 32 | (version & u64::from(u32::MAX))
    }

    /// チャンクの版。メモリに置いていないチャンクは、種から作ったばかりのチャンクと同じ 0 を返す。
    pub fn chunk_version(&self, coord: ChunkCoord) -> u32 {
        self.world.chunk(coord).map_or(0, |c| c.version())
    }

    pub fn chunk_owned(&self, coord: ChunkCoord) -> bool {
        self.world.is_owned(coord)
    }

    /// 買った土地のチャンクの `[cx, cy]` の並び。画面は見えたことのあるチャンクしか持たないので、これで買える土地を挙げる。
    pub fn owned_chunks(&self) -> Vec<i32> {
        self.world
            .chunks()
            .filter(|c| c.owned())
            .flat_map(|c| [c.coord().cx, c.coord().cy])
            .collect()
    }

    /// チャンクのマスを 1 マス 1 バイトで、行ごとに並べて返す。ビットの意味は [`TILE_WATER`] などにある。
    /// メモリに置いていないチャンクは、種から地形を作って返す。中核の状態は変えない。
    ///
    /// 区画を塗れるかは、隣のチャンクの道路にも左右される。チャンクの版だけでは変わったことが
    /// 分からないので、画面に送るかどうかは [`Sim::chunk_tiles_version`] で見分ける。
    pub fn chunk_tiles(&self, coord: ChunkCoord) -> Vec<u8> {
        let Some(chunk) = self.world.chunk(coord) else {
            return encode_terrain(&terrain(self.world.seed(), coord));
        };
        let mut tiles = encode_terrain(chunk.terrain());
        let Some(layer) = chunk.layer(Layer::Ground) else {
            return tiles;
        };
        let side = CHUNK_SIDE as i64;
        let min = TilePos::new(i64::from(coord.cx) * side, i64::from(coord.cy) * side);
        let max = TilePos::new(min.x + side - 1, min.y + side - 1);
        let near = chunk
            .owned()
            .then(|| self.world.buildable_mask(TileRect { min, max }, None));
        for (i, tile) in tiles.iter_mut().enumerate() {
            let road = matches!(layer.occupancy[i], TileUse::Road | TileUse::Crossing);
            if road {
                *tile |= TILE_ROAD;
            }
            if layer.occupancy[i] == TileUse::Building {
                *tile |= TILE_BUILDING;
            }
            if let Some(zone) = layer.zone[i] {
                *tile |= (zone as u8) << TILE_ZONE_SHIFT;
            }
            let zonable = near.as_ref().is_some_and(|n| n[i]) && !road && *tile & TILE_WATER == 0;
            if zonable {
                *tile |= TILE_ZONABLE;
            }
        }
        tiles
    }

    /// [`Sim::chunk_tiles`] の中身が変わったかを見分ける版。チャンクの版と、そのチャンクの近くで
    /// 道路網が変わった回数から作る。JS の数で誤差なく表せるよう、回数は下位 21 ビットだけを使う。
    pub fn chunk_tiles_version(&self, coord: ChunkCoord) -> f64 {
        let changes = self.near_road_changes.get(&coord).copied().unwrap_or(0);
        let changes = changes & ((1 << 21) - 1);
        f64::from(self.chunk_version(coord)) * f64::from(1_u32 << 21) + f64::from(changes)
    }

    /// コマンドが道路網を変えるなら、変わりうる区間の直線。適用する前に呼ぶ。
    /// ブルドーザは、長方形にかかる区間をすべて挙げる（消えない高速道路も含むが、多めに数えるだけである）。
    fn lines_touched_by(&self, command: &Command) -> Vec<Line> {
        match *command {
            Command::BuildRoad { from, to, .. } => Line::between(from, to).into_iter().collect(),
            Command::Bulldoze { area } => {
                let network = self.world.network();
                let (Some(c0), Some(c1)) = (area.min.chunk(), area.max.chunk()) else {
                    return Vec::new();
                };
                let mut ids = BTreeSet::new();
                for cy in c0.cy..=c1.cy {
                    for cx in c0.cx..=c1.cx {
                        ids.extend(network.segments_in_chunk(ChunkCoord::new(cx, cy)));
                    }
                }
                ids.into_iter()
                    .filter_map(|id| network.segment_line(id))
                    .filter(|l| l.tiles().any(|t| rect_contains(area, t)))
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// 直線の各マスから `ZONE_DEPTH` 以内にかかる、メモリにあるチャンクの画面向けの版を上げる。
    /// メモリにない（買っていない）チャンクには塗れるマスがないので、道路網に左右されない。
    fn mark_near_road_changes(&mut self, lines: &[Line]) {
        let mut coords = BTreeSet::new();
        for line in lines {
            for t in line.tiles() {
                for (dx, dy) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
                    let corner = TilePos::new(
                        t.x.saturating_add(dx * ZONE_DEPTH),
                        t.y.saturating_add(dy * ZONE_DEPTH),
                    );
                    coords.extend(corner.chunk());
                }
            }
        }
        for coord in coords {
            if self.world.chunk(coord).is_some() {
                let n = self.near_road_changes.entry(coord).or_insert(0);
                *n = n.wrapping_add(1);
            }
        }
    }

    /// 一時停止していなければ `ticks` だけ進める。コマンドは受けたときに適用してあるので、tick を進めるだけである。
    pub fn advance(&mut self, ticks: u32) {
        if self.paused {
            return;
        }
        for _ in 0..ticks {
            self.alighting.before_step(&self.world);
            self.world.step();
            self.alighting.after_step(&self.world);
        }
        let speed = self.world.speed().ticks_per_second();
        self.history.advanced(ticks, speed, self.world.tick());
        self.note_edge_changes();
    }

    /// 辺の近く（`ZONE_DEPTH` マス以内）の建物か施設のマスが変わったチャンクの、隣のチャンクの画面向けの版を上げる。
    /// 区画を塗れるかは隣のチャンクのマスまでたどるので、そのチャンクの版だけでは古い案内が残る。
    /// 道路は `mark_near_road_changes` が見るので、ここでは建物と施設のマスだけを見る。
    fn note_edge_changes(&mut self) {
        let side = CHUNK_SIDE;
        let depth = ZONE_DEPTH as usize;
        let mut changed = Vec::new();
        for chunk in self.world.chunks() {
            let coord = chunk.coord();
            let version = chunk.version();
            if self.edge_signatures.get(&coord).map(|e| e.0) == Some(version) {
                continue;
            }
            let Some(layer) = chunk.layer(Layer::Ground) else {
                continue;
            };
            let mut sig = 0_u64;
            for (i, u) in layer.occupancy.iter().enumerate() {
                let (x, y) = (i % side, i / side);
                let edge = x < depth || y < depth || x >= side - depth || y >= side - depth;
                if edge && matches!(u, TileUse::Building | TileUse::Facility) {
                    sig = sig
                        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                        .wrapping_add((i as u64) << 2 | *u as u64);
                }
            }
            let before = self.edge_signatures.insert(coord, (version, sig));
            if before.is_some_and(|b| b.1 != sig) {
                changed.push(coord);
            }
        }
        for coord in changed {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let n =
                        ChunkCoord::new(coord.cx.saturating_add(dx), coord.cy.saturating_add(dy));
                    if (dx, dy) != (0, 0) && self.world.chunk(n).is_some() {
                        let c = self.near_road_changes.entry(n).or_insert(0);
                        *c = c.wrapping_add(1);
                    }
                }
            }
        }
    }

    /// まだ渡していない結果を、適用した順に取り出す。
    pub fn take_reports(&mut self) -> Vec<Report> {
        std::mem::take(&mut self.reports)
    }

    /// 道路網の版。画面は、この値が変わったときだけ道路の形を受け取り直す。
    pub fn network_version(&self) -> u64 {
        self.screen_version(self.world.network().version())
    }

    /// 道路の区間を、1 本につき `[a の x, a の y, b の x, b の y, 種類, 車の通る向き]` の 6 つの数で返す。
    /// 種類は [`segment_kind_code`] の番号、車の通る向きは [`flow_code`] の番号である。
    /// 座標はマスの座標で、JS の数で誤差なく表せる範囲にある。
    pub fn road_segments(&self) -> Vec<f64> {
        let network = self.world.network();
        let mut out = Vec::new();
        for (id, segment) in network.segments() {
            let line = network.segment_line(id).expect("区間の直線がない");
            let end = line.end();
            out.extend(
                [line.start.x, line.start.y, end.x, end.y]
                    .map(|v| v as f64)
                    .into_iter()
                    .chain([
                        f64::from(segment_kind_code(segment.kind)),
                        f64::from(flow_code(network.one_way(id))),
                    ]),
            );
        }
        out
    }

    /// 信号の腕を、1 本につき `[ノードの x, ノードの y, 腕の向きの x, 腕の向きの y, 灯火]` の 5 つの数で返す。
    /// 腕の向きはノードから出ていく 1 歩で、灯火は `Light` の値（0 が青、1 が黄、2 が赤）である。
    /// 車が出ていくだけの一方通行の腕は入れない。灯火は、直前に進めた tick に効いた段階を表す。ノードの ID、区間の ID の順に並べる。
    pub fn signal_lights(&self) -> Vec<f64> {
        let net = self.world.network();
        let lights = self.world.trips().lights();
        let mut out = Vec::new();
        for (id, node) in net.nodes() {
            if node.control != NodeControl::Signal {
                continue;
            }
            let t = node.tile();
            for ((dx, dy), light) in lights.arm_lights(net, id) {
                // 車が出ていくだけの一方通行の腕には、灯火を見る車がいない
                let leaves = Heading::of_step((dx, dy))
                    .and_then(|h| net.arm_segment(id, h))
                    .is_some_and(|s| {
                        let away = net.segment(s).is_some_and(|row| row.a == id);
                        net.one_way(s).is_some_and(|d| (d == Dir::Forward) == away)
                    });
                if leaves {
                    continue;
                }
                out.extend([t.x, t.y, dx, dy].map(|v| v as f64));
                out.push(f64::from(light as u8));
            }
        }
        out
    }

    /// ノードを、1 つにつき `[x, y, つながる区間の数, 外の世界か（0 か 1）, 横断歩道を外した腕]` の 5 つの数で返す。
    /// 横断歩道を外した腕は、腕の向き（`Heading` の値）のビットを立てた数である。
    pub fn road_nodes(&self) -> Vec<f64> {
        let mut out = Vec::new();
        for (_, node) in self.world.network().nodes() {
            let t = node.tile();
            out.extend([
                t.x as f64,
                t.y as f64,
                node.segments.len() as f64,
                f64::from(u8::from(node.outside)),
                f64::from(node.no_crosswalk),
            ]);
        }
        out
    }

    pub fn set_mover_view(&mut self, view: Option<TileRect>) {
        self.mover_view = view.filter(|v| v.is_ordered());
    }

    /// 開発用に、記録に入れずに歩く人を出す。出せた人数を返す。
    /// 出せなくても経路探索の作り直しなどで状態が変わりうるので、記録に入らない操作として数える。
    pub fn spawn_dev_walks(&mut self, from: TilePos, to: TilePos, count: u32) -> u32 {
        self.unrecorded_ops = self.unrecorded_ops.saturating_add(1);
        self.history.clear();
        crate::movers::spawn_dev_walks(&mut self.world, from, to, count)
    }

    /// 記録に入らない操作をしたか。したなら、記録を再生しても同じ状態にならない。
    pub fn has_unrecorded_ops(&self) -> bool {
        self.unrecorded_ops > 0
    }

    /// 見える範囲の移動体を集め直す。tick、記録、範囲、記録に入らない操作のどれも変わっていなければ前の結果を使う。
    pub fn collect_movers(&mut self) {
        let key = (
            self.world.tick(),
            self.log.len(),
            self.mover_view,
            self.unrecorded_ops,
        );
        if self.movers_key == Some(key) {
            return;
        }
        self.movers_key = Some(key);
        match self.mover_view {
            Some(v) => {
                // 前の回の結果を残しておき、網が変わった直後の歩く人を前に描いた位置に描くのに使う。
                core::mem::swap(&mut self.movers, &mut self.movers_before);
                let before = crate::movers::Before {
                    out: &self.movers_before,
                    base: self.movers_base,
                };
                self.movers_base = crate::movers::visible_movers(
                    &self.world,
                    v,
                    &mut self.movers,
                    &mut self.mover_memory,
                    before,
                );
            }
            None => {
                self.movers.clear();
                self.movers_base = ChunkCoord::default();
            }
        }
    }

    /// 前に渡してから新しく求めた、車を描く道筋（`car_path::Paths::take` の並び）。
    pub fn take_mover_paths(&mut self) -> Vec<f64> {
        self.mover_memory.paths.take()
    }

    /// 建物の表の版。建物が建つ、消える、段階が上がるたびに変わる。表の状態ハッシュの下位 52 ビットを使う。
    /// 施設も、建物の供給の有無も含む。
    ///
    /// 建物の表が変わるのは、コマンドを適用したときと、建つ・育つが走る tick（`GROWTH_INTERVAL` の倍数）と、
    /// その次の tick だけである。次の tick の頭では、建つ・育つで変わった需要に合わせて供給を判定し直す。
    /// 表全体のハッシュは重いので、そのどれかが起きたときだけ計算し直す。
    pub fn buildings_version(&self) -> f64 {
        let key = (self.log.len(), self.growth_runs());
        if let Some((commands, growth, version)) = self.buildings_version.get()
            && (commands, growth) == key
        {
            return version;
        }
        let version = self.buildings_hash();
        self.buildings_version.set(Some((key.0, key.1, version)));
        version
    }

    /// 建物と施設の表の状態ハッシュの下位 52 ビット。
    fn buildings_hash(&self) -> f64 {
        let mut h = StateHasher::new();
        h.write(self.world.buildings());
        h.write(self.world.facilities());
        h.write(self.world.rail());
        (h.finish() & ((1 << 52) - 1)) as f64
    }

    /// これまでに進めた tick のうち、建物の表が変わりうる tick の数。`GROWTH_INTERVAL` で割った余りが
    /// 0（建つ・育つ）か 1（供給の判定し直し）の tick を数える。
    fn growth_runs(&self) -> u64 {
        let ticks = self.world.tick().0;
        ticks.div_ceil(GROWTH_INTERVAL) + ticks.saturating_sub(1).div_ceil(GROWTH_INTERVAL)
    }

    /// 建物を、1 つにつき `[min の x, min の y, max の x, max の y, 区画の種類, 段階, 供給]` の 7 つの数で返す。
    /// 区画の種類は `Zone` の番号（高密度の住宅は 1、低密度の住宅は 5）、供給は電気が届いていれば 1、水道が届いていれば 2 を足した値である。
    pub fn buildings(&self) -> Vec<f64> {
        let mut out = Vec::new();
        for (_, b) in self.world.buildings().iter() {
            let a = b.area;
            out.extend([a.min.x, a.min.y, a.max.x, a.max.y].map(|v| v as f64));
            let supply = u8::from(b.supply.power) + 2 * u8::from(b.supply.water);
            out.extend([b.zone as u8, b.level, supply].map(f64::from));
        }
        out
    }

    /// 切り欠いた駐車場の形を、切り欠く建物の分と、共同の駐車場の分だけ返す。並びは [`crate::lots::encode`] にある。
    /// 間口のどちらの端に寄せるかは道路網で変わるので、版は建物の表と道路網の両方で決まる。
    pub fn lots(&self) -> Vec<f64> {
        let net = self.world.network();
        let mut out = crate::lots::encode(
            net,
            self.world.seed(),
            self.world.buildings().iter().map(|(_, b)| b),
        );
        out.extend(crate::lots::encode_facilities(
            net,
            self.world.facilities().iter(),
        ));
        out
    }

    /// 停めてある車の台数を、駐車場のある建物の分だけ返す。並びは [`crate::lots::encode_parked`] にある。
    /// 台数は毎 tick 変わるので、画面へは三重バッファの外で、およそ 1 秒に 1 回送る。
    pub fn parked(&self) -> Vec<f64> {
        crate::lots::encode_parked(&self.world)
    }

    /// 施設を `at` に置く敷地の様子を、向き 0〜3 の順に返す。状態は変えない。向きごとに
    /// `[家をなくす世帯の数, 置けないマスの数, 消える建物の数, 置けないマスごとの x, y, 消える建物ごとの min の x, y, max の x, y]`。
    pub fn service_sites(&self, kind: ServiceKind, at: TilePos) -> [Vec<f64>; 4] {
        [0, 1, 2, 3].map(|r| {
            let site = self.world.site_preview(kind, at, r);
            let mut out = vec![
                site.displaced_households as f64,
                site.blocked.len() as f64,
                site.buildings.len() as f64,
            ];
            out.extend(
                site.blocked
                    .iter()
                    .flat_map(|(t, _)| [t.x as f64, t.y as f64]),
            );
            for b in &site.buildings {
                out.extend([b.min.x, b.min.y, b.max.x, b.max.y].map(|v| v as f64));
            }
            out
        })
    }

    /// 施設を `at` に置けない理由の文を、向き 0〜3 の順に返す。置ける向きは `None`。状態は変えない。
    pub fn service_deny_texts(&self, kind: ServiceKind, at: TilePos) -> [Option<String>; 4] {
        [0, 1, 2, 3].map(|r| {
            let reason = self.world.check_service(kind, at, r).err()?;
            // 何と重なるかを書くときだけ、敷地を調べる。
            let site = if reason == DenyReason::Occupied {
                self.world.site_preview(kind, at, r)
            } else {
                SitePreview::default()
            };
            Some(deny_text_on(reason, &site))
        })
    }

    /// マス `at` にある建物か施設の様子を、[`crate::inspect::encode`] の形の数で返す。何もなければ空。
    /// 押された 1 つについてだけ集計し、状態は変えない。
    pub fn inspect(&self, at: TilePos) -> Vec<f64> {
        crate::inspect::encode(crate::inspect::inspect(&self.world, at))
    }

    /// 押したものの識別子（[`crate::inspect::decode_target`]）で様子を返す。消えていたり読めなければ空。
    pub fn inspect_target(&self, kind: f64, a: f64, b: f64) -> Vec<f64> {
        let found = crate::inspect::decode_target(kind, a, b)
            .and_then(|t| crate::inspect::inspect_target(&self.world, t));
        crate::inspect::encode(found)
    }

    /// 押したものに関わる人の内訳と線を、[`crate::inspect_detail::encode`] の形の数で返す。消えていたり読めなければ空。
    pub fn inspect_detail(&self, kind: f64, a: f64, b: f64) -> Vec<f64> {
        match crate::inspect::decode_target(kind, a, b) {
            Some(crate::inspect::Target::Road(id)) => {
                crate::inspect_road::encode(&self.world, id, &self.road_ways(id))
            }
            Some(t) => crate::inspect_detail::encode(&self.world, t),
            None => Vec::new(),
        }
    }

    fn road_ways(&self, id: SegmentId) -> crate::inspect_road::Ways {
        let key = (self.screen_version(self.world.network().version()), id);
        if let Some((k, ways)) = self.road_ways.get()
            && k == key
        {
            return ways;
        }
        let ways = crate::inspect_road::ways(&self.world, id);
        self.road_ways.set(Some((key, ways)));
        ways
    }

    /// 両端のマスが `a` と `b` の道路の様子（[`crate::inspect_road::road_between`]）。なければ空。
    pub fn inspect_road(&self, a: TilePos, b: TilePos) -> Vec<f64> {
        let found = crate::inspect_road::road_between(&self.world, a, b).and_then(|id| {
            crate::inspect::inspect_target(&self.world, crate::inspect::Target::Road(id))
        });
        crate::inspect::encode(found)
    }

    /// 長方形を取り壊したときに消えるものを、状態を変えずに求める。範囲が世界の外なら空。
    ///
    /// 先頭から、消える道路のマスの数、施設の数、建物の数、家をなくす世帯の数、道路の区間の数、
    /// 線路のマスの数、駅の数、線路の数が続き、区間ごとに `[始点の x, 始点の y, 終点の x, 終点の y]`、
    /// 施設ごとに `[min の x, min の y, max の x, max の y]`、建物ごとと駅ごとに同じ 4 つ、
    /// 線路ごとに区間と同じ 4 つが、この順に並ぶ。その後ろに、消える道路のマスごとの `[x, y]` と、
    /// 消える線路のマスごとの `[x, y]` が続く（ほかの区間や線路が残って通るマスは入らない）。
    pub fn bulldoze_preview(&self, a: TilePos, b: TilePos) -> Vec<f64> {
        let area = chizu_core::TileRect::from_corners(a, b);
        if !area.in_world() {
            return Vec::new();
        }
        let p = self.world.bulldoze_preview(area);
        let mut out = vec![
            p.road_tiles as f64,
            p.facilities.len() as f64,
            p.buildings.len() as f64,
            p.displaced_households as f64,
            p.segments.len() as f64,
            p.rail_tiles as f64,
            p.stations.len() as f64,
            p.tracks.len() as f64,
        ];
        for l in &p.segments {
            let (s, e) = (l.start, l.end());
            out.extend([s.x, s.y, e.x, e.y].map(|v| v as f64));
        }
        for r in p.facilities.iter().chain(&p.buildings).chain(&p.stations) {
            out.extend([r.min.x, r.min.y, r.max.x, r.max.y].map(|v| v as f64));
        }
        for l in &p.tracks {
            let (s, e) = (l.start, l.end());
            out.extend([s.x, s.y, e.x, e.y].map(|v| v as f64));
        }
        for t in p.removed_road_tiles.iter().chain(&p.removed_rail_tiles) {
            out.extend([t.x, t.y].map(|v| v as f64));
        }
        out
    }

    /// 施設を、1 つにつき `[min の x, min の y, max の x, max の y, 種類]` の 5 つの数で返す。
    /// 種類は `ServiceKind` の値である。
    pub fn facilities(&self) -> Vec<f64> {
        let mut out = Vec::new();
        for f in self.world.facilities() {
            let a = f.area;
            out.extend([a.min.x, a.min.y, a.max.x, a.max.y].map(|v| v as f64));
            out.push(f64::from(f.kind as u8));
        }
        // 駅は施設の一覧に入らないが、画面では施設の記号と名前で示すので、続けて並べる
        for (_, st) in self.world.rail().stations() {
            let a = st.area;
            out.extend([a.min.x, a.min.y, a.max.x, a.max.y].map(|v| v as f64));
            out.push(f64::from(ServiceKind::Station as u8));
        }
        out
    }

    /// 線路と駅の版。画面は、この値が変わったときだけ線路と駅の形を受け取り直す。
    pub fn rail_revision(&self) -> u64 {
        self.rail_revision
    }

    /// 線路の曲線と列車の道筋。線路、道路、建物のどれかが変わっていれば求め直す。
    pub fn rail_course(&mut self) -> &RailCourse {
        // 線路と路線はコマンドでだけ変わる。建物は建つ・育つでも変わるが、そのときは円弧の長さだけを確かめる
        let commands = (self.screen_version(0), self.log.len() as u64);
        let key = (commands, self.growth_runs());
        if self.rail_course_key != Some(key) {
            let same_rail = self.rail_course_key.is_some_and(|(c, _)| c == commands);
            self.rail_course_key = Some(key);
            let next = if same_rail {
                self.rail_course.refreshed(&self.world)
            } else {
                Some(RailCourse::of(&self.world))
            };
            if let Some(next) = next
                && next != self.rail_course
            {
                self.rail_course = next;
                self.rail_course_version += 1;
            }
        }
        &self.rail_course
    }

    /// 線路の曲線と列車の道筋の版。
    pub fn rail_course_version(&mut self) -> u64 {
        self.rail_course();
        self.rail_course_version
    }

    /// 線路を、1 本につき `[a の x, a の y, b の x, b の y, 駅の線路か（0 か 1）, a の端で円弧に譲る長さ, b の端で円弧に
    /// 譲る長さ, 高さの番号]` の 8 つの数で返す。座標は端のノードのマスで、線路は複線の 1 組である。
    /// 高さの番号は [`level_code`] にある。
    pub fn rail_tracks(&mut self) -> Vec<f64> {
        self.rail_course();
        let rail = self.world.rail();
        let mut out = Vec::new();
        for (id, track) in rail.tracks() {
            let line = rail.track_line(id).expect("線路の直線がない");
            let end = line.end();
            out.extend([line.start.x, line.start.y, end.x, end.y].map(|v| v as f64));
            out.push(f64::from(u8::from(track.station.is_some())));
            out.extend(self.rail_course.cut(rail, id));
            out.push(f64::from(level_code(rail, id)));
        }
        out
    }

    /// 駅を、1 つにつき `[min の x, min の y, max の x, max の y, 道路へ向かう 1 歩の x, y]` と、[`door_cells`] の 6 つを
    /// 続けた 12 の数で返す。
    pub fn rail_stations(&self) -> Vec<f64> {
        let mut out = Vec::new();
        for (id, st) in self.world.rail().stations() {
            let a = st.area;
            out.extend([a.min.x, a.min.y, a.max.x, a.max.y].map(|v| v as f64));
            out.extend([st.toward_road.0, st.toward_road.1].map(|v| v as f64));
            out.extend(door_cells(&self.world.station_doors(id)));
        }
        out
    }

    /// 踏切を、1 つにつき
    /// `[x, y, 道路の 1 歩の x, y, 線路の 1 歩の x, y, 道路の種類の番号]` の 7 つの数で返す。マスの順に並べる。
    /// 道路の 1 歩と線路の 1 歩は、通る向きを 8 方向のどれかで表す（向きの正負は決まっていない）。
    /// 閉じているかは毎 tick 変わるので、ここには入れず、三重バッファの枠に書く。
    pub fn rail_crossings(&self) -> Vec<f64> {
        let rail = self.world.rail();
        let net = self.world.network();
        let mut out = Vec::new();
        for t in rail.crossings() {
            let Some(id) = net.segments_through(t).first().copied() else {
                continue;
            };
            let (Some(line), Some(segment), Some(step)) =
                (net.segment_line(id), net.segment(id), rail.rail_step_at(t))
            else {
                continue;
            };
            out.extend([
                t.x as f64,
                t.y as f64,
                line.step.0 as f64,
                line.step.1 as f64,
                step.0 as f64,
                step.1 as f64,
                f64::from(segment_kind_code(segment.kind)),
            ]);
        }
        out
    }

    /// 路線を、1 路線につき
    /// `[添え字, 世代, 環状か, 決めた本数, 本数の上限, 走らせる本数, 止まっているか, 運転間隔(tick。なければ 0), 1 周の見込み(tick),
    /// 駅の数, 線路の数, 待てる所の数, 理由に挙げる路線の数, 終点で折り返せる本数,
    /// 終点で折り返せる本数を決めている終点のホームの数（決めている終点がなければ 0）, その駅の敷地の min の x, y,
    /// そのホームで折り返すほかの路線の数,
    /// 上限を決めているもの（0 は決めているものなし、1 は待てる所の数、2 は共有の区画の分け前）,
    /// 2 のとき、区画の枠, 路線の分, 枠を分けるほかの路線の数,
    /// 折り返せる本数を区画の分け直しで抑えているか（0 か 1）, 1 のとき、区画の枠, 路線の分, 枠を分けるほかの路線の数]`
    /// の 26 個の数に、駅ごとの `[敷地の min の x, y]` と、
    /// 線路ごとの `[a の x, y, b の x, y, 高さの番号]` と、理由に挙げる路線ごとの `[添え字, 世代]` を続けて返す。
    /// 理由に挙げる路線は、上限が 0 の路線が進路を共有するほかの路線である。上限が 0 でなければ 0 本にする。
    /// 線路は進路に出てくるものを、重ならないよう最初に出てきた順に並べる。駅は路線の順である。
    /// 路線の添え字と世代は、路線のコマンドで路線を指すのにそのまま使う。
    pub fn rail_lines(&self) -> Vec<f64> {
        let rail = self.world.rail();
        let mut out = Vec::new();
        for (id, line) in rail.lines() {
            let mut seen = BTreeSet::new();
            let mut tracks = Vec::new();
            for step in &line.path {
                if seen.insert(step.track)
                    && let Some(l) = rail.track_line(step.track)
                {
                    let e = l.end();
                    let level = i64::from(level_code(rail, step.track));
                    tracks.push([l.start.x, l.start.y, e.x, e.y, level]);
                }
            }
            let stations: Vec<[i64; 2]> = line
                .stations
                .iter()
                .filter_map(|s| rail.station(*s))
                .map(|st| [st.area.min.x, st.area.min.y])
                .collect();
            let capacity = rail.line_capacity(id).expect("路線がある");
            let limit = capacity.turn_limit.as_ref();
            let limit_at = limit
                .and_then(|t| rail.station(t.station))
                .map_or([0, 0], |st| [st.area.min.x, st.area.min.y]);
            let shared: &[chizu_core::LineId] = if capacity.cap == 0 {
                &capacity.shared_with
            } else {
                &[]
            };
            let (cap_kind, cap_zone) = match &capacity.cap_limit {
                None => (0.0, None),
                Some(chizu_core::CapLimit::WaitPlaces) => (1.0, None),
                Some(chizu_core::CapLimit::Zone(z)) => (2.0, Some(z)),
            };
            let zone_numbers = |z: Option<&chizu_core::ZoneShare>| {
                z.map_or([0.0; 3], |z| {
                    [
                        f64::from(z.room),
                        f64::from(z.share),
                        z.shared_with.len() as f64,
                    ]
                })
            };
            let [cap_room, cap_share, cap_others] = zone_numbers(cap_zone);
            let turn_zone = capacity.turn_zone.as_ref();
            let [turn_room, turn_share, turn_others] = zone_numbers(turn_zone);
            out.extend([
                f64::from(id.index),
                f64::from(id.generation),
                f64::from(u8::from(line.looped)),
                f64::from(line.trains),
                f64::from(line.cap()),
                f64::from(line.allowed()),
                f64::from(u8::from(line.stopped)),
                line.headway_ticks().unwrap_or(0) as f64,
                line.round_trip_ticks() as f64,
                stations.len() as f64,
                tracks.len() as f64,
                capacity.wait_places as f64,
                shared.len() as f64,
                f64::from(line.turn_cap()),
                limit.map_or(0.0, |t| f64::from(t.platforms)),
                limit_at[0] as f64,
                limit_at[1] as f64,
                limit.map_or(0.0, |t| t.shared_with.len() as f64),
                cap_kind,
                cap_room,
                cap_share,
                cap_others,
                f64::from(u8::from(turn_zone.is_some())),
                turn_room,
                turn_share,
                turn_others,
            ]);
            out.extend(stations.iter().flatten().map(|v| *v as f64));
            out.extend(tracks.iter().flatten().map(|v| *v as f64));
            out.extend(
                shared
                    .iter()
                    .flat_map(|l| [f64::from(l.index), f64::from(l.generation)]),
            );
        }
        out
    }

    /// 駅と路線の読み取り用の数を返す。画面の主題図「公共交通」、駅の検査の欄、知らせが読む。毎 tick は変わらないので、
    /// 画面へは間引いて送る。先頭は [`RAIL_STATS_HEADER`] 個の `[駅の数, 路線の数, 待ちきれず歩いた人（積み上げ）,
    /// 途中で歩きに戻った人（積み上げ）]`、続いて駅ごとに [`RAIL_STATS_STATION`] 個の
    /// `[添え字, 世代, 敷地の min の x, y, [`door_cells`] の 6 つ, 徒歩圏の世帯, そのうち車を持てない世帯,
    /// 待っている人, 乗った人（積み上げ）, 直近 24 時間に乗った人, 降りた人, 直前に乗りきれず人が残ったか（0 か 1）,
    /// 徒歩圏の世帯のうち、ほかの駅の徒歩圏にも入る世帯]`、
    /// 路線ごとに [`RAIL_STATS_LINE`] 個の
    /// `[添え字, 世代, いちばん混んだ列車の乗車率（‰）, 乗った人（積み上げ）, 待っている人, 乗りきれず人が残った（駅、向き）の数,
    /// 列車に乗っている人, 走っている列車, 通る線路の数, 運賃, 自分の運賃を決めているか（0 か 1）,
    /// 直近 24 時間の運賃の収入, 1 日の維持費, 直近 24 時間に乗った人]` を並べ、最後に、路線ごとに、通る線路ごとのいまの時間帯の
    /// ふだんの乗車率（‰。乗りきれない人がいれば 1,000 を超える）を並べる。線路の順は [`Sim::rail_lines`] と同じである。
    /// 状態は変えない。
    pub fn rail_stats(&self) -> Vec<f64> {
        let rail = self.world.rail();
        let rides = rail.ride_tally();
        let ids: Vec<chizu_core::StationId> = rail.stations().map(|(id, _)| id).collect();
        let doors: Vec<Vec<TilePos>> = ids.iter().map(|id| self.world.station_doors(*id)).collect();
        let counted = self.world.catchments(&doors);
        let mut out = vec![
            ids.len() as f64,
            rail.lines().count() as f64,
            rides.gave_up as f64,
            rides.evicted as f64,
        ];
        for ((id, doors), near) in ids.iter().zip(&doors).zip(counted) {
            let Some(st) = rail.station(*id) else {
                continue;
            };
            let boarded = rides.station_counts.get(id).map_or(0, |c| c.0);
            let day = rides.station_last_day(*id, self.world.tick());
            let left = rail.left_behind().iter().any(|(s, _, _)| s == id);
            out.extend([
                f64::from(id.index),
                f64::from(id.generation),
                st.area.min.x as f64,
                st.area.min.y as f64,
            ]);
            out.extend(door_cells(doors));
            out.extend([
                f64::from(near.households),
                f64::from(near.carless),
                rail.waiting_at(*id) as f64,
                boarded as f64,
                day.0 as f64,
                day.1 as f64,
                f64::from(u8::from(left)),
                f64::from(near.shared),
            ]);
        }
        let mut crowds = Vec::new();
        let finances = rail.line_finances(self.world.tick());
        for (id, _) in rail.lines() {
            let running = rail.trains().filter(|(_, t)| t.line == id).count();
            let tracks = rail.track_crowds(id, self.world.tick());
            crowds.extend(tracks.iter().map(|(_, load)| *load as f64));
            let aboard: usize = rail
                .trains()
                .filter(|(_, t)| t.line == id)
                .map(|(tid, _)| rail.aboard(tid).len())
                .sum();
            let waiting: usize = rail
                .queues()
                .filter(|((_, line, _), _)| *line == id)
                .map(|(_, q)| q.len())
                .sum();
            let left = rail
                .left_behind()
                .iter()
                .filter(|(_, line, _)| *line == id)
                .count();
            out.extend([
                f64::from(id.index),
                f64::from(id.generation),
                rail.line_load_permille(id) as f64,
                rides.line_boarded.get(&id).copied().unwrap_or(0) as f64,
                waiting as f64,
                left as f64,
                aboard as f64,
                running as f64,
                tracks.len() as f64,
            ]);
            out.extend(line_money(&self.world, &finances, id));
        }
        out.extend(crowds);
        out
    }

    /// 駅を間口のマス `at` に向き 0〜3 で置いたときの、`[徒歩圏の世帯, そのうち車を持てない世帯, 出入口の x, y]` を、
    /// 向きの順に返す。裏の道路にも出入口が付くなら、その x と y を続ける。置けない向きは空にする。駅を置く前の円と
    /// 出入口の印と世帯の数に使う。状態は変えない。
    pub fn station_probe(&self, at: TilePos) -> [Option<Vec<f64>>; 4] {
        [0, 1, 2, 3].map(|r| {
            let doors = self.world.station_doors_if_placed(at, r);
            if doors.is_empty() {
                return None;
            }
            let near = self.world.catchments(&[&doors])[0];
            let mut out = vec![f64::from(near.households), f64::from(near.carless)];
            out.extend(doors.iter().flat_map(|d| [d.x as f64, d.y as f64]));
            Some(out)
        })
    }

    /// 道路のコマンド（`BuildRoad`、`UpgradeRoad`）を、街の写しに適用したときの踏切と路線への響きを返す。
    /// 先頭は新しくできる踏切の数、続いて本数の上限が下がる路線ごとに `[添え字, 世代, 前の上限, 後の上限]`。
    /// 線路がなければ踏切はできないので写しを作らない。道路のコマンド以外と、適用できないコマンドは空を返す。状態は変えない。
    pub fn road_probe(&self, command: &Command) -> Vec<f64> {
        if !matches!(
            command,
            Command::BuildRoad { .. } | Command::UpgradeRoad { .. }
        ) || self.world.rail().tracks().next().is_none()
        {
            return Vec::new();
        }
        let caps = |w: &chizu_core::World| -> std::collections::BTreeMap<_, _> {
            w.rail().lines().map(|(id, l)| (id, l.cap())).collect()
        };
        let before_caps = caps(&self.world);
        let before: std::collections::BTreeSet<TilePos> = self.world.rail().crossings().collect();
        let mut after_world = self.world.rail_probe_copy();
        if after_world.apply(command) != chizu_core::ApplyOutcome::Applied {
            return Vec::new();
        }
        let made = after_world
            .rail()
            .crossings()
            .filter(|t| !before.contains(t))
            .count();
        let mut out = vec![made as f64];
        for (id, line) in after_world.rail().lines() {
            if let Some(&was) = before_caps.get(&id)
                && line.cap() < was
            {
                out.extend([
                    f64::from(id.index),
                    f64::from(id.generation),
                    f64::from(was),
                    f64::from(line.cap()),
                ]);
            }
        }
        out
    }

    fn with_bus_routes<T>(&self, f: impl FnOnce(&World, &crate::buses::Routes) -> T) -> T {
        let mut cache = self.bus_routes.borrow_mut();
        if cache.as_ref().is_none_or(|(r, _)| *r != self.rail_revision) {
            *cache = Some((self.rail_revision, crate::buses::routes(&self.world)));
        }
        f(&self.world, &cache.as_ref().expect("入れたばかり").1)
    }

    /// バス停とバスの路線。並びは [`crate::buses::network`] のとおりである。
    pub fn bus_network(&self) -> Vec<f64> {
        self.with_bus_routes(crate::buses::network)
    }

    /// 地図に出す、歩いて乗り換えられるバス停と駅の組。並びは [`crate::buses::changes`] のとおりである。
    pub fn change_walks(&mut self) -> Vec<f64> {
        crate::buses::changes(&mut self.world)
    }

    /// バス停とバスの路線の、混み具合と乗る人の数。並びは [`crate::buses::stats`] のとおりである。
    pub fn bus_stats(&self) -> Vec<f64> {
        self.with_bus_routes(crate::buses::stats)
    }

    /// マス `at` を指したときに決まる停留所。
    pub fn bus_probe(
        &self,
        at: TilePos,
        moving: Option<chizu_core::StationId>,
    ) -> crate::buses::Probe {
        crate::buses::probe(&self.world, at, moving)
    }

    /// 線路を `from` から `to` に、地上か高架（`high`）で引けるかを、状態を変えずに調べる。引けないときは理由の文を、
    /// 引けるなら `None` を返し、どちらも建設費と、始点の側と終点の側の坂の長さ（歩数。坂にならなければ 0）を添える。
    /// 線が坂より短くても、要る長さを返す。直線の形が正しくないときは、どれも 0 である。
    pub fn rail_probe(
        &self,
        from: TilePos,
        to: TilePos,
        high: bool,
    ) -> (Option<String>, i64, [u32; 2]) {
        let Ok(line) = Line::between(from, to) else {
            return (
                Some("線路は縦横か 45 度の直線で、1,024 マスまで引ける".to_string()),
                0,
                [0; 2],
            );
        };
        let layer = if high { Layer::Elevated } else { Layer::Ground };
        let plan = self.world.rail().plan_rail(&line, layer);
        let steps = chizu_core::ramp_steps(line.is_diagonal()) as u32;
        let ramps = plan.ramps.map(|r| if r { steps } else { 0 });
        let cost = plan.cost().0;
        match self.world.check_rail_plan(&plan) {
            Ok(_) => (None, cost, ramps),
            Err(reason) => {
                let command = chizu_core::Command::BuildRail { from, to };
                let detail = self
                    .world
                    .crossing_denial(&command)
                    .filter(|d| d.reason == reason);
                (Some(deny_text_at(reason, detail)), cost, ramps)
            }
        }
    }

    /// 街の数字を次の数で返す。建物の数、世帯の上限、雇える職場の数（税率が高いと建物の上限より少ない）、
    /// 住宅・商業・工業・オフィスの需要、電気の供給量、水道の供給量、電気と水道の需要、
    /// 電気と水道のそれぞれで供給量が需要に足りない網の数、
    /// 電気と水道のそれぞれで施設のない網の数、電気と水道のそれぞれの不足量、
    /// 主の網（需要がいちばん大きい網）の電気の供給量、水道の供給量、需要、
    /// 主の網以外で施設か建物のある網の数（電気、水道の順）、
    /// 主の網の電気と水道の余りが住民の何人分か（足りないときは負）、その人数が決まるか（決まれば 1、人口か需要が 0 なら 0）、
    /// 発電所 1 基と浄水場 1 基で増える住民の数（決まらないときは 0）。
    /// 人数の求め方は `chizu_core::service::headroom_people` と `facility_people` にある。建物がまだなく主の網がないうちは、施設の供給量の合計で見る。
    /// 供給量は道路網につながった施設の合計である。余りは網をまたいで足さず、主の網で見る。
    /// そのあとに、主の網を見分ける印（`chizu_core::service::SupplyBalance::network_mark`。主の網がなければ 0）が 1 個と、
    /// 主の網以外で余りが 1 割を切った網の数（電気、水道の順）が 2 個、
    /// 続けて需要の内訳が続く。区画の種類ごとに、要因の数と、要因ごとの `[要因の番号, 寄与]` を並べる。
    pub fn city_stats(&self) -> Vec<f64> {
        let buildings = self.world.buildings();
        let capacity = buildings.capacity();
        let mut out = vec![
            buildings.len() as f64,
            capacity.households as f64,
            buildings
                .job_slots(chizu_core::ZoneKind::ALL.map(|z| self.world.tax_permille(z)))
                .iter()
                .sum::<u64>() as f64,
        ];
        let stats = self.world.city_stats();
        let breakdown = demand_factors(&stats);
        out.extend(breakdown.totals().map(|d| d as f64));
        let utility = self.utility_numbers();
        out.extend(&utility[..14]);
        out.extend(self.headroom_people_numbers(&utility));
        // 主の網を見分ける印。画面が、需要の控えを別の網のものと比べないために使う。そのあとは余りの少ないほかの網の数
        out.push(utility[14]);
        out.extend(&utility[15..]);
        // 住宅の需要を、低密度と高密度に分けたもの
        out.extend(
            [Zone::ResidentialLow, Zone::Residential].map(|z| zone_demand(&stats, z) as f64),
        );
        debug_assert_eq!(out.len(), CITY_STATS_FIXED);
        // 固定の並びのあとに、需要の内訳を区画の種類（住宅・商業・工業・オフィスの順）ごとに並べる。
        // 種類ごとに、要因の数、そのあとに要因ごとの `[要因の番号, 寄与]`。番号は `DemandFactorKind` の値である。
        for zone in 0..4 {
            let factors = breakdown.zone(zone);
            out.push(factors.len() as f64);
            for f in factors {
                out.extend([f64::from(f.kind as u8), f.value as f64]);
            }
        }
        out
    }

    /// 街の数字のうち、余りが住民の何人分かの 3 個と、施設 1 基で増える人数の 2 個。`utility` は [`Sim::utility_numbers`] の値である。
    /// 住民の数は建物の表が変わらなくても動くので、キャッシュの外で毎回求める。
    fn headroom_people_numbers(&self, utility: &[f64; 17]) -> [f64; 5] {
        let [
            power,
            water,
            need,
            ..,
            main_power,
            main_water,
            main_need,
            _,
            _,
            _,
            _,
            _,
        ] = *utility;
        let (power, water, demand) = if main_need > 0.0 {
            (main_power, main_water, main_need)
        } else {
            (power, water, need)
        };
        let citizens = self.world.housed_citizens();
        let people = |capacity: f64| {
            chizu_core::service::headroom_people(
                capacity as i128 - demand as i128,
                need as u64,
                citizens,
            )
        };
        let per_facility =
            |kind: ServiceKind| chizu_core::service::facility_people(kind, need as u64, citizens);
        match (
            people(power),
            people(water),
            per_facility(ServiceKind::PowerPlant),
            per_facility(ServiceKind::WaterPump),
        ) {
            (Some(p), Some(w), Some(pp), Some(wp)) => {
                [p as f64, w as f64, 1.0, pp as f64, wp as f64]
            }
            _ => [0.0; 5],
        }
    }

    /// 街の数字のうち、電気と水道の 14 個と、主の網を見分ける印 1 個と、主の網以外で余りが 1 割を切った網の数 2 個。電気の供給量、水道の供給量、需要、足りない網の数（電気、水道）、
    /// 施設のない網の数と不足量、主の網の値と、ほかの網の数。
    /// 道路と建物の全体をたどって求めるので、建物の表と道路網の版（[`crate::layers::supply_version`]）が
    /// 変わらないあいだは前の値を使い回す。
    fn utility_numbers(&self) -> [f64; 17] {
        let version = crate::layers::supply_version(self);
        if let Some((cached, numbers)) = self.utility_cache.get()
            && cached == version
        {
            return numbers;
        }
        let (totals, main, gaps, mark, tight) = crate::layers::utility_summary(&self.world);
        let [power, water, power_short, water_short] = totals;
        let need: u64 = self
            .world
            .buildings()
            .iter()
            .map(|(_, b)| building_demand(b))
            .sum();
        let mut out = [0.0; 17];
        let values = [power, water, need, power_short, water_short]
            .into_iter()
            .chain(gaps)
            .chain(main)
            .chain([mark])
            .chain(tight);
        for (slot, v) in out.iter_mut().zip(values) {
            *slot = v as f64;
        }
        self.utility_cache.set(Some((version, out)));
        out
    }

    /// 孤立した施設（街の道路網につながっていない施設。定義は `chizu_core::service::isolated_facilities`）を、
    /// 施設ごとに `[道路に面したマスの x, y, 種類]` で並べる。種類は `ServiceKind` の値である。
    /// 余りの数や建たない理由とは別の読み取りで、状態は変えない。
    pub fn isolated_facilities(&self) -> Vec<f64> {
        let mut out = Vec::new();
        for f in self.world.isolated_facilities() {
            out.extend([f.front.x as f64, f.front.y as f64, f64::from(f.kind as u8)]);
        }
        out
    }

    /// 駐車場が足りない建物ごとに `[建物が占めるマスの最小の x, y, 区画の種類, 満車で車をやめた数]`。
    /// 区画の種類は住宅・商業・工業・オフィスの順の番号、数は今日と前の日の和で、
    /// それが `chizu_core::SHORTAGE_LOTS_FULL` 以上の建物だけを出す。建物の番号の順に並ぶ。
    /// 状態は変えない。
    pub fn parking_shortage(&self) -> Vec<f64> {
        let day = self.world.tick().0 / chizu_core::TICKS_PER_DAY;
        let mut out = Vec::new();
        for (id, m) in self.world.trips().lot_misses(day) {
            let full = m.lots_full();
            let Some(b) = self.world.buildings().get(id) else {
                continue;
            };
            if full >= chizu_core::SHORTAGE_LOTS_FULL {
                out.extend([
                    b.area.min.x as f64,
                    b.area.min.y as f64,
                    b.zone.kind().index() as f64,
                    f64::from(full),
                ]);
            }
        }
        out
    }

    /// いまの tick。画面の知らせが、状態の続いた長さを Worker の時計で数えるために使う。
    pub fn current_tick(&self) -> f64 {
        self.world.tick().0 as f64
    }

    /// 区画の種類（住宅・商業・工業・オフィスの順）ごとに、需要が正なのに空き区画がなければ 1、そうでなければ 0 を並べる。
    /// 定義は `chizu_core::World::lot_shortage`。電気や水道の余裕とは別の読み取りで、状態は変えない。
    pub fn lot_shortage(&self) -> Vec<f64> {
        self.world
            .lot_shortage()
            .map(|b| f64::from(u8::from(b)))
            .to_vec()
    }

    /// 収支の見込みを次の数で返す。税率の上限（‰）、区画の種類ごとの税率（‰）、区画の種類ごとの税収、
    /// 道路の維持費、発電所と浄水場の維持費、共同の駐車場の維持費、共同の駐車場の料金、料金の上限、料金の収入、鉄道の維持費、
    /// 鉄道の運賃、運賃の上限、直近 24 時間の運賃の収入、公園の維持費。そのあとに、街の政策（[`Policy::ALL`] の順）ごとに、
    /// 入れていれば 1、入れられるようになる人口（もう入れられるなら 0）、入れたときの 1 日の費用の 3 つを並べる。
    /// 次に、公共サービス（医療、ゴミ処理、教育、消防、警察）ごとの施設の維持費を置く。
    /// 最後の 6 つは、住宅の税収のうち学校で増えた分、荷の遅れで減った税収、借りている額、借りられる上限、借りた額の
    /// 利子、街の外へ売った電気の収入である（ほかの要素の位置を変えないよう末尾にした）。
    /// 区画の種類の順は住宅、商業、工業、オフィス。金額はどれも 1 日あたりである。
    pub fn finance(&self) -> Vec<f64> {
        let f = self.world.finances();
        let mut out = vec![f64::from(chizu_core::command::MAX_TAX_PERMILLE)];
        out.extend(chizu_core::ZoneKind::ALL.map(|z| f64::from(self.world.tax_permille(z))));
        out.extend(f.taxes.map(|m| m.0 as f64));
        out.push(f.road_upkeep.0 as f64);
        out.extend(f.facility_upkeep.map(|m| m.0 as f64));
        out.push(f.parking_upkeep.0 as f64);
        out.push(f64::from(self.world.parking_fee()));
        out.push(f64::from(chizu_core::command::MAX_PARKING_FEE));
        out.push(f.parking_fees.0 as f64);
        out.push(f.rail_upkeep.0 as f64);
        out.push(f64::from(self.world.rail().fares().city()));
        out.push(f64::from(chizu_core::rail::MAX_FARE));
        out.push(f.fares.0 as f64);
        out.push(f.park_upkeep.0 as f64);
        let costs = self.world.policy_costs();
        for p in Policy::ALL {
            let needs = if self.world.milestone() < p.milestone() {
                milestone_population(p.milestone())
            } else {
                0
            };
            out.push(f64::from(u8::from(self.world.policies().is_on(p))));
            out.push(needs as f64);
            out.push(costs[p.index()].0 as f64);
        }
        out.extend(f.public_upkeep.map(|m| m.0 as f64));
        out.push(f.schooled_taxes.0 as f64);
        out.push(f.late_loss.0 as f64);
        out.push(f64::from(self.world.loan()));
        out.push(f64::from(self.world.loan_limit()));
        out.push(f.loan_interest.0 as f64);
        out.push(f.sold_power.0 as f64);
        out
    }

    /// 車を持てない世帯を、次の数で返す。家のある、車を持つ世帯のうち、車を置く枠のない世帯である。
    /// 世帯の数、理由ごとの数（範囲に駐車場がない、満車、料金が上限を超える、借りるのを待っている、道路に面していない）が [`CARLESS_FIXED`] 個、
    /// そのあとに、世帯の多い区切り（8×8 マス）の上位 [`CARLESS_AREAS`] 件ぶんの `[真ん中のマスの x, y, 世帯の数]` が続く。
    /// 状態は変えない。
    pub fn carless(&self) -> Vec<f64> {
        let all = self.world.carless_households();
        let mut by_reason = [0_u64; chizu_core::CarlessReason::ALL.len()];
        for c in &all {
            by_reason[c.reason.index()] += 1;
        }
        let mut out = vec![all.len() as f64];
        out.extend(by_reason.map(|n| n as f64));
        debug_assert_eq!(out.len(), CARLESS_FIXED);
        for a in chizu_core::carless_areas(&all, CARLESS_AREAS) {
            let center = a.center();
            out.extend([center.x as f64, center.y as f64, f64::from(a.households)]);
        }
        out
    }

    /// 建物 `id` の火事を消し止める割合（%）。
    fn fire_cover(&self, id: BuildingId) -> u8 {
        let w = &self.world;
        let hour = w.tick().0 / (chizu_core::TICKS_PER_DAY / 24);
        // 住宅の届き方は、時のはじめではなく、公共サービスを計算し直したときに変わる
        let public = w.public_state().version;
        let key = (w.network().version(), w.facilities().len(), hour, public);
        let mut cache = self.fire_covers.borrow_mut();
        if cache.0 != key {
            *cache = (key, BTreeMap::new());
        }
        *cache.1.entry(id).or_insert_with(|| w.fire_cover(id))
    }

    /// 街の火事を、次の数で返す。燃えている建物の数 n、
    /// 燃えている建物 n 棟の `[真ん中の x, y, 燃え終わるまでの tick, 消し止める割合（%）]`、
    /// 直近の 1 日に終わった火事の `[終わった tick, 建物のあったマスの x, y, 消し止めたか]`（新しい順）が続く。
    /// 状態は変えない。
    pub fn fires(&self) -> Vec<f64> {
        let fires = self.world.fires();
        let mut out = vec![fires.burning().len() as f64];
        for (id, until) in fires.burning() {
            let area = self
                .world
                .buildings()
                .get(id)
                .expect("燃えている建物は建物の表にある")
                .area;
            out.push((area.min.x + area.max.x + 1) as f64 / 2.0);
            out.push((area.min.y + area.max.y + 1) as f64 / 2.0);
            out.push(until.0.saturating_sub(self.world.tick().0) as f64);
            out.push(f64::from(self.fire_cover(id)));
        }
        for e in fires.ended().iter().rev() {
            out.extend([
                e.tick.0 as f64,
                e.front.x as f64,
                e.front.y as f64,
                f64::from(u8::from(e.saved)),
            ]);
        }
        out
    }

    /// 家の正面のマスが `at` から [`chizu_core::car_place::SHARED_LOT_RADIUS`] マスの中にある、車を持てない世帯の数。
    /// 共同の駐車場を `at` に置く前に、届く範囲の中の世帯を見せるのに使う。状態は変えない。
    pub fn carless_in_range(&self, at: TilePos) -> f64 {
        let r = i128::from(chizu_core::car_place::SHARED_LOT_RADIUS);
        let near = |c: &chizu_core::Carless| {
            let d = |p: i64, q: i64| i128::from(p) - i128::from(q);
            let (dx, dy) = (d(c.front.x, at.x), d(c.front.y, at.y));
            dx * dx + dy * dy <= r * r
        };
        self.world
            .carless_households()
            .iter()
            .filter(|c| near(c))
            .count() as f64
    }

    /// 人口と幸福度とマイルストーンを、次の [`OVERVIEW_LENGTH`] 個の数で返す。
    /// 家のある住民の数、幸福度の平均、通勤・生活サービス・暮らし向きの平均、届いた段階、
    /// 次の段階に届く人口、いまの段階までで買える枠の数、次の段階で買える枠の数。
    /// そのあとに、住宅・商業・工業・オフィスの順で、区画ごとに
    /// 電気か水道の余裕がなくて新築が止まっている間口の数、そのうち電気、水道の余裕がない間口の数を並べる。
    /// 最後に、駐車場の点数の平均、環境の点数の平均、次に買うチャンクの値段、買ったチャンクの数、公共サービスの点数の平均、
    /// いまの段階までに受け取った祝い金の合計、次の段階までの祝い金の合計、
    /// 公共サービスの施設が動く割合（%。借金がかさむと下がる）、
    /// 子ども、働く年齢、それより上の住民の数、土地の枠のうち街の目標で増えた数を置く
    /// （あとから足した要素なので、ほかの要素の位置を変えないよう末尾にした）。
    /// 建物の表が変わらなくても動く値なので、街の数字（[`Sim::city_stats`]）とは別に返す。
    pub fn overview(&self) -> Vec<f64> {
        let (happiness, parts) = self.world.happiness_summary();
        let step = self.world.milestone();
        let goal_slots = self.world.goal_slots();
        let mut out = vec![
            self.world.housed_citizens() as f64,
            f64::from(happiness),
            f64::from(parts.commute),
            f64::from(parts.services),
            f64::from(parts.wealth),
            f64::from(step),
            milestone_population(step + 1) as f64,
            f64::from(chunk_slots(step) + goal_slots),
            f64::from(chunk_slots(step + 1) + goal_slots),
        ];
        let (blocks, stalls) = self.world.growth_report();
        for b in blocks {
            out.extend([b.blocked, b.no_power, b.no_water].map(|v| v as f64));
        }
        out.extend([parts.parking, parts.environment].map(f64::from));
        out.push(self.world.next_chunk_price().0 as f64);
        out.push(f64::from(self.world.chunks_bought()));
        out.push(f64::from(parts.public));
        out.extend([step, step + 1].map(|k| milestone_rewards(k) as f64));
        out.push(f64::from(self.world.public_funding()));
        out.extend(self.world.age_groups().map(|n| n as f64));
        out.push(f64::from(goal_slots));
        // 最初の [`OVERVIEW_LENGTH`] 個のあとに、新築が止まっている道路網ごとの `[x, y, 足りない資源]` を並べる。
        // `x, y` は網の中で止まっている間口のうち座標が最小のマス、足りない資源は電気が 1、水道が 2 の和である。
        // 網は中核が決めた順に並ぶ。
        for n in stalls {
            let lacks = u8::from(n.no_power) + 2 * u8::from(n.no_water);
            out.extend([n.at.x as f64, n.at.y as f64, f64::from(lacks)]);
        }
        out
    }

    /// 街の目標の様子。中核の `GoalField::ALL` の並びの分野ごとに [`GOAL_LENGTH`] 個ずつ、
    /// `[達成した段, いまの値, 受け取った祝い金の合計, 増えた土地の枠, 次に目指す段, 要る人口, 要る値, 祝い金, 増える土地の枠, 満たし続けている時間]` を並べる。
    /// すべて達成した分野は、次に目指す段から先を 0 にする。
    pub fn goals(&self) -> Vec<f64> {
        self.world
            .goals()
            .iter()
            .flat_map(|g| {
                let next = g.next.map_or([0.0; GOAL_LENGTH - 4], |n| {
                    [
                        f64::from(n.grade),
                        n.goal.population as f64,
                        n.goal.value as f64,
                        n.reward.0 as f64,
                        f64::from(n.slots),
                        f64::from(n.held),
                    ]
                });
                [
                    f64::from(g.grade),
                    g.value as f64,
                    g.received.0 as f64,
                    f64::from(g.slots),
                ]
                .into_iter()
                .chain(next)
            })
            .collect()
    }

    /// 幸福度が満点から下がっている理由。先頭は家のある住民の数と、通勤の長い住民の通勤の時間の平均（時計の分。
    /// いなければ -1）で、そのあとに [`HappinessCause`] の番号の順に
    /// `[街の幸福度を下げている点, 当てはまる住民の数]` を並べる。点が負なら、幸福度を上げている。
    pub fn happiness_causes(&self) -> Vec<f64> {
        let causes = self.world.happiness_causes();
        let minutes = causes.mean_long_commute.map_or(-1.0, |t| {
            (t * u64::from(chizu_core::clock::GAME_SECONDS_PER_TICK)) as f64 / 60.0
        });
        [causes.housed as f64, minutes]
            .into_iter()
            .chain(
                causes
                    .effects
                    .iter()
                    .flat_map(|e| [e.centi as f64 / 100.0, e.citizens as f64]),
            )
            .collect()
    }

    /// いまの状態を三重バッファに書く。
    ///
    /// 設計書 2.1 は最高速では移動体を送らないとするが、粗い計算が入るまではどの速度でも細かい計算で
    /// 移動体が動くので、どの速度でも送る。
    pub fn publish(&mut self) {
        self.collect_movers();
        self.rail_course();
        self.cars_base =
            crate::trains::collect_cars(&self.world, &self.rail_course, &mut self.cars);
        let base = self.movers_base;
        let tick = self.world.tick();
        let time = GameTime::at(tick);
        let header = Header {
            tick: tick.0,
            day: u32::try_from(time.day).unwrap_or(u32::MAX),
            second_of_day: time.second_of_day,
            money: self.world.money().0,
            population: 0,
            speed: self.world.speed().multiplier(),
            paused: self.paused,
            base_cx: base.cx,
            base_cy: base.cy,
            train_base_cx: self.cars_base.cx,
            train_base_cy: self.cars_base.cy,
        };
        let closed = crate::trains::closed_crossings(&self.world);
        let platforms = crate::platforms::collect(&self.world, &self.alighting);
        self.snapshot
            .publish(&header, &self.movers, &self.cars, &closed, &platforms);
    }
}

/// 画面に渡す、線路 `id` の高さの番号。a の端が高架なら 1、b の端が高架なら 2 を足す。坂は片方だけが立つ。
fn level_code(rail: &chizu_core::Rail, id: chizu_core::rail::TrackId) -> u8 {
    rail.track(id).map_or(0, |t| {
        let high = |n| rail.node(n).is_some_and(|n| n.layer == Layer::Elevated);
        u8::from(high(t.a)) | u8::from(high(t.b)) << 1
    })
}

/// 画面に渡す区間の種類の番号。小、中、大の道路は 1〜3、高速道路は 4、バス通りは 5 にする。
pub fn segment_kind_code(kind: SegmentKind) -> u8 {
    match kind {
        SegmentKind::Road(chizu_core::RoadKind::Small) => 1,
        SegmentKind::Road(chizu_core::RoadKind::Medium) => 2,
        SegmentKind::Road(chizu_core::RoadKind::Large) => 3,
        SegmentKind::Highway => 4,
        SegmentKind::Road(chizu_core::RoadKind::Bus) => 5,
    }
}

/// 画面に渡す、区間の車の通る向きの番号。両方の向きに通れば 0、端 a から b への一方通行は 1、b から a へは -1 にする。
pub fn flow_code(one_way: Option<Dir>) -> i8 {
    match one_way {
        None => 0,
        Some(Dir::Forward) => 1,
        Some(Dir::Backward) => -1,
    }
}

/// 画面に出す、コマンドを受け付けなかった理由。
pub fn deny_text(reason: DenyReason) -> &'static str {
    match reason {
        DenyReason::NotOwned => "買っていない土地を通る",
        DenyReason::Water => "水辺を通る",
        DenyReason::NotEnoughMoney => "所持金が足りない",
        DenyReason::Overlap => "ほかの道路と重なる",
        DenyReason::CornerCrossing => "斜めの道路と角で交わる",
        DenyReason::HighwayMidway => "高速道路にはその端でしかつなげない",
        DenyReason::NothingToBulldoze => "範囲に取り壊せるものがない",
        DenyReason::NotAdjacent => "買った土地に接していない",
        DenyReason::AlreadyOwned => "もう買ってある",
        DenyReason::NoZonableTile => "道路に面した所から続く、区画を塗れるマスがない",
        DenyReason::ZoneUnchanged => "変わるマスがない",
        DenyReason::Occupied => "ほかの施設、道路、建物がある",
        DenyReason::NoRoadAccess => "道路に面していない",
        DenyReason::NoChunkSlot => "買える土地の枠がない。人口が増えると枠が増える",
        DenyReason::NotJunction => "3 本以上の道路が集まる交差点でない",
        DenyReason::SignalUnchanged => "信号はもうその状態になっている",
        DenyReason::NoRoadToChange => "種類を変えられる道路がない（高速道路は変えない）",
        DenyReason::RoadKindUnchanged => "道路はもうその種類になっている",
        DenyReason::NoCrosswalkArm => {
            "その向きに、横断歩道を置ける道路の腕がない（高速道路には置かない）"
        }
        DenyReason::CrosswalkUnchanged => "横断歩道はもうその状態になっている",
        DenyReason::RailTooSharp => "線路はノードで 45 度までしか曲げられない",
        DenyReason::RailTooManyBranches => "線路の分岐は 1 つのノードに 1 つまで",
        DenyReason::RailNoRoute => "途中で向きを変えずに線路で届かない",
        DenyReason::NoSuchStation => "その駅はない",
        DenyReason::NoSuchLine => "その路線はない",
        DenyReason::LineLimit => "路線の数か、路線の駅の数が上限に届いている",
        DenyReason::StationInLine => "その駅はもう路線に入っている",
        DenyReason::LineStarvesOther => {
            "ほかの路線と分ける待てる所の枠が足りず、その路線の列車が走れなくなる"
        }
        DenyReason::HighwayCrossing => "高速道路には踏切を置けない",
        DenyReason::CrossingNearJunction => "踏切は交差点と曲がり角から道路に沿って 2 マス以上離す",
        DenyReason::NodeOnCrossing => {
            "踏切のマスでは、道路をつなぐ、分ける、曲げることも、線路の端や分岐を置くこともできない"
        }
        DenyReason::CrossingTooClose => "すぐ隣にほかの踏切がある",
        DenyReason::LineStarvesSelf => {
            "待てる所の枠が回ってこず、その路線は走れないうえに、ほかの路線の列車が減る"
        }
        DenyReason::NoFacilityToUpgrade => "ここには、その段に改良できる施設がない",
        DenyReason::NotUnlocked => "人口がまだ少なく、使えない",
        DenyReason::NoSharedLot => "ここには、共同の駐車場がない",
        DenyReason::AlreadyBuilt => "名所は街に 1 つだけで、もう建っている",
        DenyReason::NoBusRoad => "バスは道路に停まる",
        DenyReason::NoBusStopSpace => "交差点か踏切に近く、バスが停まれない",
        DenyReason::NoTurnLaneArm => {
            "その向きには、右折レーンを作れない（右へ曲がれる道がないか、手前が短いか、高速道路である）"
        }
        DenyReason::TurnLaneUnchanged => "右折レーンはもうその状態になっている",
        DenyReason::NoBusRoute => "バスが走れる道がない",
        DenyReason::TooFewStops => "バスの停留所が 2 つ要る",
        DenyReason::RampTooShort => "坂の長さが足りない",
        DenyReason::RampBlocked => "坂に道路か線路がかかる",
        DenyReason::LoanLimit => "借りられる額の上限を超える",
        DenyReason::OneWayUnchanged => "道路はもうその向きになっている",
        DenyReason::OneWayTraps => "車が出られないか、入れない所ができる",
    }
}

/// `deny_text` に、踏切の決まりで断った場所を添えた文。場所が分からなければ `deny_text` と同じである。
pub fn deny_text_at(reason: DenyReason, detail: Option<chizu_core::CrossingDenial>) -> String {
    let text = deny_text(reason);
    let Some(d) = detail else {
        return text.to_string();
    };
    let (Some(crossing), Some(near)) = (d.crossing, d.near) else {
        return text.to_string();
    };
    let what = match reason {
        DenyReason::CrossingNearJunction => "近い交差点か曲がり角",
        DenyReason::CrossingTooClose => "近い踏切",
        _ => return text.to_string(),
    };
    format!(
        "{text}（踏切になるマス ({}, {})、{what} ({}, {})）",
        crossing.x, crossing.y, near.x, near.y
    )
}

/// 路線を引けなかった理由の文。線路が途切れているのか、向きを変えないと通れないのかを分ける。
fn route_block_text(block: Option<&RouteBlock>) -> &'static str {
    match block {
        Some(RouteBlock::Gaps(_)) => "線路が途切れている",
        Some(RouteBlock::Turns(_)) => "線路の途中で折り返すか、急に曲がらないと届かない",
        None => deny_text(DenyReason::RailNoRoute),
    }
}

/// `deny_text` を、施設の敷地で何に重なったかまで書いた文にする。重なりで断ったのでなければ `deny_text` と同じである。
pub fn deny_text_on(reason: DenyReason, site: &SitePreview) -> String {
    let kinds: std::collections::BTreeSet<SiteBlock> = site.blocked.iter().map(|b| b.1).collect();
    let names: Vec<&str> = kinds
        .into_iter()
        .filter_map(|b| match b {
            SiteBlock::NotOwned | SiteBlock::Water => None,
            SiteBlock::Road => Some("道路"),
            SiteBlock::Rail => Some("線路"),
            SiteBlock::Crossing => Some("踏切"),
            SiteBlock::Facility => Some("ほかの施設"),
            SiteBlock::Station => Some("駅"),
            SiteBlock::Viaduct => Some("高架"),
        })
        .collect();
    if reason != DenyReason::Occupied || names.is_empty() {
        return deny_text(reason).to_string();
    }
    format!("{}と重なる", names.join("と"))
}

/// 施設を置いて消えた建物の文。消えていなければ `None`。
fn demolished_text(site: &SitePreview) -> Option<String> {
    if site.buildings.is_empty() {
        return None;
    }
    let homeless = match site.displaced_households {
        0 => String::new(),
        n => format!("。{n} 世帯が家をなくした"),
    };
    Some(format!(
        "敷地の建物 {} 棟を取り壊した{homeless}",
        site.buildings.len()
    ))
}

fn rect_contains(r: TileRect, t: TilePos) -> bool {
    (r.min.x..=r.max.x).contains(&t.x) && (r.min.y..=r.max.y).contains(&t.y)
}

/// 画面に渡すマスのバイトのうち、水辺を表すビット。
pub const TILE_WATER: u8 = 1;
/// 道路が通っているマスのビット。
pub const TILE_ROAD: u8 = 1 << 1;
/// 区画を塗れる（道路から奥行きの範囲にある、買った陸の空き）マスのビット。
pub const TILE_ZONABLE: u8 = 1 << 2;
/// 区画の種類（`Zone` の値。低密度の住宅は 5。なければ 0）を置くビットの位置。3 ビットを使う。
pub const TILE_ZONE_SHIFT: u8 = 3;
/// 区画の種類を取り出すマスク（`TILE_ZONE_SHIFT` だけずらしたあとに掛ける）。
pub const TILE_ZONE_MASK: u8 = 0b111;
/// 区画に建った建物があるマスのビット。施設のマスには立てない。
pub const TILE_BUILDING: u8 = 1 << 6;

fn encode_terrain(terrain: &TerrainTiles) -> Vec<u8> {
    let mut tiles = vec![0; CHUNK_AREA];
    for (i, tile) in tiles.iter_mut().enumerate() {
        if terrain.is_water(i % CHUNK_SIDE, i / CHUNK_SIDE) {
            *tile |= TILE_WATER;
        }
    }
    tiles
}

/// 駅の出入口のマス 2 つぶんの `[x, y, あるか（0 か 1）]`。駅舎の側から詰めて並べ、ない分は 0 にする。
fn door_cells(doors: &[TilePos]) -> [f64; 6] {
    let mut out = [0.0; 6];
    for (cell, d) in out.as_chunks_mut::<3>().0.iter_mut().zip(doors) {
        *cell = [d.x as f64, d.y as f64, 1.0];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chizu_core::command::MAX_TAX_PERMILLE;
    use chizu_core::{Chunk, RoadKind, SimSpeed, Zone, ZoneKind};

    fn has_water(sim: &Sim, coord: ChunkCoord) -> bool {
        sim.chunk_tiles(coord).iter().any(|t| t & TILE_WATER != 0)
    }

    #[test]
    fn tiles_match_the_terrain() {
        let sim = Sim::new(7);
        // 開始地点から離れたチャンクを、水辺の見つかるまで探す
        let coord = (2..200)
            .map(|cx| ChunkCoord::new(cx, 0))
            .find(|&c| has_water(&sim, c))
            .expect("水辺のあるチャンクが見つからない");
        let expected = Chunk::generate(7, coord);
        let tiles = sim.chunk_tiles(coord);
        assert_eq!(tiles.len(), CHUNK_AREA);
        for ly in 0..CHUNK_SIDE {
            for lx in 0..CHUNK_SIDE {
                let water = tiles[ly * CHUNK_SIDE + lx] & TILE_WATER != 0;
                assert_eq!(water, expected.terrain().is_water(lx, ly), "({lx}, {ly})");
            }
        }
    }

    fn tiles_versions(sim: &Sim) -> Vec<(ChunkCoord, f64)> {
        (-2..=2)
            .flat_map(|cy| (-2..=2).map(move |cx| ChunkCoord::new(cx, cy)))
            .map(|c| (c, sim.chunk_tiles_version(c)))
            .collect()
    }

    fn changed(before: &[(ChunkCoord, f64)], after: &[(ChunkCoord, f64)]) -> Vec<ChunkCoord> {
        before
            .iter()
            .zip(after)
            .filter(|(b, a)| b.1 != a.1)
            .map(|(b, _)| b.0)
            .collect()
    }

    #[test]
    fn only_chunks_near_a_changed_road_are_resent() {
        let mut sim = Sim::new(0);
        let before = tiles_versions(&sim);
        sim.submit(road((10, 10), (20, 10))).unwrap();
        let after = tiles_versions(&sim);
        assert_eq!(changed(&before, &after), [ChunkCoord::new(0, 0)]);
        // チャンクの境目から 6 マス以内なら、隣のチャンクも送り直す
        sim.submit(road((60, 61), (62, 61))).unwrap();
        let next = tiles_versions(&sim);
        assert_eq!(
            changed(&after, &next),
            [
                ChunkCoord::new(0, 0),
                ChunkCoord::new(1, 0),
                ChunkCoord::new(0, 1),
                ChunkCoord::new(1, 1)
            ]
        );
        // 消すときも、消した区間の近くだけを送り直す
        sim.submit(Command::Bulldoze {
            area: TileRect::from_corners(TilePos::new(15, 10), TilePos::new(15, 10)),
        })
        .unwrap();
        assert_eq!(
            changed(&next, &tiles_versions(&sim)),
            [ChunkCoord::new(0, 0)]
        );
    }

    #[test]
    fn water_and_unowned_tiles_are_not_zonable() {
        let zonable = |sim: &Sim, x: i64, y: i64| {
            let t = TilePos::new(x, y);
            let (lx, ly) = t.local();
            sim.chunk_tiles(t.chunk().unwrap())[ly * CHUNK_SIDE + lx] & TILE_ZONABLE != 0
        };
        // 買った土地の右端（x = 127）に沿って道路を引くと、その右の買っていない土地は塗れない
        let mut sim = Sim::new(0);
        sim.submit(road((127, 20), (127, 30))).unwrap();
        assert_eq!(sim.world().network().segments().count(), 2);
        assert!(zonable(&sim, 126, 25));
        assert!(!zonable(&sim, 128, 25));
        // 水辺のあるチャンクを買い、水辺のマスのすぐ南に道路を引く。道路の脇にある水辺のマスは塗れず、
        // その隣の水辺でないマスは塗れる
        let east = ChunkCoord::new(2, 0);
        let (mut sim, water) = (0..256)
            .find_map(|seed| {
                let sim = Sim::new(seed);
                let tiles = sim.chunk_tiles(east);
                let is_water = |x: usize, y: usize| tiles[y * CHUNK_SIDE + x] & TILE_WATER != 0;
                let at = (2..CHUNK_SIDE - 3)
                    .flat_map(|x| (0..CHUNK_SIDE - 1).map(move |y| (x, y)))
                    .find(|&(x, y)| {
                        is_water(x, y)
                            && !is_water(x + 1, y)
                            && (x - 2..=x + 2).all(|rx| !is_water(rx, y + 1))
                    })?;
                Some((seed, (128 + at.0 as i64, at.1 as i64)))
            })
            .map(|(seed, at)| {
                let mut sim = Sim::new(seed);
                sim.submit(Command::BuyChunk { coord: east }).unwrap();
                sim.submit(road((at.0 - 2, at.1 + 1), (at.0 + 2, at.1 + 1)))
                    .unwrap();
                (sim, at)
            })
            .expect("水辺のあるチャンクが見つからない");
        assert!(
            sim.take_reports()
                .iter()
                .all(|r| r.outcome == ApplyOutcome::Applied)
        );
        assert!(!zonable(&sim, water.0, water.1));
        assert!(zonable(&sim, water.0 + 1, water.1));
    }

    #[test]
    fn buying_a_chunk_bumps_the_tiles_version_of_its_neighbours() {
        let mut sim = Sim::new(0);
        let (near, far) = (ChunkCoord::new(1, 0), ChunkCoord::new(-1, -1));
        let east = ChunkCoord::new(2, 0);
        let (v_near, v_far) = (sim.chunk_tiles_version(near), sim.chunk_tiles_version(far));
        sim.submit(Command::BuyChunk { coord: east }).unwrap();
        assert!(sim.world().chunk(east).is_some());
        assert!(sim.chunk_tiles_version(near) > v_near);
        assert_eq!(sim.chunk_tiles_version(far), v_far);
    }

    #[test]
    fn a_facility_near_the_edge_bumps_the_tiles_version_of_the_next_chunk() {
        let mut sim = Sim::new(0);
        sim.submit(road((100, 30), (127, 30))).unwrap();
        let (next, far) = (ChunkCoord::new(1, 0), ChunkCoord::new(-1, 0));
        let (v_next, v_far) = (sim.chunk_tiles_version(next), sim.chunk_tiles_version(far));
        sim.submit(Command::PlaceBuilding {
            kind: chizu_core::ServiceKind::PowerPlant,
            at: TilePos::new(122, 29),
            rotation: 2,
        })
        .unwrap();
        assert!(sim.world().chunk(next).is_some());
        assert!(
            sim.take_reports()
                .iter()
                .all(|r| r.outcome == ApplyOutcome::Applied)
        );
        assert!(sim.chunk_tiles_version(next) > v_next);
        assert_eq!(sim.chunk_tiles_version(far), v_far);
    }

    #[test]
    fn buildings_send_the_zone_code_of_each_density() {
        for (zone, code) in [(Zone::Residential, 1.0), (Zone::ResidentialLow, 5.0)] {
            let mut sim = Sim::new(0);
            sim.submit(road((10, 10), (30, 10))).unwrap();
            sim.submit(Command::PaintZone {
                area: TileRect::from_corners(TilePos::new(10, 11), TilePos::new(30, 16)),
                zone: Some(zone),
            })
            .unwrap();
            sim.advance(chizu_core::world::growth::GROWTH_INTERVAL as u32 + 1);
            let buildings = sim.buildings();
            assert!(!buildings.is_empty(), "{zone:?} の家が建たない");
            for b in buildings.chunks(7) {
                assert_eq!(b[4], code, "{zone:?}");
            }
        }
    }

    #[test]
    fn buildings_and_city_stats_follow_growth() {
        let mut sim = Sim::new(0);
        sim.submit(road((10, 10), (30, 10))).unwrap();
        sim.submit(Command::PaintZone {
            area: TileRect::from_corners(TilePos::new(10, 11), TilePos::new(30, 16)),
            zone: Some(Zone::Residential),
        })
        .unwrap();
        let version = sim.buildings_version();
        assert!(sim.buildings().is_empty());
        assert_eq!(sim.city_stats()[..3], [0.0, 0.0, 0.0]);
        // 人口がないうちは人数が決まらない
        assert_eq!(sim.city_stats()[21..26], [0.0; 5]);
        assert_eq!(sim.city_stats()[26], 0.0, "主の網がないので印もない");
        sim.advance(chizu_core::world::growth::GROWTH_INTERVAL as u32 + 1);
        let buildings = sim.buildings();
        let count = sim.world().buildings().len();
        assert!(count > 0, "住宅が建たない");
        assert_eq!(buildings.len(), count * 7);
        assert_eq!(buildings[4], f64::from(ZoneKind::Residential as u8));
        assert_eq!(buildings[5], 1.0);
        assert_eq!(buildings[6], 0.0, "施設がないので電気も水道も届かない");
        // 建物のマスにだけ、建物のビットが立つ
        let tiles = sim.chunk_tiles(ChunkCoord::new(0, 0));
        let side = CHUNK_SIDE as i64;
        for (i, t) in tiles.iter().enumerate() {
            let at = TilePos::new(i as i64 % side, i as i64 / side);
            let built = sim
                .world()
                .buildings()
                .iter()
                .any(|(_, b)| rect_contains(b.area, at));
            assert_eq!(t & TILE_BUILDING != 0, built, "{at:?}");
        }
        // 道路の下側に発電所と浄水場を置くと、どちらも届き、版が変わる
        let before = sim.buildings_version();
        for (kind, x) in [(ServiceKind::PowerPlant, 16), (ServiceKind::WaterPump, 20)] {
            sim.submit(Command::PlaceBuilding {
                kind,
                at: TilePos::new(x, 9),
                rotation: 2,
            })
            .unwrap();
        }
        assert!(
            sim.take_reports()
                .iter()
                .all(|r| r.outcome == ApplyOutcome::Applied)
        );
        assert_ne!(sim.buildings_version(), before);
        assert_eq!(sim.buildings()[6], 3.0);
        assert_eq!(
            sim.facilities()[4],
            f64::from(ServiceKind::PowerPlant as u8)
        );
        assert_eq!(sim.facilities().len(), 10);
        let stats = sim.city_stats();
        let capacity = |k: ServiceKind| k.capacity() as f64;
        assert_eq!(
            stats[7..9],
            [
                capacity(ServiceKind::PowerPlant),
                capacity(ServiceKind::WaterPump)
            ]
        );
        assert!(stats[9] > 0.0);
        let stats = sim.city_stats();
        // 需要の内訳は、種類ごとに足し合わせると需要になる。
        let mut at = CITY_STATS_FIXED;
        for zone in 0..4 {
            let n = stats[at] as usize;
            let sum: f64 = (0..n).map(|i| stats[at + 2 + 2 * i]).sum();
            assert_eq!(sum, stats[3 + zone], "{zone}");
            at += 1 + 2 * n;
        }
        assert_eq!(at, stats.len());
        assert_eq!(stats[0], count as f64);
        assert!(stats[1] > 0.0);
        assert_ne!(sim.buildings_version(), version);
        sim.advance(20_000);
        let o = sim.overview();
        assert!(o.len() >= OVERVIEW_LENGTH && (o.len() - OVERVIEW_LENGTH) % 3 == 0);
        assert!(o[0] >= 0.0, "{o:?}");
        let ages: f64 = o[OVERVIEW_LENGTH - 4..OVERVIEW_LENGTH - 1].iter().sum();
        assert_eq!(ages, sim.world().population().citizen_count() as f64);
    }

    #[test]
    fn overview_reports_lots_stalled_on_a_network_without_facilities() {
        let mut sim = Sim::new(0);
        sim.submit(road((10, 10), (30, 10))).unwrap();
        sim.submit(Command::PaintZone {
            area: TileRect::from_corners(TilePos::new(10, 11), TilePos::new(30, 16)),
            zone: Some(Zone::Residential),
        })
        .unwrap();
        sim.advance(chizu_core::world::growth::GROWTH_INTERVAL as u32 + 1);
        let o = sim.overview();
        let [blocked, no_power, no_water] = [o[9], o[10], o[11]];
        assert!(blocked > 0.0, "{o:?}");
        assert_eq!([no_power, no_water], [blocked, blocked], "{o:?}");
        assert!(o[12..PARKING_AT].iter().all(|v| *v == 0.0), "{o:?}");
        // 発電所だけなら水道だけが、浄水場だけなら電気だけが足りない
        let place = |sim: &mut Sim, kind, x| {
            sim.submit(Command::PlaceBuilding {
                kind,
                at: TilePos::new(x, 9),
                rotation: 2,
            })
            .unwrap();
            sim.advance(chizu_core::world::growth::GROWTH_INTERVAL as u32 + 1);
        };
        place(&mut sim, ServiceKind::PowerPlant, 16);
        let o = sim.overview();
        assert!(o[10] == 0.0 && o[11] > 0.0, "{o:?}");
        place(&mut sim, ServiceKind::WaterPump, 20);
        assert_eq!(sim.overview()[9], 0.0);
    }

    #[test]
    fn growth_stalls_point_at_the_network_without_facilities() {
        let mut sim = Sim::new(0);
        assert_eq!(sim.overview().len(), OVERVIEW_LENGTH);
        sim.submit(road((10, 10), (30, 10))).unwrap();
        sim.submit(Command::PaintZone {
            area: TileRect::from_corners(TilePos::new(10, 11), TilePos::new(30, 16)),
            zone: Some(Zone::Residential),
        })
        .unwrap();
        sim.advance(chizu_core::world::growth::GROWTH_INTERVAL as u32 + 1);
        let o = sim.overview();
        let s = &o[OVERVIEW_LENGTH..];
        assert_eq!(s.len(), 3, "{s:?}");
        assert!(
            (10.0..=30.0).contains(&s[0]) && (10.0..=16.0).contains(&s[1]),
            "{s:?}"
        );
        assert_eq!(s[2], 3.0, "{s:?}");
    }

    /// 何も塗っていない街では、基礎需要があっても 1 にならない。
    #[test]
    fn lot_shortage_is_zero_for_zones_never_painted() {
        let sim = Sim::new(404);
        let flags = sim.lot_shortage();
        assert_eq!(flags, vec![0.0; 4]);
        assert!(sim.city_stats()[3] > 0.0);
    }

    #[test]
    fn a_new_city_has_no_parking_shortage() {
        assert!(Sim::new(0).parking_shortage().is_empty());
    }

    /// つながっていない通りの発電所は、孤立した施設として出る。余りは主の網だけで数え、ほかの網に分ける。
    #[test]
    fn isolated_facilities_and_main_network_numbers_are_reported_apart() {
        let mut sim = Sim::new(0);
        assert!(sim.isolated_facilities().is_empty());
        sim.submit(road((10, 10), (30, 10))).unwrap();
        // 住民が入るよう、高速道路の端から主の網につなぐ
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
        sim.submit(Command::PaintZone {
            area: TileRect::from_corners(TilePos::new(10, 11), TilePos::new(30, 16)),
            zone: Some(Zone::Residential),
        })
        .unwrap();
        // 主の網には浄水場だけを置くので、電気が足りない
        sim.submit(Command::PlaceBuilding {
            kind: ServiceKind::WaterPump,
            at: TilePos::new(24, 9),
            rotation: 2,
        })
        .unwrap();
        // 離れた通りに、建物のない発電所を置く
        sim.submit(road((10, 40), (30, 40))).unwrap();
        sim.submit(Command::PlaceBuilding {
            kind: ServiceKind::PowerPlant,
            at: TilePos::new(20, 39),
            rotation: 2,
        })
        .unwrap();
        sim.advance(
            chizu_core::TICKS_PER_DAY as u32
                + chizu_core::world::growth::GROWTH_INTERVAL as u32 * 3,
        );
        let stats = sim.city_stats();
        assert!(stats[9] > 0.0, "{stats:?}");
        assert!(stats[26] > 0.0, "主の網の印がある: {stats:?}");
        let power = ServiceKind::PowerPlant.capacity() as f64;
        // 主の網の電気は 0、合計は 1 基ぶん。ほかの網は電気だけが 1 つある。
        assert_eq!(stats[7], power, "{stats:?}");
        assert_eq!(
            stats[16..21],
            [
                0.0,
                ServiceKind::WaterPump.capacity() as f64,
                stats[9],
                1.0,
                0.0
            ]
        );
        // 主の網は電気が 0 で足りない。水道は余りがあるので正、電気は負の人数になる。
        assert!(sim.world().housed_citizens() > 0, "住民が入っていない");
        assert_eq!(stats[23], 1.0, "{stats:?}");
        assert!(stats[21] < 0.0 && stats[22] > 0.0, "{stats:?}");
        // 施設 1 基で増える人数は、供給量を 1 人あたりの需要で割った値で、余りの人数と同じ式である
        let (citizens, need) = (sim.world().housed_citizens(), stats[9] as u64);
        for (at, kind) in [(24, ServiceKind::PowerPlant), (25, ServiceKind::WaterPump)] {
            let want =
                chizu_core::service::headroom_people(i128::from(kind.capacity()), need, citizens)
                    .unwrap();
            assert_eq!(stats[at], want as f64, "{stats:?}");
            assert!(stats[at] > 0.0);
        }
        let isolated = sim.isolated_facilities();
        assert_eq!(isolated.len(), 3, "{isolated:?}");
        assert_eq!(isolated[2], f64::from(ServiceKind::PowerPlant as u8));
        assert!((10.0..=30.0).contains(&isolated[0]) && isolated[1] >= 39.0 && isolated[1] <= 41.0);
    }

    #[test]
    fn overview_shows_power_short_when_only_a_water_pump_stands() {
        let mut sim = Sim::new(0);
        sim.submit(road((10, 10), (30, 10))).unwrap();
        sim.submit(Command::PaintZone {
            area: TileRect::from_corners(TilePos::new(10, 11), TilePos::new(30, 16)),
            zone: Some(Zone::Residential),
        })
        .unwrap();
        sim.submit(Command::PlaceBuilding {
            kind: ServiceKind::WaterPump,
            at: TilePos::new(20, 9),
            rotation: 2,
        })
        .unwrap();
        sim.advance(chizu_core::world::growth::GROWTH_INTERVAL as u32 * 2);
        let o = sim.overview();
        assert!(o[9] > 0.0 && o[10] > 0.0 && o[11] == 0.0, "{o:?}");
    }

    #[test]
    fn overview_starts_neutral_and_points_at_the_first_milestone() {
        let sim = Sim::new(0);
        let o = sim.overview();
        assert!(o.len() >= OVERVIEW_LENGTH && (o.len() - OVERVIEW_LENGTH) % 3 == 0);
        assert_eq!(o[0], 0.0);
        assert_eq!(o[2..5], [50.0, 50.0, 50.0]);
        assert_eq!(o[5], 0.0);
        assert_eq!(o[6], 250.0);
        assert_eq!(o[7], 6.0);
        assert_eq!(o[8], 9.0);
        assert!(o[9..PARKING_AT].iter().all(|v| *v == 0.0));
        // 駐車場と環境の点数は、ほかの要素と同じく中立の値から始まる。公共サービスは求められていないので満点である
        assert_eq!(
            o[PARKING_AT..OVERVIEW_LENGTH],
            [
                50.0, 50.0, 50_000.0, 0.0, 100.0, 0.0, 10_000.0, 100.0, 0.0, 0.0, 0.0, 0.0
            ]
        );
        assert!(o[OVERVIEW_LENGTH..].is_empty());
    }

    #[test]
    fn happiness_causes_follow_the_core() {
        let empty = Sim::new(0).happiness_causes();
        assert_eq!(empty[..2], [0.0, -1.0]);
        assert!(empty[2..].iter().all(|v| *v == 0.0), "{empty:?}");
        let mut sim = crate::inspect::tests::town(false);
        sim.advance(600);
        let core = sim.world().happiness_causes();
        let got = sim.happiness_causes();
        assert_eq!(got.len(), 2 + 2 * HappinessCause::ALL.len());
        for c in HappinessCause::ALL {
            let at = 2 + 2 * c as usize;
            let e = core.of(c);
            assert_eq!(got[at], e.centi as f64 / 100.0, "{c:?}");
            assert_eq!(got[at + 1], e.citizens as f64, "{c:?}");
        }
        assert!(got[0] > 0.0, "{got:?}");
        assert!(got[2..].iter().any(|v| *v > 0.0), "{got:?}");
    }

    #[test]
    fn service_texts_do_not_count_the_highway_as_a_road() {
        // 高速道路が東へ出ていく種を選び、その先のチャンクを買って高速道路の脇に置けるようにする
        let seed = (0..256)
            .find(|s| {
                let line = chizu_core::world::highway_line(*s);
                // 南に 10 マスの道路を引くので、同じチャンクの中に収まる位置を選ぶ
                line.step == (1, 0) && line.start.y <= 50
            })
            .expect("東へ出る高速道路の種がない");
        let a = chizu_core::world::highway_line(seed).start.y;
        let mut sim = Sim::new(seed);
        sim.submit(Command::BuyChunk {
            coord: ChunkCoord::new(2, 0),
        })
        .unwrap();
        // 高速道路のすぐ南で、東の縦の普通の道路にも面するマス
        sim.submit(road((132, a + 1), (132, a + 10))).unwrap();
        let outcomes: Vec<_> = sim.take_reports().iter().map(|r| r.outcome).collect();
        assert!(
            outcomes.iter().all(|o| *o == ApplyOutcome::Applied),
            "{seed} {a} {outcomes:?}"
        );
        let probe = sim.service_deny_texts(ServiceKind::WaterPump, TilePos::new(131, a + 1));
        // 0（北の高速道路に向く）は置けず、1（東の普通の道路に向く）は置ける
        assert!(probe[0].is_some());
        assert_eq!(probe[1], None);
        // 高速道路にしか面していないマスには、どの向きでも置けない。高速道路には歩道がないので、
        // 北に向けると「道路に面していない」になる
        let lonely = sim.service_deny_texts(ServiceKind::WaterPump, TilePos::new(150, a + 1));
        assert_eq!(
            lonely[0].as_deref(),
            Some(deny_text(DenyReason::NoRoadAccess))
        );
        assert!(lonely.iter().all(Option::is_some), "{lonely:?}");
    }

    /// 施設を置けないときは何に重なったかを、置いて建物が消えたときは棟の数を、画面へ送る。
    #[test]
    fn placing_a_facility_tells_what_is_in_the_way_and_what_it_removed() {
        let mut sim = crate::inspect::tests::town(false);
        let place = |x: i64, y: i64| Command::PlaceBuilding {
            kind: ServiceKind::WaterPump,
            at: TilePos::new(x, y),
            rotation: 0,
        };
        sim.take_reports();
        sim.submit(place(20, 10)).unwrap();
        let denied = sim.take_reports().remove(0);
        assert_eq!(denied.outcome, ApplyOutcome::Denied(DenyReason::Occupied));
        assert_eq!(denied.note.as_deref(), Some("道路と重なる"));
        let texts = sim.service_deny_texts(ServiceKind::WaterPump, TilePos::new(20, 10));
        assert_eq!(texts[0].as_deref(), Some("道路と重なる"));
        let blocked = &sim.service_sites(ServiceKind::WaterPump, TilePos::new(20, 10))[0];
        assert_eq!((blocked[1], blocked[4]), (2.0, 10.0), "{blocked:?}");

        let home = sim
            .world()
            .buildings()
            .iter()
            .next()
            .expect("建物がない")
            .1
            .front;
        let site = sim.service_sites(ServiceKind::WaterPump, home)[0].clone();
        assert!(site[2] >= 1.0, "{site:?}");
        assert_eq!(site.len(), 3 + 2 * site[1] as usize + 4 * site[2] as usize);
        let before = sim.world().buildings().iter().count();
        sim.submit(place(home.x, home.y)).unwrap();
        let done = sim.take_reports().remove(0);
        assert_eq!(done.outcome, ApplyOutcome::Applied);
        assert_eq!(
            before - sim.world().buildings().iter().count(),
            site[2] as usize
        );
        let note = done.note.expect("消えた建物の文がない");
        assert!(
            note.starts_with(&format!("敷地の建物 {} 棟を取り壊した", site[2])),
            "{note}"
        );
    }

    #[test]
    fn bulldoze_preview_lists_the_whole_segment_for_one_tile() {
        let mut sim = Sim::new(0);
        sim.submit(road((10, 10), (30, 10))).unwrap();
        let before = sim.world().network().road_tile_count();
        let p = sim.bulldoze_preview(TilePos::new(20, 10), TilePos::new(20, 10));
        // 道路のマス、施設、建物、家をなくす世帯、区間、線路のマス、駅、線路の数の順で、区間は両端のマスで指す
        assert_eq!(&p[..8], &[21.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
        assert_eq!(&p[8..12], &[10.0, 10.0, 30.0, 10.0]);
        // 区間のあとに、消える道路のマスが 21 個 [x, y] で続く
        assert_eq!(p.len(), 12 + 2 * 21);
        assert_eq!(&p[12..16], &[10.0, 10.0, 11.0, 10.0]);
        // 見積もりでは街は変わらず、世界の外は空を返す
        assert_eq!(sim.world().network().road_tile_count(), before);
        let far = TilePos::new(1 << 40, 0);
        assert!(sim.bulldoze_preview(far, far).is_empty());
    }

    #[test]
    fn bulldoze_preview_lists_the_rail_and_the_station() {
        let mut sim = Sim::new(0);
        sim.submit(road((0, 10), (30, 10))).unwrap();
        // 敷地は x 3〜12、y 7〜9 で、駅の線路は y = 8 の x 3〜12 である
        sim.submit(Command::PlaceBuilding {
            kind: ServiceKind::Station,
            at: TilePos::new(12, 9),
            rotation: 2,
        })
        .unwrap();
        sim.submit(Command::BuildRail {
            from: TilePos::new(12, 8),
            to: TilePos::new(20, 8),
        })
        .unwrap();
        assert_eq!(sim.world().rail().tracks().count(), 2);
        let p = sim.bulldoze_preview(TilePos::new(5, 7), TilePos::new(15, 8));
        // 駅と、範囲にかかる駅の線路と外の線路が消える。線路のマスは x 3〜20 の 18 マス
        assert_eq!(&p[..8], &[0.0, 0.0, 0.0, 0.0, 0.0, 18.0, 1.0, 2.0]);
        assert_eq!(&p[8..12], &[3.0, 7.0, 12.0, 9.0]);
        // 線路のマスの一覧が、数と同じ 18 個 [x, y] で続く
        assert_eq!(p.len(), 8 + 4 * 3 + 2 * 18);
    }

    #[test]
    fn rail_probe_gives_the_reason_and_the_cost_without_changing_the_city() {
        let mut sim = Sim::new(0);
        sim.submit(road((0, 10), (30, 10))).unwrap();
        let money = sim.world().money();
        // 空き地に引ける線路は、理由がなく、中核の建設費と同じ額になる
        let (reason, cost, _) = sim.rail_probe(TilePos::new(2, 4), TilePos::new(12, 4), false);
        assert_eq!(reason, None);
        assert_eq!(
            cost,
            chizu_core::rail::rail_cost(
                &Line::between(TilePos::new(2, 4), TilePos::new(12, 4)).unwrap()
            )
            .0
        );
        // 道路に沿う線路は断る。道路の区間の途中を横切る線路は踏切になる
        let (reason, _, _) = sim.rail_probe(TilePos::new(5, 10), TilePos::new(15, 10), false);
        assert_eq!(reason.as_deref(), Some(deny_text(DenyReason::Occupied)));
        let (reason, _, _) = sim.rail_probe(TilePos::new(5, 6), TilePos::new(5, 14), false);
        assert_eq!(reason, None);
        // 道路の端（ノード）で始まる線路は、踏切のマスにノードを置くので断る
        let (reason, _, _) = sim.rail_probe(TilePos::new(0, 10), TilePos::new(0, 14), false);
        assert_eq!(
            reason.as_deref(),
            Some(deny_text(DenyReason::NodeOnCrossing))
        );
        // 直線でない指定は形の誤りとして断り、建設費は 0
        let (reason, cost, _) = sim.rail_probe(TilePos::new(0, 0), TilePos::new(5, 2), false);
        assert!(reason.is_some());
        assert_eq!(cost, 0);
        assert_eq!(sim.world().money(), money);
        assert_eq!(sim.world().rail().tracks().count(), 0);
    }

    /// 高架の線路は、坂になる端と、地上より高い建設費を引く前に示し、引いたあとは高さの番号が付く。
    #[test]
    fn elevated_rails_carry_their_ramps_and_levels() {
        let mut sim = Sim::new(0);
        let t = TilePos::new;
        sim.submit(road((16, 0), (16, 20))).unwrap();
        sim.submit(Command::BuildRail {
            from: t(0, 8),
            to: t(4, 8),
        })
        .unwrap();
        let (from, to) = (t(4, 8), t(24, 8));
        let (reason, cost, ramps) = sim.rail_probe(from, to, true);
        assert_eq!((reason, cost, ramps), (None, 20 * 1500, [9, 0]));
        let (reason, _, ramps) = sim.rail_probe(from, t(10, 8), true);
        assert_eq!(reason.as_deref(), Some(deny_text(DenyReason::RampTooShort)));
        assert_eq!(ramps, [9, 0]);
        let before = sim.rail_revision();
        sim.submit(Command::BuildElevatedRail { from, to }).unwrap();
        assert!(sim.rail_revision() > before);
        let levels: Vec<f64> = sim
            .rail_tracks()
            .chunks(8)
            .map(|c| if c[0] > c[2] { -c[7] } else { c[7] })
            .collect();
        assert_eq!(levels, [0.0, 2.0, 3.0]);
    }

    #[test]
    fn rail_probe_names_the_junction_that_is_too_close_to_a_crossing() {
        let mut sim = Sim::new(0);
        sim.submit(road((0, 10), (30, 10))).unwrap();
        sim.submit(road((20, 0), (20, 20))).unwrap();
        // 交差点 (20, 10) の隣の踏切になる線路は、近い交差点のマスを文に添えて断る
        let (reason, _, _) = sim.rail_probe(TilePos::new(10, 11), TilePos::new(30, 11), false);
        let reason = reason.expect("断る");
        assert!(
            reason.starts_with(deny_text(DenyReason::CrossingNearJunction)),
            "{reason}"
        );
        assert!(
            reason.contains("(20, 11)") && reason.contains("(20, 10)"),
            "{reason}"
        );
        // 1 マス挟めば引ける
        let (reason, _, _) = sim.rail_probe(TilePos::new(10, 12), TilePos::new(30, 12), false);
        assert_eq!(reason, None);
    }

    #[test]
    fn rail_lines_carry_the_wait_places_and_the_cap_limit_when_the_cap_is_positive() {
        let world =
            World::new_with_money(0, chizu_core::Money(1_000_000_000)).with_unlimited_land();
        let mut sim = Sim::from_parts(world, CommandLog::new());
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
        let data = sim.rail_lines();
        let (id, line) = {
            let rail = sim.world().rail();
            let (id, line) = rail.lines().next().unwrap();
            (id, line.cap())
        };
        let c = sim.world().rail().line_capacity(id).unwrap();
        assert!(line > 0);
        // 見出しの 12 番目が待てる所の数、13 番目が理由に挙げる路線の数、14 番目が終点で折り返せる本数
        assert_eq!(data[11], c.wait_places as f64);
        assert_eq!(data[12], 0.0);
        assert_eq!(data[13], f64::from(c.turn_cap));
        // 両端の駅でホーム 2 つに列車が入れるので、折り返せる本数は上限より小さくなく、決めている終点はない
        assert_eq!(&data[14..18], &[0.0; 4]);
        // 上限は待てる所の数で決まり、区画の分け前は出ない。折り返せる本数を区画の分で抑えてもいない
        assert_eq!(data[18], 1.0);
        assert_eq!(&data[19..26], &[0.0; 7]);
        // 見出し 26 個、駅 2 つ、線路 n 本のあとに理由の路線が続かない
        assert_eq!(data.len(), 26 + 4 + data[10] as usize * 5);
    }

    #[test]
    fn rail_data_follows_the_commands() {
        let mut sim = Sim::new(0);
        sim.submit(road((0, 10), (30, 10))).unwrap();
        let before = sim.rail_revision();
        assert!(sim.rail_tracks().is_empty());
        assert!(sim.rail_stations().is_empty());
        sim.submit(Command::PlaceBuilding {
            kind: ServiceKind::Station,
            at: TilePos::new(12, 9),
            rotation: 2,
        })
        .unwrap();
        sim.submit(Command::BuildRail {
            from: TilePos::new(12, 8),
            to: TilePos::new(20, 8),
        })
        .unwrap();
        assert!(sim.rail_revision() > before);
        // 駅の線路と外の線路の 2 本で、駅の線路だけ印が立つ
        let tracks = sim.rail_tracks();
        assert_eq!(tracks.len(), 16);
        assert_eq!(tracks.iter().skip(4).step_by(8).sum::<f64>(), 1.0);
        // 駅の敷地と道路へ向かう向き
        let stations = sim.rail_stations();
        assert_eq!(&stations[..6], &[3.0, 7.0, 12.0, 9.0, 0.0, 1.0]);
        // 表の道路の側にだけ出入口がある。裏に道路を引くと、2 つ目が付く
        assert_eq!((stations[7], stations[8]), (10.0, 1.0));
        assert_eq!(&stations[9..], &[0.0; 3]);
        let before = sim.rail_revision();
        sim.submit(road((0, 6), (30, 6))).unwrap();
        assert!(sim.rail_revision() > before);
        assert_eq!(
            sim.rail_stations()[9..],
            [stations[6].clamp(3.0, 12.0), 6.0, 1.0]
        );
        // 駅は施設の記号と名前を出すため、施設の並びの最後に添える
        let facilities = sim.facilities();
        assert_eq!(
            &facilities[facilities.len() - 5..],
            &[3.0, 7.0, 12.0, 9.0, 5.0]
        );
        // 線路の維持費が収支の運賃の手前に出る
        let finance = sim.finance();
        assert_eq!(finance.len(), 47);
        assert_eq!(finance[16], sim.world().finances().rail_upkeep.0 as f64);
        assert!(finance[16] > 0.0);
    }

    #[test]
    fn the_station_changes_the_buildings_version() {
        let mut sim = Sim::new(0);
        sim.submit(road((0, 10), (30, 10))).unwrap();
        let before = sim.buildings_version();
        sim.submit(Command::PlaceBuilding {
            kind: ServiceKind::Station,
            at: TilePos::new(12, 9),
            rotation: 2,
        })
        .unwrap();
        assert_ne!(sim.buildings_version(), before);
    }

    #[test]
    fn cached_buildings_version_follows_supply_changes() {
        let mut sim = Sim::new(0);
        sim.submit(road((10, 10), (30, 10))).unwrap();
        // 段階が上がるには住む世帯で埋まる必要があるので、外の世界とつなぐ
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
            area: TileRect::from_corners(TilePos::new(10, 11), TilePos::new(30, 16)),
            zone: Some(Zone::Residential),
        })
        .unwrap();
        // 建つ、供給が届く、段階が上がって需要が増える、を 1 tick ずつ確かめる
        let mut supplied = false;
        for _ in 0..(chizu_core::TICKS_PER_DAY + GROWTH_INTERVAL * 3) {
            sim.advance(1);
            assert_eq!(
                sim.buildings_version(),
                sim.buildings_hash(),
                "tick {}",
                sim.world().tick().0
            );
            supplied |= sim.world().buildings().iter().any(|(_, b)| b.supply.power);
        }
        assert!(supplied, "供給が届かない");
        assert!(
            sim.world().buildings().iter().any(|(_, b)| b.level > 1),
            "段階が上がらない"
        );
    }

    #[test]
    fn cached_buildings_version_never_misses_a_change() {
        let mut sim = Sim::new(0);
        sim.submit(road((10, 10), (30, 10))).unwrap();
        sim.submit(Command::PaintZone {
            area: TileRect::from_corners(TilePos::new(10, 11), TilePos::new(30, 16)),
            zone: Some(Zone::Residential),
        })
        .unwrap();
        let fresh = |sim: &Sim| sim.buildings_hash();
        let mut changes = 0;
        let mut last = sim.buildings_version();
        for _ in 0..(GROWTH_INTERVAL * 5) {
            sim.advance(1);
            let v = sim.buildings_version();
            assert_eq!(v, fresh(&sim), "tick {}", sim.world().tick().0);
            if v != last {
                changes += 1;
            }
            last = v;
        }
        assert!(changes > 0, "建物が建たない");
        // 道路を消すと建物も消え、版が変わり、数字は 0 に戻る
        sim.submit(Command::Bulldoze {
            area: TileRect::from_corners(TilePos::new(10, 10), TilePos::new(30, 10)),
        })
        .unwrap();
        assert!(sim.world().buildings().is_empty());
        assert_ne!(sim.buildings_version(), last);
        assert_eq!(sim.buildings_version(), fresh(&sim));
        assert_eq!(sim.city_stats()[..3], [0.0, 0.0, 0.0]);
    }

    #[test]
    fn tiles_carry_roads_zones_and_zonable_tiles() {
        let mut sim = Sim::new(0);
        let origin = ChunkCoord::new(0, 0);
        // 道路の 6 マス先は塗れて、7 マス先は塗れない
        sim.submit(road((10, 10), (20, 10))).unwrap();
        let tile = |sim: &Sim, x: usize, y: usize| sim.chunk_tiles(origin)[y * CHUNK_SIDE + x];
        assert_ne!(tile(&sim, 15, 10) & TILE_ROAD, 0);
        assert_eq!(tile(&sim, 15, 10) & TILE_ZONABLE, 0);
        assert_ne!(tile(&sim, 15, 16) & TILE_ZONABLE, 0);
        assert_eq!(tile(&sim, 15, 17) & TILE_ZONABLE, 0);
        let before = sim.chunk_tiles_version(origin);
        sim.submit(Command::PaintZone {
            area: TileRect::from_corners(TilePos::new(12, 11), TilePos::new(14, 12)),
            zone: Some(Zone::Commercial),
        })
        .unwrap();
        assert_eq!(
            (tile(&sim, 13, 12) >> TILE_ZONE_SHIFT) & TILE_ZONE_MASK,
            ZoneKind::Commercial as u8
        );
        assert_ne!(sim.chunk_tiles_version(origin), before);
        // 隣のチャンクのすぐそばに道路を引くと、こちらのチャンクの版が変わらなくても送り直す
        let east = ChunkCoord::new(1, 0);
        let east_before = sim.chunk_tiles_version(east);
        sim.submit(road((60, 30), (60, 40))).unwrap();
        assert_ne!(sim.chunk_tiles_version(east), east_before);
        assert_ne!(sim.chunk_tiles(east)[30 * CHUNK_SIDE] & TILE_ZONABLE, 0);
    }

    /// 低密度の住宅のマスは `Zone` の値 5 で送り、高密度の住宅（1）と画面で見分けられる。
    #[test]
    fn low_density_tiles_go_to_the_screen_as_their_own_zone() {
        let mut sim = Sim::new(0);
        let origin = ChunkCoord::new(0, 0);
        sim.submit(road((10, 10), (20, 10))).unwrap();
        sim.submit(Command::PaintZone {
            area: TileRect::from_corners(TilePos::new(12, 11), TilePos::new(14, 12)),
            zone: Some(Zone::ResidentialLow),
        })
        .unwrap();
        sim.submit(Command::PaintZone {
            area: TileRect::from_corners(TilePos::new(16, 11), TilePos::new(18, 12)),
            zone: Some(Zone::Residential),
        })
        .unwrap();
        let tiles = sim.chunk_tiles(origin);
        let code = |x: usize| (tiles[12 * CHUNK_SIDE + x] >> TILE_ZONE_SHIFT) & TILE_ZONE_MASK;
        assert_eq!(code(13), 5);
        assert_eq!(code(17), 1);
    }

    #[test]
    fn chunks_outside_memory_read_as_fresh_unowned_chunks() {
        let sim = Sim::new(0);
        let start = ChunkCoord::new(0, 0);
        assert!(sim.chunk_owned(start));
        assert_ne!(sim.chunk_version(start), 0);
        let far = ChunkCoord::new(40, -40);
        assert!(!sim.chunk_owned(far));
        assert_eq!(sim.chunk_version(far), 0);
    }

    #[test]
    fn buying_a_chunk_changes_its_version() {
        let mut sim = Sim::new(0);
        let coord = ChunkCoord::new(2, 0);
        let before = sim.chunk_version(coord);
        sim.submit(Command::BuyChunk { coord }).unwrap();
        sim.advance(1);
        assert!(sim.chunk_owned(coord));
        assert_ne!(sim.chunk_version(coord), before);
    }

    #[test]
    fn command_applies_before_the_current_tick_steps() {
        let mut sim = Sim::new(0);
        sim.advance(2);
        let speed = SimSpeed::new(4).unwrap();
        assert_eq!(sim.submit(Command::SetSimSpeed { speed }), Ok(0));
        assert_eq!(sim.log().entries()[0].tick, Tick(2));
        assert_eq!(sim.world().speed(), speed);
        assert_eq!(sim.world().tick(), Tick(2));
    }

    #[test]
    fn state_right_after_submit_matches_replay() {
        let mut sim = Sim::new(2);
        sim.advance(4);
        sim.submit(road((0, 0), (4, 0))).unwrap();
        sim.submit(Command::Bulldoze {
            area: TileRect::from_corners(TilePos::new(0, 0), TilePos::new(4, 0)),
        })
        .unwrap();
        let mut world = World::new(2);
        chizu_core::replay(&mut world, sim.log(), 4);
        assert_eq!(world.state_hash(), sim.world().state_hash());
        // そこから続けても、同じコマンドを二度は適用しない
        sim.advance(3);
        chizu_core::replay(&mut world, sim.log(), 3);
        assert_eq!(world.state_hash(), sim.world().state_hash());
    }

    #[test]
    fn building_while_paused_matches_replay() {
        let mut sim = Sim::new(5);
        sim.advance(3);
        sim.set_paused(true);
        sim.submit(road((0, 0), (5, 0))).unwrap();
        sim.submit(road((2, -3), (2, 3))).unwrap();
        let version = World::new(5).network().version();
        assert_eq!(sim.network_version(), version + 2, "止めたままでも建つ");
        assert_eq!(sim.world().tick(), Tick(3));
        sim.set_paused(false);
        sim.advance(2);
        sim.submit(road((0, 0), (0, 5))).unwrap();
        sim.advance(1);
        let mut world = World::new(5);
        chizu_core::replay(&mut world, sim.log(), 6);
        assert_eq!(world.tick(), sim.world().tick());
        assert_eq!(world.state_hash(), sim.world().state_hash());
    }

    #[test]
    fn invalid_command_is_not_recorded() {
        let mut sim = Sim::new(0);
        let bad = Command::SetTaxRate {
            zone: ZoneKind::Office,
            permille: MAX_TAX_PERMILLE + 1,
        };
        assert!(matches!(sim.submit(bad), Err(RecordError::Invalid(_))));
        assert!(sim.log().is_empty());
    }

    #[test]
    fn finance_follows_tax_rate_commands_and_the_log() {
        let mut sim = Sim::new(0);
        let before = sim.finance();
        assert_eq!(before.len(), 47);
        assert_eq!(before[0], f64::from(MAX_TAX_PERMILLE));
        // 住宅、商業、工業、オフィスの順の税率
        assert_eq!(&before[1..5], &[100.0; 4]);
        let set = Command::SetTaxRate {
            zone: ZoneKind::Commercial,
            permille: 170,
        };
        sim.submit(set).unwrap();
        sim.advance(1);
        let after = sim.finance();
        assert_eq!(&after[1..5], &[100.0, 170.0, 100.0, 100.0]);
        // 記録に残る
        assert_eq!(sim.log().len(), 1);
    }

    /// 税率を変えると、建物の表が変わらなくても、街の数字の需要と内訳が変わる。
    #[test]
    fn city_stats_factors_follow_tax_rate_commands() {
        let mut sim = Sim::new(0);
        let before = sim.city_stats();
        // 住宅の内訳の 4 つ目が税で、`[要因の番号, 寄与]` の寄与は 1 つ先にある。
        let tax_at = CITY_STATS_FIXED + 1 + 2 * 3;
        assert_eq!(before[tax_at], f64::from(DemandFactorKind::Tax as u8));
        assert_eq!(before[tax_at + 1], 0.0);
        sim.submit(Command::SetTaxRate {
            zone: ZoneKind::Residential,
            permille: 150,
        })
        .unwrap();
        let after = sim.city_stats();
        assert_eq!(after[tax_at + 1], -25.0);
        assert_eq!(after[3], before[3] - 25.0);
        assert_ne!(before, after);
    }

    /// 電気と水道の分を使い回しても、毎回求め直した値と同じである(道路や施設を足したあとも)。
    #[test]
    fn cached_utility_numbers_match_a_fresh_computation() {
        let fresh = |sim: &Sim| -> Vec<f64> {
            let [power, water, power_short, water_short] =
                crate::layers::utility_totals(sim.world());
            let need: u64 = sim
                .world()
                .buildings()
                .iter()
                .map(|(_, b)| building_demand(b))
                .sum();
            [power, water, need, power_short, water_short]
                .into_iter()
                .chain(crate::layers::utility_gaps(sim.world()))
                .chain(crate::layers::utility_main(sim.world()))
                .map(|v| v as f64)
                .collect()
        };
        let mut sim = Sim::new(0);
        sim.submit(road((0, 5), (10, 5))).unwrap();
        for step in 0..6 {
            assert_eq!(sim.city_stats()[7..21], fresh(&sim)[..], "{step}");
            // 2 回目は使い回しで、同じ値になる。
            assert_eq!(sim.city_stats()[7..21], fresh(&sim)[..], "{step}");
            let kind = if step % 2 == 0 {
                ServiceKind::PowerPlant
            } else {
                ServiceKind::WaterPump
            };
            sim.submit(Command::PlaceBuilding {
                kind,
                at: TilePos::new(2 + 4 * step, 9),
                rotation: 2,
            })
            .ok();
            sim.advance(200);
        }
    }

    const STATS_LAYOUT_FILE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../web/src/protocol/city-stats-layout.json"
    );

    #[test]
    fn city_stats_layout_file_matches() {
        let expected = city_stats_layout_json();
        if std::env::var_os("CHIZU_UPDATE_LAYOUT").is_some() {
            std::fs::write(STATS_LAYOUT_FILE, &expected).unwrap();
        }
        let actual = std::fs::read_to_string(STATS_LAYOUT_FILE).unwrap();
        assert!(
            actual == expected,
            "{STATS_LAYOUT_FILE} が Rust 側の並びと食い違う。\
             CHIZU_UPDATE_LAYOUT=1 cargo test -p chizu-wasm で書き直す"
        );
    }

    #[test]
    fn goals_list_every_field() {
        let sim = Sim::new(7);
        let goals = sim.goals();
        assert_eq!(goals.len(), GOAL_LENGTH * sim.world.goals().len());
        let first = sim.world.goals()[0];
        let next = first.next.unwrap();
        assert_eq!(
            goals[..GOAL_LENGTH],
            [
                0.0,
                first.value as f64,
                0.0,
                0.0,
                1.0,
                next.goal.population as f64,
                next.goal.value as f64,
                next.reward.0 as f64,
                f64::from(next.slots),
                0.0
            ]
        );
    }

    const UNLOCKS_FILE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../web/src/protocol/unlocks.json"
    );

    #[test]
    fn unlocks_file_matches() {
        let expected = unlocks_json();
        if std::env::var_os("CHIZU_UPDATE_LAYOUT").is_some() {
            std::fs::write(UNLOCKS_FILE, &expected).unwrap();
        }
        let actual = std::fs::read_to_string(UNLOCKS_FILE).unwrap_or_default();
        assert!(
            actual == expected,
            "{UNLOCKS_FILE} が Rust 側の一覧と食い違う。\
             CHIZU_UPDATE_LAYOUT=1 cargo test -p chizu-wasm で書き直す"
        );
    }

    const HOME_COUNT_FILE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../web/src/protocol/home-count-fixture.json"
    );

    /// 画面の側は、低密度の家の棟の数を世帯数の式から求める（`web/src/map/lots.ts` の `homeCount`）。
    /// 中核の `Building::households` と食い違わないよう、大きさと段階ごとの世帯数をここで書き出し、画面のテストが読む。
    #[test]
    fn home_count_fixture_matches_the_core_households() {
        let mut sim = Sim::new(0);
        sim.submit(road((10, 10), (30, 10))).unwrap();
        sim.submit(Command::PaintZone {
            area: TileRect::from_corners(TilePos::new(10, 11), TilePos::new(30, 16)),
            zone: Some(Zone::ResidentialLow),
        })
        .unwrap();
        sim.advance(chizu_core::world::growth::GROWTH_INTERVAL as u32 + 1);
        let template = *sim
            .world()
            .buildings()
            .iter()
            .map(|(_, b)| b)
            .next()
            .expect("低密度の家が建たない");
        let mut rows = Vec::new();
        for w in 1..=4i64 {
            for h in 1..=4i64 {
                for level in 1..=5u8 {
                    let mut b = template;
                    b.zone = Zone::ResidentialLow;
                    b.level = level;
                    b.area = TileRect::from_corners(
                        TilePos::new(100, 100),
                        TilePos::new(100 + w - 1, 100 + h - 1),
                    );
                    rows.push(format!(
                        "  {{ \"w\": {w}, \"h\": {h}, \"level\": {level}, \"households\": {} }}",
                        b.households()
                    ));
                }
            }
        }
        let expected = format!("[\n{}\n]\n", rows.join(",\n"));
        if std::env::var_os("CHIZU_UPDATE_LAYOUT").is_some() {
            std::fs::write(HOME_COUNT_FILE, &expected).unwrap();
        }
        let actual = std::fs::read_to_string(HOME_COUNT_FILE).unwrap();
        assert!(
            actual == expected,
            "{HOME_COUNT_FILE} が中核の世帯数と食い違う。\
             CHIZU_UPDATE_LAYOUT=1 cargo test -p chizu-wasm で書き直す"
        );
    }

    fn road(from: (i64, i64), to: (i64, i64)) -> Command {
        Command::BuildRoad {
            from: TilePos::new(from.0, from.1),
            to: TilePos::new(to.0, to.1),
            kind: RoadKind::Small,
        }
    }

    #[test]
    fn signal_lights_list_the_arms_of_each_signal() {
        let mut sim = Sim::new(0);
        sim.submit(road((0, 5), (10, 5))).unwrap();
        sim.submit(road((5, 5), (5, 10))).unwrap();
        assert!(sim.signal_lights().is_empty());
        let node = sim.world().network().node_at(TilePos::new(5, 5)).unwrap();
        sim.submit(Command::SetSignal { node, on: true }).unwrap();
        let lights = sim.signal_lights();
        // T 字路の 3 本の腕。向き合う東西の腕は同じ灯火になり、南の腕とは同時に青にならない。
        assert_eq!(lights.len(), 3 * 5);
        let arms: Vec<&[f64]> = lights.chunks(5).collect();
        for arm in &arms {
            assert_eq!(&arm[..2], &[5.0, 5.0]);
        }
        let light = |dx: f64, dy: f64| {
            arms.iter()
                .find(|a| a[2] == dx && a[3] == dy)
                .map(|a| a[4])
                .unwrap()
        };
        assert_eq!(light(1.0, 0.0), light(-1.0, 0.0));
        assert!(light(1.0, 0.0) != 0.0 || light(0.0, 1.0) != 0.0);
    }

    #[test]
    fn reports_outcomes_and_network_version() {
        let mut sim = Sim::new(0);
        let money = sim.world().money();
        sim.submit(road((0, 0), (4, 0))).unwrap();
        sim.submit(road((0, 0), (4, 0))).unwrap();
        sim.advance(1);
        let reports = sim.take_reports();
        assert_eq!(
            reports
                .iter()
                .map(|r| (r.seq, r.outcome))
                .collect::<Vec<_>>(),
            [
                (0, ApplyOutcome::Applied),
                (1, ApplyOutcome::Denied(DenyReason::Overlap))
            ]
        );
        assert!(sim.take_reports().is_empty());
        let version = sim.network_version();
        assert!(sim.world().money() < money);
        // 外部接続の高速道路は最初からあるので、引いた道路はそのあとに並ぶ
        let segments = sim.road_segments();
        assert_eq!(segments[4..6], [4.0, 0.0]);
        assert_eq!(
            segments[segments.len() - 6..],
            [0.0, 0.0, 4.0, 0.0, 1.0, 0.0]
        );
        let nodes = sim.road_nodes();
        assert_eq!(
            nodes[nodes.len() - 10..],
            [0.0, 0.0, 1.0, 0.0, 0.0, 4.0, 0.0, 1.0, 0.0, 0.0]
        );

        let far = (CHUNK_SIDE as i64) * 3;
        sim.submit(road((far, 0), (far + 2, 0))).unwrap();
        sim.submit(Command::Bulldoze {
            area: TileRect::from_corners(TilePos::new(-5, -5), TilePos::new(-4, -4)),
        })
        .unwrap();
        sim.advance(1);
        let outcomes: Vec<_> = sim.take_reports().iter().map(|r| r.outcome).collect();
        assert_eq!(
            outcomes,
            [
                ApplyOutcome::Denied(DenyReason::NotOwned),
                ApplyOutcome::Denied(DenyReason::NothingToBulldoze)
            ]
        );
        assert_eq!(
            sim.network_version(),
            version,
            "断られたコマンドでは版が変わらない"
        );
    }

    #[test]
    fn advance_matches_replay() {
        let mut sim = Sim::new(3);
        sim.submit(road((0, 0), (6, 6))).unwrap();
        sim.advance(2);
        sim.submit(road((0, 6), (6, 0))).unwrap();
        sim.submit(road((3, 0), (3, 5))).unwrap();
        sim.submit(Command::Bulldoze {
            area: TileRect::from_corners(TilePos::new(3, 4), TilePos::new(3, 5)),
        })
        .unwrap();
        sim.advance(1);
        // 値段は 50,000 から 25,000 ずつ上がるので、4 つ買うと 350,000 使う。
        // 道路の費用を引いた残りは 150,000 に届かず、5 つめは所持金が足りない
        for (cx, cy) in [(2, 0), (3, 0), (-2, 0), (0, 2), (0, -2)] {
            sim.submit(Command::BuyChunk {
                coord: ChunkCoord::new(cx, cy),
            })
            .unwrap();
        }
        sim.advance(3);
        let outcomes: Vec<_> = sim.take_reports().iter().map(|r| r.outcome).collect();
        assert_eq!(
            outcomes,
            [
                [ApplyOutcome::Applied; 8].as_slice(),
                &[ApplyOutcome::Denied(DenyReason::NotEnoughMoney)]
            ]
            .concat()
        );
        let mut world = World::new(3);
        chizu_core::replay(&mut world, sim.log(), 6);
        assert_eq!(world.state_hash(), sim.world().state_hash());
    }

    #[test]
    fn paused_sim_does_not_advance() {
        let mut sim = Sim::new(0);
        sim.set_paused(true);
        sim.advance(5);
        assert_eq!(sim.world().tick(), Tick::ZERO);
        sim.set_paused(false);
        sim.advance(5);
        assert_eq!(sim.world().tick(), Tick(5));
    }

    #[test]
    fn dev_walks_mark_unrecorded_ops_and_refresh_movers() {
        let mut sim = Sim::new(1);
        sim.submit(Command::BuildRoad {
            from: TilePos::new(0, 10),
            to: TilePos::new(30, 10),
            kind: RoadKind::Small,
        })
        .unwrap();
        sim.set_mover_view(Some(TileRect {
            min: TilePos::new(-64, -64),
            max: TilePos::new(127, 127),
        }));
        sim.publish();
        assert!(sim.movers.is_empty());
        assert!(!sim.has_unrecorded_ops());
        // 止めたまま出しても、tick は変わらないが集め直す。
        sim.set_paused(true);
        assert_eq!(
            sim.spawn_dev_walks(TilePos::new(2, 10), TilePos::new(25, 10), 5),
            5
        );
        assert!(sim.has_unrecorded_ops());
        sim.publish();
        assert_eq!(sim.movers.len(), 5);
        sim.set_mover_view(None);
        sim.publish();
        assert!(sim.movers.is_empty());
    }

    /// 車を持てない世帯の数と理由、世帯の多い所が、中核の読み取りと合う。共同の駐車場を置くと、範囲の中の世帯が借りて減る。
    #[test]
    fn carless_counts_match_the_core_and_fall_when_a_lot_is_placed() {
        let (mut sim, _guard) = crate::test_town::carless_town(2);
        let housed = sim.world().carless_households().len();
        assert!(housed > 12, "世帯が足りない: {housed}");
        let out = sim.carless();
        assert_eq!(out[0], housed as f64);
        // 駐車場がないので、理由は範囲に駐車場がないだけ
        assert_eq!(out[1..CARLESS_FIXED], [housed as f64, 0.0, 0.0, 0.0, 0.0]);
        assert!(out.len() > CARLESS_FIXED && (out.len() - CARLESS_FIXED) % 3 == 0);
        let areas = &out[CARLESS_FIXED..];
        assert!(areas.len() / 3 <= CARLESS_AREAS);
        // 区画の数の和は世帯の数以下で、多い順に並ぶ
        let counts: Vec<f64> = areas.chunks(3).map(|a| a[2]).collect();
        assert!(counts.windows(2).all(|w| w[0] >= w[1]), "{counts:?}");
        assert!(counts.iter().sum::<f64>() <= housed as f64);
        // 画面が寄せる先は、世帯のいる区切りの真ん中である
        let lot_at = TilePos::new(24, 9);
        assert_eq!(sim.carless_in_range(lot_at), housed as f64);
        assert_eq!(sim.carless_in_range(TilePos::new(500, 9)), 0.0);

        crate::test_town::place_lot(&mut sim, ServiceKind::ParkingLot, 24);
        // 置いただけでは貸さない。次の移住を見る tick で、範囲の中の世帯が借りる
        assert_eq!(sim.carless()[4], housed as f64, "借りるのを待っている");
        sim.advance(chizu_core::world::people::MIGRATION_INTERVAL as u32);
        let after = sim.carless();
        let rented: u32 = sim.world().car_places().rented_counts().values().sum();
        assert_eq!(rented, 12, "平面の駐車場の 12 台ぶんが借りられる");
        let now = sim.world().carless_households().len();
        assert!(now >= housed - 12, "借りた世帯が減った分より多い");
        assert_eq!(after[0], now as f64);
        assert_eq!(after[2], after[0], "残りは満車");
        assert_eq!(after[1..2], [0.0]);
        assert_eq!(after[4], 0.0);
    }

    #[test]
    fn finance_includes_the_parking_upkeep() {
        let (mut sim, _guard) = crate::test_town::carless_town(0);
        assert_eq!(sim.finance()[12], 0.0);
        crate::test_town::place_lot(&mut sim, ServiceKind::ParkingLot, 24);
        crate::test_town::place_lot(&mut sim, ServiceKind::ParkingGarage, 28);
        sim.advance(1);
        let f = sim.finance();
        let upkeep = ServiceKind::ParkingLot.upkeep_per_day().0
            + ServiceKind::ParkingGarage.upkeep_per_day().0;
        assert_eq!(f[12], upkeep as f64);
        // 発電所と浄水場の欄には入らない
        assert_eq!(f[10], ServiceKind::PowerPlant.upkeep_per_day().0 as f64);
        assert_eq!(f[11], ServiceKind::WaterPump.upkeep_per_day().0 as f64);
        let core = sim.world().finances();
        assert_eq!(core.parking_upkeep.0, upkeep);
    }

    #[test]
    fn finance_ends_with_the_public_services_and_the_school_taxes() {
        let (mut sim, _guard) = crate::test_town::carless_town(0);
        let sold = sim.world().finances().sold_power.0 as f64;
        assert!(sold > 0.0);
        assert_eq!(sim.finance()[46], sold);
        assert_eq!(sim.finance()[36..43], [0.0; 7]);
        crate::test_town::place_lot(&mut sim, ServiceKind::Clinic, 28);
        let clinic = ServiceKind::Clinic.upkeep_per_day().0 as f64;
        assert_eq!(
            sim.finance()[36..43],
            [clinic, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]
        );
    }

    #[test]
    fn finance_ends_with_the_loan() {
        let mut sim = Sim::new(1);
        sim.submit(Command::SetLoan { amount: 25_000 }).unwrap();
        sim.advance(1);
        let f = sim.finance();
        let world = sim.world();
        let interest = world.loan_interest().0 as f64;
        assert_eq!(
            f[43..46],
            [25_000.0, f64::from(world.loan_limit()), interest]
        );
        assert!(interest > 0.0);
    }

    #[test]
    fn finance_includes_the_parking_fee_and_its_income() {
        let (mut sim, _guard) = crate::test_town::carless_town(1);
        let f = sim.finance();
        assert_eq!(f.len(), 47);
        assert_eq!(f[13], f64::from(chizu_core::world::INITIAL_PARKING_FEE));
        assert_eq!(f[14], f64::from(chizu_core::command::MAX_PARKING_FEE));
        assert_eq!(f[15], 0.0);
        crate::test_town::place_lot(&mut sim, ServiceKind::ParkingLot, 24);
        sim.advance(120);
        let rented: u64 = sim
            .world()
            .car_places()
            .rented_counts()
            .values()
            .map(|n| u64::from(*n))
            .sum();
        assert!(rented > 0, "借りた世帯がいない");
        assert_eq!(sim.finance()[15], (rented * 10) as f64);
        sim.submit(Command::SetParkingFee { fee: 30 }).unwrap();
        sim.advance(1);
        assert_eq!(sim.finance()[13], 30.0);
    }

    #[test]
    fn finance_lists_the_policies() {
        let (sim, _guard) = crate::test_town::carless_town(1);
        let f = sim.finance();
        let people = sim.world().housed_citizens() as f64;
        assert!(people > 0.0);
        for (p, v) in Policy::ALL.into_iter().zip(f[21..].chunks(3)) {
            let needs = milestone_population(p.milestone()) as f64;
            // 電気は足りているので、買い足す分はない。
            let cost = people * p.cost_per_citizen().map_or(0, |c| c.0) as f64;
            assert_eq!(v, [0.0, needs, cost], "{p:?}");
        }
    }

    #[test]
    fn finance_includes_the_fare_and_its_income() {
        let (mut sim, _guard) = crate::test_town::carless_town(1);
        let f = sim.finance();
        assert_eq!(f[17], f64::from(chizu_core::rail::INITIAL_FARE));
        assert_eq!(f[18], f64::from(chizu_core::rail::MAX_FARE));
        assert_eq!(f[19], 0.0);
        sim.submit(Command::SetFare { fare: 12 }).unwrap();
        sim.advance(1);
        let f = sim.finance();
        assert_eq!(f[17], 12.0);
        assert_eq!(f[19], sim.world().finances().fares.0 as f64);
    }
}
