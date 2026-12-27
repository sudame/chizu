//! 押された駅かバス停の、直近 24 時間の人の流れ。どこから駅へ来て、どの駅へ行き、駅からどこへ向かったか。
//!
//! 数えるのは中核の [`Rail::station_flows`](chizu_core::Rail::station_flows) で、ここでは画面に渡す数に並べる。

use std::collections::BTreeMap;

use chizu_core::{BuildingId, StationFlow, StationId, TileRect, World};

use crate::inspect_detail::{LINK, MAX_LINKS, Role, center, spread};

/// つながる駅の数の上限。人数の多い駅から残す。
pub const MAX_STOPS: usize = 40;
/// [`encode`] の見出しの数の個数。
pub const HEADER: usize = 4;
/// 乗った人と降りた人の、それぞれの見出しの数の個数。
pub const FLOW_HEADER: usize = 16;
/// つながる駅 1 つの数の個数。
pub const STOP: usize = 6;
/// 区画ごとの人数の個数。添え字は [`chizu_core::Zone`] の値で、0 は消えた建物である。
const ZONES: usize = 6;

/// 画面に渡す数の並び。駅がなければ空。
///
/// 見出し（[`HEADER`] 個）：`[駅の敷地（バス停では停まるマス）を囲む長方形の min の x, y, max の x, y（max のマスの右下の角）]`。
/// 続いて、この駅から乗った人、この駅で降りた人の順に、次が並ぶ。
///
/// - 見出し（[`FLOW_HEADER`] 個）：`[人数, そのうち乗り換えた人, 区画ごとの人数 × 6（乗った人では出てきた建物、降りた人では行き先。先頭は消えた建物）,
///   送る建物の数, 削る前の建物の数, 送る駅の数, 削る前の駅の数, 駅と建物とつながる駅をすべて囲む長方形の min の x, y, max の x, y]`
/// - 建物ごとに `[x, y（建物の中心）, 区画, 役割, 人数]`（[`LINK`] 個）
/// - つながる駅ごとに `[敷地の min の x, y, max のマスの x, y, 種類（駅は 0、バス停は 1、消えた駅は 2）, 人数]`（[`STOP`] 個）。
///   消えた駅の位置は 0 である
pub fn encode(world: &World, id: StationId) -> Vec<f64> {
    let rail = world.rail();
    let stop = || rail.bus_stops().find(|(s, _)| *s == id);
    let area = rail.station(id).map(|s| s.area);
    let Some(r) = area.or_else(|| stop().map(|(_, p)| TileRect::from_corners(p.tile, p.tile)))
    else {
        return Vec::new();
    };
    let area = [
        r.min.x as f64,
        r.min.y as f64,
        r.max.x as f64 + 1.0,
        r.max.y as f64 + 1.0,
    ];
    let flows = world.rail().station_flows(id, world.tick());
    let mut out = Vec::from(area);
    debug_assert_eq!(out.len(), HEADER);
    for f in [&flows.boarded, &flows.alighted] {
        encode_flow(world, f, area, &mut out);
    }
    out
}

fn encode_flow(world: &World, f: &StationFlow, area: [f64; 4], out: &mut Vec<f64>) {
    let mut zones = [0_u64; ZONES];
    for (b, n) in &f.places {
        let zone = world.buildings().get(*b).map_or(0, |b| b.zone as usize);
        zones[zone] += n;
    }
    let places = places(world, &f.places);
    let stops = stops(world, &f.stations);
    let mut bounds = area;
    for p in &places {
        bounds = spread(bounds, [p[0], p[1]]);
    }
    for s in stops.iter().filter(|s| s[4] < 2.0) {
        bounds = spread(spread(bounds, [s[0], s[1]]), [s[2] + 1.0, s[3] + 1.0]);
    }
    let shown = (places.len().min(MAX_LINKS), stops.len().min(MAX_STOPS));
    let from = out.len();
    out.extend([f.people, f.changed].map(|n| n as f64));
    out.extend(zones.map(|n| n as f64));
    out.extend([shown.0, places.len(), shown.1, stops.len()].map(|n| n as f64));
    out.extend(bounds);
    debug_assert_eq!(out.len() - from, FLOW_HEADER);
    out.extend(places[..shown.0].iter().flatten());
    out.extend(stops[..shown.1].iter().flatten());
}

/// まだある建物。人数の多い順に並べる。
fn places(world: &World, counts: &BTreeMap<BuildingId, u64>) -> Vec<[f64; LINK]> {
    let mut out: Vec<[f64; LINK]> = counts
        .iter()
        .filter_map(|(id, n)| {
            let b = world.buildings().get(*id)?;
            let [x, y] = center(b.area);
            let (zone, role) = (f64::from(b.zone as u8), f64::from(Role::Travel as u8));
            Some([x, y, zone, role, *n as f64])
        })
        .collect();
    out.sort_by(|a, b| b[4].total_cmp(&a[4]));
    out
}

/// つながる駅とバス停。人数の多い順に並べる。
fn stops(world: &World, counts: &BTreeMap<StationId, u64>) -> Vec<[f64; STOP]> {
    let rail = world.rail();
    let bus: BTreeMap<StationId, _> = rail.bus_stops().collect();
    let mut out: Vec<[f64; STOP]> = counts
        .iter()
        .map(|(id, n)| {
            let n = *n as f64;
            if let Some(s) = rail.station(*id) {
                let (a, b) = (s.area.min, s.area.max);
                [a.x as f64, a.y as f64, b.x as f64, b.y as f64, 0.0, n]
            } else if let Some(at) = bus.get(id) {
                let (x, y) = (at.tile.x as f64, at.tile.y as f64);
                [x, y, x, y, 1.0, n]
            } else {
                [0.0, 0.0, 0.0, 0.0, 2.0, n]
            }
        })
        .collect();
    out.sort_by(|a, b| b[5].total_cmp(&a[5]));
    out
}

#[cfg(test)]
mod tests {
    use chizu_core::{BuildingId, StationFlow, StationId};

    use super::*;
    use crate::inspect::tests::town;

    /// 消えた建物と駅も人数に入り、並びの長さが見出しと合う。
    #[test]
    fn a_flow_counts_everyone_and_the_numbers_line_up() {
        let sim = town(true);
        let world = sim.world();
        let (home, b) = world.buildings().iter().next().expect("建物がない");
        let gone = BuildingId {
            index: u32::MAX,
            generation: 0,
        };
        let away = StationId {
            index: 7,
            generation: 0,
        };
        let flow = StationFlow {
            people: 6,
            changed: 1,
            places: [(home, 3), (gone, 2)].into(),
            stations: [(away, 6)].into(),
        };
        let area = [0.0, 0.0, 1.0, 1.0];
        let mut v = Vec::new();
        encode_flow(world, &flow, area, &mut v);
        assert_eq!(v.len(), FLOW_HEADER + LINK + STOP);
        assert_eq!(v[..2], [6.0, 1.0]);
        assert_eq!(v[1..8].iter().sum::<f64>(), 6.0);
        assert_eq!((v[2], v[2 + b.zone as usize]), (2.0, 3.0));
        assert_eq!(v[8..12], [1.0, 1.0, 1.0, 1.0]);
        let [x, y] = center(b.area);
        assert!(v[12] <= x && x <= v[14] && v[13] <= y && y <= v[15]);
        // 消えた駅
        assert_eq!(v[FLOW_HEADER + LINK + 4..], [2.0, 6.0]);
        assert!(encode(world, away).is_empty());
    }
}
