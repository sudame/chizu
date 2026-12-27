//! 施設を置く敷地で、何に当たって置けないかと、置くと何が消えるかを、状態を変えずに求める。

use std::collections::BTreeSet;

use super::bulldoze::overlaps;
use super::growth::{DIRS, lot_tiles};
use super::{DenyReason, World};
use crate::chunk::TileUse;
use crate::command::ServiceKind;
use crate::tile::{TilePos, TileRect};

/// 施設の敷地の様子。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SitePreview {
    /// 施設を置けないマスと、その理由。敷地のマスの順に並ぶ。
    pub blocked: Vec<(TilePos, SiteBlock)>,
    /// 置くと消える建物の敷地。ID の順に並ぶ。
    pub buildings: Vec<TileRect>,
    /// 消える建物に住んでいて、家をなくす世帯の数。
    pub displaced_households: u64,
}

/// 敷地のマスに施設を置けない理由。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SiteBlock {
    /// 買っていない土地。
    NotOwned,
    /// 水辺。
    Water,
    Road,
    Rail,
    Crossing,
    Facility,
    Station,
    Viaduct,
}

impl World {
    /// 施設を `at` に `rotation` の向きで置く敷地の様子を求める。`at` と `rotation` は [`World::check_service`] と同じ。
    ///
    /// 道路に面しているかと所持金は見ない。それは [`World::check_service`] が答える。
    pub fn site_preview(&self, kind: ServiceKind, at: TilePos, rotation: u8) -> SitePreview {
        let (w, k) = kind.size();
        let mut blocked = Vec::new();
        let mut covers_building = false;
        let toward_road = DIRS[usize::from(rotation)];
        for (_, _, t) in lot_tiles(at, toward_road, w, k) {
            let block = match self.check_buildable(t) {
                Err(DenyReason::Water) => Some(SiteBlock::Water),
                Err(_) => Some(SiteBlock::NotOwned),
                Ok(()) => match self.tile_state(t).map(|(_, u)| u) {
                    None | Some(TileUse::Empty) => None,
                    Some(TileUse::Building) => {
                        covers_building = true;
                        None
                    }
                    Some(TileUse::Road) => Some(SiteBlock::Road),
                    Some(TileUse::Rail) => Some(SiteBlock::Rail),
                    Some(TileUse::Crossing) => Some(SiteBlock::Crossing),
                    Some(TileUse::Facility) => Some(SiteBlock::Facility),
                    Some(TileUse::Station) => Some(SiteBlock::Station),
                    Some(TileUse::Viaduct) => Some(SiteBlock::Viaduct),
                },
            };
            blocked.extend(block.map(|b| (t, b)));
        }
        if !covers_building {
            return SitePreview {
                blocked,
                ..SitePreview::default()
            };
        }
        // 敷地も建物も長方形なので、重なれば必ず共通のマスがある。
        let far = lot_tiles(at, toward_road, w, k)
            .last()
            .map_or(at, |(_, _, t)| t);
        let site = TileRect::from_corners(at, far);
        let (gone, buildings): (BTreeSet<_>, Vec<_>) = self
            .buildings()
            .iter()
            .filter(|(_, b)| overlaps(b.area, site))
            .map(|(id, b)| (id, b.area))
            .unzip();
        let people = self.population();
        let displaced_households = people
            .household_ids()
            .filter(|h| {
                people
                    .home(*h)
                    .flatten()
                    .is_some_and(|home| gone.contains(&home))
            })
            .count() as u64;
        SitePreview {
            blocked,
            buildings,
            displaced_households,
        }
    }
}
