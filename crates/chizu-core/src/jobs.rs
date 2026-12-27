//! 職場の割り当て。
//!
//! 割り当て方は [`assign_jobs`] の 1 つに閉じ込める。職のない住民は ID の順に、家から出入口の
//! 直線距離が近い順に [`JOB_CANDIDATES`] 件の空きのある職場を候補にし、近いほど選ばれやすく 1 件を選ぶ。
//! 道のりは測らない。すでに勤めている住民の一部も、職場の更新のたびに、近い職場へ乗り換えるかを見直す。
//! 空きがない街でも職場が近くなっていくよう、2 人の職場の入れ替えもする。

use std::collections::{BTreeMap, BTreeSet};

use crate::building::{Building, Buildings};
use crate::citizens::{Activity, Population, WORKING_AGES};
use crate::command::ZoneKind;
use crate::id::{BuildingId, CitizenId};
use crate::movement::map_many;
use crate::network::TILE_MM;
use crate::rng::{Pcg32, RngPurpose, rng};
use crate::tile::TilePos;
use crate::units::Tick;
use crate::world::people::{DEPARTURE_SPREAD, Shift};

/// 職場を選ぶ候補の数。家から近い順にこの数だけ取り、近いほど重くする。
pub const JOB_CANDIDATES: usize = 24;

/// すでに勤めている住民が、職場の更新のたびに乗り換えを見直す割合（%）。
pub const RECONSIDER_PERCENT: u32 = 5;

/// 2 人の職場を入れ替えるのに要る、1 人ずつの通う距離の縮み（%）。小さな得のために職場を変え続けないようにする。
const SWAP_GAIN_PERCENT: u64 = 20;

/// 空きを探す格子の 1 辺のマス数。
const CELL: i64 = 16;

/// 空きのある職場がこの数以下なら、輪をたどらずに、空きのあるセルを直接見る。
/// 数えるのは職場の数なので、狭い範囲に空きが何千もあるときは、輪をたどって打ち切る。
const DIRECT_OPEN: usize = JOB_CANDIDATES * 8;

/// 候補をまとめて探す人数。多いほどスレッドに分けやすいが、先に探した候補が途中で埋まり、探し直すことが増える。
const NEAREST_BLOCK: usize = 512;

/// 家から職場までの出入口の直線距離（m）。小数点以下は切り捨てる。
/// 通勤の手段を決める距離（`movement::commute` の `far_enough`）と同じ式で測る。
pub fn commute_meters(home: &Building, work: &Building) -> u64 {
    let d2 = u128::from(tile_distance_sq(home.front, work.front));
    let tile_mm = u128::from(TILE_MM.unsigned_abs());
    let mm = d2.saturating_mul(tile_mm * tile_mm).isqrt();
    u64::try_from(mm / 1_000).unwrap_or(u64::MAX)
}

/// 2 つのマスの距離の 2 乗（マス単位）。
fn tile_distance_sq(a: TilePos, b: TilePos) -> u64 {
    let dx = a.x.abs_diff(b.x);
    let dy = a.y.abs_diff(b.y);
    dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
}

fn cell_of(p: TilePos) -> (i64, i64) {
    (p.x.div_euclid(CELL), p.y.div_euclid(CELL))
}

/// 候補の 1 件。距離の 2 乗、職場の ID、格子の中の添え字。
type Candidate = (u64, BuildingId, usize);

/// 空きのある職場を、格子に分けて持つ。近い順に探すために使う。
struct OpenJobs {
    /// 格子の左上の角（セル座標）。
    origin: (i64, i64),
    /// 格子の幅と高さ（セルの数）。
    size: (i64, i64),
    /// セルごとの、職場の ID、出入口のマス、残りの空き。
    cells: Vec<Vec<(BuildingId, TilePos, u64)>>,
    /// 空きのある職場の数。
    open: usize,
    /// 空きのある職場を持つセルの添え字。空きが少ないときに、格子をたどらず直接見るために持つ。
    live: BTreeSet<usize>,
    /// [`Self::each_nearest`] が候補をまとめて探したあとに、空きが尽きた職場。
    filled: BTreeSet<BuildingId>,
}

impl OpenJobs {
    fn new(open: &BTreeMap<BuildingId, (TilePos, u64)>) -> OpenJobs {
        if open.is_empty() {
            return OpenJobs {
                origin: (0, 0),
                size: (0, 0),
                cells: Vec::new(),
                open: 0,
                live: BTreeSet::new(),
                filled: BTreeSet::new(),
            };
        }
        let mut lo = (i64::MAX, i64::MAX);
        let mut hi = (i64::MIN, i64::MIN);
        for (at, _) in open.values() {
            let c = cell_of(*at);
            lo = (lo.0.min(c.0), lo.1.min(c.1));
            hi = (hi.0.max(c.0), hi.1.max(c.1));
        }
        let size = (hi.0 - lo.0 + 1, hi.1 - lo.1 + 1);
        let mut cells = vec![Vec::new(); (size.0 * size.1) as usize];
        let mut live = BTreeSet::new();
        for (id, (at, left)) in open {
            let c = cell_of(*at);
            let idx = ((c.1 - lo.1) * size.0 + (c.0 - lo.0)) as usize;
            cells[idx].push((*id, *at, *left));
            live.insert(idx);
        }
        OpenJobs {
            origin: lo,
            size,
            cells,
            open: open.len(),
            live,
            filled: BTreeSet::new(),
        }
    }

    /// 1 つのセルの職場を、近い順の候補 `near`（長さ `k` まで）に入れる。
    fn scan(&self, cx: i64, cy: i64, from: TilePos, k: usize, near: &mut Vec<Candidate>) {
        let idx = ((cy - self.origin.1) * self.size.0 + (cx - self.origin.0)) as usize;
        self.scan_cell(idx, from, k, near);
    }

    fn scan_cell(&self, idx: usize, from: TilePos, k: usize, near: &mut Vec<Candidate>) {
        for (id, at, _) in &self.cells[idx] {
            let key = (tile_distance_sq(from, *at), *id, idx);
            let pos = near.partition_point(|c| (c.0, c.1) < (key.0, key.1));
            if pos < k {
                near.insert(pos, key);
                near.truncate(k);
            }
        }
    }

    /// `from` に近い空きのある職場を、近い順（同じ距離なら ID の小さい順）に最大 `k` 件返す。
    fn nearest(&self, from: TilePos, k: usize) -> Vec<Candidate> {
        let mut near = Vec::with_capacity(k + 1);
        if self.open == 0 || k == 0 {
            return near;
        }
        // 空きのある職場が少ないときは、輪をたどらず、空きのあるセルだけを直接見る。
        if self.open <= k.max(DIRECT_OPEN) {
            for idx in &self.live {
                self.scan_cell(*idx, from, k, &mut near);
            }
            return near;
        }
        let (hx, hy) = cell_of(from);
        let (x0, y0) = self.origin;
        let (x1, y1) = (x0 + self.size.0 - 1, y0 + self.size.1 - 1);
        let max_ring = (hx - x0)
            .abs()
            .max((hx - x1).abs())
            .max((hy - y0).abs())
            .max((hy - y1).abs());
        for r in 0..=max_ring {
            // r 番目の輪のセルは、家から (r - 1) * CELL マスより近くない。
            if near.len() == k {
                let far = near[k - 1].0;
                let lower = ((r - 1).max(0) * CELL) as u64;
                if far <= lower * lower {
                    break;
                }
            }
            for cy in (hy - r).max(y0)..=(hy + r).min(y1) {
                if (cy - hy).abs() == r {
                    for cx in (hx - r).max(x0)..=(hx + r).min(x1) {
                        self.scan(cx, cy, from, k, &mut near);
                    }
                } else {
                    for cx in [hx - r, hx + r] {
                        if (x0..=x1).contains(&cx) {
                            self.scan(cx, cy, from, k, &mut near);
                        }
                    }
                }
            }
        }
        near
    }

    /// 候補 `c` の職場の空きを 1 つ埋める。
    fn take(&mut self, c: Candidate) {
        let cell = &mut self.cells[c.2];
        let Some(pos) = cell.iter().position(|(b, _, _)| *b == c.1) else {
            return;
        };
        cell[pos].2 -= 1;
        if cell[pos].2 == 0 {
            cell.remove(pos);
            self.open -= 1;
            self.filled.insert(c.1);
            if cell.is_empty() {
                self.live.remove(&c.2);
            }
        }
    }

    /// `seekers` のそれぞれについて、順に、家の出入口 `from` に近い候補を [`JOB_CANDIDATES`] 件まで `f` に渡す。
    /// `f` が真を返すあいだ続ける。
    ///
    /// 候補は [`NEAREST_BLOCK`] 人分ずつ、並列に先に探しておく。空きは減るだけなので、先に探した候補の職場が
    /// どれも埋まっていなければ、番が来てから探したものと同じである。1 つでも埋まっていれば、その人だけ探し直す。
    fn each_nearest<T: Sync>(
        &mut self,
        seekers: &[T],
        from: impl Fn(&T) -> TilePos + Send + Sync,
        mut f: impl FnMut(&mut OpenJobs, &T, &[Candidate]) -> bool,
    ) {
        for block in seekers.chunks(NEAREST_BLOCK) {
            self.filled.clear();
            let this = &*self;
            let found = map_many(block, |s| this.nearest(from(s), JOB_CANDIDATES));
            for (s, mut near) in block.iter().zip(found) {
                if !self.filled.is_empty() && near.iter().any(|c| self.filled.contains(&c.1)) {
                    near = self.nearest(from(s), JOB_CANDIDATES);
                }
                if !f(self, s, &near) {
                    return;
                }
            }
        }
    }
}

/// 近い順の候補 `near` から、近いほど選ばれやすく 1 件を選ぶ。
/// 近い順に n、…、1 の重みを付ける（n は候補の数）。
fn pick(near: &[Candidate], r: &mut Pcg32) -> Option<Candidate> {
    let n = u32::try_from(near.len()).ok()?;
    if n == 0 {
        return None;
    }
    let mut roll = r.below(n.checked_mul(n.checked_add(1)?)? / 2);
    for (rank, c) in (0_u32..).zip(near) {
        let weight = n - rank;
        if roll < weight {
            return Some(*c);
        }
        roll -= weight;
    }
    None
}

/// 職場を入れ替える相手を探す住民。`home` は家の、`at` は職場 `work` の出入口である。
struct Swapper {
    id: CitizenId,
    home: TilePos,
    work: BuildingId,
    zone: ZoneKind,
    at: TilePos,
}

impl Swapper {
    /// 職場が `at` にあるときの、家からの直線距離（マスの 1/256）。
    fn far(&self, at: TilePos) -> u64 {
        (tile_distance_sq(self.home, at) << 16).isqrt()
    }

    /// 区画 `zone` の職場へ移っても、働く時間帯がほぼ同じか。昼の勤めと夕方や夜の組のあいだで移ると、
    /// 働いたすぐあとにまた出勤するか、その日の出勤を飛ばす。
    fn keeps_hours(&self, zone: ZoneKind, seed: u64) -> bool {
        let leave = |z| Shift::of_worker(z, seed, self.id).leave_home;
        zone == self.zone || leave(zone).abs_diff(leave(self.zone)) <= DEPARTURE_SPREAD
    }
}

/// 職場を入れ替える住民と、その新しい職場を返す。
///
/// 職場がほとんど埋まった街では、空きへ乗り換えるだけでは、遠くへ通う住民がいつまでも遠くへ通い続ける。
/// 1 人が近い職場へ移り、空いた所に別の人が入る、という転職の連なりを、2 人の入れ替えで表す。
/// 2 人とも [`SWAP_GAIN_PERCENT`]% より多く近くなり、働く時間帯がほぼ変わらないときだけ入れ替える。
/// `people` の順に、この中の誰かが働く職場のうち家に近い [`JOB_CANDIDATES`] 件から、2 人の距離の和がいちばん縮む相手を選ぶ。
/// 同じだけ縮むなら、近い職場の、先に並ぶ人にする。1 人は 1 回だけ入れ替わる。
fn swap_jobs(people: &[Swapper], seed: u64) -> Vec<(CitizenId, BuildingId)> {
    let mut staff: BTreeMap<BuildingId, Vec<usize>> = BTreeMap::new();
    let mut open: BTreeMap<BuildingId, (TilePos, u64)> = BTreeMap::new();
    for (i, p) in people.iter().enumerate() {
        staff.entry(p.work).or_default().push(i);
        open.entry(p.work).or_insert((p.at, 0)).1 += 1;
    }
    let jobs = OpenJobs::new(&open);
    let near = map_many(people, |p| jobs.nearest(p.home, JOB_CANDIDATES));
    let now: Vec<u64> = people.iter().map(|p| p.far(p.at)).collect();
    let enough = |old: u64, new: u64| new * 100 < old * (100 - SWAP_GAIN_PERCENT);
    let mut done = vec![false; people.len()];
    let mut out = Vec::new();
    for (i, a) in people.iter().enumerate() {
        if done[i] {
            continue;
        }
        let mut best: Option<(u64, usize)> = None;
        for (_, work, _) in &near[i] {
            let staff = &staff[work];
            // 同じ職場の人は、出入口も区画も同じである。
            let there = &people[staff[0]];
            let new = a.far(there.at);
            if !enough(now[i], new) || !a.keeps_hours(there.zone, seed) {
                continue;
            }
            for &j in staff {
                let b = &people[j];
                if done[j] {
                    continue;
                }
                let b_new = b.far(a.at);
                if !enough(now[j], b_new) || !b.keeps_hours(a.zone, seed) {
                    continue;
                }
                let gain = now[i] + now[j] - new - b_new;
                if best.is_none_or(|(g, _)| gain > g) {
                    best = Some((gain, j));
                }
            }
        }
        if let Some((_, j)) = best {
            (done[i], done[j]) = (true, true);
            out.push((a.id, people[j].work));
            out.push((people[j].id, a.work));
        }
    }
    out
}

/// 職場を変える住民と、その新しい職場を、住民の ID の順に返す。
///
/// 職場の上限は、区画の種類ごとの税率のもとで雇える数（[`crate::building::Building::workplaces_at`]）である。
///
/// - 消えた建物の職場や、上限を超えた職場は外す。上限を超えたときは、ID の大きい住民から外す。
/// - 職のない働く年齢の住民に、職場の空きを割り当てる。住民は ID の順に選び、家のない住民には割り当てない。
///   家から出入口の直線距離が近い順に [`JOB_CANDIDATES`] 件の空きを候補にし、近いほど重く、
///   種と住民の ID と `tick` から作った乱数で 1 件選ぶ。同じ距離なら建物の ID が小さいほうを近いとする。
/// - 家で出発を待っている住民のうち、ID と `tick` で決まる [`RECONSIDER_PERCENT`]% は、同じ選び方で候補を選び、
///   今の職場までの距離の半分以下なら乗り換える。外した職場の空きは、次の更新から使える。
///   乗り換えなかった人どうしは、職場を入れ替えると 2 人とも近くなるなら入れ替える（[`swap_jobs`]）。
pub fn assign_jobs(
    population: &Population,
    buildings: &Buildings,
    tax_permille: [u16; 4],
    seed: u64,
    tick: Tick,
) -> Vec<(CitizenId, Option<BuildingId>)> {
    // 建物ごとの残りの空き。建物の添え字で引く。
    let mut vacancy = vec![0; buildings.slots()];
    for (id, b) in buildings.iter() {
        vacancy[id.slot()] = b.workplaces_at(tax_permille[b.zone.kind().index()]);
    }
    let mut changes = BTreeMap::new();
    let mut seekers = Vec::new();
    let mut employed = Vec::new();
    for id in population.citizen_ids() {
        match population.workplace(id) {
            Some(w) if buildings.get(w).is_some() && vacancy[w.slot()] > 0 => {
                vacancy[w.slot()] -= 1;
                employed.push((id, w));
            }
            Some(_) => {
                changes.insert(id, None);
                seekers.push(id);
            }
            None => seekers.push(id),
        }
    }
    let open: BTreeMap<BuildingId, (TilePos, u64)> = buildings
        .iter()
        .map(|(id, b)| (id, (b.front, vacancy[id.slot()])))
        .filter(|(_, (_, left))| *left > 0)
        .collect();
    let mut jobs = OpenJobs::new(&open);
    let home_of = |id: CitizenId| {
        let row = population.citizen(id)?;
        population
            .home(row.household)
            .flatten()
            .and_then(|h| buildings.get(h))
    };
    let r_of = |id: CitizenId| rng(seed, RngPurpose::JobAssignment, u64::from(id.index), tick);
    let seekers: Vec<(CitizenId, TilePos)> = seekers
        .into_iter()
        .filter(|id| {
            let row = population.citizen(*id).expect("いる住民の行がない");
            WORKING_AGES.contains(&row.age)
        })
        .filter_map(|id| Some((id, home_of(id)?.front)))
        .collect();
    jobs.each_nearest(
        &seekers,
        |(_, home)| *home,
        |jobs, (id, _), near| {
            let Some(c) = pick(near, &mut r_of(*id)) else {
                return false;
            };
            jobs.take(c);
            changes.insert(*id, Some(c.1));
            true
        },
    );
    // 今の職場を見直す住民。家と今の職場の出入口と、続きを引く乱数を持つ。
    let reconsider = |(id, work): &(CitizenId, BuildingId)| {
        let mut r = r_of(*id);
        if r.below(100) >= RECONSIDER_PERCENT {
            return None;
        }
        let row = population.citizen(*id).expect("いる住民の行がない");
        // 通勤の途中や、職場や店にいる住民の予定は動かさない。
        if row.trip.is_some() || row.schedule.next != Activity::Work {
            return None;
        }
        let (home, now) = (home_of(*id)?, buildings.get(*work)?);
        Some((*id, home.front, now.front, r))
    };
    let movers: Vec<_> = map_many(&employed, reconsider)
        .into_iter()
        .flatten()
        .collect();
    jobs.each_nearest(
        &movers,
        |(_, home, _, _)| *home,
        |jobs, (id, home, now, r), near| {
            if let Some(c) = pick(near, &mut r.clone())
                && c.0.saturating_mul(4) <= tile_distance_sq(*home, *now)
            {
                jobs.take(c);
                changes.insert(*id, Some(c.1));
            }
            true
        },
    );
    let staying: Vec<Swapper> = movers
        .iter()
        .filter(|(id, ..)| !changes.contains_key(id))
        .filter_map(|&(id, home, at, _)| {
            let work = population.workplace(id)?;
            let zone = buildings.get(work)?.zone.kind();
            Some(Swapper {
                id,
                home,
                work,
                zone,
                at,
            })
        })
        .collect();
    changes.extend(
        swap_jobs(&staying, seed)
            .into_iter()
            .map(|(id, w)| (id, Some(w))),
    );
    changes.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(index: u32) -> BuildingId {
        BuildingId {
            index,
            generation: 0,
        }
    }

    fn random_open(seed: u64, n: u32) -> BTreeMap<BuildingId, (TilePos, u64)> {
        let mut state = seed;
        let mut next = |m: i64| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((state >> 33) as i64) % m
        };
        (0..n)
            .map(|i| {
                let at = TilePos::new(next(300) - 100, next(200) - 50);
                (id(i), (at, 1 + next(3) as u64))
            })
            .collect()
    }

    /// 格子で探した近い順の候補は、全部を見比べて並べた先頭と同じになる。空きが尽きるまで続ける。
    /// 建物が多いと輪をたどる探し方、少ない（または減った）と空きのあるセルを直接見る探し方を通る。
    fn check_against_brute_force(n: u32) {
        let open = random_open(12345, n);
        let mut brute: Vec<(BuildingId, TilePos, u64)> =
            open.iter().map(|(i, (p, n))| (*i, *p, *n)).collect();
        let mut jobs = OpenJobs::new(&open);
        let mut state = 7u64;
        let mut takes = 0;
        loop {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let from = TilePos::new(
                ((state >> 33) % 500) as i64 - 200,
                ((state >> 20) % 400) as i64 - 150,
            );
            let mut want: Vec<(u64, BuildingId)> = brute
                .iter()
                .filter(|(_, _, n)| *n > 0)
                .map(|(i, p, _)| (tile_distance_sq(from, *p), *i))
                .collect();
            want.sort();
            want.truncate(JOB_CANDIDATES);
            let got = jobs.nearest(from, JOB_CANDIDATES);
            assert_eq!(got.iter().map(|c| (c.0, c.1)).collect::<Vec<_>>(), want);
            let Some(c) = got.first().copied() else {
                break;
            };
            jobs.take(c);
            brute.iter_mut().find(|(i, _, _)| *i == c.1).unwrap().2 -= 1;
            takes += 1;
        }
        assert!(takes > 0);
    }

    #[test]
    fn nearest_matches_brute_force() {
        check_against_brute_force(600);
        check_against_brute_force(60);
        check_against_brute_force(5);
    }

    /// 先にまとめて探した候補を使っても、1 人ずつ番が来てから探したときと同じ職場が埋まる。
    /// 空きより人を多くし、まとめて探したあとに埋まる職場が何度も出るようにする。
    #[test]
    fn searching_ahead_picks_the_same_jobs() {
        let open = random_open(99, 700);
        let total: u64 = open.values().map(|(_, left)| left).sum();
        let homes: Vec<(u32, TilePos)> = (0..u32::try_from(total).unwrap() + 100)
            .map(|i| {
                let k = i64::from(i);
                (i, TilePos::new(k * 37 % 300 - 100, k * 53 % 200 - 50))
            })
            .collect();
        assert!(homes.len() > NEAREST_BLOCK * 2);
        let r_of = |i: u32| rng(1, RngPurpose::JobAssignment, u64::from(i), Tick(0));
        let mut one_by_one = Vec::new();
        let mut jobs = OpenJobs::new(&open);
        for (i, home) in &homes {
            let Some(c) = pick(&jobs.nearest(*home, JOB_CANDIDATES), &mut r_of(*i)) else {
                break;
            };
            jobs.take(c);
            one_by_one.push((*i, c.1));
        }
        assert_eq!(one_by_one.len() as u64, total);
        let mut ahead = Vec::new();
        OpenJobs::new(&open).each_nearest(
            &homes,
            |(_, home)| *home,
            |jobs, (i, _), near| {
                let Some(c) = pick(near, &mut r_of(*i)) else {
                    return false;
                };
                jobs.take(c);
                ahead.push((*i, c.1));
                true
            },
        );
        assert_eq!(ahead, one_by_one);
    }

    /// 同じ距離の職場は、建物の ID の小さい順に並ぶ。
    #[test]
    fn equal_distances_go_by_building_id() {
        let at = |x, y| (TilePos::new(x, y), 1);
        let open: BTreeMap<_, _> = [
            (id(5), at(10, 0)),
            (id(2), at(-10, 0)),
            (id(9), at(0, 10)),
            (id(1), at(0, -10)),
            (id(3), at(1, 0)),
        ]
        .into_iter()
        .collect();
        let jobs = OpenJobs::new(&open);
        let got: Vec<u32> = jobs
            .nearest(TilePos::new(0, 0), 5)
            .iter()
            .map(|c| c.1.index)
            .collect();
        assert_eq!(got, [3, 1, 2, 5, 9]);
        let got: Vec<u32> = jobs
            .nearest(TilePos::new(0, 0), 3)
            .iter()
            .map(|c| c.1.index)
            .collect();
        assert_eq!(got, [3, 1, 2]);
    }

    /// 横一列の街で、家 `home` から職場 `work`（位置は `at`）へ通う住民。
    fn swapper(index: u32, home: i64, work: u32, at: i64) -> Swapper {
        Swapper {
            id: CitizenId {
                index,
                generation: 0,
            },
            home: TilePos::new(home, 0),
            work: id(work),
            zone: ZoneKind::Office,
            at: TilePos::new(at, 0),
        }
    }

    fn swapped(people: &[Swapper]) -> Vec<(u32, u32)> {
        let swaps = swap_jobs(people, 1);
        swaps.iter().map(|(c, w)| (c.index, w.index)).collect()
    }

    /// 互いの家のそばへ通う 2 人は職場を入れ替え、人数は職場ごとに変わらない。1 人は 1 回だけ入れ替わる。
    #[test]
    fn crossed_commuters_swap_jobs_once() {
        let two = [swapper(0, 0, 7, 100), swapper(1, 95, 8, 5)];
        assert_eq!(swapped(&two), [(0, 8), (1, 7)]);
        let three = [
            swapper(0, 0, 7, 100),
            swapper(1, 80, 8, 5),
            swapper(2, 95, 8, 5),
        ];
        // いちばん縮む相手を選び、残った 1 人は入れ替わらない。
        assert_eq!(swapped(&three), [(0, 8), (2, 7)]);
    }

    /// どちらかが遠くなるときと、縮みが小さいときは入れ替えない。
    #[test]
    fn jobs_are_not_swapped_for_a_loss_or_a_small_gain() {
        // 1 人めは近くなるが、2 人めは遠くなる。
        assert!(swapped(&[swapper(0, 0, 7, 100), swapper(1, 0, 8, 5)]).is_empty());
        // 2 人とも近くなるが、1 人は 1 割しか縮まない。
        assert!(swapped(&[swapper(0, 0, 7, 100), swapper(1, 190, 8, 90)]).is_empty());
        // 同じ職場どうしと、1 人だけのとき。
        assert!(swapped(&[swapper(0, 0, 7, 50), swapper(1, 90, 7, 50)]).is_empty());
        assert!(swapped(&[swapper(0, 0, 7, 50)]).is_empty());
        assert!(swapped(&[]).is_empty());
    }

    /// 昼の勤めと、工場の夕方や夜の組のあいだでは入れ替えない。昼の勤めどうしなら入れ替える。
    #[test]
    fn jobs_are_swapped_only_within_the_same_hours() {
        let (mut day, mut odd) = (0, 0);
        for k in 0..200 {
            let office = swapper(k, 0, 7, 100);
            let factory = Swapper {
                zone: ZoneKind::Industrial,
                ..swapper(1_000 + k, 95, 8, 5)
            };
            // 工場へ移る人が夕方か夜の組になるか、工場から移る人がいま夕方か夜の組なら、入れ替えない。
            let morning = |c: &Swapper| {
                let zones = [ZoneKind::Office, ZoneKind::Industrial];
                let [a, b] = zones.map(|z| Shift::of_worker(z, 1, c.id).leave_home);
                a.abs_diff(b) <= DEPARTURE_SPREAD
            };
            let expected = morning(&office) && morning(&factory);
            assert_eq!(!swapped(&[office, factory]).is_empty(), expected);
            *(if expected { &mut day } else { &mut odd }) += 1;
        }
        assert!(day > 20 && odd > 20, "{day} {odd}");
    }

    /// 近い候補ほど選ばれやすく、遠い候補も選ばれる。同じ乱数なら同じ結果になる。
    #[test]
    fn nearer_candidates_are_picked_more_often() {
        let near: Vec<Candidate> = (0..4).map(|i| (u64::from(i), id(i), 0)).collect();
        let mut count = [0u32; 4];
        for k in 0..4000 {
            let mut r = rng(1, RngPurpose::JobAssignment, k, Tick(0));
            let c = pick(&near, &mut r).unwrap();
            count[c.1.index as usize] += 1;
            let mut r2 = rng(1, RngPurpose::JobAssignment, k, Tick(0));
            assert_eq!(pick(&near, &mut r2).unwrap().1, c.1);
        }
        assert!(count.windows(2).all(|w| w[0] > w[1]), "{count:?}");
        assert!(count[3] > 0);
        assert!(pick(&[], &mut rng(1, RngPurpose::JobAssignment, 0, Tick(0))).is_none());
    }
}
