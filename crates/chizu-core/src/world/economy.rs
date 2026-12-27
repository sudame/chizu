//! 財政と人口のマイルストーン。
//!
//! - 収支：住民の賃金（教育の届く家ほど高い）と職場の利益に区画の種類ごとの税率をかけた税収と、共同の駐車場の料金と、街の外へ売った電気から、
//!   道路、施設、鉄道の維持費と、街の政策（[`crate::policy`]）の費用と、借りたお金の利子（[`super::loan`]）を引く。
//!   1 日あたりの見込みを [`World::finances`] で出し、ゲーム内の 1 時間ごとにその 1/24 を所持金に足す。
//!   24 で割り切れない端数は持ち越すので、何時間たっても 1 日あたりの見込みとずれない。
//!   鉄道の運賃は、乗った tick に所持金へ入れる。見込みの運賃の行は直近 24 時間の収入で、1 時間ごとの足し引きには入れない。
//!   所持金は負になってもよい。
//! - マイルストーン：家のある住民の数が段階に届くと、買えるチャンクの枠と使えるもの（[`unlocks`]）が増える。一度届いた段階は人口が減っても戻らない。

use super::{ApplyOutcome, DenyReason, World};
use crate::car_place::CarPlace;
use crate::clock::TICKS_PER_DAY;
use crate::command::{ServiceKind, Zone, ZoneKind};
use crate::environment::Reading;
use crate::network::{SegmentKind, TILE_MM, road_cost_per_tile};
use crate::policy::Policy;
use crate::public_service::{PublicService, QUALITY_MAX};
use crate::rail::bus::{BUS_STOP_UPKEEP_PER_DAY, BUS_UPKEEP_PER_DAY};
use crate::rail::train::TRAIN_UPKEEP_PER_DAY;
use crate::round;
use crate::service::MAX_FACILITY_LEVEL;
use crate::units::Money;

/// 1 日の時間の数。
pub const HOURS_PER_DAY: u64 = 24;

/// ゲーム内の 1 時間の tick 数。
pub const TICKS_PER_HOUR: u64 = TICKS_PER_DAY / HOURS_PER_DAY;

/// 働く住民 1 人の 1 日の賃金の、職場の段階によらない部分。
pub const BASE_WAGE_PER_DAY: i64 = 60;

/// 職場の段階が 1 上がるごとに、1 日の賃金に足す額。
pub const WAGE_PER_LEVEL: i64 = 17;

/// 職場の区画の種類ごとの、働く住民 1 人あたりの 1 日の利益。添え字は [`ZoneKind::index`]。住宅の欄は使わない。
pub const PROFIT_PER_WORKER_PER_DAY: [i64; 4] = [0, 90, 105, 135];

/// 道路の 1 日の維持費の、建設費に対する割合（‰）。
pub const ROAD_UPKEEP_PERMILLE_PER_DAY: i64 = 10;

/// 街の外から買う電気の、供給量 1 あたりの 1 日の値段。
///
/// 発電所の維持費（0.3 ほど）よりずっと高く、買い続ければ 4 日ほどで、同じ量の発電所を建てる費用を超える。
/// 急いで育てたいときや、発電所のお金が貯まるまでのつなぎに向く。
pub const BOUGHT_POWER_PRICE: i64 = 4;

/// 街の外へ売る電気の、1 日に 1 を受け取る量。1 あたり 0.5 になる。
///
/// 発電所の維持費（1 あたり 0.3 ほど）より少し高いだけなので、余りの維持費は戻るが、売るために建てるか
/// 改良しても、費用が戻るまでに 60〜100 日かかる。
pub const SOLD_POWER_PER_MONEY: i64 = 2;

/// 始めたときに買えるチャンクの数。最初から買ってあるチャンクは数えない。
pub const INITIAL_CHUNK_SLOTS: u32 = 6;

/// 人口のマイルストーン。届く人口と、届いたあとに買えるチャンクの数の合計。人口の小さい順に並ぶ。
pub const MILESTONES: [(u64, u32); 10] = [
    (250, 9),
    (600, 13),
    (1_200, 18),
    (2_500, 24),
    (5_000, 31),
    (10_000, 39),
    (20_000, 48),
    (40_000, 58),
    (70_000, 69),
    (100_000, 81),
];

/// マイルストーンに届いたときに 1 度だけ受け取る祝い金。[`MILESTONES`] と同じ並びである。
///
/// 届いたころの 1〜2 日の黒字ほどにする。次に要るもの（施設の改良、土地、大きな施設）の足しになり、待つ時間が縮む。
pub const MILESTONE_REWARDS: [i64; MILESTONES.len()] = [
    10_000, 20_000, 30_000, 50_000, 80_000, 150_000, 300_000, 500_000, 800_000, 1_200_000,
];

/// 表の最後のマイルストーンより先の段階で受け取る祝い金。
pub const MILESTONE_REWARD_STEP: i64 = 1_200_000;

/// 表の最後のマイルストーンより先は、この人口が増えるごとに段階を 1 つ上げる。広さに上限を設けないためである。
pub const MILESTONE_POPULATION_STEP: u64 = 50_000;

/// 表の最後のマイルストーンより先の段階 1 つで増える枠。
pub const MILESTONE_SLOT_STEP: u32 = 12;

/// 段階 `k`（1 から数える）に届く人口。
pub fn milestone_population(k: u32) -> u64 {
    assert!(k > 0, "段階は 1 から数える");
    let last = MILESTONES.len() as u32;
    match MILESTONES.get(k as usize - 1) {
        Some((pop, _)) => *pop,
        None => MILESTONES[MILESTONES.len() - 1]
            .0
            .checked_add(
                u64::from(k - last)
                    .checked_mul(MILESTONE_POPULATION_STEP)
                    .expect("人口があふれた"),
            )
            .expect("人口があふれた"),
    }
}

/// 段階 `k` まで届いたときに買えるチャンクの数の合計。`k` が 0 なら始めたときの枠である。
pub fn chunk_slots(k: u32) -> u32 {
    let last = MILESTONES.len() as u32;
    match k {
        0 => INITIAL_CHUNK_SLOTS,
        _ if k <= last => MILESTONES[k as usize - 1].1,
        _ => (k - last)
            .checked_mul(MILESTONE_SLOT_STEP)
            .and_then(|extra| extra.checked_add(MILESTONES[MILESTONES.len() - 1].1))
            .expect("枠の数があふれた"),
    }
}

/// 段階 `k` まで届いたときに受け取った祝い金の合計。
pub fn milestone_rewards(k: u32) -> i64 {
    let n = (k as usize).min(MILESTONE_REWARDS.len());
    let beyond = i64::from(k) - n as i64;
    MILESTONE_REWARDS[..n].iter().sum::<i64>() + beyond * MILESTONE_REWARD_STEP
}

/// 人口のマイルストーンに届くと使えるようになるもの。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unlock {
    /// 発電所と浄水場を、この段に上げられる。
    FacilityLevel(u8),
    /// 街の政策を入れられる。
    Policy(Policy),
    /// 名所を建てられる。
    Landmark(ServiceKind),
}

/// 使えるようになるものと、そのマイルストーンの段階。段階の小さい順に並ぶ。
///
/// 段階そのものは、使えるものの側の表（[`ServiceKind::level`]、[`Policy::milestone`]、[`ServiceKind::landmark`]）に書いてある。ここは一覧にするだけである。
pub fn unlocks() -> Vec<(u32, Unlock)> {
    let mut out: Vec<(u32, Unlock)> = (2..=MAX_FACILITY_LEVEL)
        .filter_map(|l| {
            let stats = ServiceKind::PowerPlant.level(l)?;
            Some((stats.milestone, Unlock::FacilityLevel(l)))
        })
        .chain(Policy::ALL.map(|p| (p.milestone(), Unlock::Policy(p))))
        .chain(
            ServiceKind::ALL
                .into_iter()
                .filter_map(|k| Some((k.landmark()?.milestone, Unlock::Landmark(k)))),
        )
        .collect();
    out.sort_by_key(|(milestone, _)| *milestone);
    out
}

/// 職場の段階ごとの、働く住民 1 人の 1 日の賃金。
pub fn wage_per_day(level: u8) -> i64 {
    BASE_WAGE_PER_DAY + WAGE_PER_LEVEL * i64::from(level)
}

/// 教育が満足に届く家の住民が、まったく届かない家の住民より多く稼ぐ割合（%）。
pub const SCHOOLED_WAGE_PERCENT: i64 = 50;

/// 1 日あたりの収支の見込み。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Finances {
    /// 区画の種類ごとの税収。住宅は住民の賃金から、ほかは職場の利益から取る。添え字は [`ZoneKind::index`]。
    pub taxes: [Money; 4],
    /// 住宅の税収のうち、教育の届く家の住民がよく稼ぐことで増えた分。`taxes` に含まれている。
    pub schooled_taxes: Money,
    /// 荷の遅れで、店と工場の税収が減った額。`taxes` は、減ったあとの額である。
    pub late_loss: Money,
    /// 共同の駐車場の料金の収入。借りられた枠の数 × 料金である。
    pub parking_fees: Money,
    /// 鉄道の運賃の収入。直近 24 時間に乗った人が払った額である。運賃は乗ったときに所持金に入るので、
    /// 1 時間ごとの足し引きには入れない。
    /// 路線ごとの分は [`crate::Rail::line_finances`] で求める。
    pub fares: Money,
    /// 余った電気を街の外へ売った収入。
    pub sold_power: Money,
    /// 道路の維持費。外部接続の高速道路は含めない。
    pub road_upkeep: Money,
    /// 発電所と浄水場の維持費。添え字は [`ServiceKind::utility_slot`]。
    pub facility_upkeep: [Money; 2],
    /// 共同の駐車場の維持費。
    pub parking_upkeep: Money,
    /// 公園と名所の維持費。
    pub park_upkeep: Money,
    /// 公共サービスの施設の維持費。添え字は [`PublicService::index`]。
    pub public_upkeep: [Money; PublicService::ALL.len()],
    /// 鉄道の維持費。駅の外の線路（建設費の [`ROAD_UPKEEP_PERMILLE_PER_DAY`]）と、駅と、走っている列車の分である。
    pub rail_upkeep: Money,
    /// 入れている街の政策の費用。添え字は [`Policy::index`]。
    pub policies: [Money; Policy::ALL.len()],
    /// 街が借りている額の利子。
    pub loan_interest: Money,
}

impl Finances {
    pub fn income(&self) -> Money {
        self.taxes
            .iter()
            .fold(self.parking_fees + self.fares + self.sold_power, |a, b| {
                a + *b
            })
    }

    pub fn expenses(&self) -> Money {
        self.facility_upkeep
            .iter()
            .chain(&self.public_upkeep)
            .chain(&self.policies)
            .fold(
                self.road_upkeep
                    + self.parking_upkeep
                    + self.park_upkeep
                    + self.rail_upkeep
                    + self.loan_interest,
                |a, b| a + *b,
            )
    }

    /// 収入から支出を引いた額。負なら赤字である。
    pub fn net(&self) -> Money {
        self.income() - self.expenses()
    }
}

fn mul(a: i64, b: i64) -> i64 {
    a.checked_mul(b).expect("収支の計算があふれた")
}

fn add(a: i64, b: i64) -> i64 {
    a.checked_add(b).expect("収支の計算があふれた")
}

/// 低密度の住宅に住む世帯の稼ぎの割合に足す値（%）。
pub const HOUSE_EARNINGS_BONUS: u8 = 30;

/// 地価などの環境が `at` の所にある建物の、稼ぎの割合（%）。地価の高い所ほど稼ぎ、一軒家に住む世帯は集合住宅より稼ぐ。
/// 工業の稼ぎは場所によらない。地価の安い所に置いても損をしない。
pub fn earnings_percent(zone: Zone, at: Reading) -> u8 {
    if zone.kind() == ZoneKind::Industrial {
        return 100;
    }
    let bonus = u8::from(zone == Zone::ResidentialLow) * HOUSE_EARNINGS_BONUS;
    at.earnings_percent() + bonus
}

impl World {
    /// 家のある世帯の、家の稼ぎの割合（[`earnings_percent`]）の平均。
    /// 家のある世帯がいなければ 100 である。
    fn home_earnings_percent(&self) -> i64 {
        let p = &self.population;
        let [sum, housed] = p.sum_households(|h| {
            let home = p.home(h).flatten().and_then(|b| self.buildings.get(b));
            home.map_or([0; 2], |b| {
                let percent = earnings_percent(b.zone, self.environment.at(b.front));
                [u64::from(percent), 1]
            })
        });
        sum.checked_div(housed)
            .map_or(100, |v| i64::try_from(v).expect("割合があふれた"))
    }

    /// 教育で増える賃金の合計。`wages` は、教育がないときの賃金の合計である。
    /// 職場ごとの賃金の差は見ず、職のある住民への教育の届き方の平均で決める。
    fn schooled_wages(&self, wages: i64) -> i64 {
        if !self.uses_public() {
            return 0;
        }
        let p = &self.population;
        let [quality, workers] = p.sum_citizens(|_, row| {
            let home = p.home(row.household).flatten();
            match home.and_then(|b| self.buildings.get(b)) {
                Some(b) if row.workplace.is_some() => {
                    [u64::from(b.public[PublicService::Education.index()]), 1]
                }
                _ => [0; 2],
            }
        });
        let signed = |n: u64| i64::try_from(n).expect("教育の届き方の和があふれた");
        let raised = mul(mul(wages, SCHOOLED_WAGE_PERCENT) / 100, signed(quality));
        raised / mul(signed(workers), i64::from(QUALITY_MAX)).max(1)
    }

    /// いまの街のままで 1 日たったときの収支の見込み。
    ///
    /// 税率を上げた直後は、雇える数を超えて働いている人がまだ職場に残っている。次の職場の見直しで職を失うので、
    /// その人の賃金と利益は数えない。数えると、上げた直後の見込みだけが実際よりずっと多く出る。
    pub fn finances(&self) -> Finances {
        let p = &self.population;
        // 区画の種類ごとの、税をかける前の額（住宅は賃金、ほかは利益）。
        let mut base = [0_i64; 4];
        // そのうち、荷が遅れて減った分。
        let mut late = [0_i64; 4];
        // 雇える数を超えて勤めている住民の分は、賃金も利益も出ない。
        let workers = p.workers_by_building(&self.buildings);
        for (id, b) in self.buildings.iter() {
            let z = b.zone.kind().index();
            let hired = workers.get(id).min(b.workplaces_at(self.tax_permille[z]));
            let hired = i64::try_from(hired).expect("働く住民の数があふれた");
            let r = ZoneKind::Residential.index();
            base[r] = add(base[r], mul(hired, wage_per_day(b.level)));
            let profit = mul(hired, PROFIT_PER_WORKER_PER_DAY[z]);
            let percent = earnings_percent(b.zone, self.environment.at(b.front));
            let percent = i64::from(percent);
            let profit = mul(profit, percent) / 100;
            let lost = mul(profit, i64::from(self.late_loss(id))) / 100;
            base[z] = add(base[z], profit - lost);
            late[z] = add(late[z], lost);
        }
        // 教育の届く家の住民は、賃金が高い。
        let homes = ZoneKind::Residential.index();
        let raised = self.schooled_wages(base[homes]);
        base[homes] = add(base[homes], raised);
        // 学校で増えた分も、地価の割合を受ける。
        let land = self.home_earnings_percent();
        base[homes] = mul(base[homes], land) / 100;
        let raised = mul(raised, land) / 100;
        let wages = base[homes];
        // 名所は、街じゅうの同じ区画の稼ぎを増やす。
        let landmarks = self.facilities.iter().filter_map(|f| f.kind.landmark());
        for (zone, percent) in landmarks.filter_map(|l| l.earnings) {
            for earned in [&mut base[zone.index()], &mut late[zone.index()]] {
                *earned = round::div_floor(mul(*earned, percent), 100);
            }
        }
        let mut f = Finances::default();
        for zone in ZoneKind::ALL {
            let i = zone.index();
            let taxed = mul(base[i], i64::from(self.tax_permille[i]));
            f.taxes[i] = Money(round::div_floor(taxed, 1_000));
            let lost = mul(late[i], i64::from(self.tax_permille[i]));
            f.late_loss = f.late_loss + Money(round::div_floor(lost, 1_000));
        }
        f.schooled_taxes = Money(mul(f.taxes[homes].0, raised) / wages.max(1));
        // 料金が払える上限を超えた世帯は、次の見直しで枠を返すまで料金を払わない。
        f.parking_fees = Money(
            self.car_places
                .iter()
                .filter_map(|(h, place)| match place {
                    CarPlace::Shared(c) => Some((h, c)),
                    CarPlace::Home => None,
                })
                .filter(|(h, c)| self.affords_lot(*c, p.household_money(*h).unwrap_or(Money::ZERO)))
                .fold(0, |sum, (_, c)| add(sum, i64::from(self.lot_fees.of(c)))),
        );
        // 1 マスあたりの建設費 × 長さ（mm）を足してから割り、端数を区間ごとに落とさない。
        let mut road = 0_i64;
        for (id, s) in self.network.segments() {
            let SegmentKind::Road(kind) = s.kind else {
                continue;
            };
            let line = self.network.segment_line(id).expect("区間の線がない");
            road = add(road, mul(road_cost_per_tile(kind).0, line.length().0));
        }
        f.road_upkeep = Money(round::div_ceil(
            mul(road, ROAD_UPKEEP_PERMILLE_PER_DAY),
            mul(TILE_MM, 1_000),
        ));
        let stations = i64::try_from(self.rail.stations().count()).expect("駅の数があふれた");
        let trains = i64::try_from(self.rail.train_count()).expect("列車の数があふれた");
        f.rail_upkeep = Money(add(
            add(
                round::div_ceil(
                    mul(self.rail.track_cost_mm(), ROAD_UPKEEP_PERMILLE_PER_DAY),
                    mul(TILE_MM, 1_000),
                ),
                mul(stations, ServiceKind::Station.upkeep_per_day().0),
            ),
            mul(trains, TRAIN_UPKEEP_PER_DAY.0),
        ));
        // バスの維持費も、公共交通として鉄道と 1 つにまとめる。
        let stops = i64::try_from(self.rail.bus_stops().count()).expect("バス停の数があふれた");
        let buses = i64::try_from(self.rail.buses().count()).expect("バスの数があふれた");
        f.rail_upkeep = Money(add(
            f.rail_upkeep.0,
            add(
                mul(stops, BUS_STOP_UPKEEP_PER_DAY.0),
                mul(buses, BUS_UPKEEP_PER_DAY.0),
            ),
        ));
        f.fares = Money(self.rail.ride_tally().fares_last_day(self.tick));
        for facility in &self.facilities {
            let upkeep = facility.stats().upkeep;
            match facility.kind.utility_slot() {
                Some(i) => f.facility_upkeep[i] = f.facility_upkeep[i] + upkeep,
                None if let Some(p) = facility.kind.public() => {
                    let i = p.service.index();
                    f.public_upkeep[i] = f.public_upkeep[i] + upkeep;
                }
                None if facility.kind.park().is_some() || facility.kind.landmark().is_some() => {
                    f.park_upkeep = f.park_upkeep + upkeep;
                }
                None => f.parking_upkeep = f.parking_upkeep + upkeep,
            }
        }
        f.sold_power = Money(round::div_floor(self.sold_power(), SOLD_POWER_PER_MONEY));
        f.loan_interest = self.loan_interest();
        if self.policies.any() {
            let costs = self.policy_costs();
            for p in Policy::ALL.into_iter().filter(|p| self.policies.is_on(*p)) {
                f.policies[p.index()] = costs[p.index()];
            }
        }
        f
    }

    /// 街の外から買う電気の量。買っていないときは、いま買い始めたときの量である。
    pub fn bought_power(&self) -> i64 {
        let bought = crate::service::bought_power(&self.network, &self.facilities, &self.buildings);
        i64::try_from(bought).expect("買う電気の量があふれた")
    }

    /// 街の外へ売っている電気の量。
    pub fn sold_power(&self) -> i64 {
        let sold = crate::service::sold_power(&self.network, &self.facilities, &self.buildings);
        i64::try_from(sold).expect("売る電気の量があふれた")
    }

    /// 街の外から電気を買っているか。
    pub fn buys_power(&self) -> bool {
        self.policies.is_on(Policy::BuyPower)
    }

    /// 政策ごとの、入れたときの、いまの街での 1 日の費用。入れていなくても答える。添え字は [`Policy::index`]。
    pub fn policy_costs(&self) -> [Money; Policy::ALL.len()] {
        let people = i64::try_from(self.housed_citizens()).expect("住民の数があふれた");
        Policy::ALL.map(|p| match p.cost_per_citizen() {
            Some(cost) => Money(mul(people, cost.0)),
            None => Money(mul(self.bought_power(), BOUGHT_POWER_PRICE)),
        })
    }

    /// 政策を入れるか切る。環境はすぐに求め直す。切るのはいつでもできる。
    pub(super) fn set_policy(&mut self, policy: Policy, on: bool) -> ApplyOutcome {
        if on && self.milestone < policy.milestone() {
            return ApplyOutcome::Denied(DenyReason::NotUnlocked);
        }
        if self.policies.is_on(policy) != on {
            self.policies.set(policy, on);
            if policy == Policy::BuyPower {
                self.update_supply();
            } else {
                self.refresh_environment();
            }
        }
        ApplyOutcome::Applied
    }

    /// 1 日あたりの見込みの 1/24 を所持金に足す。端数は次の時間に持ち越す。
    fn settle_hour(&mut self) {
        let hours = i64::try_from(HOURS_PER_DAY).expect("時間の数があふれた");
        // 運賃は乗ったときに所持金に入れてあるので、見込みからは除く。
        let f = self.finances();
        let total = add(add(f.net().0, -f.fares.0), self.ledger_carry);
        let this_hour = round::div_floor(total, hours);
        self.ledger_carry = total - this_hour * hours;
        self.money = self.money + Money(this_hour);
    }

    /// 届いた人口のマイルストーンの段階。0 ならまだどこにも届いていない。
    pub fn milestone(&self) -> u32 {
        self.milestone
    }

    /// いまの段階と、達成した街の目標で買えるチャンクの数の合計。最初から買ってあるチャンクは数えない。
    pub fn chunk_slots(&self) -> u32 {
        if self.unlimited_land {
            u32::MAX
        } else {
            chunk_slots(self.milestone) + self.goal_slots()
        }
    }

    /// 家のある住民の数。人口のマイルストーンはこの数で見る。
    pub fn housed_citizens(&self) -> u64 {
        let p = &self.population;
        p.household_ids()
            .filter(|h| {
                p.home(*h)
                    .flatten()
                    .is_some_and(|b| self.buildings.get(b).is_some())
            })
            .map(|h| p.members(h).map_or(0, |m| m.len() as u64))
            .sum()
    }

    fn update_milestone(&mut self) {
        let citizens = self.housed_citizens();
        while citizens >= milestone_population(self.milestone + 1) {
            let before = milestone_rewards(self.milestone);
            self.milestone += 1;
            self.money = self.money + Money(milestone_rewards(self.milestone) - before);
        }
    }

    /// ゲーム内の 1 時間ごとの処理。`step` から呼ぶ。
    pub(super) fn update_economy(&mut self) {
        if self.tick.0.is_multiple_of(TICKS_PER_HOUR) {
            self.settle_hour();
            self.update_milestone();
            self.update_goals();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Command, RoadKind, ServiceKind};
    use crate::service::building_demand;
    use crate::tile::{ChunkCoord, TilePos, TileRect};
    use crate::world::people::tests::grown_city;
    use crate::world::people::tests::{city, run_days};

    #[test]
    fn milestones_grow_without_limit() {
        assert_eq!(chunk_slots(0), INITIAL_CHUNK_SLOTS);
        let mut prev = (0, chunk_slots(0));
        for k in 1..30 {
            let now = (milestone_population(k), chunk_slots(k));
            assert!(now.0 > prev.0 && now.1 > prev.1, "段階 {k}");
            prev = now;
        }
        assert_eq!(milestone_population(11), 150_000);
        assert_eq!(chunk_slots(11), 93);
    }

    #[test]
    fn unlocks_match_both_utilities_and_come_in_order() {
        let list = unlocks();
        assert!(list.is_sorted_by_key(|(m, _)| *m));
        for (m, u) in list {
            assert!(m > 0);
            let Unlock::FacilityLevel(l) = u else {
                continue;
            };
            for kind in ServiceKind::UTILITIES {
                assert_eq!(kind.level(l).map(|s| s.milestone), Some(m), "{kind:?}");
            }
        }
    }

    /// 名所は、人口のマイルストーンに届くと街に 1 つだけ建てられ、壊せば建て直せる。
    /// 展望タワーは商業、大学はオフィス、見本市会場は工業の税収を増やし、ほかの区画の税収は変えない。
    #[test]
    fn landmarks_are_unlocked_unique_and_raise_earnings() {
        // 倍率は、画面の EARNINGS（web/src/map/tools.ts）とそろえる。
        let expected = [
            (ServiceKind::ObservationTower, ZoneKind::Commercial, 200),
            (ServiceKind::University, ZoneKind::Office, 300),
            (ServiceKind::ExhibitionHall, ZoneKind::Industrial, 200),
        ];
        let listed: Vec<_> = ServiceKind::ALL
            .into_iter()
            .filter_map(|k| {
                k.landmark()?
                    .earnings
                    .map(|(zone, percent)| (k, zone, percent))
            })
            .collect();
        assert_eq!(listed, expected);
        let grown = grown_city();
        for (kind, zone, percent) in expected {
            check_landmark(grown.clone(), kind, zone, percent);
        }
    }

    /// 地価の高い所の店ほど稼ぐ。工業の稼ぎは、場所によらない。
    #[test]
    fn earnings_depend_on_the_land_except_for_industry() {
        let mut w = grown_city();
        w.refresh_environment();
        let before = w.finances().taxes;
        w.environment = crate::environment::Environment::default();
        let plain = w.finances().taxes;
        let industry = ZoneKind::Industrial.index();
        assert_eq!(before[industry], plain[industry]);
        let shops = ZoneKind::Commercial.index();
        assert!(before[shops] != plain[shops]);
    }

    /// 一軒家に住む世帯は、同じ場所の集合住宅の世帯より稼ぐ。
    #[test]
    fn houses_earn_more_than_flats_on_the_same_land() {
        let at = Reading::default();
        let flat = earnings_percent(Zone::Residential, at);
        assert_eq!(flat, at.earnings_percent());
        assert_eq!(
            earnings_percent(Zone::ResidentialLow, at),
            flat + HOUSE_EARNINGS_BONUS
        );
        assert_eq!(earnings_percent(Zone::Industrial, at), 100);

        let mut w = grown_city();
        let before = w.home_earnings_percent();
        let ids: Vec<_> = w.buildings.iter().map(|(id, _)| id).collect();
        for id in ids {
            let b = w.buildings.get_mut(id).unwrap();
            if b.zone == Zone::Residential {
                b.zone = Zone::ResidentialLow;
            }
        }
        let bonus = i64::from(HOUSE_EARNINGS_BONUS);
        assert_eq!(w.home_earnings_percent(), before + bonus);
    }

    fn check_landmark(mut w: World, kind: ServiceKind, zone: ZoneKind, percent: i64) {
        w.money = Money(10_000_000);
        w.milestone = 0;
        let spot = (-60..60)
            .flat_map(|x| (-60..60).map(move |y| TilePos::new(x, y)))
            .flat_map(|at| [0, 1, 2, 3].map(|rotation| (at, rotation)));
        let build =
            |w: &mut World, at, rotation| w.apply(&Command::PlaceBuilding { kind, at, rotation });
        let first = TilePos::new(0, 0);
        assert_eq!(
            build(&mut w, first, 0),
            ApplyOutcome::Denied(DenyReason::NotUnlocked)
        );
        w.milestone = kind.landmark().unwrap().milestone;
        // 施設を置くと地価も求め直すので、先に求め直しておき、名所の効き目だけを見る。
        w.refresh_environment();
        let accounts = |w: &World| {
            let f = w.finances();
            (f.taxes.map(|t| t.0), f.park_upkeep.0)
        };
        // 建物を潰さない場所を選ぶ。
        let (at, rotation, before) = spot
            .filter(|(at, r)| w.check_service(kind, *at, *r).is_ok())
            .find_map(|(at, r)| {
                let before = accounts(&w);
                let mut trial = w.clone();
                assert_eq!(build(&mut trial, at, r), ApplyOutcome::Applied);
                let kept = trial.buildings().len() == w.buildings().len();
                kept.then_some((at, r, before))
            })
            .expect("建てる場所がない");
        assert!(before.0[zone.index()] > 0);
        assert_eq!(build(&mut w, at, rotation), ApplyOutcome::Applied);
        let after = accounts(&w);
        for z in ZoneKind::ALL {
            let (old, new) = (before.0[z.index()], after.0[z.index()]);
            let times = if z == zone { percent / 100 } else { 1 };
            // 税収は端数を切り捨てるので、前の端数の分だけ増えることがある。
            assert!(
                (times * old..times * (old + 1)).contains(&new),
                "{kind:?} {z:?}"
            );
        }
        assert_eq!(after.1 - before.1, kind.upkeep_per_day().0);
        assert_eq!(
            build(&mut w, first, 0),
            ApplyOutcome::Denied(DenyReason::AlreadyBuilt)
        );
        let bulldoze = Command::Bulldoze {
            area: TileRect::from_corners(at, at),
        };
        assert_eq!(w.apply(&bulldoze), ApplyOutcome::Applied);
        assert_eq!(build(&mut w, at, rotation), ApplyOutcome::Applied);
    }

    /// 発電所と浄水場は、マイルストーンに届いて所持金があれば、同じ敷地のまま 1 段ずつ上げられる。
    #[test]
    fn utilities_level_up_in_place_after_the_milestone() {
        let mut w = World::new_with_money(3, Money(1_000_000));
        let road = Command::BuildRoad {
            from: TilePos::new(0, 0),
            to: TilePos::new(40, 0),
            kind: RoadKind::Medium,
        };
        assert_eq!(w.apply(&road), ApplyOutcome::Applied);
        for (kind, x) in [
            (ServiceKind::PowerPlant, 6),
            (ServiceKind::WaterPump, 12),
            (ServiceKind::SmallPark, 16),
        ] {
            let at = TilePos::new(x, -1);
            let place = Command::PlaceBuilding {
                kind,
                at,
                rotation: 2,
            };
            assert_eq!(w.apply(&place), ApplyOutcome::Applied);
        }
        let up = |w: &mut World, x: i64, y: i64, level: u8| {
            w.apply(&Command::UpgradeFacility {
                at: TilePos::new(x, y),
                level,
            })
        };
        let denied = |w: &mut World, x: i64, y: i64, level: u8, reason| {
            let before = w.clone();
            assert_eq!(up(w, x, y, level), ApplyOutcome::Denied(reason));
            assert_eq!(*w, before);
        };
        let hash = w.state_hash();
        denied(&mut w, 6, -1, 2, DenyReason::NotUnlocked);
        w.milestone = 2;
        // 道路、公園、2 段上は上げられない。
        denied(&mut w, 0, 0, 2, DenyReason::NoFacilityToUpgrade);
        denied(&mut w, 16, -1, 2, DenyReason::NoFacilityToUpgrade);
        denied(&mut w, 6, -1, 3, DenyReason::NoFacilityToUpgrade);
        assert_eq!(up(&mut w, 0, 0, 4), ApplyOutcome::Rejected);
        assert_eq!(up(&mut w, 0, 0, 1), ApplyOutcome::Rejected);

        // 敷地のどのマスでも指せる。
        let plant = w.facilities()[0];
        let area = plant.area;
        let before = w.money();
        assert_eq!(up(&mut w, area.max.x, area.min.y, 2), ApplyOutcome::Applied);
        let two = ServiceKind::PowerPlant.level(2).unwrap();
        assert_eq!(w.money(), before - two.cost);
        assert_eq!(w.facilities()[0].area, area);
        assert_eq!(w.facilities()[0].stats(), two);
        assert_eq!(w.finances().facility_upkeep[0], two.upkeep);
        assert_ne!(w.state_hash(), hash);
        // 同じコマンドがもう 1 度届いても、費用を取らない。
        denied(&mut w, 6, -1, 2, DenyReason::NoFacilityToUpgrade);
        denied(&mut w, 6, -1, 3, DenyReason::NotUnlocked);
        w.milestone = 5;
        w.money = two.cost;
        denied(&mut w, 6, -1, 3, DenyReason::NotEnoughMoney);
        w.money = Money(1_000_000);
        assert_eq!(up(&mut w, 6, -1, 3), ApplyOutcome::Applied);
        denied(&mut w, 6, -1, 3, DenyReason::NoFacilityToUpgrade);
        assert_eq!(up(&mut w, 12, -1, 2), ApplyOutcome::Applied);

        // 段は書き出しに残る。
        let back = World::from_snapshot(&w.to_snapshot()).unwrap();
        assert_eq!(back.facilities()[0].level, 3);
        assert_eq!(back.state_hash(), w.state_hash());
    }

    /// 政策は、マイルストーンに届くと入れられる。入れているあいだ住民の数に応じた費用がかかり、環境がすぐに変わる。
    #[test]
    fn policies_cost_money_per_citizen_and_take_effect_at_once() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 1);
        let set = |w: &mut World, policy, on| w.apply(&Command::SetPolicy { policy, on });
        let clean = Policy::CleanIndustry;
        let before = w.clone();
        assert_eq!(
            set(&mut w, clean, true),
            ApplyOutcome::Denied(DenyReason::NotUnlocked)
        );
        // 入れていないものを切るのは、何も変えない。
        assert_eq!(set(&mut w, clean, false), ApplyOutcome::Applied);
        assert_eq!(w, before);

        w.milestone = clean.milestone();
        // 政策を切り替えると環境を求め直すので、先に求め直しておき、政策の費用だけを比べる。
        w.refresh_environment();
        let (hash, base, version) = (w.state_hash(), w.finances(), w.environment.version());
        assert_eq!(set(&mut w, clean, true), ApplyOutcome::Applied);
        assert_ne!(w.state_hash(), hash);
        assert!(w.environment.version() > version);
        let people = w.housed_citizens() as i64;
        assert!(people > 0);
        let cost = Money(people * clean.cost_per_citizen().unwrap().0);
        let now = w.finances();
        let paid = Policy::ALL.map(|p| if p == clean { cost } else { Money::ZERO });
        assert_eq!(now.policies, paid);
        // 汚染が減ると、住宅の地価が上がって税が増えることがある。税のほかは費用の分だけ減る。
        let spent = |f: &Finances| f.taxes.iter().fold(f.net(), |net, tax| net - *tax);
        assert_eq!(spent(&now), spent(&base) - cost);
        assert!(now.taxes.iter().zip(base.taxes).all(|(n, b)| *n >= b));
        // もう 1 度届いても変わらない。
        let once = w.clone();
        assert_eq!(set(&mut w, clean, true), ApplyOutcome::Applied);
        assert_eq!(w, once);

        let back = World::from_snapshot(&w.to_snapshot()).unwrap();
        assert!(back.policies().is_on(clean));
        assert_eq!(back.state_hash(), w.state_hash());

        // 切れば費用は止まる。
        assert_eq!(set(&mut w, clean, false), ApplyOutcome::Applied);
        assert_eq!(w.finances(), base);
    }

    /// 街の外から電気を買うと、発電所の量まで足りない分が届き、買った量だけ費用がかかる。
    #[test]
    fn bought_power_fills_the_shortage_at_a_price() {
        let mut w = grown_city();
        let demand: u64 = w.buildings().iter().map(|(_, b)| building_demand(b)).sum();
        let own: u64 = w
            .facilities
            .iter()
            .filter(|f| f.kind == ServiceKind::PowerPlant)
            .map(|f| f.stats().capacity)
            .sum();
        assert!(demand < own, "足りているうちは買わない");
        w.milestone = Policy::BuyPower.milestone();
        let set = |w: &mut World, on| {
            let policy = Policy::BuyPower;
            assert_eq!(
                w.apply(&Command::SetPolicy { policy, on }),
                ApplyOutcome::Applied
            );
        };
        let dark = |w: &World| {
            w.buildings()
                .iter()
                .filter(|(_, b)| !b.supply.power)
                .count()
        };
        let base = w.finances();
        set(&mut w, true);
        assert_eq!(w.finances(), base);
        set(&mut w, false);

        // 発電所を減らし、供給量を需要より少し小さくする。
        let one = ServiceKind::PowerPlant.capacity();
        let mut keep = demand / one;
        let own = keep * one;
        assert!(own > 0 && demand > own, "{demand} {own}");
        w.facilities.retain(|f| {
            let stays = f.kind != ServiceKind::PowerPlant || keep > 0;
            keep -= u64::from(stays && f.kind == ServiceKind::PowerPlant);
            stays
        });
        w.update_supply();
        assert!(dark(&w) > 0);
        let base = w.finances();
        set(&mut w, true);
        assert_eq!(dark(&w), 0);
        let cost = Money((demand - own) as i64 * BOUGHT_POWER_PRICE);
        assert_eq!(w.finances().net(), base.net() - cost);
        set(&mut w, false);
        assert!(dark(&w) > 0);
        assert_eq!(w.finances(), base);
    }

    /// 余った電気は、街の需要と同じ量まで外へ売れ、街の外につながっていなければ売れない。
    #[test]
    fn spare_power_is_sold_up_to_the_demand() {
        let mut w = grown_city();
        let demand: u64 = w.buildings().iter().map(|(_, b)| building_demand(b)).sum();
        let own = |w: &World| -> u64 {
            let plants = w.facilities.iter();
            plants
                .filter(|f| f.kind == ServiceKind::PowerPlant)
                .map(|f| f.stats().capacity)
                .sum()
        };
        let spare = own(&w) - demand;
        assert!(spare > 0);
        let sold = i64::try_from(spare.min(demand)).unwrap();
        assert_eq!(w.sold_power(), sold);
        let f = w.finances();
        assert_eq!(f.sold_power.0, sold / SOLD_POWER_PER_MONEY);
        let taxes = f.taxes.iter().fold(Money(0), |a, b| a + *b);
        assert_eq!(f.income(), taxes + f.parking_fees + f.fares + f.sold_power);

        // 発電所をいくら足しても、需要より多くは売れない。
        let plant = w
            .facilities
            .iter()
            .find(|f| f.kind == ServiceKind::PowerPlant)
            .copied()
            .unwrap();
        while own(&w) <= 3 * demand {
            w.facilities.push(plant);
        }
        assert_eq!(w.sold_power(), i64::try_from(demand).unwrap());

        let mut inland = w.clone();
        inland.network.cut_outside();
        assert_eq!(inland.sold_power(), 0);

        // 需要を満たせない街は売らない。
        w.facilities.retain(|f| f.kind != ServiceKind::PowerPlant);
        assert_eq!(w.sold_power(), 0);
    }

    #[test]
    fn roads_and_facilities_cost_upkeep_every_hour() {
        let mut w = World::new(3);
        let road = Command::BuildRoad {
            from: TilePos::new(0, 0),
            to: TilePos::new(40, 0),
            kind: RoadKind::Medium,
        };
        assert_eq!(w.apply(&road), ApplyOutcome::Applied);
        let plant = Command::PlaceBuilding {
            kind: ServiceKind::PowerPlant,
            at: TilePos::new(6, -1),
            rotation: 2,
        };
        assert_eq!(w.apply(&plant), ApplyOutcome::Applied);
        let f = w.finances();
        // 40 マスの中くらいの道路は 18,000 で、その 1% が 1 日の維持費になる。
        assert_eq!(f.road_upkeep, Money(180));
        assert_eq!(f.facility_upkeep, [Money(1_200), Money::ZERO]);
        assert_eq!(f.income(), Money::ZERO);
        assert_eq!(f.net(), Money(-1_380));
        let start = w.money();
        while w.tick().0 < TICKS_PER_HOUR + 1 {
            w.step();
        }
        // k 回精算すると、端数を持ち越すので、ちょうど 1 日の見込みの k/24 だけ減る。
        let after = |k: i64| start + Money(round::div_floor(-1_380 * k, 24));
        // tick 0 と 1 時間めの 2 回の精算が済んでいる。
        assert_eq!(w.money(), after(2));
        run_days(&mut w, 1);
        assert_eq!(w.money(), after(26));
    }

    #[test]
    fn money_keeps_going_below_zero() {
        let mut w = World::new_with_money(3, Money(62_600));
        let road = Command::BuildRoad {
            from: TilePos::new(0, 0),
            to: TilePos::new(10, 0),
            kind: RoadKind::Small,
        };
        assert_eq!(w.apply(&road), ApplyOutcome::Applied);
        let plant = Command::PlaceBuilding {
            kind: ServiceKind::PowerPlant,
            at: TilePos::new(6, -1),
            rotation: 2,
        };
        assert_eq!(w.apply(&plant), ApplyOutcome::Applied);
        assert_eq!(w.money(), Money(100));
        run_days(&mut w, 2);
        assert!(w.money() < Money::ZERO);
        assert_eq!(w.tick().0, 2 * TICKS_PER_DAY);
    }

    /// 人の住む街は税を納め、維持費の大きい街では所持金が減っていく。
    #[test]
    fn taxes_come_in_and_upkeep_drains_money() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        run_days(&mut w, 1);
        let f = w.finances();
        assert!(f.taxes[ZoneKind::Residential.index()] > Money::ZERO);
        assert!(f.taxes[ZoneKind::Industrial.index()] > Money::ZERO);
        assert_eq!(f.taxes[ZoneKind::Office.index()], Money::ZERO);
        assert!(f.net() < Money::ZERO, "{f:?}");
        // 人口の節目の祝い金は、街の収支ではないので除いて比べる
        let own = |w: &World| w.money().0 - milestone_rewards(w.milestone());
        let before = own(&w);
        run_days(&mut w, 1);
        assert!(own(&w) < before);
        // 住宅の税率を倍にすると、住宅の税収が倍近くになる。
        let tax = |w: &World| w.finances().taxes[ZoneKind::Residential.index()].0;
        let low = tax(&w);
        let cmd = Command::SetTaxRate {
            zone: ZoneKind::Residential,
            permille: 200,
        };
        assert_eq!(w.apply(&cmd), ApplyOutcome::Applied);
        assert!(
            (2 * low..=2 * low + 1).contains(&tax(&w)),
            "{low} → {}",
            tax(&w)
        );
    }

    /// 人口がマイルストーンに届くまでは枠を超えて買えず、届くと買えるようになる。
    #[test]
    fn milestones_open_more_chunk_slots() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        assert_eq!(w.milestone(), 0);
        let buy = |w: &mut World, cx: i32| {
            w.apply(&Command::BuyChunk {
                coord: ChunkCoord::new(cx, 0),
            })
        };
        for cx in 2..2 + INITIAL_CHUNK_SLOTS as i32 {
            assert_eq!(buy(&mut w, cx), ApplyOutcome::Applied);
        }
        let next = 2 + INITIAL_CHUNK_SLOTS as i32;
        let before = w.clone();
        assert_eq!(
            buy(&mut w, next),
            ApplyOutcome::Denied(DenyReason::NoChunkSlot)
        );
        assert_eq!(w, before);
        while w.milestone() == 0 {
            w.step();
            assert!(
                w.tick().0 <= 4 * TICKS_PER_DAY,
                "4 日で {} 人",
                w.housed_citizens()
            );
        }
        // 精算の時刻に段階を上げるので、上がった直後は最初の段階の人口をまだ大きくは超えていない。
        assert_eq!(w.milestone(), 1);
        assert!(w.housed_citizens() >= MILESTONES[0].0);
        assert_eq!(w.chunk_slots(), MILESTONES[0].1);
        assert_eq!(buy(&mut w, next), ApplyOutcome::Applied);
    }

    /// 祝い金は段階に届いた時に 1 度だけ入り、同じ段階にいるあいだは入らない。
    #[test]
    fn reaching_a_milestone_pays_once() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        while w.milestone() == 0 {
            w.step();
        }
        let (step, money) = (w.milestone(), w.money());
        w.update_milestone();
        assert_eq!((w.milestone(), w.money()), (step, money));
        w.milestone = 0;
        w.update_milestone();
        assert_eq!(w.money(), money + Money(milestone_rewards(step)));
        assert_eq!(milestone_rewards(0), 0);
        assert_eq!(milestone_rewards(2), 30_000);
        assert_eq!(
            milestone_rewards(12) - milestone_rewards(10),
            2 * MILESTONE_REWARD_STEP
        );
    }

    /// 一度届いた段階は、人口が減っても戻らない。だから祝い金も重ねて入らない。
    #[test]
    fn milestones_stay_after_the_population_falls() {
        let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
        while w.milestone() == 0 {
            w.step();
        }
        let (reached, slots) = (w.milestone(), w.chunk_slots());
        // 区画を消して建物をなくすと、住民はみな家を失う。
        let area = crate::tile::TileRect::from_corners(TilePos::new(-59, 4), TilePos::new(19, 46));
        let clear = Command::PaintZone { area, zone: None };
        assert_eq!(w.apply(&clear), ApplyOutcome::Applied);
        for _ in 0..2 * TICKS_PER_HOUR {
            w.step();
        }
        assert_eq!(w.housed_citizens(), 0);
        assert_eq!((w.milestone(), w.chunk_slots()), (reached, slots));
    }

    #[test]
    #[should_panic(expected = "始めたあとでは決められない")]
    fn unlimited_land_cannot_be_set_after_starting() {
        let mut w = World::new(3);
        w.step();
        let _ = w.with_unlimited_land();
    }
}
