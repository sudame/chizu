//! 街の状態の書き出しと読み戻し。
//!
//! 記録の再生は遊んだ時間に比例して長くなるので、保存データには街の状態そのものも入れる。
//! 書き出すのは [`World`] の欄のすべてで、作り直せる経路探索だけを除く。読み戻した街は、
//! 書き出す前の街と状態ハッシュが一致し、同じ操作と tick を進めれば同じ街になる。
//!
//! # バイト列の形式
//!
//! ```text
//! 先頭       b"CHIZUSTA"（8 バイト）
//! 版         u32（リトルエンディアン）
//! 検査の値   u64（リトルエンディアン）。このあとのバイト列の xxh3（64 ビット）
//! 形の長さ   u32（リトルエンディアン）
//! 形         World の欄の名前と型（[`shape::Shape`]）
//! 中身       World を postcard で書いたもの
//! ```
//!
//! 読み戻すときは、中身を読む前に検査の値を比べる。書き込みが途中で切れたものや、壊れたものを、
//! 読み違えた中身から街を作り直す前に断るためである。中身の欄の多くは状態ハッシュに入らないので、
//! 読み戻したあとの状態ハッシュの比較だけでは、その欄が壊れていても気づけない。
//!
//! postcard は欄を宣言の順に書き、整数は可変長、列は要素数のあとに要素を順に書く。
//! 状態の表は `BTreeMap` と `Vec` だけなので、同じ街からは同じバイト列になる。
//!
//! # 前の形の街を開く
//!
//! 遊んでいる街を更新のたびに記録から作り直すと、日数に比例して待たせるうえ、計算の規則が変わっていれば
//! 別の街になる。そのため、状態の形が変わっても、前の形のバイト列をそのまま読めるように保つ。
//! 添えてある形がいまの型の形と違えば、欄を名前で突き合わせて読む（[`read`]）。形が変わっただけなら版は上げない。
//!
//! - 欄を足す：`#[serde(default)]` か `#[serde(default = "...")]` を付け、前からある街での値を決める。
//! - 欄を消す：`tests/snapshot_compat.rs` の `REMOVED` に足す。
//! - 並べ替える、整数の幅を広げる、`Option` で包む：何もしなくてよい。
//! - 欄か変種の名前を変える：[`RENAMED`] に足す。serde の `alias` は使わない。
//! - 種類の数だけ並ぶ配列を伸ばす：`#[serde(deserialize_with = "crate::snapshot::padded")]` を付ける。
//! - 型を変える：`deserialize_with` で前の型も受ける。`is_human_readable()` が真のときだけ前の形がありうる。
//!   偽のときは、いまの型をそのまま読む。
//! - 前の値のままでは中身の意味が合わない：[`SNAPSHOT_VERSION`] を上げ、`from_snapshot_where` で、
//!   古い版から読んだ街を `check_refs` の前に直す。
//!
//! これまでの形は `tests/snapshot-shapes/` に貯めてあり、`tests/snapshot_compat.rs` が、どの形も読めることを
//! 確かめる。`tests/old-cities/` の前の版の街は、開いて続きを進められることまで確かめる。
//! 読み替えられないバイト列は断り、保存データの側が記録を再生する。

use core::fmt;

use std::sync::OnceLock;

use serde::de::{Deserialize, DeserializeOwned, Deserializer};
use xxhash_rust::xxh3::xxh3_64;

use crate::routing::GraphError;
use crate::world::World;

mod read;
#[cfg(any(test, feature = "test-util"))]
pub mod samples;
mod shape;

use read::{Input, Reader};
use shape::Shape;

const MAGIC: &[u8; 8] = b"CHIZUSTA";

/// 先頭、版、検査の値を合わせた長さ。
const HEADER_LEN: usize = 8 + 4 + 8;

/// 書き出す形式の版。形を変えただけでは上げない。
pub const SNAPSHOT_VERSION: u32 = 65;

/// 形を添えずに書いていた版と、その形。
const SHAPES_BEFORE_65: &[(u32, &[u8])] = &[
    (61, include_bytes!("snapshot/shapes/61.bin")),
    (62, include_bytes!("snapshot/shapes/62.bin")),
    (63, include_bytes!("snapshot/shapes/63.bin")),
    (64, include_bytes!("snapshot/shapes/64.bin")),
];

/// 名前を変えた欄と変種。型の名前、前の名前、いまの名前の順に並べる。
const RENAMED: &[(&str, &str, &str)] = &[
    // 読み替えのテスト（`tests::New`）で使う。
    #[cfg(test)]
    ("New", "before", "after"),
];

/// いまの [`World`] の形と、それを書き出したもの。
fn world_shape() -> &'static (Shape, Vec<u8>) {
    static SHAPE: OnceLock<(Shape, Vec<u8>)> = OnceLock::new();
    SHAPE.get_or_init(|| {
        let shape = Shape::of::<World>();
        let bytes = shape.encode();
        (shape, bytes)
    })
}

/// `shape` の形で書いた街の中身 `body` を読む。
fn read_world(shape: &[u8], body: &[u8]) -> Result<World, SnapshotError> {
    let (current, current_bytes) = world_shape();
    if shape == current_bytes.as_slice() {
        return read_body(current, false, body);
    }
    let old = Shape::decode(shape);
    let old = old.ok_or_else(|| SnapshotError::Decode("形を読めない".to_owned()))?;
    read_body(&old, true, body)
}

/// `by_name` が偽なら、`shape` は `T` の形と同じである。
fn read_body<T: DeserializeOwned>(
    shape: &Shape,
    by_name: bool,
    body: &[u8],
) -> Result<T, SnapshotError> {
    let mut input = Input {
        bytes: body,
        shape,
        by_name,
    };
    let value = T::deserialize(Reader::Read(&mut input, shape.root()))
        .map_err(|e| SnapshotError::Decode(e.0))?;
    match input.bytes.len() {
        0 => Ok(value),
        n => Err(SnapshotError::TrailingBytes(n)),
    }
}

/// 要素の種類が増えて伸びた配列を読む。前の形で足りない分は、既定の値で埋める。
pub(crate) fn padded<'de, D, T, const N: usize>(d: D) -> Result<[T; N], D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
    [T; N]: Deserialize<'de>,
{
    if !d.is_human_readable() {
        return <[T; N]>::deserialize(d);
    }
    let mut old = Vec::<T>::deserialize(d)?.into_iter();
    Ok(std::array::from_fn(|_| old.next().unwrap_or_default()))
}

/// 街の状態を読み戻せない理由。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotError {
    /// 先頭が `CHIZUSTA` でない。
    BadMagic,
    /// 形式の版が違う。
    UnsupportedVersion(u32),
    /// 中身のバイト列が、検査の値と合わない。
    Checksum,
    /// 中身を読めない。
    Decode(String),
    /// 中身のあとに余りがある。
    TrailingBytes(usize),
    /// 読めた中身を、呼び出し側が受け入れなかった。
    Rejected,
    /// 読めた中身の、住民、建物、移動などのあいだの参照が食い違っている。
    Inconsistent(&'static str),
    /// 読めた網の中身が食い違っていて、経路探索のグラフを作れない。
    Network(GraphError),
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SnapshotError::BadMagic => write!(f, "街の状態の先頭が違う"),
            SnapshotError::UnsupportedVersion(v) => write!(
                f,
                "街の状態の形式の版 {v} は読めない（いまの版は {SNAPSHOT_VERSION}）"
            ),
            SnapshotError::Checksum => write!(f, "街の状態が壊れている（検査の値が合わない）"),
            SnapshotError::Decode(e) => write!(f, "街の状態を読めない：{e}"),
            SnapshotError::Rejected => write!(f, "街の状態が保存データのほかの欄と食い違う"),
            SnapshotError::TrailingBytes(n) => write!(f, "街の状態のあとに {n} バイトの余りがある"),
            SnapshotError::Inconsistent(what) => {
                write!(f, "街の状態の中身が食い違っている：{what}")
            }
            SnapshotError::Network(e) => write!(f, "街の状態の道路網が食い違っている：{e}"),
        }
    }
}

impl World {
    /// 街の状態をバイト列に書き出す。
    pub fn to_snapshot(&self) -> Vec<u8> {
        let shape = &world_shape().1;
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&SNAPSHOT_VERSION.to_le_bytes());
        out.extend_from_slice(&[0; 8]);
        out.extend_from_slice(&(shape.len() as u32).to_le_bytes());
        out.extend_from_slice(shape);
        let mut out = postcard::to_extend(self, out).expect("街の状態を書き出せない");
        let checksum = xxh3_64(&out[HEADER_LEN..]);
        out[HEADER_LEN - 8..HEADER_LEN].copy_from_slice(&checksum.to_le_bytes());
        out
    }

    /// [`World::to_snapshot`] で書き出したバイト列から街を作り直す。
    pub fn from_snapshot(bytes: &[u8]) -> Result<World, SnapshotError> {
        World::from_snapshot_where(bytes, |_| true)
    }

    /// [`World::from_snapshot`] と同じだが、読んだ中身を `accept` に見せ、`false` なら
    /// [`SnapshotError::Rejected`] で断る。経路探索のグラフは、`accept` が受け入れてから作る。
    /// 保存データのほかの欄と食い違う中身から、グラフを作り始めないためである。
    pub fn from_snapshot_where(
        bytes: &[u8],
        accept: impl FnOnce(&World) -> bool,
    ) -> Result<World, SnapshotError> {
        let rest = bytes
            .strip_prefix(MAGIC.as_slice())
            .ok_or(SnapshotError::BadMagic)?;
        let (version, rest) = rest
            .split_first_chunk::<4>()
            .ok_or_else(|| SnapshotError::Decode("版が途中で切れている".to_owned()))?;
        let version = u32::from_le_bytes(*version);
        let known = SHAPES_BEFORE_65.iter().find(|(v, _)| *v == version);
        if version < 65 && known.is_none() || version > SNAPSHOT_VERSION {
            return Err(SnapshotError::UnsupportedVersion(version));
        }
        let (checksum, body) = rest
            .split_first_chunk::<8>()
            .ok_or_else(|| SnapshotError::Decode("検査の値が途中で切れている".to_owned()))?;
        if u64::from_le_bytes(*checksum) != xxh3_64(body) {
            return Err(SnapshotError::Checksum);
        }
        let (shape, body) = match known {
            Some((_, shape)) => (*shape, body),
            None => body
                .split_first_chunk::<4>()
                .and_then(|(len, rest)| rest.split_at_checked(u32::from_le_bytes(*len) as usize))
                .ok_or_else(|| SnapshotError::Decode("形が途中で切れている".to_owned()))?,
        };
        let mut world = read_world(shape, body)?;
        world.check_refs()?;
        world.restore_derived();
        if !accept(&world) {
            return Err(SnapshotError::Rejected);
        }
        world.rebuild_router().map_err(SnapshotError::Network)?;
        Ok(world)
    }
}

#[cfg(any(test, feature = "test-util"))]
impl World {
    /// 検査の値は通るが、区間から指されたノードがない道路網を持つ状態を書き出す。
    /// 読み戻すと [`SnapshotError::Network`] で断られる。他の crate のテストが、
    /// 崩れた状態を読ませるために使う。状態と、その状態ハッシュを返す。
    pub fn to_snapshot_with_broken_network(&self) -> (Vec<u8>, u64) {
        let mut world = self.clone();
        let (node, _) = world.network().nodes().next().expect("ノードがない");
        world.network_mut().remove_node_unchecked(node);
        (world.to_snapshot(), world.state_hash())
    }
}

/// 長さを型で決めた配列を、要素を順に並べた列として書く。serde は長い配列をそのままでは扱えない。
pub(crate) mod big_array {
    use serde::de::{Deserialize, Deserializer, Error, SeqAccess, Visitor};
    use serde::ser::{SerializeTuple, Serializer};
    use std::fmt;
    use std::marker::PhantomData;

    pub fn serialize<S, T, const N: usize>(value: &[T; N], s: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
        T: serde::Serialize,
    {
        let mut t = s.serialize_tuple(N)?;
        for v in value {
            t.serialize_element(v)?;
        }
        t.end()
    }

    struct ArrayVisitor<T, const N: usize>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>, const N: usize> Visitor<'de> for ArrayVisitor<T, N> {
        type Value = Box<[T; N]>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "{N} 個の要素の列")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Box<[T; N]>, A::Error> {
            let mut v = Vec::with_capacity(N);
            for i in 0..N {
                v.push(
                    seq.next_element()?
                        .ok_or_else(|| A::Error::invalid_length(i, &self))?,
                );
            }
            v.into_boxed_slice()
                .try_into()
                .map_err(|_| A::Error::custom("要素の数が違う"))
        }
    }

    pub fn deserialize_boxed<'de, D, T, const N: usize>(d: D) -> Result<Box<[T; N]>, D::Error>
    where
        D: Deserializer<'de>,
        T: Deserialize<'de>,
    {
        d.deserialize_tuple(N, ArrayVisitor::<T, N>(PhantomData))
    }

    pub fn deserialize<'de, D, T, const N: usize>(d: D) -> Result<[T; N], D::Error>
    where
        D: Deserializer<'de>,
        T: Deserialize<'de>,
    {
        let boxed = deserialize_boxed::<D, T, N>(d)?;
        Ok(*boxed)
    }

    /// `Box<[T; N]>` の欄に使う。
    pub mod boxed {
        use serde::{Deserialize, Deserializer, Serializer};

        // serde の `serialize_with` は欄への参照を渡すので、`&Box` で受ける。
        #[allow(clippy::borrowed_box)]
        pub fn serialize<S, T, const N: usize>(value: &Box<[T; N]>, s: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
            T: serde::Serialize,
        {
            super::serialize(value, s)
        }

        pub fn deserialize<'de, D, T, const N: usize>(d: D) -> Result<Box<[T; N]>, D::Error>
        where
            D: Deserializer<'de>,
            T: Deserialize<'de>,
        {
            super::deserialize_boxed(d)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde::{Deserialize, Serialize};

    use super::shape::Node;
    use super::*;

    #[derive(Serialize, Deserialize)]
    enum OldKind {
        Gone,
        Sized { size: u8 },
        Plain(u16),
    }

    #[derive(Serialize, Deserialize)]
    struct Old {
        gone: BTreeMap<u8, Vec<(OldKind, i64)>>,
        before: i32,
        narrow: u16,
        always: u8,
        flags: [bool; 2],
        fare: u16,
        kinds: Vec<OldKind>,
        last: bool,
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum NewKind {
        Added,
        Plain(u32),
        Sized {
            #[serde(default)]
            extra: Option<u8>,
            size: u8,
        },
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Fares {
        city: u16,
        lines: Vec<u16>,
    }

    /// 前は数だけだった運賃も受ける。
    fn fares<'de, D: Deserializer<'de>>(d: D) -> Result<Fares, D::Error> {
        if !d.is_human_readable() {
            return Fares::deserialize(d);
        }
        struct Either;
        impl<'de> serde::de::Visitor<'de> for Either {
            type Value = Fares;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("運賃")
            }
            fn visit_u64<E: serde::de::Error>(self, city: u64) -> Result<Fares, E> {
                Ok(Fares {
                    city: city as u16,
                    lines: Vec::new(),
                })
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<Fares, A::Error> {
                Fares::deserialize(serde::de::value::MapAccessDeserializer::new(map))
            }
        }
        d.deserialize_any(Either)
    }

    fn seven() -> u32 {
        7
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct New {
        last: bool,
        #[serde(default = "seven")]
        added: u32,
        kinds: Vec<NewKind>,
        narrow: u64,
        always: Option<u8>,
        #[serde(deserialize_with = "padded")]
        flags: [bool; 3],
        #[serde(deserialize_with = "fares")]
        fare: Fares,
        after: i32,
    }

    #[test]
    fn a_changed_type_is_read_by_name() {
        let old = Old {
            gone: BTreeMap::from([(1, vec![(OldKind::Gone, -5), (OldKind::Plain(300), 1 << 40)])]),
            before: -70_000,
            narrow: 40_000,
            always: 200,
            flags: [false, true],
            fare: 12,
            kinds: vec![OldKind::Plain(500), OldKind::Sized { size: 9 }],
            last: true,
        };
        let body = postcard::to_allocvec(&old).unwrap();
        let shape = Shape::decode(&Shape::of::<Old>().encode()).unwrap();
        let new: New = read_body(&shape, true, &body).unwrap();
        let expected = New {
            last: true,
            added: 7,
            kinds: vec![
                NewKind::Plain(500),
                NewKind::Sized {
                    extra: None,
                    size: 9,
                },
            ],
            narrow: 40_000,
            always: Some(200),
            flags: [false, true, false],
            fare: Fares {
                city: 12,
                lines: Vec::new(),
            },
            after: -70_000,
        };
        assert_eq!(new, expected);

        // いまの形で書いたものは、並びの順でも名前でも同じに読める。
        let body = postcard::to_allocvec(&expected).unwrap();
        let shape = Shape::of::<New>();
        for by_name in [false, true] {
            assert_eq!(read_body::<New>(&shape, by_name, &body).unwrap(), expected);
        }
    }

    /// 既定の値を決めずに足した欄は、黙って埋めずに断る。
    #[test]
    fn a_field_without_a_default_is_refused() {
        #[derive(Debug, Serialize, Deserialize)]
        struct Before {
            a: u8,
        }
        #[derive(Debug, Serialize, Deserialize)]
        struct After {
            a: u8,
            b: u8,
        }
        let body = postcard::to_allocvec(&Before { a: 1 }).unwrap();
        let read = read_body::<After>(&Shape::of::<Before>(), true, &body);
        assert!(matches!(read, Err(SnapshotError::Decode(m)) if m.contains("`b`")));
    }

    #[test]
    fn a_broken_body_is_refused() {
        let shape = Shape::of::<Vec<(u8, i64)>>();
        let read = |body: &[u8]| read_body::<Vec<(u8, i64)>>(&shape, true, body);
        assert_eq!(read(&[1, 5, 3]).unwrap(), [(5, -2)]);
        assert_eq!(read(&[1, 5, 3, 0]), Err(SnapshotError::TrailingBytes(1)));
        // 細工した形でも、読むのが終わらなくなったり、スタックがあふれたりしない。
        let decode = |nodes: Vec<Node>| Shape::decode(&postcard::to_allocvec(&nodes).unwrap());
        assert_eq!(decode(vec![Node::Unit, Node::Array(u32::MAX, 0)]), None);
        assert_eq!(decode(vec![Node::Option(0)]), None);
        let deep = std::iter::once(Node::Bool).chain((0..300_000).map(Node::Newtype));
        assert_eq!(decode(deep.collect()), None);
        for body in [&[][..], &[1, 5], &[0xff; 11], &[200, 1, 5, 3]] {
            assert!(matches!(read(body), Err(SnapshotError::Decode(_))));
        }
    }

    /// 検査の値を通ったまま網の整合が崩れた状態は、panic せず `Network` で断る。
    #[test]
    fn broken_network_is_rejected_without_panic() {
        let mut world = World::new(1);
        let (node, _) = world
            .network()
            .nodes()
            .next()
            .expect("高速道路のノードがない");
        world.network_mut().remove_node_unchecked(node);
        let bytes = world.to_snapshot();
        assert_eq!(
            World::from_snapshot(&bytes).err(),
            Some(SnapshotError::Network(GraphError::MissingNode(node)))
        );
    }
}
