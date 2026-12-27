//! 外からの移住、職場の割り当て、1 日の予定。
//!
//! - 移住：道路で「外の世界」とつながった住宅に空きがあり、住宅の需要があれば、
//!   世帯が外から来て入る。来る数は需要と空き家の数に応じて増える。家を失った世帯がいれば、
//!   新しい世帯より先に空き家へ入る。家のないまま [`HOMELESS_LEAVE_TICKS`] たった世帯は街を出ていく。
//! - 建物が消えたら、その tick のうちに住む世帯を家なしにし、働く住民の職場を外す。
//! - 出ていく：幸福度の平均が境目より低い世帯は、1 時間ごとに、下回った点数に比例する確率で街を出ていく。
//!   幸福度の平均は住宅の需要にも効く。
//! - 職場：[`assign_jobs`] で割り当て、職場ができた住民に通勤の予定を立てる。
//! - 休み：働く住民は [`WEEK_DAYS`] 日のうち [`DAYS_OFF`] 日を休む。どの日に休むかは人ごとに違う。
//! - 予定：家にいる住民は勤めの始まる前に職場へ、職場にいる住民は勤めが終わると家へ出発する。出発の tick は
//!   出発の待ち行列に積み、時刻が来たら移動を始め（`world::commute`）、着いたら居場所を切り替える。
//!   勤務の時間帯（[`Shift`]）は職場の区画で決まり、工場の住民は昼、夕方、夜の組に分かれる。家を出る時刻は、その頂のまわりに山の形に散らす。
//!   帰りに出る時刻は、職場に着いた時刻に勤務の長さと残業を足して決める。

use std::collections::{BTreeSet, VecDeque};

use super::{CitizenPlace, World};
use crate::building::{BuildingCounts, CityStats, DemandFactorKind, demand_factors};
use crate::citizens::{Activity, MAX_HOUSEHOLD_SIZE, ScheduleState, WORKING_AGES, draw_household};
use crate::citizens::{HAPPINESS_MAX, HappinessParts};
use crate::clock::TICKS_PER_DAY;
use crate::command::{Density, ZoneKind};
use crate::happiness;
use crate::id::{BuildingId, CitizenId, HouseholdId};
use crate::jobs::assign_jobs;
use crate::movement::map_many;
use crate::public_service::{PublicService, shortfall};
use crate::rng::{Pcg32, RngPurpose, mix_words, rng};
use crate::service::Components;
use crate::units::{Money, Tick};
use crate::world::economy::TICKS_PER_HOUR;
use serde::{Deserialize, Serialize};

/// 移住を見る間隔（tick）。60 tick（ゲーム内 12 分）ごとである。
pub const MIGRATION_INTERVAL: u64 = 60;

/// 住みたい人がいるときに、1 回に外から来る世帯の数の下限。
pub const MIGRANTS_PER_INTERVAL: u64 = 4;

/// 1 回に来る世帯の数に、住宅の需要の何分の 1 を足すか。
pub const MIGRANTS_PER_DEMAND: u64 = 4;

/// 1 回に来る世帯の数に、空き家の何分の 1 を足すか。
pub const MIGRANTS_PER_VACANCY: u64 = 8;

/// 世帯の住民の幸福度の平均がこれより低いと、世帯は街を出ていくことがある。
/// 標準の税率（10%）で暮らす住民の幸福度の平均（65〜85 ほど）より十分低い値にしてあり、標準の街の住民はほとんど出ていかない。
/// 税率を上げて幸福度が下がるか、職を失って暮らし向きが下がると、下がったぶんに応じて出ていく世帯が増える。
pub const LEAVE_BELOW: u8 = 52;

/// 世帯の幸福度の平均が [`LEAVE_BELOW`] を 1 点下回るごとに、1 時間あたりに出ていく確率に足す値（‰）。
pub const LEAVE_PERMILLE_PER_POINT: u32 = 2;

/// 越してきた人の見込みの幸福度が [`LEAVE_BELOW`] をこの点数だけ上回れば、移住の数を減らさない。
/// 上回る点数がこれより少なければ、その割合まで減らす。
/// 標準の税率で、通勤が満点で、車を持てない世帯も騒音も汚染も公園もない街の見込み（86）では わずかに減り、
/// 公園を置くと減らなくなる。
pub const APPEAL_FULL_MARGIN: u64 = 36;

/// 家のない世帯が街を出ていくまでの時間（tick）。ゲーム内の 1 日である。
pub const HOMELESS_LEAVE_TICKS: u64 = TICKS_PER_DAY;

/// 職場の割り当てを見直す間隔（tick）。300 tick（ゲーム内 1 時間）ごとである。
pub const JOB_INTERVAL: u64 = 300;

/// 共同の駐車場の枠を決め直す、1 日の中の tick。職場の割り当て（[`JOB_INTERVAL`]）と移住
/// （[`MIGRATION_INTERVAL`]）のどちらの tick とも重ならない。
pub const SHARED_LOT_REVIEW_TICK: u64 = 3_630;

/// 職場の区画ごとの勤務の時間帯。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shift {
    /// 家を出る時刻の山の頂（1 日の中の tick）。
    pub leave_home: u64,
    /// 職場に着いてから帰りに出るまでの、残業を除いた長さ（tick）。
    pub length: u64,
}

impl Shift {
    /// 職場の区画 `zone` の勤務の時間帯。工場は早く始まって早く終わり、店は遅く始まって遅く終わる。
    /// 住宅は職場にならないが、オフィスと同じにしておく。
    pub const fn of(zone: ZoneKind) -> Shift {
        let (leave_home, length) = match zone {
            ZoneKind::Industrial => (7 * TICKS_PER_HOUR, 8 * TICKS_PER_HOUR),
            ZoneKind::Commercial => (9 * TICKS_PER_HOUR + TICKS_PER_HOUR / 2, 8 * TICKS_PER_HOUR),
            ZoneKind::Office | ZoneKind::Residential => {
                (8 * TICKS_PER_HOUR, 8 * TICKS_PER_HOUR + TICKS_PER_HOUR / 2)
            }
        };
        Shift { leave_home, length }
    }

    /// 住民 `id` が職場の区画 `zone` で働く時間帯。工場は昼夜を通して動き、住民の [`EVENING_SHIFT_PERCENT`]% は夕方から夜、
    /// [`NIGHT_SHIFT_PERCENT`]% は夜から朝に働く。どの組で働くかは種と住民の ID だけで決まり、状態には持たない。
    pub fn of_worker(zone: ZoneKind, seed: u64, id: CitizenId) -> Shift {
        let day = Shift::of(zone);
        if zone != ZoneKind::Industrial || daytime_only() {
            return day;
        }
        let words = [u64::from(id.index), u64::from(id.generation)];
        let roll = mix_words(seed, RngPurpose::WorkShift, &words) % 100;
        let leave_home = if roll < NIGHT_SHIFT_PERCENT {
            NIGHT_LEAVE_HOME
        } else if roll < NIGHT_SHIFT_PERCENT + EVENING_SHIFT_PERCENT {
            EVENING_LEAVE_HOME
        } else {
            day.leave_home
        };
        Shift { leave_home, ..day }
    }
}

/// 朝夕に車の集中する街や、人の多い街を作るための口。このクレートのテストと、`test-util` を付けた他のクレートのテストとベンチマークだけで使える。
#[cfg(any(test, feature = "test-util"))]
pub mod testing {
    use std::cell::Cell;

    thread_local! {
        /// 立てると、工場の住民もみな昼に働き、夜の外出も、仕事中の用も、休みも、物流のトラックもない。
        pub(crate) static DAYTIME_ONLY: Cell<bool> = const { Cell::new(false) };
        /// 立てると、空き家がすぐに埋まり、不満で街を出る世帯がなく、住宅の段階が幸福度を問わずに上がる。
        pub(crate) static ALWAYS_FULL: Cell<bool> = const { Cell::new(false) };
    }

    /// このスレッドで、夕方と夜の組、夜の外出、仕事中の用、休み、物流のトラックをなくすかを決める。街を作る前に呼ぶ。
    pub fn set_daytime_only(on: bool) {
        DAYTIME_ONLY.with(|d| d.set(on));
    }

    /// このスレッドで、空き家をすぐに埋め、不満で街を出る世帯をなくし、住宅の段階を幸福度を問わずに上げるかを決める。人の多い街を早く作るのに使う。
    pub fn set_always_full(on: bool) {
        ALWAYS_FULL.with(|d| d.set(on));
    }
}

/// 夕方と夜の組、夜の外出、仕事中の用、休み、物流のトラックをなくすか。テストで車の集中する街を作るのに使い、ふつうは偽である。
#[cfg(not(any(test, feature = "test-util")))]
pub(super) fn daytime_only() -> bool {
    false
}

#[cfg(any(test, feature = "test-util"))]
pub(super) fn daytime_only() -> bool {
    testing::DAYTIME_ONLY.with(std::cell::Cell::get)
}

/// 空き家をすぐに埋め、不満で街を出る世帯をなくし、住宅の段階を幸福度を問わずに上げるか。ベンチマークで人の多い街を早く作るのに使い、ふつうは偽である。
#[cfg(not(any(test, feature = "test-util")))]
pub(super) fn always_full() -> bool {
    false
}

#[cfg(any(test, feature = "test-util"))]
pub(super) fn always_full() -> bool {
    testing::ALWAYS_FULL.with(std::cell::Cell::get)
}

/// 工場の住民のうち、夕方から夜に働く割合（%）。
pub const EVENING_SHIFT_PERCENT: u64 = 20;

/// 工場の住民のうち、夜から朝に働く割合（%）。
pub const NIGHT_SHIFT_PERCENT: u64 = 20;

/// 夕方から夜に働く住民が家を出る時刻の山の頂（1 日の中の tick）。14 時半で、23 時ごろに帰りに出る。
pub const EVENING_LEAVE_HOME: u64 = 14 * TICKS_PER_HOUR + TICKS_PER_HOUR / 2;

/// 夜から朝に働く住民が家を出る時刻の山の頂（1 日の中の tick）。22 時で、翌朝の 6 時半ごろに帰りに出る。
pub const NIGHT_LEAVE_HOME: u64 = 22 * TICKS_PER_HOUR;

/// 家を出る時刻のばらつきの全幅（tick）。3 時間で、山の頂の前後 1 時間半に散らばる。
pub const DEPARTURE_SPREAD: u64 = 3 * TICKS_PER_HOUR;

/// 家を出る時刻のばらつきに足し合わせる一様乱数の数。3 つ足すと正規分布に近い釣鐘の形になる。
/// 頂を挟む 1 時間に出る人は全体の 3 分の 2 ほどで、渋滞の種になるピークは残る。
pub const DEPARTURE_DRAWS: u32 = 3;

/// 帰りに出る時刻に足す残業の幅（tick）。1 時間である。
pub const OVERTIME_SPREAD: u64 = TICKS_PER_HOUR;

/// 残業に足し合わせる一様乱数の数。2 つで三角の形になり、30 分ほどが最も多い。
pub const OVERTIME_DRAWS: u32 = 2;

/// 一様乱数を `draws` 個足して `0..spread` に散らした値。真ん中が最も多い山の形になる。
fn peaked(r: &mut Pcg32, spread: u64, draws: u32) -> u64 {
    let each = u32::try_from(spread / u64::from(draws)).expect("ばらつきの幅があふれた");
    (0..draws).map(|_| u64::from(r.below(each))).sum()
}

/// 勤務の時間帯 `shift` で、家を出る時刻（1 日の中の tick）。
fn leave_home_at(shift: Shift, r: &mut Pcg32) -> u64 {
    shift.leave_home - DEPARTURE_SPREAD / 2 + peaked(r, DEPARTURE_SPREAD, DEPARTURE_DRAWS)
}

/// 働く住民が休む周期（日）。
pub const WEEK_DAYS: u64 = 7;

/// 働く住民が [`WEEK_DAYS`] 日のうちに続けて休む日数。
pub const DAYS_OFF: u64 = 2;

/// 住民 `id` が、`at` のある日に仕事を休むか。どの日から休むかは種と住民の ID だけで決め、人ごとにずらす。
/// 街の全員がそろって休む日はない。
pub(super) fn day_off(seed: u64, id: CitizenId, at: Tick) -> bool {
    if daytime_only() {
        return false;
    }
    let words = [u64::from(id.index), u64::from(id.generation)];
    let shift = mix_words(seed, RngPurpose::DayOff, &words) % WEEK_DAYS;
    (at.0 / TICKS_PER_DAY + shift) % WEEK_DAYS < DAYS_OFF
}

/// `after` より後で、1 日の中の時刻が `at_in_day` になる最初の tick。
fn next_time_of_day(after: Tick, at_in_day: u64) -> Tick {
    let day_start = after.0 - after.0 % TICKS_PER_DAY;
    let t = day_start + at_in_day;
    Tick(if t > after.0 { t } else { t + TICKS_PER_DAY })
}

/// 転入のいまの様子。外から来る世帯の数は、移住の処理 1 回（[`MIGRATION_INTERVAL`] tick ごと）あたりである。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MigrationOutlook {
    /// いま移住の処理が走ったとして、外から来ようとする世帯の数。
    pub wanting_households: u64,
    /// 外の世界と道路でつながった住宅の空き戸数の合計。
    pub vacant_homes: u64,
    /// 家がなく、空き家を待っている世帯の数。
    pub homeless_households: u64,
    /// 家なしの世帯の住民の数。
    pub homeless_citizens: u64,
    /// 来ようとする世帯のうち、空き家が足りず入れない数。
    pub blocked_households: u64,
    /// 越してくる人の見込みの幸福度（[`World::newcomer_happiness`]）。
    pub newcomer_happiness: u8,
    /// 越してくる人が見込む世帯の蓄え（[`World::newcomer_savings`]）。
    pub newcomer_savings: Money,
    /// 越してくる人が見込む通勤の点数（[`World::newcomer_commute`]）。
    pub newcomer_commute: u8,
    /// 越してくる人が見込む駐車場の点数（[`World::newcomer_parking`]）。
    pub newcomer_parking: u8,
    /// 越してくる人が見込む環境の点数（[`World::newcomer_environment`]）。
    pub newcomer_environment: u8,
    /// 越してくる人が見込む、家賃で下がる暮らし向きの点（[`World::newcomer_rent`]）。
    pub newcomer_rent: u8,
    /// 越してくる人が見込む公共サービスの点数（[`World::newcomer_public`]）。
    pub newcomer_public: u8,
}

/// 始まりからの転入と転出の積み上げ。読み取り用で、状態ハッシュには入れない。
/// 日ごとの数は、2 つの時点の差で求める。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationTotals {
    /// 外から越してきた世帯の数。
    pub arrived_households: u64,
    /// 外から越してきた住民の数。
    pub arrived_citizens: u64,
    /// 幸福度が低くて街を出た世帯の数。
    pub left_unhappy_households: u64,
    /// 幸福度が低くて街を出た住民の数。
    pub left_unhappy_citizens: u64,
    /// 家のないまま長くたって街を出た世帯の数。
    pub left_homeless_households: u64,
    /// 家のないまま長くたって街を出た住民の数。
    pub left_homeless_citizens: u64,
    /// 街で生まれた住民の数。
    pub born: u64,
    /// 亡くなった住民の数。
    pub died: u64,
    /// 大人になった子どもが家を出て作った世帯の数。
    pub formed_households: u64,
    /// 大人がみな亡くなって、なくなった世帯の数。
    pub ended_households: u64,
    /// 大人がみな亡くなって街を出た子どもの数。
    pub left_orphans: u64,
}

/// 1 回の移住の処理で、集合住宅から一軒家へ移る、子どものいる世帯の数の上限。
const FAMILY_MOVES: usize = 8;

/// 移り住める空き家。空きの 1 戸ごとに建物の ID を持ち、ID の順に並ぶ。
#[derive(Default)]
pub(super) struct FreeHomes {
    low: VecDeque<BuildingId>,
    high: VecDeque<BuildingId>,
    /// 低密度の住宅のうち、蓄えのない世帯に、家賃が集合住宅の手狭さ以上に重いもの。
    dear: VecDeque<BuildingId>,
}

impl FreeHomes {
    fn count(&self) -> u64 {
        (self.low.len() + self.high.len() + self.dear.len()) as u64
    }

    /// 次に移り住む家。子どものいる世帯（`family`）は低密度の住宅から、ほかの世帯は集合住宅から選び、
    /// なければもう一方にする。家賃の重い一軒家は、どちらの世帯も最後に選ぶ。
    pub(super) fn take(&mut self, family: bool) -> Option<BuildingId> {
        let (first, second) = if family {
            (&mut self.low, &mut self.high)
        } else {
            (&mut self.high, &mut self.low)
        };
        first
            .pop_front()
            .or_else(|| second.pop_front())
            .or_else(|| self.dear.pop_front())
    }
}

impl World {
    /// 始まりからの転入と転出の積み上げ。
    pub fn migration_totals(&self) -> MigrationTotals {
        self.migration_totals
    }

    /// 需要の式に使う、街の人口と働き口の数。
    ///
    /// 住める世帯の数は、家のある世帯の数に、移り住める空き家（[`World::vacant_homes`]）の数を足したものとする。
    /// 外の世界とつながらない家の空きを数えると、埋まらない空き家のせいで
    /// 住宅の需要が負のまま動かなくなるためである。
    pub fn city_stats(&self) -> CityStats {
        let p = &self.population;
        let cap = self.buildings.capacity();
        let is_low = |b: BuildingId| {
            let b = self.buildings.get(b);
            b.is_some_and(|b| b.zone.density() == Density::Low)
        };
        let [households, families, low_households] = p.sum_households(|h| {
            let home = p.home(h).flatten();
            match home.filter(|b| self.buildings.get(*b).is_some()) {
                Some(b) => [
                    1,
                    u64::from(happiness::has_children(p, h)),
                    u64::from(is_low(b)),
                ],
                None => [0; 3],
            }
        });
        let empty = self.vacant_homes();
        let vacant: u64 = empty.iter().map(|(_, n)| n).sum();
        let low_vacant: u64 = empty
            .iter()
            .filter(|(b, _)| is_low(*b))
            .map(|(_, n)| n)
            .sum();
        let mut s = CityStats {
            citizens: p.citizen_count() as u64,
            households,
            families,
            homes: households + vacant,
            low_homes: low_households + low_vacant,
            workplaces: cap.workplaces,
            job_slots: self.buildings.job_slots(self.tax_permille),
            tax_permille: self.tax_permille,
            ..CityStats::default()
        };
        for zone in ZoneKind::ALL {
            let built = match zone {
                ZoneKind::Residential => cap.households > 0,
                _ => cap.workplaces[zone.index()] > 0,
            };
            s.zoned[zone.index()] = built || self.lots.has_zone(zone);
        }
        let education = PublicService::Education.index();
        let [working_age, happy_sum, housed, unschooled, filled @ ..] = p.sum_citizens(|_, row| {
            let mut n = [0; 4 + ZoneKind::ALL.len()];
            n[0] = u64::from(WORKING_AGES.contains(&row.age));
            let home = p.home(row.household).flatten();
            if let Some(b) = home.and_then(|b| self.buildings.get(b)) {
                n[1] = u64::from(happiness::total(row.happiness));
                n[2] = 1;
                n[3] = shortfall(self.public.need[education], b.public[education]);
            }
            if let Some(b) = row.workplace.and_then(|w| self.buildings.get(w)) {
                n[4 + b.zone.kind().index()] = 1;
            }
            n
        });
        s.working_age = working_age;
        s.employed = filled.iter().sum();
        s.filled = filled;
        s.happiness = match housed {
            0 => happiness::total(HappinessParts::NEUTRAL),
            n => (happy_sum / n) as u8,
        };
        s.schooled = 100 - unschooled.checked_div(housed).unwrap_or(0) as u8;
        s
    }

    /// 家のある住民の幸福度の平均と、通勤・生活サービス・駐車場・暮らし向き・環境・公共サービスの点数の平均。端数は切り捨てる。
    /// 幸福度は [`CityStats::happiness`] と同じく、住民ごとに [`happiness::total`] を出してから平均する。
    /// 家のある住民がいなければ中立の値である。画面に出すだけで、状態には混ぜない。
    pub fn happiness_summary(&self) -> (u8, HappinessParts) {
        let p = &self.population;
        let (mut sum, mut total, mut housed) = ([0_u64; 6], 0_u64, 0_u64);
        for id in p.citizen_ids() {
            let row = p.citizen(id).expect("いる住民の行がない");
            let home = p.home(row.household).flatten();
            if home.is_some_and(|b| self.buildings.get(b).is_some()) {
                let h = row.happiness;
                sum[0] += u64::from(h.commute);
                sum[1] += u64::from(h.services);
                sum[2] += u64::from(h.parking);
                sum[3] += u64::from(h.wealth);
                sum[4] += u64::from(h.environment);
                sum[5] += u64::from(h.public);
                total += u64::from(happiness::total(h));
                housed += 1;
            }
        }
        if housed == 0 {
            return (
                happiness::total(HappinessParts::NEUTRAL),
                HappinessParts::NEUTRAL,
            );
        }
        let avg = |v: u64| (v / housed) as u8;
        (
            avg(total),
            HappinessParts {
                commute: avg(sum[0]),
                services: avg(sum[1]),
                parking: avg(sum[2]),
                wealth: avg(sum[3]),
                environment: avg(sum[4]),
                public: avg(sum[5]),
            },
        )
    }

    /// 越してくる人が見込む通勤の点数。家と職のある住民の通勤の点数（[`happiness::commute_score`]）を平均して端数を
    /// 切り捨てる。[`Self::newcomer_parking`] と同じく、いまの状態から求める。そうした住民がいなければ満点にする。
    pub fn newcomer_commute(&self) -> u8 {
        let p = &self.population;
        let [sum, commuters] = p.sum_citizens(|_, row| {
            let home = p.home(row.household).flatten();
            let home = home.and_then(|b| self.buildings.get(b));
            let work = row.workplace.and_then(|b| self.buildings.get(b));
            home.zip(work).map_or([0; 2], |(home, work)| {
                let seconds = happiness::commute_time(row, home, work);
                [u64::from(happiness::commute_score(seconds)), 1]
            })
        });
        match commuters {
            0 => HAPPINESS_MAX,
            n => (sum / n) as u8,
        }
    }

    /// 越してくる人が見込む駐車場の点数。街の住宅に住む世帯の駐車場の点数（[`happiness::household_parking`]）を、
    /// 世帯ごとに平均して端数を切り捨てる。自宅の枠がある、共同の駐車場を借りている、車を持てない、の分かれ方が
    /// そのまま出る。点数は組ごとの更新で書いた値ではなく、いまの状態から求める。越してきたばかりの世帯は、まだ
    /// 書かれていないためである。家のある世帯がいなければ満点にする。
    pub fn newcomer_parking(&self) -> u8 {
        let p = &self.population;
        let ctx = happiness::CitizenContext {
            seed: self.seed,
            tick: self.tick,
            population: p,
            buildings: &self.buildings,
            tax_permille: self.tax_permille,
            car_places: &self.car_places,
            facilities: &self.facilities,
            lot_fees: &self.lot_fees,
            environment: &self.environment,
            public_need: self.public.need,
            policies: self.policies,
        };
        let [sum, housed] = p.sum_households(|h| {
            let home = p.home(h).flatten().and_then(|b| self.buildings.get(b));
            home.map_or([0; 2], |home| {
                [u64::from(happiness::household_parking(&ctx, h, home)), 1]
            })
        });
        match housed {
            0 => HAPPINESS_MAX,
            n => (sum / n) as u8,
        }
    }

    /// 越してくる人が見込む環境の点数。家のある世帯の、家の環境の点数を平均して端数を切り捨てる。
    /// 家のある世帯がいなければ、何もない所の点数にする。
    pub fn newcomer_environment(&self) -> u8 {
        let p = &self.population;
        let [sum, housed] = p.sum_households(|h| {
            let home = p.home(h).flatten().and_then(|b| self.buildings.get(b));
            home.map_or([0; 2], |home| {
                [u64::from(self.environment.at(home.front).score()), 1]
            })
        });
        match housed {
            0 => crate::environment::CLEAN_SCORE,
            n => (sum / n) as u8,
        }
    }

    /// 越してくる人が見込む、家賃で下がる暮らし向きの点。家のある世帯の分（[`happiness::rent_penalty`]）を平均して
    /// 端数を切り捨てる。家のある世帯がいなければ 0 にする。
    pub fn newcomer_rent(&self) -> u8 {
        let p = &self.population;
        let [sum, housed] = p.sum_households(|h| {
            let home = p.home(h).flatten().and_then(|b| self.buildings.get(b));
            home.map_or([0; 2], |home| {
                let savings = p.household_money(h).unwrap_or(Money::ZERO);
                let at = self.environment.at(home.front);
                [
                    u64::from(
                        self.policies
                            .housing_loss(happiness::rent_penalty(home.zone, at, savings)),
                    ),
                    1,
                ]
            })
        });
        sum.checked_div(housed).map_or(0, |v| v as u8)
    }

    /// 越してくる人の見込みの幸福度（[`happiness::newcomer_happiness`]）。住宅の税率と
    /// [`Self::newcomer_savings`]、[`Self::newcomer_commute`]、[`Self::newcomer_parking`]、[`Self::newcomer_environment`]、
    /// [`Self::newcomer_public`]、[`Self::newcomer_rent`] で決まる。
    pub fn newcomer_happiness(&self) -> u8 {
        let tax = self.tax_permille[ZoneKind::Residential.index()];
        happiness::newcomer_happiness(
            tax,
            self.newcomer_savings(),
            self.newcomer_commute(),
            self.newcomer_parking(),
            self.newcomer_environment(),
            self.newcomer_public(),
            self.newcomer_rent(),
        )
    }

    /// いま職場にいる住民の数。移動している住民と、店や用事先にいる住民は数えない。
    pub fn citizens_at_work(&self) -> usize {
        let p = &self.population;
        p.citizen_ids()
            .filter(|id| {
                p.citizen(*id).is_some_and(|r| {
                    let here = self.errands.here(*id).is_none()
                        && match r.schedule.next {
                            Activity::Home | Activity::Resume => true,
                            Activity::Out => !self.errands.leaves_home(*id),
                            Activity::Work => false,
                        };
                    r.workplace.is_some() && here && r.trip.is_none()
                })
            })
            .count()
    }

    /// 1 tick ぶんの住民の処理。`step` から呼ぶ。
    pub(super) fn update_people(&mut self) {
        self.run_departures();
        self.plan_daytime_errands();
        let tick = self.tick.0;
        if tick.is_multiple_of(MIGRATION_INTERVAL) {
            self.migrate();
            self.assign_car_places();
        }
        if tick.is_multiple_of(JOB_INTERVAL) {
            self.update_jobs();
            self.drop_stale_errands();
        }
        if tick.is_multiple_of(TICKS_PER_HOUR) {
            // 出ていくかは蓄えにもよるので、先に動かす。
            self.update_savings();
            self.emigrate();
            self.update_lives();
        }
        if tick % TICKS_PER_DAY == SHARED_LOT_REVIEW_TICK {
            self.review_shared_lots();
        }
    }

    /// 家のある世帯のうち、住民の幸福度の平均が [`LEAVE_BELOW`] より低い世帯を、下回った点数に比例する確率で
    /// 街から出す。1 時間ごとに呼ばれる。職場の割り当てや移住の直後でも正しく判定できるよう、点数は
    /// 組ごとの更新で書いた値ではなく、いまの状態から求め直す。
    fn emigrate(&mut self) {
        if always_full() {
            return;
        }
        let p = &self.population;
        let ctx = happiness::CitizenContext {
            seed: self.seed,
            tick: self.tick,
            population: p,
            buildings: &self.buildings,
            tax_permille: self.tax_permille,
            car_places: &self.car_places,
            facilities: &self.facilities,
            lot_fees: &self.lot_fees,
            environment: &self.environment,
            public_need: self.public.need,
            policies: self.policies,
        };
        let leaves = |h: &HouseholdId| {
            let members = p.members(*h).expect("世帯がない");
            let n = members.len() as u64;
            if n == 0 {
                return false;
            }
            let sum: u64 = members
                .iter()
                .map(|id| {
                    let row = p.citizen(*id).expect("住民がない");
                    u64::from(happiness::total(happiness::parts_of(&ctx, &row)))
                })
                .sum();
            let below = (u64::from(LEAVE_BELOW) * n).saturating_sub(sum).div_ceil(n);
            let permille = (below * u64::from(LEAVE_PERMILLE_PER_POINT)).min(1_000) as u32;
            permille > 0
                && rng(
                    self.seed,
                    RngPurpose::Emigration,
                    u64::from(h.index),
                    self.tick,
                )
                .chance(permille, 1_000)
        };
        let housed: Vec<HouseholdId> = p
            .household_ids()
            .filter(|h| p.home(*h).flatten().is_some())
            .collect();
        let leaving: Vec<HouseholdId> = map_many(&housed, leaves)
            .into_iter()
            .zip(housed)
            .filter_map(|(leaves, h)| leaves.then_some(h))
            .collect();
        let left = !leaving.is_empty();
        for h in leaving {
            let members = self.population.members(h).map_or(0, |m| m.len() as u64);
            self.migration_totals.left_unhappy_households += 1;
            self.migration_totals.left_unhappy_citizens += members;
            self.remove_household(h);
        }
        // 出ていった世帯の枠が空いたので、枠のない世帯に配る。
        if left {
            self.assign_car_places();
        }
    }

    fn schedule_rng(&self, id: CitizenId) -> Pcg32 {
        rng(
            self.seed,
            RngPurpose::DailySchedule,
            u64::from(id.index),
            self.tick,
        )
    }

    /// 住民 `id` が職場 `workplace` で働く時間帯。職場の建物が見つからなければオフィスと同じにする。
    fn shift_at(&self, id: CitizenId, workplace: BuildingId) -> Shift {
        let zone = self.buildings.get(workplace).map(|b| b.zone.kind());
        Shift::of_worker(zone.unwrap_or(ZoneKind::Office), self.seed, id)
    }

    /// 職場 `workplace` で働く住民 `id` が、いまより後で次に家を出る tick。休みの日は飛ばす。
    pub(super) fn next_leave_home(&self, id: CitizenId, workplace: BuildingId) -> Tick {
        let at = leave_home_at(self.shift_at(id, workplace), &mut self.schedule_rng(id));
        let mut leave = next_time_of_day(self.tick, at);
        while day_off(self.seed, id, leave) {
            leave += TICKS_PER_DAY;
        }
        leave
    }

    /// 出発の時刻が来た住民の移動を始める。移動を作れなかった住民は、その場で居場所を切り替える。
    fn run_departures(&mut self) {
        let due = self.population.pop_departures(self.tick);
        let stuck = self.start_commutes(due);
        self.switch_places(stuck);
    }

    /// 行き先に着いた住民の居場所を切り替え、次の出発を積む。
    pub(super) fn switch_places(&mut self, ids: Vec<CitizenId>) {
        for id in ids {
            let row = self.population.citizen(id).expect("出発する住民がいない");
            let schedule = match (row.schedule.next, row.workplace) {
                // 職場に着いた。勤務の長さと残業のぶん働いてから家へ向かう。
                (Activity::Work, Some(w)) => {
                    let overtime =
                        peaked(&mut self.schedule_rng(id), OVERTIME_SPREAD, OVERTIME_DRAWS);
                    let at = self
                        .tick
                        .0
                        .checked_add(self.shift_at(id, w).length + overtime)
                        .expect("tick があふれた");
                    ScheduleState {
                        next: Activity::Home,
                        depart_at: Some(Tick(at)),
                    }
                }
                // 外回りや昼食から職場に戻った。勤めの終わりに家へ向かう。
                (Activity::Resume, Some(_)) => ScheduleState {
                    next: Activity::Home,
                    depart_at: Some(
                        self.errands
                            .work_until(id)
                            .unwrap_or(self.tick)
                            .max(self.tick + 1),
                    ),
                },
                // 家に着いた。職場があれば次の勤めに向かう。
                (_, Some(w)) => ScheduleState {
                    next: Activity::Work,
                    depart_at: Some(self.next_leave_home(id, w)),
                },
                (_, None) => ScheduleState::default(),
            };
            let schedule = self.plan_errand(id, &row, schedule);
            self.population.set_schedule(id, schedule);
        }
    }

    /// 道路で「外の世界」とつながった住宅のうち、空きのあるものと空きの数。建物の ID の順に並ぶ。
    /// 手本のゲームにならい、電気や水道が届いていない家にも移り住む。届かないぶんは生活サービスの点数が下がる。
    pub(super) fn vacant_homes(&self) -> Vec<(BuildingId, u64)> {
        let mut comps = Components::of(&self.network);
        let outside: Vec<usize> = self
            .network
            .nodes()
            .filter(|(_, n)| n.outside)
            .map(|(id, _)| comps.find(id.index as usize))
            .collect();
        let occupied = self.population.households_by_building(&self.buildings);
        self.buildings
            .iter()
            .filter(|(_, b)| b.zone.kind() == ZoneKind::Residential)
            .filter(|(_, b)| {
                comps
                    .of_link(&self.network, b.entrance)
                    .is_some_and(|c| outside.contains(&c))
            })
            .filter_map(|(id, b)| {
                let free = b.households().saturating_sub(occupied.get(id));
                (free > 0).then_some((id, free))
            })
            .collect()
    }

    /// 移り住める空き家を、密度で分けたもの。
    pub(super) fn free_homes(&self) -> FreeHomes {
        let mut out = FreeHomes::default();
        for (id, free) in self.vacant_homes() {
            let b = self.buildings.get(id).expect("空き家の建物がない");
            let rent = happiness::rent_penalty(b.zone, self.environment.at(b.front), Money::ZERO);
            let list = match b.zone.density() {
                Density::High => &mut out.high,
                Density::Low if rent >= happiness::CRAMPED_PENALTY => &mut out.dear,
                Density::Low => &mut out.low,
            };
            list.extend((0..free).map(|_| id));
        }
        out
    }

    /// 消えた建物に住む世帯を家なしにし、そこで働く住民の職場を外す。
    pub(super) fn vacate(&mut self, removed: &[BuildingId]) {
        if removed.is_empty() {
            return;
        }
        let removed: BTreeSet<BuildingId> = removed.iter().copied().collect();
        let gone = |b: Option<BuildingId>| b.is_some_and(|b| removed.contains(&b));
        let lost: Vec<HouseholdId> = self
            .population
            .household_ids()
            .filter(|h| gone(self.population.home(*h).flatten()))
            .collect();
        for h in lost {
            self.population.set_home(h, None, self.tick);
            let members = self.population.members(h).expect("世帯がない").to_vec();
            for id in members {
                self.set_workplace(id, None);
                self.population.set_schedule(id, ScheduleState::default());
            }
        }
        let jobless: Vec<CitizenId> = self
            .population
            .citizen_ids()
            .filter(|id| gone(self.population.citizen(*id).and_then(|r| r.workplace)))
            .collect();
        for id in jobless {
            self.set_workplace(id, None);
            self.population.set_schedule(id, ScheduleState::default());
        }
        self.assign_car_places();
    }

    /// 家のないまま長くたった世帯を街から出し、空き家に、家なしの世帯と外から来た世帯を入れる。
    fn migrate(&mut self) {
        let homeless: Vec<HouseholdId> = self
            .population
            .household_ids()
            .filter(|h| self.population.home(*h) == Some(None))
            .collect();
        let mut staying = Vec::new();
        for h in homeless {
            match self.population.homeless_since(h).flatten() {
                Some(since) if self.tick.since(since) >= HOMELESS_LEAVE_TICKS => {
                    let members = self.population.members(h).map_or(0, |m| m.len() as u64);
                    self.migration_totals.left_homeless_households += 1;
                    self.migration_totals.left_homeless_citizens += members;
                    self.remove_household(h);
                }
                _ => {
                    self.population.set_home(h, None, self.tick);
                    staying.push(h);
                }
            }
        }
        let mut homes = self.free_homes();
        let free = homes.count();
        // 外から来る数は、家を待っていた世帯を入れる前に求める。入れた直後の世帯はまだ車を置く枠を配られておらず、
        // 見込みの駐車場の点（`newcomer_parking`）に車を持てない世帯として入ってしまうためである。
        // observe の転入の様子（`migration_outlook`）とも、同じ状態から求めることになる。
        let count = self.arrivals_per_interval(free);
        for h in staying {
            let family = happiness::has_children(&self.population, h);
            let Some(home) = homes.take(family) else {
                return;
            };
            self.population.set_home(h, Some(home), self.tick);
        }
        for k in 0..count {
            let mut r = rng(self.seed, RngPurpose::Migration, k, self.tick);
            let (money, ages) = draw_household(&mut r, MAX_HOUSEHOLD_SIZE);
            let ages = super::life::draw_movers(&mut r, ages);
            let family = ages.iter().any(|a| a < WORKING_AGES.start());
            let Some(home) = homes.take(family) else {
                return;
            };
            let h = self.population.add_household(money);
            self.population.set_home(h, Some(home), self.tick);
            self.migration_totals.arrived_households += 1;
            for age in ages {
                self.population
                    .add_citizen(h, age)
                    .expect("足したばかりの世帯がない");
                self.migration_totals.arrived_citizens += 1;
            }
        }
        self.move_families(homes);
    }

    /// 集合住宅に住む、子どものいる世帯の一部を、残った低密度の空き家 `homes` へ引っ越させる。
    ///
    /// みなが家にいる世帯だけが、電気と水道の届いている家へ移る。職場は変えず、次に仕事へ出る時刻もそのままにする。
    /// 車を置く枠は車ごと手放し、このあとの枠の配り直しで、新しい家か、そのそばの共同の駐車場に置き直す。
    /// 1 回に移るのは [`FAMILY_MOVES`] 世帯までにし、見る世帯の始まりは毎回変える。
    fn move_families(&mut self, mut homes: FreeHomes) {
        homes.low.retain(|b| {
            let home = self.buildings.get(*b);
            home.is_some_and(|b| b.supply.power && b.supply.water)
        });
        if homes.low.is_empty() {
            return;
        }
        let all: Vec<HouseholdId> = self.population.household_ids().collect();
        let n = u32::try_from(all.len()).expect("世帯の数があふれた");
        if n == 0 {
            return;
        }
        let mut r = rng(self.seed, RngPurpose::Migration, u64::MAX, self.tick);
        let first = usize::try_from(r.below(n)).expect("世帯の数があふれた");
        let wants = |h: &HouseholdId| {
            let home = self.population.home(*h).flatten();
            let home = home.and_then(|b| self.buildings.get(b));
            home.is_some_and(|b| happiness::cramped(&self.population, *h, b))
                && self
                    .population
                    .members(*h)
                    .unwrap_or_default()
                    .iter()
                    .all(|m| self.citizen_place(*m) == Some(CitizenPlace::Home))
        };
        let (before, after) = all.split_at(first);
        let movers: Vec<HouseholdId> = after
            .iter()
            .chain(before)
            .copied()
            .filter(wants)
            .take(FAMILY_MOVES.min(homes.low.len()))
            .collect();
        for h in movers {
            let home = homes.take(true).expect("空き家を数え間違えた");
            self.trips.forget_car(h);
            self.car_places.remove(h);
            self.population.set_home(h, Some(home), self.tick);
        }
    }

    /// 空き家が合わせて `free` 戸のとき、1 回の移住の処理で外から来る世帯の数。
    fn arrivals_per_interval(&self, free: u64) -> u64 {
        if always_full() {
            return free;
        }
        // 住宅の需要の式から空き家の項を除いた、住みたい人がいるかどうか。
        let s = self.city_stats();
        let want: i64 = demand_factors(&s)
            .residential
            .iter()
            .filter(|f| f.kind != DemandFactorKind::VacantHomes)
            .map(|f| f.value)
            .sum();
        if want <= 0 {
            return 0;
        }
        let pull = u64::try_from(want).expect("正の需要") / MIGRANTS_PER_DEMAND;
        let count = MIGRANTS_PER_INTERVAL + pull + free / MIGRANTS_PER_VACANCY;
        // 越してきた人の見込みの幸福度が、出ていく境目に近いほど来る数を減らす。
        let margin = u64::from(self.newcomer_happiness().saturating_sub(LEAVE_BELOW));
        count * margin.min(APPEAL_FULL_MARGIN) / APPEAL_FULL_MARGIN
    }

    /// 転入のいまの様子。状態は変えない。
    pub fn migration_outlook(&self) -> MigrationOutlook {
        let p = &self.population;
        let vacant_homes: u64 = self.vacant_homes().iter().map(|(_, n)| n).sum();
        let homeless: Vec<HouseholdId> = p
            .household_ids()
            .filter(|h| p.home(*h) == Some(None))
            .collect();
        let homeless_citizens = homeless
            .iter()
            .map(|h| p.members(*h).map_or(0, |m| m.len() as u64))
            .sum();
        let homeless_households = homeless.len() as u64;
        let wanting = self.arrivals_per_interval(vacant_homes);
        // 家なしの世帯が先に空き家に入るので、外から来る世帯が入れるのは、その残りである。
        let room = vacant_homes.saturating_sub(homeless_households);
        MigrationOutlook {
            wanting_households: wanting,
            vacant_homes,
            homeless_households,
            homeless_citizens,
            blocked_households: wanting.saturating_sub(room),
            newcomer_happiness: self.newcomer_happiness(),
            newcomer_savings: self.newcomer_savings(),
            newcomer_commute: self.newcomer_commute(),
            newcomer_parking: self.newcomer_parking(),
            newcomer_environment: self.newcomer_environment(),
            newcomer_rent: self.newcomer_rent(),
            newcomer_public: self.newcomer_public(),
        }
    }

    /// 住民 `id` の職場を `workplace` にする。職場が変わるかなくなったら、その住民が家でない所に停めた
    /// 世帯の車を、どこにもないものに戻す。前の職場に停めたまま、誰も乗らずに残らないようにするためである。
    pub(super) fn set_workplace(&mut self, id: CitizenId, workplace: Option<BuildingId>) {
        let Some(row) = self.population.citizen(id) else {
            return;
        };
        if row.workplace != workplace {
            let own = self.own_lot(row.household);
            self.trips.return_car(row.household, id, own);
        }
        self.population.set_workplace(id, workplace);
    }

    /// 職場を割り当て直し、職場の変わった住民の予定を立て直す。
    fn update_jobs(&mut self) {
        for (id, workplace) in assign_jobs(
            &self.population,
            &self.buildings,
            self.tax_permille,
            self.seed,
            self.tick,
        ) {
            let before = self
                .population
                .citizen(id)
                .map(|r| (r.workplace, r.schedule));
            self.set_workplace(id, workplace);
            let schedule = match workplace {
                Some(w) => {
                    // 勤め先を乗り換えた住民が、今日まだ来ていない出発の時刻を持っているとき。
                    // 勤務帯が同じなら、その時刻をそのまま残す。違うなら新しい勤務帯で引き直すが、
                    // 引き直した時刻が翌日になるなら、元の時刻を残す。そうしないと、その日の出勤を飛ばしてしまう。
                    // ただし、夕方や夜の組から昼の勤めへ移るように時間帯が大きくずれるなら、引き直した時刻にする。
                    // 元の時刻のまま夜に出ると、一晩働いて帰ったすぐあとに、また朝の出勤が来るためである。
                    let (old, kept) = match before {
                        Some((Some(old), s)) if s.next == Activity::Work => {
                            (Some(old), s.depart_at.filter(|t| *t > self.tick))
                        }
                        _ => (None, None),
                    };
                    let today = |t: Tick| t.0 / TICKS_PER_DAY == self.tick.0 / TICKS_PER_DAY;
                    let depart_at = match (old, kept) {
                        (Some(old), Some(t)) if self.shift_at(id, old) == self.shift_at(id, w) => t,
                        (Some(old), Some(t)) => {
                            let redrawn = self.next_leave_home(id, w);
                            let gap = self
                                .shift_at(id, old)
                                .leave_home
                                .abs_diff(self.shift_at(id, w).leave_home);
                            if today(t) && !today(redrawn) && gap <= DEPARTURE_SPREAD {
                                t
                            } else {
                                redrawn
                            }
                        }
                        _ => self.next_leave_home(id, w),
                    };
                    ScheduleState {
                        next: Activity::Work,
                        depart_at: Some(depart_at),
                    }
                }
                None => ScheduleState::default(),
            };
            self.population.set_schedule(id, schedule);
        }
    }

    /// 建物ごとの、住む世帯か働く住民の数。段階を上げるかの判定に使う。
    pub(super) fn occupants(&self) -> BuildingCounts<'_> {
        let p = &self.population;
        p.workers_by_building(&self.buildings)
            .plus(p.households_by_building(&self.buildings))
    }

    /// 建物ごとの、住む人の幸福度の平均。端数は切り捨てる。住む人のいない建物と、
    /// `wanted` が偽の建物は `None` である。
    pub fn happiness_by_home(&self, wanted: impl Fn(BuildingId) -> bool) -> Vec<Option<u8>> {
        let mut sums: Vec<(u64, u64)> = Vec::new();
        let p = &self.population;
        for h in p.household_ids() {
            let Some(home) = p.home(h).flatten().filter(|b| wanted(*b)) else {
                continue;
            };
            if sums.len() <= home.slot() {
                sums.resize(home.slot() + 1, (0, 0));
            }
            for id in p.members(h).unwrap_or_default() {
                let parts = p.happiness(*id).expect("いる住民の行がない");
                let (sum, n) = &mut sums[home.slot()];
                *sum += u64::from(happiness::total(parts));
                *n += 1;
            }
        }
        sums.into_iter()
            .map(|(sum, n)| (n > 0).then(|| (sum / n) as u8))
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::building::demand;
    use crate::command::{Command, RoadKind, ServiceKind, Zone};
    use crate::movement::HouseholdCar;
    use crate::tile::{TilePos, TileRect};
    use crate::world::ApplyOutcome;
    use std::collections::BTreeMap;

    fn apply(w: &mut World, c: Command) {
        assert_eq!(w.apply(&c), ApplyOutcome::Applied, "{c:?}");
    }

    fn road(w: &mut World, a: (i64, i64), b: (i64, i64)) {
        apply(
            w,
            Command::BuildRoad {
                from: TilePos::new(a.0, a.1),
                to: TilePos::new(b.0, b.1),
                kind: RoadKind::Small,
            },
        );
    }

    /// 2 本の通り（y = 10、40）に区画を塗り、y = -40 の通りに発電所と浄水場を並べ、外の世界とつないだ街。
    /// 区画の種類は、4 つの帯を `zones` の順に繰り返して塗る。
    pub(crate) fn city(zones: &[ZoneKind]) -> World {
        city_with(zones, true)
    }

    /// [`city`] と同じ街で、`services` が偽なら発電所と浄水場を置かない。
    fn city_with(zones: &[ZoneKind], services: bool) -> World {
        let mut w = World::new_with_money(3, crate::units::Money(100_000_000));
        for y in [-40, 10, 40] {
            road(&mut w, (-60, y), (20, y));
        }
        road(&mut w, (-60, -40), (-60, 10));
        road(&mut w, (-60, 10), (-60, 40));
        let inner = crate::world::highway_line(w.seed()).start;
        let corner = TilePos::new(inner.x, 10);
        if corner != inner {
            road(&mut w, (inner.x, inner.y), (corner.x, corner.y));
        }
        if !(-60..=20).contains(&corner.x) {
            road(&mut w, (corner.x, 10), (corner.x.clamp(-60, 20), 10));
        }
        for i in (0..10).filter(|_| services) {
            let plant = Command::PlaceBuilding {
                kind: ServiceKind::PowerPlant,
                at: TilePos::new(-56 + 4 * i, -41),
                rotation: 2,
            };
            apply(&mut w, plant);
        }
        for i in (0..14).filter(|_| services) {
            let pump = Command::PlaceBuilding {
                kind: ServiceKind::WaterPump,
                at: TilePos::new(-55 + 2 * i, -39),
                rotation: 0,
            };
            apply(&mut w, pump);
        }
        let bands = [(4, 9), (11, 16), (34, 39), (41, 46)];
        for (i, (y0, y1)) in bands.into_iter().enumerate() {
            let area = TileRect::from_corners(TilePos::new(-59, y0), TilePos::new(19, y1));
            let zone = Some(zones[i % zones.len()]);
            apply(
                &mut w,
                Command::PaintZone {
                    area,
                    zone: zone.map(Zone::from),
                },
            );
        }
        w
    }

    pub(crate) fn run_days(w: &mut World, days: u64) {
        for _ in 0..days * TICKS_PER_DAY {
            w.step();
        }
    }

    /// 子どものいる世帯は低密度の住宅から、ほかの世帯は集合住宅から家を選び、なければもう一方に入る。
    /// 家賃の重い一軒家は最後になる。
    #[test]
    fn families_take_houses_first() {
        let mut w = city(&[ZoneKind::Residential]);
        run_days(&mut w, 1);
        let ids: Vec<BuildingId> = w.buildings.iter().map(|(id, _)| id).take(3).collect();
        let [a, b, c] = ids.try_into().unwrap();
        let homes = || FreeHomes {
            low: [a].into(),
            high: [b].into(),
            dear: [c].into(),
        };
        let take = |family: bool| {
            let mut h = homes();
            [(); 4].map(|()| h.take(family))
        };
        assert_eq!(take(true), [Some(a), Some(b), Some(c), None]);
        assert_eq!(take(false), [Some(b), Some(a), Some(c), None]);
        assert_eq!(homes().count(), 3);
    }

    /// 集合住宅だけの街に低密度の住宅が建つと、子どものいる世帯だけがそこへ引っ越し、街の参照は食い違わない。
    #[test]
    fn families_move_from_flats_to_houses() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 3);
        road(&mut w, (-60, 40), (-60, 70));
        road(&mut w, (-60, 70), (20, 70));
        for (y0, y1) in [(64, 69), (71, 76)] {
            let area = TileRect::from_corners(TilePos::new(-59, y0), TilePos::new(19, y1));
            let zone = Some(Zone::ResidentialLow);
            apply(&mut w, Command::PaintZone { area, zone });
        }
        let density = |w: &World, h: HouseholdId| {
            let home = w.population.home(h).flatten()?;
            Some(w.buildings.get(home)?.zone.density())
        };
        let (mut moved, mut cars) = (0, 0);
        for _ in 0..2 * TICKS_PER_DAY {
            let flats: Vec<HouseholdId> = if (w.tick.0 + 1).is_multiple_of(MIGRATION_INTERVAL)
                || w.tick.0.is_multiple_of(MIGRATION_INTERVAL)
            {
                let all = w.population.household_ids();
                all.filter(|h| density(&w, *h) == Some(Density::High))
                    .collect()
            } else {
                Vec::new()
            };
            w.step();
            let mut now = 0;
            for h in flats {
                if density(&w, h) == Some(Density::Low) {
                    let home = w.population.home(h).flatten().unwrap();
                    let supply = w.buildings.get(home).unwrap().supply;
                    assert!(supply.power && supply.water);
                    // 車は前の家に残らず、新しい家の枠にある。
                    if let Some(HouseholdCar::Parked { lot, .. }) = w.trips.household_car(h) {
                        assert_eq!(Some(lot), w.own_lot(h));
                        cars += 1;
                    }
                    assert!(happiness::has_children(&w.population, h));
                    now += 1;
                }
            }
            assert!(now <= FAMILY_MOVES);
            if now > 0 {
                w.check_refs().unwrap();
            }
            moved += now;
        }
        assert!(moved > 0, "誰も引っ越していない");
        assert!(cars > 0, "車を持って引っ越した世帯がいない");

        // 停電した一軒家には、空きがあっても移らない。
        let low: Vec<BuildingId> = w
            .buildings
            .iter()
            .filter(|(_, b)| b.zone.density() == Density::Low)
            .map(|(id, _)| id)
            .collect();
        for id in &low {
            w.buildings.get_mut(*id).unwrap().supply.power = false;
        }
        let homes = |w: &World| {
            let p = &w.population;
            p.household_ids().map(|h| p.home(h)).collect::<Vec<_>>()
        };
        let before = homes(&w);
        let free = FreeHomes {
            low: low.into(),
            ..FreeHomes::default()
        };
        w.move_families(free);
        assert_eq!(homes(&w), before);
    }

    /// 職場へ向かっているあいだに職場が変わったら、着いても前の職場までの時間を通勤の時間にしない。
    #[test]
    fn a_trip_to_a_former_workplace_does_not_record_the_commute() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 1);
        let on_the_way = |w: &World| {
            let p = w.population();
            p.citizen_ids().find_map(|id| {
                let row = p.citizen(id)?;
                let trip = row.trip?;
                let to_work = w.trips().commuter(trip)?.to == Activity::Work;
                (to_work && row.commute.is_some()).then_some((id, trip, row.workplace?))
            })
        };
        let mut found = None;
        for _ in 0..TICKS_PER_DAY {
            found = on_the_way(&w);
            if found.is_some() {
                break;
            }
            w.step();
        }
        let (id, trip, old) = found.expect("通勤の時間を持ち、職場へ向かっている住民がいない");
        let other = w
            .buildings()
            .iter()
            .find(|(b, x)| *b != old && x.zone.kind() == ZoneKind::Industrial)
            .map(|(b, _)| b)
            .expect("ほかの職場がない");
        // update_jobs と同じく、職場を変えて予定を立て直す。新しい職場へ出る時刻が前の職場へ着くより先に来ると、
        // その出発で前の移動がやめになり、着かずに終わる。歩いて向かう住民は着くのが遅いので、出発は翌日にずらす。
        w.set_workplace(id, Some(other));
        let at = Tick(w.next_leave_home(id, other).0 + TICKS_PER_DAY);
        w.population.set_schedule(
            id,
            ScheduleState {
                next: Activity::Work,
                depart_at: Some(at),
            },
        );
        assert_eq!(w.population().citizen(id).unwrap().commute, None);
        for _ in 0..TICKS_PER_DAY {
            if w.trips().get(trip).is_none() {
                break;
            }
            w.step();
        }
        assert!(w.trips().get(trip).is_none(), "移動が終わらない");
        // 途中で消えて終わった移動でも通ってしまわないよう、着いたことを確かめる。
        assert!(
            w.trips().finished(trip).is_some_and(|f| f.reached),
            "前の職場へ着いて終わっていない"
        );
        assert_eq!(w.population().citizen(id).unwrap().commute, None);
    }

    /// 職場に車を停めた住民が職を失うと、その車は職場に残らず、どこにもないものに戻る。
    /// 残すと、働かない本人は職場へ行かないので、世帯のほかの人も車を使えないままになる。
    #[test]
    fn a_car_left_at_work_returns_when_its_driver_loses_the_job() {
        use crate::movement::HouseholdCar;
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 1);
        let away = |w: &World| {
            let p = w.population();
            p.household_ids()
                .find_map(|h| match w.trips().household_car(h) {
                    Some(HouseholdCar::Parked { lot, by })
                        if p.home(h).flatten().map(crate::movement::LotId::Building)
                            != Some(lot) =>
                    {
                        Some((h, lot.building()?, by))
                    }
                    _ => None,
                })
        };
        for _ in 0..TICKS_PER_DAY {
            if away(&w).is_some() {
                break;
            }
            w.step();
        }
        let (h, lot, by) = away(&w).expect("家でない所に停めた車がない");
        let parked = w.trips().lot(lot).parked;
        w.set_workplace(by, None);
        assert_eq!(w.trips().household_car(h), None);
        assert_eq!(w.trips().lot(lot).parked, parked - 1);
    }

    /// 職場へ車で向かっているあいだに職を失った住民の車も、前の職場に停めたまま残らない。
    #[test]
    fn a_car_driven_to_a_lost_job_does_not_stay_there() {
        use crate::movement::HouseholdCar;
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 1);
        // 職場へ車で向かっている住民を探す。
        let driving = |w: &World| {
            let p = w.population();
            p.citizen_ids().find_map(|id| {
                let r = p.citizen(id)?;
                let trip = r.trip?;
                let c = w.trips().commuter(trip)?;
                (c.to == Activity::Work
                    && w.trips().household_car(r.household) == Some(HouseholdCar::InUse(trip)))
                .then_some((id, r.household, trip))
            })
        };
        for _ in 0..TICKS_PER_DAY {
            if driving(&w).is_some() {
                break;
            }
            w.step();
        }
        let (id, h, trip) = driving(&w).expect("職場へ車で向かう住民がいない");
        // `update_jobs` が職を外すときと同じく、職場と予定を外す。
        w.set_workplace(id, None);
        w.population.set_schedule(id, ScheduleState::default());
        for _ in 0..TICKS_PER_DAY {
            if w.trips().get(trip).is_none() {
                break;
            }
            w.step();
        }
        assert!(w.trips().get(trip).is_none(), "移動が終わらない");
        assert!(
            !matches!(
                w.trips().household_car(h),
                Some(HouseholdCar::Parked { by, .. }) if by == id
            ),
            "{:?}",
            w.trips().household_car(h)
        );
    }

    #[test]
    fn next_time_of_day_is_strictly_later() {
        let eight = 8 * TICKS_PER_HOUR;
        assert_eq!(next_time_of_day(Tick(0), eight), Tick(eight));
        assert_eq!(
            next_time_of_day(Tick(eight), eight),
            Tick(eight + TICKS_PER_DAY)
        );
        assert_eq!(
            next_time_of_day(Tick(TICKS_PER_DAY + 1), 0),
            Tick(2 * TICKS_PER_DAY)
        );
    }

    #[test]
    fn migrants_take_jobs_and_commute_on_schedule() {
        // 全員がその日に働き、職場を離れない街で見る。
        testing::set_daytime_only(true);
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 1);
        let p = w.population();
        assert!(p.household_count() > 0, "誰も移り住まない");
        // どの世帯も、残っている住宅に住む。
        for h in p.household_ids() {
            let home = p.home(h).flatten().expect("家のない世帯がいる");
            let b = w.buildings().get(home).expect("消えた家に住んでいる");
            assert_eq!(b.zone, Zone::Residential);
        }
        let stats = w.city_stats();
        assert!(stats.employed > 0, "誰も働いていない");
        // 職場のある住民は、移動しているか、出発の待ち行列にちょうど 1 回入っている。
        let workers = p
            .citizen_ids()
            .filter(|id| p.citizen(*id).unwrap().workplace.is_some())
            .count();
        let moving = p
            .citizen_ids()
            .filter(|id| p.citizen(*id).unwrap().trip.is_some())
            .count();
        assert_eq!(p.departures().len() + moving, workers);
        // 昼の組は、正午には職場にいて、22 時には家にいる。工場の勤めの人が最も遅く家を出るのは 8 時半で、
        // 最も遅く帰りに出るのは 19 時半ごろである。移動は 1 tick に移動の 1 秒しか進まず、
        // この街の徒歩の通勤は数百 tick かかる。
        let day_start = w.tick().0 - w.tick().0 % TICKS_PER_DAY;
        // 母数は判定する時点の働く住民である。朝の出発のあとに職場が決まり、次の朝を待っている住民は除く。
        let workers_now = |w: &World| {
            let p = w.population();
            p.citizen_ids()
                .map(|id| p.citizen(id).unwrap())
                .filter(|r| r.workplace.is_some())
                .filter(|r| r.schedule.next != Activity::Work || r.schedule.depart_at.is_none())
                .count()
        };
        while w.tick().0 < day_start + TICKS_PER_DAY + 12 * TICKS_PER_HOUR {
            w.step();
        }
        let workers = workers_now(&w);
        assert!(
            w.citizens_at_work() * 10 >= workers * 9,
            "朝に職場へ向かわない：{} / {workers}",
            w.citizens_at_work()
        );
        while w.tick().0 < day_start + TICKS_PER_DAY + 22 * TICKS_PER_HOUR {
            w.step();
        }
        let p = w.population();
        let day = Shift::of(ZoneKind::Industrial);
        let (mut workers, mut at_work) = (0, 0);
        for id in p.citizen_ids() {
            let r = p.citizen(id).unwrap();
            if r.workplace.is_some_and(|b| w.shift_at(id, b) == day) {
                workers += 1;
                at_work += usize::from(
                    r.trip.is_none()
                        && r.schedule.next == Activity::Home
                        && w.errands.here(id).is_none(),
                );
            }
        }
        assert!(
            at_work * 10 <= workers,
            "夕方に家へ帰らない：{at_work} / {workers}"
        );
    }

    /// 工場の住民は、決めた割合で昼、夕方、夜の組に分かれる。ほかの区画の住民は、みな昼に働く。
    #[test]
    fn factory_workers_split_into_three_shifts() {
        let id = |index| CitizenId {
            index,
            generation: 0,
        };
        let count = |leave: u64| {
            (0..20_000)
                .filter(|i| Shift::of_worker(ZoneKind::Industrial, 1, id(*i)).leave_home == leave)
                .count() as u64
        };
        let (evening, night) = (count(EVENING_LEAVE_HOME), count(NIGHT_LEAVE_HOME));
        assert!(
            (evening / 200).abs_diff(EVENING_SHIFT_PERCENT) <= 1,
            "{evening}"
        );
        assert!((night / 200).abs_diff(NIGHT_SHIFT_PERCENT) <= 1, "{night}");
        assert_eq!(
            count(Shift::of(ZoneKind::Industrial).leave_home),
            20_000 - evening - night
        );
        for zone in [ZoneKind::Commercial, ZoneKind::Office] {
            assert!((0..100).all(|i| Shift::of_worker(zone, 1, id(i)) == Shift::of(zone)));
        }
    }

    /// 真夜中の工場では、夕方の組が帰ったあとに夜の組が働いている。朝には家へ帰る。
    #[test]
    fn the_night_shift_works_through_the_night() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 2);
        while w.tick().0 < 2 * TICKS_PER_DAY + 3 * TICKS_PER_HOUR {
            w.step();
        }
        let night = |w: &World| -> Vec<CitizenId> {
            let p = w.population();
            p.citizen_ids()
                .filter(|id| {
                    p.citizen(*id)
                        .unwrap()
                        .workplace
                        .is_some_and(|b| w.shift_at(*id, b).leave_home == NIGHT_LEAVE_HOME)
                })
                .collect()
        };
        let at_work = w.citizens_at_work();
        assert!(at_work > 0, "夜の 3 時に誰も働いていない");
        // 通勤に時間のかかった夕方の組が、わずかに残っていることがある
        let night_workers = night(&w).len();
        assert!(
            at_work <= night_workers + night_workers / 20,
            "{at_work} / {night_workers}"
        );
        while w.tick().0 < 2 * TICKS_PER_DAY + 13 * TICKS_PER_HOUR {
            w.step();
        }
        let p = w.population();
        assert!(
            night(&w).iter().all(|id| {
                let r = p.citizen(*id).unwrap();
                r.trip.is_some() || r.schedule.next == Activity::Work || w.errands.leaves_home(*id)
            }),
            "昼になっても夜の組が職場にいる"
        );
    }

    /// 30 分ごとの区切りに数える。`times` は 1 日の中の tick、`from` は数え始める時刻（tick）である。
    fn half_hours(times: &[u64], from: u64, bins: usize) -> Vec<usize> {
        let mut out = vec![0; bins];
        for t in times {
            let i = t
                .checked_sub(from)
                .and_then(|d| usize::try_from(d / (TICKS_PER_HOUR / 2)).ok())
                .filter(|i| *i < bins);
            let i = i.unwrap_or_else(|| panic!("{t} が {from} からの {bins} 区切りに入らない"));
            out[i] += 1;
        }
        out
    }

    /// 頂まで増え、頂から減る。頂から離れる向きに増えるのは、頂の 10 分の 1 までの揺れに限る。
    /// 頂は外の区切りの 3 倍より多い。
    fn assert_bell(counts: &[usize], label: &str) {
        let top = (0..counts.len()).max_by_key(|i| counts[*i]).unwrap();
        assert!(
            0 < top && top + 1 < counts.len(),
            "{label}：頂が端にある {counts:?}"
        );
        let wobble = counts[top] / 10;
        for i in 0..top {
            assert!(
                counts[i] <= counts[i + 1] + wobble,
                "{label}：頂の前で減る {counts:?}"
            );
        }
        for i in top..counts.len() - 1 {
            assert!(
                counts[i] + wobble >= counts[i + 1],
                "{label}：頂の後で増える {counts:?}"
            );
        }
        let edge = counts[0].max(counts[counts.len() - 1]);
        assert!(counts[top] > 3 * edge, "{label}：頂が平らすぎる {counts:?}");
    }

    #[test]
    fn leaving_home_is_bell_shaped_around_the_shift() {
        for zone in [ZoneKind::Industrial, ZoneKind::Commercial, ZoneKind::Office] {
            let shift = Shift::of(zone);
            let times: Vec<u64> = (0..20_000)
                .map(|i| leave_home_at(shift, &mut rng(1, RngPurpose::DailySchedule, i, Tick(0))))
                .collect();
            let from = shift.leave_home - DEPARTURE_SPREAD / 2;
            let counts = half_hours(&times, from, 6);
            assert_bell(&counts, &format!("{zone:?}"));
            // 頂を挟む 1 時間に、3 分の 2 ほどが出る。
            let middle = counts[2] + counts[3];
            assert!((12_000..14_500).contains(&middle), "{zone:?}：{counts:?}");
        }
    }

    /// 住宅と区画 `work` の職場が通りを挟んで向き合う街で、3 日目の朝に `work` の職場へ向けて家を出る時刻と、
    /// その日に職場へ着いた住民が帰りに出る時刻（どちらも 1 日の中の tick）。
    /// 帰りに出る時刻は、職場に着いた tick に記録するので、早く帰る人も取りこぼさない。
    /// 帰りに出る時刻が、着いた tick に勤務の長さと残業のとりうる値を足した範囲に入ることも確かめる。
    fn commute_times(work: ZoneKind) -> (Vec<u64>, Vec<u64>) {
        // 仕事中の用と休みがあると、通勤だけの形が見えない。
        testing::set_daytime_only(true);
        let mut w = city(&[ZoneKind::Residential, work]);
        run_days(&mut w, 2);
        let day_start = w.tick().0;
        // 工場の夕方と夜の組は除く。
        let works_here = |w: &World, id: CitizenId, r: &crate::citizens::CitizenRow| {
            let b = r.workplace.and_then(|b| w.buildings().get(b));
            b.is_some_and(|b| b.zone == Zone::from(work))
                && Shift::of_worker(work, w.seed, id) == Shift::of(work)
        };
        let p = w.population();
        let morning: Vec<u64> = p
            .citizen_ids()
            .map(|id| (id, p.citizen(id).unwrap()))
            .filter(|(id, r)| works_here(&w, *id, r) && r.schedule.next == Activity::Work)
            .filter_map(|(_, r)| r.schedule.depart_at)
            .map(|t| t.0 - day_start)
            .collect();
        let mut next: BTreeMap<CitizenId, Activity> = p
            .citizen_ids()
            .map(|id| (id, p.citizen(id).unwrap().schedule.next))
            .collect();
        let shortest = Shift::of(work).length;
        let overtime_max =
            (OVERTIME_SPREAD / u64::from(OVERTIME_DRAWS) - 1) * u64::from(OVERTIME_DRAWS);
        let mut evening = Vec::new();
        // 朝の移動が長引いた人も着き終わるよう、18 時まで回す。
        while w.tick().0 < day_start + 18 * TICKS_PER_HOUR {
            // 職場に着いて帰りの予定を立てるのは、step を呼ぶ前の tick である。
            let arrived = w.tick().0;
            w.step();
            let p = w.population();
            for id in p.citizen_ids() {
                let r = p.citizen(id).unwrap();
                let before = next.insert(id, r.schedule.next);
                let Some(t) = r.schedule.depart_at.filter(|_| works_here(&w, id, &r)) else {
                    continue;
                };
                // 雇われた日にはまだ勤めがなく、家から用に出る人がいる。
                let arrived_at_work =
                    r.schedule.next != Activity::Work && !w.errands.leaves_home(id);
                if before == Some(Activity::Work) && arrived_at_work {
                    let wait = t.0 - arrived;
                    assert!(
                        (shortest..=shortest + overtime_max).contains(&wait),
                        "{work:?}：着いてから {wait} tick で帰る"
                    );
                    evening.push(t.0 - day_start);
                }
            }
        }
        (morning, evening)
    }

    /// 家を出る時刻と職場を出る時刻が、工場とオフィスで朝晩それぞれ山の形になる。
    /// 店は働く人が少なく区切りごとの数が揺れるので、形は見ない。帰りは、工場、オフィス、店の順に遅い。
    #[test]
    fn commutes_peak_in_the_morning_and_the_evening() {
        let mut medians = Vec::new();
        for zone in [ZoneKind::Industrial, ZoneKind::Office, ZoneKind::Commercial] {
            let shift = Shift::of(zone);
            let (morning, mut evening) = commute_times(zone);
            assert!(
                morning.len() >= 50,
                "{zone:?} で働く人が少ない：{}",
                morning.len()
            );
            if zone != ZoneKind::Commercial {
                let from = shift.leave_home - DEPARTURE_SPREAD / 2;
                assert_bell(&half_hours(&morning, from, 6), &format!("{zone:?} の朝"));
                // 帰りは、朝の区切りの始まりに勤務の長さを足した時刻から 8 時間のあいだに散らばる。
                // 朝の移動にかかる時間のぶん、遅いほうの裾が長い。
                // 朝の移動が長引いた人が遅れて帰るので、半時間の区切りでは裾に小さな山ができることがある。
                // 1 時間ごとにまとめて見る。
                let from = shift.leave_home + shift.length - DEPARTURE_SPREAD / 2;
                let hourly: Vec<usize> = half_hours(&evening, from, 16)
                    .chunks(2)
                    .map(|c| c.iter().sum())
                    .collect();
                assert_bell(&hourly, &format!("{zone:?} の夕方"));
            }
            evening.sort_unstable();
            medians.push(evening[evening.len() / 2]);
        }
        assert!(medians.is_sorted(), "帰りの時刻の中央値：{medians:?}");
    }

    /// 区画の組み合わせごとに、早すぎる時点で止まらず、需要が 0 のまわりに収まっていくことを確かめる。
    #[test]
    fn demand_settles_for_every_zone_mix() {
        use ZoneKind::*;
        let mixes: [&[ZoneKind]; 6] = [
            &[Residential],
            &[Residential, Commercial],
            &[Residential, Industrial],
            &[Residential, Commercial, Industrial],
            &[Residential, Industrial, Office],
            &[Residential, Commercial, Industrial, Office],
        ];
        for mix in mixes {
            let mut w = city(mix);
            run_days(&mut w, 2);
            let early = w.city_stats();
            assert!(
                early.citizens >= 100,
                "{mix:?}：2 日で {} 人しか住まない",
                early.citizens
            );
            run_days(&mut w, 2);
            let d4 = demand(&w.city_stats());
            run_days(&mut w, 1);
            let late = w.city_stats();
            let d5 = demand(&late);
            // 工業もオフィスもない街は職のない住民が多く、暮らし向きの低い世帯が出ていくので、人口が減ることがある。
            if mix.contains(&Industrial) || mix.contains(&Office) {
                assert!(late.citizens >= early.citizens, "{mix:?}：人口が減った");
            }
            // 働き口のある区画が 2 種類以上ある街は、働き口と住まいが互いを呼び合って、2 日目のあとも育ち続ける。
            if mix.len() >= 3 {
                let (num, den) = if mix.len() == 4 { (3, 2) } else { (5, 4) };
                assert!(
                    late.citizens * den > early.citizens * num,
                    "{mix:?}：{early:?} → {late:?}"
                );
            }
            // 工業かオフィスがあれば、塗られた区画で働き手を吸い切り、職のない住民が溜まらない。
            if mix.contains(&Industrial) {
                let jobless = late.working_age - late.employed;
                assert!(jobless * 10 <= late.working_age, "{mix:?}：{late:?}");
            }
            // 工業に隣り合う家は人の入れ替わりが多く、空き家の数につれて需要が日ごとに上下する。
            // 1 日の戻りを伸びと取り違えないよう、もう 1 日進めても伸びるかまで見る。
            run_days(&mut w, 1);
            let d6 = demand(&w.city_stats());
            // 塗っていない区画の需要は建物にならないので見ない。
            for (i, ((a, b), c)) in d4.iter().zip(&d5).zip(&d6).enumerate() {
                if !late.zoned[i] {
                    continue;
                }
                assert!(
                    b.abs() <= 150 && c.abs() <= 150,
                    "{mix:?}：需要 {i} が {b}、{c} まで振れた（{late:?}）"
                );
                assert!(
                    *b <= (*a).max(0) + 30 || *c <= (*b).max(0) + 30,
                    "{mix:?}：需要 {i} が {a}、{b}、{c} と伸び続けている"
                );
            }
        }
    }

    /// 建物が消えたその tick に、住む世帯は家なしになり、働く住民は職場を失う。
    /// 家なしのまま 1 日たった世帯は街を出ていく。
    #[test]
    fn removed_buildings_free_their_households_and_workers_at_once() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 1);
        let before = w.city_stats();
        assert!(before.households > 0 && before.employed > 0);
        // 区画を消すと、建物がすべて消える。
        let area = TileRect::from_corners(TilePos::new(-59, 4), TilePos::new(19, 46));
        apply(&mut w, Command::PaintZone { area, zone: None });
        assert!(w.buildings().is_empty());
        let p = w.population();
        assert!(p.household_ids().all(|h| p.home(h) == Some(None)));
        assert!(
            p.citizen_ids()
                .all(|id| p.citizen(id).unwrap().workplace.is_none())
        );
        assert!(p.departures().is_empty());
        let s = w.city_stats();
        assert_eq!((s.households, s.employed), (0, 0));
        assert_eq!(s.citizens, before.citizens);
        for _ in 0..TICKS_PER_DAY + MIGRATION_INTERVAL {
            w.step();
        }
        assert_eq!(w.population().household_count(), 0, "家なしの世帯が残る");
    }

    /// [`city`] に、y = 70 の通りを足して発電所と浄水場を並べ、区画を埋め切っても停電しない街。
    pub(crate) fn served_city(zones: &[ZoneKind]) -> World {
        let mut w = city(zones);
        road(&mut w, (-60, 70), (20, 70));
        road(&mut w, (-60, 40), (-60, 70));
        for i in 0..19 {
            let plant = Command::PlaceBuilding {
                kind: ServiceKind::PowerPlant,
                at: TilePos::new(-53 + 4 * i, 69),
                rotation: 2,
            };
            apply(&mut w, plant);
        }
        for i in 0..39 {
            let pump = Command::PlaceBuilding {
                kind: ServiceKind::WaterPump,
                at: TilePos::new(-59 + 2 * i, 71),
                rotation: 0,
            };
            apply(&mut w, pump);
        }
        w
    }

    fn set_tax(w: &mut World, permille: u16) {
        let zone = ZoneKind::Residential;
        apply(w, Command::SetTaxRate { zone, permille });
    }

    /// 住民の幸福度は組ごとの更新で決まり、住宅の税率を上げると暮らし向きが下がって世帯が出ていく。
    /// 税率を戻すと、また人が移り住む。
    #[test]
    fn raising_the_tax_drives_households_away() {
        let mut w = served_city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 3);
        let before = w.city_stats();
        assert!(before.happiness >= 60, "{before:?}");
        let p = w.population();
        for id in p.citizen_ids() {
            let row = p.citizen(id).unwrap();
            assert_ne!(
                row.happiness,
                HappinessParts::NEUTRAL,
                "更新されない住民がいる"
            );
            assert_eq!(row.happiness.services, crate::citizens::HAPPINESS_MAX);
        }
        set_tax(&mut w, crate::command::MAX_TAX_PERMILLE);
        run_days(&mut w, 2);
        let after = w.city_stats();
        assert!(after.happiness < LEAVE_BELOW, "{after:?}");
        assert!(
            after.citizens * 2 < before.citizens,
            "{} 人から {} 人",
            before.citizens,
            after.citizens
        );
        set_tax(&mut w, crate::world::INITIAL_TAX_PERMILLE);
        run_days(&mut w, 1);
        let back = w.city_stats();
        assert!(
            back.citizens * 10 >= before.citizens * 9,
            "{} 人から {} 人に減り、戻して {} 人",
            before.citizens,
            after.citizens,
            back.citizens
        );
    }

    /// 税率を少しずつ上げると、人口は段差を作らずになだらかに減っていく。
    #[test]
    fn population_falls_gradually_as_the_tax_rises() {
        let mut w = served_city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 3);
        let mut counts = vec![w.city_stats().citizens];
        for permille in (150..=300).step_by(25) {
            set_tax(&mut w, permille);
            run_days(&mut w, 1);
            counts.push(w.city_stats().citizens);
        }
        let peak = counts.iter().copied().max().unwrap();
        assert!(counts[counts.len() - 1] * 4 < peak, "{counts:?}");
        // どの 1 段でも、いちばん多かったときの人口の 4 割より多くは減らず、何段にも分かれて減る。
        // その時点の人口と比べると、ほとんど人の残っていない終わりの段の割合が大きく出て、段差かどうかを表さない。
        let mut falling = 0;
        for pair in counts.windows(2) {
            let drop = pair[0].saturating_sub(pair[1]);
            assert!(drop * 5 <= peak * 2, "{counts:?}");
            falling += usize::from(drop * 10 > peak);
        }
        assert!(falling >= 3, "{counts:?}");
    }

    /// 標準の税率で 6 日育てた街。
    pub(crate) fn grown_city() -> World {
        use ZoneKind::*;
        let mut w = served_city(&[Residential, Commercial, Industrial, Office]);
        run_days(&mut w, 6);
        w
    }

    /// 街の写しの全部の区画の税率を `permille` にして `days` 日進めたあとの、
    /// (人口, 1 日あたりの収支の見込み, 雇える職場の数) を返す。
    fn run_with_taxes(grown: &World, permille: u16, days: u64) -> (u64, i64, u64) {
        let mut w = grown.clone();
        for zone in ZoneKind::ALL {
            apply(&mut w, Command::SetTaxRate { zone, permille });
        }
        run_days(&mut w, days);
        let s = w.city_stats();
        (s.citizens, w.finances().net().0, s.job_slots.iter().sum())
    }

    /// 税率を数 % 上げると、収入が増える代わりに職場が減る。上げすぎると雇える職場が減り、人が出ていって、
    /// 日がたつほど収入も標準の税率を下回る。
    #[test]
    fn a_high_tax_pays_at_first_but_costs_jobs_then_people() {
        let grown = grown_city();
        let standard = run_with_taxes(&grown, crate::world::INITIAL_TAX_PERMILLE, 8);
        let (pop, net, _) = standard;
        // 標準の税率の街は、ここで落ち着いている。
        let later = run_with_taxes(&grown, crate::world::INITIAL_TAX_PERMILLE, 12);
        assert!(later.0 * 20 >= pop * 19, "{standard:?} → {later:?}");
        // 上げた直後は、まだ人も職も残っていて、収入は標準より多い。
        let (base, soon) = (
            run_with_taxes(&grown, crate::world::INITIAL_TAX_PERMILLE, 0),
            run_with_taxes(&grown, 150, 0),
        );
        assert!(soon.1 > base.1, "上げた直後 {soon:?}、標準 {base:?}");
        // 日がたつと、雇える職場は標準より減る。15% では人口がほぼ保たれて収入は標準より多く、
        // 20% からは人が大きく減って収入も標準を下回る。
        for (permille, percent, pays) in [(150, 105, true), (200, 60, false), (300, 30, false)] {
            let high = run_with_taxes(&grown, permille, 8);
            assert!(
                permille > 150 || high.0 * 100 > pop * 92,
                "{high:?}、標準 {standard:?}"
            );
            assert!(
                high.0 * 100 < pop * percent,
                "{permille}‰：{high:?}、標準 {standard:?}"
            );
            assert!(
                high.2 < standard.2,
                "{permille}‰：{high:?}、標準 {standard:?}"
            );
            assert_eq!(
                high.1 > net,
                pays,
                "{permille}‰：{high:?}、標準 {standard:?}"
            );
        }
    }

    /// 始めから税率の高い街も育つ。税率が高いほど小さく収まるが、数 % 上げただけで人が来なくなる崖はない。
    #[test]
    fn a_city_started_under_a_higher_tax_still_grows() {
        let grown = |permille: u16| {
            use ZoneKind::*;
            let mut w = served_city(&[Residential, Commercial, Industrial, Office]);
            for zone in ZoneKind::ALL {
                apply(&mut w, Command::SetTaxRate { zone, permille });
            }
            run_days(&mut w, 10);
            w.city_stats().citizens
        };
        let counts = [100, 130, 150].map(grown);
        assert!(counts[1] * 10 >= counts[0] * 7, "{counts:?}");
        assert!(counts[2] * 5 >= counts[0], "{counts:?}");
        assert!(counts[2] < counts[1], "{counts:?}");
    }

    /// 税率を変えた直後の収支の見込みは、1 日後の見込みと大きく外れない。雇えなくなる人の分を先に引くためである。
    #[test]
    fn the_forecast_right_after_a_tax_change_holds_the_next_day() {
        let grown = grown_city();
        for permille in [80, 130, 150, 200] {
            let soon = run_with_taxes(&grown, permille, 0).1;
            let later = run_with_taxes(&grown, permille, 1).1;
            assert!(
                soon.abs_diff(later) * 20 <= later.unsigned_abs(),
                "{permille}‰：{soon} → {later}"
            );
        }
    }

    /// 高い税で職場の大半を雇えない街では、建物の段階が上がらない。
    #[test]
    fn a_high_tax_stops_buildings_from_growing() {
        let mut w = served_city(&[
            ZoneKind::Residential,
            ZoneKind::Commercial,
            ZoneKind::Industrial,
        ]);
        for zone in ZoneKind::ALL {
            apply(
                &mut w,
                Command::SetTaxRate {
                    zone,
                    permille: 300,
                },
            );
        }
        run_days(&mut w, 5);
        assert!(!w.buildings().is_empty());
        for (_, b) in w.buildings().iter() {
            assert!(b.level == 1, "{b:?}");
        }
        // 標準の税率の同じ街は、段階が上がる。
        let mut base = served_city(&[
            ZoneKind::Residential,
            ZoneKind::Commercial,
            ZoneKind::Industrial,
        ]);
        run_days(&mut base, 5);
        assert!(base.buildings().iter().any(|(_, b)| b.level > 1));
    }

    /// 標準の税率より数 % 高いところで、長い目で見た収入が最も大きい。低すぎても高すぎても下がる。
    /// 標準からそこまでが、お金と、人口と幸福度のどちらを取るかを選べる幅になる。
    #[test]
    fn income_peaks_a_few_percent_above_the_standard_tax() {
        let grown = &grown_city();
        // 1 つずつ回すと 1 本で 1 分を超えるので、税率ごとに並べて回す。
        let nets: Vec<(u16, i64)> = std::thread::scope(|scope| {
            let runs = [50, 80, 100, 110, 130, 160, 200, 300]
                .map(|p| (p, scope.spawn(move || run_with_taxes(grown, p, 8).1)));
            runs.into_iter()
                .map(|(p, run)| (p, run.join().unwrap()))
                .collect()
        });
        let best = nets.iter().max_by_key(|(_, n)| *n).unwrap();
        assert!((130..=160).contains(&best.0), "{nets:?}");
        let at = |p: u16| nets.iter().find(|(q, _)| *q == p).unwrap().1;
        assert!(at(100) > at(80) && at(100) > at(50), "{nets:?}");
        assert!(at(130) > at(100) && at(100) > at(200), "{nets:?}");
        assert!(at(200) >= at(300), "{nets:?}");
    }

    /// 出ていくかは、組ごとの更新で書いた古い点数ではなく、いまの状態から決める。
    #[test]
    fn emigration_uses_the_current_scores() {
        let mut w = served_city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 2);
        // 全員の書いてある点数を 0 にする。いまの状態から求めれば、職も家もある住民の幸福度は高い。
        let ids: Vec<_> = w.population().citizen_ids().collect();
        for id in ids {
            let row = w.population().citizen(id).unwrap();
            let zero = HappinessParts {
                commute: 0,
                services: 0,
                parking: 0,
                wealth: 0,
                environment: 0,
                public: HAPPINESS_MAX,
            };
            w.population_mut().apply_change(
                id,
                crate::citizens::CitizenChange {
                    schedule: row.schedule,
                    happiness: zero,
                },
            );
        }
        let before = w.population().household_count();
        w.emigrate();
        // 書いてある 0 点で決めると、1 割ほどの世帯が出ていく。工場のそばの家には、いまの状態でも境目に近い世帯がいる。
        let left = before - w.population().household_count();
        assert!(
            left * 100 <= before,
            "{before} 世帯のうち {left} 世帯が出ていく"
        );
    }

    /// 転入と転出の積み上げは、いまの世帯と住民の数と食い違わず、状態ハッシュには入らない。
    #[test]
    fn migration_totals_account_for_every_household_and_citizen() {
        let mut w = served_city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 3);
        let t = w.migration_totals();
        assert!(t.arrived_households > 0);
        let left_h = t.left_unhappy_households + t.left_homeless_households;
        let left_c = t.left_unhappy_citizens + t.left_homeless_citizens + t.left_orphans;
        assert_eq!(
            t.arrived_households + t.formed_households - left_h - t.ended_households,
            w.population().household_count() as u64
        );
        assert_eq!(
            t.arrived_citizens + t.born - t.died - left_c,
            w.population().citizen_ids().count() as u64
        );
        let hash = crate::state_hash_of(&w);
        w.migration_totals = MigrationTotals::default();
        assert_eq!(crate::state_hash_of(&w), hash);
    }

    /// 幸福度が低くて出ていった世帯は、転出の積み上げに入る。
    #[test]
    fn unhappy_households_that_leave_are_counted() {
        let mut w = served_city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 2);
        let before = w.migration_totals();
        // 税率を上限にして点数を下げ、1 時間ごとの判定を何度も回す。
        w.tax_permille = [crate::command::MAX_TAX_PERMILLE; 4];
        let households = w.population().household_count();
        for _ in 0..200 {
            w.emigrate();
        }
        let after = w.migration_totals();
        let left = after.left_unhappy_households - before.left_unhappy_households;
        assert!(left > 0, "出ていった世帯がない");
        assert_eq!(
            w.population().household_count() as u64,
            households as u64 - left
        );
    }

    /// 通勤が長くなると、幸福度が下がって世帯が出ていき、越してこようとする世帯も減る。短く戻せば戻る。
    #[test]
    fn long_commutes_drive_households_away_and_keep_newcomers_out() {
        let mut w = served_city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 2);
        // どの住民の通勤も `seconds` だったことにして、幸福度の組をひと回りさせる。
        let mut with_commute = |seconds: u64| {
            let ids: Vec<_> = w.population().citizen_ids().collect();
            let from = w.migration_totals().left_unhappy_households;
            for t in 0..TICKS_PER_DAY {
                if t % MIGRATION_INTERVAL == 0 {
                    for id in &ids {
                        w.population.forget_commute(*id);
                        w.population.record_commute(*id, seconds);
                    }
                }
                w.step();
            }
            let left = w.migration_totals().left_unhappy_households - from;
            (
                w.newcomer_commute(),
                w.newcomer_happiness(),
                w.arrivals_per_interval(100),
                left,
            )
        };
        let short = with_commute(happiness::COMMUTE_FULL_SECONDS);
        let long = with_commute(happiness::COMMUTE_ZERO_SECONDS);
        let back = with_commute(happiness::COMMUTE_FULL_SECONDS);
        assert!(
            long.0 < 30 && short.0 > 90 && back.0 > 80,
            "{short:?} {long:?} {back:?}"
        );
        assert!(long.1 + 15 < short.1, "{short:?} {long:?}");
        assert!(long.2 < short.2, "{short:?} {long:?}");
        assert!(long.3 > short.3 * 2 && long.3 > 0, "{short:?} {long:?}");
        assert!(back.1 > long.1 + 10 && back.3 < long.3, "{long:?} {back:?}");
    }

    /// 越してくる人が見込む通勤の点は、家と職のある住民だけの平均である。まだ測っていない人は直線距離の見積もりを
    /// 使い、職のない人は数えず、通勤する人がいなければ満点になる。
    #[test]
    fn newcomers_expect_the_commute_of_the_workers_in_town() {
        let mut w = served_city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        assert_eq!(
            w.newcomer_commute(),
            HAPPINESS_MAX,
            "住民のいない街で満点でない"
        );
        run_days(&mut w, 1);
        let ids: Vec<_> = w.population().citizen_ids().collect();
        let employed = |w: &World, id| w.population().citizen(id).unwrap().workplace.is_some();
        assert!(ids.iter().any(|id| employed(&w, *id)));
        assert!(ids.iter().any(|id| !employed(&w, *id)));
        for id in &ids {
            w.population.forget_commute(*id);
        }
        let scores: Vec<u64> = ids
            .iter()
            .filter_map(|id| {
                let row = w.population().citizen(*id).unwrap();
                let home = w.population().home(row.household).flatten()?;
                let (home, work) = (w.buildings().get(home)?, w.buildings().get(row.workplace?)?);
                let seconds = happiness::commute_seconds(home, work);
                Some(u64::from(happiness::commute_score(seconds)))
            })
            .collect();
        let want = scores.iter().sum::<u64>() / scores.len() as u64;
        assert_eq!(u64::from(w.newcomer_commute()), want);
        // 測った値があればそれを使う。職のない人は満点に数えない。
        for id in &ids {
            w.population
                .record_commute(*id, happiness::COMMUTE_ZERO_SECONDS);
        }
        assert_eq!(w.newcomer_commute(), 0);
    }

    /// 画面に出す幸福度は、要素の平均を通すのでなく、住民ごとの幸福度の平均で、中核の値と一致する。
    #[test]
    fn happiness_summary_matches_the_city_stats_with_split_citizens() {
        let mut w = served_city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 2);
        let ids: Vec<_> = w.population().citizen_ids().collect();
        assert!(ids.len() >= 2);
        for (i, id) in ids.into_iter().enumerate() {
            let row = w.population().citizen(id).unwrap();
            let (hi, lo) = (crate::citizens::HAPPINESS_MAX, 0);
            let parts = if i % 2 == 0 {
                HappinessParts {
                    commute: hi,
                    services: lo,
                    parking: hi,
                    wealth: hi,
                    environment: hi,
                    public: HAPPINESS_MAX,
                }
            } else {
                HappinessParts {
                    commute: lo,
                    services: hi,
                    parking: lo,
                    wealth: lo,
                    environment: lo,
                    public: HAPPINESS_MAX,
                }
            };
            w.population_mut().apply_change(
                id,
                crate::citizens::CitizenChange {
                    schedule: row.schedule,
                    happiness: parts,
                },
            );
        }
        let (total, parts) = w.happiness_summary();
        assert_eq!(total, w.city_stats().happiness);
        assert_ne!(
            total,
            happiness::total(parts),
            "要素の平均を通した値とは違う"
        );
    }

    /// 電気も水道もない街は、移り住んでもすぐ出ていくので、人口が伸び続けない。
    #[test]
    fn a_city_without_services_does_not_keep_growing() {
        let zones = [ZoneKind::Residential, ZoneKind::Industrial];
        let mut w = city_with(&zones, false);
        run_days(&mut w, 2);
        let early = w.city_stats();
        assert!(early.happiness < LEAVE_BELOW, "{early:?}");
        run_days(&mut w, 2);
        let late = w.city_stats();
        // 移り住む世帯は増えない。住んでいる世帯の子が生まれる分は、人口が少し増えてよい。
        assert!(late.households <= early.households, "{early:?} → {late:?}");
        assert!(
            late.citizens <= early.citizens + early.citizens / 4,
            "{early:?} → {late:?}"
        );
        // 施設のある同じ街は、ずっと大きく育つ。
        let mut served = city(&zones);
        run_days(&mut served, 4);
        assert!(served.city_stats().citizens > late.citizens * 2);
    }

    /// 家から職場までの出入口の直線距離（m）。
    fn commute_of(w: &World, id: CitizenId) -> Option<u64> {
        let p = w.population();
        let row = p.citizen(id)?;
        let home = w.buildings().get(p.home(row.household).flatten()?)?;
        let work = w.buildings().get(row.workplace?)?;
        Some(crate::jobs::commute_meters(home, work))
    }

    /// 通勤の距離の分布は、住民ごとの家と職場の出入口から数えた値と合う。
    #[test]
    fn commute_distances_count_the_fronts_of_home_and_work() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 3);
        let mut meters: Vec<u64> = w
            .population()
            .citizen_ids()
            .filter_map(|id| commute_of(&w, id))
            .collect();
        meters.sort_unstable();
        assert!(meters.len() > 50, "通勤する住民が少ない：{}", meters.len());
        let d = w.commute_distances();
        assert_eq!(d.commuters, meters.len() as u64);
        assert_eq!(d.median_m, Some(meters[meters.len() / 2]));
        let count = |f: &dyn Fn(u64) -> bool| meters.iter().filter(|m| f(**m)).count() as u64;
        assert_eq!(d.under_500m, count(&|m| m < 500));
        assert_eq!(d.under_1km, count(&|m| (500..1000).contains(&m)));
        assert_eq!(d.from_1km, count(&|m| m >= 1000));
        assert_eq!(d.under_500m + d.under_1km + d.from_1km, d.commuters);
    }

    /// 職の割り当ては、働く年齢で家のある住民だけを対象にし、家から近い職場を選ぶ。
    #[test]
    fn assign_jobs_gives_nearby_jobs_to_housed_workers_only() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 1);
        let tax = ZoneKind::ALL.map(|z| w.tax_permille(z));
        let (mut picked, mut all, mut n) = (0_u64, 0_u64, 0_u64);
        // 1 つの時点では職を探す人が少ないので、2 日のあいだの何度かを合わせて見る。
        for _ in 0..48 {
            for _ in 0..TICKS_PER_DAY / 24 {
                w.step();
            }
            let p = w.population();
            let b = w.buildings();
            let taken: Vec<(TilePos, BuildingId)> =
                crate::jobs::assign_jobs(p, b, tax, w.seed(), w.tick())
                    .into_iter()
                    .filter_map(|(id, job)| {
                        let row = p.citizen(id).unwrap();
                        let job = job?;
                        assert!(
                            crate::citizens::WORKING_AGES.contains(&row.age),
                            "働く年齢でない住民に職がついた"
                        );
                        let home = p
                            .home(row.household)
                            .flatten()
                            .expect("家のない住民に職がついた");
                        Some((b.get(home).unwrap().front, job))
                    })
                    .collect();
            // 空いている職場の出入口と、空きの数。
            let workers = p.workers_by_building(b);
            let open: Vec<(TilePos, u64)> = b
                .iter()
                .map(|(id, x)| {
                    let slots = x.workplaces_at(tax[x.zone.kind().index()]);
                    (x.front, slots.saturating_sub(workers.get(id)))
                })
                .filter(|(_, free)| *free > 0)
                .collect();
            let free: u64 = open.iter().map(|(_, free)| free).sum();
            // 空きが探す人の 2 倍に満たない時点は、遠い空きまで埋まり、近さで選ぶ余地がないので外す。
            if free < taken.len() as u64 * 2 {
                continue;
            }
            for (home, job) in taken {
                let d = |t: TilePos| t.x.abs_diff(home.x).pow(2) + t.y.abs_diff(home.y).pow(2);
                picked += d(b.get(job).unwrap().front);
                all += open.iter().map(|(t, free)| d(*t) * free).sum::<u64>() / free;
                n += 1;
            }
        }
        assert!(n >= 30, "空きを選べた住民が少ない：{n} 人");
        // 空きの中から偏りなく選んだときの距離の 2 乗の平均より、はっきり近い。
        assert!(
            picked * 3 < all,
            "近い職場を選んでいない：{picked} / {all} ({n} 人)"
        );
    }

    /// あとから近くに職場の区画ができると、すでに勤めている住民が乗り換え、通勤の距離が縮む。
    #[test]
    fn workers_move_to_new_nearby_jobs() {
        let zones = [
            ZoneKind::Residential,
            ZoneKind::Residential,
            ZoneKind::Residential,
            ZoneKind::Industrial,
        ];
        let mut w = city(&zones);
        run_days(&mut w, 5);
        let before: BTreeMap<CitizenId, u64> = w
            .population()
            .citizen_ids()
            .filter_map(|id| Some((id, commute_of(&w, id)?)))
            .collect();
        assert!(before.len() > 50, "勤める住民が少ない：{}", before.len());
        road(&mut w, (-60, 22), (20, 22));
        for (y0, y1) in [(17, 21), (23, 27)] {
            let area = TileRect::from_corners(TilePos::new(-59, y0), TilePos::new(19, y1));
            let zone = Some(ZoneKind::Industrial);
            apply(
                &mut w,
                Command::PaintZone {
                    area,
                    zone: zone.map(Zone::from),
                },
            );
        }
        run_days(&mut w, 8);
        // 前から勤めていて、家も同じままの住民の通勤の距離の合計。
        let same: Vec<(u64, u64)> = before
            .iter()
            .filter_map(|(id, was)| Some((*was, commute_of(&w, *id)?)))
            .collect();
        assert!(same.len() > 30, "残った住民が少ない：{}", same.len());
        let (was, now): (u64, u64) = same.iter().fold((0, 0), |a, s| (a.0 + s.0, a.1 + s.1));
        assert!(now * 10 < was * 9, "通勤の距離が縮まない：{was} → {now}");
    }

    /// 住宅の帯 3 つと、`work` の帯 1 つの街を 5 日回し、そのあとで近くに工場の区画を足す。
    fn city_with_late_factories(work: ZoneKind) -> World {
        city_with_late_jobs(work, ZoneKind::Industrial)
    }

    /// [`city_with_late_factories`] と同じだが、あとから塗る区画を `late` にする。
    fn city_with_late_jobs(work: ZoneKind, late: ZoneKind) -> World {
        let zones = [
            ZoneKind::Residential,
            ZoneKind::Residential,
            ZoneKind::Residential,
            work,
        ];
        let mut w = city(&zones);
        run_days(&mut w, 5);
        road(&mut w, (-60, 22), (20, 22));
        for (y0, y1) in [(17, 21), (23, 27)] {
            let area = TileRect::from_corners(TilePos::new(-59, y0), TilePos::new(19, y1));
            apply(
                &mut w,
                Command::PaintZone {
                    area,
                    zone: Some(Zone::from(late)),
                },
            );
        }
        w
    }

    fn snapshot(w: &World) -> BTreeMap<CitizenId, crate::citizens::CitizenRow> {
        let p = w.population();
        p.citizen_ids()
            .map(|id| (id, p.citizen(id).unwrap()))
            .collect()
    }

    /// 職場の更新の tick をまたいで 8 日進め、その前後の住民の行を `f(tick, 前, 後)` に渡す。
    fn across_job_updates(
        w: &mut World,
        mut f: impl FnMut(
            &World,
            Tick,
            &BTreeMap<CitizenId, crate::citizens::CitizenRow>,
            &BTreeMap<CitizenId, crate::citizens::CitizenRow>,
        ),
    ) {
        for _ in 0..8 * TICKS_PER_DAY {
            if !w.tick().0.is_multiple_of(JOB_INTERVAL) {
                w.step();
                continue;
            }
            let before = snapshot(w);
            let now = w.tick();
            w.step();
            f(w, now, &before, &snapshot(w));
        }
    }

    /// 空きのない職場にも、入れ替わりで人が移る。職場ごとの人数は、雇える数を超えない。
    #[test]
    fn workers_swap_into_full_workplaces() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 3);
        let tax = ZoneKind::ALL.map(|z| w.tax_permille(z));
        let mut swapped = 0;
        for _ in 0..48 {
            for _ in 0..JOB_INTERVAL {
                w.step();
            }
            let (p, b) = (w.population(), w.buildings());
            let before = p.workers_by_building(b);
            let slots = |id| {
                b.get(id)
                    .unwrap()
                    .workplaces_at(tax[ZoneKind::Industrial.index()])
            };
            let changes = crate::jobs::assign_jobs(p, b, tax, w.seed(), w.tick());
            let mut after: BTreeMap<BuildingId, i64> = BTreeMap::new();
            for (id, job) in &changes {
                if let Some(old) = p.workplace(*id) {
                    *after.entry(old).or_default() -= 1;
                }
                if let Some(new) = job {
                    *after.entry(*new).or_default() += 1;
                    let moved = p.workplace(*id).is_some_and(|old| old != *new);
                    swapped += u64::from(moved && before.get(*new) >= slots(*new));
                }
            }
            for (id, delta) in after {
                let now = before.get(id) as i64 + delta;
                assert!(now >= 0 && now as u64 <= slots(id), "{now} / {}", slots(id));
            }
        }
        assert!(swapped > 0, "埋まった職場に誰も移らない");
    }

    /// 通勤の途中の住民、職場にいる住民、店にいる住民は、近くに職場ができても乗り換えない。
    /// 乗り換えるのは、家で出発を待っている住民だけである。
    #[test]
    fn only_waiting_workers_switch() {
        let (mut moving, mut at_work, mut at_shop, mut waiting_switched) = (0, 0, 0, 0);
        // 店のある街と、ない街の両方を見る。
        for first in [ZoneKind::Industrial, ZoneKind::Commercial] {
            let mut w = city_with_late_factories(first);
            across_job_updates(&mut w, |w, _, before, after| {
                for (id, was) in before {
                    let Some(is) = after.get(id) else { continue };
                    let (Some(from), Some(_)) = (was.workplace, is.workplace) else {
                        continue;
                    };
                    let kind = if was.trip.is_some() {
                        moving += 1;
                        "移動の途中"
                    } else if w.errands.here(*id).is_some() {
                        at_shop += 1;
                        "店"
                    } else if was.schedule.next != Activity::Work {
                        at_work += 1;
                        "職場"
                    } else {
                        if is.workplace != Some(from) {
                            waiting_switched += 1;
                        }
                        continue;
                    };
                    assert_eq!(is.workplace, Some(from), "{kind}にいる住民が乗り換えた");
                }
            });
        }
        assert!(
            moving > 0 && at_work > 0 && at_shop > 0,
            "{moving} {at_work} {at_shop}"
        );
        assert!(waiting_switched > 0, "誰も乗り換えない");
    }

    /// 乗り換えた住民は、その日の出勤を飛ばさない。勤務帯が同じなら出発の時刻を変えず、
    /// 違うなら新しい勤務帯で引き直す。引き直した時刻が翌日になるなら、元の時刻を残す。
    #[test]
    fn switching_workers_still_leave_today() {
        for (first, same_shift) in [(ZoneKind::Industrial, true), (ZoneKind::Commercial, false)] {
            let mut w = city_with_late_factories(first);
            let (mut switched, mut redrawn) = (0, 0);
            across_job_updates(&mut w, |w, now, before, after| {
                let day = |t: Tick| t.0 / TICKS_PER_DAY;
                for (id, was) in before {
                    let Some(is) = after.get(id) else { continue };
                    let (Some(from), Some(to)) = (was.workplace, is.workplace) else {
                        continue;
                    };
                    let Some(t) = was
                        .schedule
                        .depart_at
                        .filter(|t| *t > now && day(*t) == day(now))
                    else {
                        continue;
                    };
                    if from == to || was.trip.is_some() || was.schedule.next != Activity::Work {
                        continue;
                    }
                    // 工場の夕方と夜の組から昼の勤めへ移る住民は、次の朝まで待つ。
                    let leaves = |b: BuildingId| w.shift_at(*id, b).leave_home;
                    if leaves(from) > leaves(to) + DEPARTURE_SPREAD {
                        continue;
                    }
                    switched += 1;
                    let new = is
                        .schedule
                        .depart_at
                        .expect("乗り換えた住民に出発の時刻がない");
                    assert!(new > now && day(new) == day(now), "その日の出勤を飛ばした");
                    if leaves(from) == leaves(to) {
                        assert_eq!(new, t, "同じ勤務帯なのに出発の時刻が変わった");
                    } else if new != t {
                        redrawn += 1;
                    }
                }
            });
            assert!(switched > 0, "誰も乗り換えない");
            assert_eq!(
                redrawn > 0,
                !same_shift,
                "{first:?}: 引き直した住民 {redrawn} 人"
            );
        }
    }

    /// 工場の夕方と夜の組からオフィスへ乗り換えた住民は、元の夜の時刻のまま出勤せず、次の朝に出る。
    #[test]
    fn night_workers_who_switch_to_an_office_wait_for_the_morning() {
        let mut w = city_with_late_jobs(ZoneKind::Industrial, ZoneKind::Office);
        let office = Shift::of(ZoneKind::Office).leave_home;
        let mut switched = 0;
        across_job_updates(&mut w, |w, _, before, after| {
            let zone = |b: BuildingId| w.buildings().get(b).map(|b| b.zone.kind());
            for (id, was) in before {
                let late = Shift::of_worker(ZoneKind::Industrial, w.seed, *id)
                    != Shift::of(ZoneKind::Industrial);
                let Some(is) = after.get(id) else { continue };
                if !late
                    || was.workplace.and_then(zone) != Some(ZoneKind::Industrial)
                    || is.workplace.and_then(zone) != Some(ZoneKind::Office)
                {
                    continue;
                }
                switched += 1;
                let at = is.schedule.depart_at.expect("出発の時刻がない");
                assert!(
                    (at.0 % TICKS_PER_DAY).abs_diff(office) <= DEPARTURE_SPREAD / 2,
                    "オフィスへ {at:?} に出る"
                );
            }
        });
        assert!(switched > 0, "夕方と夜の組から誰も乗り換えない");
    }
}
