use super::adjacent::OptionForwardingDeserializer;
use crate::de::content::{Content, ContentRefDeserializer, collect_seq_content};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use serde::de::{self, Deserialize, Deserializer, EnumAccess, MapAccess, SeqAccess, Visitor};

/// Dispatch target for [`UntaggedSingleVisitor`], used when a model has a single
/// unconditional unversioned (`_`) fallback variant.
pub trait UntaggedSingleDispatch<'de>: Sized {
    /// Final domain output type produced upon successful deserialization.
    type Value;

    /// Formats a human-readable description of the expected input value.
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result;

    /// Streams map entries directly into the matched or fallback deserialization path.
    fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>;

    /// Dispatches a non-map `Deserializer` directly into the unversioned target type.
    fn dispatch_de<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>;
}

/// [`Visitor`] adapter delegating map visits to `H::visit_map` and non-map
/// values directly to `H::dispatch_de` without buffering sequences or enums.
pub struct UntaggedSingleVisitor<H>(pub H);

#[inline(never)]
fn dispatch_single_content<'de, H, E>(handler: H, content: &Content<'de>) -> Result<H::Value, E>
where
    H: UntaggedSingleDispatch<'de>,
    E: de::Error,
{
    handler
        .dispatch_de(ContentRefDeserializer::<de::value::Error>::new(content))
        .map_err(de::Error::custom)
}

impl<'de, H> Visitor<'de> for UntaggedSingleVisitor<H>
where
    H: UntaggedSingleDispatch<'de>,
{
    type Value = H::Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.expecting(formatter)
    }

    fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::Bool(v))
    }

    fn visit_i8<E>(self, v: i8) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::I8(v))
    }

    fn visit_i16<E>(self, v: i16) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::I16(v))
    }

    fn visit_i32<E>(self, v: i32) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::I32(v))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::I64(v))
    }

    fn visit_i128<E>(self, v: i128) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::I128(Box::new(v)))
    }

    fn visit_u8<E>(self, v: u8) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::U8(v))
    }

    fn visit_u16<E>(self, v: u16) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::U16(v))
    }

    fn visit_u32<E>(self, v: u32) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::U32(v))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::U64(v))
    }

    fn visit_u128<E>(self, v: u128) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::U128(Box::new(v)))
    }

    fn visit_f32<E>(self, v: f32) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::F32(v))
    }

    fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::F64(v))
    }

    fn visit_char<E>(self, v: char) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::Char(v))
    }

    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::String(Box::from(v)))
    }

    fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::Str(v))
    }

    fn visit_string<E>(self, v: String) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::String(v.into_boxed_str()))
    }

    fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::ByteBuf(Box::from(v)))
    }

    fn visit_borrowed_bytes<E>(self, v: &'de [u8]) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::Bytes(v))
    }

    fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::ByteBuf(v.into_boxed_slice()))
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::Unit)
    }

    fn visit_none<E>(self) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_single_content::<H, E>(self.0, &Content::None)
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        let inner = Content::deserialize(deserializer)?;
        dispatch_single_content::<H, D::Error>(self.0, &Content::Some(Box::new(inner)))
    }

    fn visit_newtype_struct<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(self)
    }

    fn visit_seq<A>(self, seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        self.0.dispatch_de(OptionForwardingDeserializer::new(
            serde::de::value::SeqAccessDeserializer::new(seq),
        ))
    }

    fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        self.0.visit_map(map)
    }

    fn visit_enum<A>(self, data: A) -> Result<Self::Value, A::Error>
    where
        A: EnumAccess<'de>,
    {
        self.0.dispatch_de(OptionForwardingDeserializer::new(
            serde::de::value::EnumAccessDeserializer::new(data),
        ))
    }
}

/// Dispatch target for [`UntaggedMultiVisitor`], used when a model has multiple
/// or cfg-gated unversioned (`_`) fallback variants requiring [`Content`] replay.
///
/// Non-generic over the deserializer error type so multi-arm untagged replay is
/// monomorphized once per model rather than once per `(model × format)`.
pub trait UntaggedMultiDispatch<'de>: Sized {
    /// Final domain output type produced upon successful deserialization.
    type Value;

    /// Formats a human-readable description of the expected input value.
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result;

    /// Streams map entries directly into the matched or buffered fallback path.
    fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>;

    /// Replays a buffered non-map [`Content`] value across unversioned fallback variants.
    fn dispatch_content(self, content: Content<'de>) -> Result<Self::Value, de::value::Error>;
}

/// [`Visitor`] adapter delegating map visits to `H::visit_map` and non-map
/// values into [`Content`] passed to `H::dispatch_content` for multi-arm retry.
pub struct UntaggedMultiVisitor<H>(pub H);

#[inline(never)]
fn dispatch_multi_content<'de, H, E>(handler: H, content: Content<'de>) -> Result<H::Value, E>
where
    H: UntaggedMultiDispatch<'de>,
    E: de::Error,
{
    handler.dispatch_content(content).map_err(de::Error::custom)
}

impl<'de, H> Visitor<'de> for UntaggedMultiVisitor<H>
where
    H: UntaggedMultiDispatch<'de>,
{
    type Value = H::Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.expecting(formatter)
    }

    fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::Bool(v))
    }

    fn visit_i8<E>(self, v: i8) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::I8(v))
    }

    fn visit_i16<E>(self, v: i16) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::I16(v))
    }

    fn visit_i32<E>(self, v: i32) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::I32(v))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::I64(v))
    }

    fn visit_i128<E>(self, v: i128) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::I128(Box::new(v)))
    }

    fn visit_u8<E>(self, v: u8) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::U8(v))
    }

    fn visit_u16<E>(self, v: u16) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::U16(v))
    }

    fn visit_u32<E>(self, v: u32) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::U32(v))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::U64(v))
    }

    fn visit_u128<E>(self, v: u128) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::U128(Box::new(v)))
    }

    fn visit_f32<E>(self, v: f32) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::F32(v))
    }

    fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::F64(v))
    }

    fn visit_char<E>(self, v: char) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::Char(v))
    }

    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::String(Box::from(v)))
    }

    fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::Str(v))
    }

    fn visit_string<E>(self, v: String) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::String(v.into_boxed_str()))
    }

    fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::ByteBuf(Box::from(v)))
    }

    fn visit_borrowed_bytes<E>(self, v: &'de [u8]) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::Bytes(v))
    }

    fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::ByteBuf(v.into_boxed_slice()))
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::Unit)
    }

    fn visit_none<E>(self) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        dispatch_multi_content::<H, E>(self.0, Content::None)
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        let inner = Content::deserialize(deserializer)?;
        dispatch_multi_content::<H, D::Error>(self.0, Content::Some(Box::new(inner)))
    }

    fn visit_newtype_struct<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(self)
    }

    fn visit_seq<A>(self, seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let content = collect_seq_content(seq)?;
        dispatch_multi_content::<H, A::Error>(self.0, content)
    }

    fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        self.0.visit_map(map)
    }
}
