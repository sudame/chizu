//! 列車の車両を、三重バッファの車両の欄の形（移動体と同じ語の並び）に直す。
//!
//! 中核の `Train` から、先頭の位置を起点に進路を後ろへたどって、車両の真ん中が道筋（[`TrainPath`]）の上で進んだ割合を
//! 求める。画面は、前の tick と今の tick のあいだを道筋に沿って補間する。道筋がまだ届いていない画面のために、
//! 位置と向きも書く。中核の状態は変えない。
//! 浮動小数点を使うが、描画のためだけで、状態にもハッシュにも入れない。

use chizu_core::network::TILE_MM;
use chizu_core::{CHUNK_SIDE, ChunkCoord, Layer, TilePos, World};

use crate::car_path::angle_code;
use crate::rail_course::{RailCourse, TrainPath};
use crate::snapshot::{MAX_TRAIN_CARS, Mover};

/// 種類の番号。画面の `web/src/map/trains.ts` の `KIND_TRAIN` と同じ。
/// 上位 16 ビットのうち、下位 2 ビットが種類、残りが路線の色の番号になる。
pub const KIND_TRAIN: u16 = 3;

/// 種類の上位 16 ビットのうち、混み具合の段階（0〜3）を置く位置。路線の色の番号（3 ビット）の上である。
/// 画面の `web/src/map/trains.ts` の `LOAD_SHIFT` と同じ。
pub const LOAD_SHIFT: u16 = 5;

/// 種類の上位 16 ビットのうち、車両が高架か坂の上にいる印。混み具合の上である。
/// 画面の `web/src/map/trains.ts` の `HIGH_TRAIN` と同じ。
pub const HIGH_TRAIN: u16 = 1 << 7;

/// 乗車率（‰）を、屋根の濃さを決める段階（0〜3）にする。25% ごとに 1 段上がる。
pub fn load_level(permille: u64) -> u16 {
    (permille / 250).min(3) as u16
}

/// 1 編成の両数。設計 3.10 の 3。
pub const CARS_PER_TRAIN: usize = 4;

/// 1 両の長さ（mm）。編成の全長を両数で割ったもの。
const CAR_LEN_MM: i64 = chizu_core::rail::train::TRAIN_LEN_MM / CARS_PER_TRAIN as i64;

/// 路線の色の数。画面の `LINE_COLORS` と同じ。
pub const LINE_COLOR_COUNT: u32 = 8;

/// 描く列車を、中核の位置より前へずらす長さ（mm）。中核は、駅に止まった列車の先頭を駅の線路の端のノードに置く。
/// 80m の列車はホームの真ん中から半マス後ろへ寄るので、半マス前へずらしてホームにそろえる。
/// 折り返して前と後ろが入れ替わっても、編成は同じ所に見える。
const DRAW_AHEAD_MM: i64 = TILE_MM / 2;

/// 台車の、車両の真ん中からの距離（マス）。車両は、前後の台車が道筋の上に乗るように置く。
/// 画面の `web/src/map/mover-interpolation.ts` の `BOGIE` と同じ。
const BOGIE: f64 = 0.75;

/// 路線の色の番号。路線の添え字の順に、8 色を回して当てる。
pub fn line_color(index: u32) -> u32 {
    index % LINE_COLOR_COUNT
}

/// 車両の真ん中が道筋の `s`（マス）にあるときの、位置（マス、ワールド座標）と向きの角度。
fn car_on(path: &TrainPath, s: f64) -> (f64, f64, f64) {
    let (rear, front) = (path.at(s - BOGIE), path.at(s + BOGIE));
    (
        f64::midpoint(rear.0, front.0),
        f64::midpoint(rear.1, front.1),
        (front.1 - rear.1).atan2(front.0 - rear.0),
    )
}

/// いま閉じている踏切のマスを、マスの順に返す。車両と同じ枠に書いて、列車の位置と食い違わないようにする。
pub fn closed_crossings(world: &World) -> Vec<[i32; 2]> {
    let rail = world.rail();
    rail.crossings()
        .filter(|t| rail.closed_since(*t).is_some())
        .filter_map(|t| Some([i32::try_from(t.x).ok()?, i32::try_from(t.y).ok()?]))
        .collect()
}

/// 走っている列車の車両を `out` に入れ、車両の座標の基準にしたチャンクを返す。
/// 車両は列車の ID の順に、先頭の車両から並べる。上限を超える分は書かない。
pub fn collect_cars(world: &World, course: &RailCourse, out: &mut Vec<Mover>) -> ChunkCoord {
    out.clear();
    let rail = world.rail();
    let mut cars: Vec<(f64, f64, Mover)> = Vec::new();
    'trains: for (id, train) in rail.trains() {
        let Some(line) = rail.line(train.line) else {
            continue;
        };
        if line.path.is_empty() {
            continue;
        }
        let Some((path, base)) = course.path(train.line, train.bays, train.pos) else {
            continue;
        };
        let head = base + (train.offset + DRAW_AHEAD_MM) as f64 / TILE_MM as f64;
        let color = line_color(train.line.index);
        let load = load_level(rail.train_load_permille(id));
        for car in 0..CARS_PER_TRAIN {
            if cars.len() >= MAX_TRAIN_CARS {
                break 'trains;
            }
            // 車両の真ん中は、先頭から車両の半分の長さと、前の車両の長さのぶんだけ後ろにある
            let behind = CAR_LEN_MM / 2 + CAR_LEN_MM * car as i64;
            let s = (head - behind as f64 / TILE_MM as f64).rem_euclid(path.total());
            let (x, y, angle) = car_on(path, s);
            // 車両の前か後ろの端が高架にかかっていれば、下を通るものより手前に描く
            let half = CAR_LEN_MM as f64 / TILE_MM as f64 / 2.0;
            let high = [-half, half].iter().any(|d| {
                course
                    .leg_at(train.line, (s + d).rem_euclid(path.total()))
                    .and_then(|i| rail.track(line.path[i].track))
                    .is_some_and(|t| t.layer == Layer::Elevated)
            });
            let level = if high { HIGH_TRAIN } else { 0 };
            cars.push((
                x,
                y,
                Mover {
                    x: 0.0,
                    y: 0.0,
                    heading: angle_code(angle),
                    kind: KIND_TRAIN | ((color as u16) << 2) | (load << LOAD_SHIFT) | level,
                    id: id.index * CARS_PER_TRAIN as u32 + car as u32,
                    generation: u32::from(id.generation),
                    path: path.id,
                    via: 0,
                    frac: (s / path.total()) as f32,
                },
            ));
        }
    }
    let base = cars
        .first()
        .map(|c| {
            TilePos::new(c.0.floor() as i64, c.1.floor() as i64)
                .chunk()
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let (ox, oy) = (
        i64::from(base.cx) * CHUNK_SIDE as i64,
        i64::from(base.cy) * CHUNK_SIDE as i64,
    );
    for (x, y, car) in cars {
        out.push(Mover {
            x: (x - ox as f64) as f32,
            y: (y - oy as f64) as f32,
            ..car
        });
    }
    base
}

#[cfg(test)]
pub(crate) mod tests;
