//! 右折レーンの前後で、車線を詰めて描く所。
//!
//! 中核の車は車線の幅を持たないので、詰めるのは描くときだけである。路面の線は `web/src/map/turn-lanes.ts` が
//! 同じ形に描く。

use chizu_core::movement::lane_shift::BLEND_MM;
use chizu_core::movement::turn_lane::turn_zone;
use chizu_core::network::{Dir, LinkId, Network};

fn length(net: &Network, link: LinkId) -> Option<i64> {
    Some(net.segment_line(link.segment)?.checked_length()?.0)
}

/// リンク `link` の上で、右折レーンのために車線を詰める所。終わりの交差点の手前（この向きの右折レーン）と、
/// 始まりの交差点を出た所（対向の右折レーン）にありうる。描画のためだけに使う。
///
/// 道路の幅は変えない。車道の幅に、両方の向きの車線と右折レーンの、同じ幅の車線を並べ直す。中央線は、
/// 右折レーンの幅の半分だけ対向の側へ寄る。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TurnZones {
    /// 片側の車線の数と、車線の幅（mm）。
    lanes: i64,
    width: i64,
    /// この向きの右折レーンの始まりの、リンクの始まりからの距離。
    own: Option<i64>,
    /// 対向の右折レーンの始まりの、リンクの始まりからの距離。
    opposite: Option<i64>,
}

impl TurnZones {
    pub fn of(net: &Network, link: LinkId) -> TurnZones {
        let Some(s) = net.segment(link.segment) else {
            return TurnZones::default();
        };
        let zone = |l: LinkId| {
            net.turn_lane(l)?;
            let len = length(net, l)?;
            Some((len, i64::from(turn_zone(net, l).0.0)))
        };
        let back = LinkId {
            dir: match link.dir {
                Dir::Forward => Dir::Backward,
                Dir::Backward => Dir::Forward,
            },
            ..link
        };
        TurnZones {
            lanes: i64::from(s.kind.car_lanes_per_side()),
            width: s.kind.lane_width_mm(),
            own: zone(link).map(|z| z.1),
            opposite: zone(back).map(|(len, at)| len - at),
        }
    }

    /// 中心線から左へ `d`（mm）離れた所を、始まりから `along`（mm）の位置で詰めて描く所の、中心線からの距離。
    pub fn squeeze(&self, along: f64, d: f64) -> f64 {
        let (n, w) = (self.lanes as f64, self.width as f64);
        let narrow = 2.0 * n / (2.0 * n + 1.0);
        let center = n * w / (2.0 * n + 1.0);
        let ramp = |from: f64| (from / BLEND_MM as f64).clamp(0.0, 1.0);
        let mix = |t: f64, to: f64| d + (to - d) * t;
        if let Some(at) = self.own.filter(|at| along > *at as f64) {
            return mix(ramp(along - at as f64), (d + w) * narrow - center);
        }
        if let Some(at) = self.opposite.filter(|at| along < *at as f64) {
            return mix(ramp(at as f64 - along), d * narrow + center);
        }
        d
    }

    /// 描く線の折れる所の、始まりからの距離。小さい順に並ぶ。
    pub fn bends(&self) -> impl Iterator<Item = f64> {
        let b = BLEND_MM;
        let start = self.opposite.map(|at| [at - b, at]);
        let end = self.own.map(|at| [at, at + b]);
        start.into_iter().chain(end).flatten().map(|v| v as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zones(lanes: i64) -> TurnZones {
        TurnZones {
            lanes,
            width: 3_000,
            own: Some(50_000),
            opposite: Some(20_000),
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn squeezed_lanes_fill_the_road_side_by_side() {
        for lanes in 1..=3 {
            let z = zones(lanes);
            let edge = (lanes * 3_000) as f64;
            let narrow = 2.0 * edge / (2 * lanes + 1) as f64;
            // 終わりの交差点の手前では、左の車線から右折レーンまでが同じ幅で並び、左の端は動かない。
            let own: Vec<f64> = (0..=lanes)
                .map(|i| z.squeeze(60_000.0, edge - 1_500.0 - (i * 3_000) as f64))
                .collect();
            assert!(close(own[0], edge - narrow / 2.0), "{own:?}");
            assert!(
                own.windows(2).all(|p| close(p[0] - p[1], narrow)),
                "{own:?}"
            );
            // 始まりの交差点を出た所では、対向の右折レーンの分だけ、左の端へ寄る。
            let out: Vec<f64> = (0..lanes)
                .map(|i| z.squeeze(10_000.0, edge - 1_500.0 - (i * 3_000) as f64))
                .collect();
            assert!(close(out[0], edge - narrow / 2.0), "{out:?}");
            assert!(
                out.windows(2).all(|p| close(p[0] - p[1], narrow)),
                "{out:?}"
            );
        }
    }

    #[test]
    fn lanes_keep_their_place_between_the_zones_and_shift_without_a_jump() {
        let z = zones(2);
        for along in [20_000.0, 35_000.0, 50_000.0] {
            assert!(close(z.squeeze(along, 1_500.0), 1_500.0), "{along}");
        }
        let blend = BLEND_MM as f64;
        for at in [20_000.0 - blend, 20_000.0, 50_000.0, 50_000.0 + blend] {
            let (a, b) = (z.squeeze(at - 1.0, 1_500.0), z.squeeze(at + 1.0, 1_500.0));
            assert!((a - b).abs() < 2.0, "{at}: {a} {b}");
        }
        assert_eq!(
            z.bends().collect::<Vec<_>>(),
            [17_000.0, 20_000.0, 50_000.0, 53_000.0]
        );
    }
}
