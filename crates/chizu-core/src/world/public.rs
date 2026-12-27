//! 街の公共サービスの求め直しと読み取り。規則は [`crate::public_service`] にある。

use super::World;
use crate::building::Building;
use crate::citizens::HAPPINESS_MAX;
use crate::public_service::{
    self, Allotment, NearestSite, PublicLevels, PublicService, PublicState, allot, score,
};
use crate::state_hash::StateHasher;

/// 街全体の、公共サービス 1 つの読み取り用の集計。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PublicSummary {
    /// 求められている割合（0〜100）。
    pub need: u8,
    /// 家のある住民の数。
    pub citizens: u64,
    /// 施設が受け持っている住民の数。遠くて質の低い住民も数える。
    pub served: u64,
    /// 施設の受け持てる人数の合計。
    pub capacity: u64,
    /// 住民ごとの届き方の質の平均（0〜100）。
    pub quality: u8,
}

impl World {
    /// 建物の ID の添え字ごとの、そこに住む人の数。
    fn residents(&self) -> Vec<u64> {
        let p = &self.population;
        let mut out = Vec::new();
        for h in p.household_ids() {
            let Some(home) = p.home(h).flatten() else {
                continue;
            };
            if out.len() <= home.slot() {
                out.resize(home.slot() + 1, 0);
            }
            out[home.slot()] += p.members(h).map_or(0, |m| m.len() as u64);
        }
        out
    }

    fn allot_public(&self, service: PublicService, residents: &[u64]) -> Allotment {
        allot(
            service,
            &self.network,
            &self.facilities,
            &self.buildings,
            |id| residents.get(id.slot()).copied().unwrap_or(0),
        )
    }

    /// サービス `service` の、住宅ごとのいちばん近い施設。建物の ID の順に並ぶ。いまの状態から求める。
    pub(super) fn nearest_sites(&self, service: PublicService) -> Vec<NearestSite> {
        self.allot_public(service, &self.residents()).nearest
    }

    /// 公共サービスの施設が動く割合（%）。借金がかさむと、人も物も足りなくなって下がる。
    pub fn public_funding(&self) -> u8 {
        if self.facilities.iter().all(|f| f.kind.public().is_none()) {
            return public_service::QUALITY_MAX;
        }
        public_service::funded_percent(self.money, self.housed_citizens())
    }

    /// 届き方の質 `quality` に、施設が動く割合 `funding` をかける。
    fn funded(quality: u8, funding: u8) -> u8 {
        (u32::from(quality) * u32::from(funding) / u32::from(public_service::QUALITY_MAX)) as u8
    }

    /// 公共サービスの求められ方と、住宅ごとの届き方を求め直す。
    pub(crate) fn refresh_public(&mut self) {
        let citizens = self.housed_citizens();
        let need = PublicService::ALL.map(|s| s.need(citizens));
        let has_sites = self.facilities.iter().any(|f| f.kind.public().is_some());
        // 施設もなく求められてもいない小さな街では、何も書き換えない。
        if !has_sites && need == PublicLevels::default() && !self.uses_public() {
            return;
        }
        let residents = self.residents();
        let funding = self.public_funding();
        let mut levels = vec![PublicLevels::default(); self.buildings.slots()];
        for s in PublicService::ALL {
            for (id, q) in self.allot_public(s, &residents).homes {
                levels[id.slot()][s.index()] = Self::funded(q, funding);
            }
        }
        self.buildings.set_public(&levels);
        self.public = PublicState {
            need,
            version: self.public.version + 1,
        };
    }

    /// 公共サービスを一度でも求め直した街か。そうでない街の状態は、公共サービスを入れる前と同じである。
    pub(super) fn uses_public(&self) -> bool {
        self.public != PublicState::default()
    }

    /// 状態ハッシュに、公共サービスの分を書く。
    pub(super) fn write_public(&self, h: &mut StateHasher) {
        h.write_bytes(&self.public.need);
        h.write(&self.public.version);
        for (_, b) in self.buildings.iter() {
            h.write_bytes(&b.public);
        }
        let p = &self.population;
        for id in p.citizen_ids() {
            let row = p.citizen(id).expect("いる住民の行がない");
            h.write(&row.happiness.public);
        }
    }

    /// 街の公共サービスのようす。
    pub fn public_state(&self) -> &PublicState {
        &self.public
    }

    /// 家 `home` の公共サービスの点数。
    pub fn public_score(&self, home: &Building) -> u8 {
        score(self.public.need, home.public)
    }

    /// 越してくる人が見込む公共サービスの点数。家のある世帯の点数を平均して端数を切り捨てる。
    /// 家のある世帯がいなければ満点にする。
    pub fn newcomer_public(&self) -> u8 {
        let p = &self.population;
        let [sum, housed] = p.sum_households(|h| {
            let home = p.home(h).flatten().and_then(|b| self.buildings.get(b));
            home.map_or([0; 2], |home| [u64::from(self.public_score(home)), 1])
        });
        match housed {
            0 => HAPPINESS_MAX,
            n => (sum / n) as u8,
        }
    }

    /// サービス `service` の施設ごとの、受け持っている住民の数。[`World::facilities`] の添え字と組にして返す。
    /// いまの状態から求める。
    pub fn public_loads(&self, service: PublicService) -> Vec<(usize, u64)> {
        self.allot_public(service, &self.residents()).served
    }

    /// [`World::facilities`] の `index` 番目の公共サービスの施設が受け持つ住宅と、そのうち受け持つ住民の数。
    /// 近い住宅から順に並ぶ。公共サービスの施設でなければ空。いまの状態から求める。
    pub fn public_homes(&self, index: usize) -> Vec<(crate::id::BuildingId, u64)> {
        let Some(p) = self.facilities.get(index).and_then(|f| f.kind.public()) else {
            return Vec::new();
        };
        self.allot_public(p.service, &self.residents())
            .pairs
            .into_iter()
            .filter(|(i, _, _)| *i == index)
            .map(|(_, home, n)| (home, n))
            .collect()
    }

    /// サービス `service` の街全体の集計。いまの状態から求める。
    pub fn public_summary(&self, service: PublicService) -> PublicSummary {
        let residents = self.residents();
        let a = self.allot_public(service, &residents);
        let people = |id: crate::id::BuildingId| residents[id.slot()];
        let citizens = self.housed_citizens();
        let funding = self.public_funding();
        let points: u64 = a
            .homes
            .iter()
            .map(|(id, q)| people(*id) * u64::from(Self::funded(*q, funding)))
            .sum();
        PublicSummary {
            need: self.public.need[service.index()],
            citizens,
            served: a.served.iter().map(|(_, n)| n).sum(),
            capacity: self
                .facilities
                .iter()
                .filter_map(|f| f.kind.public())
                .filter(|p| p.service == service)
                .map(|p| p.capacity)
                .sum(),
            quality: points.checked_div(citizens).unwrap_or(0) as u8,
        }
    }

    /// 公共サービスの値が、書き出せる範囲にあるか。
    pub(super) fn public_is_consistent(&self) -> bool {
        let ok = |l: &PublicLevels| l.iter().all(|v| *v <= public_service::QUALITY_MAX);
        ok(&self.public.need) && self.buildings.iter().all(|(_, b)| ok(&b.public))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::command::{Command, ServiceKind, ZoneKind};
    use crate::tile::{TilePos, TileRect};
    use crate::units::Money;
    use crate::world::ApplyOutcome;
    use crate::world::happiness_causes::HappinessCause;
    use crate::world::people::tests::{city, run_days};

    const HEALTH: PublicService = PublicService::Health;

    /// 医療を求める大きさまで育てた街。求め始めたばかりでは、診療所 1 つの違いが平均の端数に消える。
    fn grown() -> World {
        // 商業も塗ると、工業のすぐ隣の家が減り、幸福度が足りて住宅が上の段階まで育つ。
        let mut w = city(&[
            ZoneKind::Residential,
            ZoneKind::Commercial,
            ZoneKind::Industrial,
        ]);
        while w.housed_citizens() <= HEALTH.wanted_from() + 500 {
            run_days(&mut w, 1);
            assert!(w.tick().0 < 20 * crate::clock::TICKS_PER_DAY, "育たない");
        }
        w.refresh_public();
        w
    }

    /// 縦の道路（x = -60）の東側に施設を置く。
    fn place(w: &mut World, kind: ServiceKind, y: i64) {
        let at = TilePos::new(-59, y);
        let c = Command::PlaceBuilding {
            kind,
            at,
            rotation: 3,
        };
        assert_eq!(w.apply(&c), ApplyOutcome::Applied);
    }

    fn quality(w: &World) -> BTreeMap<crate::id::BuildingId, u8> {
        w.buildings
            .iter()
            .map(|(id, b)| (id, b.public[HEALTH.index()]))
            .collect()
    }

    /// 施設ごとの家の並びは、受け持つ住民の数と合い、公共サービスの施設でなければ空である。
    #[test]
    fn the_homes_of_a_site_add_up_to_its_load() {
        let mut w = grown();
        place(&mut w, ServiceKind::Clinic, 0);
        let loads = w.public_loads(HEALTH);
        assert!(loads.iter().any(|(_, n)| *n > 0), "どの家にも届かない");
        for i in 0..w.facilities.len() {
            let sum: u64 = w.public_homes(i).iter().map(|(_, n)| n).sum();
            let load = loads.iter().find(|(k, _)| *k == i).map_or(0, |(_, n)| *n);
            assert_eq!(sum, load);
        }
    }

    #[test]
    fn a_small_town_is_left_as_it_was() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        while w.housed_citizens() < 300 {
            w.step();
        }
        assert!((1..=HEALTH.wanted_from()).contains(&w.housed_citizens()));
        assert!(!w.uses_public());
        assert_eq!(w.happiness_summary().1.public, HAPPINESS_MAX);
        assert_eq!(w.newcomer_public(), HAPPINESS_MAX);
    }

    /// 求められているのに届かない街では幸福度が下がり、診療所を置くと、その場で近くの家から戻る。
    #[test]
    fn a_clinic_serves_the_homes_around_it() {
        let mut w = grown();
        let need = w.public_state().need[HEALTH.index()];
        assert!(need > 0);
        let missing = score(w.public_state().need, PublicLevels::default());
        assert_eq!(w.newcomer_public(), missing);
        let lack = |w: &World| {
            w.happiness_causes()
                .of(HappinessCause::LittleHealthcare)
                .centi
        };
        let before = lack(&w);
        // 1 人ずつ、重みの和（12）分の 1 点で切り捨てる。
        let want = i64::from(need) * i64::from(HEALTH.weight());
        assert!((want - 9..=want).contains(&before), "{before} {want}");

        place(&mut w, ServiceKind::Clinic, 20);
        let after = quality(&w);
        assert!(after.values().any(|q| *q == 100));
        assert!(lack(&w) < before);
        assert!(w.newcomer_public() > missing);
        let s = w.public_summary(HEALTH);
        assert!(s.served > 0 && s.served <= s.capacity && s.served <= s.citizens);
        assert_eq!(w.public_loads(HEALTH)[0].1, s.served);
        let upkeep = ServiceKind::Clinic.upkeep_per_day();
        assert_eq!(
            w.finances().public_upkeep,
            [upkeep, Money::ZERO, Money::ZERO, Money::ZERO, Money::ZERO]
        );

        let back = World::from_snapshot(&w.to_snapshot()).unwrap();
        assert_eq!(back.state_hash(), w.state_hash());
        assert_eq!(quality(&back), after);

        let area = TileRect::from_corners(TilePos::new(-59, 20), TilePos::new(-59, 20));
        assert_eq!(w.apply(&Command::Bulldoze { area }), ApplyOutcome::Applied);
        assert!(quality(&w).values().all(|q| *q == 0));
        assert_eq!(w.finances().public_upkeep, [Money::ZERO; 5]);
    }

    /// 学校の足り方は、街が求める教育と、家への届き方から決まる。
    #[test]
    fn the_schooled_share_follows_need_and_reach() {
        const EDUCATION: usize = PublicService::Education.index();
        let mut w = grown();
        // まだ教育を求めない大きさなので、学校がなくても足りている。
        assert_eq!(w.public.need[EDUCATION], 0);
        assert_eq!(w.city_stats().schooled, 100);
        w.public.need[EDUCATION] = 40;
        assert_eq!(w.city_stats().schooled, 60);
        w.public.need[EDUCATION] = 100;
        assert_eq!(w.city_stats().schooled, 0);
        place(&mut w, ServiceKind::SmallSchool, 20);
        w.public.need[EDUCATION] = 100;
        let some = w.city_stats().schooled;
        assert!((1..100).contains(&some), "{some}");
    }

    /// 借金がかさむほど、公共サービスの届き方が落ちる。返せば戻る。
    /// 学校を置くと、教育の届く割合に応じて住宅の税収だけが増える。
    #[test]
    fn a_school_raises_the_wages_of_the_homes_it_reaches() {
        const EDUCATION: usize = PublicService::Education.index();
        let mut w = grown();
        let before = w.finances();
        assert_eq!(before.schooled_taxes, Money::ZERO);
        place(&mut w, ServiceKind::SmallSchool, 20);
        // 施設を置いて建物が消えても比べられるよう、教育の届き方だけを変えて見る
        let taxes_at = |w: &mut World, quality: u8| {
            let ids: Vec<_> = w.buildings.iter().map(|(id, _)| id).collect();
            for id in ids {
                w.buildings.get_mut(id).unwrap().public[EDUCATION] = quality;
            }
            w.finances()
        };
        assert!(w.finances().schooled_taxes > Money::ZERO, "学校が届かない");
        let (none, half, full) = (
            taxes_at(&mut w, 0),
            taxes_at(&mut w, 50),
            taxes_at(&mut w, 100),
        );
        assert_eq!(none.schooled_taxes, Money::ZERO);
        let homes = |f: &crate::world::economy::Finances| f.taxes[0].0;
        for (f, percent) in [(half, 125), (full, 150)] {
            assert!((homes(&f) - homes(&none) * percent / 100).abs() <= 2);
            assert!((homes(&f) - homes(&none) - f.schooled_taxes.0).abs() <= 2);
            assert_eq!(f.taxes[1..], none.taxes[1..]);
        }
    }

    #[test]
    fn debt_starves_the_public_services() {
        let mut w = grown();
        place(&mut w, ServiceKind::Clinic, 20);
        let full = quality(&w);
        let worst = w.housed_citizens() as i64 * public_service::WORST_DEBT_PER_CITIZEN;
        let summary = |w: &World| w.public_summary(PublicService::Health).quality;
        let served = summary(&w);
        let under = |w: &mut World, money| {
            w.money = Money(money);
            w.refresh_public();
            w.public_funding()
        };
        for (money, funding) in [(0, 100), (-worst / 2, 60), (-worst, 20), (i64::MIN, 20)] {
            assert_eq!(under(&mut w, money), funding, "{money}");
            let all = u32::from(served) * u32::from(funding) / 100;
            assert!(u32::from(summary(&w)).abs_diff(all) <= 1, "{money}");
            for (id, q) in quality(&w) {
                assert_eq!(
                    u32::from(q),
                    u32::from(full[&id]) * u32::from(funding) / 100
                );
            }
        }
        under(&mut w, 1);
        assert_eq!(quality(&w), full);
    }

    /// 施設は、自分のサービスだけを受け持つ。
    #[test]
    fn a_site_serves_only_its_own_service() {
        let mut w = grown();
        place(&mut w, ServiceKind::Clinic, 20);
        let garbage = PublicService::Garbage;
        assert_eq!(w.public_summary(garbage).quality, 0);
        place(&mut w, ServiceKind::Incinerator, 28);
        assert!(w.public_summary(garbage).quality > 0);
        assert!(w.public_summary(HEALTH).quality > 0);
        assert_eq!(w.public_loads(garbage).len(), 1);
    }

    /// 近い家から枠を埋め、埋まった施設からあふれた家は、届く範囲の次に近い施設に入る。
    #[test]
    fn homes_fill_the_nearest_site_first_and_spill_over() {
        let mut w = grown();
        place(&mut w, ServiceKind::Clinic, 20);
        let capacity = ServiceKind::Clinic.public().unwrap().capacity;
        // 人が枠より多くなるよう、同じ家に大勢が住んでいるものとする。
        let crowd = vec![40; w.buildings.slots()];
        let one = w.allot_public(HEALTH, &crowd);
        assert_eq!(one.served, vec![(w.facilities.len() - 1, capacity)]);
        place(&mut w, ServiceKind::Hospital, 28);
        let two = w.allot_public(HEALTH, &crowd);
        assert!(two.served.iter().map(|(_, n)| n).sum::<u64>() > capacity);
        let now: BTreeMap<_, _> = two.homes.iter().copied().collect();
        assert!(two.homes.len() > one.homes.len());
        for (id, q) in &one.homes {
            assert!(now[id] >= *q, "{id:?}");
        }
    }

    /// 1 時間ごとの見直しで、街が大きくなるほど求められる割合が上がる。
    #[test]
    fn the_need_follows_the_population_every_hour() {
        let mut w = grown();
        run_days(&mut w, 1);
        let need = w.public_state().need[HEALTH.index()];
        let now = HEALTH.need(w.housed_citizens());
        assert!(need > 0 && need.abs_diff(now) <= 15, "{need} {now}");
    }
}
