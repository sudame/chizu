//! 歩く人の溜まり場。画面のデータレイヤーと `chizu-cli agent` が使う。
//!
//! 車道を渡り始めるのを待つ人と、閉じた踏切の手前で待つ人を、待っているマスごとに数える。交差点の横断歩道で
//! 待つ人は、どの腕を渡るかによらず、交差点のマスに数える。
//! 読み取りのための値で、状態は変えず、状態ハッシュにも入れない。
//!
//! 一括の計算では、歩く人が待つ所を 1 人ごとに決めないので、溜まり場はない。

use std::collections::BTreeMap;

use super::{RailCrossings, Trip, Trips};
use crate::network::{LaneMode, TILE_MM};
use crate::tile::TilePos;

/// 溜まり場の段階の下の端の人数。最初の人数に満たない所は、溜まり場とみなさない。
pub const CROWD_LEVELS: [u32; 4] = [5, 20, 50, 100];

/// 待っている人数 `waiting` の段階（1〜4）。溜まり場とみなさない人数なら 0。
pub fn crowd_level(waiting: u32) -> u8 {
    CROWD_LEVELS.iter().filter(|l| waiting >= **l).count() as u8
}

impl Trip {
    /// 歩く人が、車道を渡り始めるのか、閉じた踏切 `rail` が開くのを待っているか。
    fn waits_on_foot(&self, rail: Option<&RailCrossings>) -> bool {
        if self.mode != LaneMode::Sidewalk || self.schedule.is_some() {
            return false;
        }
        let at = self.offset.0;
        self.waited > 0
            || (self.walk.jay.is_none()
                && rail.is_some_and(|r| r.walk_limit(self.link(), self.link_len.0, at) == Some(at)))
    }
}

impl Trips {
    /// 渡るのを待っている歩く人の、マスごとの人数。待っている人のいないマスは載せない。
    pub fn crowds(&self, rail: Option<&RailCrossings>) -> BTreeMap<TilePos, u32> {
        let mut out = BTreeMap::new();
        for (_, t) in self.iter().filter(|(_, t)| t.waits_on_foot(rail)) {
            let at = t.position().world();
            let tile = TilePos::new(at.x.0.div_euclid(TILE_MM), at.y.0.div_euclid(TILE_MM));
            *out.entry(tile).or_insert(0) += 1;
        }
        out
    }
}
