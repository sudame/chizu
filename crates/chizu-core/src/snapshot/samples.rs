//! これまでの形で書いた街の状態を、いまの型で読めるかを確かめる口。テストだけで使う。

use super::shape::{Node, Shape};
use super::{SHAPES_BEFORE_65, read_world, world_shape};

/// いまの形を書き出したもの。
pub fn current_shape() -> &'static [u8] {
    &world_shape().1
}

/// 形を添えずに書いていた版の形。
pub fn shapes_before_65() -> impl Iterator<Item = &'static [u8]> {
    SHAPES_BEFORE_65.iter().map(|(_, s)| *s)
}

/// `shape` の形で、どの変種も 1 度は出てくる中身を書き、いまの型で読む。値どうしの整合は見ない。
pub fn read_samples(shape: &[u8]) -> Result<(), String> {
    let decoded = Shape::decode(shape).ok_or("形を読めない")?;
    for body in samples(&decoded, decoded.root()) {
        read_world(shape, &body).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn varint(mut n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
    out
}

/// 子の中身を並びの順につないだもの。どの子の中身も 1 度は出るように、いちばん多い子に合わせて作る。
fn joined(parts: &[Vec<Vec<u8>>]) -> Vec<Vec<u8>> {
    let most = parts.iter().map(Vec::len).max().unwrap_or(1);
    (0..most)
        .map(|i| parts.iter().flat_map(|p| p[i % p.len()].clone()).collect())
        .collect()
}

/// 節の形で書いた中身の組。全部を読めば、どの変種も 1 度は出る。
fn samples(shape: &Shape, at: u32) -> Vec<Vec<u8>> {
    let of = |t: &u32| samples(shape, *t);
    let list = |items: Vec<Vec<u8>>| {
        let mut out = varint(items.len() as u64);
        out.extend(items.concat());
        vec![out]
    };
    match shape.node(at) {
        Node::Unit => vec![Vec::new()],
        Node::Bool | Node::U8 | Node::I8 | Node::Unsigned | Node::Signed => vec![vec![0]],
        Node::Option(t) => std::iter::once(vec![0])
            .chain(of(t).into_iter().map(|b| [vec![1], b].concat()))
            .collect(),
        Node::Seq(t) => list(of(t)),
        Node::Map(k, v) => list(joined(&[of(k), of(v)])),
        Node::Array(n, t) => {
            let items = of(t);
            let n = *n as usize;
            (0..items.len().div_ceil(n))
                .map(|i| {
                    (0..n)
                        .flat_map(|j| items[(i * n + j) % items.len()].clone())
                        .collect()
                })
                .collect()
        }
        Node::Tuple(c) => joined(&c.iter().map(of).collect::<Vec<_>>()),
        Node::Newtype(t) => of(t),
        Node::Struct(c) => joined(&c.iter().map(|(_, t)| of(t)).collect::<Vec<_>>()),
        Node::Enum(c) => (0..)
            .zip(c)
            .flat_map(|(i, (_, t))| of(t).into_iter().map(move |b| [varint(i), b].concat()))
            .collect(),
    }
}
