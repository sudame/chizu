//! 住民の暮らしを支える公共サービス。医療、ゴミ処理、教育、消防、警察がある。
//!
//! 施設（[`ServiceKind::public`]）は、受け持てる人数と、道のりで測った届く範囲を持つ。住宅への届き方は
//! [`allot`] の 1 つに閉じ込める。
//! - 住宅と施設の組を道のりの近い順に見て、施設の残りの枠に、まだ受け持つ施設のない住民を入れる。
//!   近い施設が埋まっていれば、届く範囲の次に近い施設に入る。施設を足して届き方が悪くなることはほとんどない。
//! - 届き方の質（0〜[`QUALITY_MAX`]）は、枠に入れた住民の割合に、道のりによる弱まり（[`reach_percent`]）をかけたものである。
//!
//! 小さい街には要らない。人口が [`PublicService::wanted_from`] を超えると求められ始め、
//! [`PublicService::wanted_fully`] で満額になる（[`PublicService::need`]）。求められているのに届かない分だけ、
//! 幸福度が最大 [`PublicService::weight`] 点下がる（[`score`]）。
//!
//! 届き方は、ゲーム内の 1 時間ごとと、施設が増えたか減ったときに求め直す。

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use serde::{Deserialize, Serialize};

use crate::building::Buildings;
use crate::citizens::HAPPINESS_MAX;
use crate::command::ServiceKind;
use crate::id::BuildingId;
use crate::network::{Network, TILE_MM};
use crate::service::{Facility, Roads, building_point, facility_point};
use crate::units::Money;

/// 公共サービスの種類。値は画面とのやりとりに使う番号である。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PublicService {
    /// 医療。
    Health = 0,
    /// ゴミ処理。
    Garbage = 1,
    /// 教育。学校は子どもの数でなく、街の住民の数で受け持つ。子どもの割合はどの住宅でもほぼ同じである。
    Education = 2,
    /// 消防。
    Fire = 3,
    /// 警察。
    Police = 4,
}

/// 届き方の質と、求められている割合の上限。
pub const QUALITY_MAX: u8 = 100;

impl PublicService {
    pub const ALL: [PublicService; 5] = [
        PublicService::Health,
        PublicService::Garbage,
        PublicService::Education,
        PublicService::Fire,
        PublicService::Police,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    /// この人口を超えると求められ始める。
    pub const fn wanted_from(self) -> u64 {
        match self {
            PublicService::Health => 1_500,
            PublicService::Garbage => 6_000,
            PublicService::Education => 4_000,
            PublicService::Fire => 8_000,
            PublicService::Police => 12_000,
        }
    }

    /// この人口で、求められる割合が満額になる。
    pub const fn wanted_fully(self) -> u64 {
        match self {
            PublicService::Health => 5_000,
            PublicService::Garbage => 15_000,
            PublicService::Education => 10_000,
            PublicService::Fire => 18_000,
            PublicService::Police => 24_000,
        }
    }

    /// 満額で求められているのにまったく届かないときに、幸福度が下がる点。
    pub const fn weight(self) -> u8 {
        match self {
            PublicService::Health => 6,
            PublicService::Garbage => 5,
            PublicService::Education => 5,
            PublicService::Fire => 4,
            PublicService::Police => 4,
        }
    }

    /// 家のある住民が `citizens` 人の街で、求められている割合（0〜[`QUALITY_MAX`]）。
    /// 境目で街じゅうの幸福度が一度に落ちないよう、人口とともに一様に上げる。
    pub fn need(self, citizens: u64) -> u8 {
        let (from, full) = (self.wanted_from(), self.wanted_fully());
        let over = citizens.clamp(from, full) - from;
        (over * u64::from(QUALITY_MAX) / (full - from)) as u8
    }
}

/// 公共サービスがすべて欠けたときに幸福度が下がる点。
pub const PUBLIC_WEIGHT: u8 = {
    let (mut sum, mut i) = (0, 0);
    while i < PublicService::ALL.len() {
        sum += PublicService::ALL[i].weight();
        i += 1;
    }
    sum
};

/// サービスごとの 0〜[`QUALITY_MAX`] の値。添え字は [`PublicService::index`]。
pub type PublicLevels = [u8; PublicService::ALL.len()];

/// 公共サービスの施設 1 つの値。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PublicFacility {
    pub service: PublicService,
    /// 受け持てる住民の数。
    pub capacity: u64,
    /// 届く範囲。施設の入口から家の出入口までの道のり（マス）で測る。
    pub reach: u64,
}

/// 借金が住民 1 人あたりこの額になると、動かせる割合が [`LEAST_FUNDED`] まで落ちる。
/// 施設の維持費と比べると、施設を減らして立て直そうとした街でかえって割合が落ちるので、人口と比べる。
pub const WORST_DEBT_PER_CITIZEN: i64 = 10;

/// 借金がどれだけあっても残る、公共サービスの動く割合（%）。
pub const LEAST_FUNDED: u8 = 20;

/// 所持金 `money` の街で、家のある住民が `citizens` 人のとき、公共サービスの施設が動く割合（%）。
/// 所持金が負でなければ 100 で、借金が増えるほど一様に下がる。
pub fn funded_percent(money: Money, citizens: u64) -> u8 {
    let debt = i128::from(money.0.min(0).unsigned_abs());
    let worst = i128::from(citizens) * i128::from(WORST_DEBT_PER_CITIZEN);
    if debt == 0 || worst == 0 {
        return QUALITY_MAX;
    }
    let least = i128::from(LEAST_FUNDED);
    let cut = (i128::from(QUALITY_MAX) - least) * debt / worst;
    (i128::from(QUALITY_MAX) - cut).max(least) as u8
}

/// 求められているのに `quality` しか届いていないサービスで下がる点の、サービスごとの割合（0〜[`QUALITY_MAX`]）。
pub fn shortfall(need: u8, quality: u8) -> u64 {
    u64::from(need) * u64::from(QUALITY_MAX - quality.min(QUALITY_MAX)) / u64::from(QUALITY_MAX)
}

/// 公共サービスの点数（0〜[`HAPPINESS_MAX`]）。求められていないか、すべて届いていれば満点である。
pub fn score(need: PublicLevels, quality: PublicLevels) -> u8 {
    let down: u64 = PublicService::ALL
        .into_iter()
        .map(|s| shortfall(need[s.index()], quality[s.index()]) * u64::from(s.weight()))
        .sum();
    HAPPINESS_MAX - (down / u64::from(PUBLIC_WEIGHT)) as u8
}

/// 道のり `distance`（mm）の家に届く割合（%）。届く範囲 `reach`（mm）の半分までは満額で、そこから端の 0 まで一様に弱まる。
pub fn reach_percent(distance: u64, reach: u64) -> u64 {
    let left = reach.saturating_sub(distance);
    (left * 2).min(reach) * u64::from(QUALITY_MAX) / reach
}

/// [`allot`] の結果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Allotment {
    /// 届いている住宅の、届き方の質。住民のいない住宅と、届かない住宅は入れない。建物の ID の順に並ぶ。
    pub homes: Vec<(BuildingId, u8)>,
    /// このサービスの施設の、`facilities` での添え字と、受け持っている住民の数。
    pub served: Vec<(usize, u64)>,
    /// 住宅ごとの、受け持つ施設のうちいちばん近いもの。建物の ID の順に並ぶ。
    pub nearest: Vec<NearestSite>,
    /// どの施設がどの住宅の住民を何人受け持つか。施設は `facilities` での添え字で、近い組から順に並ぶ。
    pub pairs: Vec<(usize, BuildingId, u64)>,
}

/// 住宅と、それを受け持ついちばん近い施設。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NearestSite {
    pub home: BuildingId,
    /// `facilities` での添え字。
    pub site: usize,
    /// 道のり（mm）。
    pub distance: u64,
}

/// 道路をたどって、1 つの施設から近い順にノードへ届く道のりを求める作業場。施設ごとに使い回す。
struct Walk {
    dist: Vec<u64>,
    touched: Vec<usize>,
    heap: BinaryHeap<Reverse<(u64, usize)>>,
}

const FAR: u64 = u64::MAX;

impl Walk {
    fn reach(&mut self, node: usize, d: u64, limit: u64) {
        if d <= limit && d < self.dist[node] {
            if self.dist[node] == FAR {
                self.touched.push(node);
            }
            self.dist[node] = d;
            self.heap.push(Reverse((d, node)));
        }
    }

    fn clear(&mut self) {
        for n in self.touched.drain(..) {
            self.dist[n] = FAR;
        }
    }
}

/// サービス `service` を、施設から住宅へ割り当てる。`residents` は住宅に住む人の数を答える。
pub fn allot(
    service: PublicService,
    network: &Network,
    facilities: &[Facility],
    buildings: &Buildings,
    residents: impl Fn(BuildingId) -> u64,
) -> Allotment {
    let sites: Vec<_> = facilities
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let p = f.kind.public().filter(|p| p.service == service)?;
            Some((i, p, facility_point(network, f)))
        })
        .collect();
    if sites.is_empty() {
        return Allotment::default();
    }
    let homes: Vec<_> = buildings
        .iter()
        .filter_map(|(id, b)| {
            let people = residents(id);
            let point = building_point(network, b).filter(|_| people > 0)?;
            Some((id, people, point))
        })
        .collect();
    let nodes = network
        .nodes()
        .map(|(id, _)| id.index as usize + 1)
        .max()
        .unwrap_or(0);
    let roads = Roads::of(network, nodes);
    let ends: Vec<_> = homes
        .iter()
        .map(|(_, _, p)| roads.segment(p.segment))
        .collect();
    let mut walk = Walk {
        dist: vec![FAR; nodes],
        touched: Vec::new(),
        heap: BinaryHeap::new(),
    };
    // 道のり、住宅、施設の順に並べる組。
    let mut pairs: Vec<(u64, u32, u32)> = Vec::new();
    let tile = TILE_MM.unsigned_abs();
    for (k, (_, public, point)) in sites.iter().enumerate() {
        // 面した道路がなくなった施設からは届かない。
        let Some(from) = point else {
            continue;
        };
        let Some((a, b, len)) = roads.segment(from.segment) else {
            continue;
        };
        let limit = public.reach * tile;
        walk.reach(a, from.from_a, limit);
        walk.reach(b, len - from.from_a, limit);
        while let Some(Reverse((d, n))) = walk.heap.pop() {
            if walk.dist[n] != d {
                continue;
            }
            for &(m, len) in roads.neighbors(n) {
                walk.reach(m, d + len, limit);
            }
        }
        for (h, ((_, _, p), ends)) in homes.iter().zip(&ends).enumerate() {
            let Some((a, b, len)) = *ends else {
                continue;
            };
            let via = |n: usize, rest: u64| walk.dist[n].saturating_add(rest);
            let mut d = via(a, p.from_a).min(via(b, len - p.from_a));
            if p.segment == from.segment {
                d = d.min(p.from_a.abs_diff(from.from_a));
            }
            if d < limit {
                pairs.push((d, h as u32, k as u32));
            }
        }
        walk.clear();
    }
    pairs.sort_unstable();

    let mut room: Vec<u64> = sites.iter().map(|(_, p, _)| p.capacity).collect();
    let mut waiting: Vec<u64> = homes.iter().map(|(_, people, _)| *people).collect();
    // 受け持たれた住民の数 × 届く割合（%）を、住宅ごとに足したもの。
    let mut points = vec![0_u64; homes.len()];
    let mut nearest = vec![None; homes.len()];
    let mut taken_by = Vec::new();
    for (d, h, k) in pairs {
        let (h, k) = (h as usize, k as usize);
        let taken = waiting[h].min(room[k]);
        if taken > 0 && nearest[h].is_none() {
            nearest[h] = Some((k, d));
        }
        waiting[h] -= taken;
        room[k] -= taken;
        if taken > 0 {
            taken_by.push((sites[k].0, homes[h].0, taken));
        }
        points[h] += taken * reach_percent(d, sites[k].1.reach * tile);
    }
    Allotment {
        nearest: homes
            .iter()
            .zip(nearest)
            .filter_map(|((home, ..), n)| {
                n.map(|(k, distance)| NearestSite {
                    home: *home,
                    site: sites[k].0,
                    distance,
                })
            })
            .collect(),
        homes: homes
            .iter()
            .zip(points)
            .map(|((id, people, _), v)| (*id, (v / people) as u8))
            .filter(|(_, q)| *q > 0)
            .collect(),
        served: sites
            .iter()
            .zip(room)
            .map(|((i, p, _), left)| (*i, p.capacity - left))
            .collect(),
        pairs: taken_by,
    }
}

impl ServiceKind {
    /// 学校か。
    pub fn is_school(self) -> bool {
        self.public()
            .is_some_and(|p| p.service == PublicService::Education)
    }

    /// 公共サービスの施設の値。公共サービスの施設でなければ `None`。
    pub const fn public(self) -> Option<PublicFacility> {
        let (service, capacity, reach) = match self {
            ServiceKind::Clinic => (PublicService::Health, 1_500, 64),
            ServiceKind::Hospital => (PublicService::Health, 8_000, 192),
            ServiceKind::Landfill => (PublicService::Garbage, 4_000, 320),
            ServiceKind::Incinerator => (PublicService::Garbage, 14_000, 320),
            ServiceKind::SmallSchool => (PublicService::Education, 4_000, 96),
            ServiceKind::LargeSchool => (PublicService::Education, 16_000, 256),
            ServiceKind::FireHouse => (PublicService::Fire, 3_000, 96),
            ServiceKind::FireStation => (PublicService::Fire, 12_000, 224),
            ServiceKind::PoliceBox => (PublicService::Police, 1_500, 48),
            ServiceKind::PoliceStation => (PublicService::Police, 14_000, 256),
            ServiceKind::PowerPlant
            | ServiceKind::WaterPump
            | ServiceKind::ParkingLot
            | ServiceKind::ParkingGarage
            | ServiceKind::Station
            | ServiceKind::SmallPark
            | ServiceKind::LargePark
            | ServiceKind::BotanicalGarden
            | ServiceKind::ObservationTower
            | ServiceKind::University
            | ServiceKind::ExhibitionHall => return None,
        };
        Some(PublicFacility {
            service,
            capacity,
            reach,
        })
    }
}

/// 街の公共サービスのようす。住宅ごとの届き方は建物の表（[`crate::building::Building::public`]）に持つ。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicState {
    /// サービスごとの、求められている割合。
    pub need: PublicLevels,
    /// 求め直した回数。画面が、値が変わったかを見分けるのに使う。
    pub version: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_indices_agree() {
        for (i, s) in PublicService::ALL.into_iter().enumerate() {
            assert_eq!(s.index(), i);
            assert!(s.wanted_from() < s.wanted_fully());
        }
    }

    #[test]
    fn small_towns_do_not_need_a_service() {
        let s = PublicService::Health;
        assert_eq!(
            [0, 1_500, 3_250, 5_000, 90_000].map(|n| s.need(n)),
            [0, 0, 50, 100, 100]
        );
    }

    #[test]
    fn the_score_falls_only_for_what_is_wanted_and_missing() {
        let all = |v| [v; PublicService::ALL.len()];
        assert_eq!(score(all(0), all(0)), HAPPINESS_MAX);
        assert_eq!(score(all(100), all(100)), HAPPINESS_MAX);
        assert_eq!(score(all(100), all(0)), 0);
        assert_eq!(score(all(50), all(0)), 50);
        assert_eq!(score(all(50), all(50)), 75);
    }

    #[test]
    fn the_reach_is_full_to_the_middle_and_fades_to_the_edge() {
        assert_eq!(
            [0, 50, 75, 100, 200].map(|d| reach_percent(d, 100)),
            [100, 100, 50, 0, 0]
        );
    }
}
