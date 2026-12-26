//! A* の残りの費用の下限を、目印の頂点までの最短の費用から求める。
//!
//! 直線の距離をいちばん速い道の速さで割った下限は、混んだ道や遅い道ばかりの街では実際の費用よりずっと小さく、
//! 探索が広がりすぎる。そこで、街に散らばる頂点を目印に選び、すべての頂点から目印まで（`to`）と、目印からすべての頂点まで
//! （`from`）の最短の費用を先に求める。三角不等式から、`v` から `t` までの費用は `to(v) − to(t)` と
//! `from(t) − from(v)` のどちらよりも小さくならない。
//!
//! 下限は探索が広がる範囲だけを変える。見つかる経路は変わらない（[`super::astar`]）。

use core::cmp::Reverse;

use super::astar::{Scratch, Toward, distances};
use super::graph::Graph;

/// 目印の数。
const COUNT: usize = 16;

/// 1 回の探索で使う下限の数。出発から見て値の大きいものから選ぶ。
const ACTIVE: usize = 3;

/// 目印にたどり着けない（目印からたどり着けない）頂点の印。
const NONE: u32 = u32::MAX;

/// 1 つの頂点の、目印までの費用と目印からの費用。
#[derive(Clone, Copy, Debug)]
struct Row {
    to: [u32; COUNT],
    from: [u32; COUNT],
}

/// グラフのすべての頂点の、目印とのあいだの費用。グラフの費用が変わったら作り直す。
#[derive(Clone, Debug)]
pub(crate) struct Landmarks {
    rows: Vec<Row>,
}

impl Landmarks {
    /// グラフ `g` のいまの費用で求める。費用が大きすぎて持てないときと、頂点がないときは `None`。
    ///
    /// 次の目印を選ぶには前の目印からの費用が要るので、目印からの費用は順に求める。目印までの費用は選び方に
    /// 使わないので、目印が決まるたびに別のスレッドに任せる。
    pub fn of(g: &Graph) -> Option<Landmarks> {
        let main = g.main_component();
        let first = *main.first()?;
        let mut to: [Option<Vec<u32>>; COUNT] = Default::default();
        #[cfg(feature = "parallel")]
        let from = rayon::scope(|scope| {
            let mut slots = to.iter_mut();
            choose(g, &main, first, |m| {
                let slot = slots.next().expect("目印が多すぎる");
                scope.spawn(move |_| *slot = costs_to(g, m));
            })
        })?;
        #[cfg(not(feature = "parallel"))]
        let from = {
            let mut slots = to.iter_mut();
            choose(g, &main, first, |m| {
                *slots.next().expect("目印が多すぎる") = costs_to(g, m);
            })?
        };
        let mut rows = vec![
            Row {
                to: [NONE; COUNT],
                from: [NONE; COUNT],
            };
            g.vertex_count()
        ];
        for (k, (to, from)) in to.into_iter().zip(from).enumerate() {
            for ((row, to), from) in rows.iter_mut().zip(to?).zip(from) {
                (row.to[k], row.from[k]) = (to, from);
            }
        }
        Some(Landmarks { rows })
    }

    /// 頂点 `v` を出てから頂点 `target` を通り終えるまでの費用の下限。
    pub fn bound(&self, v: u32, target: u32) -> u64 {
        let all = (0..COUNT * 2).map(|i| self.one(i, v, target));
        u64::from(all.max().unwrap_or(0))
    }

    /// `v` から `target` へ探すときに使う下限を選ぶ。頂点ごとに全部を比べるより、探索がずっと軽い。
    pub fn pick(&self, v: u32, target: u32) -> Picked<'_> {
        let mut all: [(Reverse<u32>, usize); COUNT * 2] =
            core::array::from_fn(|i| (Reverse(self.one(i, v, target)), i));
        all.sort_unstable();
        Picked {
            table: self,
            active: core::array::from_fn(|i| all[i].1),
        }
    }

    /// `i` 番目の下限。`target` にたどり着けないと分かれば [`NONE`] を返す。偶数は目印までの費用、奇数は目印からの費用から求める。
    fn one(&self, i: usize, v: u32, target: u32) -> u32 {
        let (v, t) = (&self.rows[v as usize], &self.rows[target as usize]);
        let k = i / 2;
        let (more, less) = if i.is_multiple_of(2) {
            (v.to[k], t.to[k])
        } else {
            (t.from[k], v.from[k])
        };
        if less == NONE {
            return 0;
        }
        // `more` だけがなければ、`v` から `target` へはたどり着けない。0 とすると、辺を 1 本進んだだけで下限が
        // 急に下がり、行き先が 2 つの探索が最短でない距離のまま頂点を閉じてしまうので、いちばん大きい値にする。
        if more == NONE {
            return NONE;
        }
        more.saturating_sub(less)
    }
}

/// 1 回の探索で使う下限の組（[`Landmarks::pick`]）。
#[derive(Clone, Copy, Debug)]
pub(crate) struct Picked<'a> {
    table: &'a Landmarks,
    active: [usize; ACTIVE],
}

impl Picked<'_> {
    /// 頂点 `v` を出てから頂点 `target` を通り終えるまでの費用の下限。
    pub fn bound(&self, v: u32, target: u32) -> u64 {
        let used = self.active.iter().map(|i| self.table.one(*i, v, target));
        u64::from(used.max().unwrap_or(0))
    }
}

/// 目印を [`COUNT`] 個選び、決まるたびに `chosen` に渡す。目印ごとの、目印からすべての頂点までの費用を返す。
fn choose(
    g: &Graph,
    main: &[u32],
    first: u32,
    mut chosen: impl FnMut(u32),
) -> Option<Vec<Vec<u32>>> {
    let mut s = Scratch::default();
    // 前に選んだどの目印からもいちばん遠い頂点を、次の目印にする。始めは番号の最小の頂点から測る。
    distances(g, first, Toward::Forward, &mut s);
    let mut near: Vec<u64> = main.iter().map(|v| s.dist(*v).unwrap_or(0)).collect();
    let mut out = Vec::with_capacity(COUNT);
    for k in 0..COUNT {
        let farthest = near
            .iter()
            .zip(main)
            .max_by_key(|(d, v)| (**d, Reverse(**v)));
        let m = *farthest?.1;
        chosen(m);
        // 目印に入ってから `v` を通り終えるまでの費用。
        distances(g, m, Toward::Forward, &mut s);
        let from = costs(g, |v| s.dist(v))?;
        for (n, v) in near.iter_mut().zip(main) {
            let d = u64::from(from[*v as usize]);
            *n = if k == 0 { d } else { d.min(*n) };
        }
        out.push(from);
    }
    Some(out)
}

/// 頂点ごとの、出てから目印 `m` を通り終えるまでの費用。
fn costs_to(g: &Graph, m: u32) -> Option<Vec<u32>> {
    let mut s = Scratch::default();
    distances(g, m, Toward::Backward, &mut s);
    costs(g, |v| s.dist(v).map(|d| d - g.cost(v)))
}

/// 頂点ごとの費用 `of` を並べる。たどり着けない頂点は [`NONE`] にする。
fn costs(g: &Graph, of: impl Fn(u32) -> Option<u64>) -> Option<Vec<u32>> {
    let count = u32::try_from(g.vertex_count()).ok()?;
    (0..count).map(|v| of(v).map_or(Some(NONE), fit)).collect()
}

/// 費用を 32 ビットに収める。1 つでも収まらなければ、どの頂点の下限もつじつまが合わなくなるので使わない。
fn fit(d: u64) -> Option<u32> {
    u32::try_from(d).ok().filter(|d| *d != NONE)
}
