//! 住民データ層の表。
//!
//! 住民と世帯は列ごとの `Vec`（SoA）で持ち、行の添え字は [`crate::id::Slots`] で割り当てる。
//! 消した行の列は [`CitizenRow::VACANT`] などの決まった値に戻すので、状態ハッシュは列をそのままなめればよい。

use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::building::{BuildingCounts, Buildings};
use crate::id::{BuildingId, CitizenId, HouseholdId, Slots, TripId};
use crate::rng::Pcg32;
use crate::schedule::DepartureQueue;
use crate::state_hash::{StateHash, StateHasher};
use crate::units::{Money, Tick};

/// 1 世帯の住民の数の上限。
pub const MAX_HOUSEHOLD_SIZE: u32 = 4;

/// 働く年齢の範囲（歳）。
pub const WORKING_AGES: core::ops::RangeInclusive<u8> = 18..=64;

/// 1 つの世帯の所持金と住民の年齢を引く。人数は 1〜[`MAX_HOUSEHOLD_SIZE`] 人を引いてから `limit` で削る。
/// 最初の 1 人は 18〜79 歳、残りは 0〜79 歳である。引く順番は人数、所持金、年齢の順に決めてある。
pub fn draw_household(r: &mut Pcg32, limit: u32) -> (Money, SmallVec<[u8; 4]>) {
    let size = (1 + r.below(MAX_HOUSEHOLD_SIZE)).min(limit);
    let money = Money(i64::from(r.below(100_000)));
    let ages = (0..size)
        .map(|i| if i == 0 { 18 + r.below(62) } else { r.below(80) } as u8)
        .collect();
    (money, ages)
}

/// 通勤の時間を均すときの重みの逆数。新しく測った 1 回を、この数で割った重みで混ぜる。
/// 通勤は 1 日に 1 回なので、4 なら直近の数日の様子になり、1 日の渋滞で幸福度が跳ねない。
pub const COMMUTE_SMOOTHING: u64 = 4;

/// 幸福度の要素の点数の上限。点数は `0..=HAPPINESS_MAX` である。
pub const HAPPINESS_MAX: u8 = 100;

/// 住民が次に向かう先。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Activity {
    #[default]
    Home = 0,
    /// 家から職場へ。
    Work = 1,
    /// 店、用事のある建物、仕事の相手、会う人の家など、通勤でない用の行き先。
    Out = 2,
    /// 外回りや昼食から職場へ戻る。
    Resume = 3,
}

/// 住民の予定の状態。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleState {
    pub next: Activity,
    /// 出発を待っているなら、出発する tick。出発の待ち行列にも同じ値が入っている。
    pub depart_at: Option<Tick>,
}

/// 幸福度の 6 つの要素。重みを付けて足すのは世帯の属性が要るので、ここでは要素の点数だけを持つ。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HappinessParts {
    pub commute: u8,
    pub services: u8,
    /// 車を置く枠を持てたか、借りた共同の駐車場が遠くないか、料金が高くないか。
    pub parking: u8,
    pub wealth: u8,
    /// 家のまわりの騒音、汚染、公園の緑。
    pub environment: u8,
    /// 求められている公共サービスが届いているか。小さい街では満点である。
    pub public: u8,
}

impl HappinessParts {
    pub const NEUTRAL: HappinessParts = HappinessParts {
        commute: HAPPINESS_MAX / 2,
        services: HAPPINESS_MAX / 2,
        parking: HAPPINESS_MAX / 2,
        wealth: HAPPINESS_MAX / 2,
        environment: HAPPINESS_MAX / 2,
        public: HAPPINESS_MAX,
    };
}

/// 住民 1 人ぶんの列の値。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CitizenRow {
    pub household: HouseholdId,
    /// 年齢（歳）。
    pub age: u8,
    pub workplace: Option<BuildingId>,
    pub schedule: ScheduleState,
    pub happiness: HappinessParts,
    pub trip: Option<TripId>,
    /// 職場への通勤にかかった時間（移動の秒）を均した値。いまの家と職場でまだ 1 度も着いていなければ `None`。
    pub commute: Option<u32>,
}

impl CitizenRow {
    /// 消した行に入れておく値。
    pub const VACANT: CitizenRow = CitizenRow {
        household: HouseholdId {
            index: u32::MAX,
            generation: 0,
        },
        age: 0,
        workplace: None,
        schedule: ScheduleState {
            next: Activity::Home,
            depart_at: None,
        },
        happiness: HappinessParts::NEUTRAL,
        trip: None,
        commute: None,
    };
}

/// 組ごとの更新が 1 人の住民に書き戻す値。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CitizenChange {
    pub schedule: ScheduleState,
    pub happiness: HappinessParts,
}

/// 住民の表。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Citizens {
    pub(crate) slots: Slots,
    household: Vec<HouseholdId>,
    age: Vec<u8>,
    workplace: Vec<Option<BuildingId>>,
    schedule: Vec<ScheduleState>,
    happiness: Vec<HappinessParts>,
    trip: Vec<Option<TripId>>,
    commute: Vec<Option<u32>>,
}

impl Citizens {
    pub(crate) fn row(&self, slot: usize) -> CitizenRow {
        CitizenRow {
            household: self.household[slot],
            age: self.age[slot],
            workplace: self.workplace[slot],
            schedule: self.schedule[slot],
            happiness: self.happiness[slot],
            trip: self.trip[slot],
            commute: self.commute[slot],
        }
    }

    fn set_row(&mut self, slot: usize, row: CitizenRow) {
        self.household[slot] = row.household;
        self.age[slot] = row.age;
        self.workplace[slot] = row.workplace;
        self.schedule[slot] = row.schedule;
        self.happiness[slot] = row.happiness;
        self.trip[slot] = row.trip;
        self.commute[slot] = row.commute;
    }

    fn insert(&mut self, row: CitizenRow) -> CitizenId {
        let ((index, generation), grew) = self.slots.alloc();
        if grew {
            self.household.push(row.household);
            self.age.push(row.age);
            self.workplace.push(row.workplace);
            self.schedule.push(row.schedule);
            self.happiness.push(row.happiness);
            self.trip.push(row.trip);
            self.commute.push(row.commute);
        } else {
            self.set_row(index as usize, row);
        }
        CitizenId { index, generation }
    }
}

/// 世帯の表。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Households {
    slots: Slots,
    /// 住んでいる建物。建物の表ができるまでは、どの世帯も `None` である。
    home: Vec<Option<BuildingId>>,
    /// 家がないなら、家を失った（または家なしと分かった）tick。家があれば `None` である。
    homeless_since: Vec<Option<Tick>>,
    money: Vec<Money>,
    /// 世帯の住民。加わった順に並ぶ。
    members: Vec<SmallVec<[CitizenId; 4]>>,
}

/// 住民データ層。住民と世帯の表と、出発の待ち行列をまとめて持ち、互いの整合を保つ。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Population {
    pub(crate) citizens: Citizens,
    households: Households,
    pub(crate) departures: DepartureQueue,
}

/// 和をスレッドに分けるときの、1 つの仕事の行の数。1 行は数十ナノ秒なので、これより小さいと分ける手間のほうが重い。
/// 単体テストでは、小さな街でも分けて回るように小さくする。
#[cfg(feature = "parallel")]
const SUM_CHUNK: usize = if cfg!(test) { 16 } else { 4_096 };

/// 行 `0..len` の、数の組の和。
fn sum_slots<const N: usize>(
    len: usize,
    one: impl Fn(usize) -> Option<[u64; N]> + Sync,
) -> [u64; N] {
    let add = |mut a: [u64; N], b: [u64; N]| {
        for (a, b) in a.iter_mut().zip(b) {
            *a += b;
        }
        a
    };
    #[cfg(feature = "parallel")]
    if len > SUM_CHUNK {
        use rayon::prelude::*;
        return (0..len)
            .into_par_iter()
            .with_min_len(SUM_CHUNK)
            .filter_map(&one)
            .reduce(|| [0; N], add);
    }
    (0..len).filter_map(one).fold([0; N], add)
}

impl Population {
    pub fn citizen_count(&self) -> usize {
        self.citizens.slots.live_count()
    }

    pub fn household_count(&self) -> usize {
        self.households.slots.live_count()
    }

    /// 読み戻した表の列の長さと、住民、世帯、出発の待ち行列のあいだの参照が食い違っていないか。
    pub(crate) fn is_consistent(&self) -> bool {
        let (c, h) = (&self.citizens, &self.households);
        let (n, m) = (c.slots.len(), h.slots.len());
        let columns = [
            c.household.len(),
            c.age.len(),
            c.workplace.len(),
            c.schedule.len(),
            c.happiness.len(),
            c.trip.len(),
            c.commute.len(),
        ]
        .iter()
        .all(|l| *l == n)
            && [
                h.home.len(),
                h.homeless_since.len(),
                h.money.len(),
                h.members.len(),
            ]
            .iter()
            .all(|l| *l == m);
        if !(columns && c.slots.is_consistent() && h.slots.is_consistent()) {
            return false;
        }
        let mut members = 0;
        let households = self.household_ids().all(|id| {
            let list = &h.members[id.slot()];
            members += list.len();
            list.iter().enumerate().all(|(i, m)| {
                self.contains_citizen(*m) && c.household[m.slot()] == id && !list[..i].contains(m)
            })
        });
        let waiting = |id: CitizenId| c.schedule[id.slot()].depart_at;
        households
            && members == self.citizen_count()
            && self
                .departures
                .iter()
                .all(|(at, id)| self.contains_citizen(id) && waiting(id) == Some(at))
            && self.departures.len()
                == self
                    .citizen_ids()
                    .filter(|id| waiting(*id).is_some())
                    .count()
    }

    pub fn contains_citizen(&self, id: CitizenId) -> bool {
        self.citizens.slots.contains(id.index, id.generation)
    }

    pub fn contains_household(&self, id: HouseholdId) -> bool {
        self.households.slots.contains(id.index, id.generation)
    }

    pub fn citizen(&self, id: CitizenId) -> Option<CitizenRow> {
        self.contains_citizen(id)
            .then(|| self.citizens.row(id.slot()))
    }

    /// 住民 `id` の職場。行をまるごと読むより軽い。
    pub fn workplace(&self, id: CitizenId) -> Option<BuildingId> {
        self.contains_citizen(id)
            .then(|| self.citizens.workplace[id.slot()])
            .flatten()
    }

    /// 住民 `id` の幸福度。行をまるごと読むより軽い。
    pub fn happiness(&self, id: CitizenId) -> Option<HappinessParts> {
        self.contains_citizen(id)
            .then(|| self.citizens.happiness[id.slot()])
    }

    /// 建物ごとの、そこで働く住民の数。消えた建物を指す住民は数えない。
    pub fn workers_by_building<'a>(&self, buildings: &'a Buildings) -> BuildingCounts<'a> {
        let c = &self.citizens;
        BuildingCounts::tally(buildings, c.slots.len(), |row| {
            c.slots.current(row).and(c.workplace[row])
        })
    }

    /// 建物ごとの、そこに住む世帯の数。消えた建物を指す世帯は数えない。
    pub fn households_by_building<'a>(&self, buildings: &'a Buildings) -> BuildingCounts<'a> {
        let h = &self.households;
        BuildingCounts::tally(buildings, h.slots.len(), |row| {
            h.slots.current(row).and(h.home[row])
        })
    }

    /// いる住民の ID を ID の順に返す。
    pub fn citizen_ids(&self) -> impl Iterator<Item = CitizenId> + '_ {
        let slots = &self.citizens.slots;
        (0..slots.len()).filter_map(|slot| {
            let (index, generation) = slots.current(slot)?;
            Some(CitizenId { index, generation })
        })
    }

    /// いる住民それぞれの数の組 `f` の和。人数が多ければスレッドに分ける。整数の和なので、分け方で結果は変わらない。
    pub(crate) fn sum_citizens<const N: usize>(
        &self,
        f: impl Fn(CitizenId, &CitizenRow) -> [u64; N] + Sync,
    ) -> [u64; N] {
        let slots = &self.citizens.slots;
        sum_slots(slots.len(), |slot| {
            let (index, generation) = slots.current(slot)?;
            Some(f(CitizenId { index, generation }, &self.citizens.row(slot)))
        })
    }

    /// いる世帯それぞれの数の組 `f` の和。[`Self::sum_citizens`] と同じである。
    pub(crate) fn sum_households<const N: usize>(
        &self,
        f: impl Fn(HouseholdId) -> [u64; N] + Sync,
    ) -> [u64; N] {
        let slots = &self.households.slots;
        sum_slots(slots.len(), |slot| {
            let (index, generation) = slots.current(slot)?;
            Some(f(HouseholdId { index, generation }))
        })
    }

    /// 世帯の表の長さ。いなくなった世帯の行も含む。
    pub(crate) fn household_slots(&self) -> usize {
        self.households.slots.len()
    }

    /// いる世帯の ID を ID の順に返す。
    pub fn household_ids(&self) -> impl Iterator<Item = HouseholdId> + '_ {
        let slots = &self.households.slots;
        (0..slots.len()).filter_map(|slot| {
            let (index, generation) = slots.current(slot)?;
            Some(HouseholdId { index, generation })
        })
    }

    /// 世帯の住む家を決める。家をなくすなら、すでに家なしでない限り `now` から家なしとする。
    /// 世帯がなければ何もしない。
    pub(crate) fn set_home(&mut self, id: HouseholdId, home: Option<BuildingId>, now: Tick) {
        if self.contains_household(id) {
            let h = &mut self.households;
            if h.home[id.slot()] != home {
                // 家が変われば、測った通勤は前の家からのものになる。
                for m in &h.members[id.slot()] {
                    self.citizens.commute[m.slot()] = None;
                }
            }
            h.home[id.slot()] = home;
            let since = &mut h.homeless_since[id.slot()];
            *since = if home.is_some() {
                None
            } else {
                since.or(Some(now))
            };
        }
    }

    /// 世帯が家なしになった tick。家があるか、家なしとまだ分かっていなければ `Some(None)` である。
    pub fn homeless_since(&self, id: HouseholdId) -> Option<Option<Tick>> {
        self.contains_household(id)
            .then(|| self.households.homeless_since[id.slot()])
    }

    /// 住民の職場を決める。住民がいなければ何もしない。
    pub(crate) fn set_workplace(&mut self, id: CitizenId, workplace: Option<BuildingId>) {
        if self.contains_citizen(id) {
            let c = &mut self.citizens;
            if c.workplace[id.slot()] != workplace {
                c.commute[id.slot()] = None;
            }
            c.workplace[id.slot()] = workplace;
        }
    }

    /// 住民が家から職場に着くまでにかかった時間（移動の秒）を、通勤の時間の均した値に入れる。
    /// まだ測っていなければその値にし、測ってあれば [`COMMUTE_SMOOTHING`] 分の 1 だけ近づける。
    /// 住民がいなければ何もしない。
    pub(crate) fn record_commute(&mut self, id: CitizenId, seconds: u64) {
        if !self.contains_citizen(id) {
            return;
        }
        let seconds = u32::try_from(seconds).unwrap_or(u32::MAX);
        let slot = &mut self.citizens.commute[id.slot()];
        *slot = Some(match *slot {
            None => seconds,
            Some(old) => {
                let n = COMMUTE_SMOOTHING;
                let mixed = (u64::from(old) * (n - 1) + u64::from(seconds) + n / 2) / n;
                u32::try_from(mixed).expect("均した通勤の時間は 2 つの値のあいだにある")
            }
        });
    }

    /// 測った通勤の時間を捨てる。住民がいなければ何もしない。
    #[cfg(test)]
    pub(crate) fn forget_commute(&mut self, id: CitizenId) {
        if self.contains_citizen(id) {
            self.citizens.commute[id.slot()] = None;
        }
    }

    /// 住民がいま乗っている移動を決める。住民がいなければ何もしない。
    pub(crate) fn set_trip(&mut self, id: CitizenId, trip: Option<TripId>) {
        if self.contains_citizen(id) {
            self.citizens.trip[id.slot()] = trip;
        }
    }

    pub fn members(&self, id: HouseholdId) -> Option<&[CitizenId]> {
        self.contains_household(id)
            .then(|| self.households.members[id.slot()].as_slice())
    }

    pub fn household_money(&self, id: HouseholdId) -> Option<Money> {
        self.contains_household(id)
            .then(|| self.households.money[id.slot()])
    }

    pub fn home(&self, id: HouseholdId) -> Option<Option<BuildingId>> {
        self.contains_household(id)
            .then(|| self.households.home[id.slot()])
    }

    pub fn departures(&self) -> &DepartureQueue {
        &self.departures
    }

    /// 世帯の蓄えを決める。世帯がいなければ何もしない。
    pub(crate) fn set_household_money(&mut self, id: HouseholdId, money: Money) {
        if self.contains_household(id) {
            self.households.money[id.slot()] = money;
        }
    }

    /// 住む家のまだない世帯を足す。
    pub fn add_household(&mut self, money: Money) -> HouseholdId {
        let h = &mut self.households;
        let ((index, generation), grew) = h.slots.alloc();
        if grew {
            h.home.push(None);
            h.homeless_since.push(None);
            h.money.push(money);
            h.members.push(SmallVec::new());
        } else {
            h.money[index as usize] = money;
        }
        HouseholdId { index, generation }
    }

    /// 世帯を、その住民ごと消す。
    pub fn remove_household(&mut self, id: HouseholdId) -> bool {
        if !self.contains_household(id) {
            return false;
        }
        let slot = id.slot();
        for member in core::mem::take(&mut self.households.members[slot]) {
            self.remove_citizen(member);
        }
        let h = &mut self.households;
        h.slots.release(id.index, id.generation);
        h.home[slot] = None;
        h.homeless_since[slot] = None;
        h.money[slot] = Money::ZERO;
        true
    }

    /// 世帯に住民を 1 人足す。世帯がなければ `None` を返す。
    pub fn add_citizen(&mut self, household: HouseholdId, age: u8) -> Option<CitizenId> {
        if !self.contains_household(household) {
            return None;
        }
        let id = self.citizens.insert(CitizenRow {
            household,
            age,
            ..CitizenRow::VACANT
        });
        self.households.members[household.slot()].push(id);
        Some(id)
    }

    /// 住民の年齢を変える。
    pub(crate) fn set_age(&mut self, id: CitizenId, age: u8) {
        assert!(self.contains_citizen(id), "住民がいない");
        self.citizens.age[id.slot()] = age;
    }

    /// 蓄えを別の世帯へ移す。
    pub(crate) fn move_money(&mut self, from: HouseholdId, to: HouseholdId, amount: Money) {
        for h in [from, to] {
            assert!(self.contains_household(h), "世帯がない");
        }
        let money = &mut self.households.money;
        money[from.slot()] = money[from.slot()] - amount;
        money[to.slot()] = money[to.slot()] + amount;
    }

    /// 住民を別の世帯へ移す。
    pub(crate) fn move_citizen(&mut self, id: CitizenId, to: HouseholdId) {
        let from = self.citizen(id).expect("住民がいない").household;
        assert!(self.contains_household(to), "移る先の世帯がない");
        self.households.members[from.slot()].retain(|m| *m != id);
        self.households.members[to.slot()].push(id);
        self.citizens.household[id.slot()] = to;
    }

    /// 住民を消す。世帯の住民の一覧と、出発の待ち行列からも外す。世帯は残す。
    pub fn remove_citizen(&mut self, id: CitizenId) -> bool {
        let Some(row) = self.citizen(id) else {
            return false;
        };
        if let Some(t) = row.schedule.depart_at {
            self.departures.remove(t, id);
        }
        if self.contains_household(row.household) {
            self.households.members[row.household.slot()].retain(|m| *m != id);
        }
        self.citizens.slots.release(id.index, id.generation);
        self.citizens.set_row(id.slot(), CitizenRow::VACANT);
        true
    }

    /// 住民の予定を変え、出発の待ち行列を合わせる。住民がいなければ `false` を返す。
    pub fn set_schedule(&mut self, id: CitizenId, schedule: ScheduleState) -> bool {
        let Some(row) = self.citizen(id) else {
            return false;
        };
        if row.schedule.depart_at != schedule.depart_at {
            if let Some(t) = row.schedule.depart_at {
                self.departures.remove(t, id);
            }
            if let Some(t) = schedule.depart_at {
                self.departures.insert(t, id);
            }
        }
        self.citizens.schedule[id.slot()] = schedule;
        true
    }

    #[track_caller]
    pub(crate) fn apply_change(&mut self, id: CitizenId, change: CitizenChange) {
        let h = change.happiness;
        assert!(
            h.commute <= HAPPINESS_MAX && h.services <= HAPPINESS_MAX && h.wealth <= HAPPINESS_MAX,
            "幸福度の点数が上限を超えた: {h:?}"
        );
        self.set_schedule(id, change.schedule);
        self.citizens.happiness[id.slot()] = change.happiness;
    }

    /// `now` までに出発する住民を、出発の tick の順（同じ tick は ID の順）に取り出す。
    /// 取り出した住民の予定からは出発の tick を消す。
    pub fn pop_departures(&mut self, now: Tick) -> Vec<CitizenId> {
        let due = self.departures.pop_due(now);
        for id in &due {
            self.citizens.schedule[id.slot()].depart_at = None;
        }
        due
    }
}

impl StateHash for Activity {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&(*self as u8));
    }
}

impl StateHash for ScheduleState {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.next);
        h.write(&self.depart_at);
    }
}

impl StateHash for HappinessParts {
    // 公共サービスの点は、サービスを求める街でだけ `World` がまとめて書く。
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&[
            self.commute,
            self.services,
            self.parking,
            self.wealth,
            self.environment,
        ]);
    }
}

impl StateHash for Citizens {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.slots);
        h.write(&self.household);
        h.write(&self.age);
        h.write(&self.workplace);
        h.write(&self.schedule);
        h.write(&self.happiness);
        h.write(&self.trip);
        h.write(&self.commute);
    }
}

impl StateHash for Households {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.slots);
        h.write(&self.home);
        h.write(&self.homeless_since);
        h.write(&self.money);
        h.write_len(self.members.len());
        for m in &self.members {
            h.write(m.as_slice());
        }
    }
}

impl StateHash for Population {
    fn write_state(&self, h: &mut StateHasher) {
        h.write(&self.citizens);
        h.write(&self.households);
        h.write(&self.departures);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state_hash::state_hash_of;

    #[test]
    fn add_and_remove_keep_households_and_departures_consistent() {
        let mut p = Population::default();
        let h = p.add_household(Money(1_000));
        let a = p.add_citizen(h, 30).unwrap();
        let b = p.add_citizen(h, 5).unwrap();
        assert_eq!(p.members(h), Some(&[a, b][..]));
        assert_eq!(p.citizen(b).unwrap().age, 5);
        assert_eq!(p.citizen(b).unwrap().household, h);

        let leave = ScheduleState {
            next: Activity::Work,
            depart_at: Some(Tick(10)),
        };
        assert!(p.set_schedule(a, leave));
        assert_eq!(p.departures().len(), 1);
        assert!(p.remove_citizen(a));
        assert!(!p.remove_citizen(a));
        assert_eq!(p.citizen(a), None);
        assert_eq!(p.departures().len(), 0);
        assert_eq!(p.members(h), Some(&[b][..]));

        // 消した住民の添え字は、世代を上げて使い回す。
        let c = p.add_citizen(h, 40).unwrap();
        assert_eq!((c.index, c.generation), (a.index, a.generation + 1));
        assert_eq!(p.citizen_ids().collect::<Vec<_>>(), [c, b]);

        assert!(p.remove_household(h));
        assert_eq!((p.citizen_count(), p.household_count()), (0, 0));
        assert_eq!(p.add_citizen(h, 1), None);
    }

    #[test]
    fn the_same_operations_give_the_same_hash() {
        let build = || {
            let mut p = Population::default();
            let h = p.add_household(Money(5));
            let a = p.add_citizen(h, 1).unwrap();
            p.add_citizen(h, 2).unwrap();
            p.remove_citizen(a);
            p
        };
        let mut other = build();
        assert_eq!(state_hash_of(&build()), state_hash_of(&other));
        let before = state_hash_of(&other);
        other.add_household(Money(5));
        assert_ne!(state_hash_of(&other), before);
    }

    #[test]
    fn popping_departures_clears_the_departure_tick() {
        let mut p = Population::default();
        let h = p.add_household(Money::ZERO);
        let ids: Vec<_> = (0..3).map(|_| p.add_citizen(h, 20).unwrap()).collect();
        for (id, t) in ids.iter().zip([7, 5, 5]).rev() {
            p.set_schedule(
                *id,
                ScheduleState {
                    next: Activity::Out,
                    depart_at: Some(Tick(t)),
                },
            );
        }
        assert_eq!(p.pop_departures(Tick(6)), [ids[1], ids[2]]);
        assert_eq!(p.citizen(ids[1]).unwrap().schedule.depart_at, None);
        assert_eq!(p.pop_departures(Tick(7)), [ids[0]]);
        assert!(p.departures().is_empty());
    }

    #[test]
    fn reused_household_starts_empty_and_its_removal_clears_departures() {
        let mut p = Population::default();
        let h = p.add_household(Money(9));
        let a = p.add_citizen(h, 30).unwrap();
        p.set_schedule(
            a,
            ScheduleState {
                next: Activity::Work,
                depart_at: Some(Tick(3)),
            },
        );
        let home = BuildingId {
            index: 1,
            generation: 0,
        };
        p.set_home(h, Some(home), Tick(1));
        assert_eq!(p.homeless_since(h), Some(None));
        p.set_home(h, None, Tick(2));
        p.set_home(h, None, Tick(3));
        assert_eq!(p.homeless_since(h), Some(Some(Tick(2))));
        p.set_home(h, Some(home), Tick(4));
        assert!(p.remove_household(h));
        assert!(p.departures().is_empty());
        assert_eq!(p.citizen(a), None);

        let g = p.add_household(Money(4));
        assert_eq!((g.index, g.generation), (h.index, h.generation + 1));
        assert_eq!(p.members(g), Some(&[][..]));
        assert_eq!(p.home(g), Some(None));
        assert_eq!(p.homeless_since(g), Some(None));
        assert_eq!(p.household_money(g), Some(Money(4)));
        assert_eq!(p.members(h), None);
    }

    #[test]
    fn commute_is_smoothed_and_forgotten_when_home_or_work_changes() {
        let mut p = Population::default();
        let h = p.add_household(Money::ZERO);
        let a = p.add_citizen(h, 30).unwrap();
        let b = |index| BuildingId {
            index,
            generation: 0,
        };
        p.set_home(h, Some(b(1)), Tick(0));
        p.set_workplace(a, Some(b(2)));
        let commute = |p: &Population| p.citizen(a).unwrap().commute;
        assert_eq!(commute(&p), None);
        p.record_commute(a, 400);
        assert_eq!(commute(&p), Some(400));
        // 1/4 ずつ近づくので、1 回の長い通勤では跳ねない。
        p.record_commute(a, 800);
        assert_eq!(commute(&p), Some(500));
        p.record_commute(a, 500);
        assert_eq!(commute(&p), Some(500));
        // 同じ職場を決め直しても、測った値は残す。
        p.set_workplace(a, Some(b(2)));
        assert_eq!(commute(&p), Some(500));
        p.set_workplace(a, Some(b(3)));
        assert_eq!(commute(&p), None);
        p.record_commute(a, 300);
        p.set_home(h, Some(b(1)), Tick(1));
        assert_eq!(commute(&p), Some(300));
        p.set_home(h, Some(b(4)), Tick(2));
        assert_eq!(commute(&p), None);
        p.record_commute(a, u64::MAX);
        assert_eq!(commute(&p), Some(u32::MAX));
    }
}
