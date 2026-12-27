//! 宅配の車。
//!
//! 街の工場（なければ外の世界）を拠点に、昼から夜の初めにかけて近くの家を何軒か回って帰る。着くと、家の前の路肩に
//! 短く停まる（[`crate::movement::curb`]）。荷物の数やお金は持たず、車だけを走らせる。
//!
//! 回る車の数は世帯の数に比例し、[`HOUSEHOLDS_PER_ROUND`] 世帯あたり 1 日に 1 台である。1 時間ごとに、その時間に
//! 出る車と回る家を決め、時間の中に散らす。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::World;
use super::economy::TICKS_PER_HOUR;
use super::freight::Depot;
use crate::building::{Building, BuildingCounts};
use crate::clock::TICKS_PER_DAY;
use crate::command::ZoneKind;
use crate::id::{BuildingId, TripId};
use crate::movement::SidewalkPos;
use crate::movement::building_spot;
use crate::movement::curb::{CurbStop, CurbUser, LeaveCurb, curb_spot, may_stop};
use crate::rng::{RngPurpose, rng};
use crate::state_hash::{StateHash, StateHasher};
use crate::tile::TilePos;
use crate::units::Tick;

/// 1 日に 1 台の車が回る世帯の数。1 台が [`STOPS`] 軒を回るので、1 日に 10 世帯に 1 世帯ほどへ届く。
pub const HOUSEHOLDS_PER_ROUND: u64 = 60;

/// 1 台が回る家の数の上限。
pub const STOPS: usize = 6;

/// 車が拠点を出る時刻。8 時から 19 時までに出る。
pub const HOURS: std::ops::Range<u64> = 8..19;

/// 1 台が回る家の、最初の家からの縦と横の距離の上限（マス）。
const AREA_TILES: u64 = 40;

/// 拠点の工場を決めるときに引く数。
const BASE_CHOICES: usize = 8;

/// 停まる時間の下限（tick）。2 分である。
pub const STOP_MIN: u64 = 10;

/// 停まる時間の幅（tick）。長くても 4 分で出る。
pub const STOP_SPREAD: u32 = 10;

/// 車線に空きがないか確かめ直す間隔（tick）。
const RETRY_TICKS: u64 = 5;

/// 停まる時間が過ぎてから、車線の空きを待つ長さの上限（tick）。過ぎた車は消す。車線の外で待つほかの車が
/// あきらめるのと同じ長さである。
const GIVE_UP_TICKS: u64 = 300;

/// 停まっている所からこのマス数のうちにある家は、同じ停車で届けたことにする。道路の向かいの家や隣の家へ、
/// 区画を回って着け直さないためである。
const SAME_STOP_TILES: u64 = 2;

/// 街の中を同時に回れる車の数。これだけいるあいだに出るはずの車は出ない。
pub const MAX_VANS: usize = 100;

/// 踏切からこのマス数のうちには停まらない。車線に入るときに、踏切の上に出ないようにするためである。
const CROSSING_TILES: u64 = 5;

/// 1 台の回る予定。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Round {
    /// 出てきて、帰る所。
    pub base: Depot,
    /// これから回る家。後ろから順に回る。いま向かっている家と停まっている家は含まない。
    pub left: Vec<BuildingId>,
    /// 拠点へ帰っているか。
    pub returning: bool,
}

impl StateHash for Round {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.base);
        h.write(&self.left);
        h.write(&self.returning);
    }
}

/// 回っている車と、出発を待っている車。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Delivery {
    /// 走っているか、路肩に停まっている車。
    out: BTreeMap<TripId, Round>,
    /// 出発の時刻の順に並ぶ。同じ時刻の車は、決めた順の番号で分ける。
    waiting: BTreeMap<(Tick, u32), Round>,
}

impl StateHash for Delivery {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.out);
        h.write(&self.waiting);
    }
}

impl Delivery {
    pub(super) fn is_empty(&self) -> bool {
        self.out.is_empty() && self.waiting.is_empty()
    }
}

/// 宅配の車の台数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VanCounts {
    /// 道路を走っている台数。車線に出るのを待つ車も含む。
    pub driving: u64,
    /// 路肩に停まっている台数。
    pub stopped: u64,
}

/// 縦と横の距離の、大きいほう（マス）。
fn apart(a: TilePos, b: TilePos) -> u64 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

impl World {
    /// 宅配の車の台数。状態は変えない。
    pub fn vans(&self) -> VanCounts {
        let stopped = self
            .trips
            .curb_stops()
            .filter(|(_, s)| s.user == CurbUser::Van)
            .count() as u64;
        VanCounts {
            driving: self.delivery.out.len() as u64 - stopped,
            stopped,
        }
    }

    /// 回っている宅配の車の移動と、その予定。移動の ID の順に並ぶ。
    pub fn van_rounds(&self) -> impl Iterator<Item = (TripId, &Round)> + '_ {
        self.delivery.out.iter().map(|(id, r)| (*id, r))
    }

    /// 1 tick ぶんの宅配の処理。1 時間ごとに回る車を決め、時刻の来た車を出し、用の済んだ車を路肩から出す。
    pub(super) fn update_delivery(&mut self) {
        let hour = self.tick.0 % TICKS_PER_DAY / TICKS_PER_HOUR;
        if self.tick.0.is_multiple_of(TICKS_PER_HOUR)
            && HOURS.contains(&hour)
            && !super::people::daytime_only()
        {
            self.plan_rounds();
        }
        self.start_rounds();
        self.leave_curbs();
    }

    /// これからの 1 時間に出る車と、回る家を決める。
    fn plan_rounds(&mut self) {
        let mut lived = BuildingCounts::new(&self.buildings);
        let p = &self.population;
        for home in p.household_ids().filter_map(|h| p.home(h).flatten()) {
            lived.add(home);
        }
        // 人の住む家を、建物の並びの順に見る。
        let homes: Vec<(BuildingId, TilePos, u64)> = self
            .buildings
            .iter()
            .map(|(id, b)| (id, b.front, lived.get(id)))
            .filter(|h| h.2 > 0)
            .collect();
        let households: u64 = homes.iter().map(|h| h.2).sum();
        if households == 0 {
            return;
        }
        let factories: Vec<(BuildingId, TilePos)> = self
            .buildings
            .iter()
            .filter(|(_, b)| b.zone.kind() == ZoneKind::Industrial)
            .map(|(id, b)| (id, b.front))
            .collect();
        let mut r = rng(self.seed, RngPurpose::Delivery, 0, self.tick);
        let per = HOUSEHOLDS_PER_ROUND * (HOURS.end - HOURS.start);
        let rest = u32::try_from(households % per).expect("余りがあふれた");
        let more = r.chance(rest, u32::try_from(per).expect("世帯の数があふれた"));
        let rounds = households / per + u64::from(more);
        for n in 0..rounds {
            let first = homes[r.below(homes.len() as u32) as usize];
            let mut near: Vec<(BuildingId, TilePos)> = homes
                .iter()
                .filter(|h| apart(h.1, first.1) <= AREA_TILES)
                .map(|h| (h.0, h.1))
                .collect();
            // 近くの家から選び、いまの所に近い順に回る。
            let mut stops = Vec::new();
            let mut picked = Vec::new();
            while picked.len() < STOPS && !near.is_empty() {
                picked.push(near.swap_remove(r.below(near.len() as u32) as usize));
            }
            let mut at = first.1;
            while !picked.is_empty() {
                let next = (0..picked.len())
                    .min_by_key(|i| (apart(picked[*i].1, at), picked[*i].0))
                    .expect("回る家がない");
                let (id, front) = picked.swap_remove(next);
                stops.push(id);
                at = front;
            }
            stops.reverse();
            // いくつか引いて、回る家にいちばん近い工場を拠点にする。街を横切る車を減らすためである。
            let base = (0..BASE_CHOICES)
                .filter(|_| !factories.is_empty())
                .map(|_| factories[r.below(factories.len() as u32) as usize])
                .min_by_key(|(id, front)| (apart(*front, first.1), *id))
                .map_or(Depot::Outside, |(id, _)| Depot::Building(id));
            let spread = u32::try_from(TICKS_PER_HOUR).expect("1 時間があふれた");
            let at = self.tick + u64::from(r.below(spread));
            let round = Round {
                base,
                left: stops,
                returning: false,
            };
            let n = u32::try_from(n).expect("宅配の車の数があふれた");
            self.delivery.waiting.insert((at, n), round);
        }
    }

    /// 建物の前の、路肩に停まる位置。停まれる所がなければ `None`。
    fn curb_of(&self, b: &Building) -> Option<SidewalkPos> {
        let at = curb_spot(&self.network, building_spot(&self.network, b)?)?;
        self.clear_of_crossings(at).then_some(at)
    }

    pub(super) fn clear_of_crossings(&self, at: SidewalkPos) -> bool {
        let mut crossings = self.rail.crossings();
        crossings.all(|t| apart(t, at.tile) > CROSSING_TILES)
    }

    /// 次に回る家の前の位置。消えた家、停まれる所のない家、いま停まっている `here` のそばの家は飛ばす。
    fn next_stop(&self, round: &mut Round, here: Option<TilePos>) -> Option<SidewalkPos> {
        while let Some(id) = round.left.pop() {
            if let Some(at) = self.buildings.get(id).and_then(|b| self.curb_of(b))
                && here.is_none_or(|h| apart(h, at.tile) > SAME_STOP_TILES)
            {
                return Some(at);
            }
        }
        None
    }

    /// 出発の時刻が来た車を出す。
    fn start_rounds(&mut self) {
        let mut starts = Vec::new();
        while let Some(e) = self.delivery.waiting.first_entry()
            && e.key().0 <= self.tick
        {
            let mut round = e.remove();
            if self.delivery.out.len() + starts.len() >= MAX_VANS {
                continue;
            }
            if let Some(from) = self.depot_spot(round.base)
                && let Some(to) = self.next_stop(&mut round, None)
            {
                starts.push((round, (from, to)));
            }
        }
        if starts.is_empty() {
            return;
        }
        let drives: Vec<_> = starts.iter().map(|(_, e)| *e).collect();
        let router = &mut self.router.router;
        let trips = self
            .trips
            .spawn_vans(&self.network, router, &drives, self.tick);
        for ((round, _), trip) in starts.into_iter().zip(trips) {
            if let Some(t) = trip {
                self.delivery.out.insert(t, round);
            }
        }
    }

    /// 停まる時間が過ぎてからの長さ。まだ過ぎていなければ `None`。
    fn overstayed(&self, id: TripId, stop: CurbStop) -> Option<u64> {
        let key = u64::from(id.index);
        let mut r = rng(self.seed, RngPurpose::Delivery, (1 << 32) | key, stop.since);
        let stay = STOP_MIN + u64::from(r.below(STOP_SPREAD));
        self.tick.0.saturating_sub(stop.since.0).checked_sub(stay)
    }

    /// 用の済んだ車を、次の家か拠点へ走らせる。行ける所がなくなった車は消す。
    fn leave_curbs(&mut self) {
        // 車線に空きがなければ、少し待ってから確かめ直す。
        let ready: Vec<(TripId, SidewalkPos, u64)> = self
            .trips
            .curb_stops()
            .filter(|(_, s)| s.user == CurbUser::Van)
            .filter_map(|(id, s)| Some((id, s.at, self.overstayed(id, s)?)))
            .filter(|(.., over)| over.is_multiple_of(RETRY_TICKS))
            .collect();
        for (id, here, over) in ready {
            // 停まっているあいだに、そばに交差点や踏切ができることもある。そこからは車線に入れない。
            let safe = may_stop(&self.network, here) && self.clear_of_crossings(here);
            if over > GIVE_UP_TICKS || !safe {
                self.drop_van(id);
                continue;
            }
            loop {
                let mut round = self.delivery.out[&id].clone();
                let next = self.next_stop(&mut round, Some(here.tile));
                let again = next.is_some();
                round.returning = !again;
                let Some(to) = next.or_else(|| self.depot_spot(round.base)) else {
                    self.drop_van(id);
                    break;
                };
                let router = &mut self.router.router;
                let left = self
                    .trips
                    .leave_curb(&self.network, router, id, (to, again), self.tick);
                match left {
                    LeaveCurb::Left => {
                        self.delivery.out.insert(id, round);
                        break;
                    }
                    LeaveCurb::Blocked => break,
                    // 着けない家は飛ばす。拠点へも着けなければ消す。
                    LeaveCurb::NoRoute if again => {
                        self.delivery.out.insert(id, round);
                    }
                    LeaveCurb::NoRoute => {
                        self.drop_van(id);
                        break;
                    }
                }
            }
        }
    }

    fn drop_van(&mut self, id: TripId) {
        self.trips.drop_curb(id);
        self.delivery.out.remove(&id);
    }

    /// 移動 `trip` が宅配の車なら、覚えていた分を消して `true` を返す。
    pub(super) fn end_round(&mut self, trip: TripId) -> bool {
        self.delivery.out.remove(&trip).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Command, SimSpeed};
    use crate::movement::curb::CURB_CLEAR_MM;
    use crate::movement::{VehicleKind, stop_line};
    use crate::network::LaneMode;
    use crate::tile::TileRect;
    use crate::world::people::tests::{city, run_days};

    fn everywhere() -> TileRect {
        TileRect::from_corners(TilePos::new(-500, -500), TilePos::new(500, 500))
    }

    fn town() -> World {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 3);
        w
    }

    /// 昼に家を回り、路肩に 2〜4 分停まってから次へ行き、夜には拠点へ帰って街からいなくなる。
    #[test]
    fn vans_go_round_by_day_and_go_home() {
        let mut w = town();
        let mut since: BTreeMap<TripId, Tick> = BTreeMap::new();
        let (mut stops, mut returning) = (0, 0);
        for _ in 0..TICKS_PER_DAY {
            w.step();
            let now: BTreeMap<TripId, Tick> = w
                .trips()
                .curb_stops()
                .map(|(id, s)| (id, s.since))
                .collect();
            for (id, at) in &now {
                if since.get(id) != Some(at) {
                    stops += 1;
                }
            }
            for (id, at) in &since {
                if now.get(id) != Some(at) {
                    let stayed = w.tick().0 - at.0;
                    assert!(stayed >= STOP_MIN, "{stayed} tick で出た");
                }
            }
            since = now;
            returning += w.van_rounds().filter(|(_, r)| r.returning).count();
            let hour = w.tick().0 % TICKS_PER_DAY / TICKS_PER_HOUR;
            if !(HOURS.start..HOURS.end + 4).contains(&hour) {
                assert_eq!(w.vans(), VanCounts::default(), "{hour} 時に車がいる");
            }
        }
        assert!(stops >= 3, "路肩に停まった回数 {stops}");
        assert!(returning > 0, "拠点へ帰る車がない");
    }

    /// 停まる所は、停止線からも、交差点を抜けた所からも離れている。停まっている車は、路肩に寄せて描く。
    #[test]
    fn vans_stop_clear_of_junctions_and_are_drawn_at_the_curb() {
        let mut w = town();
        let mut seen = 0;
        for _ in 0..TICKS_PER_DAY {
            w.step();
            let stops: Vec<_> = w.trips().curb_stops().collect();
            if stops.is_empty() {
                continue;
            }
            let movers = w.movers_in(everywhere());
            for (id, s) in stops {
                let net = w.network();
                let (link, at) = s.at.resolve_on(net, LaneMode::Car).expect("道路の外");
                assert!(at.0 >= stop_line::clear_line(net, link).0 + CURB_CLEAR_MM);
                assert!(at.0 + CURB_CLEAR_MM <= stop_line::stop_line(net, link).0);
                assert!(w.trips().get(id).is_none(), "車線の上に残っている");
                let m = movers.iter().find(|m| m.id == id).expect("描かれない");
                assert!(m.stopped && m.vehicle == VehicleKind::Van);
                if w.tick().0 >= s.since.0 + 3 {
                    let edge = crate::movement::lane_shift::curb(net, link, s.at.step);
                    assert_eq!((m.shift.0.0, m.shift.1.0), edge);
                    assert_eq!(m.pos, s.at.world());
                    seen += 1;
                }
            }
        }
        assert!(seen > 0, "路肩の車を見ていない");
    }

    /// 停まっている道路を取り壊すと、その車は消え、予定も残らない。書き出した街も読み戻せる。
    #[test]
    fn bulldozing_the_road_removes_the_stopped_van() {
        let mut w = town();
        let stop = (0..TICKS_PER_DAY).find_map(|_| {
            w.step();
            w.trips().curb_stops().next()
        });
        let (id, s) = stop.expect("路肩に停まる車がない");
        assert!(World::from_snapshot(&w.to_snapshot()).expect("読み戻せない") == w);
        w.apply(&Command::Bulldoze {
            area: TileRect::from_corners(s.at.tile, s.at.tile),
        });
        w.step();
        assert!(w.trips().curb_stops().all(|(i, _)| i != id));
        assert!(w.van_rounds().all(|(i, _)| i != id));
        assert!(World::from_snapshot(&w.to_snapshot()).expect("読み戻せない") == w);
    }

    /// 停まっている車と回る予定の、片方だけがない街は、開く前に断る。
    #[test]
    fn a_state_whose_stopped_van_and_round_do_not_match_is_refused() {
        let mut w = town();
        let stop = (0..TICKS_PER_DAY).find_map(|_| {
            w.step();
            w.trips().curb_stops().next()
        });
        let (id, _) = stop.expect("路肩に停まる車がない");
        let mut no_round = w.clone();
        no_round.delivery.out.remove(&id);
        let mut no_van = w;
        no_van.trips.drop_curb(id);
        for broken in [no_round, no_van] {
            assert_eq!(
                World::from_snapshot(&broken.to_snapshot()),
                Err(crate::snapshot::SnapshotError::Inconsistent("宅配の車"))
            );
        }
    }

    /// 中速と最高速の粗い計算でも、車は家を回って帰る。途中で速度を変えても、書き出しても、移動と予定は食い違わない。
    #[test]
    fn vans_go_round_at_high_speeds_and_survive_switching() {
        for speed in [SimSpeed::new(48).unwrap(), SimSpeed::MAX] {
            vans_go_round_at(speed);
        }
    }

    fn vans_go_round_at(high: SimSpeed) {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        let set = |w: &mut World, speed| w.apply(&Command::SetSimSpeed { speed });
        set(&mut w, high);
        run_days(&mut w, 3);
        let (mut stops, mut homeward) = (0, 0);
        for k in 0..TICKS_PER_DAY {
            w.step();
            stops += w.vans().stopped;
            homeward += w.van_rounds().filter(|(_, r)| r.returning).count();
            if k % 500 == 0 {
                set(
                    &mut w,
                    if k % 1_000 == 0 {
                        SimSpeed::NORMAL
                    } else {
                        high
                    },
                );
                assert!(World::from_snapshot(&w.to_snapshot()).expect("読み戻せない") == w);
            }
        }
        assert!(stops > 0, "停まらない");
        assert!(homeward > 0, "帰る車がない");
        assert_eq!(w.vans(), VanCounts::default());
    }
}
