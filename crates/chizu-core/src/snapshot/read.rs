//! 街の状態のバイト列を、添えてある形に沿って読む。
//!
//! 書いたときの形がいまの型の形と同じなら、欄を並びの順に読む。違えば、欄と変種を名前で突き合わせる。
//! 名前で読むときは、型にない欄を読み飛ばし、バイト列にない欄は `#[serde(default)]` の値になる。
//! 同じ [`Reader`] で型の形も調べる（[`super::shape`]）。読む型ごとのコードを 1 通りにして、WASM を太らせない
//! ためである。

use core::fmt;

use serde::de::{self, DeserializeSeed, IntoDeserializer, Visitor};

use super::RENAMED;
use super::shape::{Node, Shape, Tree};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Error(pub(crate) String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl de::Error for Error {
    fn custom<T: fmt::Display>(msg: T) -> Error {
        Error(msg.to_string())
    }
}

/// 読む所。
pub(crate) struct Input<'a, 'de> {
    pub(crate) bytes: &'de [u8],
    pub(crate) shape: &'a Shape,
    /// 欄と変種を名前で突き合わせる。
    pub(crate) by_name: bool,
}

impl Input<'_, '_> {
    fn byte(&mut self) -> Result<u8, Error> {
        let (first, rest) = self
            .bytes
            .split_first()
            .ok_or_else(|| Error("途中で切れている".to_owned()))?;
        self.bytes = rest;
        Ok(*first)
    }

    fn varint(&mut self) -> Result<u64, Error> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            if shift == 63 && b > 1 {
                break;
            }
            value |= u64::from(b & 0x7f) << shift;
            if b < 0x80 {
                return Ok(value);
            }
        }
        Err(Error("整数が長すぎる".to_owned()))
    }

    fn flag(&mut self) -> Result<bool, Error> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            b => Err(Error(format!("0 か 1 のはずの所が {b}"))),
        }
    }

    /// 列か表の件数。どの要素も 1 バイト以上なので、残りより多ければ壊れている。
    fn count(&mut self) -> Result<usize, Error> {
        let n = self.varint()?;
        usize::try_from(n)
            .ok()
            .filter(|n| *n <= self.bytes.len())
            .ok_or_else(|| Error(format!("件数 {n} が残りの長さを超える")))
    }

    fn skip(&mut self, node: u32) -> Result<(), Error> {
        let shape = self.shape;
        // 中身のない節の下を回らない。ほかの節は 1 バイト以上使うので、読み飛ばす回数は残りの長さで決まる。
        if shape.is_empty(node) {
            return Ok(());
        }
        match shape.node(node) {
            Node::Unit => {}
            Node::Bool | Node::U8 | Node::I8 => {
                self.byte()?;
            }
            Node::Unsigned | Node::Signed => {
                self.varint()?;
            }
            Node::Option(t) => {
                if self.flag()? {
                    self.skip(*t)?;
                }
            }
            Node::Seq(t) => {
                for _ in 0..self.count()? {
                    self.skip(*t)?;
                }
            }
            Node::Map(k, v) => {
                for _ in 0..self.count()? {
                    self.skip(*k)?;
                    self.skip(*v)?;
                }
            }
            Node::Array(n, t) => {
                for _ in 0..*n {
                    self.skip(*t)?;
                }
            }
            Node::Tuple(c) => {
                for t in c {
                    self.skip(*t)?;
                }
            }
            Node::Newtype(t) => self.skip(*t)?,
            Node::Struct(c) => {
                for (_, t) in c {
                    self.skip(*t)?;
                }
            }
            Node::Enum(c) => {
                let (_, _, t) = self.variant(c)?;
                self.skip(t)?;
            }
        }
        Ok(())
    }

    fn variant<'s>(&mut self, c: &'s [(String, u32)]) -> Result<(u32, &'s str, u32), Error> {
        let i = self.varint()?;
        let (name, t) = usize::try_from(i)
            .ok()
            .and_then(|i| c.get(i))
            .ok_or_else(|| Error(format!("変種の番号 {i} がない")))?;
        Ok((i as u32, name, *t))
    }
}

/// `owner` の欄か変種の、いまの名前。
pub(super) fn current_name<'s>(owner: &str, name: &'s str) -> &'s str {
    RENAMED
        .iter()
        .find(|(o, old, _)| *o == owner && *old == name)
        .map_or(name, |(_, _, new)| new)
}

pub(crate) enum Reader<'a, 'b, 'de> {
    /// 型の形を調べる。値には 0 や空を渡す。
    Trace(&'a mut Tree),
    Read(&'a mut Input<'b, 'de>, u32),
}

impl<'a> Reader<'a, '_, '_> {
    pub(crate) fn trace(tree: &'a mut Tree) -> Self {
        Reader::Trace(tree)
    }
}

/// 数を読む。調べるときは 0 を渡し、読むときは形に沿って読む。
macro_rules! number {
    ($($method:ident $node:ident $visit:ident;)*) => {$(
        fn $method<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
            match self {
                Reader::Trace(t) => {
                    t.leaf(Node::$node);
                    v.$visit(Default::default())
                }
                Reader::Read(..) => self.deserialize_any(v),
            }
        }
    )*};
}

/// 使っていない型。
macro_rules! unsupported {
    ($($method:ident)*) => {$(
        fn $method<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
            Err(Error(concat!(stringify!($method), " には対応していない").to_owned()))
        }
    )*};
}

impl<'de> de::Deserializer<'de> for Reader<'_, '_, 'de> {
    type Error = Error;

    /// 名前で突き合わせているあいだだけ真になる。前の版の形も受ける `deserialize_with` は、これで見分ける。
    fn is_human_readable(&self) -> bool {
        matches!(self, Reader::Read(input, _) if input.by_name)
    }

    fn deserialize_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        let Reader::Read(input, at) = self else {
            return Err(Error("型の決まらない欄の形は調べられない".to_owned()));
        };
        let shape = input.shape;
        match shape.node(at) {
            Node::Unit => v.visit_unit(),
            Node::Bool => v.visit_bool(input.flag()?),
            Node::U8 => v.visit_u8(input.byte()?),
            Node::I8 => v.visit_i8(input.byte()?.cast_signed()),
            Node::Unsigned => v.visit_u64(input.varint()?),
            Node::Signed => {
                let n = input.varint()?;
                v.visit_i64((n >> 1).cast_signed() ^ -(n & 1).cast_signed())
            }
            Node::Option(t) => {
                if input.flag()? {
                    v.visit_some(Reader::Read(input, *t))
                } else {
                    v.visit_none()
                }
            }
            Node::Seq(t) => {
                let left = input.count()?;
                let mut items = Items::Same(input, *t, left);
                let value = v.visit_seq(&mut items)?;
                items.skip_rest()?;
                Ok(value)
            }
            Node::Array(n, t) => {
                let mut items = Items::Same(input, *t, *n as usize);
                let value = v.visit_seq(&mut items)?;
                items.skip_rest()?;
                Ok(value)
            }
            Node::Tuple(c) => {
                let mut items = Items::Each(input, c.iter());
                let value = v.visit_seq(&mut items)?;
                items.skip_rest()?;
                Ok(value)
            }
            Node::Map(k, value) => {
                let left = input.count()?;
                v.visit_map(Pairs {
                    input,
                    key: *k,
                    value: *value,
                    left,
                })
            }
            Node::Newtype(t) => Reader::Read(input, *t).deserialize_any(v),
            Node::Struct(c) => read_struct(input, c, "", v),
            Node::Enum(c) => read_enum(input, c, "", v),
        }
    }

    number! {
        deserialize_bool Bool visit_bool;
        deserialize_u8 U8 visit_u8;
        deserialize_u16 Unsigned visit_u16;
        deserialize_u32 Unsigned visit_u32;
        deserialize_u64 Unsigned visit_u64;
        deserialize_i8 I8 visit_i8;
        deserialize_i16 Signed visit_i16;
        deserialize_i32 Signed visit_i32;
        deserialize_i64 Signed visit_i64;
    }

    unsupported! {
        deserialize_f32 deserialize_f64 deserialize_char deserialize_str deserialize_string
        deserialize_bytes deserialize_byte_buf
    }

    /// 前は必ずあった値が `Option` になったときも、`Some` として読む。
    fn deserialize_option<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        match self {
            Reader::Trace(t) => v.visit_some(Reader::trace(t.option())),
            Reader::Read(input, at) => match input.shape.node(at) {
                Node::Option(_) => Reader::Read(input, at).deserialize_any(v),
                _ => v.visit_some(Reader::Read(input, at)),
            },
        }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        match self {
            Reader::Trace(t) => {
                t.leaf(Node::Unit);
                v.visit_unit()
            }
            Reader::Read(..) => self.deserialize_any(v),
        }
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        v: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_unit(v)
    }

    /// 包みの有無が前と違っても、中身の型が同じなら読む。
    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        v: V,
    ) -> Result<V::Value, Error> {
        match self {
            Reader::Trace(t) => v.visit_newtype_struct(Reader::trace(t.newtype())),
            Reader::Read(input, at) => {
                let inner = match input.shape.node(at) {
                    Node::Newtype(t) => *t,
                    _ => at,
                };
                v.visit_newtype_struct(Reader::Read(input, inner))
            }
        }
    }

    fn deserialize_seq<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        match self {
            Reader::Trace(t) => v.visit_seq(&mut t.seq()),
            Reader::Read(..) => self.deserialize_any(v),
        }
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, len: usize, v: V) -> Result<V::Value, Error> {
        match self {
            Reader::Trace(t) => v.visit_seq(&mut t.tuple(len)),
            Reader::Read(..) => self.deserialize_any(v),
        }
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        len: usize,
        v: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_tuple(len, v)
    }

    fn deserialize_map<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        match self {
            Reader::Trace(t) => v.visit_map(&mut t.map()),
            Reader::Read(..) => self.deserialize_any(v),
        }
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, Error> {
        match self {
            Reader::Trace(t) => {
                let mut items = t.fields(fields);
                let value = v.visit_seq(&mut items)?;
                items.finish();
                Ok(value)
            }
            Reader::Read(input, at) => match input.shape.node(at) {
                Node::Struct(c) => read_struct(input, c, name, v),
                _ => Reader::Read(input, at).deserialize_any(v),
            },
        }
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, Error> {
        match self {
            Reader::Trace(t) => v.visit_enum(t.variant(variants)),
            Reader::Read(input, at) => match input.shape.node(at) {
                Node::Enum(c) => read_enum(input, c, name, v),
                _ => Reader::Read(input, at).deserialize_any(v),
            },
        }
    }

    fn deserialize_identifier<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
        Err(Error("名前を読む所ではない".to_owned()))
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        if let Reader::Read(input, at) = self {
            input.skip(at)?;
        }
        v.visit_unit()
    }
}

fn read_struct<'de, V: Visitor<'de>>(
    input: &mut Input<'_, 'de>,
    fields: &[(String, u32)],
    owner: &'static str,
    v: V,
) -> Result<V::Value, Error> {
    if input.by_name {
        return v.visit_map(Fields {
            input,
            owner,
            left: fields.iter(),
            value: 0,
        });
    }
    let mut items = Items::Fields(input, fields.iter());
    v.visit_seq(&mut items)
}

fn read_enum<'de, V: Visitor<'de>>(
    input: &mut Input<'_, 'de>,
    variants: &[(String, u32)],
    owner: &'static str,
    v: V,
) -> Result<V::Value, Error> {
    let (index, name, body) = input.variant(variants)?;
    v.visit_enum(Variant {
        input,
        index,
        name,
        owner,
        body,
    })
}

/// 並びの順に読む要素。
enum Items<'a, 'b, 's, 'de> {
    /// 同じ型の要素が、残りの数だけある。
    Same(&'a mut Input<'b, 'de>, u32, usize),
    Each(&'a mut Input<'b, 'de>, std::slice::Iter<'s, u32>),
    Fields(&'a mut Input<'b, 'de>, std::slice::Iter<'s, (String, u32)>),
}

impl<'b, 'de> Items<'_, 'b, '_, 'de> {
    fn next(&mut self) -> Option<(&mut Input<'b, 'de>, u32)> {
        match self {
            Items::Same(input, t, left) => {
                *left = left.checked_sub(1)?;
                Some((input, *t))
            }
            Items::Each(input, c) => c.next().map(|t| (&mut **input, *t)),
            Items::Fields(input, c) => c.next().map(|(_, t)| (&mut **input, *t)),
        }
    }

    /// いまの型の配列が前より短いとき、余りを読み飛ばす。
    fn skip_rest(&mut self) -> Result<(), Error> {
        while let Some((input, t)) = self.next() {
            input.skip(t)?;
        }
        Ok(())
    }
}

impl<'de> de::SeqAccess<'de> for &mut Items<'_, '_, '_, 'de> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Error> {
        self.next()
            .map(|(input, t)| seed.deserialize(Reader::Read(input, t)))
            .transpose()
    }

    fn size_hint(&self) -> Option<usize> {
        match self {
            Items::Same(_, _, left) => Some(*left),
            Items::Each(_, c) => Some(c.len()),
            Items::Fields(_, c) => Some(c.len()),
        }
    }
}

struct Pairs<'a, 'b, 'de> {
    input: &'a mut Input<'b, 'de>,
    key: u32,
    value: u32,
    left: usize,
}

impl<'de> de::MapAccess<'de> for Pairs<'_, '_, 'de> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Error> {
        let Some(left) = self.left.checked_sub(1) else {
            return Ok(None);
        };
        self.left = left;
        seed.deserialize(Reader::Read(self.input, self.key))
            .map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
        seed.deserialize(Reader::Read(self.input, self.value))
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.left)
    }
}

/// 名前で突き合わせる欄。
struct Fields<'a, 'b, 's, 'de> {
    input: &'a mut Input<'b, 'de>,
    owner: &'static str,
    left: std::slice::Iter<'s, (String, u32)>,
    value: u32,
}

impl<'de> de::MapAccess<'de> for Fields<'_, '_, '_, 'de> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Error> {
        let Some((name, t)) = self.left.next() else {
            return Ok(None);
        };
        self.value = *t;
        let name: de::value::StrDeserializer<Error> =
            current_name(self.owner, name).into_deserializer();
        seed.deserialize(name).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
        seed.deserialize(Reader::Read(self.input, self.value))
    }
}

struct Variant<'a, 'b, 's, 'de> {
    input: &'a mut Input<'b, 'de>,
    index: u32,
    name: &'s str,
    owner: &'static str,
    body: u32,
}

impl<'de> de::EnumAccess<'de> for Variant<'_, '_, '_, 'de> {
    type Error = Error;
    type Variant = Self;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self), Error> {
        let tag = if self.input.by_name {
            let name: de::value::StrDeserializer<Error> =
                current_name(self.owner, self.name).into_deserializer();
            seed.deserialize(name)?
        } else {
            let index: de::value::U32Deserializer<Error> = self.index.into_deserializer();
            seed.deserialize(index)?
        };
        Ok((tag, self))
    }
}

impl<'de> de::VariantAccess<'de> for Variant<'_, '_, '_, 'de> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        self.input.skip(self.body)
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        match self.input.shape.node(self.body) {
            Node::Newtype(t) => seed.deserialize(Reader::Read(self.input, *t)),
            _ => Err(Error(format!("変種 {} の中身の形が違う", self.name))),
        }
    }

    fn tuple_variant<V: Visitor<'de>>(self, _: usize, v: V) -> Result<V::Value, Error> {
        de::Deserializer::deserialize_any(Reader::Read(self.input, self.body), v)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, Error> {
        de::Deserializer::deserialize_any(Reader::Read(self.input, self.body), v)
    }
}
