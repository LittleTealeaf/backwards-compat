use super::content::Content;
use super::streaming::cautious_size_hint;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use core::marker::PhantomData;
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

/// Zero-copy string version tag helper that deserializes via `deserialize_str`
/// (avoiding `deserialize_any` and avoiding `Cow<'de, str>`'s `deserialize_string`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StrTag<'de> {
    /// Borrowed directly from the input buffer without allocation.
    Borrowed(&'de str),
    /// Owned string when the deserializer had to unescape or allocate.
    Owned(Box<str>),
}

impl StrTag<'_> {
    /// Returns the string slice for this tag.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Borrowed(s) => s,
            Self::Owned(s) => s,
        }
    }
}

impl<'de> Deserialize<'de> for StrTag<'de> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_str(StrTagVisitor(PhantomData))
    }
}

struct StrTagVisitor<'de>(PhantomData<StrTag<'de>>);

impl<'de> Visitor<'de> for StrTagVisitor<'de> {
    type Value = StrTag<'de>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a string version tag")
    }

    fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
        Ok(StrTag::Borrowed(v))
    }

    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(StrTag::Owned(Box::from(v)))
    }

    fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
        Ok(StrTag::Owned(v.into_boxed_str()))
    }
}

/// Result of reading a version tag field on an integer-tagged type that accepts untagged (`_`) fallback.
#[derive(Debug)]
pub enum IntTagOrContent<'de> {
    /// Valid non-negative integer version tag.
    Tag(u64),
    /// Mismatched value type buffered as `Content` for untagged (`_`) fallback.
    Other(Content<'de>),
}

impl<'de> Deserialize<'de> for IntTagOrContent<'de> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(IntTagOrContentVisitor(PhantomData))
    }
}

struct IntTagOrContentVisitor<'de>(PhantomData<IntTagOrContent<'de>>);

impl<'de> Visitor<'de> for IntTagOrContentVisitor<'de> {
    type Value = IntTagOrContent<'de>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an integer version tag or any value")
    }

    #[inline]
    fn visit_u8<E>(self, v: u8) -> Result<Self::Value, E> {
        Ok(IntTagOrContent::Tag(u64::from(v)))
    }

    #[inline]
    fn visit_u16<E>(self, v: u16) -> Result<Self::Value, E> {
        Ok(IntTagOrContent::Tag(u64::from(v)))
    }

    #[inline]
    fn visit_u32<E>(self, v: u32) -> Result<Self::Value, E> {
        Ok(IntTagOrContent::Tag(u64::from(v)))
    }

    #[inline]
    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
        Ok(IntTagOrContent::Tag(v))
    }

    fn visit_u128<E>(self, v: u128) -> Result<Self::Value, E> {
        Ok(u64::try_from(v).map_or_else(
            |_| IntTagOrContent::Other(Content::U128(Box::new(v))),
            IntTagOrContent::Tag,
        ))
    }

    #[inline]
    fn visit_i8<E>(self, v: i8) -> Result<Self::Value, E> {
        Ok(u64::try_from(v).map_or(IntTagOrContent::Other(Content::I8(v)), IntTagOrContent::Tag))
    }

    #[inline]
    fn visit_i16<E>(self, v: i16) -> Result<Self::Value, E> {
        Ok(u64::try_from(v).map_or(IntTagOrContent::Other(Content::I16(v)), IntTagOrContent::Tag))
    }

    #[inline]
    fn visit_i32<E>(self, v: i32) -> Result<Self::Value, E> {
        Ok(u64::try_from(v).map_or(IntTagOrContent::Other(Content::I32(v)), IntTagOrContent::Tag))
    }

    #[inline]
    fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
        Ok(u64::try_from(v).map_or(IntTagOrContent::Other(Content::I64(v)), IntTagOrContent::Tag))
    }

    fn visit_i128<E>(self, v: i128) -> Result<Self::Value, E> {
        Ok(u64::try_from(v).map_or_else(
            |_| IntTagOrContent::Other(Content::I128(Box::new(v))),
            IntTagOrContent::Tag,
        ))
    }

    fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
        Ok(IntTagOrContent::Other(Content::Bool(v)))
    }

    fn visit_f32<E>(self, v: f32) -> Result<Self::Value, E> {
        Ok(IntTagOrContent::Other(Content::F32(v)))
    }

    fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
        Ok(IntTagOrContent::Other(Content::F64(v)))
    }

    fn visit_char<E>(self, v: char) -> Result<Self::Value, E> {
        Ok(IntTagOrContent::Other(Content::Char(v)))
    }

    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(IntTagOrContent::Other(Content::String(Box::from(v))))
    }

    fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
        Ok(IntTagOrContent::Other(Content::Str(v)))
    }

    fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
        Ok(IntTagOrContent::Other(Content::String(v.into_boxed_str())))
    }

    fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(IntTagOrContent::Other(Content::ByteBuf(Box::from(v))))
    }

    fn visit_borrowed_bytes<E>(self, v: &'de [u8]) -> Result<Self::Value, E> {
        Ok(IntTagOrContent::Other(Content::Bytes(v)))
    }

    fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Self::Value, E> {
        Ok(IntTagOrContent::Other(Content::ByteBuf(v.into_boxed_slice())))
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(IntTagOrContent::Other(Content::Unit))
    }

    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(IntTagOrContent::Other(Content::None))
    }

    #[cold]
    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        Deserialize::deserialize(deserializer).map(|v| IntTagOrContent::Other(Content::Some(Box::new(v))))
    }

    #[cold]
    fn visit_newtype_struct<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        Deserialize::deserialize(deserializer).map(|v| IntTagOrContent::Other(Content::Newtype(Box::new(v))))
    }

    #[cold]
    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut vec = Vec::with_capacity(cautious_size_hint::<Content<'de>>(seq.size_hint()));
        while let Some(elem) = seq.next_element()? {
            vec.push(elem);
        }
        Ok(IntTagOrContent::Other(Content::Seq(vec.into_boxed_slice())))
    }

    #[cold]
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut vec = Vec::with_capacity(cautious_size_hint::<(Content<'de>, Content<'de>)>(
            map.size_hint(),
        ));
        while let Some(kv) = map.next_entry()? {
            vec.push(kv);
        }
        Ok(IntTagOrContent::Other(Content::Map(vec.into_boxed_slice())))
    }
}

/// Result of reading a version tag field on a string-tagged type that accepts untagged (`_`) fallback.
#[derive(Debug)]
pub enum StrTagOrContent<'de> {
    /// Valid string version tag (borrowed zero-copy when possible).
    Tag(StrTag<'de>),
    /// Mismatched value type buffered as `Content` for untagged (`_`) fallback.
    Other(Content<'de>),
}

impl<'de> Deserialize<'de> for StrTagOrContent<'de> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(StrTagOrContentVisitor(PhantomData))
    }
}

struct StrTagOrContentVisitor<'de>(PhantomData<StrTagOrContent<'de>>);

impl<'de> Visitor<'de> for StrTagOrContentVisitor<'de> {
    type Value = StrTagOrContent<'de>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a string version tag or any value")
    }

    #[inline]
    fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Tag(StrTag::Borrowed(v)))
    }

    #[inline]
    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(StrTagOrContent::Tag(StrTag::Owned(Box::from(v))))
    }

    #[inline]
    fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Tag(StrTag::Owned(v.into_boxed_str())))
    }

    fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::Bool(v)))
    }

    fn visit_i8<E>(self, v: i8) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::I8(v)))
    }

    fn visit_i16<E>(self, v: i16) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::I16(v)))
    }

    fn visit_i32<E>(self, v: i32) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::I32(v)))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::I64(v)))
    }

    fn visit_i128<E>(self, v: i128) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::I128(Box::new(v))))
    }

    fn visit_u8<E>(self, v: u8) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::U8(v)))
    }

    fn visit_u16<E>(self, v: u16) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::U16(v)))
    }

    fn visit_u32<E>(self, v: u32) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::U32(v)))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::U64(v)))
    }

    fn visit_u128<E>(self, v: u128) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::U128(Box::new(v))))
    }

    fn visit_f32<E>(self, v: f32) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::F32(v)))
    }

    fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::F64(v)))
    }

    fn visit_char<E>(self, v: char) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::Char(v)))
    }

    fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Ok(StrTagOrContent::Other(Content::ByteBuf(Box::from(v))))
    }

    fn visit_borrowed_bytes<E>(self, v: &'de [u8]) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::Bytes(v)))
    }

    fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::ByteBuf(v.into_boxed_slice())))
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::Unit))
    }

    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(StrTagOrContent::Other(Content::None))
    }

    #[cold]
    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        Deserialize::deserialize(deserializer).map(|v| StrTagOrContent::Other(Content::Some(Box::new(v))))
    }

    #[cold]
    fn visit_newtype_struct<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        Deserialize::deserialize(deserializer).map(|v| StrTagOrContent::Other(Content::Newtype(Box::new(v))))
    }

    #[cold]
    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut vec = Vec::with_capacity(cautious_size_hint::<Content<'de>>(seq.size_hint()));
        while let Some(elem) = seq.next_element()? {
            vec.push(elem);
        }
        Ok(StrTagOrContent::Other(Content::Seq(vec.into_boxed_slice())))
    }

    #[cold]
    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut vec = Vec::with_capacity(cautious_size_hint::<(Content<'de>, Content<'de>)>(
            map.size_hint(),
        ));
        while let Some(kv) = map.next_entry()? {
            vec.push(kv);
        }
        Ok(StrTagOrContent::Other(Content::Map(vec.into_boxed_slice())))
    }
}

#[cold]
#[inline(never)]
fn format_unknown_int_version_joined(
    found: u64,
    current_int: u64,
    supported_list: &str,
    has_disabled_versions: bool,
) -> String {
    if found > current_int {
        return format!(
            "version {found} is newer than supported version {current_int} (supported versions: {supported_list})"
        );
    }

    let gated_hint = if has_disabled_versions {
        "; some versions may be disabled by feature flags"
    } else {
        ""
    };
    format!("unknown version {found} (supported versions: {supported_list}{gated_hint})")
}

#[cold]
#[inline(never)]
fn format_unknown_int_version_slice(
    found: u64,
    current_int: u64,
    supported: &[&str],
    has_disabled_versions: bool,
) -> String {
    let list = supported.join(", ");
    format_unknown_int_version_joined(found, current_int, &list, has_disabled_versions)
}

#[cold]
#[inline(never)]
fn format_unknown_str_version_joined(
    found: &str,
    supported_list: &str,
    has_disabled_versions: bool,
) -> String {
    let gated_hint = if has_disabled_versions {
        "; some versions may be disabled by feature flags"
    } else {
        ""
    };
    format!("unknown version \"{found}\" (supported versions: {supported_list}{gated_hint})")
}

#[cold]
#[inline(never)]
fn format_unknown_str_version_slice(found: &str, supported: &[&str], has_disabled_versions: bool) -> String {
    let list = supported.join(", ");
    format_unknown_str_version_joined(found, &list, has_disabled_versions)
}

/// Formats a cold-path error for an unrecognized integer version tag using a dynamic slice of version labels.
#[cold]
#[must_use]
pub fn unknown_int_version_error<E: de::Error>(
    found: u64,
    current_int: u64,
    supported: &[&str],
    has_disabled_versions: bool,
) -> E {
    de::Error::custom(format_unknown_int_version_slice(
        found,
        current_int,
        supported,
        has_disabled_versions,
    ))
}

/// Formats a cold-path error for an unrecognized integer version tag using a pre-joined version list.
#[cold]
#[must_use]
pub fn unknown_int_version_error_joined<E: de::Error>(
    found: u64,
    current_int: u64,
    supported_list: &str,
    has_disabled_versions: bool,
) -> E {
    de::Error::custom(format_unknown_int_version_joined(
        found,
        current_int,
        supported_list,
        has_disabled_versions,
    ))
}

/// Formats a cold-path error for an unrecognized string version tag using a dynamic slice of version labels.
#[cold]
#[must_use]
pub fn unknown_str_version_error<E: de::Error>(
    found: &str,
    supported: &[&str],
    has_disabled_versions: bool,
) -> E {
    de::Error::custom(format_unknown_str_version_slice(
        found,
        supported,
        has_disabled_versions,
    ))
}

/// Formats a cold-path error for an unrecognized string version tag using a pre-joined version list.
#[cold]
#[must_use]
pub fn unknown_str_version_error_joined<E: de::Error>(
    found: &str,
    supported_list: &str,
    has_disabled_versions: bool,
) -> E {
    de::Error::custom(format_unknown_str_version_joined(
        found,
        supported_list,
        has_disabled_versions,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::de::content::{Content, ContentDeserializer};
    use alloc::boxed::Box;
    use alloc::string::ToString as _;
    use serde::de::value::Error as ValueError;

    #[test]
    fn test_str_tag_borrowed_owned_and_as_str() {
        let borrowed =
            StrTag::deserialize(ContentDeserializer::<ValueError>::new(Content::Str("v1"))).unwrap();
        assert_eq!(borrowed, StrTag::Borrowed("v1"));
        assert_eq!(borrowed.as_str(), "v1");

        let owned = StrTag::deserialize(ContentDeserializer::<ValueError>::new(Content::String(
            Box::from("v2"),
        )))
        .unwrap();
        assert_eq!(owned, StrTag::Owned(Box::from("v2")));
        assert_eq!(owned.as_str(), "v2");

        let via_visit_str = StrTagVisitor(PhantomData).visit_str::<ValueError>("v3").unwrap();
        assert_eq!(via_visit_str, StrTag::Owned(Box::from("v3")));
        assert_eq!(via_visit_str.as_str(), "v3");
        assert!(core::mem::size_of::<StrTag<'_>>() <= 24);
    }

    #[test]
    fn test_str_tag_json_borrowed_escaped_and_non_string_error() {
        let raw_borrowed = String::from("\"v1.2\"");
        let tag_borrowed: StrTag<'_> = serde_json::from_str(&raw_borrowed).unwrap();
        assert_eq!(tag_borrowed, StrTag::Borrowed("v1.2"));

        let raw_escaped = String::from("\"v1\\n2\"");
        let tag_escaped: StrTag<'_> = serde_json::from_str(&raw_escaped).unwrap();
        assert_eq!(tag_escaped, StrTag::Owned(Box::from("v1\n2")));

        let err = serde_json::from_str::<StrTag<'_>>("42").unwrap_err();
        assert!(err.to_string().contains("expected a string version tag"));
    }

    #[test]
    fn test_unknown_int_and_str_version_errors() {
        let err_future: ValueError = unknown_int_version_error(9, 7, &["5", "6", "7"], false);
        assert_eq!(
            err_future.to_string(),
            "version 9 is newer than supported version 7 (supported versions: 5, 6, 7)"
        );

        let err_unknown_int: ValueError = unknown_int_version_error(3, 7, &["5", "6", "7"], false);
        assert_eq!(
            err_unknown_int.to_string(),
            "unknown version 3 (supported versions: 5, 6, 7)"
        );

        let err_unknown_int_disabled: ValueError = unknown_int_version_error(3, 7, &["5", "6", "7"], true);
        assert_eq!(
            err_unknown_int_disabled.to_string(),
            "unknown version 3 (supported versions: 5, 6, 7; some versions may be disabled by feature flags)"
        );

        let err_unknown_str: ValueError = unknown_str_version_error("v0", &["\"v1\"", "\"v2\""], false);
        assert_eq!(
            err_unknown_str.to_string(),
            "unknown version \"v0\" (supported versions: \"v1\", \"v2\")"
        );

        let err_unknown_str_disabled: ValueError =
            unknown_str_version_error("v0", &["\"v1\"", "\"v2\""], true);
        assert_eq!(
            err_unknown_str_disabled.to_string(),
            "unknown version \"v0\" (supported versions: \"v1\", \"v2\"; some versions may be disabled by feature flags)"
        );
    }

    #[test]
    fn test_int_tag_or_content_variants() {
        for (content, expected) in [
            (Content::U8(1), 1_u64),
            (Content::U16(2), 2_u64),
            (Content::U32(3), 3_u64),
            (Content::U64(4), 4_u64),
            (Content::I8(5), 5_u64),
            (Content::I16(6), 6_u64),
            (Content::I32(7), 7_u64),
            (Content::I64(8), 8_u64),
            (Content::U128(Box::new(9)), 9_u64),
            (Content::I128(Box::new(10)), 10_u64),
        ] {
            let parsed =
                IntTagOrContent::deserialize(ContentDeserializer::<ValueError>::new(content)).unwrap();
            assert!(matches!(parsed, IntTagOrContent::Tag(v) if v == expected));
        }

        for mismatched in [
            Content::I8(-1),
            Content::I64(-42),
            Content::U128(Box::new(u128::from(u64::MAX) + 1)),
            Content::I128(Box::new(-1)),
            Content::Str("v1"),
            Content::String(Box::from("v2")),
            Content::Bool(true),
            Content::None,
        ] {
            let parsed =
                IntTagOrContent::deserialize(ContentDeserializer::<ValueError>::new(mismatched)).unwrap();
            assert!(matches!(parsed, IntTagOrContent::Other(_)));
        }

        let json_str: IntTagOrContent<'_> = serde_json::from_str("\"v1\"").unwrap();
        assert!(matches!(json_str, IntTagOrContent::Other(Content::Str("v1"))));
    }

    #[test]
    fn test_str_tag_or_content_variants() {
        let borrowed =
            StrTagOrContent::deserialize(ContentDeserializer::<ValueError>::new(Content::Str("v1"))).unwrap();
        assert!(matches!(borrowed, StrTagOrContent::Tag(StrTag::Borrowed("v1"))));

        let owned = StrTagOrContent::deserialize(ContentDeserializer::<ValueError>::new(Content::String(
            Box::from("v2"),
        )))
        .unwrap();
        assert!(matches!(owned, StrTagOrContent::Tag(StrTag::Owned(ref s)) if s.as_ref() == "v2"));

        let escaped = String::from("\"v1\\n2\"");
        let json_escaped: StrTagOrContent<'_> = serde_json::from_str(&escaped).unwrap();
        assert!(matches!(
            json_escaped,
            StrTagOrContent::Tag(StrTag::Owned(ref s)) if s.as_ref() == "v1\n2"
        ));

        for mismatched in [Content::U64(1), Content::I64(-1), Content::Bool(false)] {
            let parsed =
                StrTagOrContent::deserialize(ContentDeserializer::<ValueError>::new(mismatched)).unwrap();
            assert!(matches!(parsed, StrTagOrContent::Other(_)));
        }
    }
}
