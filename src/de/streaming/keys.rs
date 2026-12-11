use crate::de::content::{Content, collect_map_content, collect_seq_content};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use core::marker::PhantomData;
use serde::de::{
    self, Deserialize, DeserializeSeed, Deserializer, EnumAccess, IgnoredAny, MapAccess, SeqAccess,
    Unexpected, Visitor,
};

/// `DeserializeSeed` for internally-tagged maps that matches the version tag key
/// without heap allocation, only buffering non-tag keys into [`Content`].
#[derive(Debug, Clone, Copy)]
pub struct InternalKey<'k>(pub &'k str);

impl<'k> InternalKey<'k> {
    /// Creates an [`InternalKey`] seed matching `tag_field`.
    #[must_use]
    pub const fn new(tag_field: &'k str) -> Self {
        Self(tag_field)
    }
}

/// Result of deserializing a map key with [`InternalKey`].
#[derive(Debug)]
pub enum InternalKeyResult<'de> {
    /// The key matched the configured tag field name.
    Tag,
    /// The key did not match the tag field name and was captured as [`Content`].
    Other(Content<'de>),
}

impl<'de> DeserializeSeed<'de> for InternalKey<'_> {
    type Value = InternalKeyResult<'de>;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(InternalKeyVisitor {
            tag: self.0,
            _marker: PhantomData,
        })
    }
}

struct InternalKeyVisitor<'k, 'de> {
    tag: &'k str,
    _marker: PhantomData<Content<'de>>,
}

impl<'de> Visitor<'de> for InternalKeyVisitor<'_, 'de> {
    type Value = InternalKeyResult<'de>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a map key")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
        Ok(InternalKeyResult::Other(Content::Bool(v)))
    }

    fn visit_i8<E>(self, v: i8) -> Result<Self::Value, E> {
        Ok(InternalKeyResult::Other(Content::I8(v)))
    }

    fn visit_i16<E>(self, v: i16) -> Result<Self::Value, E> {
        Ok(InternalKeyResult::Other(Content::I16(v)))
    }

    fn visit_i32<E>(self, v: i32) -> Result<Self::Value, E> {
        Ok(InternalKeyResult::Other(Content::I32(v)))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
        Ok(InternalKeyResult::Other(Content::I64(v)))
    }

    fn visit_i128<E>(self, v: i128) -> Result<Self::Value, E> {
        Ok(InternalKeyResult::Other(Content::I128(Box::new(v))))
    }

    fn visit_u8<E>(self, v: u8) -> Result<Self::Value, E> {
        Ok(InternalKeyResult::Other(Content::U8(v)))
    }

    fn visit_u16<E>(self, v: u16) -> Result<Self::Value, E> {
        Ok(InternalKeyResult::Other(Content::U16(v)))
    }

    fn visit_u32<E>(self, v: u32) -> Result<Self::Value, E> {
        Ok(InternalKeyResult::Other(Content::U32(v)))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
        Ok(InternalKeyResult::Other(Content::U64(v)))
    }

    fn visit_u128<E>(self, v: u128) -> Result<Self::Value, E> {
        Ok(InternalKeyResult::Other(Content::U128(Box::new(v))))
    }

    fn visit_f32<E>(self, v: f32) -> Result<Self::Value, E> {
        Ok(InternalKeyResult::Other(Content::F32(v)))
    }

    fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
        Ok(InternalKeyResult::Other(Content::F64(v)))
    }

    fn visit_char<E>(self, v: char) -> Result<Self::Value, E> {
        Ok(InternalKeyResult::Other(Content::Char(v)))
    }

    #[inline]
    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        if v == self.tag {
            Ok(InternalKeyResult::Tag)
        } else {
            Ok(InternalKeyResult::Other(Content::String(Box::from(v))))
        }
    }

    #[inline]
    fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
        if v == self.tag {
            Ok(InternalKeyResult::Tag)
        } else {
            Ok(InternalKeyResult::Other(Content::Str(v)))
        }
    }

    #[inline]
    fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
        if v == self.tag {
            Ok(InternalKeyResult::Tag)
        } else {
            Ok(InternalKeyResult::Other(Content::String(v.into_boxed_str())))
        }
    }

    fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        if v == self.tag.as_bytes() {
            Ok(InternalKeyResult::Tag)
        } else {
            Ok(InternalKeyResult::Other(Content::ByteBuf(Box::from(v))))
        }
    }

    fn visit_borrowed_bytes<E>(self, v: &'de [u8]) -> Result<Self::Value, E> {
        if v == self.tag.as_bytes() {
            Ok(InternalKeyResult::Tag)
        } else {
            Ok(InternalKeyResult::Other(Content::Bytes(v)))
        }
    }

    fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Self::Value, E> {
        if v.as_slice() == self.tag.as_bytes() {
            Ok(InternalKeyResult::Tag)
        } else {
            Ok(InternalKeyResult::Other(Content::ByteBuf(v.into_boxed_slice())))
        }
    }

    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(InternalKeyResult::Other(Content::None))
    }

    #[cold]
    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        Deserialize::deserialize(deserializer).map(|v| InternalKeyResult::Other(Content::Some(Box::new(v))))
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(InternalKeyResult::Other(Content::Unit))
    }

    #[cold]
    fn visit_newtype_struct<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        Deserialize::deserialize(deserializer)
            .map(|v| InternalKeyResult::Other(Content::Newtype(Box::new(v))))
    }

    #[cold]
    fn visit_seq<A>(self, seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        collect_seq_content(seq).map(InternalKeyResult::Other)
    }

    #[cold]
    fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        collect_map_content(map).map(InternalKeyResult::Other)
    }
}

/// `DeserializeSeed` for adjacently-tagged maps without untagged fallback.
///
/// Matches the tag and content field names without heap allocation and returns a
/// 1-byte [`AdjacentTagKeyResult`] (niche-optimized to 1 byte inside `Option`),
/// draining unrecognized nested container keys via [`IgnoredAny`].
#[derive(Debug, Clone, Copy)]
pub struct AdjacentTagKey<'k> {
    /// Expected version tag field name.
    pub tag: &'k str,
    /// Expected payload content field name.
    pub content: &'k str,
}

impl<'k> AdjacentTagKey<'k> {
    /// Creates an [`AdjacentTagKey`] seed matching `tag` and `content`.
    #[must_use]
    pub const fn new(tag: &'k str, content: &'k str) -> Self {
        Self { tag, content }
    }
}

/// 1-byte result of deserializing a map key with [`AdjacentTagKey`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdjacentTagKeyResult {
    /// The key matched the tag field name.
    Tag,
    /// The key matched the content field name.
    Content,
    /// The key matched neither field and was discarded.
    Ignored,
}

impl<'de> DeserializeSeed<'de> for AdjacentTagKey<'_> {
    type Value = AdjacentTagKeyResult;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(AdjacentTagKeyVisitor {
            tag: self.tag,
            content: self.content,
        })
    }
}

struct AdjacentTagKeyVisitor<'k> {
    tag: &'k str,
    content: &'k str,
}

impl<'de> Visitor<'de> for AdjacentTagKeyVisitor<'_> {
    type Value = AdjacentTagKeyResult;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a map key")
    }

    fn visit_bool<E>(self, _v: bool) -> Result<Self::Value, E> {
        Ok(AdjacentTagKeyResult::Ignored)
    }

    fn visit_i8<E>(self, _v: i8) -> Result<Self::Value, E> {
        Ok(AdjacentTagKeyResult::Ignored)
    }

    fn visit_i16<E>(self, _v: i16) -> Result<Self::Value, E> {
        Ok(AdjacentTagKeyResult::Ignored)
    }

    fn visit_i32<E>(self, _v: i32) -> Result<Self::Value, E> {
        Ok(AdjacentTagKeyResult::Ignored)
    }

    fn visit_i64<E>(self, _v: i64) -> Result<Self::Value, E> {
        Ok(AdjacentTagKeyResult::Ignored)
    }

    fn visit_i128<E>(self, _v: i128) -> Result<Self::Value, E> {
        Ok(AdjacentTagKeyResult::Ignored)
    }

    fn visit_u8<E>(self, _v: u8) -> Result<Self::Value, E> {
        Ok(AdjacentTagKeyResult::Ignored)
    }

    fn visit_u16<E>(self, _v: u16) -> Result<Self::Value, E> {
        Ok(AdjacentTagKeyResult::Ignored)
    }

    fn visit_u32<E>(self, _v: u32) -> Result<Self::Value, E> {
        Ok(AdjacentTagKeyResult::Ignored)
    }

    fn visit_u64<E>(self, _v: u64) -> Result<Self::Value, E> {
        Ok(AdjacentTagKeyResult::Ignored)
    }

    fn visit_u128<E>(self, _v: u128) -> Result<Self::Value, E> {
        Ok(AdjacentTagKeyResult::Ignored)
    }

    fn visit_f32<E>(self, _v: f32) -> Result<Self::Value, E> {
        Ok(AdjacentTagKeyResult::Ignored)
    }

    fn visit_f64<E>(self, _v: f64) -> Result<Self::Value, E> {
        Ok(AdjacentTagKeyResult::Ignored)
    }

    fn visit_char<E>(self, _v: char) -> Result<Self::Value, E> {
        Ok(AdjacentTagKeyResult::Ignored)
    }

    #[inline]
    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
        if v == self.tag {
            Ok(AdjacentTagKeyResult::Tag)
        } else if v == self.content {
            Ok(AdjacentTagKeyResult::Content)
        } else {
            Ok(AdjacentTagKeyResult::Ignored)
        }
    }

    #[inline]
    fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
        if v == self.tag {
            Ok(AdjacentTagKeyResult::Tag)
        } else if v == self.content {
            Ok(AdjacentTagKeyResult::Content)
        } else {
            Ok(AdjacentTagKeyResult::Ignored)
        }
    }

    #[inline]
    fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
        if v == self.tag {
            Ok(AdjacentTagKeyResult::Tag)
        } else if v == self.content {
            Ok(AdjacentTagKeyResult::Content)
        } else {
            Ok(AdjacentTagKeyResult::Ignored)
        }
    }

    fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E> {
        if v == self.tag.as_bytes() {
            Ok(AdjacentTagKeyResult::Tag)
        } else if v == self.content.as_bytes() {
            Ok(AdjacentTagKeyResult::Content)
        } else {
            Ok(AdjacentTagKeyResult::Ignored)
        }
    }

    fn visit_borrowed_bytes<E>(self, v: &'de [u8]) -> Result<Self::Value, E> {
        if v == self.tag.as_bytes() {
            Ok(AdjacentTagKeyResult::Tag)
        } else if v == self.content.as_bytes() {
            Ok(AdjacentTagKeyResult::Content)
        } else {
            Ok(AdjacentTagKeyResult::Ignored)
        }
    }

    fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Self::Value, E> {
        if v.as_slice() == self.tag.as_bytes() {
            Ok(AdjacentTagKeyResult::Tag)
        } else if v.as_slice() == self.content.as_bytes() {
            Ok(AdjacentTagKeyResult::Content)
        } else {
            Ok(AdjacentTagKeyResult::Ignored)
        }
    }

    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(AdjacentTagKeyResult::Ignored)
    }

    #[cold]
    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        let _ = IgnoredAny::deserialize(deserializer)?;
        Ok(AdjacentTagKeyResult::Ignored)
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(AdjacentTagKeyResult::Ignored)
    }

    #[cold]
    fn visit_newtype_struct<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        let _ = IgnoredAny::deserialize(deserializer)?;
        Ok(AdjacentTagKeyResult::Ignored)
    }

    #[cold]
    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(AdjacentTagKeyResult::Ignored)
    }

    #[cold]
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(AdjacentTagKeyResult::Ignored)
    }

    #[cold]
    fn visit_enum<A>(self, data: A) -> Result<Self::Value, A::Error>
    where
        A: EnumAccess<'de>,
    {
        let _ = Visitor::visit_enum(IgnoredAny, data)?;
        Ok(AdjacentTagKeyResult::Ignored)
    }
}

/// `DeserializeSeed` for adjacently-tagged maps with untagged (`_`) fallback.
///
/// Matches the tag and content field names without heap allocation, capturing
/// unrecognized keys into [`Content`] so an untagged fallback can replay them.
#[derive(Debug, Clone, Copy)]
pub struct AdjacentKey<'k> {
    /// Expected version tag field name.
    pub tag: &'k str,
    /// Expected payload content field name.
    pub content: &'k str,
}

impl<'k> AdjacentKey<'k> {
    /// Creates an [`AdjacentKey`] seed matching `tag` and `content`.
    #[must_use]
    pub const fn new(tag: &'k str, content: &'k str) -> Self {
        Self { tag, content }
    }
}

/// Result of deserializing a map key with [`AdjacentKey`].
#[derive(Debug)]
pub enum AdjacentKeyResult<'de> {
    /// The key matched the tag field name.
    Tag,
    /// The key matched the content field name.
    Content,
    /// The key matched neither field and was captured as [`Content`].
    Other(Content<'de>),
}

impl<'de> DeserializeSeed<'de> for AdjacentKey<'_> {
    type Value = AdjacentKeyResult<'de>;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(AdjacentKeyVisitor {
            tag: self.tag,
            content: self.content,
            _marker: PhantomData,
        })
    }
}

struct AdjacentKeyVisitor<'k, 'de> {
    tag: &'k str,
    content: &'k str,
    _marker: PhantomData<Content<'de>>,
}

impl<'de> Visitor<'de> for AdjacentKeyVisitor<'_, 'de> {
    type Value = AdjacentKeyResult<'de>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a map key")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
        Ok(AdjacentKeyResult::Other(Content::Bool(v)))
    }

    fn visit_i8<E>(self, v: i8) -> Result<Self::Value, E> {
        Ok(AdjacentKeyResult::Other(Content::I8(v)))
    }

    fn visit_i16<E>(self, v: i16) -> Result<Self::Value, E> {
        Ok(AdjacentKeyResult::Other(Content::I16(v)))
    }

    fn visit_i32<E>(self, v: i32) -> Result<Self::Value, E> {
        Ok(AdjacentKeyResult::Other(Content::I32(v)))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
        Ok(AdjacentKeyResult::Other(Content::I64(v)))
    }

    fn visit_i128<E>(self, v: i128) -> Result<Self::Value, E> {
        Ok(AdjacentKeyResult::Other(Content::I128(Box::new(v))))
    }

    fn visit_u8<E>(self, v: u8) -> Result<Self::Value, E> {
        Ok(AdjacentKeyResult::Other(Content::U8(v)))
    }

    fn visit_u16<E>(self, v: u16) -> Result<Self::Value, E> {
        Ok(AdjacentKeyResult::Other(Content::U16(v)))
    }

    fn visit_u32<E>(self, v: u32) -> Result<Self::Value, E> {
        Ok(AdjacentKeyResult::Other(Content::U32(v)))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
        Ok(AdjacentKeyResult::Other(Content::U64(v)))
    }

    fn visit_u128<E>(self, v: u128) -> Result<Self::Value, E> {
        Ok(AdjacentKeyResult::Other(Content::U128(Box::new(v))))
    }

    fn visit_f32<E>(self, v: f32) -> Result<Self::Value, E> {
        Ok(AdjacentKeyResult::Other(Content::F32(v)))
    }

    fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
        Ok(AdjacentKeyResult::Other(Content::F64(v)))
    }

    fn visit_char<E>(self, v: char) -> Result<Self::Value, E> {
        Ok(AdjacentKeyResult::Other(Content::Char(v)))
    }

    #[inline]
    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        if v == self.tag {
            Ok(AdjacentKeyResult::Tag)
        } else if v == self.content {
            Ok(AdjacentKeyResult::Content)
        } else {
            Ok(AdjacentKeyResult::Other(Content::String(Box::from(v))))
        }
    }

    #[inline]
    fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
        if v == self.tag {
            Ok(AdjacentKeyResult::Tag)
        } else if v == self.content {
            Ok(AdjacentKeyResult::Content)
        } else {
            Ok(AdjacentKeyResult::Other(Content::Str(v)))
        }
    }

    #[inline]
    fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
        if v == self.tag {
            Ok(AdjacentKeyResult::Tag)
        } else if v == self.content {
            Ok(AdjacentKeyResult::Content)
        } else {
            Ok(AdjacentKeyResult::Other(Content::String(v.into_boxed_str())))
        }
    }

    fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        if v == self.tag.as_bytes() {
            Ok(AdjacentKeyResult::Tag)
        } else if v == self.content.as_bytes() {
            Ok(AdjacentKeyResult::Content)
        } else {
            Ok(AdjacentKeyResult::Other(Content::ByteBuf(Box::from(v))))
        }
    }

    fn visit_borrowed_bytes<E>(self, v: &'de [u8]) -> Result<Self::Value, E> {
        if v == self.tag.as_bytes() {
            Ok(AdjacentKeyResult::Tag)
        } else if v == self.content.as_bytes() {
            Ok(AdjacentKeyResult::Content)
        } else {
            Ok(AdjacentKeyResult::Other(Content::Bytes(v)))
        }
    }

    fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Self::Value, E> {
        if v.as_slice() == self.tag.as_bytes() {
            Ok(AdjacentKeyResult::Tag)
        } else if v.as_slice() == self.content.as_bytes() {
            Ok(AdjacentKeyResult::Content)
        } else {
            Ok(AdjacentKeyResult::Other(Content::ByteBuf(v.into_boxed_slice())))
        }
    }

    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(AdjacentKeyResult::Other(Content::None))
    }

    #[cold]
    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        Deserialize::deserialize(deserializer).map(|v| AdjacentKeyResult::Other(Content::Some(Box::new(v))))
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(AdjacentKeyResult::Other(Content::Unit))
    }

    #[cold]
    fn visit_newtype_struct<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        Deserialize::deserialize(deserializer)
            .map(|v| AdjacentKeyResult::Other(Content::Newtype(Box::new(v))))
    }

    #[cold]
    fn visit_seq<A>(self, seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        collect_seq_content(seq).map(AdjacentKeyResult::Other)
    }

    #[cold]
    fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        collect_map_content(map).map(AdjacentKeyResult::Other)
    }

    #[cold]
    fn visit_enum<A>(self, _data: A) -> Result<Self::Value, A::Error>
    where
        A: EnumAccess<'de>,
    {
        Err(de::Error::invalid_type(Unexpected::Enum, &self))
    }
}

/// Dedicated single-key `DeserializeSeed` used by [`read_adjacent_content`] so
/// an empty-string key `""` in the input map never falsely matches a dummy tag.
pub(super) struct ContentKey<'k>(pub(super) &'k str);

impl<'de> DeserializeSeed<'de> for ContentKey<'_> {
    type Value = bool;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(ContentKeyVisitor(self.0))
    }
}

struct ContentKeyVisitor<'k>(&'k str);

impl<'de> Visitor<'de> for ContentKeyVisitor<'_> {
    type Value = bool;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a map key")
    }

    fn visit_bool<E>(self, _v: bool) -> Result<Self::Value, E> {
        Ok(false)
    }

    fn visit_i8<E>(self, _v: i8) -> Result<Self::Value, E> {
        Ok(false)
    }

    fn visit_i16<E>(self, _v: i16) -> Result<Self::Value, E> {
        Ok(false)
    }

    fn visit_i32<E>(self, _v: i32) -> Result<Self::Value, E> {
        Ok(false)
    }

    fn visit_i64<E>(self, _v: i64) -> Result<Self::Value, E> {
        Ok(false)
    }

    fn visit_i128<E>(self, _v: i128) -> Result<Self::Value, E> {
        Ok(false)
    }

    fn visit_u8<E>(self, _v: u8) -> Result<Self::Value, E> {
        Ok(false)
    }

    fn visit_u16<E>(self, _v: u16) -> Result<Self::Value, E> {
        Ok(false)
    }

    fn visit_u32<E>(self, _v: u32) -> Result<Self::Value, E> {
        Ok(false)
    }

    fn visit_u64<E>(self, _v: u64) -> Result<Self::Value, E> {
        Ok(false)
    }

    fn visit_u128<E>(self, _v: u128) -> Result<Self::Value, E> {
        Ok(false)
    }

    fn visit_f32<E>(self, _v: f32) -> Result<Self::Value, E> {
        Ok(false)
    }

    fn visit_f64<E>(self, _v: f64) -> Result<Self::Value, E> {
        Ok(false)
    }

    fn visit_char<E>(self, _v: char) -> Result<Self::Value, E> {
        Ok(false)
    }

    #[inline]
    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
        Ok(v == self.0)
    }

    #[inline]
    fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
        Ok(v == self.0)
    }

    #[inline]
    fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
        Ok(v == self.0)
    }

    fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E> {
        Ok(v == self.0.as_bytes())
    }

    fn visit_borrowed_bytes<E>(self, v: &'de [u8]) -> Result<Self::Value, E> {
        Ok(v == self.0.as_bytes())
    }

    fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Self::Value, E> {
        Ok(v.as_slice() == self.0.as_bytes())
    }

    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(false)
    }

    #[cold]
    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        let _ = IgnoredAny::deserialize(deserializer)?;
        Ok(false)
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(false)
    }

    #[cold]
    fn visit_newtype_struct<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        let _ = IgnoredAny::deserialize(deserializer)?;
        Ok(false)
    }

    #[cold]
    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(false)
    }

    #[cold]
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(false)
    }

    #[cold]
    fn visit_enum<A>(self, data: A) -> Result<Self::Value, A::Error>
    where
        A: EnumAccess<'de>,
    {
        let _ = Visitor::visit_enum(IgnoredAny, data)?;
        Ok(false)
    }
}
