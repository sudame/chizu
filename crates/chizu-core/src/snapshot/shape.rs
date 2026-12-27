//! 街の状態の形。欄の名前と型を、型の定義（serde の `Deserialize`）から取り出したもの。
//!
//! 書き出しに形を添えておけば、あとで欄が増えたり並びが変わったりしても、名前で突き合わせて読める
//! （[`super::read`]）。形は [`Node`] の列で、子は自分より前の番号で指す。同じ中身のものは 1 つにまとめる。

use std::collections::BTreeMap;

use serde::de::{self, DeserializeOwned, DeserializeSeed, IntoDeserializer, Visitor};
use serde::{Deserialize, Serialize};

use super::read::{Error, Reader};

/// 形の節。番号は [`Shape`] の中の位置である。整数の幅は書き方が変わる分だけを分ける。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) enum Node {
    Unit,
    Bool,
    /// 1 バイトのまま書く整数。
    U8,
    I8,
    /// 可変長で書く整数。
    Unsigned,
    Signed,
    Option(u32),
    Seq(u32),
    Map(u32, u32),
    /// 同じ型の要素が決まった数だけ並ぶ。
    Array(u32, u32),
    Tuple(Vec<u32>),
    Newtype(u32),
    Struct(Vec<(String, u32)>),
    /// 変種の名前と中身。中身は `Unit`、`Newtype`、`Tuple` か `Array`、`Struct` のどれかである。
    Enum(Vec<(String, u32)>),
}

impl Node {
    fn children(&self) -> Vec<u32> {
        match self {
            Node::Option(a) | Node::Seq(a) | Node::Array(_, a) | Node::Newtype(a) => vec![*a],
            Node::Map(k, v) => vec![*k, *v],
            Node::Tuple(c) => c.clone(),
            Node::Struct(c) | Node::Enum(c) => c.iter().map(|(_, t)| *t).collect(),
            Node::Unit | Node::Bool | Node::U8 | Node::I8 | Node::Unsigned | Node::Signed => {
                Vec::new()
            }
        }
    }
}

/// 最後の節が全体の形である。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    nodes: Vec<Node>,
    /// 節の中身が、いつも 0 バイトか。
    empty: Vec<bool>,
}

/// 形の深さの上限。読むときの再帰がスタックをあふれさせないように区切る。
const MAX_DEPTH: u32 = 64;

impl Shape {
    pub(crate) fn of<T: DeserializeOwned>() -> Shape {
        let mut tree = Tree::Unknown;
        while !tree.done() {
            T::deserialize(Reader::trace(&mut tree)).expect("型の形を調べられない");
        }
        let mut shape = Interner::default();
        shape.add(&tree);
        Shape::new(shape.nodes).expect("型の形が深すぎるか、中身のない要素が並んでいる")
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        postcard::to_allocvec(&self.nodes).expect("形を書き出せない")
    }

    pub(crate) fn decode(bytes: &[u8]) -> Option<Shape> {
        let (nodes, left) = postcard::take_from_bytes::<Vec<Node>>(bytes).ok()?;
        left.is_empty().then(|| Shape::new(nodes)).flatten()
    }

    /// 読むのが必ず終わる形かを確かめる。子は自分より前にあって輪を作らず、深すぎない。0 バイトの要素が並ぶ
    /// 配列は、バイト列を使い切らずにいくらでも長く読めるので断る。
    fn new(nodes: Vec<Node>) -> Option<Shape> {
        let mut depth: Vec<u32> = Vec::with_capacity(nodes.len());
        let mut empty: Vec<bool> = Vec::with_capacity(nodes.len());
        for node in &nodes {
            let children = node.children();
            let mut deepest = 0;
            for c in &children {
                deepest = deepest.max(*depth.get(*c as usize)? + 1);
            }
            let all_empty = children.iter().all(|c| empty[*c as usize]);
            if deepest > MAX_DEPTH || matches!(node, Node::Array(..)) && all_empty {
                return None;
            }
            depth.push(deepest);
            empty.push(match node {
                Node::Unit => true,
                Node::Array(n, _) => *n == 0,
                Node::Tuple(_) | Node::Newtype(_) | Node::Struct(_) => all_empty,
                _ => false,
            });
        }
        (!nodes.is_empty()).then_some(Shape { nodes, empty })
    }

    pub(crate) fn is_empty(&self, i: u32) -> bool {
        self.empty[i as usize]
    }

    pub(crate) fn root(&self) -> u32 {
        self.nodes.len() as u32 - 1
    }

    pub(crate) fn node(&self, i: u32) -> &Node {
        &self.nodes[i as usize]
    }
}

/// 調べている途中の形。列挙型は 1 度に 1 つの変種しか作れないので、全部の変種を見るまで繰り返す。
pub(crate) enum Tree {
    Unknown,
    Leaf(Node),
    Option(Box<Tree>),
    Seq(Box<Tree>),
    Map(Box<(Tree, Tree)>),
    Tuple(Vec<Tree>),
    Newtype(Box<Tree>),
    Struct(Vec<(&'static str, Tree)>),
    Enum(Vec<(&'static str, Tree)>),
}

impl Tree {
    fn done(&self) -> bool {
        match self {
            Tree::Unknown => false,
            Tree::Leaf(_) => true,
            Tree::Option(t) | Tree::Seq(t) | Tree::Newtype(t) => t.done(),
            Tree::Map(kv) => kv.0.done() && kv.1.done(),
            Tree::Tuple(c) => c.iter().all(Tree::done),
            Tree::Struct(c) | Tree::Enum(c) => c.iter().all(|(_, t)| t.done()),
        }
    }

    pub(crate) fn leaf(&mut self, node: Node) {
        *self = Tree::Leaf(node);
    }

    /// まだ調べていなければ `new` にして、子を取り出す。
    fn open(&mut self, new: impl FnOnce() -> Tree) -> &mut Tree {
        if matches!(self, Tree::Unknown) {
            *self = new();
        }
        self
    }

    pub(crate) fn option(&mut self) -> &mut Tree {
        match self.open(|| Tree::Option(Box::new(Tree::Unknown))) {
            Tree::Option(t) => t,
            _ => unreachable!("同じ所の形が変わった"),
        }
    }

    pub(crate) fn newtype(&mut self) -> &mut Tree {
        match self.open(|| Tree::Newtype(Box::new(Tree::Unknown))) {
            Tree::Newtype(t) => t,
            _ => unreachable!("同じ所の形が変わった"),
        }
    }

    pub(crate) fn seq(&mut self) -> TraceItems<'_> {
        match self.open(|| Tree::Seq(Box::new(Tree::Unknown))) {
            Tree::Seq(t) => TraceItems(vec![&mut **t].into_iter()),
            _ => unreachable!("同じ所の形が変わった"),
        }
    }

    pub(crate) fn map(&mut self) -> TraceItems<'_> {
        match self.open(|| Tree::Map(Box::new((Tree::Unknown, Tree::Unknown)))) {
            Tree::Map(kv) => TraceItems(vec![&mut kv.0, &mut kv.1].into_iter()),
            _ => unreachable!("同じ所の形が変わった"),
        }
    }

    pub(crate) fn tuple(&mut self, len: usize) -> TraceItems<'_> {
        match self.open(|| Tree::Tuple((0..len).map(|_| Tree::Unknown).collect())) {
            Tree::Tuple(c) => TraceItems(c.iter_mut().collect::<Vec<_>>().into_iter()),
            _ => unreachable!("同じ所の形が変わった"),
        }
    }

    pub(crate) fn fields(&mut self, names: &'static [&'static str]) -> TraceItems<'_> {
        match self.open(|| Tree::Struct(names.iter().map(|n| (*n, Tree::Unknown)).collect())) {
            Tree::Struct(c) => {
                TraceItems(c.iter_mut().map(|(_, t)| t).collect::<Vec<_>>().into_iter())
            }
            _ => unreachable!("同じ所の形が変わった"),
        }
    }

    /// まだ調べ終えていない変種。なければ最初の変種を返す。
    pub(crate) fn variant(&mut self, names: &'static [&'static str]) -> TraceVariant<'_> {
        match self.open(|| Tree::Enum(names.iter().map(|n| (*n, Tree::Unknown)).collect())) {
            Tree::Enum(c) => {
                let i = c.iter().position(|(_, t)| !t.done()).unwrap_or(0);
                TraceVariant(i as u32, &mut c[i].1)
            }
            _ => unreachable!("同じ所の形が変わった"),
        }
    }
}

/// 調べる子を順に渡す。列と表は 1 件だけある形にする。
pub(crate) struct TraceItems<'a>(std::vec::IntoIter<&'a mut Tree>);

impl TraceItems<'_> {
    /// 型の側が子を残さず受け取ったかを確かめる。serde の `alias` を付けた型は、名前の並びに別名が混ざって
    /// 欄の数と合わなくなり、形を取り違える。
    pub(crate) fn finish(self) {
        assert_eq!(
            self.0.len(),
            0,
            "欄の数と名前の数が違う。serde の alias の代わりに snapshot::RENAMED に書く"
        );
    }
}

impl<'de> de::SeqAccess<'de> for &mut TraceItems<'_> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Error> {
        let next = self.0.next();
        next.map(|t| seed.deserialize(Reader::trace(t))).transpose()
    }
}

impl<'de> de::MapAccess<'de> for &mut TraceItems<'_> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Error> {
        de::SeqAccess::next_element_seed(self, seed)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
        let next = self.0.next().expect("表の値がない");
        seed.deserialize(Reader::trace(next))
    }
}

pub(crate) struct TraceVariant<'a>(u32, &'a mut Tree);

impl<'de, 'a> de::EnumAccess<'de> for TraceVariant<'a> {
    type Error = Error;
    type Variant = TraceVariant<'a>;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self), Error> {
        let index: de::value::U32Deserializer<Error> = self.0.into_deserializer();
        Ok((seed.deserialize(index)?, self))
    }
}

impl<'de> de::VariantAccess<'de> for TraceVariant<'_> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        self.1.leaf(Node::Unit);
        Ok(())
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        seed.deserialize(Reader::trace(self.1.newtype()))
    }

    fn tuple_variant<V: Visitor<'de>>(self, len: usize, v: V) -> Result<V::Value, Error> {
        v.visit_seq(&mut self.1.tuple(len))
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, Error> {
        let mut items = self.1.fields(fields);
        let value = v.visit_seq(&mut items)?;
        items.finish();
        Ok(value)
    }
}

#[derive(Default)]
struct Interner {
    nodes: Vec<Node>,
    ids: BTreeMap<Node, u32>,
}

impl Interner {
    fn add(&mut self, tree: &Tree) -> u32 {
        let node = match tree {
            Tree::Unknown => unreachable!("調べ終えていない"),
            Tree::Leaf(n) => n.clone(),
            Tree::Option(t) => Node::Option(self.add(t)),
            Tree::Seq(t) => Node::Seq(self.add(t)),
            Tree::Newtype(t) => Node::Newtype(self.add(t)),
            Tree::Map(kv) => Node::Map(self.add(&kv.0), self.add(&kv.1)),
            Tree::Tuple(c) => {
                let ids: Vec<u32> = c.iter().map(|t| self.add(t)).collect();
                match ids.first() {
                    Some(first) if ids.iter().all(|i| i == first) => {
                        Node::Array(ids.len() as u32, *first)
                    }
                    _ => Node::Tuple(ids),
                }
            }
            Tree::Struct(c) => Node::Struct(self.named(c)),
            Tree::Enum(c) => Node::Enum(self.named(c)),
        };
        if let Some(id) = self.ids.get(&node) {
            return *id;
        }
        let id = self.nodes.len() as u32;
        self.nodes.push(node.clone());
        self.ids.insert(node, id);
        id
    }

    fn named(&mut self, c: &[(&'static str, Tree)]) -> Vec<(String, u32)> {
        c.iter()
            .map(|(name, t)| ((*name).to_owned(), self.add(t)))
            .collect()
    }
}
