#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "unit tests"
)]
use super::*;
use alloc::borrow::ToOwned as _;
use alloc::string::ToString as _;
use alloc::vec;
use serde::de::value::Error as ValueError;

#[test]
fn test_content_size() {
    assert!(
        core::mem::size_of::<Content<'_>>() <= 24,
        "Content<'_> exceeded 24 bytes: {}",
        core::mem::size_of::<Content<'_>>()
    );
}

#[test]
fn test_content_unexpected_all_variants() {
    let non_bool_cases: Vec<(Content<'_>, &str)> = vec![
        (Content::U8(1), "integer `1`"),
        (Content::U16(2), "integer `2`"),
        (Content::U32(3), "integer `3`"),
        (Content::U64(4), "integer `4`"),
        (Content::U128(Box::new(5)), "128-bit unsigned integer"),
        (Content::I8(-1), "integer `-1`"),
        (Content::I16(-2), "integer `-2`"),
        (Content::I32(-3), "integer `-3`"),
        (Content::I64(-4), "integer `-4`"),
        (Content::I128(Box::new(-5)), "128-bit signed integer"),
        (Content::F32(1.5), "floating point"),
        (Content::F64(2.5), "floating point"),
        (Content::Char('x'), "character `x`"),
        (
            Content::String("owned".to_owned().into_boxed_str()),
            "string \"owned\"",
        ),
        (Content::Str("borrowed"), "string \"borrowed\""),
        (Content::ByteBuf(vec![1, 2].into_boxed_slice()), "byte array"),
        (Content::Bytes(b"ab"), "byte array"),
        (Content::None, "Option value"),
        (Content::Some(Box::new(Content::U8(1))), "Option value"),
        (Content::Unit, "unit value"),
        (Content::Newtype(Box::new(Content::U8(1))), "newtype struct"),
        (Content::Seq(Box::new(vec![])), "sequence"),
        (Content::Map(Box::new(vec![])), "map"),
    ];

    for (content, expected_substr) in non_bool_cases {
        let err = bool::deserialize(ContentRefDeserializer::<ValueError>::new(&content))
            .expect_err("expected bool deserialization error");
        assert!(
            err.to_string().contains(expected_substr),
            "expected `{expected_substr}` in `{err}`"
        );
    }

    let bool_err = u8::deserialize(ContentRefDeserializer::<ValueError>::new(&Content::Bool(true)))
        .expect_err("expected u8 deserialization error for Bool");
    assert!(bool_err.to_string().contains("boolean `true`"));
}

#[test]
fn test_content_visitor_all_methods() {
    let visitor = || ContentVisitor { value: PhantomData };

    assert!(matches!(
        visitor().visit_bool::<ValueError>(true),
        Ok(Content::Bool(true))
    ));
    assert!(matches!(
        visitor().visit_i8::<ValueError>(-1),
        Ok(Content::I8(-1))
    ));
    assert!(matches!(
        visitor().visit_i16::<ValueError>(-2),
        Ok(Content::I16(-2))
    ));
    assert!(matches!(
        visitor().visit_i32::<ValueError>(-3),
        Ok(Content::I32(-3))
    ));
    assert!(matches!(
        visitor().visit_i64::<ValueError>(-4),
        Ok(Content::I64(-4))
    ));
    assert!(matches!(
        visitor().visit_i128::<ValueError>(-5),
        Ok(Content::I128(v)) if *v == -5
    ));
    assert!(matches!(visitor().visit_u8::<ValueError>(1), Ok(Content::U8(1))));
    assert!(matches!(
        visitor().visit_u16::<ValueError>(2),
        Ok(Content::U16(2))
    ));
    assert!(matches!(
        visitor().visit_u32::<ValueError>(3),
        Ok(Content::U32(3))
    ));
    assert!(matches!(
        visitor().visit_u64::<ValueError>(4),
        Ok(Content::U64(4))
    ));
    assert!(matches!(
        visitor().visit_u128::<ValueError>(5),
        Ok(Content::U128(v)) if *v == 5
    ));
    assert!(
        matches!(visitor().visit_f32::<ValueError>(1.25), Ok(Content::F32(v)) if (v - 1.25).abs() < f32::EPSILON)
    );
    assert!(
        matches!(visitor().visit_f64::<ValueError>(2.5), Ok(Content::F64(v)) if (v - 2.5).abs() < f64::EPSILON)
    );
    assert!(matches!(
        visitor().visit_char::<ValueError>('z'),
        Ok(Content::Char('z'))
    ));
    assert!(matches!(visitor().visit_str::<ValueError>("hi"), Ok(Content::String(s)) if &*s == "hi"));
    assert!(matches!(
        visitor().visit_borrowed_str::<ValueError>("hi"),
        Ok(Content::Str("hi"))
    ));
    assert!(
        matches!(visitor().visit_string::<ValueError>("hi".to_owned()), Ok(Content::String(s)) if &*s == "hi")
    );
    assert!(matches!(visitor().visit_bytes::<ValueError>(b"ok"), Ok(Content::ByteBuf(b)) if &*b == b"ok"));
    assert!(matches!(
        visitor().visit_borrowed_bytes::<ValueError>(b"ok"),
        Ok(Content::Bytes(b"ok"))
    ));
    assert!(matches!(visitor().visit_byte_buf::<ValueError>(vec![9]), Ok(Content::ByteBuf(b)) if *b == [9]));
    assert!(matches!(visitor().visit_unit::<ValueError>(), Ok(Content::Unit)));
    assert!(matches!(visitor().visit_none::<ValueError>(), Ok(Content::None)));
    assert!(matches!(
        visitor().visit_some(ContentRefDeserializer::<ValueError>::new(&Content::U8(7))),
        Ok(Content::Some(inner)) if matches!(*inner, Content::U8(7))
    ));
    assert!(matches!(
        visitor().visit_newtype_struct(ContentRefDeserializer::<ValueError>::new(&Content::U8(8))),
        Ok(Content::Newtype(inner)) if matches!(*inner, Content::U8(8))
    ));

    // Expecting formatter
    let err: ValueError = de::Error::invalid_type(Unexpected::Enum, &visitor());
    assert!(err.to_string().contains("any value"));
}
