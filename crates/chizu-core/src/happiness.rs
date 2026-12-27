//! 住民の幸福度。
//!
//! 住民ごとに通勤・生活サービス・駐車場・暮らし向き・環境・公共サービスの 6 つの点数（`0..=HAPPINESS_MAX`）を持ち、組ごとの更新で
//! [`update_citizen`] が書き直す。初めの 5 つを重みを付けて足し、生活サービスに応じた上限で抑え、
//! 公共サービスの足りない分と、環境のひどく悪い分（[`harsh_environment`]）を引いたものを幸福度とする
//! （[`total`]）。
//! - 通勤：家を出てから職場に着くまでにかかった時間を均した値（[`CitizenRow::commute`]）。歩きも車も、
//!   待ちや渋滞を含めて同じ物差しで測る。いまの家と職場でまだ着いたことがなければ、[`commute_seconds`] で
//!   直線距離から見積もる。
//! - 生活サービス：家に電気と水道が届いているか。
//! - 駐車場：世帯が車を置く枠を持てたか、借りた共同の駐車場が遠くないか、料金が高くないか（[`parking_score`]）。
//! - 暮らし向き：職があるか（働く年齢でなければ問わない）、世帯の蓄え、住宅の税率、子どものいる世帯には手狭な家か（[`cramped`]）、家賃（[`rent_penalty`]）。
//! - 環境：家のまわりの騒音と汚染、公園の緑（[`Reading::score`](crate::environment::Reading::score)）。
//! - 公共サービス：街の大きさに応じて求められるサービスが、家に届いているか（[`crate::public_service::score`]）。

use crate::building::{Building, Buildings};
use crate::car_place::{CarPlace, CarPlaces, LotFees, fee_cap, owns_car};
use crate::citizens::{
    CitizenChange, CitizenRow, HAPPINESS_MAX, HappinessParts, Population, WORKING_AGES,
};
use crate::command::{Density, Zone, ZoneKind};
use crate::environment::{CLEAN_SCORE, Environment, Reading};
use crate::id::{CitizenId, HouseholdId};
use crate::network::TILE_MM;
use crate::policy::Policies;
use crate::public_service::{self, PUBLIC_WEIGHT, PublicLevels};
use crate::round;
use crate::service::Facility;
use crate::tile::TilePos;
use crate::units::{Money, Tick};

/// 直線距離で見積もるときの、家から職場までの速さ（mm/秒）。道なりの遠回り、歩き、待ち、渋滞を込みにした値で、
/// 測った街の住民ごとの「直線距離 ÷ 測った通勤の時間」の中央値に合わせてある（`docs/design.md` の 1.6）。
pub const STRAIGHT_LINE_MM_PER_SECOND: u64 = 1_000;

/// この時間（移動の秒）までの通勤は満点にする。時計では 60 分にあたる（1 tick が移動の 1 秒、時計の 12 秒）。
/// 測った街では、混んでいない街の通勤の中央値がこのあたりにある（`docs/design.md` の 1.6）。
pub const COMMUTE_FULL_SECONDS: u64 = 300;

/// この時間（移動の秒）以上の通勤は 0 点にする。時計では 3 時間にあたり、2 時間で半分になる。
/// 混んだ街では、通勤の長い 1 割の人がこのあたりにいる。
pub const COMMUTE_ZERO_SECONDS: u64 = 900;

/// 暮らし向きの基準になる住宅の税率（‰）。これより高いと点数が下がり、低いと上がる。
pub const REFERENCE_TAX_PERMILLE: i64 = 100;

/// 暮らし向きの点数の、職のある住民の値。基準の税率で、蓄えのないときの値である。
pub const WEALTH_EMPLOYED: i64 = 60;

/// 暮らし向きの点数の、働く年齢でない住民の値。
pub const WEALTH_NOT_WORKING_AGE: i64 = 50;

/// 暮らし向きの点数の、職のない働く年齢の住民の値。
pub const WEALTH_JOBLESS: i64 = 0;

/// 世帯の蓄えで暮らし向きの点数に足す値の上限。蓄えに比例して足し、[`SAVINGS_FOR_FULL_BONUS`] で上限に届く。
/// 蓄えで点数がばらつくので、税率を上げたときに全員が同時に出ていく境目を越えない。
pub const SAVINGS_BONUS_MAX: i64 = 40;

/// 暮らし向きの点数に [`SAVINGS_BONUS_MAX`] を足す蓄え。
pub const SAVINGS_FOR_FULL_BONUS: Money = Money(100_000);

/// 子どものいる世帯が集合住宅に住むときに、暮らし向きの点数から引く値。
pub const CRAMPED_PENALTY: u8 = 8;

/// 家賃が暮らし向きの点数を下げない、にぎわいの上限。
pub const RENT_FREE_BUSTLE: u8 = 20;

/// 蓄えのない世帯が、一軒家で、にぎわいが [`RENT_FREE_BUSTLE`] を超えた分の何 % だけ、暮らし向きの点数を下げるか。
pub const HOUSE_RENT_PERCENT: i64 = 50;

/// 集合住宅での [`HOUSE_RENT_PERCENT`]。
pub const APARTMENT_RENT_PERCENT: i64 = 12;

/// 幸福度を足すときの、通勤・生活サービス・駐車場・暮らし向き・環境の重み。渋滞を直す手が幸福度に効くよう、
/// 通勤を暮らし向きの次に重くする。暮らし向きは全体の半分にして、税率の効きを保つ（`docs/design.md` の 1.6）。
pub const WEIGHTS: [u64; 5] = [3, 1, 1, 6, 1];

/// 環境の点がこれより低い家は、暮らすのに向かない所とみなし、[`harsh_environment`] を幸福度から引く。
/// 静かな住宅地（60 点）は当たらず、工業や発電所のすぐ近くが当たる。車がとくに多い道路の脇も、緑がなければ
/// 20 点台まで下がり、少し当たる。
pub const HARSH_ENVIRONMENT_BELOW: u8 = 35;

/// 環境の点が [`HARSH_ENVIRONMENT_BELOW`] を 1 点下回るごとに、幸福度から引く点の百分率。
pub const HARSH_ENVIRONMENT_PERCENT: u64 = 40;

/// 共同の駐車場を借りたいのに枠がない（車を持てない）世帯の駐車場の点数。0 にしないのは、歩くことで
/// 通勤の点がすでに下がるためである。
pub const PARKING_CARLESS: u8 = 30;

/// 借りた共同の駐車場がこのマス数より近ければ、遠さで点数を下げない。家の出入口のマスから駐車場の正面のマスまでの直線である。
pub const PARKING_NEAR_TILES: u64 = 8;

/// 借りた共同の駐車場が借りる範囲の端（[`crate::car_place::SHARED_LOT_RADIUS`]）にあるときに下げる点数。
pub const PARKING_FAR_PENALTY: u64 = 40;

/// 料金が世帯の払える上限（[`fee_cap`]）に届いたときに下げる点数。
pub const PARKING_FEE_PENALTY: u64 = 30;

/// 電気も水道も届かない住民の幸福度の上限。出ていく境目（[`crate::world::people::LEAVE_BELOW`]）より低くしてある。
pub const SERVICELESS_CAP: u8 = 40;

/// 組ごとの更新で、住民 1 人の点数を求めるのに読むもの。
pub struct CitizenContext<'a> {
    pub seed: u64,
    pub tick: Tick,
    pub population: &'a Population,
    pub buildings: &'a Buildings,
    /// 区画の種類ごとの税率（‰）。添え字は [`ZoneKind::index`]。
    pub tax_permille: [u16; 4],
    /// 世帯ごとの車を置く枠。
    pub car_places: &'a CarPlaces,
    /// 置いてある施設。借りた共同の駐車場の正面のマスを引く。
    pub facilities: &'a [Facility],
    /// 共同の駐車場の料金（1 日）。
    pub lot_fees: &'a LotFees,
    /// 街の環境。
    pub environment: &'a Environment,
    /// 公共サービスの、求められている割合。
    pub public_need: PublicLevels,
    /// 入れている政策。
    pub policies: Policies,
}

/// 家から職場までの所要時間（秒）の見積もり。まだ通勤していない住民に使う。出入口のマスの直線距離を [`STRAIGHT_LINE_MM_PER_SECOND`] で割る。
pub fn commute_seconds(home: &Building, work: &Building) -> u64 {
    let dx = u128::from(home.front.x.abs_diff(work.front.x));
    let dy = u128::from(home.front.y.abs_diff(work.front.y));
    let tiles = (dx * dx + dy * dy).isqrt();
    let mm = tiles * u128::from(TILE_MM.unsigned_abs());
    u64::try_from(mm / u128::from(STRAIGHT_LINE_MM_PER_SECOND)).unwrap_or(u64::MAX)
}

/// 住民 `row` の通勤の時間（移動の秒）。測った値を均したものがあればそれを、なければ [`commute_seconds`] の
/// 見積もりを使う。`home` と `work` は、その住民の家と職場である。
pub fn commute_time(row: &CitizenRow, home: &Building, work: &Building) -> u64 {
    row.commute
        .map_or_else(|| commute_seconds(home, work), u64::from)
}

/// 通勤の点数。[`COMMUTE_FULL_SECONDS`] までは満点で、[`COMMUTE_ZERO_SECONDS`] で 0 点になるまで一様に下がる。
pub fn commute_score(seconds: u64) -> u8 {
    let max = u64::from(HAPPINESS_MAX);
    let over = seconds.saturating_sub(COMMUTE_FULL_SECONDS);
    let span = COMMUTE_ZERO_SECONDS - COMMUTE_FULL_SECONDS;
    (max - (over.min(span) * max / span)) as u8
}

/// 暮らし向きの点数。職と世帯の蓄えで決め、税率は基準との差 1‰ ごとに 0.4 点動かす。
/// 基準の上と下で同じ強さから始めて、税率を少しずつ動かしたときの効き方が段にならないようにする。
/// 基準より高いときは、差の 2 乗の 500 分の 1 をさらに引く。上げるほど 1% の重みが増す。
pub fn wealth_score(age: u8, employed: bool, savings: Money, tax_permille: u16) -> u8 {
    let base = if !WORKING_AGES.contains(&age) {
        WEALTH_NOT_WORKING_AGE
    } else if employed {
        WEALTH_EMPLOYED
    } else {
        WEALTH_JOBLESS
    };
    let saved = savings.0.clamp(0, SAVINGS_FOR_FULL_BONUS.0);
    let bonus = round::div_floor(saved * SAVINGS_BONUS_MAX, SAVINGS_FOR_FULL_BONUS.0);
    let diff = REFERENCE_TAX_PERMILLE - i64::from(tax_permille);
    let over = diff.min(0);
    let shift = round::div_floor(diff * 200 - over * over, 500);
    (base + bonus + shift).clamp(0, i64::from(HAPPINESS_MAX)) as u8
}

/// 借りた共同の駐車場の遠さで下げる点数。家の出入口のマス `home` から駐車場の正面のマス `lot` までの直線が
/// [`PARKING_NEAR_TILES`] までは 0 で、借りる範囲の端で [`PARKING_FAR_PENALTY`] になるまで一様に増やす。
pub fn parking_far_penalty(home: TilePos, lot: TilePos) -> u64 {
    let d = |p: i64, q: i64| u128::from(p.abs_diff(q));
    let (dx, dy) = (d(home.x, lot.x), d(home.y, lot.y));
    let tiles = u64::try_from((dx * dx + dy * dy).isqrt()).unwrap_or(u64::MAX);
    let radius = crate::car_place::SHARED_LOT_RADIUS;
    let over = tiles.saturating_sub(PARKING_NEAR_TILES);
    let span = radius - PARKING_NEAR_TILES;
    over.min(span) * PARKING_FAR_PENALTY / span
}

/// 共同の駐車場の料金の高さで下げる点数。料金 `fee` が 0 なら 0 で、蓄え `savings` の世帯が払える上限
/// （[`fee_cap`]）で [`PARKING_FEE_PENALTY`] になるまで一様に増やす。
/// 上限を超えた世帯は 1 日 1 回の見直しで枠を返すが、それまでは上限と同じだけ下げる。
pub fn parking_fee_penalty(fee: u16, savings: Money) -> u64 {
    let fee = u64::from(fee);
    let cap = u64::try_from(fee_cap(savings)).expect("払える上限は正の値");
    if fee >= cap {
        return PARKING_FEE_PENALTY;
    }
    fee * PARKING_FEE_PENALTY / cap
}

/// 駐車場の点数。自宅の枠があれば満点、共同の駐車場を借りていれば満点から遠さと高さを引き、
/// 枠がなければ（車を持てなければ） [`PARKING_CARLESS`] である。`place` は世帯の枠、`home` は家の出入口のマス、
/// `lot` は借りた共同の駐車場の正面のマス（借りていなければ `None`）である。
pub fn parking_score(
    place: Option<CarPlace>,
    home: TilePos,
    lot: Option<TilePos>,
    fee: u16,
    savings: Money,
) -> u8 {
    match place {
        Some(CarPlace::Home) => HAPPINESS_MAX,
        Some(CarPlace::Shared(_)) => {
            // 借りた駐車場は取り壊すと枠も返すので、`lot` はいつもある。なければ遠さは数えない。
            let far = lot.map_or(0, |l| parking_far_penalty(home, l));
            let down = far + parking_fee_penalty(fee, savings);
            u64::from(HAPPINESS_MAX).saturating_sub(down) as u8
        }
        None => PARKING_CARLESS,
    }
}

/// 初めの 5 つの点数を [`WEIGHTS`] で重みを付けて平均した幸福度（`0..=HAPPINESS_MAX`）。
///
/// 生活サービスの点数に応じて上限を設け、0 点なら [`SERVICELESS_CAP`]、満点なら上限なしとし、そのあいだは
/// 一様に上げる。重みを付けて足すだけでは、電気も水道もない街でも職のある世帯が出ていかないためである。
///
/// 環境のひどく悪い家では、[`harsh_environment`] を平均のあとに引く。重みだけでは、工業の隣の家の暮らしにくさより、
/// 職場が近くて通勤の短いことの得が大きくなり、区画を分ける意味がなくなるためである。重みを上げると、
/// 工業から離れた家の点まで下がる。
///
/// 公共サービスは平均に混ぜず、足りない分を最大 [`PUBLIC_WEIGHT`] 点だけ最後に引く。サービスを求めない小さい街の
/// 幸福度を変えず、足りないことの効きが、ほかの点や種類の数で薄まらないようにするためである。
pub fn total(h: HappinessParts) -> u8 {
    let parts = [h.commute, h.services, h.parking, h.wealth, h.environment];
    let sum: u64 = parts
        .iter()
        .zip(WEIGHTS)
        .map(|(p, w)| u64::from(*p) * w)
        .sum();
    let max = u64::from(HAPPINESS_MAX);
    let floor = u64::from(SERVICELESS_CAP);
    let cap = floor + (max - floor) * u64::from(h.services) / max;
    // 端数を 2 度切り捨てないよう、重みの和と満点の積を分母にして、最後に 1 回だけ割る。
    let weights = WEIGHTS.iter().sum::<u64>();
    let base = sum.min(cap * weights) * max;
    let lack = u64::from(PUBLIC_WEIGHT) * (max - u64::from(h.public)) * weights;
    let harsh = harsh_environment(h.environment) * weights * max / 100;
    (base.saturating_sub(lack + harsh) / (weights * max)) as u8
}

/// 環境の点 `score` の家で、平均のあとに幸福度から引く分（1/100 点）。
pub fn harsh_environment(score: u8) -> u64 {
    u64::from(HARSH_ENVIRONMENT_BELOW.saturating_sub(score)) * HARSH_ENVIRONMENT_PERCENT
}

/// 職を得て、電気と水道の届く家に住む働く年齢の人が越してきたときの幸福度。
/// 移住する人は、この見込みで街を選ぶ。蓄えは、街の世帯の平均 `savings`
/// （[`crate::world::World::newcomer_savings`]）を見込む。よい職場の多い街ほど、越してくる人が増える。通勤の点は、街の職のある住民の平均 `commute`
/// （[`crate::world::World::newcomer_commute`]）を見込む。渋滞で通勤の長い街ほど、越してくる人が減る。
/// 駐車場の点は、街の住宅の世帯の駐車場の点の平均 `parking`
/// （[`crate::world::World::newcomer_parking`]）を見込む。車を持てない世帯の多い街ほど、越してくる人が減る。
/// 環境の点も、同じく街の世帯の平均 `environment`（[`crate::world::World::newcomer_environment`]）を見込む。
/// 公共サービスの点も同じである（[`crate::world::World::newcomer_public`]）。家賃で下がる分 `rent` も、街の世帯の平均
/// （[`crate::world::World::newcomer_rent`]）を見込む。
pub fn newcomer_happiness(
    tax_permille: u16,
    savings: Money,
    commute: u8,
    parking: u8,
    environment: u8,
    public: u8,
    rent: u8,
) -> u8 {
    total(HappinessParts {
        commute,
        services: HAPPINESS_MAX,
        parking,
        wealth: wealth_score(30, true, savings, tax_permille).saturating_sub(rent),
        environment,
        public,
    })
}

/// 家 `home` に住む世帯 `household` の駐車場の点数（[`parking_score`]）。世帯の全員が同じ点になる。
/// 車を持たない世帯は枠がなくても困らないので、枠がなければ満点にする。
pub fn household_parking(ctx: &CitizenContext, household: HouseholdId, home: &Building) -> u8 {
    let place = ctx.car_places.get(household);
    if place.is_none() && !owns_car(ctx.seed, household) {
        return HAPPINESS_MAX;
    }
    let lot = match place {
        Some(CarPlace::Shared(corner)) => ctx
            .facilities
            .iter()
            .find(|f| f.kind.is_parking() && f.area.min == corner)
            .map(|f| f.front),
        _ => None,
    };
    let savings = ctx
        .population
        .household_money(household)
        .unwrap_or(Money::ZERO);
    let fee = match place {
        Some(CarPlace::Shared(corner)) => ctx.lot_fees.of(corner),
        _ => 0,
    };
    parking_score(place, home.front, lot, fee, savings)
}

/// 大人になっていない子どものいる世帯か。
pub fn has_children(p: &Population, household: HouseholdId) -> bool {
    let child = |id: &CitizenId| {
        let row = p.citizen(*id);
        row.is_some_and(|r| r.age < *WORKING_AGES.start())
    };
    p.members(household).unwrap_or_default().iter().any(child)
}

/// 世帯が、家 `home` を手狭に感じるか。子どものいる世帯は、一軒家の並ぶ低密度の住宅を望む。
pub fn cramped(p: &Population, household: HouseholdId, home: &Building) -> bool {
    home.zone.density() == Density::High && has_children(p, household)
}

/// `at` の所の家 `home` で、家賃が世帯の暮らし向きの点から引く分。`savings` は世帯の蓄えである。
///
/// 店、オフィス、駅の近さ（にぎわい）が [`RENT_FREE_BUSTLE`] を超えた分に比例する。地価のうち、緑、騒音、汚染の分は
/// 見ない。見ると、公園を置いた所の家が不幸になり、汚した所の家が幸せになる。
/// 敷地を 1 世帯で使う一軒家は、分け合う集合住宅より重い。
/// 蓄えが満点になる額（[`SAVINGS_FOR_FULL_BONUS`]）の世帯は、半分しか感じない。
pub fn rent_penalty(home: Zone, at: Reading, savings: Money) -> u8 {
    let over = i64::from(at.bustle.saturating_sub(RENT_FREE_BUSTLE));
    let percent = match home.density() {
        Density::Low => HOUSE_RENT_PERCENT,
        Density::High => APARTMENT_RENT_PERCENT,
    };
    let full = SAVINGS_FOR_FULL_BONUS.0;
    let felt = 2 * full - savings.0.clamp(0, full);
    (over * percent * felt / (2 * full * 100)) as u8
}

/// 住民 1 人の 6 つの点数。
pub fn parts_of(ctx: &CitizenContext, row: &CitizenRow) -> HappinessParts {
    let home = ctx
        .population
        .home(row.household)
        .flatten()
        .and_then(|b| ctx.buildings.get(b));
    let work = row.workplace.and_then(|b| ctx.buildings.get(b));
    let commute = match (home, work) {
        (Some(h), Some(w)) => commute_score(commute_time(row, h, w)),
        _ => HAPPINESS_MAX,
    };
    let half = HAPPINESS_MAX / 2;
    let services = home.map_or(0, |b| {
        u8::from(b.supply.power) * half + u8::from(b.supply.water) * (HAPPINESS_MAX - half)
    });
    let tax = ctx.tax_permille[ZoneKind::Residential.index()];
    let savings = ctx
        .population
        .household_money(row.household)
        .unwrap_or(Money::ZERO);
    // 家のない世帯は車を持てない世帯に数えないので、駐車場の点は満点にする。
    let parking = home.map_or(HAPPINESS_MAX, |b| household_parking(ctx, row.household, b));
    let wealth = wealth_score(row.age, work.is_some(), savings, tax);
    let small = home.is_some_and(|b| cramped(ctx.population, row.household, b));
    let rent = home.map_or(0, |b| {
        rent_penalty(b.zone, ctx.environment.at(b.front), savings)
    });
    HappinessParts {
        commute,
        services,
        parking,
        wealth: wealth
            .saturating_sub(ctx.policies.housing_loss(u8::from(small) * CRAMPED_PENALTY))
            .saturating_sub(ctx.policies.housing_loss(rent)),
        // 家のない世帯は、環境のよしあしのない所にいるものとみなす。
        environment: home.map_or(CLEAN_SCORE, |b| ctx.environment.at(b.front).score()),
        // 家のない世帯には、届いていないことを問わない。
        public: home.map_or(HAPPINESS_MAX, |b| {
            public_service::score(ctx.public_need, b.public)
        }),
    }
}

/// 組ごとの更新で 1 人の住民に行う処理。点数が変わったときだけ書き戻す。
pub fn update_citizen(
    ctx: &CitizenContext,
    _id: CitizenId,
    row: CitizenRow,
) -> Option<CitizenChange> {
    let happiness = parts_of(ctx, &row);
    (happiness != row.happiness).then_some(CitizenChange {
        schedule: row.schedule,
        happiness,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 満点になる額の半分の蓄え。
    const HALF: Money = Money(SAVINGS_FOR_FULL_BONUS.0 / 2);

    #[test]
    fn commute_score_falls_between_the_limits() {
        assert_eq!(commute_score(0), 100);
        assert_eq!(commute_score(COMMUTE_FULL_SECONDS), 100);
        assert_eq!(commute_score(600), 50);
        assert_eq!(commute_score(COMMUTE_ZERO_SECONDS), 0);
        assert_eq!(commute_score(u64::MAX), 0);
    }

    /// 家賃は店や駅の近くでだけ効き、一軒家では集合住宅の 4 倍ほど重く、蓄えがあれば半分になる。公園と汚染では変わらない。
    #[test]
    fn rent_weighs_on_houses_near_shops() {
        let at = |bustle| Reading {
            bustle,
            ..Reading::default()
        };
        let (low, high) = (Zone::ResidentialLow, Zone::Residential);
        assert_eq!(rent_penalty(low, at(20), Money::ZERO), 0);
        assert_eq!(rent_penalty(low, at(100), Money(-5)), 40);
        assert_eq!(rent_penalty(low, at(100), Money(250_000)), 20);
        assert_eq!(rent_penalty(high, at(100), Money::ZERO), 9);
        assert_eq!(rent_penalty(high, at(100), SAVINGS_FOR_FULL_BONUS), 4);
        for (green, pollution) in [(100, 0), (0, 100)] {
            let changed = Reading {
                green,
                pollution,
                ..at(60)
            };
            let rent = |r| rent_penalty(low, r, Money::ZERO);
            assert_eq!(rent(changed), rent(at(60)));
        }
    }

    #[test]
    fn wealth_follows_the_job_and_the_tax() {
        let half = Money(50_000);
        assert_eq!(wealth_score(30, true, half, 100), 80);
        assert_eq!(wealth_score(30, false, half, 100), 20);
        assert_eq!(wealth_score(8, false, half, 100), 70);
        assert_eq!(wealth_score(30, true, half, 200), 20);
        assert_eq!(wealth_score(30, true, half, 300), 0);
        assert_eq!(wealth_score(30, true, half, 0), 100);
        // 基準の上と下で同じ強さから始まり、上げるほど急に下がる。
        assert_eq!(wealth_score(30, true, half, 90), 84);
        assert_eq!(wealth_score(30, true, half, 110), 75);
        assert_eq!(wealth_score(30, true, half, 150), 55);
        // 蓄えは 0 から上限までで 40 点の幅になり、上限より多くても増えない。
        assert_eq!(wealth_score(30, true, Money::ZERO, 100), 60);
        assert_eq!(wealth_score(30, true, Money(250_000), 100), 100);
        assert_eq!(wealth_score(30, true, Money(-5), 100), 60);
    }

    #[test]
    fn newcomers_expect_less_under_a_high_tax() {
        let at = |tax| {
            newcomer_happiness(
                tax,
                HALF,
                HAPPINESS_MAX,
                HAPPINESS_MAX,
                CLEAN_SCORE,
                HAPPINESS_MAX,
                0,
            )
        };
        assert_eq!([at(100), at(200), at(300)], [86, 56, 46]);
    }

    #[test]
    fn newcomers_expect_more_where_households_save() {
        let at = |savings| {
            let max = HAPPINESS_MAX;
            newcomer_happiness(100, savings, max, max, CLEAN_SCORE, max, 0)
        };
        let full = SAVINGS_FOR_FULL_BONUS;
        assert_eq!([at(Money::ZERO), at(HALF), at(full)], [76, 86, 96]);
    }

    #[test]
    fn newcomers_expect_less_where_households_cannot_keep_a_car() {
        // 街の世帯がみな車を持てなければ、見込みは 6 点下がる。
        let at = |tax, parking| {
            newcomer_happiness(
                tax,
                HALF,
                HAPPINESS_MAX,
                parking,
                CLEAN_SCORE,
                HAPPINESS_MAX,
                0,
            )
        };
        assert_eq!(at(100, PARKING_CARLESS), 80);
        assert_eq!(at(100, 65), 83);
        assert!(at(200, PARKING_CARLESS) < at(200, HAPPINESS_MAX));
    }

    #[test]
    fn newcomers_expect_less_where_commutes_are_long() {
        // 通勤の点が半分の街では 12 点、0 の街では 25 点下がる。
        let at = |tax, commute| {
            newcomer_happiness(
                tax,
                HALF,
                commute,
                HAPPINESS_MAX,
                CLEAN_SCORE,
                HAPPINESS_MAX,
                0,
            )
        };
        assert_eq!([at(100, 100), at(100, 50), at(100, 0)], [86, 74, 61]);
    }

    #[test]
    fn newcomers_expect_more_where_the_town_is_green_and_quiet() {
        let at = |environment| {
            newcomer_happiness(
                100,
                HALF,
                HAPPINESS_MAX,
                HAPPINESS_MAX,
                environment,
                HAPPINESS_MAX,
                0,
            )
        };
        assert_eq!([at(0), at(CLEAN_SCORE), at(HAPPINESS_MAX)], [67, 86, 90]);
    }

    #[test]
    fn total_weights_wealth_most() {
        let h = |commute, services, parking, wealth| HappinessParts {
            commute,
            services,
            parking,
            wealth,
            environment: 100,
            public: 100,
        };
        assert_eq!(total(h(100, 100, 100, 100)), 100);
        assert_eq!(total(h(100, 100, 100, 0)), 50);
        assert_eq!(total(h(0, 100, 100, 100)), 75);
        // 通勤だけで下がるのは最大で 4 分の 1、駐車場だけで下がるのは最大で 12 分の 1 である。環境も同じ重みである。
        assert_eq!(total(h(100, 100, 0, 100)), 91);
        assert_eq!(total(h(100, 100, PARKING_CARLESS, 100)), 94);
        let dirty = HappinessParts {
            environment: 0,
            ..h(100, 100, 100, 100)
        };
        // 環境は平均で 9 点、ひどく悪い分で 14 点下がる。
        assert_eq!(total(dirty), 77);
        // 生活サービスが 0 点なら 40 点、50 点なら 70 点が上限になる。
        assert_eq!(total(h(100, 0, 100, 100)), 40);
        assert_eq!(total(h(100, 50, 100, 100)), 70);
        assert_eq!(total(h(0, 50, 0, 0)), 12);
        assert_eq!(total(HappinessParts::NEUTRAL), 50);
        // 公共サービスは、ほかの点によらず、足りない分をそのまま引く。上限で止まったあとでも引く。
        let without = |h| total(HappinessParts { public: 0, ..h });
        let full = h(100, 100, 100, 100);
        assert_eq!(without(full), 100 - PUBLIC_WEIGHT);
        assert_eq!(without(h(100, 0, 100, 100)), 40 - PUBLIC_WEIGHT);
        assert_eq!(
            total(HappinessParts { public: 50, ..full }),
            100 - PUBLIC_WEIGHT.div_ceil(2)
        );
    }

    /// 環境のひどく悪い分は、境目までは 0 で、下回るほど一様に増える。通勤がいちばん長い家より、
    /// 工業に囲まれた家のほうが暮らしにくくなる強さではない。
    #[test]
    fn a_harsh_environment_costs_more_below_the_limit() {
        for score in [HARSH_ENVIRONMENT_BELOW, CLEAN_SCORE, HAPPINESS_MAX] {
            assert_eq!(harsh_environment(score), 0);
        }
        assert_eq!([34, 20, 0].map(harsh_environment), [40, 600, 1_400]);
        let commute = 100 * WEIGHTS[0] / WEIGHTS.iter().sum::<u64>();
        assert!(harsh_environment(0) / 100 < commute);
    }

    /// 職があり、税が標準で、蓄えのない住民は、通勤が 0 点だけで出ていく境目を割る。蓄えがあれば割らない。
    /// 車を持てなければ、通勤が 25 点を下回ると割る。
    #[test]
    fn a_very_long_commute_alone_can_drive_a_poor_worker_away() {
        use crate::world::people::LEAVE_BELOW;
        let at = |commute, parking, savings| {
            total(HappinessParts {
                commute,
                services: 100,
                parking,
                wealth: wealth_score(30, true, savings, 100),
                environment: CLEAN_SCORE,
                public: 100,
            })
        };
        let half = Money(SAVINGS_FOR_FULL_BONUS.0 / 2);
        assert!(at(0, 100, Money::ZERO) < LEAVE_BELOW);
        assert!(at(0, 100, half) >= LEAVE_BELOW);
        assert!(at(24, PARKING_CARLESS, Money::ZERO) < LEAVE_BELOW);
        assert!(at(25, PARKING_CARLESS, Money::ZERO) >= LEAVE_BELOW);
    }

    #[test]
    fn the_far_penalty_grows_from_near_to_the_edge_of_the_range() {
        let home = TilePos::new(0, 0);
        assert_eq!(parking_far_penalty(home, home), 0);
        assert_eq!(parking_far_penalty(home, TilePos::new(8, 0)), 0);
        assert_eq!(parking_far_penalty(home, TilePos::new(-20, 0)), 20);
        assert_eq!(parking_far_penalty(home, TilePos::new(0, 32)), 40);
        assert_eq!(parking_far_penalty(home, TilePos::new(100, 100)), 40);
        // 斜めは直線の距離で測る（6・8・10 の直角三角形）
        assert_eq!(parking_far_penalty(home, TilePos::new(12, 16)), 20);
    }

    #[test]
    fn the_fee_penalty_grows_from_zero_to_the_cap() {
        let half = Money(SAVINGS_FOR_FULL_BONUS.0 / 2);
        let cap = fee_cap(half);
        assert_eq!(cap, 30);
        // 料金 0 なら下げない。初期値の 10 から下がる
        assert_eq!(parking_fee_penalty(0, half), 0);
        assert_eq!(parking_fee_penalty(10, half), 10);
        assert_eq!(parking_fee_penalty(15, half), 15);
        assert_eq!(parking_fee_penalty(cap as u16, half), 30);
        assert_eq!(parking_fee_penalty(50, half), 30);
        // 料金を上げるほど下がり、下げるほど上がる
        for fee in 0..50 {
            assert!(parking_fee_penalty(fee, half) <= parking_fee_penalty(fee + 1, half));
        }
        // 蓄えの多い世帯ほど、同じ料金で下がる点が小さい
        assert!(parking_fee_penalty(20, Money(90_000)) < parking_fee_penalty(20, Money(10_000)));
        // 蓄えのない世帯は 10 までしか払えず、10 で上限と同じだけ下がる
        assert_eq!(parking_fee_penalty(5, Money::ZERO), 15);
        assert_eq!(parking_fee_penalty(10, Money::ZERO), 30);
        assert_eq!(parking_fee_penalty(11, Money::ZERO), 30);
    }

    #[test]
    fn the_parking_score_follows_the_place() {
        let home = TilePos::new(0, 0);
        let lot = Some(TilePos::new(20, 0));
        let half = Money(SAVINGS_FOR_FULL_BONUS.0 / 2);
        let shared = Some(CarPlace::Shared(TilePos::new(19, 0)));
        assert_eq!(
            parking_score(Some(CarPlace::Home), home, None, 50, half),
            100
        );
        assert_eq!(parking_score(None, home, None, 10, half), PARKING_CARLESS);
        assert_eq!(parking_score(shared, home, lot, 0, half), 80);
        assert_eq!(parking_score(shared, home, lot, 10, half), 70);
        assert_eq!(parking_score(shared, home, lot, 50, half), 50);
        // 範囲の端で上限の料金なら、車を持てない世帯と同じ点になる
        let edge = Some(TilePos::new(32, 0));
        assert_eq!(parking_score(shared, home, edge, 50, half), PARKING_CARLESS);
    }
}
