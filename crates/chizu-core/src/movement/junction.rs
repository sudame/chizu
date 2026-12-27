//! 交差点で、どの車に停止線を越えさせるかを決める。
//!
//! 3 本以上の区間が集まるノードを交差点とする。交差点の手前まで来た車線の先頭の車（候補）は、
//! 入ってくるリンクから出ていくリンクへの「動き」と、出ていくリンクで入る車線を持つ。入ってくるリンクの
//! 違う 2 つの動きは、出ていく車線が同じ（合流）か、交差点の中で道筋が交わるときに衝突する。
//! 同じリンクへ入っても車線が違えば合流しないので、左と右から曲がって入る車は同時に入れる（`car`）。
//! ただし、出ていく車線の並びが入ってくる向きの並びと逆なら道筋が交わるので、衝突する。
//!
//! ノードごとに、交差点の中にいる車の動きを先に置く。道筋が交わるのは交差点の車道の四角の中だけなので、
//! 交差点の中にいる車は、停止線（`stop_line`）を越えた車と、ノードを越えて描く車の後ろの端がまだ四角を
//! 抜けていない車である。そのあと候補を優先の順に 1 台ずつ見て、置いた動きのどれとも衝突せず、出ていく車線に
//! 交差点を抜けきるだけの空きがあれば入れる。入れない候補は停止線で止める。
//! ただし、交差点の中の車がいまの速さのまま進んで四角を抜けるのが、候補がこの tick に出しうるいちばん速い速さで
//! 四角に入るより先なら、候補はその車を待たない（[`gone_before`]）。停止線から四角までは横断歩道とすき間の
//! ぶん離れているので、停止線で待つ車は、四角を抜けかけた車の後ろから入れる。ただし、中の車の先に止まりうる所が
//! 近く、四角を抜けるまでに速さを落としうる車は、止まっているとみなして渡す（`car`）。出口が詰まると、見込みが
//! 外れて交わる 2 台が四角に入るためである。停止線を越える前から四角にかかる車（1 マスのリンクの車など）も、
//! 交差点の中の車として渡し、その候補はほかの候補より先に見る。
//! 止めた候補も、出ていく車線に空きがあれば動きを置く。こうすると、先の順番の車が交差点の中の
//! 車を待つあいだに、後の順番の車が割り込んで、先の車をいつまでも待たせることがない。
//! ただし、横断歩道の人だけのために止めた候補は動きを置かない。人が渡り終えるまで入らないので、
//! その道筋と交わる（`Move::conflicts_in`）後の候補を止めても、交差点を空けて待つだけになるためである。
//! 人が渡り終えると、その候補は順番のとおり先に動きを置くので、後の候補に待たされ続けることはない。
//! 優先の順は次のとおりで、前の項目ほど強い。
//!
//! 1. 止まりきれない車。停止線で止めると減速の上限を破るので、衝突していても入れる。
//! 2. 停止線を越える前から車道の四角にかかる車。交差点の中の車として交わる車を待たせているので、
//!    その車たちが押さえた動きに止められると、互いに待ち合う。
//! 3. `PATIENCE` tick 以上待った車。格の高い道路の車が途切れなくても、いつかは入れる。
//! 4. 格の高い道路から来た車。
//! 5. 直進と、対向の車線をまたがない曲がり（左折）。対向の車線をまたぐ曲がり（右折）と
//!    折り返しは後にする。
//! 6. 長く待った車。
//! 7. 車線の番号の小さい車。
//!
//! この順は全順序なので、止まりきれない車を除けば、いちばん先の候補は交差点の中の車と
//! 衝突しないかぎり必ず入れる。交差点の中の車はいずれ抜けるので、互いに譲り合って
//! 誰も動かない行き詰まりは起きない。
//!
//! 交差点の中の車が抜けきれるように、出ていく車線の最後尾までに、車間と交差点を抜ける距離を
//! 足した空きがなければ、停止線を越えさせない（`car`）。車はその空きの足りない所を前の車の
//! 代わりとみなして、減速の上限の内で手前に止まる。入った車は、前の車が止まっていても
//! 交差点を抜けきれる。
//!
//! それでも交差点の中で止まり続ける車は出うる。出ていくリンクが空きの距離より短く、その先の
//! 交差点で待たされるときと、止まりきれずに空きの足りない車線へ入ったときである。
//! そのときは、`GIVE_UP` tick より長く待った候補がその車を無視して入る。
//!
//! 出ていく車線が詰まった交差点がつながって輪になると、どの車も動けなくなる（グリッドロック）。
//! これは譲り合いでなく車線の空きの不足で起きるので、`RESCUE` tick より長く位置の変わらない車を
//! 行き先に着いたことにして、輪をほどく。輪は交差点でないノードや行き止まりの折り返しも通るので、
//! 救済は交差点の手前の車に限らず、車線の上のどの車にも効かせる（`car`）。
//!
//! 道筋が交わるかは、ノードを中心とした円の上に、腕ごとの入口と出口の点を置いて決める。
//! 左側通行とし、マスの y は画面の下向きなので、腕の向きの角度（x から y へ回る向き）から
//! 入口は少し進めた所、出口は少し戻した所に置く。出口は車線ごとに分け、道路の端の車線ほど
//! 大きく戻す。2 つの動きの弦の端が円の上で互い違いに並べば、道筋が交わる。
//!
//! 入ってくる腕か出ていく腕の横断歩道を人が渡っているか、長く待った人が渡ろうとしている候補は、
//! 止まりきれない車を除いて止める（`crossing`）。そのうち、先の車線に空きがあり、交差点の中で止まった車に
//! 道筋を塞がれていない候補は、人に譲った候補として返し、人に譲った tick 数を数えさせる。動いている車に
//! 道筋を塞がれていても数える。人に譲る候補は道筋を押さえず、交わる車を先に通すので、その車を待つ tick も
//! 人のための待ちだからである。
//!
//! 信号（`signal`）のある交差点では、先に黄と赤の腕から来た候補を、止まりきれない車を除いて
//! 停止線で止め、残りの候補をこの順で決める。止めた候補は動きを置かないので、青の腕の車を
//! 待たせない。信号で止めたあいだも、待った tick 数に数える。交差点の中で止まった車をすり抜ける
//! `GIVE_UP` が、赤の待ちを含めて数えないと、軸の多い交差点で `RESCUE` より遅れるためである。
//! 一方で 3. の順番は、赤の待ちだけで取れないよう、`PATIENCE` に腕が 1 周期に赤である tick 数を
//! 足した長さで決める。赤を 1 回待っただけの車が、同じ青で来た直進より先に右折しないようにする。

use core::cmp::Reverse;
use serde::{Deserialize, Serialize};

use super::signal::{self, Light};
use crate::command::{NodeId, RoadKind};
use std::collections::BTreeSet;

use crate::network::{LaneId, LinkId, Network, SegmentId, SegmentKind};
use crate::units::Tick;

/// この tick 数より長く待った車は、道路の格に関わらず先に入れる。
pub(super) const PATIENCE: u32 = 30;

/// この tick 数より長く待った車は、交差点の中で止まった車を待たずに入る。
pub(super) const GIVE_UP: u32 = 2 * PATIENCE;

/// この tick 数より長く車線の上で位置の変わらない車は、詰まりから抜け出せないものとして、
/// 行き先に着いたことにする。手本のゲームで、長く詰まった車が消えるのにならう。
pub(super) const RESCUE: u32 = 300;

/// ノード `n` が、車どうしを譲らせる交差点か。
pub(super) fn is_junction(net: &Network, n: NodeId) -> bool {
    net.node(n).is_some_and(|x| x.segments.len() >= 3)
}

/// 右折レーンにこの台数より少なくない車が並んだら、埋まりかけているとみなす。先頭が待ちきれなくなるまでの長さも、
/// この数で割る。右折レーンに並べるのは 4 台までなので、あふれて後ろの車線をふさぐ前に通す。
const FULL: u32 = 3;

/// 1 歩の向きの角度。x の正の向きを 0 とし、y の正の向きへ 45 度ごとに 1 ずつ増える。
fn heading(step: (i8, i8)) -> u8 {
    match step {
        (1, 0) => 0,
        (1, 1) => 1,
        (0, 1) => 2,
        (-1, 1) => 3,
        (-1, 0) => 4,
        (-1, -1) => 5,
        (0, -1) => 6,
        (1, -1) => 7,
        _ => panic!("8 方向でない向き {step:?}"),
    }
}

/// 道路の格。大きいほど優先する。
///
/// バス通りは、路線バス（`bus`）には中の道路、ほかの車には小の道路の格にする。車の車線は小の道路と同じ 1 本なので、
/// 車まで優先すると、流せる台数は増えないまま横の道だけが待たされる。
/// 格は曲がり方より先に比べるので、右折するバスも、同じ通りの対向の車より先に通る。
pub(super) fn class(kind: SegmentKind, bus: bool) -> u8 {
    match kind {
        SegmentKind::Road(RoadKind::Bus) if !bus => 1,
        SegmentKind::Road(RoadKind::Small) => 1,
        SegmentKind::Road(RoadKind::Medium | RoadKind::Bus) => 2,
        SegmentKind::Road(RoadKind::Large) => 3,
        SegmentKind::Highway => 4,
    }
}

/// 交差点の中を、入ってくるリンクから出ていくリンクへ進む動き。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Move {
    from: LinkId,
    to: LinkId,
    /// ノードから見た、入ってくる腕と出ていく腕の向きの角度。
    arm_in: u8,
    arm_out: u8,
    /// 出口を、出ていく腕の向きから戻す量。中心線の左のいちばん中央寄りの車線が 1 で、道路の左の端の車線ほど大きい。
    /// 一方通行の道路の、中心線の右の車線では 0 以下になる。車線を決めない動きは 1 にする。
    back: i8,
}

impl Move {
    /// 車線を決めない動き。曲がる向きを見るときに使う。
    pub(super) fn new(net: &Network, from: LinkId, to: LinkId) -> Move {
        let step = |l| super::pos::link_geometry(net, l).expect("リンクがない").1;
        let (f, t) = (step(from), step(to));
        Move {
            from,
            to,
            arm_in: heading((-f.0, -f.1)),
            arm_out: heading(t),
            back: 1,
        }
    }

    /// 出ていくリンクの車線 `lane` に入る動き。
    pub(super) fn into_lane(net: &Network, from: LinkId, to: LinkId, lane: LaneId) -> Move {
        let lanes: Vec<LaneId> = net.link_lanes(to).collect();
        let index = lanes.iter().position(|l| *l == lane).unwrap_or(0);
        // 車線は片側 3 本までなので、戻す量は -2〜3 に収まり、隣の腕の入口や出口とは重ならない。0 以下になるのは
        // 一方通行の道路だけで、そこから入ってくる車はいないので、この腕の入口とも重ならない。
        let left = if net.one_way(to.segment).is_some() {
            lanes.len() / 2
        } else {
            lanes.len()
        };
        let side = |n: usize| i8::try_from(n).expect("車線が多すぎる");
        let back = side(left) - side(index);
        Move {
            back,
            ..Move::new(net, from, to)
        }
    }

    /// 円の上の入口と出口の位置。1 周を 64 に分ける。入口は腕の向きから 2 進めた所に、出口は腕の向きから
    /// `back` 戻した所に置く。同じリンクの違う車線へ入る 2 つの動きは、出口が別の点になるので、
    /// 道筋が交わるかを入口と出口の並びだけで対称に決められる。
    fn ends(&self) -> (u8, u8) {
        (
            self.arm_in * 8 + 2,
            (self.arm_out * 8 + 64).wrapping_add_signed(-self.back) % 64,
        )
    }

    /// 入ってくる腕から見た、出ていく腕の向き。1〜3 は左折、4 は直進、5〜7 は右折、0 は折り返しである。
    pub(super) fn bend(&self) -> u8 {
        (self.arm_out + 8 - self.arm_in) % 8
    }

    /// 曲がり方の順位。直進と左折は 0、右折は 1、折り返しは 2 である。
    fn turn(&self) -> u8 {
        match self.bend() {
            0 => 2,
            5..=7 => 1,
            _ => 0,
        }
    }

    fn crosses(&self, other: &Move) -> bool {
        let (p, q) = self.ends();
        let (a, b) = other.ends();
        let inside = |x: u8| (x + 64 - p) % 64 < (q + 64 - p) % 64;
        inside(a) != inside(b)
    }

    /// 車線を問わずに見た衝突。同じリンクへ入れば合流とみなす。
    #[cfg(test)]
    pub(super) fn conflicts(&self, other: &Move) -> bool {
        self.from != other.from && (self.to == other.to || self.crosses(other))
    }

    /// [`Move::into_lane`] で作った 2 つの動きが衝突するか。同じ車線へ入るか、道筋が交わるときである。
    /// 同じリンクへ入っても、車線が違えば合流しない。そのときも、出口の車線の並びと入口の向きの並びが
    /// 逆なら道筋が交わる。入ってくるリンクが違えば 4 つの端はどれも別の点なので、向きを入れ替えても
    /// 結果は変わらない。
    pub(super) fn conflicts_in(&self, other: &Move) -> bool {
        self.from != other.from
            && ((self.to == other.to && self.back == other.back) || self.crosses(other))
    }
}

/// 車道の四角の縁までの距離（mm）と速さ（mm/tick）。
pub(super) type Reach = (i64, i64);

/// 交差点の手前まで来た、車線の先頭の車。
#[derive(Clone, Copy, Debug)]
pub(super) struct Approach {
    /// 車を見分ける番号。呼ぶ側で決め、止める候補を返すときに使う。
    pub id: usize,
    pub node: NodeId,
    /// 入ってくるリンクと、出ていくリンク。
    pub from: LinkId,
    pub to: LinkId,
    pub lane: LaneId,
    /// 出ていくリンクで入る車線。
    pub to_lane: LaneId,
    /// 入ってくるリンクの道路と、バスかどうかで決まる格（[`class`]）。
    pub class: u8,
    /// 右折レーンの先頭にいれば、右折レーンの車の台数。
    pub turning: Option<usize>,
    /// 停止線で止めると、減速の上限を破るか。
    pub committed: bool,
    /// 出ていく車線に、交差点を抜けきるだけの空きがありそうか。
    pub room: bool,
    /// 停止線で待った tick 数。
    pub waited: u32,
    /// 車道の四角に入るまでの距離と、この tick に出しうるいちばん速い速さ。その速さのまま進んで四角に入るまでの
    /// 時間より、交差点の中の車がいまの速さのまま進んで四角を抜けるまでの時間が短ければ、その車を待たない。
    pub arrives: Reach,
    /// 停止線を越える前から、車道の四角にかかっているか。1 マスのリンクで、手前の交差点を抜けた所で待つ車などである。
    /// 交差点の中にいる車（[`Inside`]）にも数えて交わる車を待たせるので、ほかの候補より先に見て、
    /// 待たせた候補の押さえた動きに止められないようにする。
    pub in_box: bool,
}

/// 交差点の中にいる車。
#[derive(Clone, Copy, Debug)]
pub(super) struct Inside {
    pub node: NodeId,
    /// 入ってきたリンクと、いまのリンク。
    pub from: LinkId,
    pub to: LinkId,
    /// いまの車線。
    pub lane: LaneId,
    /// 止まっているか。
    pub stopped: bool,
    /// 車道の四角を抜けるまでの距離と、いまの速さ。
    pub leaves: Reach,
}

/// 交差点で止める候補。
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Held {
    /// 停止線で止める候補の `id`。小さい順に並ぶ。
    pub ids: Vec<usize>,
    /// 止める候補のうち、横断歩道の人に譲って待つ候補の `id`。小さい順に並ぶ。先の車線に空きがあり、
    /// 交差点の中で止まった車に道筋を塞がれていない候補で、動いている車に塞がれていても入れる。
    pub yielded: Vec<usize>,
    /// 交差点の中で止まった車を無視して入れた候補の数。
    pub passed: u64,
}

/// 交差点ごとに候補を優先の順に見て、tick `now` に停止線で止める候補を決める。
/// `walks` は人のいる横断歩道と、長く待った人のいる横断歩道（交差点と腕の区間）で、入ってくる腕か
/// 出ていく腕がそこにかかる候補は止める。
pub(super) fn holds(
    net: &Network,
    mut cands: Vec<Approach>,
    mut inside: Vec<Inside>,
    now: Tick,
    walks: &BTreeSet<(NodeId, SegmentId)>,
    signals: &signal::Demand,
) -> Held {
    let mut passed = 0_u64;
    cands.sort_unstable_by_key(|c| (c.node, c.id));
    // 同じノードの中の並びは結果に効かない。
    inside.sort_unstable_by_key(|x| x.node);
    let mut held = Vec::new();
    let mut yielded = Vec::new();
    let mut group: Vec<(Approach, Move)> = Vec::new();
    // 置いた動きと、それが交差点の中で止まった車のものか、交差点の中の車の、車道の四角を抜けるまでの距離と速さ。
    let mut placed: Vec<(Move, bool, Option<Reach>)> = Vec::new();
    for same in cands.chunk_by(|a, b| a.node == b.node) {
        let node = same[0].node;
        let lo = inside.partition_point(|x| x.node < node);
        let hi = inside.partition_point(|x| x.node <= node);
        group.clear();
        group.extend(
            same.iter()
                .map(|c| (*c, Move::into_lane(net, c.from, c.to, c.to_lane))),
        );
        let mut red = 0;
        if let Some(st) = signal::state(net, node, now, signals) {
            red = st.red_ticks;
            // 青でない腕の候補は、止まりきれるかぎり停止線で止め、動きも置かない。
            group.retain(|(c, mv)| {
                // 右折の矢印のあいだは、右折レーンの車だけを通す。
                let axis = mv.arm_in % 4;
                let go = st.light_for(axis) == Light::Green
                    && (!st.arrow_for(axis) || c.turning.is_some());
                let stop = !c.committed && !go;
                if stop {
                    held.push(c.id);
                }
                !stop
            });
        }
        // 入ってくる腕か出ていく腕の横断歩道に人がいる。
        let peds = |c: &Approach| {
            !walks.is_empty()
                && (walks.contains(&(node, c.from.segment))
                    || walks.contains(&(node, c.to.segment)))
        };
        if group.len() <= 1 && lo == hi {
            // ほかに車がいなければ、先の車線の空きと横断歩道の人だけで決まる。
            if let Some((c, _)) = group.first()
                && !(c.committed || (c.room && !peds(c)))
            {
                held.push(c.id);
                if c.room {
                    yielded.push(c.id);
                }
            }
            continue;
        }
        // 赤のあいだに待った分は、右折レーンが埋まりかけていても割らない。
        let patience = |c: &Approach| {
            let full = c.turning.is_some_and(|n| n >= FULL as usize);
            red + if full { PATIENCE / FULL } else { PATIENCE }
        };
        group.sort_unstable_by_key(|(c, mv)| {
            (
                !c.committed,
                !c.in_box,
                c.waited < patience(c),
                Reverse(c.class),
                mv.turn(),
                Reverse(c.waited),
                c.lane,
            )
        });
        placed.clear();
        placed.extend(inside[lo..hi].iter().map(|x| {
            (
                Move::into_lane(net, x.from, x.to, x.lane),
                x.stopped,
                Some(x.leaves),
            )
        }));
        for (c, mv) in &group {
            // この tick のうちに四角に入らない候補は、この tick のうちに四角を抜ける車を待たない。
            let blocked = |skip_stopped: bool| {
                placed
                    .iter()
                    .filter(|(_, stopped, leaves)| {
                        !(skip_stopped && *stopped)
                            && !leaves.is_some_and(|l| gone_before(l, c.arrives))
                    })
                    .any(|(m, ..)| m.conflicts_in(mv))
            };
            // 待ちすぎた車は、交差点の中で止まった車の脇をすり抜けて入る。
            let skip_stopped = c.waited >= GIVE_UP;
            let clear = c.room && !blocked(skip_stopped);
            let free = clear && !peds(c);
            if !(c.committed || free) {
                held.push(c.id);
                // 動いている車に道筋を塞がれていても、人に譲った tick として数える。人に譲るあいだは道筋を
                // 押さえず、交わる車を先に通すので、その車を待つ tick も人のための待ちである。
                let stuck = !skip_stopped
                    && placed
                        .iter()
                        .any(|(m, stopped, _)| *stopped && m.conflicts_in(mv));
                if c.room && peds(c) && !stuck {
                    yielded.push(c.id);
                }
            } else if !c.committed && blocked(false) {
                passed = passed.saturating_add(1);
            }
            // 待たせた候補も、先の車線に空きがあれば動きを押さえ、後の候補に割り込ませない。
            // ただし、横断歩道の人だけのために待つ候補は押さえない。停止線で止まっていて、人が渡り終えるまで
            // 交差点に入らないので、その道筋と交わる後の候補を止めても、どの車も先に進めないためである。
            let for_peds = clear && !free;
            if c.committed || (c.room && !for_peds) {
                placed.push((*mv, false, None));
            }
        }
    }
    held.sort_unstable();
    yielded.sort_unstable();
    Held {
        ids: held,
        yielded,
        passed,
    }
}

/// 交差点の中の車（車道の四角を抜けるまでの距離 `rest` と速さ `v`）が、いまの速さのまま進んで四角を抜けるのが、
/// 候補（四角に入るまでの距離 `to_box` と、いちばん速い速さ `u`）が四角に入るより先か。止まった車は抜けない。
fn gone_before((rest, v): Reach, (to_box, u): Reach) -> bool {
    v > 0 && to_box > 0 && rest.saturating_mul(u) < to_box.saturating_mul(v)
}

/// 詰まりをほどく救済が働いた回数。状態には入れず、状態ハッシュにも含めない。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rescues {
    /// `GIVE_UP` を越えて待った車が、交差点の中で止まった車を無視して入った回数。
    pub passed_stuck: u64,
    /// `RESCUE` を越えて止まったままの車を、行き先に着いたことにした回数。
    pub teleported: u64,
    /// 車線に出られないまま `RESCUE` を越えて待った車を、出発の建物から歩く移動に切り替えた回数。
    pub walked_instead: u64,
}
