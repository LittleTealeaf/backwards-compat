//! Parsing, validation, and directional splitting of `#[serde(...)]` attributes.
//!
//! `backwards-compat` generates two shadow wire types for a versioned model:
//! - `__<T>ShadowWire`: owned type carrying `#[derive(Deserialize)]` (and optionally `JsonSchema`).
//! - `__<T>BorrowedWire`: borrowed type carrying `#[derive(Serialize)]` with `&'__wire` fields.
//!
//! Many Serde attributes are direction-specific (for example `default` and `alias` apply only to
//! deserialization, while `skip_serializing_if` and `serialize_with` apply only to serialization
//! and require dereferencing shims on `&'__wire` fields). This module parses `#[serde(...)]`
//! attributes once, rejects attributes that are fundamentally incompatible with
//! `#[backwards_compat]`, extracts container-level metadata, and splits forwarded attributes into
//! deserialize-side and serialize-side sets.

use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::punctuated::Punctuated;

/// Syntactic position of an item whose attributes are being inspected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttrLevel {
    /// A `struct` container.
    ContainerStruct,
    /// An `enum` container.
    ContainerEnum,
    /// An enum variant.
    Variant,
    /// A struct or enum-variant field.
    Field,
}

impl AttrLevel {
    /// Returns `true` if this level is either a `struct` or `enum` container.
    #[must_use]
    pub const fn is_container(self) -> bool {
        matches!(self, Self::ContainerStruct | Self::ContainerEnum)
    }
}

/// Extracted container-level `#[serde(...)]` metadata needed by code generation.
#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent container-level serde attribute flags"
)]
pub struct ContainerSerdeInfo {
    /// `true` if `#[serde(default)]` or `#[serde(default = "...")]` is present.
    pub has_default: bool,
    /// Function path from `#[serde(default = "...")]`, if specified.
    pub default_path: Option<syn::LitStr>,
    /// Type path from `#[serde(from = "...")]`, if specified.
    pub from_ty: Option<syn::LitStr>,
    /// Type path from `#[serde(try_from = "...")]`, if specified.
    pub try_from_ty: Option<syn::LitStr>,
    /// Type path from `#[serde(into = "...")]`, if specified.
    pub into_ty: Option<syn::LitStr>,
    /// `true` if `rename` applies to serialization (`rename = "..."` or `rename(serialize = "...")`).
    pub has_rename_ser: bool,
    /// `true` if `rename` applies to deserialization (`rename = "..."` or `rename(deserialize = "...")`).
    pub has_rename_de: bool,
    /// `true` if `#[serde(transparent)]` is present.
    pub is_transparent: bool,
    /// `true` if `#[serde(untagged)]` is present.
    pub is_untagged: bool,
    /// `true` if `#[serde(variant_identifier)]` or `#[serde(field_identifier)]` is present.
    pub is_identifier: bool,
    /// Tag field name and span from `#[serde(tag = "...")]`, if specified.
    pub tag_field: Option<(String, Span)>,
}

/// Custom serialization callback extracted from a field/variant attribute that requires a
/// dereferencing shim on `__<T>BorrowedWire`.
#[derive(Debug, Clone)]
pub enum SerdeShimKind {
    /// `#[serde(skip_serializing_if = "path")]`.
    SkipSerializingIf(syn::LitStr),
    /// `#[serde(serialize_with = "path")]`.
    SerializeWith(syn::LitStr),
    /// `#[serde(with = "module")]` (serialize side calls `module::serialize`).
    WithModule(syn::LitStr),
}

/// Result of directionally splitting attributes for `__<T>ShadowWire` (deserialize) and
/// `__<T>BorrowedWire` (serialize).
#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent directional serde attribute flags"
)]
pub struct SplitSerdeAttrs {
    /// Attributes forwarded to `__<T>ShadowWire`.
    pub de_attrs: Vec<syn::Attribute>,
    /// Attributes forwarded to `__<T>BorrowedWire`.
    pub ser_attrs: Vec<syn::Attribute>,
    /// Where predicates parsed from `#[serde(bound = "...")]` or
    /// `#[serde(bound(serialize = "..."))]` so generated deref shims can inherit user bounds.
    pub ser_bound_preds: Vec<syn::WherePredicate>,
    /// `true` if `skip` or `skip_serializing` is present.
    pub skip_ser: bool,
    /// `true` if `skip` or `skip_deserializing` is present.
    pub skip_de: bool,
    /// `true` if `#[serde(default)]` or `#[serde(default = "...")]` is present.
    pub has_default: bool,
    /// Function path from `#[serde(default = "...")]`, if specified.
    pub default_path: Option<syn::LitStr>,
    /// `true` if `deserialize_with` or `with` (when not `skip_de`) is present.
    pub has_de_with: bool,
    /// Extracted `skip_serializing_if = "path"` literal (omitted when `skip_ser` is set).
    pub skip_serializing_if: Option<syn::LitStr>,
    /// Extracted `serialize_with` or `with` shim specification (omitted when `skip_ser` is set).
    pub ser_with: Option<SerdeShimKind>,
}

impl SplitSerdeAttrs {
    /// Returns `true` if the field or variant is unconditionally skipped for both serialization
    /// and deserialization (e.g. `#[serde(skip)]`, or both `skip_serializing` and
    /// `skip_deserializing`).
    #[must_use]
    pub const fn is_fully_skipped(&self) -> bool {
        self.skip_ser && self.skip_de
    }
}

/// Parses all comma-separated `syn::Meta` entries inside a single `#[serde(...)]` attribute.
fn parse_serde_meta_list(attr: &syn::Attribute) -> syn::Result<Punctuated<syn::Meta, syn::Token![,]>> {
    attr.parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)
}

/// Extracts a string literal from a `key = "..."` meta item, returning a `syn::Error` if the
/// value is not a string literal.
fn extract_lit_str(nv: &syn::MetaNameValue) -> syn::Result<syn::LitStr> {
    if let syn::Expr::Lit(syn::ExprLit {
        lit: syn::Lit::Str(lit_str),
        ..
    }) = &nv.value
    {
        Ok(lit_str.clone())
    } else {
        Err(syn::Error::new_spanned(&nv.value, "expected a string literal"))
    }
}

/// Parses a `key(serialize = "...", deserialize = "...")` meta list.
fn parse_ser_de_pair(list: &syn::MetaList) -> syn::Result<(Option<syn::LitStr>, Option<syn::LitStr>)> {
    let mut ser = None;
    let mut de = None;
    list.parse_nested_meta(|meta| {
        if meta.path.is_ident("serialize") {
            let value: syn::LitStr = meta.value()?.parse()?;
            ser = Some(value);
            Ok(())
        } else if meta.path.is_ident("deserialize") {
            let value: syn::LitStr = meta.value()?.parse()?;
            de = Some(value);
            Ok(())
        } else {
            Err(meta.error("expected `serialize` or `deserialize`"))
        }
    })?;
    Ok((ser, de))
}

/// Parses a comma-separated list of `WherePredicate`s from a Serde `bound` string literal.
///
/// An empty string literal (`""`) is valid in Serde and yields zero predicates.
fn parse_bound_predicates(lit: &syn::LitStr) -> syn::Result<Vec<syn::WherePredicate>> {
    let parsed: Punctuated<syn::WherePredicate, syn::Token![,]> =
        lit.parse_with(Punctuated::<syn::WherePredicate, syn::Token![,]>::parse_terminated)?;
    Ok(parsed.into_iter().collect())
}

/// Returns `true` for non-`serde`, non-`schemars` attributes that should be forwarded to both
/// shadow wire types.
fn is_shared_forwarded_attr(attr: &syn::Attribute) -> bool {
    const SHARED_ATTRS: &[&str] = &["allow", "warn", "deny", "forbid", "cfg", "cfg_attr"];
    SHARED_ATTRS.iter().any(|&name| attr.path().is_ident(name))
}

/// Validates `#[serde(...)]` attributes for compatibility with `#[backwards_compat]`.
///
/// Rejects:
/// - `#[serde(remote = "...")]` on containers (suggests `#[backwards_compat(via = ProxyType)]`).
/// - `#[serde(getter = "...")]` on fields (only valid with `#[serde(remote = "...")]`; suggests
///   `#[backwards_compat(via = ProxyType)]`).
pub fn validate_serde_attrs(attrs: &[syn::Attribute], level: AttrLevel) -> syn::Result<()> {
    for attr in attrs {
        if !attr.path().is_ident("serde") {
            continue;
        }
        let metas = parse_serde_meta_list(attr)?;
        for meta in &metas {
            if level.is_container() && meta.path().is_ident("remote") {
                return Err(syn::Error::new_spanned(
                    meta,
                    "`#[serde(remote = \"...\")]` is incompatible with `#[backwards_compat]`; \
                     use `#[backwards_compat(via = ProxyType)]` instead",
                ));
            }
            if level == AttrLevel::Field && meta.path().is_ident("getter") {
                return Err(syn::Error::new_spanned(
                    meta,
                    "`#[serde(getter = \"...\")]` is only valid with `#[serde(remote = \"...\")]` \
                     and is incompatible with `#[backwards_compat]`; \
                     use `#[backwards_compat(via = ProxyType)]` instead",
                ));
            }
        }
    }
    Ok(())
}

/// Extracts container-level `#[serde(...)]` metadata from a struct or enum's attributes.
pub fn extract_container_serde_info(attrs: &[syn::Attribute]) -> syn::Result<ContainerSerdeInfo> {
    let mut info = ContainerSerdeInfo::default();

    for attr in attrs {
        if !attr.path().is_ident("serde") {
            continue;
        }
        let metas = parse_serde_meta_list(attr)?;
        for meta in &metas {
            let Some(ident) = meta.path().get_ident() else {
                continue;
            };
            match ident.to_string().as_str() {
                "default" => {
                    info.has_default = true;
                    if let syn::Meta::NameValue(nv) = meta {
                        info.default_path = Some(extract_lit_str(nv)?);
                    }
                }
                "from" => {
                    if let syn::Meta::NameValue(nv) = meta {
                        info.from_ty = Some(extract_lit_str(nv)?);
                    }
                }
                "try_from" => {
                    if let syn::Meta::NameValue(nv) = meta {
                        info.try_from_ty = Some(extract_lit_str(nv)?);
                    }
                }
                "into" => {
                    if let syn::Meta::NameValue(nv) = meta {
                        info.into_ty = Some(extract_lit_str(nv)?);
                    }
                }
                "rename" => match meta {
                    syn::Meta::NameValue(nv) => {
                        let _ = extract_lit_str(nv)?;
                        info.has_rename_ser = true;
                        info.has_rename_de = true;
                    }
                    syn::Meta::List(list) => {
                        let (ser, de) = parse_ser_de_pair(list)?;
                        if ser.is_some() {
                            info.has_rename_ser = true;
                        }
                        if de.is_some() {
                            info.has_rename_de = true;
                        }
                    }
                    syn::Meta::Path(_) => {}
                },
                "transparent" => {
                    info.is_transparent = true;
                }
                "untagged" => {
                    info.is_untagged = true;
                }
                "variant_identifier" | "field_identifier" => {
                    info.is_identifier = true;
                }
                "tag" => {
                    if let syn::Meta::NameValue(nv) = meta {
                        let lit = extract_lit_str(nv)?;
                        info.tag_field = Some((lit.value(), lit.span()));
                    }
                }
                _ => {}
            }
        }
    }

    Ok(info)
}

/// Validates and directionally splits attributes for `__<T>ShadowWire` (deserialize) and
/// `__<T>BorrowedWire` (serialize).
///
/// - Deserialize-only `#[serde(...)]` items are emitted only in `de_attrs`.
/// - Serialize-only `#[serde(...)]` items are emitted only in `ser_attrs` (or extracted into
///   `skip_serializing_if` / `ser_with` for deref-shim generation; container `into = "..."` is
///   dropped because serialization uses a manual `Serialize` impl).
/// - Splittable items (`rename`, `rename_all`, `rename_all_fields`, `bound`, `with`) are
///   decomposed cleanly across both sides, independent of attribute ordering.
/// - `allow`, `warn`, `deny`, `forbid`, `cfg`, and `cfg_attr` are forwarded to both sides.
/// - `schemars` attributes (when the `schemars` feature is enabled) are forwarded only to
///   `de_attrs` (`__<T>ShadowWire`).
pub fn split_serde_attrs(attrs: &[syn::Attribute], level: AttrLevel) -> syn::Result<SplitSerdeAttrs> {
    validate_serde_attrs(attrs, level)?;

    let mut result = SplitSerdeAttrs::default();

    // Pass 1: parse all `#[serde(...)]` attributes and detect `skip` / `skip_serializing` /
    // `skip_deserializing` upfront so attribute ordering (e.g. `with` before `skip_serializing`,
    // even across separate `#[serde(...)]` attributes) never causes spurious shims or attrs.
    let mut parsed_serde: Vec<Option<Punctuated<syn::Meta, syn::Token![,]>>> =
        Vec::with_capacity(attrs.len());
    for attr in attrs {
        if attr.path().is_ident("serde") {
            let metas = parse_serde_meta_list(attr)?;
            for meta in &metas {
                if let syn::Meta::Path(path) = meta {
                    if path.is_ident("skip") {
                        result.skip_ser = true;
                        result.skip_de = true;
                    } else if path.is_ident("skip_serializing") {
                        result.skip_ser = true;
                    } else if path.is_ident("skip_deserializing") {
                        result.skip_de = true;
                    }
                }
            }
            parsed_serde.push(Some(metas));
        } else {
            parsed_serde.push(None);
        }
    }

    // Pass 2: split each attribute into `de_attrs` and `ser_attrs`.
    for (attr, maybe_metas) in attrs.iter().zip(parsed_serde) {
        if let Some(metas) = maybe_metas {
            let mut de_items: Vec<TokenStream> = Vec::new();
            let mut ser_items: Vec<TokenStream> = Vec::new();

            for meta in metas {
                classify_serde_meta(meta, level, &mut result, &mut de_items, &mut ser_items)?;
            }

            if !de_items.is_empty() {
                result.de_attrs.push(syn::parse_quote!(#[serde(#(#de_items),*)]));
            }
            if !ser_items.is_empty() {
                result
                    .ser_attrs
                    .push(syn::parse_quote!(#[serde(#(#ser_items),*)]));
            }
            continue;
        }

        #[cfg(feature = "schemars")]
        if attr.path().is_ident("schemars") {
            result.de_attrs.push(attr.clone());
            continue;
        }

        if is_shared_forwarded_attr(attr) {
            result.de_attrs.push(attr.clone());
            result.ser_attrs.push(attr.clone());
        }
    }

    Ok(result)
}

/// Classifies a single `#[serde(...)]` meta item into deserialize-side tokens, serialize-side
/// tokens, and/or extracted shim metadata.
fn classify_serde_meta(
    meta: syn::Meta,
    level: AttrLevel,
    result: &mut SplitSerdeAttrs,
    de_items: &mut Vec<TokenStream>,
    ser_items: &mut Vec<TokenStream>,
) -> syn::Result<()> {
    let Some(ident) = meta.path().get_ident() else {
        de_items.push(quote!(#meta));
        ser_items.push(quote!(#meta));
        return Ok(());
    };

    match ident.to_string().as_str() {
        // `default` / `default = "path"` (deserialize-only).
        // On containers, `default = "path"` returns the target type rather than `__ShadowWire`,
        // so rewrite to bare `default` and let `shadow.rs` emit `impl Default for __ShadowWire`
        // calling `(#default_path)()`. On fields, preserve `default = "path"` verbatim.
        "default" => match &meta {
            syn::Meta::Path(_) => {
                result.has_default = true;
                de_items.push(quote!(#meta));
            }
            syn::Meta::NameValue(nv) => {
                let lit = extract_lit_str(nv)?;
                result.has_default = true;
                result.default_path = Some(lit);
                if level.is_container() {
                    de_items.push(quote!(default));
                } else {
                    de_items.push(quote!(#meta));
                }
            }
            syn::Meta::List(_) => {
                return Err(syn::Error::new_spanned(
                    meta,
                    "expected `default` or `default = \"...\"`",
                ));
            }
        },

        // Other deserialize-only attributes.
        "deserialize_with" => {
            if !result.skip_de {
                result.has_de_with = true;
            }
            de_items.push(quote!(#meta));
        }
        "alias"
        | "deny_unknown_fields"
        | "from"
        | "try_from"
        | "skip_deserializing"
        | "borrow"
        | "other"
        | "expecting"
        | "variant_identifier"
        | "field_identifier" => {
            de_items.push(quote!(#meta));
        }

        // Serialize-only attributes.
        "skip_serializing" => {
            ser_items.push(quote!(#meta));
        }
        "skip_serializing_if" => {
            if let syn::Meta::NameValue(ref nv) = meta {
                let lit = extract_lit_str(nv)?;
                if !result.skip_ser {
                    if result.skip_serializing_if.is_some() {
                        return Err(syn::Error::new_spanned(
                            meta,
                            "duplicate `skip_serializing_if` attribute",
                        ));
                    }
                    result.skip_serializing_if = Some(lit);
                }
            } else {
                return Err(syn::Error::new_spanned(
                    meta,
                    "expected `skip_serializing_if = \"...\"`",
                ));
            }
        }
        "serialize_with" => {
            if let syn::Meta::NameValue(ref nv) = meta {
                let lit = extract_lit_str(nv)?;
                if !result.skip_ser {
                    if result.ser_with.is_some() {
                        return Err(syn::Error::new_spanned(
                            meta,
                            "duplicate `serialize_with` or `with` attribute",
                        ));
                    }
                    result.ser_with = Some(SerdeShimKind::SerializeWith(lit));
                }
            } else {
                return Err(syn::Error::new_spanned(
                    meta,
                    "expected `serialize_with = \"...\"`",
                ));
            }
        }
        "into" => {
            // Container `into = "..."` is handled by a manual `Serialize` impl rather than
            // emitting `#[serde(into = "...")]` onto `__BorrowedWire`.
            if let syn::Meta::NameValue(ref nv) = meta {
                let _ = extract_lit_str(nv)?;
            } else {
                return Err(syn::Error::new_spanned(meta, "expected `into = \"...\"`"));
            }
        }

        // Splittable `rename` / `rename_all` / `rename_all_fields`.
        "rename" | "rename_all" | "rename_all_fields" => match &meta {
            syn::Meta::List(list) => {
                let (ser, de) = parse_ser_de_pair(list)?;
                if let Some(de_lit) = de {
                    de_items.push(quote!(#ident = #de_lit));
                }
                if let Some(ser_lit) = ser {
                    ser_items.push(quote!(#ident = #ser_lit));
                }
            }
            syn::Meta::NameValue(_) | syn::Meta::Path(_) => {
                de_items.push(quote!(#meta));
                ser_items.push(quote!(#meta));
            }
        },

        // Splittable `bound`.
        "bound" => match &meta {
            syn::Meta::NameValue(nv) => {
                let lit = extract_lit_str(nv)?;
                result.ser_bound_preds.extend(parse_bound_predicates(&lit)?);
                de_items.push(quote!(#meta));
                ser_items.push(quote!(#meta));
            }
            syn::Meta::List(list) => {
                let (ser, de) = parse_ser_de_pair(list)?;
                if let Some(de_lit) = de {
                    de_items.push(quote!(bound(deserialize = #de_lit)));
                }
                if let Some(ser_lit) = ser {
                    result.ser_bound_preds.extend(parse_bound_predicates(&ser_lit)?);
                    ser_items.push(quote!(bound(serialize = #ser_lit)));
                }
            }
            syn::Meta::Path(_) => {
                de_items.push(quote!(#meta));
                ser_items.push(quote!(#meta));
            }
        },

        // Splittable `with = "module"`.
        "with" => {
            if let syn::Meta::NameValue(ref nv) = meta {
                let lit = extract_lit_str(nv)?;
                if !result.skip_de {
                    result.has_de_with = true;
                    let de_path = format!("{}::deserialize", lit.value());
                    let de_lit = syn::LitStr::new(&de_path, lit.span());
                    de_items.push(quote!(deserialize_with = #de_lit));
                }
                if !result.skip_ser {
                    if result.ser_with.is_some() {
                        return Err(syn::Error::new_spanned(
                            meta,
                            "duplicate `serialize_with` or `with` attribute",
                        ));
                    }
                    result.ser_with = Some(SerdeShimKind::WithModule(lit));
                }
            } else {
                return Err(syn::Error::new_spanned(meta, "expected `with = \"...\"`"));
            }
        }

        // `tag = "..."` is serialize-only on structs in Serde, and shared on enums.
        "tag" if level == AttrLevel::ContainerStruct => {
            ser_items.push(quote!(#meta));
        }

        // Shared attributes (`skip`, `flatten`, `content`, `untagged`, `transparent`, `crate`,
        // plus any unrecognized serde meta items as a forward-compatible fallback).
        _ => {
            de_items.push(quote!(#meta));
            ser_items.push(quote!(#meta));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attrs_to_strings(attrs: &[syn::Attribute]) -> Vec<String> {
        attrs.iter().map(|a| quote!(#a).to_string()).collect()
    }

    #[test]
    fn validates_remote_on_container() {
        let input: syn::DeriveInput = syn::parse_quote! {
            #[serde(remote = "OtherType")]
            struct Foo {
                x: u32,
            }
        };
        let err = validate_serde_attrs(&input.attrs, AttrLevel::ContainerStruct)
            .expect_err("remote on container should fail");
        let msg = err.to_string();
        assert!(
            msg.contains("via = ProxyType"),
            "error should suggest via = ProxyType, got: {msg}"
        );
    }

    #[test]
    fn validates_getter_on_field() {
        let field: syn::Field = syn::parse_quote! {
            #[serde(getter = "Foo::x")]
            x: u32
        };
        let err =
            validate_serde_attrs(&field.attrs, AttrLevel::Field).expect_err("getter on field should fail");
        let msg = err.to_string();
        assert!(
            msg.contains("via = ProxyType"),
            "error should suggest via = ProxyType, got: {msg}"
        );
    }

    #[test]
    fn extracts_container_serde_info() {
        let input: syn::DeriveInput = syn::parse_quote! {
            #[serde(
                default = "make_default",
                from = "RawFoo",
                try_from = "TryRawFoo",
                into = "WireFoo",
                rename(serialize = "FooOut"),
                transparent,
                untagged,
                variant_identifier,
                tag = "kind"
            )]
            enum Foo {
                A,
            }
        };
        let info = extract_container_serde_info(&input.attrs).expect("container serde info should parse");
        assert!(info.has_default, "has_default should be true");
        assert_eq!(
            info.default_path.as_ref().map(syn::LitStr::value).as_deref(),
            Some("make_default"),
            "default_path should match"
        );
        assert_eq!(
            info.from_ty.as_ref().map(syn::LitStr::value).as_deref(),
            Some("RawFoo"),
            "from_ty should match"
        );
        assert_eq!(
            info.try_from_ty.as_ref().map(syn::LitStr::value).as_deref(),
            Some("TryRawFoo"),
            "try_from_ty should match"
        );
        assert_eq!(
            info.into_ty.as_ref().map(syn::LitStr::value).as_deref(),
            Some("WireFoo"),
            "into_ty should match"
        );
        assert!(info.has_rename_ser, "has_rename_ser should be true");
        assert!(!info.has_rename_de, "has_rename_de should be false");
        assert!(info.is_transparent, "is_transparent should be true");
        assert!(info.is_untagged, "is_untagged should be true");
        assert!(info.is_identifier, "is_identifier should be true");
        assert_eq!(
            info.tag_field.as_ref().map(|(name, _)| name.as_str()),
            Some("kind"),
            "tag_field should match"
        );
    }

    #[test]
    fn splits_directional_and_splittable_attrs() {
        let field: syn::Field = syn::parse_quote! {
            #[serde(
                default,
                alias = "old_name",
                rename(serialize = "out", deserialize = "in"),
                bound(serialize = "T: Clone", deserialize = "T: Default"),
                skip_serializing_if = "Option::is_none",
                crate = "my_serde"
            )]
            #[allow(dead_code)]
            x: Option<T>
        };
        let split =
            split_serde_attrs(&field.attrs, AttrLevel::Field).expect("split_serde_attrs should succeed");

        let de = attrs_to_strings(&split.de_attrs);
        let ser = attrs_to_strings(&split.ser_attrs);

        assert_eq!(de.len(), 2, "expected serde + allow on de_attrs: {de:?}");
        let de_first = de.first().expect("de_attrs should have first element");
        assert!(de_first.contains("default"), "de should have default: {de:?}");
        assert!(de_first.contains("alias"), "de should have alias: {de:?}");
        assert!(
            de_first.contains("rename = \"in\""),
            "de should have deserialize rename: {de:?}"
        );
        assert!(
            de_first.contains("bound (deserialize = \"T: Default\")"),
            "de should have deserialize bound: {de:?}"
        );
        assert!(
            de_first.contains("crate = \"my_serde\""),
            "de should keep crate: {de:?}"
        );

        assert_eq!(ser.len(), 2, "expected serde + allow on ser_attrs: {ser:?}");
        let ser_first = ser.first().expect("ser_attrs should have first element");
        assert!(
            !ser_first.contains("default"),
            "ser should not have default: {ser:?}"
        );
        assert!(
            !ser_first.contains("skip_serializing_if"),
            "ser should not have raw skip_serializing_if: {ser:?}"
        );
        assert!(
            ser_first.contains("rename = \"out\""),
            "ser should have serialize rename: {ser:?}"
        );
        assert!(
            ser_first.contains("bound (serialize = \"T: Clone\")"),
            "ser should have serialize bound: {ser:?}"
        );
        assert!(
            ser_first.contains("crate = \"my_serde\""),
            "ser should keep crate: {ser:?}"
        );

        assert_eq!(
            split.ser_bound_preds.len(),
            1,
            "should parse 1 serialize where predicate"
        );
        assert_eq!(
            split
                .skip_serializing_if
                .as_ref()
                .map(syn::LitStr::value)
                .as_deref(),
            Some("Option::is_none"),
            "skip_serializing_if should be extracted"
        );
    }

    #[test]
    fn handles_with_and_skip_ordering_across_attrs() {
        let field: syn::Field = syn::parse_quote! {
            #[serde(with = "my_mod")]
            #[serde(skip_serializing)]
            x: u32
        };
        let split =
            split_serde_attrs(&field.attrs, AttrLevel::Field).expect("split_serde_attrs should succeed");

        assert!(split.skip_ser, "skip_ser should be true");
        assert!(!split.skip_de, "skip_de should be false");
        assert!(
            split.ser_with.is_none(),
            "ser_with should be None when skip_serializing is present"
        );
        let de = attrs_to_strings(&split.de_attrs);
        assert_eq!(de.len(), 1, "expected 1 de attr: {de:?}");
        let de_first = de.first().expect("de_attrs should have first element");
        assert!(
            de_first.contains("deserialize_with = \"my_mod::deserialize\""),
            "de should rewrite with -> deserialize_with: {de:?}"
        );
    }

    #[test]
    fn tag_is_serialize_only_on_struct_and_shared_on_enum() {
        let s: syn::DeriveInput = syn::parse_quote! {
            #[serde(tag = "type", into = "Wire")]
            struct S { a: u32 }
        };
        let split_s =
            split_serde_attrs(&s.attrs, AttrLevel::ContainerStruct).expect("struct split should succeed");
        assert!(
            split_s.de_attrs.is_empty(),
            "struct tag and into should not emit de_attrs: {:?}",
            attrs_to_strings(&split_s.de_attrs)
        );
        let ser_s = attrs_to_strings(&split_s.ser_attrs);
        assert_eq!(ser_s.len(), 1, "struct should emit tag on ser_attrs: {ser_s:?}");
        let ser_first = ser_s.first().expect("ser_attrs should have first element");
        assert!(
            ser_first.contains("tag = \"type\""),
            "ser should have tag: {ser_s:?}"
        );
        assert!(!ser_first.contains("into"), "ser should not have into: {ser_s:?}");

        let e: syn::DeriveInput = syn::parse_quote! {
            #[serde(tag = "type")]
            enum E { A }
        };
        let split_e =
            split_serde_attrs(&e.attrs, AttrLevel::ContainerEnum).expect("enum split should succeed");
        assert_eq!(split_e.de_attrs.len(), 1, "enum should emit tag on de_attrs");
        assert_eq!(split_e.ser_attrs.len(), 1, "enum should emit tag on ser_attrs");
    }

    #[test]
    fn attr_level_is_container_classification() {
        assert!(AttrLevel::ContainerStruct.is_container());
        assert!(AttrLevel::ContainerEnum.is_container());
        assert!(!AttrLevel::Variant.is_container());
        assert!(!AttrLevel::Field.is_container());
    }

    #[test]
    fn validates_remote_on_enum_container() {
        let input: syn::DeriveInput = syn::parse_quote! {
            #[serde(remote = "OtherEnum")]
            enum Bar {
                A,
            }
        };
        let err = validate_serde_attrs(&input.attrs, AttrLevel::ContainerEnum)
            .expect_err("remote on enum container should fail");
        assert!(err.to_string().contains("via = ProxyType"));
    }

    #[test]
    fn extracts_bare_default_rename_variants_and_field_identifier() {
        let input: syn::DeriveInput = syn::parse_quote! {
            #[serde(default, rename = "Both", field_identifier)]
            struct BareDefault;
        };
        let info = extract_container_serde_info(&input.attrs).expect("should parse");
        assert!(info.has_default);
        assert!(info.default_path.is_none());
        assert!(info.has_rename_ser);
        assert!(info.has_rename_de);
        assert!(info.is_identifier);

        let de_only_rename: syn::DeriveInput = syn::parse_quote! {
            #[serde(rename(deserialize = "OnlyIn"))]
            struct DeRename;
        };
        let de_info = extract_container_serde_info(&de_only_rename.attrs).expect("should parse");
        assert!(!de_info.has_rename_ser);
        assert!(de_info.has_rename_de);
    }

    #[test]
    fn container_default_path_is_extracted_and_de_only() {
        let input: syn::DeriveInput = syn::parse_quote! {
            #[serde(default = "my_module::default_fn")]
            struct Config {
                a: u32,
            }
        };
        let info = extract_container_serde_info(&input.attrs).expect("should extract default path");
        assert!(info.has_default);
        assert_eq!(
            info.default_path.as_ref().map(syn::LitStr::value).as_deref(),
            Some("my_module::default_fn")
        );

        let split = split_serde_attrs(&input.attrs, AttrLevel::ContainerStruct).expect("should split");
        let de = attrs_to_strings(&split.de_attrs);
        assert_eq!(de.len(), 1, "expected 1 de attr: {de:?}");
        let de_first = de.first().expect("de_attrs should have first element");
        assert_eq!(
            de_first, "# [serde (default)]",
            "container default = \"path\" should be rewritten to bare default"
        );
        assert_eq!(split.ser_attrs.len(), 0, "default should not appear on ser_attrs");
    }

    #[test]
    fn field_default_path_is_preserved_verbatim() {
        let field: syn::Field = syn::parse_quote! {
            #[serde(default = "field_default_fn")]
            x: u32
        };
        let split = split_serde_attrs(&field.attrs, AttrLevel::Field).expect("should split");
        let de = attrs_to_strings(&split.de_attrs);
        assert_eq!(de.len(), 1, "expected 1 de attr: {de:?}");
        let de_first = de.first().expect("de_attrs should have first element");
        assert!(
            de_first.contains("default = \"field_default_fn\""),
            "field default = \"path\" should be preserved verbatim: {de_first}"
        );
        assert!(
            split.ser_attrs.is_empty(),
            "field default should not appear on ser_attrs"
        );
    }

    #[test]
    fn rejects_invalid_default_and_duplicate_ser_shims() {
        let bad_default: syn::Field = syn::parse_quote! {
            #[serde(default(foo))]
            x: u32
        };
        assert!(
            split_serde_attrs(&bad_default.attrs, AttrLevel::Field).is_err(),
            "list-style default(...) should fail"
        );

        let dup_skip_if: syn::Field = syn::parse_quote! {
            #[serde(skip_serializing_if = "a", skip_serializing_if = "b")]
            x: u32
        };
        assert!(
            split_serde_attrs(&dup_skip_if.attrs, AttrLevel::Field).is_err(),
            "duplicate skip_serializing_if should fail"
        );

        let dup_ser_with: syn::Field = syn::parse_quote! {
            #[serde(serialize_with = "a", with = "b")]
            x: u32
        };
        assert!(
            split_serde_attrs(&dup_ser_with.attrs, AttrLevel::Field).is_err(),
            "duplicate serialize_with / with should fail"
        );
    }

    #[test]
    fn handles_empty_bound_and_multiple_bound_predicates() {
        let empty_bound: syn::DeriveInput = syn::parse_quote! {
            #[serde(bound = "")]
            struct EmptyBound<T>(T);
        };
        let split_empty = split_serde_attrs(&empty_bound.attrs, AttrLevel::ContainerStruct)
            .expect("empty bound string should be valid");
        assert!(
            split_empty.ser_bound_preds.is_empty(),
            "empty bound should yield zero predicates"
        );
        let empty_de = attrs_to_strings(&split_empty.de_attrs);
        let empty_ser = attrs_to_strings(&split_empty.ser_attrs);
        assert_eq!(empty_de.len(), 1);
        assert_eq!(empty_ser.len(), 1);
        assert!(
            empty_de
                .first()
                .expect("de_attrs should have first element")
                .contains("bound = \"\"")
        );
        assert!(
            empty_ser
                .first()
                .expect("ser_attrs should have first element")
                .contains("bound = \"\"")
        );

        let multi_bound: syn::DeriveInput = syn::parse_quote! {
            #[serde(bound(serialize = "A: Trait1, B: Trait2", deserialize = "A: DeTrait"))]
            struct MultiBound<A, B>(A, B);
        };
        let split_multi = split_serde_attrs(&multi_bound.attrs, AttrLevel::ContainerStruct)
            .expect("multiple comma-separated predicates should parse");
        assert_eq!(
            split_multi.ser_bound_preds.len(),
            2,
            "expected 2 serialize predicates, got: {:?}",
            split_multi.ser_bound_preds
        );
        let de = attrs_to_strings(&split_multi.de_attrs);
        let ser = attrs_to_strings(&split_multi.ser_attrs);
        assert!(
            de.first()
                .expect("de_attrs should have first element")
                .contains("bound (deserialize = \"A: DeTrait\")")
        );
        assert!(
            ser.first()
                .expect("ser_attrs should have first element")
                .contains("bound (serialize = \"A: Trait1, B: Trait2\")")
        );
    }

    #[test]
    fn handles_with_and_skip_deserializing() {
        let field: syn::Field = syn::parse_quote! {
            #[serde(with = "custom_codec")]
            #[serde(skip_deserializing)]
            x: u32
        };
        let split = split_serde_attrs(&field.attrs, AttrLevel::Field)
            .expect("with + skip_deserializing should succeed");

        assert!(split.skip_de, "skip_de should be true");
        assert!(!split.skip_ser, "skip_ser should be false");

        let de = attrs_to_strings(&split.de_attrs);
        assert_eq!(
            de.len(),
            1,
            "expected only skip_deserializing on de_attrs: {de:?}"
        );
        let de_first = de.first().expect("de_attrs should have first element");
        assert!(de_first.contains("skip_deserializing"));
        assert!(
            !de_first.contains("deserialize_with"),
            "deserialize_with must not be emitted when skip_deserializing is set: {de:?}"
        );

        assert!(
            split.ser_attrs.is_empty(),
            "ser_attrs should be empty (with is extracted into ser_with)"
        );
        match split.ser_with {
            Some(SerdeShimKind::WithModule(lit)) => assert_eq!(lit.value(), "custom_codec"),
            other => panic!("expected WithModule(\"custom_codec\"), got: {other:?}"),
        }
    }

    #[test]
    fn handles_skip_suppressing_serialize_with_and_skip_serializing_if() {
        let field: syn::Field = syn::parse_quote! {
            #[serde(serialize_with = "ser_fn", skip_serializing_if = "is_empty", skip)]
            x: String
        };
        let split = split_serde_attrs(&field.attrs, AttrLevel::Field).expect("should succeed");
        assert!(split.skip_ser);
        assert!(split.skip_de);
        assert!(split.ser_with.is_none());
        assert!(split.skip_serializing_if.is_none());
        assert!(
            attrs_to_strings(&split.de_attrs)
                .first()
                .expect("de_attrs should have first element")
                .contains("skip")
        );
        assert!(
            attrs_to_strings(&split.ser_attrs)
                .first()
                .expect("ser_attrs should have first element")
                .contains("skip")
        );
    }

    #[test]
    fn extracts_serialize_with_when_not_skipped() {
        let field: syn::Field = syn::parse_quote! {
            #[serde(serialize_with = "my_ser")]
            x: u32
        };
        let split = split_serde_attrs(&field.attrs, AttrLevel::Field).expect("should succeed");
        assert_eq!(split.de_attrs.len(), 0);
        assert_eq!(split.ser_attrs.len(), 0);
        match split.ser_with {
            Some(SerdeShimKind::SerializeWith(lit)) => assert_eq!(lit.value(), "my_ser"),
            other => panic!("expected SerializeWith(\"my_ser\"), got: {other:?}"),
        }
    }

    #[test]
    fn splits_rename_all_and_rename_all_fields() {
        let input: syn::DeriveInput = syn::parse_quote! {
            #[serde(
                rename_all(serialize = "camelCase", deserialize = "snake_case"),
                rename_all_fields(serialize = "SCREAMING_SNAKE_CASE", deserialize = "kebab-case")
            )]
            enum E {
                Variant { field_one: u32 },
            }
        };
        let split = split_serde_attrs(&input.attrs, AttrLevel::ContainerEnum)
            .expect("rename_all split should succeed");
        let de = attrs_to_strings(&split.de_attrs);
        let ser = attrs_to_strings(&split.ser_attrs);
        let de_first = de.first().expect("de_attrs should have first element");
        let ser_first = ser.first().expect("ser_attrs should have first element");
        assert!(de_first.contains("rename_all = \"snake_case\""));
        assert!(de_first.contains("rename_all_fields = \"kebab-case\""));
        assert!(ser_first.contains("rename_all = \"camelCase\""));
        assert!(ser_first.contains("rename_all_fields = \"SCREAMING_SNAKE_CASE\""));
    }

    #[test]
    fn forwards_unrecognized_serde_attrs_to_both_and_filters_non_serde_attrs() {
        let field: syn::Field = syn::parse_quote! {
            #[serde(future_attr = "val", custom_flag)]
            #[cfg(feature = "std")]
            #[doc = "field doc"]
            x: u32
        };
        let split = split_serde_attrs(&field.attrs, AttrLevel::Field).expect("should succeed");
        let de = attrs_to_strings(&split.de_attrs);
        let ser = attrs_to_strings(&split.ser_attrs);

        assert_eq!(de.len(), 2, "expected serde + cfg on de_attrs: {de:?}");
        assert_eq!(ser.len(), 2, "expected serde + cfg on ser_attrs: {ser:?}");
        let de_first = de.first().expect("de_attrs should have first element");
        let de_second = de.get(1).expect("de_attrs should have second element");
        let ser_first = ser.first().expect("ser_attrs should have first element");
        let ser_second = ser.get(1).expect("ser_attrs should have second element");
        assert!(de_first.contains("future_attr = \"val\""));
        assert!(de_first.contains("custom_flag"));
        assert!(ser_first.contains("future_attr = \"val\""));
        assert!(ser_first.contains("custom_flag"));
        assert!(de_second.contains("cfg (feature = \"std\")"));
        assert!(ser_second.contains("cfg (feature = \"std\")"));
    }

    #[test]
    fn forwards_schemars_attrs_only_to_de_attrs_when_enabled() {
        let field: syn::Field = syn::parse_quote! {
            #[schemars(description = "A count")]
            x: u32
        };
        let split = split_serde_attrs(&field.attrs, AttrLevel::Field).expect("should succeed");
        assert!(
            split.ser_attrs.is_empty(),
            "schemars attrs must never be forwarded to ser_attrs"
        );
        #[cfg(feature = "schemars")]
        {
            let de = attrs_to_strings(&split.de_attrs);
            assert_eq!(de.len(), 1, "schemars attr should be forwarded to de_attrs");
            assert!(
                de.first()
                    .expect("de_attrs should have first element")
                    .contains("schemars")
            );
        }
        #[cfg(not(feature = "schemars"))]
        {
            assert!(
                split.de_attrs.is_empty(),
                "schemars attr should not be forwarded when schemars feature is disabled"
            );
        }
    }

    #[test]
    fn rejects_malformed_serde_meta_values() {
        let cases: Vec<syn::Field> = vec![
            syn::parse_quote! { #[serde(skip_serializing_if)] x: u32 },
            syn::parse_quote! { #[serde(serialize_with)] x: u32 },
            syn::parse_quote! { #[serde(with)] x: u32 },
            syn::parse_quote! { #[serde(into)] x: u32 },
            syn::parse_quote! { #[serde(rename(unknown = "x"))] x: u32 },
            syn::parse_quote! { #[serde(bound = 123)] x: u32 },
        ];
        for field in cases {
            assert!(
                split_serde_attrs(&field.attrs, AttrLevel::Field).is_err(),
                "expected error for malformed attr: {:?}",
                attrs_to_strings(&field.attrs)
            );
        }
    }
}
