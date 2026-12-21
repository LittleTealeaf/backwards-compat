use std::collections::HashSet;

use proc_macro2::{Spacing, TokenStream, TokenTree};
use quote::{format_ident, quote};

use crate::field;
use crate::serde_attr::{
    AttrLevel, ContainerSerdeInfo, SerdeShimKind, SplitSerdeAttrs, extract_container_serde_info,
    split_serde_attrs,
};
#[cfg(feature = "schemars")]
use crate::{field_has_schemars_with, schemars_attrs_have_crate};

/// Internal-tagging specification for embedding the version tag directly in `__<T>BorrowedWire`.
#[derive(Debug, Clone, Copy)]
pub struct InternalTagSpec<'a> {
    /// Wire field name of the internal version tag (e.g. `"version"` or `"schema"`).
    pub tag_field: &'a str,
    /// `true` for string tags (`&'static str`), `false` for integer tags (`u64`).
    pub is_string_tag: bool,
}

/// Configuration flags controlling which shadow wire types and derives are emitted.
#[derive(Debug, Clone, Copy)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent shadow wire generation flags"
)]
pub struct ShadowWireOptions<'a> {
    /// Whether to emit the borrowed shadow type (`__<T>BorrowedWire`) for `Serialize`.
    pub serialize: bool,
    /// Whether to emit `Deserialize` support and `From` conversion for `__<T>ShadowWire`.
    pub deserialize: bool,
    /// Whether to emit `JsonSchema` support on `__<T>ShadowWire` (when the `schemars` feature is enabled).
    pub derive_json_schema: bool,
    /// When set for an internally-tagged named struct, embeds the version tag as the first field
    /// of `__<T>BorrowedWire` so serialization bypasses `FlatStructSerializer`.
    pub internal_tag: Option<InternalTagSpec<'a>>,
}

/// Strips any `r#` raw-identifier prefix so Serde wire names match the user-written identifier.
fn clean_ident_name(ident: &syn::Ident) -> String {
    let raw = ident.to_string();
    raw.strip_prefix("r#").unwrap_or(&raw).to_owned()
}

/// Clones `base` (or starts a fresh `where` clause) and appends `extra` predicates.
fn extend_where_clause(
    base: Option<&syn::WhereClause>,
    extra: impl IntoIterator<Item = syn::WherePredicate>,
) -> syn::WhereClause {
    let mut clause = base.cloned().unwrap_or_else(|| syn::parse_quote!(where));
    clause.predicates.extend(extra);
    clause
}

/// Collects all identifier and lifetime names referenced in `stream`.
fn collect_token_refs(stream: TokenStream, idents: &mut HashSet<String>, lifetimes: &mut HashSet<String>) {
    let mut iter = stream.into_iter().peekable();
    while let Some(tt) = iter.next() {
        match tt {
            TokenTree::Punct(p) if p.as_char() == '\'' && p.spacing() == Spacing::Joint => {
                if let Some(TokenTree::Ident(id)) = iter.peek() {
                    lifetimes.insert(id.to_string());
                    let _ = iter.next();
                }
            }
            TokenTree::Ident(id) => {
                idents.insert(id.to_string());
            }
            TokenTree::Group(g) => {
                collect_token_refs(g.stream(), idents, lifetimes);
            }
            TokenTree::Punct(_) | TokenTree::Literal(_) => {}
        }
    }
}

/// Builds the scoped generic parameter list and `where` clause for a `__BorrowedWire` deref shim.
///
/// Only includes `'__wire` plus the container generic parameters actually referenced by
/// `field_types` (transitively through param bounds), so unused container generics never cause
/// type-inference errors at the Serde call site.
fn build_shim_generics_and_where(
    container_generics: &syn::Generics,
    field_types: &[&syn::Type],
    extra_where_preds: &[&[syn::WherePredicate]],
    include_serializer: bool,
) -> (TokenStream, TokenStream) {
    let mut used_idents = HashSet::new();
    let mut used_lifetimes = HashSet::new();
    for ty in field_types {
        collect_token_refs(quote!(#ty), &mut used_idents, &mut used_lifetimes);
    }

    // Transitively include any container generic params referenced in bounds of already-used params.
    loop {
        let prev_count = used_idents.len() + used_lifetimes.len();
        for param in &container_generics.params {
            match param {
                syn::GenericParam::Lifetime(lp)
                    if used_lifetimes.contains(&lp.lifetime.ident.to_string()) =>
                {
                    let bounds = &lp.bounds;
                    collect_token_refs(quote!(#bounds), &mut used_idents, &mut used_lifetimes);
                }
                syn::GenericParam::Type(tp) if used_idents.contains(&tp.ident.to_string()) => {
                    let bounds = &tp.bounds;
                    collect_token_refs(quote!(#bounds), &mut used_idents, &mut used_lifetimes);
                }
                syn::GenericParam::Const(cp) if used_idents.contains(&cp.ident.to_string()) => {
                    let ty = &cp.ty;
                    collect_token_refs(quote!(#ty), &mut used_idents, &mut used_lifetimes);
                }
                syn::GenericParam::Lifetime(_) | syn::GenericParam::Type(_) | syn::GenericParam::Const(_) => {
                }
            }
        }
        if used_idents.len() + used_lifetimes.len() == prev_count {
            break;
        }
    }

    let wire_lifetime: syn::Lifetime = syn::parse_quote!('__wire);
    let mut shim_params: Vec<TokenStream> = vec![quote!('__wire)];
    let mut excluded_idents = HashSet::new();
    let mut excluded_lifetimes = HashSet::new();

    for param in &container_generics.params {
        match param {
            syn::GenericParam::Lifetime(lp) => {
                let name = lp.lifetime.ident.to_string();
                if used_lifetimes.contains(&name) {
                    let mut cloned = lp.clone();
                    cloned.bounds.push(wire_lifetime.clone());
                    shim_params.push(quote!(#cloned));
                } else {
                    excluded_lifetimes.insert(name);
                }
            }
            syn::GenericParam::Type(tp) => {
                let name = tp.ident.to_string();
                if used_idents.contains(&name) {
                    let mut cloned = tp.clone();
                    cloned.default = None;
                    cloned
                        .bounds
                        .push(syn::TypeParamBound::Lifetime(wire_lifetime.clone()));
                    shim_params.push(quote!(#cloned));
                } else {
                    excluded_idents.insert(name);
                }
            }
            syn::GenericParam::Const(cp) => {
                let name = cp.ident.to_string();
                if used_idents.contains(&name) {
                    let mut cloned = cp.clone();
                    cloned.default = None;
                    shim_params.push(quote!(#cloned));
                } else {
                    excluded_idents.insert(name);
                }
            }
        }
    }

    if include_serializer {
        shim_params.push(quote!(__BcS: ::serde::Serializer));
    }

    let mut kept_preds: Vec<&syn::WherePredicate> = Vec::new();
    let mut consider_pred = |pred| {
        let mut p_idents = HashSet::new();
        let mut p_lifetimes = HashSet::new();
        collect_token_refs(quote!(#pred), &mut p_idents, &mut p_lifetimes);
        if p_idents.is_disjoint(&excluded_idents) && p_lifetimes.is_disjoint(&excluded_lifetimes) {
            kept_preds.push(pred);
        }
    };
    if let Some(ref wc) = container_generics.where_clause {
        for pred in &wc.predicates {
            consider_pred(pred);
        }
    }
    for slice in extra_where_preds {
        for pred in *slice {
            consider_pred(pred);
        }
    }

    let generics_tokens = quote!(<#(#shim_params),*>);
    let where_tokens = if kept_preds.is_empty() {
        TokenStream::new()
    } else {
        quote!(where #(#kept_preds),*)
    };

    (generics_tokens, where_tokens)
}

/// Resolves a `SerializeWith` or `WithModule` shim spec into its target callable path and string.
fn resolve_ser_with_path(kind: &SerdeShimKind) -> syn::Result<(syn::ExprPath, String)> {
    match kind {
        SerdeShimKind::SerializeWith(lit) | SerdeShimKind::SkipSerializingIf(lit) => {
            let path: syn::ExprPath = lit.parse()?;
            Ok((path, lit.value()))
        }
        SerdeShimKind::WithModule(lit) => {
            let full = format!("{}::serialize", lit.value());
            let path: syn::ExprPath =
                syn::parse_str(&full).map_err(|err| syn::Error::new(lit.span(), err))?;
            Ok((path, full))
        }
    }
}

/// Emits an `#[inline(always)]` deref-shim function for a field-level `skip_serializing_if`,
/// `serialize_with`, or `with` attribute on `__<T>BorrowedWire`.
fn emit_field_shim(
    kind: &SerdeShimKind,
    shim_ident: &syn::Ident,
    field_ty: &syn::Type,
    field_cfg_attrs: &[syn::Attribute],
    container_generics: &syn::Generics,
    extra_where_preds: &[&[syn::WherePredicate]],
) -> syn::Result<(syn::Attribute, TokenStream)> {
    let shim_name = shim_ident.to_string();
    let (target_path, _) = resolve_ser_with_path(kind)?;

    match kind {
        SerdeShimKind::SkipSerializingIf(_) => {
            let (shim_generics, shim_where) =
                build_shim_generics_and_where(container_generics, &[field_ty], extra_where_preds, false);
            let fn_tokens = quote! {
                #(#field_cfg_attrs)*
                #[allow(non_snake_case, dead_code)]
                #[inline(always)]
                fn #shim_ident #shim_generics(__v: &&'__wire #field_ty) -> bool #shim_where {
                    (#target_path)(*__v)
                }
            };
            Ok((
                syn::parse_quote!(#[serde(skip_serializing_if = #shim_name)]),
                fn_tokens,
            ))
        }
        SerdeShimKind::SerializeWith(_) | SerdeShimKind::WithModule(_) => {
            let (shim_generics, shim_where) =
                build_shim_generics_and_where(container_generics, &[field_ty], extra_where_preds, true);
            let fn_tokens = quote! {
                #(#field_cfg_attrs)*
                #[allow(non_snake_case, dead_code)]
                #[inline(always)]
                fn #shim_ident #shim_generics(
                    __v: &&'__wire #field_ty,
                    __s: __BcS,
                ) -> ::core::result::Result<__BcS::Ok, __BcS::Error> #shim_where {
                    (#target_path)(*__v, __s)
                }
            };
            Ok((
                syn::parse_quote!(#[serde(serialize_with = #shim_name)]),
                fn_tokens,
            ))
        }
    }
}

/// Emits an `#[inline(always)]` deref-shim function for a variant-level `serialize_with` or
/// `with` attribute on `__<T>BorrowedWire`.
///
/// Unit variants have no fields to dereference, so the target path is forwarded directly as
/// `#[serde(serialize_with = "...")]` without generating a helper function.
fn emit_variant_ser_with_shim(
    kind: &SerdeShimKind,
    shim_ident: &syn::Ident,
    variant: &syn::Variant,
    variant_cfg_attrs: &[syn::Attribute],
    container_generics: &syn::Generics,
    extra_where_preds: &[&[syn::WherePredicate]],
) -> syn::Result<(syn::Attribute, Option<TokenStream>)> {
    let (target_path, target_path_str) = resolve_ser_with_path(kind)?;

    if matches!(variant.fields, syn::Fields::Unit) {
        return Ok((
            syn::parse_quote!(#[serde(serialize_with = #target_path_str)]),
            None,
        ));
    }

    let call_site = proc_macro2::Span::call_site();
    let field_types: Vec<&syn::Type> = variant.fields.iter().map(|f| &f.ty).collect();
    let param_idents: Vec<syn::Ident> = (0..field_types.len())
        .map(|i| format_ident!("__f{i}", span = call_site))
        .collect();

    let (shim_generics, shim_where) =
        build_shim_generics_and_where(container_generics, &field_types, extra_where_preds, true);
    let shim_name = shim_ident.to_string();

    let fn_tokens = quote! {
        #(#variant_cfg_attrs)*
        #[allow(non_snake_case, dead_code)]
        #[inline(always)]
        fn #shim_ident #shim_generics(
            #(#param_idents: &&'__wire #field_types,)*
            __s: __BcS,
        ) -> ::core::result::Result<__BcS::Ok, __BcS::Error> #shim_where {
            (#target_path)(#(*#param_idents,)* __s)
        }
    };

    Ok((
        syn::parse_quote!(#[serde(serialize_with = #shim_name)]),
        Some(fn_tokens),
    ))
}

/// Extracts `#[cfg(...)]` attributes from `attrs`.
fn extract_cfg_attrs(attrs: &[syn::Attribute]) -> Vec<syn::Attribute> {
    attrs
        .iter()
        .filter(|a| a.path().is_ident("cfg"))
        .cloned()
        .collect()
}

/// Returns `true` if `attrs` contains at least one `#[cfg(...)]` attribute.
fn has_cfg_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|a| a.path().is_ident("cfg"))
}

/// Produces the initializer expression for an omitted `#[serde(skip)]` field inside
/// `From<__ShadowWire> for Target`.
fn skipped_field_init_expr(f_split: &SplitSerdeAttrs) -> syn::Result<TokenStream> {
    if let Some(ref default_lit) = f_split.default_path {
        let path: syn::ExprPath = default_lit.parse()?;
        Ok(quote!((#path)()))
    } else {
        Ok(quote!(::core::default::Default::default()))
    }
}

/// Checks whether removing skipped fields leaves any container type or lifetime parameter
/// unreferenced in the unconditionally-present kept fields, and if so returns a zero-sized
/// `PhantomData` field type that uses all orphaned parameters without imposing trait bounds.
fn orphaned_generic_phantom_ty(
    generics: &syn::Generics,
    kept_field_types: &[(&syn::Type, bool)],
) -> Option<TokenStream> {
    if generics.params.is_empty() {
        return None;
    }

    let mut used_idents = HashSet::new();
    let mut used_lifetimes = HashSet::new();
    for &(ty, has_cfg) in kept_field_types {
        if !has_cfg {
            collect_token_refs(quote!(#ty), &mut used_idents, &mut used_lifetimes);
        }
    }

    let mut phantom_elems: Vec<TokenStream> = Vec::new();
    for param in &generics.params {
        match param {
            syn::GenericParam::Lifetime(lp) => {
                let lt = &lp.lifetime;
                if !used_lifetimes.contains(&lt.ident.to_string()) {
                    phantom_elems.push(quote!(&#lt ()));
                }
            }
            syn::GenericParam::Type(tp) => {
                let ident = &tp.ident;
                if !used_idents.contains(&ident.to_string()) {
                    phantom_elems.push(quote!(*const #ident));
                }
            }
            // Rust permits unused `const` generic parameters on structs and enums without PhantomData.
            syn::GenericParam::Const(_) => {}
        }
    }

    if phantom_elems.is_empty() {
        None
    } else {
        Some(quote!(::core::marker::PhantomData<fn() -> (#(#phantom_elems,)*)>))
    }
}

/// Picks a collision-free identifier for a synthetic `PhantomData` field on a named shadow struct.
fn unique_phantom_ident(named: &syn::FieldsNamed) -> syn::Ident {
    let call_site = proc_macro2::Span::call_site();
    let mut name = String::from("__bc_phantom");
    while named
        .named
        .iter()
        .any(|f| f.ident.as_ref().is_some_and(|id| id == name.as_str()))
    {
        name.push('_');
    }
    format_ident!("{name}", span = call_site)
}

/// Determines which struct fields can be completely omitted from `__<T>ShadowWire` (`for_de = true`)
/// or `__<T>BorrowedWire` (`for_de = false`) while preserving exact Serde wire format and semantics.
fn compute_struct_field_omissions(
    fields: &syn::Fields,
    field_splits: &[SplitSerdeAttrs],
    container_info: &ContainerSerdeInfo,
    generics: &syn::Generics,
    for_de: bool,
) -> Vec<bool> {
    if for_de && (container_info.from_ty.is_some() || container_info.try_from_ty.is_some()) {
        return vec![false; field_splits.len()];
    }

    let mut omitted: Vec<bool> = field_splits
        .iter()
        .map(|f_split| {
            f_split.is_fully_skipped() && (!for_de || !container_info.has_default || f_split.has_default)
        })
        .collect();

    if !omitted.iter().any(|&o| o) {
        return omitted;
    }

    if let syn::Fields::Unnamed(unnamed) = fields {
        let total = unnamed.unnamed.len();
        let kept = omitted.iter().filter(|&&o| !o).count();

        // Preserve Serde's syntactic Style classification for non-transparent tuple structs:
        // - 1-field tuple struct is `Style::Newtype`; omitting its only field would turn it into `()`.
        // - >=2-field tuple struct is `Style::Tuple`; omitting down to 1 field would turn it into
        //   `Style::Newtype`, changing `[x]` to `x` on the wire.
        if !container_info.is_transparent && ((total == 1 && kept == 0) || (total >= 2 && kept == 1)) {
            omitted.fill(false);
            return omitted;
        }

        // Tuple structs cannot carry a synthetic named `PhantomData` field, so keep skipped fields
        // if omitting them would orphan any container type or lifetime parameter (E0392).
        if !generics.params.is_empty() {
            let kept_types: Vec<(&syn::Type, bool)> = unnamed
                .unnamed
                .iter()
                .zip(&omitted)
                .filter_map(|(f, &is_omitted)| (!is_omitted).then_some((&f.ty, has_cfg_attr(&f.attrs))))
                .collect();
            if orphaned_generic_phantom_ty(generics, &kept_types).is_some() {
                omitted.fill(false);
            }
        }
    }

    omitted
}

/// Returns `true` when a 1-field tuple enum variant has its sole field omitted, collapsing to a
/// unit variant in the shadow enum (matching `serde_derive`'s `effective_style`).
fn is_unnamed_variant_collapsed_to_unit(variant: &syn::Variant, omitted: &[bool]) -> bool {
    matches!(
        &variant.fields,
        syn::Fields::Unnamed(u) if u.unnamed.len() == 1 && omitted.first().copied().unwrap_or(false)
    )
}

/// Determines which enum-variant fields can be completely omitted from `__<T>ShadowWire`
/// (`for_de = true`) or `__<T>BorrowedWire` (`for_de = false`).
fn compute_enum_field_omissions(
    item_enum: &syn::ItemEnum,
    variant_splits: &[SplitSerdeAttrs],
    variant_field_splits: &[Vec<SplitSerdeAttrs>],
    container_info: &ContainerSerdeInfo,
    for_de: bool,
) -> Vec<Vec<bool>> {
    if for_de && (container_info.from_ty.is_some() || container_info.try_from_ty.is_some()) {
        return variant_field_splits
            .iter()
            .map(|fs| vec![false; fs.len()])
            .collect();
    }

    let mut omitted: Vec<Vec<bool>> = item_enum
        .variants
        .iter()
        .zip(variant_splits)
        .zip(variant_field_splits)
        .map(|((variant, v_split), f_splits)| {
            // Variant-level custom `serialize_with` / `deserialize_with` / `with` receives all
            // variant fields directly, so do not omit fields on that variant.
            if (for_de && v_split.has_de_with) || (!for_de && v_split.ser_with.is_some()) {
                return vec![false; f_splits.len()];
            }

            let mut mask: Vec<bool> = f_splits
                .iter()
                .map(|f_split| {
                    f_split.is_fully_skipped()
                        && (!for_de || !container_info.has_default || f_split.has_default)
                })
                .collect();

            if let syn::Fields::Unnamed(unnamed) = &variant.fields {
                let total = unnamed.unnamed.len();
                let kept = mask.iter().filter(|&&o| !o).count();
                // Do not turn a multi-field tuple variant into a 1-field newtype variant,
                // and do not collapse a 1-field tuple variant whose sole field is #[cfg]-gated.
                if (total >= 2 && kept == 1)
                    || (total == 1
                        && kept == 0
                        && unnamed.unnamed.first().is_some_and(|f| has_cfg_attr(&f.attrs)))
                {
                    mask.fill(false);
                }
            }

            mask
        })
        .collect();

    if !item_enum.generics.params.is_empty() && omitted.iter().flatten().any(|&o| o) {
        let mut kept_types: Vec<(&syn::Type, bool)> = Vec::new();
        for (variant, v_omitted) in item_enum.variants.iter().zip(&omitted) {
            let v_has_cfg = has_cfg_attr(&variant.attrs);
            for (field, &is_omitted) in variant.fields.iter().zip(v_omitted) {
                if !is_omitted {
                    kept_types.push((&field.ty, v_has_cfg || has_cfg_attr(&field.attrs)));
                }
            }
        }
        // Enums cannot carry a synthetic top-level `PhantomData` field without adding a variant,
        // so fall back to keeping skipped fields if omitting them would orphan a generic param.
        if orphaned_generic_phantom_ty(&item_enum.generics, &kept_types).is_some() {
            for mask in &mut omitted {
                mask.fill(false);
            }
        }
    }

    omitted
}

/// Builds an expression moving kept fields of a struct value (`val_ident`) into `shadow_ident`.
fn move_struct_target_to_shadow(
    item_struct: &syn::ItemStruct,
    shadow_ident: &syn::Ident,
    val_ident: &syn::Ident,
    omitted_de: &[bool],
    phantom_ident: Option<&syn::Ident>,
) -> TokenStream {
    match &item_struct.fields {
        syn::Fields::Named(named) => {
            let mut entries: Vec<TokenStream> = named
                .named
                .iter()
                .zip(omitted_de)
                .filter(|&(_, &is_omitted)| !is_omitted)
                .map(|(f, _)| {
                    let f_ident = f
                        .ident
                        .as_ref()
                        .expect("named struct field must have an identifier");
                    let cfg_attrs = extract_cfg_attrs(&f.attrs);
                    quote! { #(#cfg_attrs)* #f_ident: #val_ident.#f_ident }
                })
                .collect();
            if let Some(p_ident) = phantom_ident {
                entries.push(quote! { #p_ident: ::core::marker::PhantomData });
            }
            quote! { #shadow_ident { #(#entries,)* } }
        }
        syn::Fields::Unnamed(unnamed) => {
            let entries = unnamed
                .unnamed
                .iter()
                .enumerate()
                .zip(omitted_de)
                .filter(|&(_, &is_omitted)| !is_omitted)
                .map(|((i, f), _)| {
                    let idx = syn::Index::from(i);
                    let cfg_attrs = extract_cfg_attrs(&f.attrs);
                    quote! { #(#cfg_attrs)* #val_ident.#idx }
                });
            quote! { #shadow_ident ( #(#entries,)* ) }
        }
        syn::Fields::Unit => quote! { #shadow_ident },
    }
}

/// Builds an expression moving an enum value (`val_ident`) of `target_ident` into `shadow_ident`.
fn move_enum_target_to_shadow(
    item_enum: &syn::ItemEnum,
    target_ident: &syn::Ident,
    shadow_ident: &syn::Ident,
    val_ident: &syn::Ident,
    omitted_de: &[Vec<bool>],
) -> TokenStream {
    if item_enum.variants.is_empty() {
        return quote! { match #val_ident {} };
    }
    let call_site = proc_macro2::Span::call_site();
    let arms = item_enum.variants.iter().zip(omitted_de).map(|(variant, v_omitted)| {
        let v_ident = &variant.ident;
        let v_cfg = extract_cfg_attrs(&variant.attrs);
        match &variant.fields {
            syn::Fields::Unit => quote! {
                #(#v_cfg)*
                #target_ident::#v_ident => #shadow_ident::#v_ident
            },
            syn::Fields::Unnamed(unnamed) => {
                if is_unnamed_variant_collapsed_to_unit(variant, v_omitted) {
                    return quote! {
                        #(#v_cfg)*
                        #target_ident::#v_ident(_) => #shadow_ident::#v_ident
                    };
                }
                let mut pat_elems = Vec::with_capacity(unnamed.unnamed.len());
                let mut out_elems = Vec::new();
                for (i, &is_omitted) in v_omitted.iter().enumerate() {
                    if is_omitted {
                        pat_elems.push(quote!(_));
                    } else {
                        let b = format_ident!("__f{i}", span = call_site);
                        pat_elems.push(quote!(#b));
                        out_elems.push(b);
                    }
                }
                quote! {
                    #(#v_cfg)*
                    #target_ident::#v_ident(#(#pat_elems),*) => #shadow_ident::#v_ident(#(#out_elems),*)
                }
            }
            syn::Fields::Named(named) => {
                let any_omitted = v_omitted.iter().any(|&o| o);
                let field_pats = named
                    .named
                    .iter()
                    .zip(v_omitted)
                    .filter(|&(_, &is_omitted)| !is_omitted)
                    .map(|(f, _)| {
                        let f_ident = f
                            .ident
                            .as_ref()
                            .expect("named enum variant field must have an identifier");
                        let f_cfg = extract_cfg_attrs(&f.attrs);
                        quote! { #(#f_cfg)* #f_ident }
                    });
                let field_inits = named
                    .named
                    .iter()
                    .zip(v_omitted)
                    .filter(|&(_, &is_omitted)| !is_omitted)
                    .map(|(f, _)| {
                        let f_ident = f
                            .ident
                            .as_ref()
                            .expect("named enum variant field must have an identifier");
                        let f_cfg = extract_cfg_attrs(&f.attrs);
                        quote! { #(#f_cfg)* #f_ident }
                    });
                let rest = if any_omitted { quote!(..) } else { TokenStream::new() };
                quote! {
                    #(#v_cfg)*
                    #target_ident::#v_ident { #(#field_pats,)* #rest } => #shadow_ident::#v_ident { #(#field_inits,)* }
                }
            }
        }
    });
    quote! {
        match #val_ident {
            #(#arms,)*
        }
    }
}

/// Emits `From<FromTy>` and/or `TryFrom<TryFromTy>` impls on `#shadow_ident` delegating to
/// `#target_ident` when `#[serde(from = "...")]` or `#[serde(try_from = "...")]` is present.
fn emit_container_from_try_from_impls(
    container_info: &ContainerSerdeInfo,
    generics: &syn::Generics,
    target_ident: &syn::Ident,
    shadow_ident: &syn::Ident,
    move_val_to_shadow: &TokenStream,
) -> syn::Result<TokenStream> {
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    let mut tokens = TokenStream::new();

    if let Some(ref from_lit) = container_info.from_ty {
        let from_ty: syn::Type = from_lit.parse()?;
        let from_where = extend_where_clause(
            where_clause,
            [syn::parse_quote!(#target_ident #ty_generics: ::core::convert::From<#from_ty>)],
        );
        tokens.extend(quote! {
            impl #impl_generics ::core::convert::From<#from_ty> for #shadow_ident #ty_generics #from_where {
                fn from(__raw: #from_ty) -> Self {
                    let __val: #target_ident #ty_generics =
                        <#target_ident #ty_generics as ::core::convert::From<#from_ty>>::from(__raw);
                    #move_val_to_shadow
                }
            }
        });
    }

    if let Some(ref try_from_lit) = container_info.try_from_ty {
        let try_from_ty: syn::Type = try_from_lit.parse()?;
        let try_from_where = extend_where_clause(
            where_clause,
            [syn::parse_quote!(#target_ident #ty_generics: ::core::convert::TryFrom<#try_from_ty>)],
        );
        tokens.extend(quote! {
            impl #impl_generics ::core::convert::TryFrom<#try_from_ty> for #shadow_ident #ty_generics #try_from_where {
                type Error = <#target_ident #ty_generics as ::core::convert::TryFrom<#try_from_ty>>::Error;

                fn try_from(__raw: #try_from_ty) -> ::core::result::Result<Self, Self::Error> {
                    let __val: #target_ident #ty_generics =
                        <#target_ident #ty_generics as ::core::convert::TryFrom<#try_from_ty>>::try_from(__raw)?;
                    ::core::result::Result::Ok(#move_val_to_shadow)
                }
            }
        });
    }

    Ok(tokens)
}

/// Emits a manual `Serialize` wrapper `#borrowed_ident(&'__wire #target_ident)` for containers
/// annotated with `#[serde(into = "IntoTy")]`.
fn emit_into_borrowed_wire(
    into_lit: &syn::LitStr,
    generics: &syn::Generics,
    target_ident: &syn::Ident,
    borrowed_ident: &syn::Ident,
    container_ser_bound_preds: &[syn::WherePredicate],
) -> syn::Result<(TokenStream, TokenStream, TokenStream)> {
    let into_ty: syn::Type = into_lit.parse()?;
    let (_, ty_generics, _) = generics.split_for_impl();
    let (borrowed_generics, ty_in_helper) = build_borrowed_generics(generics, borrowed_ident);
    let (borrowed_impl_generics, borrowed_ty_generics, borrowed_where_clause) =
        borrowed_generics.split_for_impl();

    let mut extra_preds: Vec<syn::WherePredicate> = vec![
        syn::parse_quote!(#target_ident #ty_generics: ::core::clone::Clone + ::core::convert::Into<#into_ty>),
        syn::parse_quote!(#into_ty: ::serde::Serialize),
    ];
    extra_preds.extend(container_ser_bound_preds.iter().cloned());
    let into_where = extend_where_clause(borrowed_where_clause, extra_preds);

    let def = quote! {
        #[allow(non_camel_case_types, dead_code, missing_debug_implementations)]
        #[doc(hidden)]
        struct #borrowed_ident #borrowed_impl_generics (&'__wire #target_ident #ty_generics) #borrowed_where_clause;

        impl #borrowed_impl_generics ::serde::Serialize for #borrowed_ident #borrowed_ty_generics #into_where {
            fn serialize<__BcS: ::serde::Serializer>(
                &self,
                __serializer: __BcS,
            ) -> ::core::result::Result<__BcS::Ok, __BcS::Error> {
                let __into_val: #into_ty =
                    <#target_ident #ty_generics as ::core::convert::Into<#into_ty>>::into(
                        ::core::clone::Clone::clone(self.0),
                    );
                ::serde::Serialize::serialize(&__into_val, __serializer)
            }
        }
    };
    let construct = quote!(#borrowed_ident(self));
    Ok((def, construct, ty_in_helper))
}

fn build_owned_shadow_attrs(
    opts: ShadowWireOptions<'_>,
    de_attrs: &[syn::Attribute],
) -> (TokenStream, TokenStream) {
    #[cfg(not(feature = "schemars"))]
    let _ = de_attrs;

    let mut derives: Vec<TokenStream> = Vec::with_capacity(2);
    if opts.deserialize {
        derives.push(quote!(::serde::Deserialize));
    }

    #[cfg(feature = "schemars")]
    let schemars_crate_attr = if opts.derive_json_schema {
        derives.push(quote!(::backwards_compat::__private::schemars::JsonSchema));
        if schemars_attrs_have_crate(de_attrs) {
            TokenStream::new()
        } else {
            quote!(#[schemars(crate = "::backwards_compat::__private::schemars")])
        }
    } else {
        TokenStream::new()
    };

    #[cfg(not(feature = "schemars"))]
    let schemars_crate_attr = TokenStream::new();

    let derive_attr = if derives.is_empty() {
        TokenStream::new()
    } else {
        quote!(#[derive(#(#derives),*)])
    };

    (derive_attr, schemars_crate_attr)
}

pub struct BuiltShadowWire {
    pub shadow_ident: syn::Ident,
    pub borrowed_ident: syn::Ident,
    pub borrowed_ty_in_helper: TokenStream,
    pub construct_borrowed: TokenStream,
    pub shadow_tokens: TokenStream,
    pub is_unit_struct: bool,
    pub direct_internal_tag: bool,
}

pub fn build_borrowed_generics(
    generics: &syn::Generics,
    borrowed_ident: &syn::Ident,
) -> (syn::Generics, TokenStream) {
    let mut borrowed_generics = generics.clone();
    let wire_lifetime: syn::Lifetime = syn::parse_quote!('__wire);
    let wire_lifetime_param: syn::GenericParam = syn::parse_quote!('__wire);
    borrowed_generics.params.insert(0, wire_lifetime_param);
    for param in &mut borrowed_generics.params {
        match param {
            syn::GenericParam::Type(type_param) => {
                type_param
                    .bounds
                    .push(syn::TypeParamBound::Lifetime(wire_lifetime.clone()));
            }
            syn::GenericParam::Lifetime(lifetime_def) => {
                if lifetime_def.lifetime != wire_lifetime {
                    lifetime_def.bounds.push(wire_lifetime.clone());
                }
            }
            syn::GenericParam::Const(_) => {}
        }
    }

    let mut borrowed_args = syn::punctuated::Punctuated::<syn::GenericArgument, syn::Token![,]>::new();
    borrowed_args.push(syn::GenericArgument::Lifetime(syn::parse_quote!('__a)));
    for param in &generics.params {
        match param {
            syn::GenericParam::Type(tp) => {
                let ident = &tp.ident;
                borrowed_args.push(syn::GenericArgument::Type(syn::parse_quote!(#ident)));
            }
            syn::GenericParam::Lifetime(lp) => {
                let lifetime = &lp.lifetime;
                borrowed_args.push(syn::GenericArgument::Lifetime(lifetime.clone()));
            }
            syn::GenericParam::Const(cp) => {
                let ident = &cp.ident;
                borrowed_args.push(syn::GenericArgument::Const(syn::parse_quote!(#ident)));
            }
        }
    }

    let ty_in_helper = quote!(#borrowed_ident<#borrowed_args>);
    (borrowed_generics, ty_in_helper)
}

pub fn should_mark_transparent(item_struct: &syn::ItemStruct) -> bool {
    let syn::Fields::Unnamed(ref unnamed) = item_struct.fields else {
        return false;
    };
    if unnamed.unnamed.len() != 1 {
        return false;
    }
    if item_struct.attrs.iter().any(|attr| attr.path().is_ident("serde")) {
        return false;
    }
    if let Some(field) = unnamed.unnamed.first() {
        for attr in &field.attrs {
            if attr.path().is_ident("serde") {
                let mut has_skip = false;
                let _ = attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("skip")
                        || meta.path.is_ident("skip_serializing")
                        || meta.path.is_ident("skip_deserializing")
                    {
                        has_skip = true;
                    }
                    Ok(())
                });
                if has_skip {
                    return false;
                }
            }
        }
    }
    true
}

/// Applies field-level deref shims (`skip_serializing_if`, `serialize_with`, `with`) onto
/// `field_attrs` for `__<T>BorrowedWire`, pushing any generated shim functions into `shim_defs`.
#[allow(
    clippy::too_many_arguments,
    reason = "internal helper threading per-field shim generation context"
)]
fn apply_field_borrowed_shims(
    field_split: &SplitSerdeAttrs,
    field: &syn::Field,
    has_field_compat: bool,
    shim_suffix: &str,
    container_generics: &syn::Generics,
    extra_where_preds: &[&[syn::WherePredicate]],
    field_attrs: &mut Vec<syn::Attribute>,
    shim_defs: &mut Vec<TokenStream>,
) -> syn::Result<()> {
    let call_site = proc_macro2::Span::call_site();
    let field_cfg_attrs = extract_cfg_attrs(&field.attrs);

    if let Some(ref skip_lit) = field_split.skip_serializing_if {
        let shim_ident = format_ident!("__bc_skip_if_{shim_suffix}", span = call_site);
        let kind = SerdeShimKind::SkipSerializingIf(skip_lit.clone());
        let (attr, fn_tokens) = emit_field_shim(
            &kind,
            &shim_ident,
            &field.ty,
            &field_cfg_attrs,
            container_generics,
            extra_where_preds,
        )?;
        field_attrs.push(attr);
        shim_defs.push(fn_tokens);
    }

    if !has_field_compat && let Some(ref ser_with) = field_split.ser_with {
        let shim_ident = format_ident!("__bc_ser_with_{shim_suffix}", span = call_site);
        let (attr, fn_tokens) = emit_field_shim(
            ser_with,
            &shim_ident,
            &field.ty,
            &field_cfg_attrs,
            container_generics,
            extra_where_preds,
        )?;
        field_attrs.push(attr);
        shim_defs.push(fn_tokens);
    }

    Ok(())
}

/// Clones `field` for `__<T>ShadowWire`, replacing its attributes with `f_split.de_attrs`,
/// attaching any field-level `#[backwards_compat]` `deserialize_with` / `schemars(with)` hooks,
/// and respanning named field identifiers to `call_site_span`.
fn build_owned_shadow_field(
    field: &syn::Field,
    f_split: &SplitSerdeAttrs,
    spec: Option<&field::FieldCompatSpec>,
    opts: ShadowWireOptions<'_>,
    call_site_span: proc_macro2::Span,
) -> syn::Field {
    let mut shadow_field = field.clone();
    shadow_field.attrs.clone_from(&f_split.de_attrs);
    if let Some(spec) = spec {
        if opts.deserialize {
            let de_with = format!("{}::deserialize", spec.helper_ident);
            shadow_field
                .attrs
                .push(syn::parse_quote!(#[serde(deserialize_with = #de_with)]));
        }
        #[cfg(feature = "schemars")]
        if opts.derive_json_schema && !field_has_schemars_with(&shadow_field.attrs) {
            let schema_ty_str = spec.schema_helper_ty_str();
            shadow_field
                .attrs
                .push(syn::parse_quote!(#[schemars(with = #schema_ty_str)]));
        }
    }
    if let Some(ref mut ident) = shadow_field.ident {
        ident.set_span(call_site_span);
    }
    shadow_field
}

pub fn build_struct_shadow_wire(
    item_struct: &syn::ItemStruct,
    field_specs: &[field::FieldCompatSpec],
    opts: ShadowWireOptions<'_>,
) -> syn::Result<BuiltShadowWire> {
    let emit_owned = opts.deserialize || (cfg!(feature = "schemars") && opts.derive_json_schema);

    let call_site_span = proc_macro2::Span::call_site();
    let target_ident = &item_struct.ident;
    let shadow_ident = format_ident!("__{target_ident}ShadowWire", span = call_site_span);
    let borrowed_ident = format_ident!("__{target_ident}BorrowedWire", span = call_site_span);
    let find_spec = |idx: usize| {
        field_specs
            .iter()
            .find(|s| s.variant_idx.is_none() && s.field_idx == idx)
    };

    let generics = &item_struct.generics;
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    let semi = &item_struct.semi_token;

    let container_info = extract_container_serde_info(&item_struct.attrs)?;
    let container_split = split_serde_attrs(&item_struct.attrs, AttrLevel::ContainerStruct)?;
    let field_splits: Vec<SplitSerdeAttrs> = item_struct
        .fields
        .iter()
        .map(|f| split_serde_attrs(&f.attrs, AttrLevel::Field))
        .collect::<syn::Result<_>>()?;

    let auto_transparent = should_mark_transparent(item_struct);
    let transparent_attr = if auto_transparent {
        quote!(#[serde(transparent)])
    } else {
        TokenStream::new()
    };

    let clean_name = clean_ident_name(target_ident);
    let can_default_rename = !container_info.is_transparent
        && !container_info.is_untagged
        && !container_info.is_identifier
        && !auto_transparent;

    let default_de_rename_attr = if can_default_rename && !container_info.has_rename_de {
        quote!(#[serde(rename = #clean_name)])
    } else {
        TokenStream::new()
    };
    let default_ser_rename_attr =
        if can_default_rename && !container_info.has_rename_ser && container_info.into_ty.is_none() {
            quote!(#[serde(rename = #clean_name)])
        } else {
            TokenStream::new()
        };

    let omitted_de = compute_struct_field_omissions(
        &item_struct.fields,
        &field_splits,
        &container_info,
        generics,
        true,
    );
    let omitted_ser = compute_struct_field_omissions(
        &item_struct.fields,
        &field_splits,
        &container_info,
        generics,
        false,
    );

    let (owned_struct_def, from_impls) = if emit_owned {
        let mut shadow_fields = item_struct.fields.clone();
        let mut owned_phantom_ident: Option<syn::Ident> = None;

        match &mut shadow_fields {
            syn::Fields::Named(named) => {
                let mut kept = syn::punctuated::Punctuated::new();
                let mut kept_types: Vec<(&syn::Type, bool)> = Vec::new();
                for (idx, ((field, f_split), &is_omitted)) in item_struct
                    .fields
                    .iter()
                    .zip(&field_splits)
                    .zip(&omitted_de)
                    .enumerate()
                {
                    if is_omitted {
                        continue;
                    }
                    kept_types.push((&field.ty, has_cfg_attr(&field.attrs)));
                    kept.push(build_owned_shadow_field(
                        field,
                        f_split,
                        find_spec(idx),
                        opts,
                        call_site_span,
                    ));
                }
                if omitted_de.iter().any(|&o| o)
                    && let Some(phantom_ty) = orphaned_generic_phantom_ty(generics, &kept_types)
                {
                    let p_ident = unique_phantom_ident(named);
                    let phantom_field: syn::Field = syn::parse_quote_spanned! { call_site_span =>
                        #[serde(skip)]
                        #p_ident: #phantom_ty
                    };
                    kept.push(phantom_field);
                    owned_phantom_ident = Some(p_ident);
                }
                named.named = kept;
            }
            syn::Fields::Unnamed(unnamed) => {
                let mut kept = syn::punctuated::Punctuated::new();
                for (idx, ((field, f_split), &is_omitted)) in item_struct
                    .fields
                    .iter()
                    .zip(&field_splits)
                    .zip(&omitted_de)
                    .enumerate()
                {
                    if is_omitted {
                        continue;
                    }
                    kept.push(build_owned_shadow_field(
                        field,
                        f_split,
                        find_spec(idx),
                        opts,
                        call_site_span,
                    ));
                }
                unnamed.unnamed = kept;
            }
            syn::Fields::Unit => {}
        }

        let (shadow_derive_attr, shadow_schemars_crate_attr) =
            build_owned_shadow_attrs(opts, &container_split.de_attrs);
        let container_de_attrs = &container_split.de_attrs;

        let owned_def = quote! {
            #[allow(non_camel_case_types, dead_code, missing_debug_implementations)]
            #[doc(hidden)]
            #shadow_derive_attr
            #shadow_schemars_crate_attr
            #transparent_attr
            #default_de_rename_attr
            #(#container_de_attrs)*
            struct #shadow_ident #generics #shadow_fields #semi
        };

        let mut extra_impls = TokenStream::new();
        if opts.deserialize {
            let any_kept = omitted_de.iter().any(|&o| !o);
            let param_ident = if any_kept {
                format_ident!("val", span = call_site_span)
            } else {
                format_ident!("_val", span = call_site_span)
            };

            let from_shadow_to_target = match &item_struct.fields {
                syn::Fields::Named(named) => {
                    let mut entries = Vec::with_capacity(named.named.len());
                    for ((f, f_split), &is_omitted) in named.named.iter().zip(&field_splits).zip(&omitted_de)
                    {
                        let f_ident = f
                            .ident
                            .as_ref()
                            .expect("named struct field must have an identifier");
                        let mut clean_f_ident = f_ident.clone();
                        clean_f_ident.set_span(call_site_span);
                        let cfg_attrs = extract_cfg_attrs(&f.attrs);
                        if is_omitted {
                            let init = skipped_field_init_expr(f_split)?;
                            entries.push(quote! { #(#cfg_attrs)* #clean_f_ident: #init });
                        } else {
                            entries
                                .push(quote! { #(#cfg_attrs)* #clean_f_ident: #param_ident.#clean_f_ident });
                        }
                    }
                    quote! {
                        impl #impl_generics ::core::convert::From<#shadow_ident #ty_generics> for #target_ident #ty_generics #where_clause {
                            fn from(#param_ident: #shadow_ident #ty_generics) -> Self {
                                Self { #(#entries,)* }
                            }
                        }
                    }
                }
                syn::Fields::Unnamed(unnamed) => {
                    let mut entries = Vec::with_capacity(unnamed.unnamed.len());
                    let mut shadow_idx: usize = 0;
                    for ((f, f_split), &is_omitted) in
                        unnamed.unnamed.iter().zip(&field_splits).zip(&omitted_de)
                    {
                        let cfg_attrs = extract_cfg_attrs(&f.attrs);
                        if is_omitted {
                            let init = skipped_field_init_expr(f_split)?;
                            entries.push(quote! { #(#cfg_attrs)* #init });
                        } else {
                            let idx = syn::Index::from(shadow_idx);
                            shadow_idx += 1;
                            entries.push(quote! { #(#cfg_attrs)* #param_ident.#idx });
                        }
                    }
                    quote! {
                        impl #impl_generics ::core::convert::From<#shadow_ident #ty_generics> for #target_ident #ty_generics #where_clause {
                            fn from(#param_ident: #shadow_ident #ty_generics) -> Self {
                                Self ( #(#entries,)* )
                            }
                        }
                    }
                }
                syn::Fields::Unit => {
                    quote! {
                        impl #impl_generics ::core::convert::From<#shadow_ident #ty_generics> for #target_ident #ty_generics #where_clause {
                            fn from(_val: #shadow_ident #ty_generics) -> Self {
                                Self
                            }
                        }
                    }
                }
            };
            extra_impls.extend(from_shadow_to_target);

            let val_ident = format_ident!("__val", span = call_site_span);
            let move_to_shadow = move_struct_target_to_shadow(
                item_struct,
                &shadow_ident,
                &val_ident,
                &omitted_de,
                owned_phantom_ident.as_ref(),
            );

            if let Some(ref default_path_lit) = container_info.default_path {
                let user_path: syn::ExprPath = default_path_lit.parse()?;
                extra_impls.extend(quote! {
                    impl #impl_generics ::core::default::Default for #shadow_ident #ty_generics #where_clause {
                        fn default() -> Self {
                            let #val_ident: #target_ident #ty_generics = (#user_path)();
                            #move_to_shadow
                        }
                    }
                });
            } else if container_info.has_default {
                let default_where = extend_where_clause(
                    where_clause,
                    [syn::parse_quote!(#target_ident #ty_generics: ::core::default::Default)],
                );
                extra_impls.extend(quote! {
                    impl #impl_generics ::core::default::Default for #shadow_ident #ty_generics #default_where {
                        fn default() -> Self {
                            let #val_ident: #target_ident #ty_generics =
                                <#target_ident #ty_generics as ::core::default::Default>::default();
                            #move_to_shadow
                        }
                    }
                });
            }

            extra_impls.extend(emit_container_from_try_from_impls(
                &container_info,
                generics,
                target_ident,
                &shadow_ident,
                &move_to_shadow,
            )?);
        }

        (owned_def, extra_impls)
    } else {
        (TokenStream::new(), TokenStream::new())
    };

    let has_borrowed_fields = omitted_ser.iter().any(|&o| !o);
    let mut shim_defs: Vec<TokenStream> = Vec::new();
    let container_ser_attrs = &container_split.ser_attrs;

    let (borrowed_struct_def, construct_borrowed, borrowed_ty_in_helper, direct_internal_tag) = if !opts
        .serialize
    {
        (TokenStream::new(), TokenStream::new(), TokenStream::new(), false)
    } else if let Some(ref into_lit) = container_info.into_ty {
        let (def, construct, ty_in_helper) = emit_into_borrowed_wire(
            into_lit,
            generics,
            target_ident,
            &borrowed_ident,
            &container_split.ser_bound_preds,
        )?;
        (def, construct, ty_in_helper, false)
    } else {
        let (borrowed_generics_opt, ty_in_helper) = if has_borrowed_fields {
            let (bg, ty) = build_borrowed_generics(generics, &borrowed_ident);
            (Some(bg), ty)
        } else {
            (None, quote!(#borrowed_ident #ty_generics))
        };
        let (borrowed_impl_generics, borrowed_where_clause) = borrowed_generics_opt.as_ref().map_or_else(
            || (quote!(#impl_generics), quote!(#where_clause)),
            |bg| {
                let (ig, _, wc) = bg.split_for_impl();
                (quote!(#ig), quote!(#wc))
            },
        );

        match &item_struct.fields {
            syn::Fields::Named(named) => {
                let mut borrowed_named = Vec::new();
                let mut field_inits = Vec::new();
                let mut kept_types: Vec<(&syn::Type, bool)> = Vec::new();
                let can_embed_tag = opts.internal_tag.is_some()
                    && !container_info.is_transparent
                    && container_info.into_ty.is_none()
                    && container_info.tag_field.is_none()
                    && !named.named.iter().any(|f| {
                        f.ident
                            .as_ref()
                            .is_some_and(|id| id == "__bc_internal_version_tag")
                    });

                let (tag_field_def, tag_field_init) =
                    if can_embed_tag && let Some(tag_spec) = opts.internal_tag {
                        let tag_field = tag_spec.tag_field;
                        let tag_ty = if tag_spec.is_string_tag {
                            quote!(&'static str)
                        } else {
                            quote!(u64)
                        };
                        (
                            quote! {
                                #[serde(rename = #tag_field)]
                                __bc_internal_version_tag: #tag_ty,
                            },
                            quote! {
                                __bc_internal_version_tag: __bc_tag,
                            },
                        )
                    } else {
                        (TokenStream::new(), TokenStream::new())
                    };

                for (i, ((f, f_split), &is_omitted)) in named
                    .named
                    .iter()
                    .zip(&field_splits)
                    .zip(&omitted_ser)
                    .enumerate()
                {
                    if is_omitted {
                        continue;
                    }
                    let mut field_attrs = f_split.ser_attrs.clone();
                    let spec = find_spec(i);
                    if let Some(spec) = spec {
                        let ser_with = format!("{}::serialize_ref", spec.helper_ident);
                        field_attrs.push(syn::parse_quote!(#[serde(serialize_with = #ser_with)]));
                    }
                    let shim_suffix = format!("{i}");
                    apply_field_borrowed_shims(
                        f_split,
                        f,
                        spec.is_some(),
                        &shim_suffix,
                        generics,
                        &[&container_split.ser_bound_preds, &f_split.ser_bound_preds],
                        &mut field_attrs,
                        &mut shim_defs,
                    )?;
                    let field_ident = f
                        .ident
                        .as_ref()
                        .expect("named struct field must have an identifier");
                    let mut borrowed_field_ident = field_ident.clone();
                    borrowed_field_ident.set_span(call_site_span);
                    let field_ty = &f.ty;
                    let f_cfg = extract_cfg_attrs(&f.attrs);
                    kept_types.push((field_ty, has_cfg_attr(&f.attrs)));
                    borrowed_named.push(quote! {
                        #(#field_attrs)*
                        #borrowed_field_ident: &'__wire #field_ty
                    });
                    field_inits.push(quote! {
                        #(#f_cfg)*
                        #borrowed_field_ident: &self.#borrowed_field_ident
                    });
                }
                if omitted_ser.iter().any(|&o| o)
                    && let Some(phantom_ty) = orphaned_generic_phantom_ty(generics, &kept_types)
                {
                    let p_ident = unique_phantom_ident(named);
                    borrowed_named.push(quote! {
                        #[serde(skip)]
                        #p_ident: #phantom_ty
                    });
                    field_inits.push(quote! {
                        #p_ident: ::core::marker::PhantomData
                    });
                }
                let s_def = quote! {
                    #[allow(non_camel_case_types, dead_code, missing_debug_implementations)]
                    #[doc(hidden)]
                    #[derive(::serde::Serialize)]
                    #default_ser_rename_attr
                    #(#container_ser_attrs)*
                    struct #borrowed_ident #borrowed_impl_generics #borrowed_where_clause {
                        #tag_field_def
                        #(#borrowed_named,)*
                    }
                };
                let c_borrowed = quote! {
                    #borrowed_ident {
                        #tag_field_init
                        #(#field_inits,)*
                    }
                };
                (s_def, c_borrowed, ty_in_helper, can_embed_tag)
            }
            syn::Fields::Unnamed(unnamed) => {
                let mut borrowed_unnamed = Vec::new();
                let mut field_inits = Vec::new();
                for (i, ((f, f_split), &is_omitted)) in unnamed
                    .unnamed
                    .iter()
                    .zip(&field_splits)
                    .zip(&omitted_ser)
                    .enumerate()
                {
                    if is_omitted {
                        continue;
                    }
                    let mut field_attrs = f_split.ser_attrs.clone();
                    let spec = find_spec(i);
                    if let Some(spec) = spec {
                        let ser_with = format!("{}::serialize_ref", spec.helper_ident);
                        field_attrs.push(syn::parse_quote!(#[serde(serialize_with = #ser_with)]));
                    }
                    let shim_suffix = format!("{i}");
                    apply_field_borrowed_shims(
                        f_split,
                        f,
                        spec.is_some(),
                        &shim_suffix,
                        generics,
                        &[&container_split.ser_bound_preds, &f_split.ser_bound_preds],
                        &mut field_attrs,
                        &mut shim_defs,
                    )?;
                    let field_ty = &f.ty;
                    let idx = syn::Index::from(i);
                    let f_cfg = extract_cfg_attrs(&f.attrs);
                    borrowed_unnamed.push(quote! {
                        #(#field_attrs)*
                        &'__wire #field_ty
                    });
                    field_inits.push(quote! { #(#f_cfg)* &self.#idx });
                }
                let s_def = quote! {
                    #[allow(non_camel_case_types, dead_code, missing_debug_implementations)]
                    #[doc(hidden)]
                    #[derive(::serde::Serialize)]
                    #transparent_attr
                    #default_ser_rename_attr
                    #(#container_ser_attrs)*
                    struct #borrowed_ident #borrowed_impl_generics ( #(#borrowed_unnamed,)* ) #borrowed_where_clause;
                };
                let c_borrowed = quote! {
                    #borrowed_ident ( #(#field_inits,)* )
                };
                (s_def, c_borrowed, ty_in_helper, false)
            }
            syn::Fields::Unit => {
                let s_def = quote! {
                    #[allow(non_camel_case_types, dead_code, missing_debug_implementations)]
                    #[doc(hidden)]
                    #[derive(::serde::Serialize)]
                    #default_ser_rename_attr
                    #(#container_ser_attrs)*
                    struct #borrowed_ident #generics #where_clause;
                };
                let c_borrowed = quote! {
                    #borrowed_ident
                };
                (s_def, c_borrowed, ty_in_helper, false)
            }
        }
    };

    let shadow_tokens = quote! {
        #owned_struct_def
        #borrowed_struct_def
        #(#shim_defs)*
        #from_impls
    };

    Ok(BuiltShadowWire {
        shadow_ident,
        borrowed_ident,
        borrowed_ty_in_helper,
        construct_borrowed,
        shadow_tokens,
        is_unit_struct: matches!(item_struct.fields, syn::Fields::Unit)
            && container_info.into_ty.is_none()
            && container_info.tag_field.is_none(),
        direct_internal_tag,
    })
}

pub fn build_enum_shadow_wire(
    item_enum: &syn::ItemEnum,
    field_specs: &[field::FieldCompatSpec],
    opts: ShadowWireOptions<'_>,
) -> syn::Result<BuiltShadowWire> {
    let emit_owned = opts.deserialize || (cfg!(feature = "schemars") && opts.derive_json_schema);

    let call_site_span = proc_macro2::Span::call_site();
    let target_ident = &item_enum.ident;
    let shadow_ident = format_ident!("__{target_ident}ShadowWire", span = call_site_span);
    let borrowed_ident = format_ident!("__{target_ident}BorrowedWire", span = call_site_span);
    let find_spec = |v_idx: usize, f_idx: usize| {
        field_specs
            .iter()
            .find(|s| s.variant_idx == Some(v_idx) && s.field_idx == f_idx)
    };

    let generics = &item_enum.generics;
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();

    let container_info = extract_container_serde_info(&item_enum.attrs)?;
    let container_split = split_serde_attrs(&item_enum.attrs, AttrLevel::ContainerEnum)?;

    let mut variant_splits: Vec<SplitSerdeAttrs> = Vec::with_capacity(item_enum.variants.len());
    let mut variant_field_splits: Vec<Vec<SplitSerdeAttrs>> = Vec::with_capacity(item_enum.variants.len());
    for variant in &item_enum.variants {
        variant_splits.push(split_serde_attrs(&variant.attrs, AttrLevel::Variant)?);
        let f_splits = variant
            .fields
            .iter()
            .map(|f| split_serde_attrs(&f.attrs, AttrLevel::Field))
            .collect::<syn::Result<Vec<_>>>()?;
        variant_field_splits.push(f_splits);
    }

    let clean_name = clean_ident_name(target_ident);
    let can_default_rename =
        !container_info.is_transparent && !container_info.is_untagged && !container_info.is_identifier;

    let default_de_rename_attr = if can_default_rename && !container_info.has_rename_de {
        quote!(#[serde(rename = #clean_name)])
    } else {
        TokenStream::new()
    };
    let default_ser_rename_attr =
        if can_default_rename && !container_info.has_rename_ser && container_info.into_ty.is_none() {
            quote!(#[serde(rename = #clean_name)])
        } else {
            TokenStream::new()
        };

    let omitted_de = compute_enum_field_omissions(
        item_enum,
        &variant_splits,
        &variant_field_splits,
        &container_info,
        true,
    );
    let omitted_ser = compute_enum_field_omissions(
        item_enum,
        &variant_splits,
        &variant_field_splits,
        &container_info,
        false,
    );

    let owned_enum_def = if emit_owned {
        let mut owned_variants = item_enum.variants.clone();
        for (v_idx, (((variant, v_split), f_splits), v_omitted)) in owned_variants
            .iter_mut()
            .zip(&variant_splits)
            .zip(&variant_field_splits)
            .zip(&omitted_de)
            .enumerate()
        {
            variant.attrs.clone_from(&v_split.de_attrs);
            if is_unnamed_variant_collapsed_to_unit(variant, v_omitted) {
                variant.fields = syn::Fields::Unit;
                continue;
            }
            match &mut variant.fields {
                syn::Fields::Named(named) => {
                    let mut kept = syn::punctuated::Punctuated::new();
                    for (f_idx, ((field, f_split), &is_omitted)) in
                        named.named.iter().zip(f_splits).zip(v_omitted).enumerate()
                    {
                        if is_omitted {
                            continue;
                        }
                        kept.push(build_owned_shadow_field(
                            field,
                            f_split,
                            find_spec(v_idx, f_idx),
                            opts,
                            call_site_span,
                        ));
                    }
                    named.named = kept;
                }
                syn::Fields::Unnamed(unnamed) => {
                    let mut kept = syn::punctuated::Punctuated::new();
                    for (f_idx, ((field, f_split), &is_omitted)) in
                        unnamed.unnamed.iter().zip(f_splits).zip(v_omitted).enumerate()
                    {
                        if is_omitted {
                            continue;
                        }
                        kept.push(build_owned_shadow_field(
                            field,
                            f_split,
                            find_spec(v_idx, f_idx),
                            opts,
                            call_site_span,
                        ));
                    }
                    unnamed.unnamed = kept;
                }
                syn::Fields::Unit => {}
            }
        }

        let (shadow_derive_attr, shadow_schemars_crate_attr) =
            build_owned_shadow_attrs(opts, &container_split.de_attrs);
        let container_de_attrs = &container_split.de_attrs;

        quote! {
            #[allow(non_camel_case_types, dead_code, missing_debug_implementations)]
            #[doc(hidden)]
            #shadow_derive_attr
            #shadow_schemars_crate_attr
            #default_de_rename_attr
            #(#container_de_attrs)*
            enum #shadow_ident #generics #where_clause {
                #owned_variants
            }
        }
    } else {
        TokenStream::new()
    };

    let has_borrowed_fields = omitted_ser.iter().flatten().any(|&o| !o);

    let emit_borrowed_variants = opts.serialize && container_info.into_ty.is_none();
    let mut borrowed_variants = Vec::new();
    let mut construct_borrowed_arms = Vec::new();
    let mut from_shadow_arms = Vec::new();
    let mut shim_defs: Vec<TokenStream> = Vec::new();

    if emit_borrowed_variants || opts.deserialize {
        for (v_idx, ((((variant, v_split), f_splits), v_omitted_de), v_omitted_ser)) in item_enum
            .variants
            .iter()
            .zip(&variant_splits)
            .zip(&variant_field_splits)
            .zip(&omitted_de)
            .zip(&omitted_ser)
            .enumerate()
        {
            let v_ident = &variant.ident;
            let v_cfg_attrs = extract_cfg_attrs(&variant.attrs);

            let mut v_ser_attrs = if emit_borrowed_variants {
                v_split.ser_attrs.clone()
            } else {
                Vec::new()
            };
            if emit_borrowed_variants && let Some(ref v_ser_with) = v_split.ser_with {
                let shim_ident = format_ident!("__bc_ser_var_{v_idx}", span = call_site_span);
                let (attr, maybe_fn) = emit_variant_ser_with_shim(
                    v_ser_with,
                    &shim_ident,
                    variant,
                    &v_cfg_attrs,
                    generics,
                    &[&container_split.ser_bound_preds, &v_split.ser_bound_preds],
                )?;
                v_ser_attrs.push(attr);
                if let Some(fn_tokens) = maybe_fn {
                    shim_defs.push(fn_tokens);
                }
            }

            match &variant.fields {
                syn::Fields::Unit => {
                    if emit_borrowed_variants {
                        borrowed_variants.push(quote! {
                            #(#v_ser_attrs)*
                            #v_ident
                        });
                        construct_borrowed_arms.push(quote! {
                            #(#v_cfg_attrs)*
                            Self::#v_ident => #borrowed_ident::#v_ident
                        });
                    }
                    if opts.deserialize {
                        from_shadow_arms.push(quote! {
                            #(#v_cfg_attrs)*
                            #shadow_ident::#v_ident => Self::#v_ident
                        });
                    }
                }
                syn::Fields::Unnamed(unnamed) => {
                    if emit_borrowed_variants {
                        if is_unnamed_variant_collapsed_to_unit(variant, v_omitted_ser) {
                            borrowed_variants.push(quote! {
                                #(#v_ser_attrs)*
                                #v_ident
                            });
                            construct_borrowed_arms.push(quote! {
                                #(#v_cfg_attrs)*
                                Self::#v_ident(_) => #borrowed_ident::#v_ident
                            });
                        } else {
                            let mut borrowed_fields = Vec::new();
                            let mut ser_pat_elems = Vec::with_capacity(unnamed.unnamed.len());
                            let mut ser_out_elems = Vec::new();
                            for (i, ((f, f_split), &is_omitted)) in unnamed
                                .unnamed
                                .iter()
                                .zip(f_splits)
                                .zip(v_omitted_ser)
                                .enumerate()
                            {
                                if is_omitted {
                                    ser_pat_elems.push(quote!(_));
                                    continue;
                                }
                                let mut f_attrs = f_split.ser_attrs.clone();
                                let spec = find_spec(v_idx, i);
                                if let Some(spec) = spec {
                                    let ser_with = format!("{}::serialize_ref", spec.helper_ident);
                                    f_attrs.push(syn::parse_quote!(#[serde(serialize_with = #ser_with)]));
                                }
                                let shim_suffix = format!("v{v_idx}_{i}");
                                apply_field_borrowed_shims(
                                    f_split,
                                    f,
                                    spec.is_some(),
                                    &shim_suffix,
                                    generics,
                                    &[
                                        &container_split.ser_bound_preds,
                                        &v_split.ser_bound_preds,
                                        &f_split.ser_bound_preds,
                                    ],
                                    &mut f_attrs,
                                    &mut shim_defs,
                                )?;
                                let f_ty = &f.ty;
                                borrowed_fields.push(quote! {
                                    #(#f_attrs)*
                                    &'__wire #f_ty
                                });
                                let b = format_ident!("__f{i}", span = call_site_span);
                                ser_pat_elems.push(quote!(#b));
                                ser_out_elems.push(b);
                            }
                            borrowed_variants.push(quote! {
                                #(#v_ser_attrs)*
                                #v_ident(#(#borrowed_fields,)*)
                            });
                            construct_borrowed_arms.push(quote! {
                                #(#v_cfg_attrs)*
                                Self::#v_ident(#(#ser_pat_elems),*) => #borrowed_ident::#v_ident(#(#ser_out_elems),*)
                            });
                        }
                    }
                    if opts.deserialize {
                        if is_unnamed_variant_collapsed_to_unit(variant, v_omitted_de) {
                            let sole_split = f_splits
                                .first()
                                .expect("collapsed single-field tuple variant must have a field split");
                            let init = skipped_field_init_expr(sole_split)?;
                            from_shadow_arms.push(quote! {
                                #(#v_cfg_attrs)*
                                #shadow_ident::#v_ident => Self::#v_ident(#init)
                            });
                        } else {
                            let mut de_pat_elems = Vec::new();
                            let mut de_out_elems = Vec::with_capacity(unnamed.unnamed.len());
                            for (i, (f_split, &is_omitted)) in f_splits.iter().zip(v_omitted_de).enumerate() {
                                if is_omitted {
                                    de_out_elems.push(skipped_field_init_expr(f_split)?);
                                } else {
                                    let b = format_ident!("__f{i}", span = call_site_span);
                                    de_pat_elems.push(b.clone());
                                    de_out_elems.push(quote!(#b));
                                }
                            }
                            from_shadow_arms.push(quote! {
                                #(#v_cfg_attrs)*
                                #shadow_ident::#v_ident(#(#de_pat_elems),*) => Self::#v_ident(#(#de_out_elems),*)
                            });
                        }
                    }
                }
                syn::Fields::Named(named) => {
                    if emit_borrowed_variants {
                        let any_omitted = v_omitted_ser.iter().any(|&o| o);
                        let mut borrowed_fields = Vec::new();
                        let mut ser_field_entries = Vec::new();
                        for (i, ((f, f_split), &is_omitted)) in
                            named.named.iter().zip(f_splits).zip(v_omitted_ser).enumerate()
                        {
                            if is_omitted {
                                continue;
                            }
                            let f_ident = f
                                .ident
                                .as_ref()
                                .expect("named enum variant field must have an identifier");
                            let mut borrowed_f_ident = f_ident.clone();
                            borrowed_f_ident.set_span(call_site_span);
                            let mut f_attrs = f_split.ser_attrs.clone();
                            let spec = find_spec(v_idx, i);
                            if let Some(spec) = spec {
                                let ser_with = format!("{}::serialize_ref", spec.helper_ident);
                                f_attrs.push(syn::parse_quote!(#[serde(serialize_with = #ser_with)]));
                            }
                            let shim_suffix = format!("v{v_idx}_{i}");
                            apply_field_borrowed_shims(
                                f_split,
                                f,
                                spec.is_some(),
                                &shim_suffix,
                                generics,
                                &[
                                    &container_split.ser_bound_preds,
                                    &v_split.ser_bound_preds,
                                    &f_split.ser_bound_preds,
                                ],
                                &mut f_attrs,
                                &mut shim_defs,
                            )?;
                            let f_ty = &f.ty;
                            let f_cfg = extract_cfg_attrs(&f.attrs);
                            borrowed_fields.push(quote! {
                                #(#f_attrs)*
                                #borrowed_f_ident: &'__wire #f_ty
                            });
                            ser_field_entries.push(quote! { #(#f_cfg)* #borrowed_f_ident });
                        }
                        let rest = if any_omitted {
                            quote!(..)
                        } else {
                            TokenStream::new()
                        };
                        borrowed_variants.push(quote! {
                            #(#v_ser_attrs)*
                            #v_ident { #(#borrowed_fields,)* }
                        });
                        construct_borrowed_arms.push(quote! {
                            #(#v_cfg_attrs)*
                            Self::#v_ident { #(#ser_field_entries,)* #rest } => #borrowed_ident::#v_ident { #(#ser_field_entries,)* }
                        });
                    }
                    if opts.deserialize {
                        let mut de_pat_entries = Vec::new();
                        let mut de_out_entries = Vec::with_capacity(named.named.len());
                        for ((f, f_split), &is_omitted) in named.named.iter().zip(f_splits).zip(v_omitted_de)
                        {
                            let f_ident = f
                                .ident
                                .as_ref()
                                .expect("named enum variant field must have an identifier");
                            let mut clean_f_ident = f_ident.clone();
                            clean_f_ident.set_span(call_site_span);
                            let f_cfg = extract_cfg_attrs(&f.attrs);
                            if is_omitted {
                                let init = skipped_field_init_expr(f_split)?;
                                de_out_entries.push(quote! { #(#f_cfg)* #clean_f_ident: #init });
                            } else {
                                de_pat_entries.push(quote! { #(#f_cfg)* #clean_f_ident });
                                de_out_entries.push(quote! { #(#f_cfg)* #clean_f_ident });
                            }
                        }
                        from_shadow_arms.push(quote! {
                            #(#v_cfg_attrs)*
                            #shadow_ident::#v_ident { #(#de_pat_entries,)* } => Self::#v_ident { #(#de_out_entries,)* }
                        });
                    }
                }
            }
        }
    }

    let container_ser_attrs = &container_split.ser_attrs;
    let (borrowed_enum_def, borrowed_ty_in_helper, construct_borrowed) = if !opts.serialize {
        (TokenStream::new(), TokenStream::new(), TokenStream::new())
    } else if let Some(ref into_lit) = container_info.into_ty {
        let (def, construct, ty_in_helper) = emit_into_borrowed_wire(
            into_lit,
            generics,
            target_ident,
            &borrowed_ident,
            &container_split.ser_bound_preds,
        )?;
        (def, ty_in_helper, construct)
    } else {
        let (def, ty_in_helper) = if has_borrowed_fields {
            let (borrowed_generics, ty_in_helper) = build_borrowed_generics(generics, &borrowed_ident);
            let (borrowed_impl_generics, _, borrowed_where_clause) = borrowed_generics.split_for_impl();
            let def = quote! {
                #[allow(non_camel_case_types, dead_code, missing_debug_implementations)]
                #[doc(hidden)]
                #[derive(::serde::Serialize)]
                #default_ser_rename_attr
                #(#container_ser_attrs)*
                enum #borrowed_ident #borrowed_impl_generics #borrowed_where_clause {
                    #(#borrowed_variants,)*
                }
            };
            (def, ty_in_helper)
        } else {
            let def = quote! {
                #[allow(non_camel_case_types, dead_code, missing_debug_implementations)]
                #[doc(hidden)]
                #[derive(::serde::Serialize)]
                #default_ser_rename_attr
                #(#container_ser_attrs)*
                enum #borrowed_ident #generics #where_clause {
                    #(#borrowed_variants,)*
                }
            };
            let ty_in_helper = quote!(#borrowed_ident #ty_generics);
            (def, ty_in_helper)
        };
        let construct = if item_enum.variants.is_empty() {
            quote!(match *self {})
        } else {
            quote!(match self { #(#construct_borrowed_arms,)* })
        };
        (def, ty_in_helper, construct)
    };

    let mut from_impls = TokenStream::new();
    if opts.deserialize {
        from_impls.extend(quote! {
            impl #impl_generics ::core::convert::From<#shadow_ident #ty_generics> for #target_ident #ty_generics #where_clause {
                fn from(val: #shadow_ident #ty_generics) -> Self {
                    match val {
                        #(#from_shadow_arms,)*
                    }
                }
            }
        });

        let val_ident = format_ident!("__val", span = call_site_span);
        let move_to_shadow =
            move_enum_target_to_shadow(item_enum, target_ident, &shadow_ident, &val_ident, &omitted_de);
        from_impls.extend(emit_container_from_try_from_impls(
            &container_info,
            generics,
            target_ident,
            &shadow_ident,
            &move_to_shadow,
        )?);
    }

    let shadow_tokens = quote! {
        #owned_enum_def
        #borrowed_enum_def
        #(#shim_defs)*
        #from_impls
    };

    Ok(BuiltShadowWire {
        shadow_ident,
        borrowed_ident,
        borrowed_ty_in_helper,
        construct_borrowed,
        shadow_tokens,
        is_unit_struct: false,
        direct_internal_tag: false,
    })
}
