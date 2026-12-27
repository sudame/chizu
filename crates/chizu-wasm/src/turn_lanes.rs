//! 右折レーンのある腕と、作れる腕の一覧。画面が路面の線を描き、道具の印を付けるのに使う。

use chizu_core::command::Heading;
use chizu_core::movement::turn_lane::turn_zone;
use chizu_core::network::{LinkId, TILE_MM, TURN_LANE_COST};
use chizu_core::{TilePos, World};
use wasm_bindgen::prelude::*;

use crate::Simulation;
use crate::layers::waiting_level;

struct Arm {
    at: TilePos,
    heading: Heading,
    link: LinkId,
    built: bool,
}

/// 右折レーンのある腕と、作れる腕。ノードの ID、腕の向きの順に並べる。
fn arms(world: &World) -> impl Iterator<Item = Arm> + '_ {
    let net = world.network();
    net.nodes().flat_map(move |(id, node)| {
        Heading::ALL.into_iter().filter_map(move |heading| {
            let built = net.turn_lane_of(id, heading).is_some();
            (built || net.fits_turn_lane(id, heading)).then_some(())?;
            Some(Arm {
                at: node.tile(),
                heading,
                link: net.arriving(id, heading)?,
                built,
            })
        })
    })
}

/// 腕を、1 本につき `[交差点の x, y, 腕の向きの x, y, 右折レーンがあるか（0 か 1）, 停止線, 右折レーンの始まり]` の
/// 7 つの数で返す。終わりの 2 つは、交差点の中心からの距離（マス）である。
pub fn turn_lane_arms(world: &World) -> Vec<f64> {
    let net = world.network();
    arms(world)
        .flat_map(|a| {
            let (start, end) = turn_zone(net, a.link);
            let len = net
                .segment_line(a.link.segment)
                .expect("区間の直線がない")
                .length()
                .0 as f64;
            let from_node = |at: u32| (len - f64::from(at)) / TILE_MM as f64;
            let (dx, dy) = a.heading.step();
            [
                a.at.x as f64,
                a.at.y as f64,
                dx as f64,
                dy as f64,
                f64::from(u8::from(a.built)),
                from_node(end.0),
                from_node(start.0),
            ]
        })
        .collect()
}

/// 腕ごとの、1 日のうち混むときに交差点の手前で車が待たされる長さの段階。並びは [`turn_lane_arms`] と同じで、
/// 段階は [`crate::layers::day_waiting`] と同じである。
pub fn turn_lane_waits(world: &World) -> Vec<u8> {
    arms(world)
        .map(|a| waiting_level(world.trips().link_waits(a.link)))
        .collect()
}

/// 右折レーンを 1 本足す費用。
#[wasm_bindgen]
pub fn turn_lane_cost() -> f64 {
    TURN_LANE_COST.0 as f64
}

#[wasm_bindgen]
impl Simulation {
    /// [`turn_lane_arms`]。
    pub fn turn_lane_arms(&self) -> Vec<f64> {
        turn_lane_arms(self.0.world())
    }

    /// [`turn_lane_waits`]。
    pub fn turn_lane_waits(&self) -> Vec<u8> {
        turn_lane_waits(self.0.world())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chizu_core::{ApplyOutcome, Command, RoadKind};

    #[test]
    fn arms_list_where_a_turn_lane_fits_and_which_are_built() {
        let mut world = World::new(1);
        let mut seq = 0;
        let mut apply = |world: &mut World, c: Command| {
            assert_eq!(world.apply_recorded(seq, &c), ApplyOutcome::Applied);
            seq += 1;
        };
        // 南北の道路に、西からの道路が突き当たる丁字路。
        for (from, to) in [((10, 0), (10, 20)), ((0, 10), (10, 10))] {
            let c = Command::BuildRoad {
                from: TilePos::new(from.0, from.1),
                to: TilePos::new(to.0, to.1),
                kind: RoadKind::Small,
            };
            apply(&mut world, c);
        }
        let of = |world: &World| -> Vec<(f64, f64, f64)> {
            let arms = turn_lane_arms(world);
            assert_eq!(arms.len() / 7, turn_lane_waits(world).len());
            arms.chunks(7)
                .map(|a| {
                    assert_eq!(a[..2], [10.0, 10.0]);
                    // 右折レーンは、停止線から交差点と反対の側へ延びる。
                    assert!(0.0 < a[5] && a[5] < a[6] && a[6] <= 10.0, "{a:?}");
                    (a[2], a[3], a[4])
                })
                .collect()
        };
        // 北から来る車は西へ右折でき、西から来る車は南へ右折できる。南から来る車には右へ曲がる道がない。
        assert_eq!(of(&world), [(-1.0, 0.0, 0.0), (0.0, -1.0, 0.0)]);
        let node = world
            .network()
            .nodes()
            .find(|(_, n)| n.tile() == TilePos::new(10, 10))
            .expect("交差点がない")
            .0;
        let c = Command::SetTurnLane {
            node,
            arm: Heading::W,
            on: true,
        };
        apply(&mut world, c);
        assert_eq!(of(&world), [(-1.0, 0.0, 1.0), (0.0, -1.0, 0.0)]);
    }
}
