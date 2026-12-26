//! 世帯ごとの、車を置く枠。
//!
//! 世帯の車は、乗っていないあいだ、世帯に配った枠に停まる。車を持つ世帯の車は、枠を得たときからその枠に停まっている。枠のない世帯は車を持たず、どの移動も歩く。
//! 住宅の駐車場に停められるのは、その建物の自宅の枠を持つ世帯の車だけである。
//! 決め方は `docs/design.md` の 3.7「共同の駐車場」の「3. 世帯と駐車場の結び付け」にある。
//!
//! 自宅の枠は、住宅の駐車場の台数（`Building::parking_spaces`）だけある。建物に住む世帯を ID の順に並べ、
//! 空いている枠を、枠を持たない世帯に順に配る。すでに枠を持つ世帯からは取り上げない。枠を取り上げると、
//! その世帯の停めてある車が、停めてよい台数を超えて残るためである。
//!
//! 車を持つ世帯（[`owns_car`]）のうち自宅の枠のない世帯は、家から [`SHARED_LOT_RADIUS`] マスの中の共同の駐車場の枠を借りる（[`CarPlace::Shared`]）。
//! 借りる駐車場を探すのは `World` で、ここは結果を持つだけである。

use serde::{Deserialize, Serialize};
use smallvec::SmallVec;
use std::collections::BTreeMap;

use crate::id::{BuildingId, HouseholdId};
use crate::movement::LotId;
use crate::rng::{RngPurpose, mix_words};
use crate::state_hash::{StateHash, StateHasher};
use crate::tile::TilePos;
use crate::units::Money;

/// 車を持つ世帯の割合（百分率）。
pub const CAR_OWNERSHIP_PERCENT: u64 = 70;

/// 種 `seed` の街の世帯 `h` が車を持つか。種と世帯の ID だけで決まり、状態には持たない。
/// 車を持たない世帯は、共同の駐車場を借りず、車を置く枠がなくても困らない。
pub fn owns_car(seed: u64, h: HouseholdId) -> bool {
    let words = [u64::from(h.index), u64::from(h.generation)];
    mix_words(seed, RngPurpose::CarOwnership, &words) % 100 < CAR_OWNERSHIP_PERCENT
}

/// 共同の駐車場の、借りた枠 1 つあたりの 1 日の料金。街の料金と、駐車場ごとに決めた料金を持つ。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LotFees {
    /// 街の料金。自分の料金を決めていない駐車場は、この料金を取る。
    city: u16,
    /// 自分の料金を決めた駐車場の、角のマスごとの料金。
    by_lot: BTreeMap<TilePos, u16>,
}

impl LotFees {
    pub(crate) fn new(city: u16) -> LotFees {
        LotFees {
            city,
            by_lot: BTreeMap::new(),
        }
    }

    /// 街の料金。
    pub fn city(&self) -> u16 {
        self.city
    }

    /// 角のマスが `corner` の駐車場の料金。
    pub fn of(&self, corner: TilePos) -> u16 {
        self.own(corner).unwrap_or(self.city)
    }

    /// 角のマスが `corner` の駐車場が決めた自分の料金。街の料金に従うなら `None`。
    pub fn own(&self, corner: TilePos) -> Option<u16> {
        self.by_lot.get(&corner).copied()
    }

    /// 自分の料金を決めた駐車場の、角のマスと料金。角のマスの順に並ぶ。
    pub(crate) fn overrides(&self) -> &BTreeMap<TilePos, u16> {
        &self.by_lot
    }

    pub(crate) fn set_city(&mut self, fee: u16) {
        self.city = fee;
    }

    /// 駐車場 `corner` の料金を決める。`None` なら街の料金に従わせる。
    pub(crate) fn set(&mut self, corner: TilePos, fee: Option<u16>) {
        match fee {
            Some(fee) => self.by_lot.insert(corner, fee),
            None => self.by_lot.remove(&corner),
        };
    }
}

/// 自宅の枠のない世帯が共同の駐車場を探す範囲。家の出入口のマスから、駐車場の正面のマスまでの直線の距離（マス）である。
pub const SHARED_LOT_RADIUS: u64 = 32;

/// 払える上限の基準にする料金（1 日）。蓄えのない世帯もこの料金までは払い、幸福度の高さの点も下げない。
pub const BASE_SHARED_LOT_FEE: i64 = 10;

/// 蓄えが `SAVINGS_FOR_FULL_BONUS` に届いた世帯が払える料金（1 日）。料金の範囲の上限（[`crate::command::MAX_PARKING_FEE`]）と同じにして、
/// 料金を上げるほど借りる世帯が少しずつ減るようにする。範囲の上限で借りるのは、よい職場で働いて蓄えがここまで増えた世帯だけである。
pub const TOP_SHARED_LOT_FEE: i64 = 50;

/// 蓄え `savings` の世帯が払える、借りた枠 1 つの 1 日の料金の上限。
/// 基準の料金から、蓄えの割合に比例して [`TOP_SHARED_LOT_FEE`] まで上げる。蓄えの割合は、蓄えを
/// `SAVINGS_FOR_FULL_BONUS` で割った百分率（0〜100）である。
pub fn fee_cap(savings: Money) -> i64 {
    let full = crate::happiness::SAVINGS_FOR_FULL_BONUS.0;
    let percent = savings.0.clamp(0, full) * 100 / full;
    BASE_SHARED_LOT_FEE + (TOP_SHARED_LOT_FEE - BASE_SHARED_LOT_FEE) * percent / 100
}

/// テストが自宅の枠の足りない街を作るための口。このクレートのテストと、`test-util` を付けた他のクレートのテストだけで使える。
#[cfg(any(test, feature = "test-util"))]
pub mod testing {
    use std::cell::Cell;

    thread_local! {
        /// 建物の自宅の枠の数の上限。`None` なら建物の駐車場の台数のままである。
        pub(crate) static HOME_SPACES_LIMIT: Cell<Option<u64>> = const { Cell::new(None) };
    }

    /// 建物の自宅の枠の数の上限を、このスレッドで決める。決めた上限は、以後の枠の配り直しから効く。
    pub fn set_home_spaces_limit(limit: Option<u64>) {
        HOME_SPACES_LIMIT.with(|l| l.set(limit));
    }

    /// 立てると、住宅はどれも世帯の数だけ自宅の枠を持つ（自宅の枠を減らす前の台数）。駐車場の台数は
    /// rayon のスレッドでも求めるので、スレッドごとではなくプロセス全体で効く。同じプロセスでほかのテストと
    /// 並べて回さないテストだけが使う。
    pub(crate) static EVERY_HOME_LOT: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);

    /// [`EVERY_HOME_LOT`] を決める。建物の台数が変わるので、街を作る前に呼ぶ。
    pub fn set_every_home_lot(on: bool) {
        EVERY_HOME_LOT.store(on, std::sync::atomic::Ordering::SeqCst);
    }
}

/// 世帯の車を置く枠。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CarPlace {
    /// 住んでいる建物の駐車場の枠。
    Home,
    /// 共同の駐車場の枠。駐車場の占める範囲の最小の角のマスで指す。
    Shared(TilePos),
}

impl CarPlace {
    /// 枠 `place` のある駐車場。家が `home` の世帯の自宅の枠は、その建物の駐車場である。
    pub fn lot(place: Option<CarPlace>, home: Option<BuildingId>) -> Option<LotId> {
        match place? {
            CarPlace::Home => home.map(LotId::Building),
            CarPlace::Shared(c) => Some(LotId::Rented(c)),
        }
    }
}

impl StateHash for CarPlace {
    fn write_state(&self, h: &mut StateHasher) {
        match self {
            CarPlace::Home => h.write(&0_u8),
            CarPlace::Shared(c) => {
                h.write(&1_u8);
                h.write(&c.x);
                h.write(&c.y);
            }
        }
    }
}

/// 世帯ごとの枠。枠のない世帯は持たない。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CarPlaces {
    by_household: Table,
}

/// 世帯の添え字で引く、枠の表。住民の更新で 1 人ごとに引くので、木にしない。書き出しは、世帯の ID の順に並べた
/// `BTreeMap` と同じ形にする。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(
    from = "BTreeMap<HouseholdId, CarPlace>",
    into = "BTreeMap<HouseholdId, CarPlace>"
)]
struct Table {
    /// 世帯の添え字ごとの、世代の順に並べた枠。いなくなった世帯の枠は、次に配り直すまで残るので、同じ添え字の
    /// 世帯が 2 つ並ぶことがある。
    slots: Vec<SmallVec<[(HouseholdId, CarPlace); 1]>>,
    len: usize,
    /// 読み込んだばかりで、まだ表に移していない枠。崩れた保存データの大きな添え字に合わせて表を取らないよう、
    /// 添え字を確かめるまでここに置く（[`CarPlaces::restore`]）。ほかのときは空である。
    loaded: BTreeMap<HouseholdId, CarPlace>,
}

impl Table {
    fn get(&self, h: HouseholdId) -> Option<CarPlace> {
        let slot = self.slots.get(h.slot())?;
        slot.iter().find(|(id, _)| *id == h).map(|(_, p)| *p)
    }

    fn insert(&mut self, h: HouseholdId, place: CarPlace) {
        if self.slots.len() <= h.slot() {
            self.slots.resize_with(h.slot() + 1, SmallVec::new);
        }
        let slot = &mut self.slots[h.slot()];
        match slot.binary_search_by_key(&h, |(id, _)| *id) {
            Ok(i) => slot[i].1 = place,
            Err(i) => {
                slot.insert(i, (h, place));
                self.len += 1;
            }
        }
    }

    fn remove(&mut self, h: HouseholdId) -> Option<CarPlace> {
        let slot = self.slots.get_mut(h.slot())?;
        let i = slot.iter().position(|(id, _)| *id == h)?;
        self.len -= 1;
        Some(slot.remove(i).1)
    }

    /// 世帯の ID の順に返す。
    fn iter(&self) -> impl Iterator<Item = (HouseholdId, CarPlace)> + '_ {
        self.slots.iter().flatten().copied()
    }
}

/// 表の長さは、入れて消した順で変わるので比べない。
impl PartialEq for Table {
    fn eq(&self, other: &Table) -> bool {
        self.len == other.len && self.iter().eq(other.iter())
    }
}

impl Eq for Table {}

impl From<BTreeMap<HouseholdId, CarPlace>> for Table {
    fn from(map: BTreeMap<HouseholdId, CarPlace>) -> Table {
        Table {
            loaded: map,
            ..Table::default()
        }
    }
}

impl From<Table> for BTreeMap<HouseholdId, CarPlace> {
    fn from(table: Table) -> BTreeMap<HouseholdId, CarPlace> {
        table.iter().collect()
    }
}

/// 枠を配り直して、枠の変わった世帯。どちらも ID の順に並ぶ。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Moved {
    /// 枠をなくした世帯と、共同の駐車場の枠から自宅の枠に移った世帯。
    pub lost: Vec<HouseholdId>,
    /// 新しい枠を得た世帯。共同の駐車場の枠から自宅の枠に移った世帯も入る。
    pub gained: Vec<HouseholdId>,
}

/// 枠を配り直すあいだの、1 つの世帯。
struct Row {
    h: HouseholdId,
    home: Option<BuildingId>,
    held: Option<CarPlace>,
    next: Option<CarPlace>,
}

/// 建物ごとの、まだ配っていない自宅の枠の数。建物の添え字で引く。添え字の同じ建物は、いる建物と
/// 消えた建物の組のほかにはないので、並びはふつう 1 つである。
#[derive(Default)]
struct Rooms(Vec<SmallVec<[(BuildingId, u64); 1]>>);

impl Rooms {
    /// 建物 `b` に枠が残っていれば、1 つ減らして真を返す。初めて引く建物の枠の数は `spaces` で求める。
    fn take(&mut self, b: BuildingId, spaces: &impl Fn(BuildingId) -> u64) -> bool {
        if self.0.len() <= b.slot() {
            self.0.resize_with(b.slot() + 1, SmallVec::new);
        }
        let slot = &mut self.0[b.slot()];
        let i = slot.iter().position(|(id, _)| *id == b).unwrap_or_else(|| {
            slot.push((b, spaces(b)));
            slot.len() - 1
        });
        let room = &mut slot[i].1;
        let found = *room > 0;
        *room = room.saturating_sub(1);
        found
    }
}

impl CarPlaces {
    /// 読み込んだ枠の世帯の添え字が、どれも世帯の表の長さ `households` より小さいか。
    pub(crate) fn is_consistent(&self, households: usize) -> bool {
        let last = self.by_household.loaded.last_key_value();
        last.is_none_or(|(h, _)| h.slot() < households)
    }

    /// 読み込んだ枠を、引くための表に移す。[`Self::is_consistent`] を確かめてから呼ぶ。
    pub(crate) fn restore(&mut self) {
        for (h, place) in std::mem::take(&mut self.by_household.loaded) {
            self.by_household.insert(h, place);
        }
    }

    /// 世帯 `h` の枠。
    pub fn get(&self, h: HouseholdId) -> Option<CarPlace> {
        self.by_household.get(h)
    }

    /// 枠を持つ世帯を ID の順に返す。
    pub fn iter(&self) -> impl Iterator<Item = (HouseholdId, CarPlace)> + '_ {
        self.by_household.iter()
    }

    /// 世帯 `h` の枠を返させ、持っていた枠を返す。
    pub(crate) fn remove(&mut self, h: HouseholdId) -> Option<CarPlace> {
        self.by_household.remove(h)
    }

    /// 世帯 `h` に共同の駐車場 `corner` の枠を貸す。
    pub(crate) fn rent(&mut self, h: HouseholdId, corner: TilePos) {
        self.by_household.insert(h, CarPlace::Shared(corner));
    }

    /// 共同の駐車場ごとの、貸した枠の数。角のマスの順に並ぶ。
    pub fn rented_counts(&self) -> BTreeMap<TilePos, u32> {
        let mut out: BTreeMap<TilePos, u32> = BTreeMap::new();
        for (_, place) in self.by_household.iter() {
            if let CarPlace::Shared(c) = place {
                let n = out.entry(c).or_insert(0);
                *n = n.checked_add(1).expect("貸した枠の数があふれた");
            }
        }
        out
    }

    /// 自宅の枠を配り直し、枠の変わった世帯を返す。
    ///
    /// `homes` は、いる世帯と住んでいる建物の組で、`spaces` は建物の自宅の枠の数である。
    /// 自宅の枠を持つ世帯は、同じ建物に住み続けるかぎり枠を持ち続ける。ただし、建物の枠の数より多くの世帯が
    /// 枠を持っていれば、ID の大きい世帯から返させる。空いた枠は、枠を持たない世帯と、
    /// 共同の駐車場の枠を借りている世帯に、合わせて ID の順に配る。借りていた枠は返す。枠を持たない世帯を先にすると、
    /// 借りない世帯（[`owns_car`] が偽の世帯）がいつも借りている世帯より先になり、自宅の枠がそちらに偏る。
    /// 自宅の枠をもらえなかった借りている世帯は、家があるかぎり借りた枠を持ち続ける。
    /// 家のない世帯と、いなくなった世帯は枠をなくす。
    pub(crate) fn assign_homes(
        &mut self,
        homes: impl IntoIterator<Item = (HouseholdId, Option<BuildingId>)>,
        spaces: impl Fn(BuildingId) -> u64,
    ) -> Moved {
        // 世帯は何万もあるので、世帯ごとに木を引かず、ID の順に並べた 2 つの並びを合わせて読む。
        let mut homes: Vec<(HouseholdId, Option<BuildingId>)> = homes.into_iter().collect();
        homes.sort_unstable();
        let mut lost = Vec::new();
        let mut old = self.by_household.iter().peekable();
        let mut rows: Vec<Row> = Vec::with_capacity(homes.len());
        for (h, home) in homes {
            while let Some((gone, _)) = old.next_if(|(o, _)| *o < h) {
                lost.push(gone);
            }
            let held = old.next_if(|(o, _)| *o == h).map(|(_, p)| p);
            rows.push(Row {
                h,
                home,
                held,
                next: None,
            });
        }
        lost.extend(old.map(|(h, _)| h));
        // 自宅の枠を持つ世帯、残りの世帯（枠を持たないか、共同の駐車場の枠を借りている）の順に、それぞれ ID の順に配る。
        let mut rooms = Rooms::default();
        for holder in [true, false] {
            for r in &mut rows {
                let holds = r.held == Some(CarPlace::Home);
                let Some(b) = r.home.filter(|_| holds == holder) else {
                    continue;
                };
                r.next = if rooms.take(b, &spaces) {
                    Some(CarPlace::Home)
                } else {
                    r.held.filter(|p| *p != CarPlace::Home)
                };
            }
        }
        let mut gained = Vec::new();
        for r in rows.iter().filter(|r| r.next != r.held) {
            if r.held.is_some() {
                lost.push(r.h);
            }
            if r.next.is_some() {
                gained.push(r.h);
            }
        }
        lost.sort_unstable();
        for h in &lost {
            self.by_household.remove(*h);
        }
        for r in rows.iter().filter(|r| r.next != r.held) {
            if let Some(p) = r.next {
                self.by_household.insert(r.h, p);
            }
        }
        Moved { lost, gained }
    }
}

impl StateHash for CarPlaces {
    fn write_state(&self, h: &mut StateHasher) {
        h.write_len(self.by_household.len);
        for (id, place) in self.by_household.iter() {
            h.write(&id);
            h.write(&place);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(index: u32) -> HouseholdId {
        HouseholdId {
            index,
            generation: 0,
        }
    }

    fn b(index: u32) -> BuildingId {
        BuildingId {
            index,
            generation: 0,
        }
    }

    fn homes(places: &CarPlaces) -> Vec<u32> {
        places.iter().map(|(h, _)| h.index).collect()
    }

    #[test]
    fn places_are_written_as_a_map_and_a_huge_index_is_refused_before_the_table_is_made() {
        let gen2 = HouseholdId {
            index: 1,
            generation: 2,
        };
        let far = h(u32::MAX - 1);
        let mut p = CarPlaces::default();
        p.rent(gen2, TilePos::new(3, 4));
        p.rent(h(7), TilePos::new(5, 6));
        p.rent(h(1), TilePos::new(3, 4));
        let mut map: BTreeMap<_, _> = p.iter().collect();
        assert_eq!(map.len(), 3);
        let bytes = postcard::to_allocvec(&p).unwrap();
        assert_eq!(bytes, postcard::to_allocvec(&map).unwrap());

        let mut read: CarPlaces = postcard::from_bytes(&bytes).unwrap();
        assert!(read.is_consistent(8) && !read.is_consistent(7));
        read.restore();
        assert_eq!(read, p);

        map.insert(far, CarPlace::Home);
        let bytes = postcard::to_allocvec(&map).unwrap();
        let read: CarPlaces = postcard::from_bytes(&bytes).unwrap();
        assert!(!read.is_consistent(8));
    }

    #[test]
    fn home_places_go_to_households_in_id_order_up_to_the_spaces() {
        let mut p = CarPlaces::default();
        let lost = p
            .assign_homes(
                [(h(3), Some(b(1))), (h(1), Some(b(1))), (h(2), Some(b(1)))],
                |_| 2,
            )
            .lost;
        assert!(lost.is_empty());
        assert_eq!(homes(&p), vec![1, 2]);
    }

    #[test]
    fn holders_keep_their_place_when_a_smaller_id_moves_in() {
        let mut p = CarPlaces::default();
        p.assign_homes([(h(5), Some(b(1)))], |_| 1);
        let lost = p
            .assign_homes([(h(2), Some(b(1))), (h(5), Some(b(1)))], |_| 1)
            .lost;
        assert!(lost.is_empty());
        assert_eq!(homes(&p), vec![5]);
    }

    #[test]
    fn more_spaces_go_to_those_without_a_place() {
        let mut p = CarPlaces::default();
        let all = [(h(1), Some(b(1))), (h(2), Some(b(1))), (h(3), Some(b(1)))];
        p.assign_homes(all, |_| 1);
        assert_eq!(homes(&p), vec![1]);
        p.assign_homes(all, |_| 2);
        assert_eq!(homes(&p), vec![1, 2]);
    }

    #[test]
    fn homeless_and_gone_households_lose_their_place() {
        let mut p = CarPlaces::default();
        p.assign_homes(
            [(h(1), Some(b(1))), (h(2), Some(b(1))), (h(3), Some(b(2)))],
            |_| 4,
        );
        let lost = p
            .assign_homes([(h(1), None), (h(3), Some(b(2)))], |_| 4)
            .lost;
        assert_eq!(lost, vec![h(1), h(2)]);
        assert_eq!(homes(&p), vec![3]);
    }

    #[test]
    fn fewer_spaces_take_places_back_from_the_largest_ids() {
        let mut p = CarPlaces::default();
        let all = [(h(1), Some(b(1))), (h(2), Some(b(1))), (h(3), Some(b(1)))];
        p.assign_homes(all, |_| 3);
        let lost = p.assign_homes(all, |_| 1).lost;
        assert_eq!(lost, vec![h(2), h(3)]);
        assert_eq!(homes(&p), vec![1]);
    }

    /// 共同の駐車場の枠を借りている世帯は、自宅の枠がないあいだ借りた枠を持ち続け、自宅の枠が空けば、枠を持たない
    /// 世帯と合わせて ID の順にもらう。自宅の枠に移った世帯は、借りた枠を返す。
    #[test]
    fn renters_and_those_without_get_home_places_in_id_order() {
        let mut p = CarPlaces::default();
        let corner = TilePos::new(4, 5);
        let all = [(h(1), Some(b(1))), (h(2), Some(b(1))), (h(3), Some(b(1)))];
        p.rent(h(2), corner);
        assert!(p.assign_homes(all, |_| 0).lost.is_empty());
        assert_eq!(p.get(h(2)), Some(CarPlace::Shared(corner)));
        assert_eq!(p.rented_counts(), BTreeMap::from([(corner, 1)]));
        // 枠を持たない 1 が先で、借りている 2 が残る
        assert!(p.assign_homes(all, |_| 1).lost.is_empty());
        assert_eq!(p.get(h(1)), Some(CarPlace::Home));
        assert_eq!(p.get(h(2)), Some(CarPlace::Shared(corner)));
        // 次は、枠を持たない 3 より、借りている 2 が先になる
        assert_eq!(p.assign_homes(all, |_| 2).lost, vec![h(2)]);
        assert_eq!((p.get(h(2)), p.get(h(3))), (Some(CarPlace::Home), None));
        assert!(p.rented_counts().is_empty());
        assert!(p.assign_homes(all, |_| 3).lost.is_empty());
        // 家をなくした世帯は、借りた枠もなくす。
        p.rent(h(4), corner);
        let lost = p.assign_homes([(h(4), None)], |_| 3).lost;
        assert_eq!(lost, vec![h(1), h(2), h(3), h(4)]);
        assert!(p.iter().next().is_none());
    }

    #[test]
    fn the_fee_cap_rises_with_savings() {
        let full = crate::happiness::SAVINGS_FOR_FULL_BONUS;
        assert_eq!(fee_cap(Money(0)), BASE_SHARED_LOT_FEE);
        assert_eq!(fee_cap(Money(full.0 / 4)), 20);
        assert_eq!(fee_cap(Money(full.0 / 2)), 30);
        assert_eq!(fee_cap(Money(full.0 - 1)), 49);
        assert_eq!(fee_cap(full), TOP_SHARED_LOT_FEE);
        assert_eq!(fee_cap(Money(full.0 * 3)), TOP_SHARED_LOT_FEE);
        assert_eq!(
            TOP_SHARED_LOT_FEE,
            i64::from(crate::command::MAX_PARKING_FEE)
        );
        // 始めたときの料金なら、蓄えのない世帯も払える。
        assert!(i64::from(crate::world::INITIAL_PARKING_FEE) <= fee_cap(Money(0)));
    }

    /// 並びの違う配り方でも、枠を失った世帯と得た世帯は、配り直す前と後の表を見比べたものと同じになる。
    #[test]
    fn moved_households_match_the_difference_of_the_tables() {
        let mut p = CarPlaces::default();
        for step in 0..60_u32 {
            let homes: Vec<_> = (0..40_u32)
                .filter(|i| !(i * 7 + step).is_multiple_of(11))
                .map(|i| {
                    let home = (i * 5 + step / 7) % 9;
                    (h(i), (home != 8).then(|| b(home)))
                })
                .collect();
            if step % 5 == 2 {
                p.rent(h(step % 40), TilePos::new(1, 1));
            }
            let before = p.clone();
            let moved = p.assign_homes(homes, |b| u64::from((b.index + step / 3) % 5));
            let lost: Vec<_> = before
                .iter()
                .filter(|(h, place)| p.get(*h) != Some(*place))
                .map(|(h, _)| h)
                .collect();
            let gained: Vec<_> = p
                .iter()
                .filter(|(h, place)| before.get(*h) != Some(*place))
                .map(|(h, _)| h)
                .collect();
            assert_eq!(moved, Moved { lost, gained });
        }
    }
}
