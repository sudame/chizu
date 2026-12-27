//! 幸福度が満点から下がっている理由の内訳。
//!
//! 住民ごとの点数（[`crate::happiness::parts_of`]）が満点から下がった分を理由に分け、重みを付けて足す。
//! いまの状態から求めるので、組ごとの更新で書いた点数とは少しずれることがある。
//! 画面と chizu-cli に出すだけの読み取りで、状態には混ぜない。

use super::World;
use crate::building::Building;
use crate::car_place::CarPlace;
use crate::citizens::{HAPPINESS_MAX, WORKING_AGES};
use crate::command::ZoneKind;
use crate::environment::{ENV_MAX, GREEN_BONUS, NOISE_PENALTY, Reading};
use crate::happiness::{
    CRAMPED_PENALTY, PARKING_CARLESS, SAVINGS_BONUS_MAX, SAVINGS_FOR_FULL_BONUS, SERVICELESS_CAP,
    WEALTH_EMPLOYED, WEALTH_JOBLESS, WEALTH_NOT_WORKING_AGE, WEIGHTS, commute_score, commute_time,
    cramped, harsh_environment, parking_far_penalty, parking_fee_penalty, rent_penalty,
    wealth_score,
};
use crate::id::HouseholdId;
use crate::public_service::{PublicLevels, PublicService, shortfall};
use crate::units::Money;

/// 幸福度の点が満点から下がる理由。値は画面に渡す番号である。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum HappinessCause {
    /// 通勤が、満点の境目（[`crate::happiness::COMMUTE_FULL_SECONDS`]）より長い。
    LongCommute = 0,
    /// 家に電気が届いていない。
    NoPower = 1,
    /// 家に水道が届いていない。
    NoWater = 2,
    /// 世帯が車を置く枠を持てない。
    Carless = 3,
    /// 借りた共同の駐車場が遠い。
    FarParking = 4,
    /// 共同の駐車場の料金が高い。
    ParkingFee = 5,
    /// 働く年齢なのに職がない。
    Jobless = 6,
    /// 働く年齢でない（子どもと高齢者）。
    NotWorkingAge = 7,
    /// 世帯の蓄えが、満点になる額（[`SAVINGS_FOR_FULL_BONUS`]）より少ない。
    LowSavings = 8,
    /// 住宅の税率が基準より高い。低いときは点を上げているので、下がった分は負になる。
    Tax = 9,
    /// 家のまわりの公園の緑が足りない。
    LittleGreen = 10,
    /// 騒音がある。
    Noise = 11,
    /// 汚染がある。
    Pollution = 12,
    /// 求められている医療が、家に十分届いていない。
    LittleHealthcare = 13,
    /// 求められているゴミ処理が、家に十分届いていない。
    LittleGarbage = 14,
    /// 求められている教育が、家に十分届いていない。
    LittleEducation = 15,
    /// 求められている消防が、家に十分届いていない。
    LittleFire = 16,
    /// 求められている警察が、家に十分届いていない。
    LittlePolice = 17,
    /// 子どものいる世帯が、集合住宅を手狭に感じている。
    CrampedHome = 18,
    /// 家が店、オフィス、駅に近く、家賃が重い。
    HighRent = 19,
}

/// [`HappinessCause`] の数。
pub const CAUSES: usize = 20;

/// [`HappinessCause::part`] の、公共サービスの番号。
const PUBLIC_PART: usize = WEIGHTS.len();

/// 1 人の住民の、理由ごとに下がった点。
type Losses = [i64; CAUSES];

impl HappinessCause {
    /// 番号の順に並べたすべての理由。
    pub const ALL: [Self; CAUSES] = [
        Self::LongCommute,
        Self::NoPower,
        Self::NoWater,
        Self::Carless,
        Self::FarParking,
        Self::ParkingFee,
        Self::Jobless,
        Self::NotWorkingAge,
        Self::LowSavings,
        Self::Tax,
        Self::LittleGreen,
        Self::Noise,
        Self::Pollution,
        Self::LittleHealthcare,
        Self::LittleGarbage,
        Self::LittleEducation,
        Self::LittleFire,
        Self::LittlePolice,
        Self::CrampedHome,
        Self::HighRent,
    ];

    /// 画面と chizu-cli に出す名前。
    pub fn name(self) -> &'static str {
        match self {
            Self::LongCommute => "longCommute",
            Self::NoPower => "noPower",
            Self::NoWater => "noWater",
            Self::Carless => "carless",
            Self::FarParking => "farParking",
            Self::ParkingFee => "parkingFee",
            Self::Jobless => "jobless",
            Self::NotWorkingAge => "notWorkingAge",
            Self::LowSavings => "lowSavings",
            Self::Tax => "tax",
            Self::LittleGreen => "littleGreen",
            Self::Noise => "noise",
            Self::Pollution => "pollution",
            Self::LittleHealthcare => "littleHealthcare",
            Self::LittleGarbage => "littleGarbage",
            Self::LittleEducation => "littleEducation",
            Self::LittleFire => "littleFire",
            Self::LittlePolice => "littlePolice",
            Self::CrampedHome => "crampedHome",
            Self::HighRent => "highRent",
        }
    }

    /// この理由で下がる点の番号。通勤、生活サービス、駐車場、暮らし向き、環境は [`WEIGHTS`] の添え字で、公共サービスは 5 である。
    pub fn part(self) -> usize {
        match self {
            Self::LongCommute => 0,
            Self::NoPower | Self::NoWater => 1,
            Self::Carless | Self::FarParking | Self::ParkingFee => 2,
            Self::Jobless
            | Self::NotWorkingAge
            | Self::LowSavings
            | Self::Tax
            | Self::CrampedHome
            | Self::HighRent => 3,
            Self::LittleGreen | Self::Noise | Self::Pollution => 4,
            Self::LittleHealthcare
            | Self::LittleGarbage
            | Self::LittleEducation
            | Self::LittleFire
            | Self::LittlePolice => PUBLIC_PART,
        }
    }

    /// サービス `service` が十分に届いていないことの理由。
    fn of_public(service: PublicService) -> Self {
        match service {
            PublicService::Health => Self::LittleHealthcare,
            PublicService::Garbage => Self::LittleGarbage,
            PublicService::Education => Self::LittleEducation,
            PublicService::Fire => Self::LittleFire,
            PublicService::Police => Self::LittlePolice,
        }
    }
}

/// [`World::happiness_causes`] の 1 つの理由。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CauseEffect {
    /// 街の幸福度の平均を下げている大きさ（1/100 点）。負なら上げている。
    pub centi: i64,
    /// 当てはまる住民の数。
    pub citizens: u64,
}

/// 家のある住民の幸福度が満点から下がっている理由。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HappinessCauses {
    /// 理由ごとの大きさと人数。添え字は [`HappinessCause`] の番号である。
    pub effects: [CauseEffect; CAUSES],
    /// 家のある住民の数。0 なら、理由はどれも 0 で、ほかの時点と比べる意味がない。
    pub housed: u64,
    /// [`HappinessCause::LongCommute`] に当てはまる住民の通勤の時間の平均（移動の秒）。いなければ `None`。
    pub mean_long_commute: Option<u64>,
}

impl HappinessCauses {
    pub fn of(&self, cause: HappinessCause) -> CauseEffect {
        self.effects[cause as usize]
    }
}

fn set(l: &mut Losses, cause: HappinessCause, v: i64) {
    l[cause as usize] = v;
}

/// 電気と水道で下がった点。
fn service_losses(l: &mut Losses, home: &Building) {
    let half = i64::from(HAPPINESS_MAX / 2);
    let rest = i64::from(HAPPINESS_MAX) - half;
    set(
        l,
        HappinessCause::NoPower,
        i64::from(!home.supply.power) * half,
    );
    set(
        l,
        HappinessCause::NoWater,
        i64::from(!home.supply.water) * rest,
    );
}

/// 暮らし向きで下がった点。職と蓄えの分を先に取り、残りを税率の分とする。点が 0 か満点で止まったときは、
/// 税率の分が縮む。
fn wealth_losses(l: &mut Losses, age: u8, employed: bool, savings: Money, tax_permille: u16) {
    let down = i64::from(HAPPINESS_MAX - wealth_score(age, employed, savings, tax_permille));
    let job = if !WORKING_AGES.contains(&age) {
        let v = WEALTH_EMPLOYED - WEALTH_NOT_WORKING_AGE;
        set(l, HappinessCause::NotWorkingAge, v);
        v
    } else if !employed {
        let v = WEALTH_EMPLOYED - WEALTH_JOBLESS;
        set(l, HappinessCause::Jobless, v);
        v
    } else {
        0
    };
    let saved = savings.0.clamp(0, SAVINGS_FOR_FULL_BONUS.0);
    let bonus = crate::round::div_floor(saved * SAVINGS_BONUS_MAX, SAVINGS_FOR_FULL_BONUS.0);
    let poor = SAVINGS_BONUS_MAX - bonus;
    set(l, HappinessCause::LowSavings, poor);
    set(l, HappinessCause::Tax, down - job - poor);
}

/// 環境で下がった点。満点は緑が最大で騒音も汚染もない所なので、緑と騒音の分を先に取り、残りを汚染の分とする。
fn environment_losses(l: &mut Losses, r: Reading) {
    let share = |v: u8, full: i32| i64::from(i32::from(v) * full / i32::from(ENV_MAX));
    let down = i64::from(HAPPINESS_MAX - r.score());
    let green = i64::from(GREEN_BONUS) - share(r.green, GREEN_BONUS);
    let noise = share(r.noise, NOISE_PENALTY);
    set(l, HappinessCause::LittleGreen, green);
    set(l, HappinessCause::Noise, noise);
    set(l, HappinessCause::Pollution, down - green - noise);
}

/// 公共サービスで下がった点。サービスごとの足りない割合（%）に、満額で下がる点をかけた値で持つ。
fn public_losses(l: &mut Losses, need: PublicLevels, home: &Building) {
    for s in PublicService::ALL {
        let i = s.index();
        let lack = shortfall(need[i], home.public[i]) * u64::from(s.weight());
        set(l, HappinessCause::of_public(s), lack.cast_signed());
    }
}

/// 下がった点に重みを付ける。電気か水道が欠けて幸福度が上限（[`crate::happiness::total`]）で止まった分は、
/// 欠けているものに分けて足す。答えの和は、幸福度が満点から下がった分に重みの和を掛けたものになる。
fn weigh(l: &Losses) -> Losses {
    let mut out = *l;
    for (cause, v) in HappinessCause::ALL.into_iter().zip(&mut out) {
        // 公共サービスの分は、上限で止めたあとに引くので、下で足す。
        *v *= WEIGHTS.get(cause.part()).map_or(0, |w| w.cast_signed());
    }
    let (power, water) = (
        l[HappinessCause::NoPower as usize],
        l[HappinessCause::NoWater as usize],
    );
    let lack = power + water;
    if lack > 0 {
        let max = i64::from(HAPPINESS_MAX);
        let full = WEIGHTS.iter().sum::<u64>().cast_signed();
        let capped = (max - i64::from(SERVICELESS_CAP)) * lack / max * full;
        let over = (capped - out.iter().sum::<i64>()).max(0);
        let to_power = over * power / lack;
        out[HappinessCause::NoPower as usize] += to_power;
        out[HappinessCause::NoWater as usize] += over - to_power;
    }
    let full = WEIGHTS.iter().sum::<u64>().cast_signed();
    for (cause, v) in HappinessCause::ALL.into_iter().zip(l) {
        if cause.part() == PUBLIC_PART {
            out[cause as usize] = v * full / i64::from(HAPPINESS_MAX);
        }
    }
    // 環境のひどく悪い家で引く分は、騒音と汚染に分けて足す。幸福度は 0 で止まるので、止まった先の分は足さない。
    let (green, noise, pollution) = (
        l[HappinessCause::LittleGreen as usize],
        l[HappinessCause::Noise as usize],
        l[HappinessCause::Pollution as usize],
    );
    let score = i64::from(HAPPINESS_MAX) - green - noise - pollution;
    let harsh = harsh_environment(u8::try_from(score).expect("環境の点が範囲の外にある"));
    if harsh > 0 {
        let room = (full * i64::from(HAPPINESS_MAX) - out.iter().sum::<i64>()).max(0);
        let extra = (harsh.cast_signed() * full / 100).min(room);
        let to_noise = extra * noise / (noise + pollution);
        out[HappinessCause::Noise as usize] += to_noise;
        out[HappinessCause::Pollution as usize] += extra - to_noise;
    }
    out
}

impl World {
    /// 世帯の全員に同じだけ効く、電気と水道、駐車場、環境で下がった点。
    fn household_losses(&self, household: HouseholdId, home: &Building, savings: Money) -> Losses {
        let mut l = [0; CAUSES];
        service_losses(&mut l, home);
        match self.car_places.get(household) {
            Some(CarPlace::Home) => {}
            Some(CarPlace::Shared(corner)) => {
                let lot = self
                    .facilities
                    .iter()
                    .find(|f| f.kind.is_parking() && f.area.min == corner);
                let far = lot.map_or(0, |f| parking_far_penalty(home.front, f.front));
                let fee = parking_fee_penalty(self.lot_fees.of(corner), savings);
                set(&mut l, HappinessCause::FarParking, far.cast_signed());
                set(&mut l, HappinessCause::ParkingFee, fee.cast_signed());
            }
            // 車を持たない世帯は、枠がなくても困らない（`household_parking` と同じ）。
            None if !self.owns_car(household) => {}
            None => set(
                &mut l,
                HappinessCause::Carless,
                i64::from(HAPPINESS_MAX - PARKING_CARLESS),
            ),
        }
        environment_losses(&mut l, self.environment.at(home.front));
        public_losses(&mut l, self.public.need, home);
        l
    }

    /// 家のある住民の幸福度が、何でどれだけ下がっているか。すべての理由の和は、端数を除いて、
    /// 満点から街の幸福度の平均を引いた値になる。家のある住民がいなければ、すべて 0 である。
    pub fn happiness_causes(&self) -> HappinessCauses {
        let p = &self.population;
        let tax = self.tax_permille[ZoneKind::Residential.index()];
        let mut sums = [0_i64; CAUSES];
        let mut out = HappinessCauses::default();
        let (mut housed, mut late, mut commuting) = (0_i64, 0_u64, 0_u64);
        for h in p.household_ids() {
            let Some(home) = p.home(h).flatten().and_then(|b| self.buildings.get(b)) else {
                continue;
            };
            let savings = p.household_money(h).unwrap_or(Money::ZERO);
            let shared = self.household_losses(h, home, savings);
            let small = u8::from(cramped(p, h, home)) * CRAMPED_PENALTY;
            let small = self.policies.housing_loss(small);
            let rent = rent_penalty(home.zone, self.environment.at(home.front), savings);
            let rent = self.policies.housing_loss(rent);
            for id in p.members(h).unwrap_or_default() {
                let row = p.citizen(*id).expect("いる住民の行がない");
                let work = row.workplace.and_then(|b| self.buildings.get(b));
                let mut l = shared;
                if let Some(work) = work {
                    let t = commute_time(&row, home, work);
                    let down = i64::from(HAPPINESS_MAX - commute_score(t));
                    if down > 0 {
                        late += 1;
                        commuting += t;
                    }
                    set(&mut l, HappinessCause::LongCommute, down);
                }
                wealth_losses(&mut l, row.age, work.is_some(), savings, tax);
                // 点は 0 で止まるので、手狭と家賃の分は、残っている点までにする。
                let left = wealth_score(row.age, work.is_some(), savings, tax);
                let small = small.min(left);
                let rent = rent.min(left - small);
                set(&mut l, HappinessCause::CrampedHome, i64::from(small));
                set(&mut l, HappinessCause::HighRent, i64::from(rent));
                for ((sum, effect), v) in sums.iter_mut().zip(&mut out.effects).zip(weigh(&l)) {
                    *sum += v;
                    effect.citizens += u64::from(v != 0);
                }
                housed += 1;
            }
        }
        if housed > 0 {
            let full = WEIGHTS.iter().sum::<u64>().cast_signed();
            for (effect, sum) in out.effects.iter_mut().zip(sums) {
                effect.centi = sum * 100 / (full * housed);
            }
        }
        out.housed = housed.cast_unsigned();
        out.mean_long_commute = commuting.checked_div(late);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::citizens::HappinessParts;
    use crate::happiness::{CitizenContext, parts_of, total};
    use crate::world::people::tests::{city, run_days};

    fn by_part(l: &Losses) -> [i64; 6] {
        let mut out = [0; 6];
        for (cause, v) in HappinessCause::ALL.into_iter().zip(l) {
            out[cause.part()] += v;
        }
        out
    }

    #[test]
    fn the_numbers_follow_the_order() {
        for (i, cause) in HappinessCause::ALL.into_iter().enumerate() {
            assert_eq!(cause as usize, i);
        }
    }

    /// 職、蓄え、税率のどの組み合わせでも、理由に分けた和が、暮らし向きの点の下がった分と同じになる。
    #[test]
    fn wealth_losses_add_up_to_the_score() {
        for age in [8, 30, 80] {
            for employed in [false, true] {
                for savings in [-5, 0, 33_333, 100_000, 250_000] {
                    for tax in [0, 50, 100, 101, 150, 300] {
                        let mut l = [0; CAUSES];
                        wealth_losses(&mut l, age, employed, Money(savings), tax);
                        let score = wealth_score(age, employed, Money(savings), tax);
                        assert_eq!(by_part(&l)[3], i64::from(100 - score));
                        let by_tax = l[HappinessCause::Tax as usize];
                        assert!(if tax > 100 { by_tax >= 0 } else { by_tax <= 0 });
                    }
                }
            }
        }
    }

    #[test]
    fn environment_losses_add_up_to_the_score() {
        for noise in [0, 33, 100] {
            for pollution in [0, 33, 100] {
                for green in [0, 33, 100] {
                    let r = Reading {
                        noise,
                        pollution,
                        green,
                        bustle: 0,
                    };
                    let mut l = [0; CAUSES];
                    environment_losses(&mut l, r);
                    assert_eq!(by_part(&l)[4], i64::from(100 - r.score()), "{r:?}");
                    assert!(l.iter().all(|v| *v >= 0), "{r:?} {l:?}");
                }
            }
        }
    }

    /// 電気や水道が欠けて上限で止まるときも、環境がひどく悪くて 0 で止まるときも、重みを付けた和が幸福度の下がった分と同じになる。
    #[test]
    fn weighed_losses_add_up_to_the_happiness() {
        for (power, water) in [(0, 0), (50, 0), (0, 50), (50, 50)] {
            for commute in [0, 40, 100] {
                for poor in [0, 40, 100] {
                    for [green, noise, pollution] in [
                        [0, 0, 0],
                        [40, 0, 0],
                        [40, 10, 25],
                        [40, 35, 0],
                        [40, 35, 25],
                    ] {
                        let mut l = [0; CAUSES];
                        set(&mut l, HappinessCause::LongCommute, commute);
                        set(&mut l, HappinessCause::NoPower, power);
                        set(&mut l, HappinessCause::NoWater, water);
                        set(&mut l, HappinessCause::LowSavings, poor);
                        set(&mut l, HappinessCause::LittleGreen, green);
                        set(&mut l, HappinessCause::Noise, noise);
                        set(&mut l, HappinessCause::Pollution, pollution);
                        let [c, s, p, w, e, _] = by_part(&l).map(|v| (100 - v) as u8);
                        let want = total(HappinessParts {
                            commute: c,
                            services: s,
                            parking: p,
                            wealth: w,
                            environment: e,
                            public: 100,
                        });
                        let sum: i64 = weigh(&l).iter().sum();
                        // 幸福度は端数を切り捨てる
                        assert_eq!((1200 - sum) / 12, i64::from(want), "{l:?}");
                    }
                }
            }
        }
    }

    /// 動いている街でも、理由の和が、住民ごとに点数を出し直した幸福度の平均と合う。
    fn causes_explain_the_happiness(aid: bool) {
        let mut w = city(&[
            ZoneKind::Residential,
            ZoneKind::Commercial,
            ZoneKind::Industrial,
        ]);
        run_days(&mut w, 3);
        w.tax_permille[ZoneKind::Residential.index()] = 130;
        w.policies.set(crate::policy::Policy::HousingAid, aid);
        let ctx = CitizenContext {
            seed: w.seed,
            tick: w.tick,
            population: &w.population,
            buildings: &w.buildings,
            tax_permille: w.tax_permille,
            car_places: &w.car_places,
            facilities: &w.facilities,
            lot_fees: &w.lot_fees,
            environment: &w.environment,
            public_need: w.public.need,
            policies: w.policies,
        };
        let p = &w.population;
        let (mut points, mut housed, mut jobless, mut dark) = ([0_i64; 5], 0, 0, 0);
        let (mut centi, mut harsh) = (0_i64, 0_i64);
        for id in p.citizen_ids() {
            let row = p.citizen(id).unwrap();
            let home = p.home(row.household).flatten();
            let Some(home) = home.and_then(|b| w.buildings.get(b)) else {
                continue;
            };
            let h = parts_of(&ctx, &row);
            let parts = [h.commute, h.services, h.parking, h.wealth, h.environment];
            for (sum, v) in points.iter_mut().zip(parts) {
                *sum += i64::from(100 - v);
            }
            centi += 100 * i64::from(100 - total(h));
            harsh += harsh_environment(h.environment).cast_signed();
            housed += 1;
            jobless += u64::from(WORKING_AGES.contains(&row.age) && row.workplace.is_none());
            dark += u64::from(!home.supply.power);
        }
        assert!(housed > 0);
        let causes = w.happiness_causes();
        let sum: i64 = causes.effects.iter().map(|e| e.centi).sum();
        // 住民ごとの切り捨てで、平均は 1 点未満だけずれる
        assert!(
            (sum - centi / housed).abs() <= 100,
            "{sum} {}",
            centi / housed
        );
        assert_eq!(causes.of(HappinessCause::Jobless).citizens, jobless);
        assert_eq!(causes.of(HappinessCause::NoPower).citizens, dark);
        assert!(causes.of(HappinessCause::Tax).centi > 0);
        // 店のそばの家は家賃が重い
        assert!(causes.of(HappinessCause::HighRent).centi > 0);
        // この街の住宅はみな集合住宅なので、子どものいる世帯の全員が手狭に感じる。暮らし向きの点がもとから 0 の人は、
        // それより下がらないので数えない。
        let families = p.citizen_ids().filter(|id| {
            let row = p.citizen(*id).unwrap();
            let h = row.household;
            let savings = p.household_money(h).unwrap();
            let tax = w.tax_permille[ZoneKind::Residential.index()];
            p.home(h).flatten().is_some()
                && crate::happiness::has_children(p, h)
                && wealth_score(row.age, row.workplace.is_some(), savings, tax) > 0
        });
        let cramped = causes.of(HappinessCause::CrampedHome);
        assert!(cramped.citizens > 0 && cramped.centi > 0);
        assert_eq!(cramped.citizens, families.count() as u64);
        assert_eq!(causes.housed.cast_signed(), housed);
        // 平均は、点の下がった人だけで取る
        assert!(
            causes
                .mean_long_commute
                .is_none_or(|t| t > crate::happiness::COMMUTE_FULL_SECONDS)
        );
        assert_eq!(
            causes.mean_long_commute.is_some(),
            causes.of(HappinessCause::LongCommute).citizens > 0
        );
        // 上限で止まらない点は、点ごとの和も合う
        for part in [0, 2, 3, 4] {
            let got: i64 = HappinessCause::ALL
                .into_iter()
                .filter(|c| c.part() == part)
                .map(|c| causes.of(c).centi)
                .sum();
            let mut want = points[part] * WEIGHTS[part].cast_signed() * 100 / (12 * housed);
            if part == 4 {
                want += harsh / housed;
            }
            assert!((got - want).abs() <= 4, "{part} {got} {want}");
        }
    }

    #[test]
    fn causes_explain_the_happiness_of_a_running_city() {
        causes_explain_the_happiness(false);
    }

    #[test]
    fn causes_explain_the_happiness_with_housing_aid() {
        causes_explain_the_happiness(true);
    }

    #[test]
    fn an_empty_city_has_no_causes() {
        assert_eq!(World::new(0).happiness_causes(), HappinessCauses::default());
    }
}
