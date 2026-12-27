//! 押された建物や施設に関わる人の内訳と、その人たちの行き先か家。検査の欄の絵と、地図に重ねる線に使う。
//!
//! 欄の数字は [`crate::inspect`] が、ここは人の側から見た集計を受け持つ。押された 1 つについてだけ求め、状態は変えない。

use std::collections::{BTreeMap, BTreeSet};

use crate::inspect::Target;
use chizu_core::clock::GAME_SECONDS_PER_TICK;
use chizu_core::happiness::{commute_time, total};
use chizu_core::movement::Place;
use chizu_core::{
    BuildingId, CarPlace, CitizenId, CitizenPlace, CitizenRow, TileRect, World, ZoneKind,
    citizens::WORKING_AGES,
};

/// 地図に引く線の数の上限。人の多い行き先から残す。
pub const MAX_LINKS: usize = 160;
/// 1 人ずつ並べる世帯の数の上限。
pub const MAX_HOUSEHOLDS: usize = 24;

/// 線の意味。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Role {
    /// 家と職場。
    Commute = 1,
    /// 家と、通勤でない用（買い物、通院、人に会う、外回りなど）で向かっているか居る建物。
    Errand = 2,
    /// 公共サービスの施設と、受け持つ家。
    Service = 3,
    /// 共同の駐車場と、枠を借りている世帯の家。
    Parking = 4,
    /// 道路と、そこを通る人と車の行き先。
    Travel = 5,
}

/// 押したものから引く線の、向こう側の建物。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub role: Role,
    pub building: BuildingId,
    /// 線の向こうに行くか、向こうから来る人の数。駐車場では世帯の数。
    pub count: u64,
}

/// 1 人ずつの年齢の区分と幸福度。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Person {
    pub stage: LifeStage,
    pub happiness: u8,
}

/// 年齢の区分。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LifeStage {
    Child = 0,
    Adult = 1,
    Elder = 2,
}

impl LifeStage {
    fn of(age: u8) -> LifeStage {
        if age < *WORKING_AGES.start() {
            LifeStage::Child
        } else if age > *WORKING_AGES.end() {
            LifeStage::Elder
        } else {
            LifeStage::Adult
        }
    }
}

/// 押されたものに関わる人（住宅なら住民、職場なら働く人）の内訳。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Detail {
    pub people: u64,
    /// [`LifeStage`] の順の人数。
    pub stages: [u64; 3],
    /// 職のない働く年齢の人。
    pub jobless: u64,
    /// 家、職場、用の行き先、歩き、車、鉄道の順の、いま居る人数。
    pub places: [u64; 6],
    /// 職場の建物と公園だけ。店の客、仕事の相手、公園で遊ぶ人など、用で来て、いま中にいる人。
    pub customers: u64,
    /// 幸福度の和と、通勤、電気と水道、駐車場、暮らし向き、環境、公共サービスの点の和。
    happiness: [u64; 7],
    commute_ticks: u64,
    commuters: u64,
    /// 住宅だけ。世帯ごとの住民で、[`MAX_HOUSEHOLDS`] 世帯まで。
    pub households: Vec<Vec<Person>>,
    /// 人数の多い順の線で、[`MAX_LINKS`] 本まで。
    pub links: Vec<Link>,
    /// 上限で削る前の、線の向こう側の建物。
    ends: Vec<BuildingId>,
}

impl Detail {
    /// 幸福度と 6 つの点の平均。人がいなければ `None`。
    pub fn happiness(&self) -> Option<[u64; 7]> {
        (self.people > 0).then(|| self.happiness.map(|v| v / self.people))
    }

    /// 通勤の時間の平均（時計の秒）。通勤する人がいなければ `None`。
    pub fn commute_seconds(&self) -> Option<u64> {
        self.commute_ticks
            .checked_div(self.commuters)
            .map(|t| t * u64::from(GAME_SECONDS_PER_TICK))
    }

    fn add(&mut self, world: &World, id: CitizenId, row: &CitizenRow) {
        self.people += 1;
        let stage = LifeStage::of(row.age);
        self.stages[stage as usize] += 1;
        if stage == LifeStage::Adult && row.workplace.is_none() {
            self.jobless += 1;
        }
        let place = match world.citizen_place(id) {
            Some(CitizenPlace::Home) => Some(0),
            Some(CitizenPlace::Work) => Some(1),
            Some(CitizenPlace::Errand) => Some(2),
            Some(CitizenPlace::Walking) => Some(3),
            Some(CitizenPlace::Driving) => Some(4),
            Some(CitizenPlace::Riding) => Some(5),
            Some(CitizenPlace::Homeless) | None => None,
        };
        if let Some(i) = place {
            self.places[i] += 1;
        }
        let h = row.happiness;
        let parts = [
            total(h),
            h.commute,
            h.services,
            h.parking,
            h.wealth,
            h.environment,
            h.public,
        ];
        for (sum, v) in self.happiness.iter_mut().zip(parts) {
            *sum += u64::from(v);
        }
        let home = home_of(world, row).and_then(|b| world.buildings().get(b));
        let work = row.workplace.and_then(|b| world.buildings().get(b));
        if let (Some(home), Some(work)) = (home, work) {
            self.commute_ticks += commute_time(row, home, work);
            self.commuters += 1;
        }
    }

    fn set_links(&mut self, counts: BTreeMap<(Role, BuildingId), u64>) {
        let mut links: Vec<Link> = counts
            .into_iter()
            .map(|((role, building), count)| Link {
                role,
                building,
                count,
            })
            .collect();
        self.ends = links.iter().map(|l| l.building).collect();
        // 同じ人数なら、役割と建物の ID の順のまま残る
        links.sort_by_key(|l| std::cmp::Reverse(l.count));
        links.truncate(MAX_LINKS);
        self.links = links;
    }
}

fn home_of(world: &World, row: &CitizenRow) -> Option<BuildingId> {
    world.population().home(row.household).flatten()
}

/// 押されたものの内訳を求める。消えていれば空の内訳になる。
pub fn detail(world: &World, target: Target) -> Detail {
    match target {
        Target::Building(id) => match world.buildings().get(id).map(|b| b.zone.kind()) {
            Some(ZoneKind::Residential) => home_detail(world, id),
            Some(_) => workplace_detail(world, id),
            None => Detail::default(),
        },
        Target::Facility(min) => {
            let mut out = Detail::default();
            let mut counts = BTreeMap::new();
            let index = world.facilities().iter().position(|f| f.area.min == min);
            for (home, n) in index.map(|i| world.public_homes(i)).unwrap_or_default() {
                *counts.entry((Role::Service, home)).or_default() += n;
            }
            if index.is_some_and(|i| world.facilities()[i].kind.is_parking()) {
                let pop = world.population();
                for h in pop.household_ids() {
                    if world.car_places().get(h) == Some(CarPlace::Shared(min))
                        && let Some(home) = pop.home(h).flatten()
                    {
                        *counts.entry((Role::Parking, home)).or_default() += 1;
                    }
                }
            }
            let park = Place::Park(min);
            for (c, place) in world.errands() {
                // 次の行き先を決めてある人も、出るまではここにいる
                let here = world.errand_place(c) == Some(park);
                out.customers += u64::from(here);
                if !here && place != park {
                    continue;
                }
                let row = world.population().citizen(c);
                if let Some(home) = row.and_then(|r| home_of(world, &r)) {
                    *counts.entry((Role::Errand, home)).or_default() += 1;
                }
            }
            out.set_links(counts);
            out
        }
        Target::Station(_) | Target::Road(_) => Detail::default(),
    }
}

fn home_detail(world: &World, id: BuildingId) -> Detail {
    let pop = world.population();
    let mut out = Detail::default();
    let mut counts = BTreeMap::new();
    let mut residents = BTreeSet::new();
    for h in pop.household_ids() {
        if pop.home(h).flatten() != Some(id) {
            continue;
        }
        let mut members = Vec::new();
        for c in pop.members(h).unwrap_or(&[]) {
            let Some(row) = pop.citizen(*c) else {
                continue;
            };
            out.add(world, *c, &row);
            members.push(Person {
                stage: LifeStage::of(row.age),
                happiness: total(row.happiness),
            });
            if let Some(work) = row.workplace {
                *counts.entry((Role::Commute, work)).or_default() += 1;
            }
            residents.insert(*c);
        }
        if out.households.len() < MAX_HOUSEHOLDS {
            out.households.push(members);
        }
    }
    // 公園へは線を引かない
    let places = world.errands().filter(|(c, _)| residents.contains(c));
    for place in places.filter_map(|(_, p)| p.building()) {
        *counts.entry((Role::Errand, place)).or_default() += 1;
    }
    out.set_links(counts);
    out
}

fn workplace_detail(world: &World, id: BuildingId) -> Detail {
    let pop = world.population();
    let mut out = Detail::default();
    let mut counts = BTreeMap::new();
    for c in pop.citizen_ids() {
        let Some(row) = pop.citizen(c).filter(|r| r.workplace == Some(id)) else {
            continue;
        };
        out.add(world, c, &row);
        if let Some(home) = home_of(world, &row) {
            *counts.entry((Role::Commute, home)).or_default() += 1;
        }
    }
    for (c, place) in world.errands() {
        // 次の行き先を決めてある人も、出るまではここにいる
        let here = world.errand_place(c) == Some(id.into());
        out.customers += u64::from(here);
        if !here && place != id.into() {
            continue;
        }
        if let Some(home) = pop.citizen(c).and_then(|r| home_of(world, &r)) {
            *counts.entry((Role::Errand, home)).or_default() += 1;
        }
    }
    out.set_links(counts);
    out
}

/// 押されたものの占める範囲。
fn area_of(world: &World, target: Target) -> Option<TileRect> {
    match target {
        Target::Building(id) => world.buildings().get(id).map(|b| b.area),
        Target::Facility(min) => world
            .facilities()
            .iter()
            .find(|f| f.area.min == min)
            .map(|f| f.area),
        // 駅は `inspect_station`、道路は `inspect_road` が受け持つ
        Target::Station(_) | Target::Road(_) => None,
    }
}

/// 範囲の中心（マスの単位で、半マスまで）。
pub(crate) fn center(r: TileRect) -> [f64; 2] {
    let mid = |a: i64, b: i64| (a as f64 + b as f64 + 1.0) / 2.0;
    [mid(r.min.x, r.max.x), mid(r.min.y, r.max.y)]
}

/// 長方形 `[min の x, y, max の x, y]` を、点 `at` が入るまで広げる。
pub(crate) fn spread(r: [f64; 4], [x, y]: [f64; 2]) -> [f64; 4] {
    [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)]
}

/// [`encode`] の見出しの数の個数。
pub const HEADER: usize = 31;
/// 線 1 本の数の個数。
pub const LINK: usize = 5;

/// 画面に渡す数の並び。押されたものが消えていれば空。道路は [`crate::inspect_road::encode`]、駅は
/// [`crate::inspect_station::encode`] の形になる。
///
/// 見出し（[`HEADER`] 個）：`[範囲の min の x, y, max の x, y（max のマスの右下の角）, 人の数, 子ども, 働く年齢, 高齢者,
/// 職のない働く年齢の人, 家, 職場, 店, 歩き, 車, 鉄道に居る人, 店の客, 幸福度, 通勤, 電気と水道, 駐車場, 暮らし向き, 環境, 公共サービスの点,
/// 通勤の時間（時計の秒）, 並べる世帯の数, 削る前の線の数, 送る線の数,
/// 範囲と、削る前の線の向こう側の建物をすべて囲む長方形の min の x, y, max の x, y]`。人がいなければ点は -1、通勤する人がいなければ時間は -1 である。
/// 続いて世帯ごとに `[人数, (年齢の区分, 幸福度) × 人数]`、線ごとに `[x, y（建物の中心）, 区画, 役割, 人数]`（[`LINK`] 個）が並ぶ。
pub fn encode(world: &World, target: Target) -> Vec<f64> {
    if let Target::Road(id) = target {
        return crate::inspect_road::encode(world, id, &crate::inspect_road::ways(world, id));
    }
    if let Target::Station(id) = target {
        return crate::inspect_station::encode(world, id);
    }
    let Some(area) = area_of(world, target) else {
        return Vec::new();
    };
    let d = detail(world, target);
    let mut out = vec![
        area.min.x as f64,
        area.min.y as f64,
        area.max.x as f64 + 1.0,
        area.max.y as f64 + 1.0,
        d.people as f64,
    ];
    out.extend(d.stages.map(|v| v as f64));
    out.push(d.jobless as f64);
    out.extend(d.places.map(|v| v as f64));
    out.push(d.customers as f64);
    out.extend(d.happiness().map_or([-1.0; 7], |p| p.map(|v| v as f64)));
    out.push(d.commute_seconds().map_or(-1.0, |s| s as f64));
    let links: Vec<_> = d
        .links
        .iter()
        .filter_map(|l| Some((l, world.buildings().get(l.building)?)))
        .collect();
    out.extend([
        d.households.len() as f64,
        d.ends.len() as f64,
        links.len() as f64,
    ]);
    let mut bounds = [out[0], out[1], out[2], out[3]];
    for b in d.ends.iter().filter_map(|id| world.buildings().get(*id)) {
        bounds = spread(bounds, center(b.area));
    }
    out.extend(bounds);
    debug_assert_eq!(out.len(), HEADER);
    for members in &d.households {
        out.push(members.len() as f64);
        for p in members {
            out.extend([f64::from(p.stage as u8), f64::from(p.happiness)]);
        }
    }
    for (l, b) in links {
        out.extend(center(b.area));
        out.extend([
            f64::from(b.zone as u8),
            f64::from(l.role as u8),
            l.count as f64,
        ]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspect::tests::town;

    fn busiest_home(world: &World) -> BuildingId {
        let count = |id| detail(world, Target::Building(id)).links.len();
        world
            .buildings()
            .iter()
            .filter(|(_, b)| b.zone.kind() == ZoneKind::Residential)
            .map(|(id, _)| id)
            .max_by_key(|id| count(*id))
            .expect("住宅が建たない")
    }

    #[test]
    fn a_home_shows_who_lives_there_and_where_they_work() {
        let sim = town(true);
        let world = sim.world();
        let d = detail(world, Target::Building(busiest_home(world)));
        assert!(d.people > 0);
        assert_eq!(d.stages.iter().sum::<u64>(), d.people);
        assert_eq!(d.places.iter().sum::<u64>(), d.people);
        let shown: usize = d.households.iter().map(Vec::len).sum();
        assert_eq!(shown as u64, d.people);
        let commuters: u64 = d
            .links
            .iter()
            .filter(|l| l.role == Role::Commute)
            .map(|l| l.count)
            .sum();
        assert_eq!(commuters, d.commuters);
        assert!(commuters > 0, "職のある住民がいない");
        assert!(d.commute_seconds().is_some());
    }

    /// 家から職場への線は、職場を押したときの家への線と対になる。
    #[test]
    fn a_workplace_points_back_to_the_homes() {
        let sim = town(true);
        let world = sim.world();
        let home = busiest_home(world);
        let from_home = detail(world, Target::Building(home));
        for l in from_home.links.iter().filter(|l| l.role == Role::Commute) {
            let back = detail(world, Target::Building(l.building));
            assert!(back.links.contains(&Link {
                role: Role::Commute,
                building: home,
                count: l.count,
            }));
        }
    }

    /// 公園を押すと、いま遊びに来ている人の数と、その人たちの家が分かる。
    #[test]
    fn a_park_shows_its_visitors_and_their_homes() {
        use chizu_core::{Command, ServiceKind, TilePos};
        let mut sim = town(true);
        let home = busiest_home(sim.world());
        let front = sim.world().buildings().get(home).unwrap().front;
        let kind = ServiceKind::SmallPark;
        let (at, rotation) = (-24..=24)
            .flat_map(|x| (-24..=24).map(move |y| TilePos::new(front.x + x, front.y + y)))
            .flat_map(|at| [0, 1, 2, 3].map(|r| (at, r)))
            .find(|(at, r)| sim.world().check_service(kind, *at, *r).is_ok())
            .expect("公園を置く場所がない");
        sim.submit(Command::PlaceBuilding { kind, at, rotation })
            .unwrap();
        sim.advance(1);
        let park = sim.world().facilities().last().unwrap().area.min;
        let (mut most, mut leaving) = (0, 0);
        for _ in 0..2 * chizu_core::clock::TICKS_PER_DAY / 20 {
            sim.advance(20);
            let w = sim.world();
            let n = w.park_visitors().get(&park).copied().unwrap_or(0);
            let d = detail(w, Target::Facility(park));
            assert_eq!(d.customers, n);
            let coming: u64 = d.links.iter().map(|l| l.count).sum();
            assert!(coming >= n, "{coming} {n}");
            assert!(d.links.iter().all(|l| l.role == Role::Errand));
            most = most.max(n);
            // 公園にいて、次に寄る店を決めてある人
            let next = w.errands().filter(|(c, to)| {
                w.errand_place(*c) == Some(Place::Park(park)) && to.park().is_none()
            });
            leaving += next.count();
        }
        assert!(most > 0, "公園に誰も来ない");
        assert!(leaving > 0, "公園から次の店へ寄る人がいない");
    }

    #[test]
    fn the_numbers_add_up_to_the_announced_length() {
        let sim = town(true);
        let world = sim.world();
        let v = encode(world, Target::Building(busiest_home(world)));
        let (households, links) = (v[24] as usize, v[26] as usize);
        let mut at = HEADER;
        for _ in 0..households {
            at += 1 + 2 * v[at] as usize;
        }
        assert_eq!(at + links * LINK, v.len());
        let gone = BuildingId {
            index: u32::MAX,
            generation: 0,
        };
        assert!(encode(world, Target::Building(gone)).is_empty());
    }

    #[test]
    fn the_strongest_links_are_kept() {
        let mut d = Detail::default();
        let id = |index| BuildingId {
            index,
            generation: 0,
        };
        let n = MAX_LINKS as u32 + 5;
        d.set_links(
            (0..n)
                .map(|i| ((Role::Commute, id(i)), u64::from(i)))
                .collect(),
        );
        assert_eq!(d.ends.len(), n as usize);
        assert_eq!(d.links.len(), MAX_LINKS);
        assert_eq!(d.links[0].building, id(n - 1));
    }
}
