//! 駅の出入口。駅舎のある側と、線路をはさんだ反対側に 1 つずつ、道路に面していれば付く。
//!
//! - 駅舎の側は、施設と同じ決まり（[`facility_spot`]）で、間口の端に付く。
//! - 反対側は、敷地の裏の縁に沿う道路があれば付く。駅舎の側の出入口の真向かいにいちばん近い、道路に面したマスの前で、
//!   2 つの出入口は線路をまたぐ通路でつながっているものとする。駅の中を歩く時間は、どちらから入っても足さない。
//!
//! 反対側の出入口は、道路の網と駅の敷地だけから決まるので、状態に持たない。あとから道路を引けば、その場で付く。

use std::collections::BTreeSet;

use smallvec::SmallVec;

use crate::movement::{SidewalkPos, facility_spot};
use crate::network::Network;
use crate::service::Facility;
use crate::tile::TilePos;

/// 駅の出入口。駅舎の側、反対側の順に並べる。道路に面していない側は入らない。
pub type StationDoors = SmallVec<[SidewalkPos; 2]>;

/// 敷地が `site` の駅の出入口。
pub fn station_doors(net: &Network, site: &Facility) -> StationDoors {
    let front = facility_spot(net, site);
    let back = back_door(net, site, front.map(|p| p.tile));
    front.into_iter().chain(back).collect()
}

/// 反対側の出入口。`front` は駅舎の側の出入口のマスで、なければ正面の角のマスの真向かいから探す。
fn back_door(net: &Network, site: &Facility, front: Option<TilePos>) -> Option<SidewalkPos> {
    let (tx, ty) = site.toward_road;
    let (min, max) = (site.area.min, site.area.max);
    let near = front.unwrap_or(site.front);
    // 裏の縁のマスを、`near` の真向かいに近い順に並べる。同じ近さなら座標の小さいほうを先にする。
    let mut tiles: Vec<TilePos> = if tx == 0 {
        let y = if ty > 0 { min.y } else { max.y };
        (min.x..=max.x).map(|x| TilePos::new(x, y)).collect()
    } else {
        let x = if tx > 0 { min.x } else { max.x };
        (min.y..=max.y).map(|y| TilePos::new(x, y)).collect()
    };
    tiles.sort_by_key(|t| {
        if tx == 0 {
            t.x.abs_diff(near.x)
        } else {
            t.y.abs_diff(near.y)
        }
    });
    let toward = (-tx, -ty);
    tiles.into_iter().find_map(|t| {
        let (link, at) = net.frontage(t, toward, &BTreeSet::new())?;
        Some(SidewalkPos::on_any_link(net, link, at)?.on_own_tile(net))
    })
}
