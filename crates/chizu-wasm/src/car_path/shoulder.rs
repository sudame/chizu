//! 路肩に寄せて停まる車、路肩や駐車場から出る車、リンクの途中で車線を移る車を、ハンドルを切った向きで描く。
//!
//! 中核はずれだけを移すので、そのまま描くと、車が前を向いたまま横へ滑る。ここでは、描く位置（車の前寄り）を滑らかな
//! 曲線の上に置き、後ろの車輪がその曲線を後から通るとみなして、後ろの車輪から描く位置への向きに車を向ける。
//! 前が先に寄り、後ろが遅れてついてくる。長い車ほど遅れる。
//!
//! 計算は、リンクの始まりのノードを原点に、進む向きを x、左を y とした座標（mm）で行う。

use super::{Drawn, Layout, V, add, cubic, dist, dot, mm, scale, sub};
use chizu_core::movement::lane_shift;
use chizu_core::{CarPath, Mm, Network};

/// 路肩に停まる車が横へ寄る長さと、寄り終えてから止まるまでにまっすぐ進む長さ（mm）。まっすぐ進む長さは、いちばん長いバスの後ろもそろうよう、描く位置から後ろの車輪までより短くしない。
const PULL_IN: f64 = 8_000.0;
const PULL_IN_TAIL: f64 = 4_000.0;
/// 出る車と車線を移る車が、移り終えるまでに進む長さ（mm）。
const PULL_OUT: f64 = 7_000.0;
/// 反対の向きへ出る車が、向きを変え終わるまでに進む長さ（mm）。走り始めの 3 tick ほどで進む長さで、短くすると
/// 1 tick に大きく回り、向きが跳んで見える。
const U_TURN: f64 = 14_000.0;
/// 反対側の路肩から出たとみなす、車道の端とのずれの差（mm）。斜めの道路では、中核が縦と横のずれを切り捨てる分だけ合わない。
const SAME_SIDE: f64 = 5.0;
/// 停止線までにこれだけ進めない車は、ここでは描かない（mm）。
const SHORTEST: f64 = 2_000.0;
/// 曲線の長さを測るときに分ける数。
const SAMPLES: usize = 16;

/// `0` から `1` へ、両端で傾きが 0 になるように移る割合。
fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 路肩や駐車場から車線へ入る曲線。手前は `d0` の向きのまっすぐな線、先は車線につながる。
struct Merge {
    c: [V; 4],
    d0: V,
    marks: [f64; SAMPLES + 1],
    start: f64,
    length: f64,
}

impl Merge {
    /// 左へのずれ `from` の所から出て、ずれ `lane` の車線へ入る曲線。`edge` は車道の端のずれである。
    fn new(from: f64, lane: f64, edge: f64, start: f64, stop: f64) -> Option<Merge> {
        // 車道の外から出る車は駐車場の車で、道路に直角に出てくる。
        let d0 = if from.abs() > edge + SAME_SIDE {
            (0.0, (lane - from).signum())
        } else {
            (1.0, 0.0)
        };
        let length = PULL_OUT.min(stop - start);
        if length < SHORTEST || (from - lane).abs() < 1.0 {
            return None;
        }
        let (p0, p3) = ((start, from), (start + length, lane));
        let reach = if d0.1 == 0.0 {
            length / 3.0
        } else {
            (lane - from).abs()
        };
        let c = [
            p0,
            add(p0, scale(d0, reach)),
            (p3.0 - length / 3.0, lane),
            p3,
        ];
        let mut marks = [0.0; SAMPLES + 1];
        let mut last = p0;
        for k in 1..=SAMPLES {
            let p = cubic(&c, k as f64 / SAMPLES as f64).0;
            marks[k] = marks[k - 1] + dist(last, p);
            last = p;
        }
        Some(Merge {
            c,
            d0,
            marks,
            start,
            length,
        })
    }

    /// 曲線の始まりから、曲線に沿って `s` だけ進んだ所。
    fn at(&self, s: f64) -> V {
        let arc = self.marks[SAMPLES];
        if s <= 0.0 {
            return add(self.c[0], scale(self.d0, s));
        }
        if s >= arc {
            return add(self.c[3], (s - arc, 0.0));
        }
        let k = self.marks.partition_point(|&m| m <= s).clamp(1, SAMPLES);
        let (a, b) = (self.marks[k - 1], self.marks[k]);
        let within = if b > a { (s - a) / (b - a) } else { 0.0 };
        cubic(&self.c, ((k - 1) as f64 + within) / SAMPLES as f64).0
    }

    /// リンクの始まりから `along` の所にいる車が、曲線に沿って進んだ長さ。曲線の上では、中核の道のりを一様に写す。
    fn progress(&self, along: f64) -> f64 {
        let (done, arc) = (along - self.start, self.marks[SAMPLES]);
        if done <= self.length {
            done.max(0.0) * arc / self.length
        } else {
            arc + done - self.length
        }
    }
}

/// 反対側の路肩 `from` から出て、折り返して車線 `lane` に入る車の、描く位置と向き。折り返し終えていれば `None`。
/// 車体が道路の幅より長いので、前を軸に回すと後ろが建物の上を掃く。車体の真ん中を道路の上で動かしながら回す。
fn u_turn(along: f64, from: f64, lane: f64, start: f64, stop: f64, rear: f64) -> Option<(V, V)> {
    let length = U_TURN.min(stop - start);
    let u = (along - start) / length;
    if length < SHORTEST || u >= 1.0 {
        return None;
    }
    let half = rear / 2.0;
    let turned = core::f64::consts::PI * (1.0 - smooth(u));
    let h = (turned.cos(), turned.sin());
    let middle = (
        start + half + (length - 2.0 * half) * u,
        from + (lane - from) * smooth(u),
    );
    Some((add(middle, scale(h, half)), h))
}

/// 路肩に寄せているか、路肩や駐車場から出てきたか、車線を移っている車を描く位置と向き。どれでもなければ `None`。
/// `origin` と `dir` は、リンクの始まりのノードの中心と向き、`rear` は描く位置から後ろの車輪までの長さである。
pub(super) fn draw(
    net: &Network,
    path: &CarPath,
    lay: &Layout,
    origin: V,
    dir: V,
    rear: f64,
) -> Option<Drawn> {
    let along = path.along as f64;
    let left = (dir.1, -dir.0);
    let side = |shift: (Mm, Mm)| dot(mm(shift), left);
    let lane = side(path.lane_shift);
    let edge = edge(net, path)?;
    let entering = path
        .merge
        .map(|(from, start)| (side(from), f64::from(start.0)))
        .filter(|(_, start)| along >= *start && along < lay.stop);
    if let Some((from, start)) = entering
        && (from + edge).abs() <= SAME_SIDE
        && lane > 0.0
        && let Some((p, h)) = u_turn(along, from, lane, start, lay.stop, rear)
    {
        let world = |(x, y): V| add(scale(dir, x), scale(left, y));
        let (at, h) = (
            add(origin, world((p.0, lay.zones.squeeze(p.0, p.1)))),
            world(h),
        );
        return Some(Drawn {
            x: at.0,
            y: at.1,
            angle: h.1.atan2(h.0),
        });
    }
    // 折り返し終えたバスは、もう車線の上にいる。
    let merge = entering
        .filter(|(from, _)| (from + edge).abs() > SAME_SIDE || lane <= 0.0)
        .and_then(|(from, start)| Merge::new(from, lane, edge, start, lay.stop))
        .filter(|m| m.progress(along) < m.marks[SAMPLES] + rear);
    let curb = path
        .curb
        .map(|c| (f64::from(c.at.0) - PULL_IN_TAIL - PULL_IN, side(c.shift)))
        .filter(|(begin, _)| along > *begin);
    if merge.is_none() && curb.is_none() {
        return None;
    }
    // 車の位置から `back` だけ戻った所。
    let point = |back: f64| {
        let (x, y) = match &merge {
            Some(m) => m.at(m.progress(along) - back),
            None => (along - back, lane),
        };
        let y = match curb {
            Some((begin, to)) => y + (to - y) * smooth((x - begin) / PULL_IN),
            None => y,
        };
        let y = lay.zones.squeeze(x, y);
        add(origin, add(scale(dir, x), scale(left, y)))
    };
    let (front, back) = (point(0.0), point(rear));
    let h = sub(front, back);
    Some(Drawn {
        x: front.0,
        y: front.1,
        angle: h.1.atan2(h.0),
    })
}

/// 中心線から車道の端までの長さ。
fn edge(net: &Network, path: &CarPath) -> Option<f64> {
    let half = net.segment(path.link.segment)?.kind.lane_width_mm() / 2;
    Some((lane_shift::lateral_mm(net, path.link, 0) + half) as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f64::consts::PI;

    #[test]
    fn a_car_leaves_a_lot_across_the_sidewalk_and_lines_up_with_its_lane() {
        let m = Merge::new(-2_080.0, 880.0, 1_760.0, 10_000.0, 60_000.0).unwrap();
        // 出る前は、道路に直角に、車道へ向いている。
        assert_eq!(m.at(-1_000.0), (10_000.0, -3_080.0));
        let end = m.at(m.progress(17_000.0));
        assert!(dist(end, (17_000.0, 880.0)) < 1.0, "{end:?}");
        let past = m.at(m.progress(19_000.0));
        assert!(dist(past, (19_000.0, 880.0)) < 1.0, "{past:?}");
        // 停止線がすぐ先なら描かない。
        assert!(Merge::new(-2_080.0, 880.0, 1_760.0, 10_000.0, 11_000.0).is_none());
    }

    /// 折り返すバスは、向きが少しずつ変わり、車体の真ん中が 2 本の車線の外に出ない。
    #[test]
    fn a_bus_turns_back_without_flipping_or_sweeping_the_buildings() {
        let rear = 4_000.0;
        let mut last = PI;
        // 走り始めのバスが tick ごとに進む所。
        for done in [0.0, 2_500.0, 7_500.0, 13_900.0] {
            let (p, h) = u_turn(5_000.0 + done, -1_760.0, 880.0, 5_000.0, 60_000.0, rear).unwrap();
            let angle = h.1.atan2(h.0);
            assert!(angle <= last + 1e-9 && last - angle < 0.6 * PI, "{done}");
            last = angle;
            let middle = sub(p, scale(h, rear / 2.0));
            assert!((-1_761.0..=881.0).contains(&middle.1), "{middle:?}");
        }
        assert!(last < 0.01);
        assert!(u_turn(19_000.0, -1_760.0, 880.0, 5_000.0, 60_000.0, rear).is_none());
    }
}
