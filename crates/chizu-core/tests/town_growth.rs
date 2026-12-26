//! 普通に遊んだ若い街の人口が、日を追って育つことを見る。
//!
//! 記録 `tests/town_growth/town.rec` は、種 1901 で、始めの所持金と土地から遊んだ街である。普通に遊んだ街の育つ速さは、
//! おもに塗った区画に建つ家の数で決まる。需要や幸福度、越してくる人の数の低下は、家が埋まらなくなるほど大きいときに
//! だけ、この人口に出る（`docs/design.md` の 1.6）。育ちが大きく落ちたら気づけるよう、日ごとの人口の下限を置く。
//! 下限は測った値の 8 割ほどで、値そのものはゴールデンのように固定しない。
//! 意図して育ちを遅くしたときは、普通に遊んだほかの街でも日ごとの人口を比べてから、下限を決め直す。
//! 費用や置ける条件を変えて記録の操作が断られると、別の街になる。そのときは記録を取り直す。

use std::path::PathBuf;

use chizu_core::{CommandLog, TICKS_PER_DAY, World, replay};

/// 見る日と、その日の終わりの人口の下限。
const LEAST: [(u64, u64); 3] = [(2, 1_000), (4, 2_200), (7, 3_200)];

#[test]
fn a_young_town_keeps_growing() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/town_growth/town.rec");
    let log = CommandLog::decode(&std::fs::read(path).unwrap()).unwrap();
    let mut world = World::new(1901);
    let mut seen = Vec::new();
    for (day, least) in LEAST {
        let ticks = day * TICKS_PER_DAY - world.tick().0;
        let stats = replay(&mut world, &log, ticks);
        assert_eq!(
            stats.denied, 0,
            "{day} 日目までに断られた操作がある：{stats:?}"
        );
        let citizens = u64::try_from(world.population().citizen_count()).unwrap();
        seen.push((day, citizens));
        assert!(
            citizens >= least,
            "人口が育っていない（日、人口）：{seen:?}"
        );
    }
}
