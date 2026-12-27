//! 駅の徒歩圏の読み取り。画面の主題図と検査の欄、駅を置く前の円が、駅まで歩く範囲の中の世帯の数を知るために使う。
//!
//! 範囲の決め方は、手段を選ぶときの候補の探し方（[`crate::rail::choice`]）と同じである。家の正面のマスから、
//! 駅の出入口のマス（[`crate::rail::station_doors`]）のどれかまでの直線が [`STATION_WALK_RADIUS`] マス以内なら、その駅の徒歩圏に入る。
//! 状態は変えず、状態ハッシュにも入れない。

use std::collections::BTreeMap;

use super::World;
use crate::rail::StationId;
use crate::rail::choice::{STATION_WALK_RADIUS, within};
use crate::tile::TilePos;

/// 駅の徒歩圏の世帯の数と、徒歩圏に職場のある住民の数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Catchment {
    /// 家のある世帯の数。
    pub households: u32,
    /// そのうち、車を置く枠のない（車を持てない）世帯の数。
    pub carless: u32,
    /// そのうち、ほかの駅の徒歩圏にも入っている世帯の数。この駅がなくても、歩いて乗れる駅が残る世帯である。
    pub shared: u32,
    /// 職場がこの駅の徒歩圏にある住民の数。降りる側の駅として使われる見込みの大きさである。
    /// 職場の建物の正面のマスで数え、働き口の空きは含まない。
    pub workers: u32,
}

impl World {
    /// 駅 `id` の出入口のマス。駅舎の側、線路をはさんだ反対側の順に並べ、道路に面していない側は入れない。
    pub fn station_doors(&self, id: StationId) -> Vec<TilePos> {
        let doors = self.rail.stop_doors(&self.network, id);
        doors.into_iter().map(|p| p.tile).collect()
    }

    /// 駅ごとの出入口のマス `stations` から、それぞれの駅の徒歩圏の世帯の数を、同じ並びで返す。どれか 1 つの出入口の
    /// 徒歩圏に入れば、その駅の徒歩圏に 1 回だけ数える。
    /// 家のある世帯は、家の建物の正面のマスで数える。車を置く枠の有無は [`World::carless_households`] と同じ決まりである。
    pub fn catchments<D: AsRef<[TilePos]>>(&self, stations: &[D]) -> Vec<Catchment> {
        self.catchments_within(stations, STATION_WALK_RADIUS)
    }

    /// [`World::catchments`] を、直線で `radius` マス以内を徒歩圏として求める。`radius` は [`STATION_WALK_RADIUS`]
    /// までである。バス停は駅より狭い（[`crate::rail::choice::walk_radius`]）。
    pub fn catchments_within<D: AsRef<[TilePos]>>(
        &self,
        stations: &[D],
        radius: i64,
    ) -> Vec<Catchment> {
        assert!(radius <= STATION_WALK_RADIUS, "徒歩圏が区切りより広い");
        let mut out = vec![Catchment::default(); stations.len()];
        if stations.is_empty() {
            return out;
        }
        // 出入口を STATION_WALK_RADIUS マス四方の区切りに分け、世帯ごとに隣り合う区切りだけを調べる
        let cell = |t: TilePos| {
            (
                t.x.div_euclid(STATION_WALK_RADIUS),
                t.y.div_euclid(STATION_WALK_RADIUS),
            )
        };
        let mut cells: BTreeMap<(i64, i64), Vec<(usize, TilePos)>> = BTreeMap::new();
        for (i, doors) in stations.iter().enumerate() {
            for d in doors.as_ref() {
                cells.entry(cell(*d)).or_default().push((i, *d));
            }
        }
        // 徒歩圏に `front` の入る駅の番号を、重ねずに `hits` に集める
        let near = |front: TilePos, hits: &mut Vec<usize>| {
            hits.clear();
            let (cx, cy) = cell(front);
            for x in cx - 1..=cx + 1 {
                for y in cy - 1..=cy + 1 {
                    for (i, d) in cells.get(&(x, y)).into_iter().flatten() {
                        if within(front, *d, radius) && !hits.contains(i) {
                            hits.push(*i);
                        }
                    }
                }
            }
        };
        let mut hits: Vec<usize> = Vec::new();
        let p = &self.population;
        for h in p.household_ids() {
            let Some(front) = p
                .home(h)
                .flatten()
                .and_then(|id| self.buildings.get(id))
                .map(|b| b.front)
            else {
                continue;
            };
            let carless = self.car_places.get(h).is_none() && self.owns_car(h);
            near(front, &mut hits);
            for i in &hits {
                out[*i].households += 1;
                out[*i].carless += u32::from(carless);
                out[*i].shared += u32::from(hits.len() > 1);
            }
        }
        for c in p.citizen_ids() {
            let Some(front) = p
                .citizen(c)
                .and_then(|row| row.workplace)
                .and_then(|id| self.buildings.get(id))
                .map(|b| b.front)
            else {
                continue;
            };
            near(front, &mut hits);
            for i in &hits {
                out[*i].workers += 1;
            }
        }
        out
    }
}
