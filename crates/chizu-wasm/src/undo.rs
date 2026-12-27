//! 操作の取り消しとやり直し。
//!
//! 操作の直前の街を控えておき、取り消すと、街をまるごとその時点へ戻す。建物、所持金、時刻も操作の前に戻り、
//! 記録からもその操作が消える。残った記録は、はじめからその操作をしなかった街の記録と同じ形なので、
//! 保存データ、フィードバック、リプレイはどれもそのまま使える。中核の状態と記録の形式には何も足さない。
//!
//! 街の控え（`World::to_snapshot`）は大きな街で 10MB を超えるので、操作のたびには取らない。前の控えから
//! あまり進んでいなければ、その控えに記録を少しだけ再生すれば操作の直前の街になる。
//! 止めたまま続けて建てるあいだは、控えは 1 つで足りる。

use std::collections::{BTreeSet, VecDeque};
use std::rc::Rc;

use chizu_core::{Command, CommandLog, RecordedCommand, TICKS_PER_DAY, Tick, World, replay};

/// 前の控えを使い回す、控えからの tick 数の上限。取り消すときに再生する長さの上限でもある。
const REUSE_TICKS: u64 = 50;
/// 前の控えを使い回す、控えからの記録の件数の上限。
const REUSE_COMMANDS: usize = 64;
/// 取り消せる操作の数の上限。
const MAX_STEPS: usize = 50;
/// 控えの大きさの合計の上限（バイト）。超えたら、遠いほうから捨てる。
const MAX_BYTES: usize = 64 << 20;
/// 遊んだ時間がこれより前の操作は戻さない（マイクロ秒）。ずっと前の操作を戻すと、そのあとの街の育ちまで消える。
const MAX_PLAYED_US: u64 = 180_000_000;
/// ゲーム内の時間がこれより前の操作は戻さない。速く回しているときに、何十日も戻さないためである。
const MAX_TICKS: u64 = 3 * TICKS_PER_DAY;

/// 操作の種類（[`command_name`]）と、取り消すかやり直すと移る先の tick。
pub type Step = (&'static str, Tick);

/// ある時点の街の控え。
struct Checkpoint {
    state: Vec<u8>,
    tick: Tick,
    /// 控えたときの記録の件数。
    commands: usize,
}

/// 戻れる時点。`base` に記録を `tick` まで、`commands` 件まで再生した街である。
#[derive(Clone)]
struct Point {
    base: Rc<Checkpoint>,
    tick: Tick,
    commands: usize,
}

struct UndoStep {
    kind: &'static str,
    before: Point,
    /// 操作したときの、遊んだ時間。
    played: u64,
}

struct RedoStep {
    /// 取り消した操作。やり直したら、また取り消せるように積み直す。
    undone: UndoStep,
    /// 取り消す直前の街。
    after: Point,
    /// `undone.before` から `after` までの記録。
    tail: Vec<RecordedCommand>,
}

/// 取り消しかやり直しで移った先の街と、その記録。
pub struct Moved {
    pub world: World,
    pub log: CommandLog,
    /// 取り消した、またはやり直した操作の種類（[`command_name`]）。
    pub kind: &'static str,
}

#[derive(Default)]
pub struct History {
    /// 古い順に並ぶ。最後のものを次に取り消す。
    undo: VecDeque<UndoStep>,
    /// 最後のものを次にやり直す。
    redo: Vec<RedoStep>,
    /// 最後に使った控え。いまの街は、これに記録を再生したものである。
    base: Option<Rc<Checkpoint>>,
    /// 速度から求めた、止めていないあいだの実時間の積み上げ（マイクロ秒）。
    played: u64,
    /// 最後に取り消したかやり直したときの、遊んだ時間と、移った先の tick。
    moved: (u64, Tick),
}

impl History {
    /// 次に取り消す操作の種類と、戻る先の tick。
    pub fn next_undo(&self) -> Option<Step> {
        self.undo.back().map(|s| (s.kind, s.before.tick))
    }

    /// 次にやり直す操作の種類と、移る先の tick。
    pub fn next_redo(&self) -> Option<Step> {
        self.redo.last().map(|s| (s.undone.kind, s.after.tick))
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.base = None;
    }

    /// 操作を適用する直前に呼び、戻る先を控える。操作が効いたら [`History::push`] に渡す。
    /// 速度の切り替えは街を変えないので `None` を返し、取り消す操作に数えない。
    pub fn before(&mut self, world: &World, log: &CommandLog, command: &Command) -> Option<Before> {
        if matches!(command, Command::SetSimSpeed { .. }) {
            return None;
        }
        Some(Before(UndoStep {
            kind: command_name(command),
            before: self.here(world, log),
            played: self.played,
        }))
    }

    /// 効いた操作を、取り消せるものとして積む。新しい操作をしたので、やり直しは捨てる。
    pub fn push(&mut self, before: Before) {
        self.redo.clear();
        self.undo.push_back(before.0);
        self.trim();
    }

    /// 時間を進めたあとに呼ぶ。`speed` は 1 秒に進む tick 数である。古くなった分を捨てる。
    pub fn advanced(&mut self, ticks: u32, speed: u32, now: Tick) {
        self.played += u64::from(ticks) * 1_000_000 / u64::from(speed.max(1));
        let played = self.played;
        let fresh =
            |at: u64, tick: Tick| played - at <= MAX_PLAYED_US && now.0 - tick.0 <= MAX_TICKS;
        while self
            .undo
            .front()
            .is_some_and(|s| !fresh(s.played, s.before.tick))
        {
            self.undo.pop_front();
        }
        // やり直しは後ろから順にしかできず、途中だけを捨てると残りの土台がなくなる。最後に移ってからの長さで、まとめて捨てる。
        if !self.redo.is_empty() && !fresh(self.moved.0, self.moved.1) {
            self.redo.clear();
        }
        if self
            .base
            .as_ref()
            .is_some_and(|b| now.0 - b.tick.0 > REUSE_TICKS)
        {
            self.base = None;
        }
    }

    /// 最後の操作の直前の街を作る。取り消せる操作がないか、街を作れなければ `None` を返す。
    pub fn undo(&mut self, world: &World, log: &CommandLog) -> Option<Moved> {
        let undone = self.undo.pop_back()?;
        let after = self.here(world, log);
        let from = undone.before.commands;
        let kept = joined(&log.entries()[..from], &[]);
        let Some(back) = self.rebuild(&undone.before, &kept) else {
            self.clear();
            return None;
        };
        let kind = undone.kind;
        self.redo.push(RedoStep {
            undone,
            after,
            tail: log.entries()[from..].to_vec(),
        });
        self.moved = (self.played, back.tick());
        self.trim();
        Some(Moved {
            world: back,
            log: kept,
            kind,
        })
    }

    /// 最後に取り消した操作の、取り消す直前の街を作る。取り消したあとに進めた時間は捨てる。
    pub fn redo(&mut self, log: &CommandLog) -> Option<Moved> {
        let step = self.redo.pop()?;
        let from = step.undone.before.commands;
        let log = joined(&log.entries()[..from], &step.tail);
        let Some(world) = self.rebuild(&step.after, &log) else {
            self.clear();
            return None;
        };
        let kind = step.undone.kind;
        self.undo.push_back(UndoStep {
            played: self.played,
            ..step.undone
        });
        self.moved = (self.played, world.tick());
        self.trim();
        Some(Moved { world, log, kind })
    }

    /// いまの街を指す時点。前の控えから近ければ、それを使い回す。
    fn here(&mut self, world: &World, log: &CommandLog) -> Point {
        let (tick, commands) = (world.tick(), log.len());
        let near = self.base.take().filter(|b| {
            tick.0 - b.tick.0 <= REUSE_TICKS && commands - b.commands <= REUSE_COMMANDS
        });
        let base = near.unwrap_or_else(|| {
            Rc::new(Checkpoint {
                state: world.to_snapshot(),
                tick,
                commands,
            })
        });
        self.base = Some(Rc::clone(&base));
        Point {
            base,
            tick,
            commands,
        }
    }

    /// `point` の街を作り、続きの控えの元にする。`log` は `point` までの記録である。
    fn rebuild(&mut self, point: &Point, log: &CommandLog) -> Option<World> {
        let mut world = World::from_snapshot(&point.base.state).ok()?;
        replay(&mut world, log, point.tick.0 - point.base.tick.0);
        self.base = Some(Rc::clone(&point.base));
        Some(world)
    }

    /// 数か大きさの上限を超えた分を、いまの街から遠いほうから捨てる。次の 1 つは、大きくても残す。
    fn trim(&mut self) {
        while self.undo.len() > MAX_STEPS {
            self.undo.pop_front();
        }
        while self.bytes() > MAX_BYTES {
            if self.undo.len() > 1 {
                self.undo.pop_front();
            } else if self.redo.len() > 1 {
                self.redo.remove(0);
            } else {
                break;
            }
        }
    }

    /// 控えの大きさの合計。使い回した控えは 1 度だけ数える。
    fn bytes(&self) -> usize {
        let undo = self.undo.iter().map(|s| &s.before.base);
        let redo = self.redo.iter();
        let redo = redo.flat_map(|s| [&s.undone.before.base, &s.after.base]);
        let mut seen = BTreeSet::new();
        undo.chain(redo)
            .chain(&self.base)
            .filter(|b| seen.insert(Rc::as_ptr(b)))
            .map(|b| b.state.len())
            .sum()
    }
}

/// [`History::before`] が控えた、操作の直前の時点。
pub struct Before(UndoStep);

/// `head` のあとに `tail` をつないだ記録。どちらも検証を通った記録の一部で、番号は続いている。
fn joined(head: &[RecordedCommand], tail: &[RecordedCommand]) -> CommandLog {
    let mut log = CommandLog::new();
    for e in head.iter().chain(tail) {
        log.push(*e).expect("記録の並びが崩れた");
    }
    log
}

/// 画面の側の `CommandMessage` の `kind` と同じ、コマンドの種類の名前。
pub fn command_name(command: &Command) -> &'static str {
    match command {
        Command::BuildRoad { .. } => "BuildRoad",
        Command::Bulldoze { .. } => "Bulldoze",
        Command::PaintZone { .. } => "PaintZone",
        Command::PlaceBuilding { .. } => "PlaceBuilding",
        Command::SetSignal { .. } => "SetSignal",
        Command::SetCrosswalk { .. } => "SetCrosswalk",
        Command::SetTurnLane { .. } => "SetTurnLane",
        Command::BuyChunk { .. } => "BuyChunk",
        Command::SetTaxRate { .. } => "SetTaxRate",
        Command::SetSimSpeed { .. } => "SetSimSpeed",
        Command::SetParkingFee { .. } => "SetParkingFee",
        Command::UpgradeRoad { .. } => "UpgradeRoad",
        Command::SetOneWay { .. } => "SetOneWay",
        Command::BuildRail { .. } => "BuildRail",
        Command::BuildElevatedRail { .. } => "BuildElevatedRail",
        Command::CreateLine { .. } => "CreateLine",
        Command::ExtendLine { .. } => "ExtendLine",
        Command::InsertLineStation { .. } => "InsertLineStation",
        Command::CreateBusLine { .. } => "CreateBusLine",
        Command::ExtendBusLine { .. } => "ExtendBusLine",
        Command::MoveBusStop { .. } => "MoveBusStop",
        Command::InsertBusStop { .. } => "InsertBusStop",
        Command::RemoveBusStop { .. } => "RemoveBusStop",
        Command::RemoveLine { .. } => "RemoveLine",
        Command::SetLineTrains { .. } => "SetLineTrains",
        Command::SetFare { .. } => "SetFare",
        Command::SetLineFare { .. } => "SetLineFare",
        Command::UpgradeFacility { .. } => "UpgradeFacility",
        Command::SetLoan { .. } => "SetLoan",
        Command::SetPolicy { .. } => "SetPolicy",
        Command::SetLotFee { .. } => "SetLotFee",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save::{Restore, SaveData};
    use crate::sim::Sim;
    use crate::test_town::carless_town;
    use chizu_core::{ChunkCoord, RoadKind, SimSpeed, TilePos, TileRect, Zone, ZoneKind};

    fn road(y: i64) -> Command {
        Command::BuildRoad {
            from: TilePos::new(10, y),
            to: TilePos::new(30, y),
            kind: RoadKind::Small,
        }
    }

    fn bulldoze() -> Command {
        Command::Bulldoze {
            area: TileRect::from_corners(TilePos::new(0, 0), TilePos::new(40, 40)),
        }
    }

    fn kinds(sim: &Sim) -> (Option<&'static str>, Option<&'static str>) {
        let (undo, redo) = sim.next_steps();
        (undo.map(|s| s.0), redo.map(|s| s.0))
    }

    fn hash(sim: &Sim) -> u64 {
        sim.world().state_hash()
    }

    /// 記録だけから作り直した街が、いまの街と同じか。
    fn assert_replays(sim: &Sim) {
        let mut w = World::new(sim.world().seed());
        replay(&mut w, sim.log(), sim.world().tick().0);
        assert_eq!(w.state_hash(), hash(sim));
        assert_eq!(w.next_seq(), sim.log().next_seq());
    }

    #[test]
    fn undo_brings_back_a_demolished_town_with_its_people_and_money() {
        let (mut sim, _guard) = carless_town(1);
        assert!(sim.world().population().citizen_count() > 0);
        let (before, commands) = (hash(&sim), sim.log().len());
        sim.submit(bulldoze()).unwrap();
        assert_ne!(hash(&sim), before);
        assert_eq!(sim.undo(), Some("Bulldoze"));
        assert_eq!(hash(&sim), before);
        assert_eq!(sim.log().len(), commands);
        // 戻した街は、続きも、操作をしなかった街と同じに進む
        let mut other = World::from_snapshot(&sim.world().to_snapshot()).unwrap();
        for _ in 0..300 {
            other.step();
        }
        sim.advance(300);
        assert_eq!(hash(&sim), other.state_hash());
        assert_replays(&sim);
    }

    #[test]
    fn undo_and_redo_walk_through_each_operation() {
        let mut sim = Sim::new(0);
        let mut hashes = vec![hash(&sim)];
        // 控えを使い回す近い操作と、取り直す離れた操作を混ぜる
        for (y, ticks) in [(10, 0), (16, 20), (22, 200), (28, 7)] {
            sim.submit(road(y)).unwrap();
            hashes.push(hash(&sim));
            sim.advance(ticks);
        }
        let end = hash(&sim);
        for _ in 0..4 {
            assert_eq!(sim.undo(), Some("BuildRoad"));
            assert_replays(&sim);
        }
        assert_eq!(hash(&sim), hashes[0]);
        assert_eq!(sim.world().tick(), Tick::ZERO);
        assert_eq!(sim.undo(), None);
        assert_eq!(hash(&sim), hashes[0]);
        for _ in 0..4 {
            assert_eq!(sim.redo(), Some("BuildRoad"));
            assert_replays(&sim);
        }
        assert_eq!(hash(&sim), end);
        assert_eq!(sim.redo(), None);
        assert_eq!(sim.undo(), Some("BuildRoad"));
        assert_eq!(sim.world().tick(), Tick(220));
    }

    #[test]
    fn redo_works_after_time_has_passed() {
        let mut sim = Sim::new(0);
        sim.submit(road(10)).unwrap();
        sim.advance(80);
        let after = hash(&sim);
        assert_eq!(sim.next_steps().0, Some(("BuildRoad", Tick::ZERO)));
        sim.undo().unwrap();
        sim.advance(120);
        assert_eq!(sim.next_steps().1, Some(("BuildRoad", Tick(80))));
        assert_eq!(sim.redo(), Some("BuildRoad"));
        assert_eq!(hash(&sim), after);
        assert_replays(&sim);
    }

    /// 取り消したあとの街の時刻は、やり直しの控えの時刻より前になる。
    #[test]
    fn time_passes_after_several_undos() {
        for ticks in [1, 60, 150, 400] {
            let mut sim = Sim::new(0);
            let mut hashes = Vec::new();
            for y in [10, 16, 22] {
                sim.submit(road(y)).unwrap();
                sim.advance(100);
                hashes.push(hash(&sim));
            }
            for _ in 0..3 {
                sim.undo().unwrap();
                sim.advance(1);
            }
            sim.advance(ticks);
            assert_replays(&sim);
            // やり直すたびに、それぞれの取り消す直前へ移る
            sim.redo().unwrap();
            assert_replays(&sim);
            sim.advance(ticks);
            sim.redo().unwrap();
            assert_replays(&sim);
            sim.redo().unwrap();
            assert_eq!(hash(&sim), hashes[2]);
            assert_replays(&sim);
            assert_eq!(sim.redo(), None);
        }
    }

    #[test]
    fn old_redos_are_forgotten_together() {
        let mut sim = Sim::new(0);
        sim.submit(Command::SetSimSpeed {
            speed: SimSpeed::MAX,
        })
        .unwrap();
        for y in [10, 16] {
            sim.submit(road(y)).unwrap();
            sim.advance(3);
        }
        sim.undo().unwrap();
        sim.undo().unwrap();
        sim.advance(MAX_TICKS as u32);
        assert_eq!(kinds(&sim).1, Some("BuildRoad"));
        sim.advance(1);
        assert_eq!(kinds(&sim), (None, None));
        assert_eq!(sim.redo(), None);
        assert_replays(&sim);
    }

    #[test]
    fn denied_operations_and_speed_changes_are_not_undone() {
        let mut sim = Sim::new(0);
        sim.submit(road(10)).unwrap();
        // 買っていない土地には引けない
        sim.submit(road(5_000)).unwrap();
        sim.submit(Command::SetSimSpeed {
            speed: SimSpeed::MAX,
        })
        .unwrap();
        sim.advance(3);
        assert_eq!(sim.undo(), Some("BuildRoad"));
        assert_eq!(sim.undo(), None);
        // 速度は、取り消す前のままにする
        assert_eq!(sim.world().speed(), SimSpeed::MAX);
        assert_replays(&sim);
        // 断られた操作では、やり直しを捨てない
        sim.submit(road(5_000)).unwrap();
        assert_eq!(kinds(&sim), (None, Some("BuildRoad")));
        assert_eq!(sim.redo(), Some("BuildRoad"));
        assert_eq!(sim.world().speed(), SimSpeed::MAX);
        assert_replays(&sim);
    }

    #[test]
    fn a_new_operation_drops_the_redo() {
        let mut sim = Sim::new(0);
        sim.submit(road(10)).unwrap();
        sim.undo().unwrap();
        sim.submit(road(16)).unwrap();
        assert_eq!(kinds(&sim), (Some("BuildRoad"), None));
    }

    #[test]
    fn old_operations_are_forgotten() {
        let mut sim = Sim::new(0);
        sim.submit(road(10)).unwrap();
        // 等速（1 秒に 5 tick）で 3 分
        sim.advance(900);
        assert_eq!(kinds(&sim).0, Some("BuildRoad"));
        sim.advance(1);
        assert_eq!(kinds(&sim).0, None);
        // 最高速では、遊んだ時間が短くてもゲーム内の 3 日で忘れる
        sim.submit(Command::SetSimSpeed {
            speed: SimSpeed::MAX,
        })
        .unwrap();
        sim.submit(road(16)).unwrap();
        sim.advance(MAX_TICKS as u32);
        assert_eq!(kinds(&sim).0, Some("BuildRoad"));
        sim.advance(1);
        assert_eq!(kinds(&sim).0, None);
    }

    #[test]
    fn paused_building_shares_one_checkpoint_and_the_count_is_limited() {
        let mut sim = Sim::new(0);
        let mut history = History::default();
        let tax = |permille| Command::SetTaxRate {
            zone: ZoneKind::Office,
            permille,
        };
        for i in 0..60 {
            let before = history.before(sim.world(), sim.log(), &tax(i)).unwrap();
            sim.submit(tax(i)).unwrap();
            history.push(before);
        }
        assert_eq!(history.undo.len(), MAX_STEPS);
        assert_eq!(history.bytes(), history.undo[0].before.base.state.len());
    }

    #[test]
    fn far_checkpoints_are_dropped_when_they_are_too_large() {
        let world = World::new(0);
        let log = CommandLog::new();
        let mut history = History::default();
        for _ in 0..5 {
            history.base = Some(Rc::new(Checkpoint {
                state: vec![0; MAX_BYTES / 3],
                tick: Tick::ZERO,
                commands: 0,
            }));
            let before = history.before(&world, &log, &road(10)).unwrap();
            history.push(before);
        }
        assert_eq!(history.undo.len(), 3);
    }

    #[test]
    fn every_version_changes_so_the_screen_reloads() {
        let (mut sim, _guard) = carless_town(1);
        let c = ChunkCoord::new(0, 0);
        let versions = |sim: &Sim| {
            let layers = crate::layers::LAYERS.iter().map(|l| (l.version)(sim));
            (
                sim.network_version(),
                sim.chunk_tiles_version(c),
                sim.rail_revision(),
                layers.collect::<Vec<_>>(),
            )
        };
        // 取り消したあとに別の操作をすると、中核の版の数は同じでも中身が違う
        sim.submit(road(18)).unwrap();
        let a = versions(&sim);
        sim.undo().unwrap();
        let b = versions(&sim);
        sim.submit(road(20)).unwrap();
        let c = versions(&sim);
        for (x, y) in [(&a, &b), (&b, &c), (&a, &c)] {
            assert_ne!(x.0, y.0);
            assert_ne!(x.1, y.1);
        }
        for (x, y) in [(&a, &b), (&a, &c)] {
            assert_ne!(x.2, y.2);
            assert!(x.3.iter().zip(&y.3).all(|(p, q)| p != q));
        }
    }

    #[test]
    fn a_bought_chunk_is_unowned_again() {
        let mut sim = Sim::new(0);
        let coord = (-3..=3)
            .flat_map(|x| (-3..=3).map(move |y| ChunkCoord::new(x, y)))
            .find(|&c| sim.world().check_buy_chunk(c).is_ok())
            .expect("買えるチャンクがない");
        sim.submit(Command::BuyChunk { coord }).unwrap();
        let version = sim.chunk_tiles_version(coord);
        sim.undo().unwrap();
        assert!(!sim.chunk_owned(coord));
        assert_ne!(sim.chunk_tiles_version(coord), version);
    }

    #[test]
    fn a_save_after_undo_opens_and_replays() {
        let mut sim = Sim::new(0);
        sim.submit(road(10)).unwrap();
        sim.advance(10);
        sim.submit(Command::PaintZone {
            area: TileRect::from_corners(TilePos::new(10, 11), TilePos::new(30, 15)),
            zone: Some(Zone::Residential),
        })
        .unwrap();
        sim.advance(100);
        sim.undo().unwrap();
        sim.advance(5);
        for with_state in [true, false] {
            let mut data = SaveData::of(&sim);
            if !with_state {
                data.state = None;
            }
            let mut r = Restore::new(&data).unwrap();
            r.step(u64::MAX);
            let restored = r.finish();
            assert_eq!(restored.from_state, with_state);
            assert!(!restored.rules_changed);
        }
    }

    /// 開発用の道具で出した人は記録にないので、控えに記録を再生しても現れない。その前へは戻さない。
    #[test]
    fn dev_walks_forget_the_history() {
        let mut sim = Sim::new(0);
        sim.submit(road(10)).unwrap();
        sim.spawn_dev_walks(TilePos::new(12, 10), TilePos::new(28, 10), 1);
        assert_eq!(sim.undo(), None);
    }
}
