//! 前の形で保存した街を、記録から作り直さずに開けることの確かめ。
//!
//! 落ちたら、前の形も読めるように直す。欄を足したなら `#[serde(default)]` を付け、名前を変えたなら
//! `snapshot::RENAMED` に足す。ほかの直し方は `src/snapshot.rs` の先頭にある。
//! 形の記録を消したり書き換えたりして通してはいけない。
//! 整数の幅を狭める変更（`u32` から `u16` など）は、ここでは見つからない。

use std::path::PathBuf;

use chizu_core::snapshot::samples;
use chizu_core::{SNAPSHOT_VERSION, StateHasher, TICKS_PER_DAY, World};

fn dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(name)
}

fn files(name: &str) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(dir(name))
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| (p.display().to_string(), std::fs::read(&p).unwrap()))
        .collect();
    files.sort();
    files
}

/// 値を捨ててよいと決めて消した欄（例：`.rail.fare`）。値を引き継ぐ欄は、ここでなく `snapshot::RENAMED` か
/// `deserialize_with` で受ける。
const REMOVED: &[&str] = &[];

/// いまの形が、これまでの形の記録に入っている。入っていないまま main に入ると、次に形を変えたときに、
/// この形で保存した街を読めるかを確かめられない。
#[test]
fn the_current_shape_is_recorded() {
    let shape = samples::current_shape();
    let mut h = StateHasher::new();
    h.write_bytes(shape);
    let path = dir("snapshot-shapes").join(format!("{:016x}.bin", h.finish()));
    if std::env::var_os("CHIZU_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, shape).unwrap();
        return;
    }
    assert!(
        std::fs::read(&path).is_ok_and(|b| b == shape),
        "街の状態の形が変わった。mise run golden:update で {} を足す",
        path.display()
    );
}

#[test]
fn every_past_shape_can_be_read() {
    let before_65 = samples::shapes_before_65().map(|s| ("版 65 より前".to_owned(), s.to_vec()));
    for (name, shape) in before_65.chain(files("snapshot-shapes")) {
        if let Err(e) = samples::read_samples(&shape) {
            panic!("{name} の形で保存した街を開けない：{e}");
        }
        let mut dropped = samples::dropped_fields(&shape).unwrap();
        dropped.retain(|f| !REMOVED.contains(&f.as_str()));
        assert!(
            dropped.is_empty(),
            "{name} の形で保存した街の {dropped:?} の値が消える。名前を変えたなら snapshot::RENAMED に、\
             消してよいならこのファイルの REMOVED に足す"
        );
    }
}

/// 前の版で実際に遊んだ街。足した欄の既定の値が、ほかの欄と食い違わず、続きを進められることを見る。
#[test]
fn cities_saved_by_older_versions_keep_running() {
    let cities = files("old-cities");
    assert!(cities.len() >= 2);
    for (name, bytes) in cities {
        let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        assert!(version < SNAPSHOT_VERSION, "{name} は前の版でない");
        let mut world = World::from_snapshot(&bytes).unwrap_or_else(|e| panic!("{name}：{e}"));
        let people = world.population().citizen_ids().count();
        assert!(people > 5_000, "{name}：人が少ない {people}");
        assert!(World::from_snapshot(&world.to_snapshot()).unwrap() == world);
        for _ in 0..TICKS_PER_DAY {
            world.step();
        }
        let after = world.population().citizen_ids().count();
        assert!(after >= people, "{name}：{people} 人が {after} 人に減った");
        assert!(World::from_snapshot(&world.to_snapshot()).unwrap() == world);
    }
}
