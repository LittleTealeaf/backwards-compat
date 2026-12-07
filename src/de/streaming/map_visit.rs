use super::adjacent::drain_map;
use super::keys::{
    AdjacentKey, AdjacentKeyResult, AdjacentTagKey, AdjacentTagKeyResult, InternalKey, InternalKeyResult,
};
use super::map_de::RemainingMapDeserializer;
use crate::de::content::{Content, ContentRefDeserializer, MapRefDeserializer};
use crate::de::tag::{IntTagOrContent, StrTag, StrTagOrContent};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::fmt;
use core::marker::PhantomData;
use serde::de::{self, Deserialize, Deserializer, IgnoredAny, MapAccess, Unexpected, Visitor};

/// Strategy trait abstracting integer (`u64`) vs string (`&str`) version tags
/// for shared map-scanning helpers.
pub trait TagMode<'de> {
    /// Borrowed tag argument passed to dispatch functions (`u64` or `&str`).
    type TagArg<'a>;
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
pub trait InternalMapDispatch<'de, TM: TagMode<'de>>: Sized {
    /// Final domain output type.
    type Value;

    /// Validates a version `tag` before buffering remaining entries on the out-of-order
    /// internal-tag path, preserving fail-fast error behavior on unknown tags.
    #[inline]
    fn validate_tag(_tag: TM::TagArg<'_>) -> Result<(), de::value::Error> {
        Ok(())
    }

    /// Dispatches deserialization for a matched version `tag`.
    fn dispatch_tagged<D>(self, tag: TM::TagArg<'_>, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>;
}

/// Dispatch target for adjacently-tagged streaming deserialization when the tag
/// appears before the content field in a map.
pub trait AdjacentMapDispatch<'de, TM: TagMode<'de>>: InternalMapDispatch<'de, TM> {
    /// Streams the remaining map entries directly into the versioned content type.
    fn dispatch_adjacent_streaming<A>(
        self,
        tag: TM::TagArg<'_>,
        map: &mut A,
    ) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>;
}

type MapEntry<'de> = (Content<'de>, Content<'de>);
type MapEntries<'de> = Vec<MapEntry<'de>>;
type InternalScanOutput<'de, Tag> = (Tag, Option<MapEntries<'de>>);

enum InternalScanResult<'de, Tag> {
    TaggedStreaming(Tag),
    TaggedPrefix(Tag, MapEntries<'de>),
    Untagged(MapEntries<'de>),
}

enum AdjacentScanResult<'de, Tag> {
    TaggedStreaming(Tag),
    TaggedBuffered(Tag, Content<'de>),
    Untagged(MapEntries<'de>),
}

/// Cold-path continuation of [`scan_internal_map`] when the first key is not `tag_field`.
///
/// Buffers entries seen before `tag_field` and stops immediately upon reading the version tag
/// so the caller can fail fast on unknown tags before draining remaining entries.
#[cold]
#[inline(never)]
fn scan_internal_map_prefix<'de, TM, A>(
    map: &mut A,
    tag_field: &'static str,
    first_key: Content<'de>,
) -> Result<InternalScanOutput<'de, TM::OwnedTag>, A::Error>
where
    TM: TagMode<'de>,
    A: MapAccess<'de>,
{
    let mut entries: Vec<MapEntry<'de>> =
        Vec::with_capacity(super::cautious_size_hint::<MapEntry<'de>>(map.size_hint()).saturating_add(1));
    let first_val = map.next_value::<Content<'de>>()?;
    entries.push((first_key, first_val));

    while let Some(key) = map.next_key_seed(InternalKey::new(tag_field))? {
        match key {
            InternalKeyResult::Tag => {
                let tag = map.next_value::<TM::OwnedTag>()?;
                return Ok((tag, Some(entries)));
            }
            InternalKeyResult::Other(k) => {
                let v = map.next_value::<Content<'de>>()?;
                entries.push((k, v));
            }
        }
    }
    Err(de::Error::missing_field(tag_field))
}

/// Non-`H`-generic helper that drains remaining entries of `map` into `entries`
/// after an out-of-order tag has been validated.
#[cold]
#[inline(never)]
fn finish_buffer_map<'de, A>(
    mut entries: Vec<MapEntry<'de>>,
    map: &mut A,
) -> Result<MapEntries<'de>, A::Error>
where
    A: MapAccess<'de>,
{
    while let Some(kv) = map.next_entry::<Content<'de>, Content<'de>>()? {
        entries.push(kv);
    }
    Ok(entries)
}

/// Non-`H`-generic scanner for internally-tagged maps (without untagged fallback).
/// Monomorphized once per `(TM, A)` instead of once per `(TM, H, A)`.
///
/// Fast-paths when `tag_field` is the first key with zero heap allocation.
fn scan_internal_map<'de, TM, A>(
    map: &mut A,
    tag_field: &'static str,
) -> Result<InternalScanOutput<'de, TM::OwnedTag>, A::Error>
where
    TM: TagMode<'de>,
    A: MapAccess<'de>,
{
    let Some(first_key) = map.next_key_seed(InternalKey::new(tag_field))? else {
        return Err(de::Error::missing_field(tag_field));
    };
    match first_key {
        InternalKeyResult::Tag => {
            let tag = map.next_value::<TM::OwnedTag>()?;
            Ok((tag, None))
        }
        InternalKeyResult::Other(k) => scan_internal_map_prefix::<TM, A>(map, tag_field, k),
    }
}

/// Cold-path continuation of [`scan_internal_map_untagged`] when the first entry is not a valid tag.
#[cold]
#[inline(never)]
fn scan_internal_map_untagged_prefix<'de, TM, A>(
    map: &mut A,
    tag_field: &'static str,
    first_entry: MapEntry<'de>,
) -> Result<InternalScanResult<'de, TM::OwnedTag>, A::Error>
where
    TM: TagMode<'de>,
    A: MapAccess<'de>,
{
    let mut entries: Vec<MapEntry<'de>> =
        Vec::with_capacity(super::cautious_size_hint::<MapEntry<'de>>(map.size_hint()).saturating_add(1));
    entries.push(first_entry);

    while let Some(key) = map.next_key_seed(InternalKey::new(tag_field))? {
        match key {
            InternalKeyResult::Tag => match TM::into_tag_or_other(map.next_value::<TM::TagOrContent>()?) {
                Ok(tag) => return Ok(InternalScanResult::TaggedPrefix(tag, entries)),
                Err(other) => {
                    entries.push((Content::Str(tag_field), other));
                }
            },
            InternalKeyResult::Other(k) => {
                let v = map.next_value::<Content<'de>>()?;
                entries.push((k, v));
            }
        }
    }
    Ok(InternalScanResult::Untagged(entries))
}

/// Non-`H`-generic scanner for internally-tagged maps with untagged fallback.
///
/// Fast-paths when `tag_field` is the first key and has a valid tag with zero heap allocation.
fn scan_internal_map_untagged<'de, TM, A>(
    map: &mut A,
    tag_field: &'static str,
) -> Result<InternalScanResult<'de, TM::OwnedTag>, A::Error>
where
    TM: TagMode<'de>,
    A: MapAccess<'de>,
{
    let Some(first_key) = map.next_key_seed(InternalKey::new(tag_field))? else {
        return Ok(InternalScanResult::Untagged(Vec::new()));
    };
    let first_entry = match first_key {
        InternalKeyResult::Tag => match TM::into_tag_or_other(map.next_value::<TM::TagOrContent>()?) {
            Ok(tag) => return Ok(InternalScanResult::TaggedStreaming(tag)),
            Err(other) => (Content::Str(tag_field), other),
        },
        InternalKeyResult::Other(k) => {
            let v = map.next_value::<Content<'de>>()?;
            (k, v)
        }
    };
    scan_internal_map_untagged_prefix::<TM, A>(map, tag_field, first_entry)
}

/// Cold-path continuation of [`scan_adjacent_map`] when the first key is not `tag_field`.
#[cold]
#[inline(never)]
fn scan_adjacent_map_slow<'de, TM, A>(
    map: &mut A,
    tag_field: &'static str,
    content_field: &'static str,
    first_key: AdjacentTagKeyResult,
) -> Result<(TM::OwnedTag, Option<Content<'de>>), A::Error>
where
    TM: TagMode<'de>,
    A: MapAccess<'de>,
{
    let mut buffered_content: Option<Content<'de>> = match first_key {
        AdjacentTagKeyResult::Content => Some(map.next_value::<Content<'de>>()?),
        AdjacentTagKeyResult::Ignored => {
            let _ = map.next_value::<IgnoredAny>()?;
            None
        }
        AdjacentTagKeyResult::Tag => unreachable!("tag-first case is handled on the fast path"),
    };
    while let Some(key) = map.next_key_seed(AdjacentTagKey::new(tag_field, content_field))? {
        match key {
            AdjacentTagKeyResult::Tag => {
                let tag = map.next_value::<TM::OwnedTag>()?;
                return Ok((tag, buffered_content));
            }
            AdjacentTagKeyResult::Content => {
                if buffered_content.is_some() {
                    return Err(de::Error::duplicate_field(content_field));
                }
                buffered_content = Some(map.next_value::<Content<'de>>()?);
            }
            AdjacentTagKeyResult::Ignored => {
                let _ = map.next_value::<IgnoredAny>()?;
            }
        }
    }
    Err(de::Error::missing_field(tag_field))
}

/// Non-`H`-generic scanner for adjacently-tagged maps (without untagged fallback).
///
/// Fast-paths when `tag_field` is the first key using a 1-byte [`AdjacentTagKeyResult`]
/// with no loop or `Content` stack buffering.
fn scan_adjacent_map<'de, TM, A>(
    map: &mut A,
    tag_field: &'static str,
    content_field: &'static str,
) -> Result<(TM::OwnedTag, Option<Content<'de>>), A::Error>
where
    TM: TagMode<'de>,
    A: MapAccess<'de>,
{
    let Some(first_key) = map.next_key_seed(AdjacentTagKey::new(tag_field, content_field))? else {
        return Err(de::Error::missing_field(tag_field));
    };
    match first_key {
        AdjacentTagKeyResult::Tag => {
            let tag = map.next_value::<TM::OwnedTag>()?;
            Ok((tag, None))
        }
        other => scan_adjacent_map_slow::<TM, A>(map, tag_field, content_field, other),
    }
}

/// Cold-path continuation of [`scan_adjacent_map_untagged`] when the first entry is not a valid tag.
#[cold]
#[inline(never)]
fn scan_adjacent_map_untagged_slow<'de, TM, A>(
    map: &mut A,
    tag_field: &'static str,
    content_field: &'static str,
    first_entry: MapEntry<'de>,
    first_is_content: bool,
) -> Result<AdjacentScanResult<'de, TM::OwnedTag>, A::Error>
where
    TM: TagMode<'de>,
    A: MapAccess<'de>,
{
    let mut prefix: Vec<MapEntry<'de>> =
        Vec::with_capacity(super::cautious_size_hint::<MapEntry<'de>>(map.size_hint()).saturating_add(1));
    prefix.push(first_entry);
    let mut buffered_content_idx: Option<usize> = first_is_content.then_some(0);

    while let Some(key) = map.next_key_seed(AdjacentKey::new(tag_field, content_field))? {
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
        }
    }

    Ok(AdjacentScanResult::Untagged(prefix))
}

/// Non-`H`-generic scanner for adjacently-tagged maps with untagged fallback.
///
/// Fast-paths when `tag_field` is the first key and holds a valid tag with zero heap allocation.
fn scan_adjacent_map_untagged<'de, TM, A>(
    map: &mut A,
    tag_field: &'static str,
    content_field: &'static str,
) -> Result<AdjacentScanResult<'de, TM::OwnedTag>, A::Error>
where
    TM: TagMode<'de>,
    A: MapAccess<'de>,
{
    let Some(first_key) = map.next_key_seed(AdjacentKey::new(tag_field, content_field))? else {
        return Ok(AdjacentScanResult::Untagged(Vec::new()));
    };
    let (first_entry, first_is_content) = match first_key {
        AdjacentKeyResult::Tag => match TM::into_tag_or_other(map.next_value::<TM::TagOrContent>()?) {
            Ok(tag) => return Ok(AdjacentScanResult::TaggedStreaming(tag)),
            Err(other) => ((Content::Str(tag_field), other), false),
        },
        AdjacentKeyResult::Content => {
            let v = map.next_value::<Content<'de>>()?;
            ((Content::Str(content_field), v), true)
        }
        AdjacentKeyResult::Other(k) => {
            let v = map.next_value::<Content<'de>>()?;
            ((k, v), false)
        }
    };
    scan_adjacent_map_untagged_slow::<TM, A>(map, tag_field, content_field, first_entry, first_is_content)
}

#[cold]
#[inline(never)]
fn dispatch_buffered_internal_map<'de, TM, H, E>(
    handler: H,
    tag: TM::TagArg<'_>,
    entries: &[MapEntry<'de>],
) -> Result<H::Value, E>
where
    TM: TagMode<'de>,
    H: InternalMapDispatch<'de, TM>,
    E: de::Error,
{
    handler
        .dispatch_tagged(
            tag,
            RemainingMapDeserializer::from_map_access(MapRefDeserializer::<de::value::Error>::new(entries)),
        )
        .map_err(de::Error::custom)
}

#[cold]
#[inline(never)]
fn dispatch_buffered_tagged<'de, TM, H, E>(
    handler: H,
    tag: TM::TagArg<'_>,
    content: &Content<'de>,
) -> Result<H::Value, E>
where
    TM: TagMode<'de>,
    H: InternalMapDispatch<'de, TM>,
    E: de::Error,
{
    handler
        .dispatch_tagged(tag, ContentRefDeserializer::<de::value::Error>::new(content))
        .map_err(de::Error::custom)
}

/// Scans an internally-tagged map (without untagged fallback).
///
/// Streams directly with zero allocation when `tag_field` appears first, and
/// falls back to format-erased buffered dispatch when `tag_field` appears later.
pub fn visit_internal_map<'de, TM, H, A>(
    handler: H,
    mut map: A,
    tag_field: &'static str,
) -> Result<H::Value, A::Error>
where
    TM: TagMode<'de>,
    H: InternalMapDispatch<'de, TM>,
    A: MapAccess<'de>,
{
    match scan_internal_map::<TM, A>(&mut map, tag_field)? {
        (tag, None) => handler.dispatch_tagged(TM::as_arg(&tag), RemainingMapDeserializer::new(map)),
        (tag, Some(prefix)) => {
            let tag_arg = TM::as_arg(&tag);
            H::validate_tag(tag_arg).map_err(de::Error::custom)?;
            let entries = finish_buffer_map(prefix, &mut map)?;
            dispatch_buffered_internal_map::<TM, H, A::Error>(handler, TM::as_arg(&tag), &entries)
        }
    }
}

/// Scans an internally-tagged map with untagged fallback, streaming directly when
/// `tag_field` appears first and invoking `fallback` with the buffered
/// [`Content::Map`] if no valid version tag is encountered.
pub fn visit_internal_map_untagged<'de, TM, H, A, F>(
    handler: H,
    mut map: A,
    tag_field: &'static str,
    fallback: F,
) -> Result<H::Value, A::Error>
where
    TM: TagMode<'de>,
    H: InternalMapDispatch<'de, TM>,
    A: MapAccess<'de>,
    F: FnOnce(H, Content<'de>) -> Result<H::Value, A::Error>,
{
    match scan_internal_map_untagged::<TM, A>(&mut map, tag_field)? {
        InternalScanResult::TaggedStreaming(tag) => {
            handler.dispatch_tagged(TM::as_arg(&tag), RemainingMapDeserializer::new(map))
        }
        InternalScanResult::TaggedPrefix(tag, prefix) => {
            H::validate_tag(TM::as_arg(&tag)).map_err(de::Error::custom)?;
            let entries = finish_buffer_map(prefix, &mut map)?;
            dispatch_buffered_internal_map::<TM, H, A::Error>(handler, TM::as_arg(&tag), &entries)
        }
        InternalScanResult::Untagged(entries) => fallback(handler, Content::Map(Box::new(entries))),
    }
}

/// Scans an adjacently-tagged map (without untagged fallback), streaming
/// content directly when `tag_field` precedes `content_field`.
pub fn visit_adjacent_map<'de, TM, H, A>(
    handler: H,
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
        Some(content) => dispatch_buffered_tagged::<TM, H, A::Error>(handler, TM::as_arg(&tag), &content)?,
        None => handler.dispatch_adjacent_streaming(TM::as_arg(&tag), &mut map)?,
    };
    drain_map(&mut map)?;
    Ok(res)
}

/// Scans an adjacently-tagged map with untagged fallback, invoking `fallback`
/// with the buffered [`Content::Map`] if no valid version tag is encountered.
pub fn visit_adjacent_map_untagged<'de, TM, H, A, F>(
    handler: H,
    mut map: A,
    tag_field: &'static str,
    content_field: &'static str,
    fallback: F,
) -> Result<H::Value, A::Error>
where
    TM: TagMode<'de>,
    H: AdjacentMapDispatch<'de, TM>,
    A: MapAccess<'de>,
    F: FnOnce(H, Content<'de>) -> Result<H::Value, A::Error>,
{
    match scan_adjacent_map_untagged::<TM, A>(&mut map, tag_field, content_field)? {
        AdjacentScanResult::TaggedBuffered(tag, content) => {
            let res = dispatch_buffered_tagged::<TM, H, A::Error>(handler, TM::as_arg(&tag), &content)?;
            drain_map(&mut map)?;
            Ok(res)
        }
        AdjacentScanResult::TaggedStreaming(tag) => {
            let res = handler.dispatch_adjacent_streaming(TM::as_arg(&tag), &mut map)?;
            drain_map(&mut map)?;
            Ok(res)
        }
        AdjacentScanResult::Untagged(entries) => fallback(handler, Content::Map(Box::new(entries))),
    }
}

// ---------------------------------------------------------------------------
// Shared external-tagging variant identifier deserializer
// ---------------------------------------------------------------------------

/// Dispatch trait for externally-tagged version variant identifier enums.
///
/// Non-generic over the deserializer error type so variant lookup tables and
/// error formatting are monomorphized once per model rather than per format.
pub trait ExtField: Sized {
    /// Resolves a positional `u64` variant index, returning `None` if out of range.
    fn from_u64(v: u64) -> Option<Self>;

    /// Resolves a string variant identifier, returning a concrete error on mismatch.
    fn from_str(v: &str) -> Result<Self, de::value::Error>;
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
        F::from_u64(v).ok_or_else(|| de::Error::invalid_value(Unexpected::Unsigned(v), &self))
    }

    #[inline]
    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        F::from_str(v).map_err(de::Error::custom)
    }

    #[inline]
    fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        core::str::from_utf8(v).map_or_else(
            |_| Err(de::Error::invalid_value(Unexpected::Bytes(v), &self)),
            |s| F::from_str(s).map_err(de::Error::custom),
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
