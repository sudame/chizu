//! 読み戻した移動の表の、参照の食い違いを見つけるテスト。

use super::*;
use crate::command::ZoneKind;
use crate::world::people::tests::city;

type Case<'a> = (&'a str, &'a dyn Fn(&mut Trips));

#[test]
fn broken_references_in_the_trips_are_found() {
    let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
    // 駐車場へ向かう車。物流のトラックは駐車場を使わないので選ばない。
    let car_at = |t: &Trips| {
        t.rows.iter().position(|t| {
            t.as_ref()
                .is_some_and(|t| t.mode == LaneMode::Car && t.then.lot().is_some())
        })
    };
    // 先のリンクが残っている車か人。
    let longer_at = |t: &Trips| {
        t.rows.iter().position(|t| {
            t.as_ref()
                .is_some_and(|t| t.route.links.len() > t.leg as usize + 1)
        })
    };
    let (car, longer) = (0..2 * crate::TICKS_PER_DAY)
        .find_map(|_| {
            w.step();
            car_at(w.trips()).zip(longer_at(w.trips()))
        })
        .expect("車と、先のリンクが残っている主体が同時にいない");
    let (net, good) = (w.network(), w.trips());
    assert!(good.is_consistent(net, true));
    let row = |t: &mut Trips, i: usize, f: &dyn Fn(&mut Trip)| f(t.rows[i].as_mut().unwrap());
    let cases: [Case; 8] = [
        ("行が足りない", &|t| drop(t.rows.pop())),
        ("経路の外の区切り", &|t| {
            row(t, car, &|c| c.leg = 1_000)
        }),
        ("ほかの区間の車線", &|t| {
            let own = t.rows[car].as_ref().unwrap().link().segment;
            let (_, other) = net.segments().find(|(id, _)| *id != own).unwrap();
            row(t, car, &|c| c.lane = other.lanes[0]);
        }),
        ("リンクの外の位置", &|t| {
            row(t, car, &|c| c.offset = LaneOffset(c.link_len.0 + 1));
        }),
        ("つながらない経路", &|t| {
            row(t, longer, &|c| {
                let mut r = (*c.route).clone();
                let next = c.leg as usize + 1;
                r.links[next] = r.links[next - 1];
                c.route = Arc::new(r);
            });
        }),
        ("ない区間を通る経路", &|t| {
            row(t, longer, &|c| {
                let mut r = (*c.route).clone();
                r.links[c.leg as usize + 1].segment = SegmentId {
                    index: 60_000,
                    generation: 0,
                };
                c.route = Arc::new(r);
            });
        }),
        ("押さえていない駐車場", &|t| {
            let lot = good.rows.iter().flatten().find_map(|t| t.then.lot());
            let b = lot
                .and_then(LotId::building)
                .expect("駐車場へ向かう車がない");
            t.parking.clear_reserved(b);
        }),
        ("終わった移動の住民", &|t| {
            let id = good
                .iter()
                .map(|(id, _)| id)
                .find(|id| good.commuter(*id).is_some())
                .expect("通勤の移動がない");
            t.slots.release(id.index, id.generation);
            t.rows[id.slot()] = None;
        }),
    ];
    for (what, edit) in cases {
        let mut t = good.clone();
        edit(&mut t);
        assert!(!t.is_consistent(net, true), "{what}");
    }
}

#[test]
fn broken_schedules_in_the_coarse_trips_are_found() {
    let mid = crate::command::SimSpeed::new(48).unwrap();
    for speed in [mid, crate::command::SimSpeed::MAX] {
        broken_schedules_are_found_at(speed);
    }
}

fn broken_schedules_are_found_at(speed: crate::command::SimSpeed) {
    let mut w = city(&[ZoneKind::Residential, ZoneKind::Industrial]);
    w.apply(&crate::Command::SetSimSpeed { speed });
    let at = (0..2 * crate::TICKS_PER_DAY)
        .find_map(|_| {
            w.step();
            w.trips().rows.iter().position(Option::is_some)
        })
        .expect("移動の主体がいない");
    let (net, good) = (w.network(), w.trips());
    assert!(good.is_consistent(net, true));
    let cases: [Case; 3] = [
        ("予定のない主体", &|t| {
            t.rows[at].as_mut().unwrap().schedule = None;
        }),
        ("細かい計算に残った予定", &|t| {
            t.detail = Detail::Fine
        }),
        ("行の足りない所要時間の表", &|t| {
            t.stats.forget_rows()
        }),
    ];
    for (what, edit) in cases {
        let mut t = good.clone();
        edit(&mut t);
        assert!(!t.is_consistent(net, true), "{what}");
    }
}
