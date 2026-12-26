//! 覚えた探索の結果の表。
//!
//! 移動を始めるたびに何度も引くので、鍵の木を根からたどらず、手段と出発のリンクで並びを選んでから、
//! その中を着くリンクで探す。

use super::{Key, Variants};
use crate::network::{LaneMode, LinkId};

/// 出発のリンクを共有する結果。着くリンク、出発のリンクの順に並べる。出発のリンクも持つのは、
/// 区間の添え字が同じで世代の違うリンクを取り違えないためである。
type Row = Vec<((LinkId, LinkId), Option<Variants>)>;

/// 手段 1 つの結果。区間の添え字と向きで引く。
#[derive(Clone, Debug, Default)]
struct Table(Vec<Row>);

impl Table {
    fn slot(link: LinkId) -> usize {
        link.segment.index as usize * 2 + link.dir as usize
    }

    fn get(&self, k: &Key) -> Option<&Option<Variants>> {
        let row = self.0.get(Table::slot(k.from))?;
        let i = row
            .binary_search_by_key(&(k.to, k.from), |(ends, _)| *ends)
            .ok()?;
        Some(&row[i].1)
    }

    /// 結果を入れ、前の結果があれば返す。
    fn insert(&mut self, k: Key, v: Option<Variants>) -> Option<Option<Variants>> {
        let slot = Table::slot(k.from);
        if self.0.len() <= slot {
            self.0.resize_with(slot + 1, Vec::new);
        }
        let row = &mut self.0[slot];
        match row.binary_search_by_key(&(k.to, k.from), |(ends, _)| *ends) {
            Ok(i) => Some(std::mem::replace(&mut row[i].1, v)),
            Err(i) => {
                row.insert(i, ((k.to, k.from), v));
                None
            }
        }
    }

    /// 結果の数と大きさの和。
    fn totals(&self) -> (usize, usize) {
        self.0
            .iter()
            .flatten()
            .fold((0, 0), |(n, size), (_, v)| (n + 1, size + size_of(v)))
    }
}

/// 覚えた 1 つの結果の大きさ。鍵ごとの 1 に、持っている経路のリンクの数を足す。共有した経路は 1 回だけ数える。
fn size_of(v: &Option<Variants>) -> usize {
    let routes = v.as_deref().unwrap_or_default();
    let links: usize = routes
        .iter()
        .enumerate()
        .filter(|(i, r)| !routes[..*i].iter().any(|o| std::sync::Arc::ptr_eq(o, r)))
        .map(|(_, r)| r.links.len())
        .sum();
    1 + links
}

/// 覚えた結果。大きさは上限を超えない。
#[derive(Clone, Debug)]
pub(super) struct Cache {
    car: Table,
    walk: Table,
    len: usize,
    size: usize,
    limit: usize,
}

impl Cache {
    pub fn new(limit: usize) -> Cache {
        Cache {
            car: Table::default(),
            walk: Table::default(),
            len: 0,
            size: 0,
            limit,
        }
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    /// 結果の数。
    pub fn len(&self) -> usize {
        self.len
    }

    /// 結果の大きさの和。数え方は [`super::DEFAULT_CACHE_LIMIT`] にある。
    pub fn size(&self) -> usize {
        self.size
    }

    pub fn get(&self, k: &Key) -> Option<&Option<Variants>> {
        match k.mode {
            LaneMode::Car => &self.car,
            LaneMode::Sidewalk => &self.walk,
        }
        .get(k)
    }

    /// 鍵の順に並ぶ新しい結果 `fresh` を覚える。上限を超えるなら、先に全部捨てる。それでも収まらなければ、
    /// 収まるところまでを覚え、残りは捨てる。
    pub fn extend(&mut self, fresh: Vec<(Key, Option<Variants>)>) {
        let more: usize = fresh.iter().map(|(_, v)| size_of(v)).sum();
        if self.size + more > self.limit {
            self.clear();
        }
        for (k, v) in fresh {
            let n = size_of(&v);
            if self.size + n > self.limit {
                break;
            }
            let table = match k.mode {
                LaneMode::Car => &mut self.car,
                LaneMode::Sidewalk => &mut self.walk,
            };
            let old = table.insert(k, v);
            debug_assert!(old.is_none(), "覚えている結果をもう一度探した");
            self.size += n;
            self.len += 1;
        }
    }

    pub fn clear(&mut self) {
        *self = Cache::new(self.limit);
    }

    /// 車の結果だけを捨てる。
    pub fn forget_cars(&mut self) {
        self.car = Table::default();
        (self.len, self.size) = self.walk.totals();
    }

    /// 数え直した、車の結果の数、歩く結果の数、大きさの和。
    #[cfg(test)]
    pub fn recount(&self) -> (usize, usize, usize) {
        let (car, walk) = (self.car.totals(), self.walk.totals());
        (car.0, walk.0, car.1 + walk.1)
    }
}
