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
struct Table {
    rows: Vec<Row>,
    /// 結果の数。
    len: usize,
    /// 結果の大きさ（[`size_of`]）の和。
    size: usize,
}

impl Table {
    fn slot(link: LinkId) -> usize {
        link.segment.index as usize * 2 + link.dir as usize
    }

    fn get(&self, k: &Key) -> Option<&Option<Variants>> {
        let row = self.rows.get(Table::slot(k.from))?;
        let i = row
            .binary_search_by_key(&(k.to, k.from), |(ends, _)| *ends)
            .ok()?;
        Some(&row[i].1)
    }

    /// まだ覚えていない鍵 `k` の、大きさ `size` の結果を入れる。
    fn insert(&mut self, k: Key, v: Option<Variants>, size: usize) {
        let slot = Table::slot(k.from);
        if self.rows.len() <= slot {
            self.rows.resize_with(slot + 1, Vec::new);
        }
        let row = &mut self.rows[slot];
        match row.binary_search_by_key(&(k.to, k.from), |(ends, _)| *ends) {
            Ok(_) => debug_assert!(false, "覚えている結果をもう一度探した"),
            Err(i) => {
                row.insert(i, ((k.to, k.from), v));
                self.len += 1;
                self.size += size;
            }
        }
    }

    /// 数え直した、結果の数と大きさの和。
    #[cfg(test)]
    fn totals(&self) -> (usize, usize) {
        self.rows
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

/// 捨てた表を、何回の [`Cache::sweep`] に分けて解放するか。
const SWEEPS: usize = 32;

/// 捨てた表のうち、まだ解放していない並び。何万もの経路を 1 度に解放すると 1 ステップが重くなるので、少しずつ行う。
/// 引くことはないので、写すときは持っていかない。
#[derive(Debug, Default)]
struct Dropped {
    rows: Vec<Row>,
    /// 1 回に解放する並びの数。
    share: usize,
}

impl Clone for Dropped {
    fn clone(&self) -> Dropped {
        Dropped::default()
    }
}

impl Dropped {
    /// 表 `t` を引き取る。前に捨てた分が残っていれば、溜め込まないようにここで解放する。
    fn take(&mut self, t: Table) {
        if t.rows.is_empty() {
            return;
        }
        self.share = t.rows.len().div_ceil(SWEEPS);
        self.rows = t.rows;
    }

    fn sweep(&mut self) {
        self.rows
            .truncate(self.rows.len().saturating_sub(self.share));
        if self.rows.is_empty() {
            self.rows = Vec::new();
        }
    }
}

/// 覚えた結果。大きさは上限を超えない。捨てたばかりの結果は、解放し終えるまで上限とは別にメモリに残る。
#[derive(Clone, Debug)]
pub(super) struct Cache {
    car: Table,
    walk: Table,
    dropped: [Dropped; 2],
    limit: usize,
}

impl Cache {
    pub fn new(limit: usize) -> Cache {
        Cache {
            car: Table::default(),
            walk: Table::default(),
            dropped: Default::default(),
            limit,
        }
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    /// 結果の数。
    pub fn len(&self) -> usize {
        self.car.len + self.walk.len
    }

    /// 結果の大きさの和。数え方は [`super::DEFAULT_CACHE_LIMIT`] にある。
    pub fn size(&self) -> usize {
        self.car.size + self.walk.size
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
        if self.size() + more > self.limit {
            self.clear();
        }
        for (k, v) in fresh {
            let n = size_of(&v);
            if self.size() + n > self.limit {
                break;
            }
            let table = match k.mode {
                LaneMode::Car => &mut self.car,
                LaneMode::Sidewalk => &mut self.walk,
            };
            table.insert(k, v, n);
        }
    }

    pub fn clear(&mut self) {
        self.dropped[1].take(core::mem::take(&mut self.walk));
        self.forget_cars();
    }

    /// 車の結果だけを捨てる。
    pub fn forget_cars(&mut self) {
        self.dropped[0].take(core::mem::take(&mut self.car));
    }

    /// 捨てた結果を少しだけ解放する。毎ステップ呼ぶ。
    pub fn sweep(&mut self) {
        for d in &mut self.dropped {
            d.sweep();
        }
    }

    /// 数え直した、車の結果の数、歩く結果の数、大きさの和。
    #[cfg(test)]
    pub fn recount(&self) -> (usize, usize, usize) {
        let (car, walk) = (self.car.totals(), self.walk.totals());
        (car.0, walk.0, car.1 + walk.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: usize) -> Table {
        Table {
            rows: vec![Vec::new(); rows],
            ..Table::default()
        }
    }

    /// 捨てた表は、決まった回数の片付けで空になる。
    #[test]
    fn dropped_tables_are_freed_in_a_fixed_number_of_sweeps() {
        for n in [1, SWEEPS, SWEEPS * 10 + 1] {
            let mut d = Dropped::default();
            d.take(table(n));
            assert_eq!(d.rows.len(), n);
            // 空の表を捨てても、残りはそのままである。
            d.take(table(0));
            assert_eq!(d.rows.len(), n);
            for _ in 0..SWEEPS {
                d.sweep();
            }
            assert!(d.rows.is_empty());
        }
    }
}
