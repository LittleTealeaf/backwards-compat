use super::adjacent::drain_map;
use super::keys::{AdjacentKey, AdjacentKeyResult, InternalKey, InternalKeyResult};
use super::map_de::RemainingMapDeserializer;
use crate::de::content::{Content, ContentDeserializer};
use crate::de::tag::{IntTagOrContent, StrTag, StrTagOrContent};
use alloc::vec::Vec;
use core::fmt;
use core::marker::PhantomData;
use serde::de::{self, Deserialize, Deserializer, IgnoredAny, MapAccess, Unexpected, Visitor};

/// Strategy trait abstracting integer (`u64`) vs string (`&str`) version tags
/// for shared map-scanning helpers.
pub trait TagMode<'de> {
    /// Borrowed tag argument passed to dispatch functions (`u64` or `&str`).
    type TagArg<'a>: Copy;
    /// Deserialized tag value (`u64` or [`StrTag`]).
    type OwnedTag: Deserialize<'de>;
    /// Tag-or-content value used when untagged fallback is enabled.
    type TagOrContent: Deserialize<'de>;

    /// Borrows a [`Self::TagArg`] from an owned tag.
    fn as_arg(tag: &Self::OwnedTag) -> Self::TagArg<'_>;

    /// Extracts a valid tag or falls back to buffered [`Content`] on type mismatch.
    fn into_tag_or_other(val: Self::TagOrContent) -> Result<Self::OwnedTag, Content<'de>>;
}

/// [`TagMode`] for native integer (`u64`) version tags.
pub struct IntTagMode;

impl<'de> TagMode<'de> for IntTagMode {
    type TagArg<'a> = u64;
    type OwnedTag = u64;
    type TagOrContent = IntTagOrContent<'de>;

    #[inline]
    fn as_arg(tag: &Self::OwnedTag) -> Self::TagArg<'_> {
        *tag
    }

    #[inline]
    fn into_tag_or_other(val: Self::TagOrContent) -> Result<Self::OwnedTag, Content<'de>> {
        match val {
            IntTagOrContent::Tag(t) => Ok(t),
            IntTagOrContent::Other(c) => Err(c),
        }
    }
}

/// [`TagMode`] for native string (`&str`) version tags.
pub struct StrTagMode;

impl<'de> TagMode<'de> for StrTagMode {
    type TagArg<'a> = &'a str;
    type OwnedTag = StrTag<'de>;
    type TagOrContent = StrTagOrContent<'de>;

    #[inline]
    fn as_arg(tag: &Self::OwnedTag) -> Self::TagArg<'_> {
        tag.as_str()
    }

    #[inline]
    fn into_tag_or_other(val: Self::TagOrContent) -> Result<Self::OwnedTag, Content<'de>> {
        match val {
            StrTagOrContent::Tag(t) => Ok(t),
            StrTagOrContent::Other(c) => Err(c),
        }
    }
}

/// Dispatch target for tagged deserialization from a `Deserializer`.
pub trait InternalMapDispatch<'de, TM: TagMode<'de>> {
    /// Final domain (or [`crate::Migrated`]) output type.
    type Value;

    /// Dispatches deserialization for a matched version `tag`.
    fn dispatch_tagged<D>(tag: TM::TagArg<'_>, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>;

    /// Validates `tag` before buffering remaining entries on the out-of-order prefix path.
    fn check_tag<E: de::Error>(tag: TM::TagArg<'_>) -> Result<(), E>;
}

/// Dispatch target for adjacently-tagged streaming deserialization when the tag
/// appears before the content field in a map.
pub trait AdjacentMapDispatch<'de, TM: TagMode<'de>>: InternalMapDispatch<'de, TM> {
    /// Streams the remaining map entries directly into the versioned content type.
    fn dispatch_adjacent_streaming<A>(tag: TM::TagArg<'_>, map: &mut A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>;
}

type MapEntry<'de> = (Content<'de>, Content<'de>);

enum InternalScanResult<'de, Tag> {
    Tagged(Tag, Vec<MapEntry<'de>>),
    Untagged(alloc::boxed::Box<[MapEntry<'de>]>),
}

enum AdjacentScanResult<'de, Tag> {
    TaggedStreaming(Tag),
    TaggedBuffered(Tag, Content<'de>),
    Untagged(alloc::boxed::Box<[MapEntry<'de>]>),
}

/// Non-`H`-generic scanner for internally-tagged maps (without untagged fallback).
/// Monomorphized once per `(TM, A)` instead of once per `(TM, H, A)`.
fn scan_internal_map<'de, TM, A>(
    map: &mut A,
    tag_field: &'static str,
) -> Result<(TM::OwnedTag, Vec<MapEntry<'de>>), A::Error>
where
    TM: TagMode<'de>,
    A: MapAccess<'de>,
{
    let mut prefix: Vec<(Content<'de>, Content<'de>)> = Vec::new();
    while let Some(key) = map.next_key_seed(InternalKey::new(tag_field))? {
        match key {
            InternalKeyResult::Tag => {
                let tag = map.next_value::<TM::OwnedTag>()?;
                return Ok((tag, prefix));
            }
            InternalKeyResult::Other(k) => {
                let v = map.next_value::<Content<'de>>()?;
                prefix.push((k, v));
            }
        }
    }
    Err(de::Error::missing_field(tag_field))
}

/// Non-`H`-generic scanner for internally-tagged maps with untagged fallback.
fn scan_internal_map_untagged<'de, TM, A>(
    map: &mut A,
    tag_field: &'static str,
) -> Result<InternalScanResult<'de, TM::OwnedTag>, A::Error>
where
    TM: TagMode<'de>,
    A: MapAccess<'de>,
{
    let mut prefix: Vec<(Content<'de>, Content<'de>)> = Vec::new();
    while let Some(key) = map.next_key_seed(InternalKey::new(tag_field))? {
        match key {
            InternalKeyResult::Tag => match TM::into_tag_or_other(map.next_value::<TM::TagOrContent>()?) {
                Ok(tag) => return Ok(InternalScanResult::Tagged(tag, prefix)),
                Err(other) => {
                    prefix.push((Content::Str(tag_field), other));
                }
            },
            InternalKeyResult::Other(k) => {
                let v = map.next_value::<Content<'de>>()?;
                prefix.push((k, v));
            }
        }
    }
    Ok(InternalScanResult::Untagged(prefix.into_boxed_slice()))
}

/// Non-`H`-generic scanner for adjacently-tagged maps (without untagged fallback).
fn scan_adjacent_map<'de, TM, A>(
    map: &mut A,
    tag_field: &'static str,
    content_field: &'static str,
) -> Result<(TM::OwnedTag, Option<Content<'de>>), A::Error>
where
    TM: TagMode<'de>,
    A: MapAccess<'de>,
{
    let mut buffered_content: Option<Content<'de>> = None;
    while let Some(key) = map.next_key_seed(AdjacentKey::new(tag_field, content_field, false))? {
        match key {
            AdjacentKeyResult::Tag => {
                let tag = map.next_value::<TM::OwnedTag>()?;
                return Ok((tag, buffered_content));
            }
            AdjacentKeyResult::Content => {
                if buffered_content.is_some() {
                    return Err(de::Error::duplicate_field(content_field));
                }
                buffered_content = Some(map.next_value::<Content<'de>>()?);
            }
            AdjacentKeyResult::Ignored | AdjacentKeyResult::Other(_) => {
                let _ = map.next_value::<IgnoredAny>()?;
            }
        }
    }
    Err(de::Error::missing_field(tag_field))
}

/// Non-`H`-generic scanner for adjacently-tagged maps with untagged fallback.
fn scan_adjacent_map_untagged<'de, TM, A>(
    map: &mut A,
    tag_field: &'static str,
    content_field: &'static str,
) -> Result<AdjacentScanResult<'de, TM::OwnedTag>, A::Error>
where
    TM: TagMode<'de>,
    A: MapAccess<'de>,
{
    let mut prefix: Vec<(Content<'de>, Content<'de>)> = Vec::new();
    let mut buffered_content_idx: Option<usize> = None;

    while let Some(key) = map.next_key_seed(AdjacentKey::new(tag_field, content_field, true))? {
        match key {
            AdjacentKeyResult::Tag => match TM::into_tag_or_other(map.next_value::<TM::TagOrContent>()?) {
                Ok(tag) => {
                    if let Some(idx) = buffered_content_idx {
                        let (_, content) = prefix.swap_remove(idx);
                        return Ok(AdjacentScanResult::TaggedBuffered(tag, content));
                    }
                    return Ok(AdjacentScanResult::TaggedStreaming(tag));
                }
                Err(other) => {
                    prefix.push((Content::Str(tag_field), other));
                }
            },
            AdjacentKeyResult::Content => {
                let v = map.next_value::<Content<'de>>()?;
                if buffered_content_idx.is_none() {
                    buffered_content_idx = Some(prefix.len());
                }
                prefix.push((Content::Str(content_field), v));
            }
            AdjacentKeyResult::Other(k) => {
                let v = map.next_value::<Content<'de>>()?;
                prefix.push((k, v));
            }
            AdjacentKeyResult::Ignored => {
                let _ = map.next_value::<IgnoredAny>()?;
            }
        }
    }

    Ok(AdjacentScanResult::Untagged(prefix.into_boxed_slice()))
}

#[cold]
#[inline(never)]
fn buffer_remaining_map<'de, A>(mut prefix: Vec<MapEntry<'de>>, mut map: A) -> Result<Content<'de>, A::Error>
where
    A: MapAccess<'de>,
{
    while let Some((k, v)) = map.next_entry::<Content<'de>, Content<'de>>()? {
        prefix.push((k, v));
    }
    Ok(Content::Map(prefix.into_boxed_slice()))
}

#[cold]
#[inline(never)]
fn dispatch_buffered_tagged<'de, TM, H, E>(tag: TM::TagArg<'_>, content: Content<'de>) -> Result<H::Value, E>
where
    TM: TagMode<'de>,
    H: InternalMapDispatch<'de, TM>,
    E: de::Error,
{
    H::dispatch_tagged(tag, ContentDeserializer::<de::value::Error>::new(content)).map_err(de::Error::custom)
}

#[cold]
#[inline(never)]
fn dispatch_prefixed_internal<'de, TM, H, A>(
    tag: TM::TagArg<'_>,
    prefix: Vec<MapEntry<'de>>,
    map: A,
) -> Result<H::Value, A::Error>
where
    TM: TagMode<'de>,
    H: InternalMapDispatch<'de, TM>,
    A: MapAccess<'de>,
{
    H::check_tag::<A::Error>(tag)?;
    let content = buffer_remaining_map(prefix, map)?;
    dispatch_buffered_tagged::<TM, H, A::Error>(tag, content)
}

/// Scans an internally-tagged map (without untagged fallback), streaming directly
/// when the tag appears first and buffering only if prefix entries preceded `tag_field`.
pub fn visit_internal_map<'de, TM, H, A>(mut map: A, tag_field: &'static str) -> Result<H::Value, A::Error>
where
    TM: TagMode<'de>,
    H: InternalMapDispatch<'de, TM>,
    A: MapAccess<'de>,
{
    let (tag, prefix) = scan_internal_map::<TM, A>(&mut map, tag_field)?;
    if prefix.is_empty() {
        H::dispatch_tagged(TM::as_arg(&tag), RemainingMapDeserializer::new(map))
    } else {
        dispatch_prefixed_internal::<TM, H, A>(TM::as_arg(&tag), prefix, map)
    }
}

/// Scans an internally-tagged map with untagged fallback, invoking `fallback`
/// with the buffered [`Content::Map`] if no valid version tag is encountered.
pub fn visit_internal_map_untagged<'de, TM, H, A, F>(
    mut map: A,
    tag_field: &'static str,
    fallback: F,
) -> Result<H::Value, A::Error>
where
    TM: TagMode<'de>,
    H: InternalMapDispatch<'de, TM>,
    A: MapAccess<'de>,
    F: FnOnce(Content<'de>) -> Result<H::Value, A::Error>,
{
    match scan_internal_map_untagged::<TM, A>(&mut map, tag_field)? {
        InternalScanResult::Tagged(tag, prefix) => {
            if prefix.is_empty() {
                H::dispatch_tagged(TM::as_arg(&tag), RemainingMapDeserializer::new(map))
            } else {
                dispatch_prefixed_internal::<TM, H, A>(TM::as_arg(&tag), prefix, map)
            }
        }
        InternalScanResult::Untagged(entries) => fallback(Content::Map(entries)),
    }
}

/// Scans an adjacently-tagged map (without untagged fallback), streaming
/// content directly when `tag_field` precedes `content_field`.
pub fn visit_adjacent_map<'de, TM, H, A>(
    mut map: A,
    tag_field: &'static str,
    content_field: &'static str,
) -> Result<H::Value, A::Error>
where
    TM: TagMode<'de>,
    H: AdjacentMapDispatch<'de, TM>,
    A: MapAccess<'de>,
{
    let (tag, buffered_content) = scan_adjacent_map::<TM, A>(&mut map, tag_field, content_field)?;
    let res = match buffered_content {
        Some(content) => dispatch_buffered_tagged::<TM, H, A::Error>(TM::as_arg(&tag), content)?,
        None => H::dispatch_adjacent_streaming(TM::as_arg(&tag), &mut map)?,
    };
    drain_map(&mut map)?;
    Ok(res)
}

/// Scans an adjacently-tagged map with untagged fallback, invoking `fallback`
/// with the buffered [`Content::Map`] if no valid version tag is encountered.
pub fn visit_adjacent_map_untagged<'de, TM, H, A, F>(
    mut map: A,
    tag_field: &'static str,
    content_field: &'static str,
    fallback: F,
) -> Result<H::Value, A::Error>
where
    TM: TagMode<'de>,
    H: AdjacentMapDispatch<'de, TM>,
    A: MapAccess<'de>,
    F: FnOnce(Content<'de>) -> Result<H::Value, A::Error>,
{
    match scan_adjacent_map_untagged::<TM, A>(&mut map, tag_field, content_field)? {
        AdjacentScanResult::TaggedBuffered(tag, content) => {
            let res = dispatch_buffered_tagged::<TM, H, A::Error>(TM::as_arg(&tag), content)?;
            drain_map(&mut map)?;
            Ok(res)
        }
        AdjacentScanResult::TaggedStreaming(tag) => {
            let res = H::dispatch_adjacent_streaming(TM::as_arg(&tag), &mut map)?;
            drain_map(&mut map)?;
            Ok(res)
        }
        AdjacentScanResult::Untagged(entries) => fallback(Content::Map(entries)),
    }
}

// ---------------------------------------------------------------------------
// Shared external-tagging variant identifier deserializer
// ---------------------------------------------------------------------------

/// Dispatch trait for externally-tagged version variant identifier enums.
pub trait ExtField: Sized {
    /// Resolves a positional `u64` variant index.
    fn from_u64<E: de::Error>(v: u64, expected: &dyn de::Expected) -> Result<Self, E>;

    /// Resolves a string variant identifier.
    fn from_str<E: de::Error>(v: &str) -> Result<Self, E>;
}

/// Wrapper implementing [`Deserialize`] for any [`ExtField`] via a shared
/// [`Visitor`] (handling `expecting`, `visit_u64`, `visit_str`, and `visit_bytes`).
pub struct ExtFieldDeserialize<F>(pub F);

struct ExtFieldVisitor<F>(PhantomData<F>);

impl<F: ExtField> Visitor<'_> for ExtFieldVisitor<F> {
    type Value = F;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("variant identifier")
    }

    #[inline]
    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        F::from_u64(v, &self)
    }

    #[inline]
    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        F::from_str(v)
    }

    #[inline]
    fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        core::str::from_utf8(v).map_or_else(
            |_| Err(de::Error::invalid_value(Unexpected::Bytes(v), &self)),
            F::from_str,
        )
    }
}

impl<'de, F: ExtField> Deserialize<'de> for ExtFieldDeserialize<F> {
    #[inline]
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer
            .deserialize_identifier(ExtFieldVisitor(PhantomData))
            .map(Self)
    }
}
