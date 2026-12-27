//! 火事。
//!
//! 1 時間ごとに、建物 1 棟ずつについて火事が起きるかを決める。火事になった建物は [`BURN_TICKS`] のあいだ燃え、
//! 終わりに、消防の届き方（[`World::fire_cover`]）の割合で消し止められる。消し止められなければ焼け落ちて、
//! 区画の空き地に戻る。住んでいた世帯は家をなくし、働いていた住民は職を失う。
//!
//! 火事は、消防が求められ始める人口（[`PublicService::wanted_from`]）を超えた街でだけ起きる。求められる割合
//! （[`PublicService::need`]）とともに起きやすくなるので、消防を考えなくてよい小さい街では起きない。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::World;
use super::economy::TICKS_PER_HOUR;
use super::growth::GROWTH_INTERVAL;
use crate::building::Building;
use crate::clock::TICKS_PER_DAY;
use crate::command::ZoneKind;
use crate::id::BuildingId;
use crate::public_service::{PublicService, QUALITY_MAX, allot};
use crate::rng::{RngPurpose, mix_words};
use crate::state_hash::{StateHash, StateHasher};
use crate::tile::TilePos;
use crate::units::Tick;

/// 建物が燃えている時間（tick）。ゲーム内の 2 時間である。
pub const BURN_TICKS: u64 = 2 * TICKS_PER_HOUR;

/// 消防が満額で求められる街で、建物 1 棟が 1 日に火事になる見込み（100 万分率）。
pub const FIRES_PER_MILLION_PER_DAY: u64 = 3_000;

/// 工業の建物の、火事の起きやすさの倍率。
const INDUSTRIAL_RISK: u64 = 2;

/// 火事を見る tick の、1 時間の中での位置。建物の表が変わってよい、建つ・育つが走る tick の 1 つで、
/// 1 時間ごとのほかの処理と重ならない所にする。
const FIRE_PHASE: u64 = 2 * GROWTH_INTERVAL;
const _: () =
    assert!(FIRE_PHASE < TICKS_PER_HOUR && TICKS_PER_HOUR.is_multiple_of(GROWTH_INTERVAL));

/// 終わった火事。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndedFire {
    /// 終わった tick。
    pub tick: Tick,
    /// 建物の、道路に面したマス。
    pub front: TilePos,
    /// 消し止めたか。偽なら焼け落ちた。
    pub saved: bool,
}

/// 街の火事。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fires {
    /// 燃えている建物と、燃え終わる tick。
    burning: BTreeMap<BuildingId, Tick>,
    /// 直近の 1 日に終わった火事。終わった順に並ぶ。
    ended: Vec<EndedFire>,
}

impl Fires {
    /// 燃えている建物と、燃え終わる tick。建物の ID の順に並ぶ。
    pub fn burning(&self) -> impl ExactSizeIterator<Item = (BuildingId, Tick)> + '_ {
        self.burning.iter().map(|(id, until)| (*id, *until))
    }

    /// 建物 `id` が燃えているか。
    pub fn is_burning(&self, id: BuildingId) -> bool {
        self.burning.contains_key(&id)
    }

    /// 直近の 1 日に終わった火事。終わった順に並ぶ。
    pub fn ended(&self) -> &[EndedFire] {
        &self.ended
    }

    pub(super) fn is_blank(&self) -> bool {
        *self == Fires::default()
    }

    /// 消えた建物の火事を忘れる。
    pub(super) fn forget(&mut self, removed: &[BuildingId]) {
        for id in removed {
            self.burning.remove(id);
        }
    }
}

impl StateHash for Fires {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.burning);
        h.write(&self.ended.len());
        for e in &self.ended {
            h.write(&e.tick);
            h.write(&e.front.x);
            h.write(&e.front.y);
            h.write(&e.saved);
        }
    }
}

impl World {
    /// 街の火事。
    pub fn fires(&self) -> &Fires {
        &self.fires
    }

    /// 建物 `id` への消防の届き方（0〜[`QUALITY_MAX`]）。火事を消し止める割合（%）でもある。
    ///
    /// 住む世帯のいる住宅は、住民への届き方をそのまま使う。空き家と職場は枠を取らないので、道のりによる届く割合に、
    /// 街の消防が受け持てる住民の割合と、施設が動く割合をかける。
    pub fn fire_cover(&self, id: BuildingId) -> u8 {
        const FIRE: PublicService = PublicService::Fire;
        let Some(b) = self.buildings.get(id) else {
            return 0;
        };
        let p = &self.population;
        let lived_in = || p.household_ids().any(|h| p.home(h).flatten() == Some(id));
        if b.zone.kind() == ZoneKind::Residential && lived_in() {
            return b.public[FIRE.index()];
        }
        let one = |b: BuildingId| u64::from(b == id);
        let near = allot(FIRE, &self.network, &self.facilities, &self.buildings, one)
            .homes
            .first()
            .map_or(0, |(_, q)| u64::from(*q));
        let capacity: u64 = self
            .facilities
            .iter()
            .filter_map(|f| f.kind.public())
            .filter(|p| p.service == FIRE)
            .map(|p| p.capacity)
            .sum();
        let full = u64::from(QUALITY_MAX);
        let share = (capacity * full / self.housed_citizens().max(1)).min(full);
        (near * share * u64::from(self.public_funding()) / (full * full)) as u8
    }

    /// 終わる火事を片付け、新しい火事を起こす。建つ・育つが走る tick に呼ぶ。
    pub(super) fn update_fires(&mut self) {
        if self.tick.0 % TICKS_PER_HOUR != FIRE_PHASE {
            return;
        }
        self.end_fires();
        self.start_fires(u64::from(self.public.need[PublicService::Fire.index()]));
    }

    fn end_fires(&mut self) {
        let now = self.tick;
        self.fires
            .ended
            .retain(|e| now.since(e.tick) < TICKS_PER_DAY);
        let over: Vec<BuildingId> = self
            .fires
            .burning()
            .filter(|(_, until)| *until <= now)
            .map(|(id, _)| id)
            .collect();
        let mut burnt = Vec::new();
        for id in over {
            self.fires.burning.remove(&id);
            let saved =
                self.fire_roll(id, 1, u64::from(QUALITY_MAX)) < u64::from(self.fire_cover(id));
            let front = self.buildings.get(id).expect("燃えている建物がない").front;
            self.fires.ended.push(EndedFire {
                tick: now,
                front,
                saved,
            });
            if !saved {
                burnt.push(id);
            }
        }
        if !burnt.is_empty() {
            self.raze(&burnt);
            // コマンドで消えた建物の駐車場は、コマンドの後の片付けが捨てる。
            self.trips.forget_lots(&self.buildings);
        }
    }

    /// 新しい火事を起こす。`need` は消防が求められる割合（0〜[`QUALITY_MAX`]）である。
    fn start_fires(&mut self, need: u64) {
        if need == 0 {
            return;
        }
        let (now, hours) = (self.tick, TICKS_PER_DAY / TICKS_PER_HOUR);
        // 1 時間の見込みは、求められる割合（%）、100 万分率、1 日の時間の数を分母に持つ。
        let whole = u64::from(QUALITY_MAX) * 1_000_000 * hours;
        let risk = |b: &Building| match b.zone.kind() {
            ZoneKind::Industrial => INDUSTRIAL_RISK,
            ZoneKind::Residential | ZoneKind::Commercial | ZoneKind::Office => 1,
        };
        let lit: Vec<BuildingId> = self
            .buildings
            .iter()
            .filter(|(id, b)| {
                self.fire_roll(*id, 0, whole) < need * FIRES_PER_MILLION_PER_DAY * risk(b)
            })
            .map(|(id, _)| id)
            .filter(|id| !self.fires.burning.contains_key(id))
            .collect();
        for id in lit {
            self.fires.burning.insert(id, Tick(now.0 + BURN_TICKS));
        }
    }

    /// 建物 `id` の、いまの tick の `0..below` の乱数。`use_` は、同じ tick に別のことを決めるときに分ける番号である。
    fn fire_roll(&self, id: BuildingId, use_: u64, below: u64) -> u64 {
        let words = [
            u64::from(id.index),
            u64::from(id.generation),
            self.tick.0,
            use_,
        ];
        mix_words(self.seed, RngPurpose::Fire, &words) % below
    }

    /// 燃えている建物が、どれも建物の表にあるか。
    pub(super) fn fires_are_consistent(&self) -> bool {
        self.fires
            .burning()
            .all(|(id, _)| self.buildings.get(id).is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Command, ServiceKind};
    use crate::tile::TileRect;
    use crate::world::ApplyOutcome;
    use crate::world::people::tests::{city, run_days};

    const FIRE: usize = PublicService::Fire.index();

    fn town() -> World {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 1);
        w
    }

    /// 住む世帯のいる住宅。
    fn homes(w: &World) -> Vec<BuildingId> {
        let p = &w.population;
        let ids: std::collections::BTreeSet<BuildingId> = p
            .household_ids()
            .filter_map(|h| p.home(h).flatten())
            .collect();
        ids.into_iter().collect()
    }

    /// `ids` に火をつけ、燃え終わるまで進める。燃えているあいだの消防の届き方は `cover` に決める。
    fn burn(w: &mut World, ids: &[BuildingId], cover: u8) {
        let until = Tick(w.tick.0 + BURN_TICKS);
        for id in ids {
            w.fires.burning.insert(*id, until);
        }
        while !w.fires.burning.is_empty() {
            for id in ids {
                if let Some(b) = w.buildings.get_mut(*id) {
                    b.public[FIRE] = cover;
                }
            }
            w.step();
            assert!(w.tick.0 <= until.0 + TICKS_PER_HOUR, "燃え終わらない");
        }
    }

    #[test]
    fn a_small_town_has_no_fires() {
        let mut w = town();
        assert!(w.housed_citizens() < PublicService::Fire.wanted_from());
        run_days(&mut w, 1);
        assert!(w.fires.is_blank());
    }

    /// 起きる数は、求められる割合と建物の種類の見込みに合う。
    #[test]
    fn fires_start_about_as_often_as_the_table_says() {
        let mut w = town();
        let start = w.tick;
        let mut count = |need: u64| {
            let mut lit = [0_u64; 2];
            for hour in 0..10_000 {
                w.tick = Tick(start.0 + hour * TICKS_PER_HOUR);
                w.start_fires(need);
                for (id, _) in std::mem::take(&mut w.fires).burning() {
                    let industrial =
                        w.buildings.get(id).unwrap().zone.kind() == ZoneKind::Industrial;
                    lit[usize::from(industrial)] += 1;
                }
            }
            lit
        };
        let (none, half, full) = (count(0), count(50), count(100));
        assert_eq!(none, [0, 0]);
        let industrial = |b: &Building| b.zone.kind() == ZoneKind::Industrial;
        let factories = w.buildings.iter().filter(|(_, b)| industrial(b)).count() as u64;
        let others = w.buildings.iter().count() as u64 - factories;
        let hours_per_day = TICKS_PER_DAY / TICKS_PER_HOUR;
        let expected = |n: u64| n * FIRES_PER_MILLION_PER_DAY * 10_000 / hours_per_day / 1_000_000;
        let near = |got: u64, want: u64| {
            assert!(want > 50, "見込みが少なすぎる: {want}");
            assert!(got * 4 > want * 3 && got * 4 < want * 5, "{got} / {want}");
        };
        near(full[0], expected(others));
        near(full[1], expected(factories) * INDUSTRIAL_RISK);
        near(half[0] + half[1], (full[0] + full[1]) / 2);
    }

    #[test]
    fn a_fire_within_reach_is_put_out() {
        let mut w = town();
        let ids = homes(&w);
        burn(&mut w, &ids[..5], QUALITY_MAX);
        assert!(ids[..5].iter().all(|id| w.buildings.get(*id).is_some()));
        assert_eq!(w.fires.ended().len(), 5);
        assert!(w.fires.ended().iter().all(|e| e.saved));
        // 1 日たつと忘れて、火事のなかった街に戻る
        run_days(&mut w, 1);
        w.end_fires();
        assert!(w.fires.is_blank());
    }

    /// 消防が届かない建物は焼け落ちて空き地に戻り、住んでいた世帯は家をなくす。
    #[test]
    fn a_fire_out_of_reach_leaves_an_empty_lot() {
        let mut w = town();
        let ids = homes(&w);
        let lost = &ids[..5];
        let areas: Vec<TileRect> = lost
            .iter()
            .map(|id| w.buildings.get(*id).unwrap().area)
            .collect();
        burn(&mut w, lost, 0);
        assert!(lost.iter().all(|id| w.buildings.get(*id).is_none()));
        assert!(w.population.household_ids().all(|h| {
            w.population
                .home(h)
                .flatten()
                .is_none_or(|home| !lost.contains(&home))
        }));
        assert_eq!(w.fires.ended().iter().filter(|e| !e.saved).count(), 5);
        // 空き地に戻ったので、同じ所にまた建てられる
        for area in areas {
            let free = crate::zone::tiles_of(area).all(|t| {
                w.tile_state(t).unwrap().1 != crate::chunk::TileUse::Building
                    || w.buildings.iter().any(|(_, b)| {
                        b.area.min.x <= t.x
                            && t.x <= b.area.max.x
                            && b.area.min.y <= t.y
                            && t.y <= b.area.max.y
                    })
            });
            assert!(free, "建物のないマスが、建物のままになっている");
        }
        let bytes = w.to_snapshot();
        assert_eq!(
            World::from_snapshot(&bytes).unwrap().state_hash(),
            w.state_hash()
        );
    }

    /// 燃えている建物を取り壊すと火事も消え、燃えている途中の街も保存から同じ続きになる。
    #[test]
    fn a_demolished_building_stops_burning() {
        let mut w = town();
        let ids = homes(&w);
        let until = Tick(w.tick.0 + BURN_TICKS);
        w.fires.burning.extend([(ids[0], until), (ids[1], until)]);
        let area = w.buildings.get(ids[0]).unwrap().area;
        assert_eq!(w.apply(&Command::Bulldoze { area }), ApplyOutcome::Applied);
        assert!(!w.fires.is_burning(ids[0]));
        assert!(w.fires.is_burning(ids[1]));

        let mut back = World::from_snapshot(&w.to_snapshot()).unwrap();
        for _ in 0..BURN_TICKS + TICKS_PER_HOUR {
            w.step();
            back.step();
        }
        assert_eq!(w.fires.ended().len(), 1);
        assert_eq!(back.state_hash(), w.state_hash());
    }

    /// 住民のいない建物（職場と空き家）の届き方は、道のりと、受け持てる住民の割合で決まる。
    #[test]
    fn a_workplace_and_an_empty_home_are_covered_by_a_fire_house_on_their_road() {
        let mut w = town();
        let factory = w
            .buildings
            .iter()
            .find(|(_, b)| b.zone.kind() == ZoneKind::Industrial)
            .map(|(id, _)| id)
            .unwrap();
        assert_eq!(w.fire_cover(factory), 0);
        let c = Command::PlaceBuilding {
            kind: ServiceKind::FireHouse,
            at: TilePos::new(-59, 25),
            rotation: 3,
        };
        assert_eq!(w.apply(&c), ApplyOutcome::Applied);
        assert!(w.fire_cover(factory) > 0);
        let home = homes(&w)[0];
        w.vacate(&[home]);
        w.buildings.get_mut(home).unwrap().public[FIRE] = 0;
        assert!(w.fire_cover(home) > 0, "空き家に届かない");
    }
}
