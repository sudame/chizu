//! 住民 10 万人の街で、全員をなめる処理が重なる tick の時間。
//!
//! 人口 10 万人の街（[`grown_city`]）を 1 倍の速さで 1 日回し、
//! 移住・職場の割り当て・建つ処理がそろう 300 の倍数の tick と、すべての tick の最悪の時間を測る。

use std::time::{Duration, Instant};

use chizu_core::world::people::JOB_INTERVAL;
use chizu_core::{Command, SimSpeed, TICKS_PER_DAY};
use chizu_scenario::perf::grown_city;

const TARGET: usize = 100_000;

fn main() {
    let start = Instant::now();
    let mut w = grown_city(TARGET);
    println!("{TARGET} 人まで育てるのに {:?}", start.elapsed());
    // 育てるあいだは最高速なので、1 倍に戻して細かい計算を測る。計算を切り替える最初の 1 tick は測らない。
    w.apply(&Command::SetSimSpeed {
        speed: SimSpeed::NORMAL,
    });
    w.step();
    let (mut worst, mut worst_heavy) = (Duration::ZERO, Duration::ZERO);
    let mut heavy_total = Duration::ZERO;
    let mut runs = 0_u32;
    for _ in 0..TICKS_PER_DAY {
        let heavy = w.tick().0.is_multiple_of(JOB_INTERVAL);
        let t = Instant::now();
        w.step();
        let e = t.elapsed();
        worst = worst.max(e);
        if heavy {
            worst_heavy = worst_heavy.max(e);
            heavy_total += e;
            runs += 1;
        }
    }
    println!(
        "住民 {} 人、建物 {} 棟：300 の倍数の tick は最悪 {worst_heavy:?}、平均 {:?}、すべての tick の最悪 {worst:?}",
        w.population().citizen_count(),
        w.buildings().len(),
        heavy_total / runs,
    );
}
