use core::fmt::Display;

use serde::ser::{self, Impossible, Serialize, SerializeMap, SerializeStruct, Serializer};

#[cold]
#[inline(never)]
fn format_unsupported_serialize_version(version: &dyn Display) -> alloc::string::String {
    alloc::format!("version {version} is not supported for serialization")
}

/// Formats a cold-path error for an unsupported runtime serialization version.
#[cold]
#[must_use]
pub fn unsupported_serialize_version_error<E: ser::Error, V: Display>(version: V) -> E {
    ser::Error::custom(format_unsupported_serialize_version(&version))
}

/// Serializes a unit struct with only a version tag field.
#[inline]
pub fn serialize_unit_tagged<S, T>(
    serializer: S,
    struct_name: &'static str,
    tag_field: &'static str,
    tag: &T,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
    T: Serialize + ?Sized,
{
    let mut state = serializer.serialize_struct(struct_name, 1)?;
    state.serialize_field(tag_field, tag)?;
    state.end()
}

/// Serializes an adjacently-tagged payload as a 2-field struct (`tag_field`, `content_field`).
#[inline]
pub fn serialize_adjacently_tagged<S, T, C>(
    serializer: S,
    struct_name: &'static str,
    tag_field: &'static str,
    tag: &T,
    content_field: &'static str,
    content: &C,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
    T: Serialize + ?Sized,
    C: Serialize + ?Sized,
{
    let mut state = serializer.serialize_struct(struct_name, 2)?;
    state.serialize_field(tag_field, tag)?;
    state.serialize_field(content_field, content)?;
    state.end()
}

/// Concrete version tag reference used by [`FlatStructSerializer`] to avoid
/// monomorphizing per tag type (`u64` vs `&str`).
#[derive(Clone, Copy)]
pub enum TagRef<'a> {
    Int(u64),
    Str(&'a str),
}

impl Serialize for TagRef<'_> {
    #[inline]
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match *self {
            Self::Int(n) => serializer.serialize_u64(n),
            Self::Str(s) => serializer.serialize_str(s),
        }
    }
}

/// Borrows a supported version tag (`u64` or `str`/`&str`) as a concrete [`TagRef`].
pub trait AsTagRef {
    /// Borrows this tag as a concrete [`TagRef`].
    fn as_tag_ref(&self) -> TagRef<'_>;
}

impl AsTagRef for u64 {
    #[inline]
    fn as_tag_ref(&self) -> TagRef<'_> {
        TagRef::Int(*self)
    }
}

impl AsTagRef for str {
    #[inline]
    fn as_tag_ref(&self) -> TagRef<'_> {
        TagRef::Str(self)
    }
}

impl AsTagRef for &str {
    #[inline]
    fn as_tag_ref(&self) -> TagRef<'_> {
        TagRef::Str(self)
    }
}

/// Serializes an internally-tagged payload as a struct when `content` is a struct or unit.
///
/// Falls back to `serialize_map` only when `content` itself serializes as a map.
/// Using `serialize_struct` ensures formats like RON emit `(version: ..., ...)`
/// instead of `{"version": ..., ...}`.
#[inline]
pub fn serialize_internally_tagged<S, T, C>(
    serializer: S,
    struct_name: &'static str,
    tag_field: &'static str,
    tag: &T,
    content: &C,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
    T: AsTagRef + ?Sized,
    C: Serialize + ?Sized,
{
    content.serialize(FlatStructSerializer {
        serializer,
        struct_name,
        tag_field,
        tag: tag.as_tag_ref(),
    })
}

struct FlatStructSerializer<'a, S> {
    serializer: S,
    struct_name: &'static str,
    tag_field: &'static str,
    tag: TagRef<'a>,
}

#[cold]
#[inline(never)]
fn cannot_flatten<E: ser::Error>() -> E {
    ser::Error::custom("can only flatten structs and maps")
}

impl<S> Serializer for FlatStructSerializer<'_, S>
where
    S: Serializer,
{
    type Ok = S::Ok;
    type Error = S::Error;

    type SerializeSeq = Impossible<S::Ok, S::Error>;
    type SerializeTuple = Impossible<S::Ok, S::Error>;
    type SerializeTupleStruct = Impossible<S::Ok, S::Error>;
    type SerializeTupleVariant = Impossible<S::Ok, S::Error>;
    type SerializeMap = S::SerializeMap;
    type SerializeStruct = S::SerializeStruct;
    type SerializeStructVariant = Impossible<S::Ok, S::Error>;

    fn serialize_bool(self, _v: bool) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_i8(self, _v: i8) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_i16(self, _v: i16) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_i32(self, _v: i32) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_i64(self, _v: i64) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_u8(self, _v: u8) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_u16(self, _v: u16) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_u32(self, _v: u32) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_u64(self, _v: u64) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_f32(self, _v: f32) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_f64(self, _v: f64) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_char(self, _v: char) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_str(self, _v: &str) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_bytes(self, _v: &[u8]) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        self.serialize_unit()
    }

    fn serialize_some<V: Serialize + ?Sized>(self, value: &V) -> Result<Self::Ok, Self::Error> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        let mut state = self.serializer.serialize_struct(self.struct_name, 1)?;
        state.serialize_field(self.tag_field, &self.tag)?;
        state.end()
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<Self::Ok, Self::Error> {
        self.serialize_unit()
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_newtype_struct<V: Serialize + ?Sized>(
        self,
        _name: &'static str,
        value: &V,
    ) -> Result<Self::Ok, Self::Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<V: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _value: &V,
    ) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_tuple(self, _len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        Err(cannot_flatten())
    }

    fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        let mut map = self.serializer.serialize_map(len.map(|n| n + 1))?;
        map.serialize_entry(self.tag_field, &self.tag)?;
        Ok(map)
    }

    fn serialize_struct(self, _name: &'static str, len: usize) -> Result<Self::SerializeStruct, Self::Error> {
        let mut state = self.serializer.serialize_struct(self.struct_name, len + 1)?;
        state.serialize_field(self.tag_field, &self.tag)?;
        Ok(state)
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        Err(cannot_flatten())
    }

    fn collect_str<V: Display + ?Sized>(self, _value: &V) -> Result<Self::Ok, Self::Error> {
        Err(cannot_flatten())
    }

    fn is_human_readable(&self) -> bool {
        self.serializer.is_human_readable()
    }
}
