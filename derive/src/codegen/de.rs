use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use proc_macro2::TokenStream;
use quote::{format_ident, quote};

use super::migrate::{MigrationHelperPool, generate_arm_conversion_stmts};
use super::{
    SelfWireMode, VersionMode, build_de_generics, cfg_attr, non_empty_where_clause, resolve_de_ty,
    tag_display_str, target_type_name,
};
use crate::dag::{DagPlan, combine_cfg_any};
use crate::parse::{BackwardsCompatInput, VersionTag};

struct TaggedArm<'a> {
    tag: &'a VersionTag,
    is_alias: bool,
    is_current: bool,
    hop_count: usize,
    decl_idx: usize,
    de_cold: bool,
    de_ty: TokenStream,
    conv_stmts: TokenStream,
    cfg: Option<&'a TokenStream>,
    arm_trait: Option<syn::Ident>,
}

struct MergedTaggedArm<'a> {
    arms: Vec<(usize, &'a VersionTag)>,
    is_current: bool,
    hop_count: usize,
    max_decl_idx: usize,
    de_cold: bool,
    de_ty: &'a TokenStream,
    conv_stmts: &'a TokenStream,
    cfg: Option<&'a TokenStream>,
    arm_trait: Option<&'a syn::Ident>,
}

#[derive(PartialEq, Eq, Hash)]
struct TaggedArmGroupKey {
    cfg: Option<String>,
    de_ty: String,
    conv_stmts: String,
    arm_trait: Option<String>,
    de_cold: bool,
}

fn group_tagged_arms<'a>(arms: &'a [TaggedArm<'a>]) -> Vec<MergedTaggedArm<'a>> {
    let mut groups: Vec<MergedTaggedArm<'a>> = Vec::with_capacity(arms.len());
    let mut group_indices: HashMap<TaggedArmGroupKey, usize> = HashMap::with_capacity(arms.len());

    for (arm_idx, arm) in arms.iter().enumerate() {
        let key = TaggedArmGroupKey {
            cfg: arm.cfg.map(ToString::to_string),
            de_ty: arm.de_ty.to_string(),
            conv_stmts: arm.conv_stmts.to_string(),
            arm_trait: arm.arm_trait.as_ref().map(ToString::to_string),
            de_cold: arm.de_cold,
        };
        match group_indices.entry(key) {
            Entry::Occupied(entry) => {
                if let Some(group) = groups.get_mut(*entry.get()) {
                    group.arms.push((arm_idx, arm.tag));
                    group.is_current |= arm.is_current;
                    group.hop_count = group.hop_count.min(arm.hop_count);
                    group.max_decl_idx = group.max_decl_idx.max(arm.decl_idx);
                }
            }
            Entry::Vacant(entry) => {
                let group_idx = groups.len();
                entry.insert(group_idx);
                groups.push(MergedTaggedArm {
                    arms: vec![(arm_idx, arm.tag)],
                    is_current: arm.is_current,
                    hop_count: arm.hop_count,
                    max_decl_idx: arm.decl_idx,
                    de_cold: arm.de_cold,
                    de_ty: &arm.de_ty,
                    conv_stmts: &arm.conv_stmts,
                    cfg: arm.cfg,
                    arm_trait: arm.arm_trait.as_ref(),
                });
            }
        }
    }

    // Order match arms: (warm current) -> (warm reverse-DAG) -> (cold reverse-DAG).
    groups.sort_by_key(|g| {
        (
            g.de_cold,
            !g.is_current,
            g.hop_count,
            core::cmp::Reverse(g.max_decl_idx),
        )
    });

    groups
}

struct UntaggedArm<'a> {
    de_cold: bool,
    de_ty: TokenStream,
    conv_stmts: TokenStream,
    cfg: Option<&'a TokenStream>,
    arm_trait: Option<syn::Ident>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArmTaggingKind {
    Internal,
    Adjacent,
    External,
}

pub struct UntaggedDeserializeCore {
    pub overall_cfg: Option<TokenStream>,
    pub where_clause: Option<syn::WhereClause>,
    pub body: TokenStream,
}

pub struct DeserializeCore {
    pub helper_defs: TokenStream,
    pub base_where_clause: Option<syn::WhereClause>,
    pub base_body: TokenStream,
    pub untagged: Option<UntaggedDeserializeCore>,
}

fn wrap_merged_tagged_ok(
    tags: &[&VersionTag],
    version_mode: VersionMode,
    track_migrated: bool,
) -> TokenStream {
    if !track_migrated {
        return quote!(::core::result::Result::Ok(__val));
    }

    let (last, init) = tags
        .split_last()
        .expect("merged tagged arm must have at least one tag");

    if init.is_empty() {
        let ver = version_mode.tag_expr(last);
        return quote! {
            if let ::core::option::Option::Some(__slot) = self.0 {
                *__slot = ::core::option::Option::Some(#ver);
            }
            ::core::result::Result::Ok(__val)
        };
    }

    match version_mode {
        VersionMode::Int => quote! {
            if let ::core::option::Option::Some(__slot) = self.0 {
                *__slot = ::core::option::Option::Some(__tag);
            }
            ::core::result::Result::Ok(__val)
        },
        VersionMode::Str => {
            let init_lits: Vec<TokenStream> = init.iter().map(|t| version_mode.tag_expr(t)).collect();
            let last_lit = version_mode.tag_expr(last);
            quote! {
                if let ::core::option::Option::Some(__slot) = self.0 {
                    let __source_version: &'static str = match __tag {
                        #(#init_lits => #init_lits,)*
                        _ => #last_lit,
                    };
                    *__slot = ::core::option::Option::Some(__source_version);
                }
                ::core::result::Result::Ok(__val)
            }
        }
    }
}

fn wrap_merged_external_ok(
    arms: &[(usize, &VersionTag)],
    version_mode: VersionMode,
    track_migrated: bool,
) -> TokenStream {
    if !track_migrated {
        return quote!(::core::result::Result::Ok(__val));
    }

    let (&(_, last_tag), init) = arms
        .split_last()
        .expect("merged external arm must have at least one tag");
    let last_ver = version_mode.tag_expr(last_tag);

    if init.is_empty() {
        return quote! {
            if let ::core::option::Option::Some(__slot) = self.0 {
                *__slot = ::core::option::Option::Some(#last_ver);
            }
            ::core::result::Result::Ok(__val)
        };
    }

    let init_arms: Vec<TokenStream> = init
        .iter()
        .map(|&(arm_idx, tag)| {
            let field_ident = format_ident!("__Arm_{arm_idx}");
            let ver = version_mode.tag_expr(tag);
            quote!(__BcExtField::#field_ident => #ver)
        })
        .collect();

    quote! {
        if let ::core::option::Option::Some(__slot) = self.0 {
            let __source_version = match __field {
                #(#init_arms,)*
                _ => #last_ver,
            };
            *__slot = ::core::option::Option::Some(__source_version);
        }
        ::core::result::Result::Ok(__val)
    }
}

fn wrap_untagged_ok() -> TokenStream {
    quote!(::core::result::Result::Ok(__val))
}

#[allow(
    clippy::too_many_arguments,
    reason = "internal helper for cfg-gated generic arm traits"
)]
fn emit_tagged_arm_trait(
    arm_trait: &syn::Ident,
    pred: &TokenStream,
    de_ty: &TokenStream,
    conv_stmts: &TokenStream,
    target_ty: &syn::Type,
    de_impl_generics: &syn::ImplGenerics<'_>,
    de_orig_where_clause: Option<&syn::WhereClause>,
    tagging_kind: ArmTaggingKind,
    de_cold: bool,
) -> TokenStream {
    let mut arm_wc = de_orig_where_clause.cloned().unwrap_or_else(|| syn::WhereClause {
        where_token: syn::token::Where::default(),
        predicates: syn::punctuated::Punctuated::new(),
    });
    arm_wc
        .predicates
        .push(syn::parse_quote!(#de_ty: ::serde::Deserialize<'__de>));

    let cold_attrs = if de_cold {
        quote! {
            #[cold]
            #[inline(never)]
        }
    } else {
        TokenStream::new()
    };

    let (trait_methods, impl_methods) = match tagging_kind {
        ArmTaggingKind::Internal => (
            quote! {
                #[cfg(#pred)]
                fn __bc_de<__D>(__d: __D) -> ::core::result::Result<Self, __D::Error>
                where
                    __D: ::serde::Deserializer<'__de>;
            },
            quote! {
                #cold_attrs
                fn __bc_de<__D>(__d: __D) -> ::core::result::Result<Self, __D::Error>
                where
                    __D: ::serde::Deserializer<'__de>,
                {
                    let __val = <#de_ty as ::serde::Deserialize<'__de>>::deserialize(__d)?;
                    #conv_stmts
                    ::core::result::Result::Ok(__val)
                }
            },
        ),
        ArmTaggingKind::Adjacent => (
            quote! {
                #[cfg(#pred)]
                fn __bc_de<__D>(__d: __D) -> ::core::result::Result<Self, __D::Error>
                where
                    __D: ::serde::Deserializer<'__de>;

                #[cfg(#pred)]
                fn __bc_de_adjacent<__M>(__map: &mut __M) -> ::core::result::Result<Self, __M::Error>
                where
                    __M: ::serde::de::MapAccess<'__de>;

                #[cfg(#pred)]
                fn __bc_de_seq<__A>(
                    __seq: &mut __A,
                    __exp: &dyn ::serde::de::Expected,
                ) -> ::core::result::Result<Self, __A::Error>
                where
                    __A: ::serde::de::SeqAccess<'__de>;
            },
            quote! {
                #cold_attrs
                fn __bc_de<__D>(__d: __D) -> ::core::result::Result<Self, __D::Error>
                where
                    __D: ::serde::Deserializer<'__de>,
                {
                    let __val = <#de_ty as ::serde::Deserialize<'__de>>::deserialize(__d)?;
                    #conv_stmts
                    ::core::result::Result::Ok(__val)
                }

                #cold_attrs
                fn __bc_de_adjacent<__M>(__map: &mut __M) -> ::core::result::Result<Self, __M::Error>
                where
                    __M: ::serde::de::MapAccess<'__de>,
                {
                    let __val = ::serde::de::MapAccess::next_value::<#de_ty>(__map)?;
                    #conv_stmts
                    ::core::result::Result::Ok(__val)
                }

                #cold_attrs
                fn __bc_de_seq<__A>(
                    __seq: &mut __A,
                    __exp: &dyn ::serde::de::Expected,
                ) -> ::core::result::Result<Self, __A::Error>
                where
                    __A: ::serde::de::SeqAccess<'__de>,
                {
                    let ::core::option::Option::Some(__val) = __seq.next_element::<#de_ty>()? else {
                        return ::core::result::Result::Err(::serde::de::Error::invalid_length(1, __exp));
                    };
                    #conv_stmts
                    ::core::result::Result::Ok(__val)
                }
            },
        ),
        ArmTaggingKind::External => (
            quote! {
                #[cfg(#pred)]
                fn __bc_de_variant<__V>(__variant: __V) -> ::core::result::Result<Self, __V::Error>
                where
                    __V: ::serde::de::VariantAccess<'__de>;
            },
            quote! {
                #cold_attrs
                fn __bc_de_variant<__V>(__variant: __V) -> ::core::result::Result<Self, __V::Error>
                where
                    __V: ::serde::de::VariantAccess<'__de>,
                {
                    let __val = ::serde::de::VariantAccess::newtype_variant::<#de_ty>(__variant)?;
                    #conv_stmts
                    ::core::result::Result::Ok(__val)
                }
            },
        ),
    };

    quote! {
        #[doc(hidden)]
        #[allow(non_camel_case_types, dead_code, reason = "internal cfg-gated deserialization helper")]
        trait #arm_trait<'__de>: ::core::marker::Sized {
            #trait_methods
        }

        #[cfg(#pred)]
        impl #de_impl_generics #arm_trait<'__de> for #target_ty #arm_wc {
            #impl_methods
        }

        #[cfg(not(#pred))]
        impl #de_impl_generics #arm_trait<'__de> for #target_ty #de_orig_where_clause {}
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "internal helper for cfg-gated generic untagged arm traits"
)]
fn emit_untagged_arm_trait(
    arm_trait: &syn::Ident,
    pred: &TokenStream,
    de_ty: &TokenStream,
    conv_stmts: &TokenStream,
    target_ty: &syn::Type,
    de_impl_generics: &syn::ImplGenerics<'_>,
    de_orig_where_clause: Option<&syn::WhereClause>,
    de_cold: bool,
) -> TokenStream {
    let mut arm_wc = de_orig_where_clause.cloned().unwrap_or_else(|| syn::WhereClause {
        where_token: syn::token::Where::default(),
        predicates: syn::punctuated::Punctuated::new(),
    });
    arm_wc
        .predicates
        .push(syn::parse_quote!(#de_ty: ::serde::Deserialize<'__de>));

    let cold_attrs = if de_cold {
        quote! {
            #[cold]
            #[inline(never)]
        }
    } else {
        TokenStream::new()
    };

    quote! {
        #[doc(hidden)]
        #[allow(non_camel_case_types, dead_code, reason = "internal cfg-gated untagged deserialization helper")]
        trait #arm_trait<'__de>: ::core::marker::Sized {
            #[cfg(#pred)]
            fn __bc_try_untagged<__D>(
                __d: __D,
            ) -> ::core::result::Result<::core::option::Option<Self>, __D::Error>
            where
                __D: ::serde::Deserializer<'__de>;
        }

        #[cfg(#pred)]
        impl #de_impl_generics #arm_trait<'__de> for #target_ty #arm_wc {
            #cold_attrs
            fn __bc_try_untagged<__D>(
                __d: __D,
            ) -> ::core::result::Result<::core::option::Option<Self>, __D::Error>
            where
                __D: ::serde::Deserializer<'__de>,
            {
                if let ::core::result::Result::Ok(__val) =
                    <#de_ty as ::serde::Deserialize<'__de>>::deserialize(__d)
                {
                    #conv_stmts
                    return ::core::result::Result::Ok(::core::option::Option::Some(__val));
                }
                ::core::result::Result::Ok(::core::option::Option::None)
            }
        }

        #[cfg(not(#pred))]
        impl #de_impl_generics #arm_trait<'__de> for #target_ty #de_orig_where_clause {}
    }
}

struct VisitorContext<'a> {
    input: &'a BackwardsCompatInput,
    version_mode: VersionMode,
    visitor_impl_generics: &'a syn::ImplGenerics<'a>,
    visitor_ty_generics: &'a syn::TypeGenerics<'a>,
    de_orig_where_clause: Option<&'a syn::WhereClause>,
    tagged_arms: &'a [TaggedArm<'a>],
    untagged_arms: &'a [UntaggedArm<'a>],
    supported_str_items: &'a [TokenStream],
    supported_joined: Option<&'a str>,
    current_int: u64,
    has_disabled_init: &'a TokenStream,
    track_migrated: bool,
}

fn emit_unknown_version_expr(
    version_mode: VersionMode,
    tag_expr: &TokenStream,
    current_int: u64,
    supported_str_items: &[TokenStream],
    supported_joined: Option<&str>,
    has_disabled_init: &TokenStream,
) -> TokenStream {
    match (version_mode, supported_joined) {
        (VersionMode::Int, Some(joined)) => quote! {
            ::core::result::Result::Err(
                ::backwards_compat::__private::unknown_int_version_error_joined(
                    #tag_expr,
                    #current_int,
                    #joined,
                    false,
                ),
            )
        },
        (VersionMode::Int, None) => quote! {
            let __supported: &[&str] = &[#(#supported_str_items,)*];
            #has_disabled_init
            ::core::result::Result::Err(
                ::backwards_compat::__private::unknown_int_version_error(
                    #tag_expr,
                    #current_int,
                    __supported,
                    __has_disabled,
                ),
            )
        },
        (VersionMode::Str, Some(joined)) => quote! {
            ::core::result::Result::Err(
                ::backwards_compat::__private::unknown_str_version_error_joined(
                    #tag_expr,
                    #joined,
                    false,
                ),
            )
        },
        (VersionMode::Str, None) => quote! {
            let __supported: &[&str] = &[#(#supported_str_items,)*];
            #has_disabled_init
            ::core::result::Result::Err(
                ::backwards_compat::__private::unknown_str_version_error(
                    #tag_expr,
                    __supported,
                    __has_disabled,
                ),
            )
        },
    }
}

fn emit_external_visitor_body(
    ctx: &VisitorContext<'_>,
    visitor_where_clause: Option<&syn::WhereClause>,
) -> TokenStream {
    let target_ty = &ctx.input.target_ty;
    let target_name = target_type_name(target_ty);
    let version_mode = ctx.version_mode;
    let visitor_impl_generics = ctx.visitor_impl_generics;
    let visitor_ty_generics = ctx.visitor_ty_generics;
    let de_orig_where_clause = ctx.de_orig_where_clause;
    let supported_str_items = ctx.supported_str_items;
    let current_int = ctx.current_int;
    let has_disabled_init = ctx.has_disabled_init;

    let value_ty = quote!(#target_ty);

    let mut variant_names = Vec::new();
    let mut field_enum_variants = Vec::new();

    // Build dense 0..N canonical indices in u64 for `visit_u64` (zero `as` casts).
    // Canonical variant indices and `__VARIANTS` MUST stay in declaration order so binary
    // wire formats (e.g. postcard) keep stable variant numbering.
    let mut idx_stmts = vec![quote!(
        const __BC_EXT_DE_N_0: u64 = 0;
    )];
    let mut u64_match_arms = Vec::new();
    let mut canonical_k = 0usize;

    for (arm_idx, arm) in ctx.tagged_arms.iter().enumerate() {
        let cfg_tokens = cfg_attr(arm.cfg);
        let field_ident = format_ident!("__Arm_{arm_idx}");
        let tag_str = arm.tag.to_tag_string();

        field_enum_variants.push(quote! {
            #cfg_tokens
            #field_ident
        });

        if !arm.is_alias {
            variant_names.push(quote! { #cfg_tokens #tag_str });

            let n_cur = format_ident!("__BC_EXT_DE_N_{canonical_k}");
            let n_next = format_ident!("__BC_EXT_DE_N_{}", canonical_k + 1);
            let idx_ident = format_ident!("__BC_EXT_DE_IDX_{canonical_k}");
            if let Some(pred) = arm.cfg {
                idx_stmts.push(quote! {
                    #[cfg(#pred)]
                    const #idx_ident: u64 = #n_cur;
                    #[cfg(#pred)]
                    const #n_next: u64 = #n_cur + 1;
                    #[cfg(not(#pred))]
                    const #n_next: u64 = #n_cur;
                });
            } else {
                idx_stmts.push(quote! {
                    const #idx_ident: u64 = #n_cur;
                    const #n_next: u64 = #n_cur + 1;
                });
            }

            u64_match_arms.push(quote! {
                #cfg_tokens
                #idx_ident => ::core::option::Option::Some(__BcExtField::#field_ident),
            });
            canonical_k += 1;
        }
    }

    // Order string-tag matching: (warm current) -> (warm reverse-DAG) -> (cold reverse-DAG).
    let mut str_arm_order: Vec<(usize, &TaggedArm<'_>)> = ctx.tagged_arms.iter().enumerate().collect();
    str_arm_order.sort_by_key(|&(_, arm)| {
        (
            arm.de_cold,
            !arm.is_current,
            arm.hop_count,
            core::cmp::Reverse(arm.decl_idx),
        )
    });
    let str_match_arms: Vec<TokenStream> = str_arm_order
        .into_iter()
        .map(|(arm_idx, arm)| {
            let cfg_tokens = cfg_attr(arm.cfg);
            let field_ident = format_ident!("__Arm_{arm_idx}");
            let tag_str = arm.tag.to_tag_string();
            quote! {
                #cfg_tokens
                #tag_str => ::core::result::Result::Ok(__BcExtField::#field_ident),
            }
        })
        .collect();

    let merged_arms = group_tagged_arms(ctx.tagged_arms);
    let mut warm_ext_arms = Vec::new();
    let mut cold_ext_arms = Vec::new();
    for group in &merged_arms {
        let cfg_tokens = cfg_attr(group.cfg);
        let field_pats: Vec<TokenStream> = group
            .arms
            .iter()
            .map(|&(arm_idx, _)| {
                let field_ident = format_ident!("__Arm_{arm_idx}");
                quote!(__BcExtField::#field_ident)
            })
            .collect();
        let wrap = wrap_merged_external_ok(&group.arms, version_mode, ctx.track_migrated);
        let arm_body = group.arm_trait.map_or_else(
            || {
                let de_ty = group.de_ty;
                let conv = group.conv_stmts;
                quote! {
                    let __val = ::serde::de::VariantAccess::newtype_variant::<#de_ty>(__variant)?;
                    #conv
                    #wrap
                }
            },
            |arm_trait| {
                quote! {
                    let __val = <#target_ty as #arm_trait<'__de>>::__bc_de_variant(__variant)?;
                    #wrap
                }
            },
        );
        let arm_tokens = quote! {
            #cfg_tokens
            #(#field_pats)|* => {
                #arm_body
            }
        };
        if group.de_cold {
            cold_ext_arms.push(arm_tokens);
        } else {
            warm_ext_arms.push(arm_tokens);
        }
    }

    let (cold_visitor_impl, visit_enum_cold_attr, visit_enum_body) = if cold_ext_arms.is_empty() {
        (
            TokenStream::new(),
            TokenStream::new(),
            quote! {
                match __field {
                    #(#warm_ext_arms,)*
                }
            },
        )
    } else if warm_ext_arms.is_empty() {
        (
            TokenStream::new(),
            quote!(#[cold]),
            quote! {
                match __field {
                    #(#cold_ext_arms,)*
                }
            },
        )
    } else {
        let cold_impl = quote! {
            impl #visitor_impl_generics __BcVisitor #visitor_ty_generics #visitor_where_clause {
                #[cold]
                #[inline(never)]
                fn __bc_de_ext_cold<__V>(
                    self,
                    __field: __BcExtField,
                    __variant: __V,
                ) -> ::core::result::Result<#value_ty, __V::Error>
                where
                    __V: ::serde::de::VariantAccess<'__de>,
                {
                    match __field {
                        #(#cold_ext_arms,)*
                        #[allow(unreachable_patterns, reason = "warm arms already matched in visit_enum")]
                        _ => ::core::unreachable!(),
                    }
                }
            }
        };
        let body = quote! {
            match __field {
                #(#warm_ext_arms,)*
                _ => self.__bc_de_ext_cold(__field, __variant),
            }
        };
        (cold_impl, TokenStream::new(), body)
    };

    let str_fallback = match (version_mode, ctx.supported_joined) {
        (VersionMode::Int, Some(joined)) => quote! {
            _ => {
                if let ::core::result::Result::Ok(__n) = __v.parse::<u64>() {
                    ::core::result::Result::Err(
                        ::backwards_compat::__private::unknown_int_version_error_joined(
                            __n,
                            #current_int,
                            #joined,
                            false,
                        ),
                    )
                } else {
                    ::core::result::Result::Err(
                        ::backwards_compat::__private::unknown_str_version_error_joined(
                            __v,
                            #joined,
                            false,
                        ),
                    )
                }
            }
        },
        (VersionMode::Int, None) => quote! {
            _ => {
                let __supported: &[&str] = &[#(#supported_str_items,)*];
                #has_disabled_init
                if let ::core::result::Result::Ok(__n) = __v.parse::<u64>() {
                    ::core::result::Result::Err(
                        ::backwards_compat::__private::unknown_int_version_error(
                            __n,
                            #current_int,
                            __supported,
                            __has_disabled,
                        ),
                    )
                } else {
                    ::core::result::Result::Err(
                        ::backwards_compat::__private::unknown_str_version_error(
                            __v,
                            __supported,
                            __has_disabled,
                        ),
                    )
                }
            }
        },
        (VersionMode::Str, Some(joined)) => quote! {
            _ => {
                ::core::result::Result::Err(
                    ::backwards_compat::__private::unknown_str_version_error_joined(
                        __v,
                        #joined,
                        false,
                    ),
                )
            }
        },
        (VersionMode::Str, None) => quote! {
            _ => {
                let __supported: &[&str] = &[#(#supported_str_items,)*];
                #has_disabled_init
                ::core::result::Result::Err(
                    ::backwards_compat::__private::unknown_str_version_error(
                        __v,
                        __supported,
                        __has_disabled,
                    ),
                )
            }
        },
    };

    let version_ty = version_mode.version_ty();
    let (visitor_struct_def, visitor_init) = if ctx.track_migrated {
        (
            quote! {
                #[allow(non_camel_case_types, dead_code, reason = "internal external-tagging visitor")]
                struct __BcVisitor #visitor_impl_generics (
                    ::core::option::Option<&'__v mut ::core::option::Option<#version_ty>>,
                    ::core::marker::PhantomData<fn() -> #target_ty>,
                    ::core::marker::PhantomData<&'__de ()>,
                ) #de_orig_where_clause;
            },
            quote! {
                let __visitor = __BcVisitor(
                    __out_ver,
                    ::core::marker::PhantomData::<fn() -> #target_ty>,
                    ::core::marker::PhantomData::<&'__de ()>,
                );
            },
        )
    } else {
        (
            quote! {
                #[allow(non_camel_case_types, dead_code, reason = "internal external-tagging visitor")]
                struct __BcVisitor #visitor_impl_generics (
                    ::core::marker::PhantomData<fn() -> #target_ty>,
                    ::core::marker::PhantomData<&'__de ()>,
                ) #de_orig_where_clause;
            },
            quote! {
                let __visitor: __BcVisitor #visitor_ty_generics = __BcVisitor(
                    ::core::marker::PhantomData,
                    ::core::marker::PhantomData,
                );
            },
        )
    };

    quote! {
        #[allow(non_camel_case_types, dead_code, reason = "internal external-tagging variant identifier")]
        enum __BcExtField {
            #(#field_enum_variants,)*
        }

        impl ::backwards_compat::__private::ExtField for __BcExtField {
            fn from_u64(__v: u64) -> ::core::option::Option<Self> {
                #(#idx_stmts)*
                match __v {
                    #(#u64_match_arms)*
                    _ => ::core::option::Option::None,
                }
            }

            fn from_str(__v: &str) -> ::core::result::Result<Self, ::backwards_compat::__private::ContentError> {
                match __v {
                    #(#str_match_arms)*
                    #str_fallback
                }
            }
        }

        #visitor_struct_def

        #cold_visitor_impl

        impl #visitor_impl_generics ::serde::de::Visitor<'__de> for __BcVisitor #visitor_ty_generics #visitor_where_clause {
            type Value = #value_ty;

            fn expecting(&self, __formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                __formatter.write_str("an externally tagged versioned value")
            }

            #visit_enum_cold_attr
            fn visit_enum<__A>(self, __data: __A) -> ::core::result::Result<Self::Value, __A::Error>
            where
                __A: ::serde::de::EnumAccess<'__de>,
            {
                let (::backwards_compat::__private::ExtFieldDeserialize(__field), __variant) =
                    ::serde::de::EnumAccess::variant::<
                        ::backwards_compat::__private::ExtFieldDeserialize<__BcExtField>,
                    >(__data)?;
                #visit_enum_body
            }
        }

        const __VARIANTS: &'static [&'static str] = &[#(#variant_names,)*];
        #visitor_init
        __deserializer.deserialize_enum(#target_name, __VARIANTS, __visitor)
    }
}

fn emit_hoisted_adjacent_match(
    arms: &[(TokenStream, Vec<TokenStream>, TokenStream)],
    content_field: &str,
    enum_ident: &syn::Ident,
    fallback_expr: &TokenStream,
) -> TokenStream {
    if arms.len() <= 1 {
        let arm_tokens: Vec<TokenStream> = arms
            .iter()
            .map(|(cfg_tokens, pats, body)| {
                quote! {
                    #cfg_tokens
                    #(#pats)|* => {
                        ::backwards_compat::__private::seek_adjacent_content(__map, #content_field)?;
                        #body
                    }
                }
            })
            .collect();
        return quote! {
            match __tag {
                #(#arm_tokens,)*
                _ => #fallback_expr,
            }
        };
    }

    let mut variants = Vec::with_capacity(arms.len());
    let mut tag_arms = Vec::with_capacity(arms.len());
    let mut de_arms = Vec::with_capacity(arms.len());
    for (idx, (cfg_tokens, pats, body)) in arms.iter().enumerate() {
        let var_ident = format_ident!("__Arm_{idx}");
        variants.push(quote!(#cfg_tokens #var_ident));
        tag_arms.push(quote!(#cfg_tokens #(#pats)|* => #enum_ident::#var_ident));
        de_arms.push(quote!(#cfg_tokens #enum_ident::#var_ident => { #body }));
    }

    quote! {
        #[allow(non_camel_case_types, dead_code)]
        enum #enum_ident {
            #(#variants,)*
        }
        let __bc_adj_arm = match __tag {
            #(#tag_arms,)*
            _ => return #fallback_expr,
        };
        ::backwards_compat::__private::seek_adjacent_content(__map, #content_field)?;
        match __bc_adj_arm {
            #(#de_arms,)*
        }
    }
}

fn emit_visitor_body(
    ctx: &VisitorContext<'_>,
    visitor_where_clause: Option<&syn::WhereClause>,
    accepts_untagged: bool,
) -> TokenStream {
    if ctx.input.external {
        return emit_external_visitor_body(ctx, visitor_where_clause);
    }

    let target_ty = &ctx.input.target_ty;
    let tag_field = &ctx.input.tag_field;
    let content_field_opt = ctx.input.content_field.as_ref();
    let version_mode = ctx.version_mode;
    let version_ty = version_mode.version_ty();
    let tag_de_ty = version_mode.tag_deserialize_ty();
    let tag_param_ty = version_mode.tag_param_ty();
    let tag_mode_ty = version_mode.tag_mode_ty();
    let tag_val_ident = format_ident!("__tag_val");
    let tag_val_arg = version_mode.tag_arg_expr(&tag_val_ident);
    let visitor_impl_generics = ctx.visitor_impl_generics;
    let visitor_ty_generics = ctx.visitor_ty_generics;
    let de_orig_where_clause = ctx.de_orig_where_clause;
    let supported_str_items = ctx.supported_str_items;
    let current_int = ctx.current_int;
    let has_disabled_init = ctx.has_disabled_init;

    let value_ty = quote!(#target_ty);

    let unknown_err_expr = emit_unknown_version_expr(
        version_mode,
        &quote!(__tag),
        current_int,
        supported_str_items,
        ctx.supported_joined,
        has_disabled_init,
    );
    let unknown_version_arm = quote! {
        _ => {
            #unknown_err_expr
        }
    };

    let merged_arms = group_tagged_arms(ctx.tagged_arms);
    let mut cold_visitor_methods = Vec::new();

    // __bc_dispatch_de: used by internal tagging (fast & slow) and adjacent tagging (slow path).
    let mut warm_de_arms = Vec::new();
    let mut cold_de_arms = Vec::new();
    for group in &merged_arms {
        let cfg_tokens = cfg_attr(group.cfg);
        let pats: Vec<TokenStream> = group
            .arms
            .iter()
            .map(|&(_, tag)| version_mode.tag_match_pattern(tag))
            .collect();
        let tags: Vec<&VersionTag> = group.arms.iter().map(|&(_, tag)| tag).collect();
        let wrap = wrap_merged_tagged_ok(&tags, version_mode, ctx.track_migrated);
        let arm_tokens = group.arm_trait.map_or_else(
            || {
                let de_ty = group.de_ty;
                let conv = group.conv_stmts;
                quote! {
                    #cfg_tokens
                    #(#pats)|* => {
                        let __val = <#de_ty as ::serde::Deserialize<'__de>>::deserialize(__d)?;
                        #conv
                        #wrap
                    }
                }
            },
            |arm_trait| {
                quote! {
                    #cfg_tokens
                    #(#pats)|* => {
                        let __val = <#target_ty as #arm_trait<'__de>>::__bc_de(__d)?;
                        #wrap
                    }
                }
            },
        );
        if group.de_cold {
            cold_de_arms.push(arm_tokens);
        } else {
            warm_de_arms.push(arm_tokens);
        }
    }

    let (dispatch_de_cold_attr, dispatch_de_body) = if cold_de_arms.is_empty() {
        (
            TokenStream::new(),
            quote! {
                match __tag {
                    #(#warm_de_arms,)*
                    #unknown_version_arm
                }
            },
        )
    } else if warm_de_arms.is_empty() {
        (
            quote!(#[cold]),
            quote! {
                match __tag {
                    #(#cold_de_arms,)*
                    #unknown_version_arm
                }
            },
        )
    } else {
        cold_visitor_methods.push(quote! {
            #[cold]
            #[inline(never)]
            fn __bc_de_cold<__D2>(
                self,
                __tag: #tag_param_ty,
                __d: __D2,
            ) -> ::core::result::Result<#value_ty, __D2::Error>
            where
                __D2: ::serde::Deserializer<'__de>,
            {
                match __tag {
                    #(#cold_de_arms,)*
                    #unknown_version_arm
                }
            }
        });
        (
            TokenStream::new(),
            quote! {
                match __tag {
                    #(#warm_de_arms,)*
                    _ => self.__bc_de_cold(__tag, __d),
                }
            },
        )
    };

    let validate_tag_method = if content_field_opt.is_none() {
        let valid_arms: Vec<TokenStream> = merged_arms
            .iter()
            .map(|group| {
                let cfg_tokens = cfg_attr(group.cfg);
                let pats: Vec<TokenStream> = group
                    .arms
                    .iter()
                    .map(|&(_, tag)| version_mode.tag_match_pattern(tag))
                    .collect();
                quote! {
                    #cfg_tokens
                    #(#pats)|* => ::core::result::Result::Ok(())
                }
            })
            .collect();
        quote! {
            #[cold]
            #[inline(never)]
            fn validate_tag(
                __tag: #tag_param_ty,
            ) -> ::core::result::Result<(), ::backwards_compat::__private::ContentError> {
                match __tag {
                    #(#valid_arms,)*
                    #unknown_version_arm
                }
            }
        }
    } else {
        TokenStream::new()
    };

    let internal_dispatch_impl = quote! {
        impl #visitor_impl_generics ::backwards_compat::__private::InternalMapDispatch<'__de, #tag_mode_ty>
            for __BcVisitor #visitor_ty_generics #visitor_where_clause
        {
            type Value = #value_ty;

            #validate_tag_method

            #dispatch_de_cold_attr
            fn dispatch_tagged<__D2>(
                self,
                __tag: #tag_param_ty,
                __d: __D2,
            ) -> ::core::result::Result<Self::Value, __D2::Error>
            where
                __D2: ::serde::Deserializer<'__de>,
            {
                #dispatch_de_body
            }
        }
    };

    // Adjacent-tagging streaming helper (AdjacentMapDispatch impl).
    let adjacent_dispatch_impl = content_field_opt.map_or_else(TokenStream::new, |content_field| {
        let mut warm_adj_arms = Vec::new();
        let mut cold_adj_arms = Vec::new();
        for group in &merged_arms {
            let cfg_tokens = cfg_attr(group.cfg);
            let pats: Vec<TokenStream> = group
                .arms
                .iter()
                .map(|&(_, tag)| version_mode.tag_match_pattern(tag))
                .collect();
            let tags: Vec<&VersionTag> = group.arms.iter().map(|&(_, tag)| tag).collect();
            let wrap = wrap_merged_tagged_ok(&tags, version_mode, ctx.track_migrated);
            let arm_body = group.arm_trait.map_or_else(
                || {
                    let de_ty = group.de_ty;
                    let conv = group.conv_stmts;
                    quote! {
                        let __val = ::serde::de::MapAccess::next_value::<#de_ty>(__map)?;
                        #conv
                        #wrap
                    }
                },
                |arm_trait| {
                    quote! {
                        let __val = <#target_ty as #arm_trait<'__de>>::__bc_de_adjacent(__map)?;
                        #wrap
                    }
                },
            );
            if group.de_cold {
                cold_adj_arms.push((cfg_tokens, pats, arm_body));
            } else {
                warm_adj_arms.push((cfg_tokens, pats, arm_body));
            }
        }

        let unknown_fallback_expr = quote!({ #unknown_err_expr });
        let (adj_cold_attr, adj_body) = if cold_adj_arms.is_empty() {
            let warm_enum = format_ident!("__BcAdjArm");
            (
                TokenStream::new(),
                emit_hoisted_adjacent_match(
                    &warm_adj_arms,
                    content_field,
                    &warm_enum,
                    &unknown_fallback_expr,
                ),
            )
        } else if warm_adj_arms.is_empty() {
            let cold_enum = format_ident!("__BcAdjArm");
            (
                quote!(#[cold]),
                emit_hoisted_adjacent_match(
                    &cold_adj_arms,
                    content_field,
                    &cold_enum,
                    &unknown_fallback_expr,
                ),
            )
        } else {
            let cold_enum = format_ident!("__BcAdjColdArm");
            let cold_match = emit_hoisted_adjacent_match(
                &cold_adj_arms,
                content_field,
                &cold_enum,
                &unknown_fallback_expr,
            );
            cold_visitor_methods.push(quote! {
                #[cold]
                #[inline(never)]
                fn __bc_de_adj_cold<__M>(
                    self,
                    __tag: #tag_param_ty,
                    __map: &mut __M,
                ) -> ::core::result::Result<#value_ty, __M::Error>
                where
                    __M: ::serde::de::MapAccess<'__de>,
                {
                    #cold_match
                }
            });
            let warm_enum = format_ident!("__BcAdjWarmArm");
            let cold_call = quote!(self.__bc_de_adj_cold(__tag, __map));
            (
                TokenStream::new(),
                emit_hoisted_adjacent_match(&warm_adj_arms, content_field, &warm_enum, &cold_call),
            )
        };

        quote! {
            impl #visitor_impl_generics ::backwards_compat::__private::AdjacentMapDispatch<'__de, #tag_mode_ty>
                for __BcVisitor #visitor_ty_generics #visitor_where_clause
            {
                #adj_cold_attr
                fn dispatch_adjacent_streaming<__M>(
                    self,
                    __tag: #tag_param_ty,
                    __map: &mut __M,
                ) -> ::core::result::Result<Self::Value, __M::Error>
                where
                    __M: ::serde::de::MapAccess<'__de>,
                {
                    #adj_body
                }
            }
        }
    });

    // Untagged dispatch logic (if accepts_untagged).
    let is_single_unconditional_untagged = accepts_untagged
        && ctx.untagged_arms.len() == 1
        && ctx.untagged_arms.first().is_some_and(|arm| arm.cfg.is_none());

    let untagged_fallback_closure = if is_single_unconditional_untagged {
        quote! {
            |__handler, __content| {
                <Self as ::backwards_compat::__private::UntaggedSingleDispatch<'__de>>::dispatch_de(
                    __handler,
                    ::backwards_compat::__private::ContentRefDeserializer::<
                        ::backwards_compat::__private::ContentError,
                    >::new(&__content),
                )
                .map_err(::serde::de::Error::custom)
            }
        }
    } else {
        quote! {
            |__handler, __content| {
                <Self as ::backwards_compat::__private::UntaggedMultiDispatch<'__de>>::dispatch_content(
                    __handler,
                    __content,
                )
                .map_err(::serde::de::Error::custom)
            }
        }
    };

    // visit_map implementation delegating to shared crate-level map scanners.
    let visit_map_method = content_field_opt.map_or_else(
        || {
            if accepts_untagged {
                quote! {
                    fn visit_map<__A>(self, __map: __A) -> ::core::result::Result<Self::Value, __A::Error>
                    where
                        __A: ::serde::de::MapAccess<'__de>,
                    {
                        ::backwards_compat::__private::visit_internal_map_untagged::<
                            #tag_mode_ty,
                            Self,
                            __A,
                            _,
                        >(self, __map, #tag_field, #untagged_fallback_closure)
                    }
                }
            } else {
                quote! {
                    fn visit_map<__A>(self, __map: __A) -> ::core::result::Result<Self::Value, __A::Error>
                    where
                        __A: ::serde::de::MapAccess<'__de>,
                    {
                        ::backwards_compat::__private::visit_internal_map::<#tag_mode_ty, Self, __A>(
                            self,
                            __map,
                            #tag_field,
                        )
                    }
                }
            }
        },
        |content_field| {
            if accepts_untagged {
                quote! {
                    fn visit_map<__A>(self, __map: __A) -> ::core::result::Result<Self::Value, __A::Error>
                    where
                        __A: ::serde::de::MapAccess<'__de>,
                    {
                        ::backwards_compat::__private::visit_adjacent_map_untagged::<
                            #tag_mode_ty,
                            Self,
                            __A,
                            _,
                        >(self, __map, #tag_field, #content_field, #untagged_fallback_closure)
                    }
                }
            } else {
                quote! {
                    fn visit_map<__A>(self, __map: __A) -> ::core::result::Result<Self::Value, __A::Error>
                    where
                        __A: ::serde::de::MapAccess<'__de>,
                    {
                        ::backwards_compat::__private::visit_adjacent_map::<#tag_mode_ty, Self, __A>(
                            self,
                            __map,
                            #tag_field,
                            #content_field,
                        )
                    }
                }
            }
        },
    );

    let expecting_msg = if accepts_untagged {
        "a versioned map or unversioned value"
    } else if content_field_opt.is_some() {
        "a map or sequence"
    } else {
        "a map"
    };

    let (trait_impl, outer_drive) = if !accepts_untagged {
        let extra_visit_methods = content_field_opt.map_or_else(
            || {
                quote! {
                    fn visit_newtype_struct<__D2>(
                        self,
                        __deserializer: __D2,
                    ) -> ::core::result::Result<Self::Value, __D2::Error>
                    where
                        __D2: ::serde::Deserializer<'__de>,
                    {
                        __deserializer.deserialize_any(self)
                    }
                }
            },
            |content_field| {
                let has_warm_seq = merged_arms.iter().any(|g| !g.de_cold);
                let mut warm_seq_arms = Vec::new();
                let mut cold_seq_arms = Vec::new();
                for group in &merged_arms {
                    let cfg_tokens = cfg_attr(group.cfg);
                    let pats: Vec<TokenStream> = group
                        .arms
                        .iter()
                        .map(|&(_, tag)| version_mode.tag_match_pattern(tag))
                        .collect();
                    let tags: Vec<&VersionTag> = group.arms.iter().map(|&(_, tag)| tag).collect();
                    let wrap = wrap_merged_tagged_ok(&tags, version_mode, ctx.track_migrated);
                    let seq_ref = if group.de_cold && has_warm_seq {
                        quote!(__seq)
                    } else {
                        quote!(&mut __seq)
                    };
                    let arm_tokens = group.arm_trait.map_or_else(
                        || {
                            let de_ty = group.de_ty;
                            let conv = group.conv_stmts;
                            quote! {
                                #cfg_tokens
                                #(#pats)|* => {
                                    let ::core::option::Option::Some(__val) = __seq.next_element::<#de_ty>()? else {
                                        return ::core::result::Result::Err(
                                            ::serde::de::Error::invalid_length(1, &self),
                                        );
                                    };
                                    #conv
                                    #wrap
                                }
                            }
                        },
                        |arm_trait| {
                            quote! {
                                #cfg_tokens
                                #(#pats)|* => {
                                    let __val = <#target_ty as #arm_trait<'__de>>::__bc_de_seq(
                                        #seq_ref,
                                        &self,
                                    )?;
                                    #wrap
                                }
                            }
                        },
                    );
                    if group.de_cold {
                        cold_seq_arms.push(arm_tokens);
                    } else {
                        warm_seq_arms.push(arm_tokens);
                    }
                }

                let (visit_seq_cold_attr, seq_body) = if cold_seq_arms.is_empty() {
                    (
                        TokenStream::new(),
                        quote! {
                            match __tag {
                                #(#warm_seq_arms,)*
                                #unknown_version_arm
                            }
                        },
                    )
                } else if warm_seq_arms.is_empty() {
                    (
                        quote!(#[cold]),
                        quote! {
                            match __tag {
                                #(#cold_seq_arms,)*
                                #unknown_version_arm
                            }
                        },
                    )
                } else {
                    cold_visitor_methods.push(quote! {
                        #[cold]
                        #[inline(never)]
                        fn __bc_de_seq_cold<__A>(
                            self,
                            __tag: #tag_param_ty,
                            __seq: &mut __A,
                        ) -> ::core::result::Result<#value_ty, __A::Error>
                        where
                            __A: ::serde::de::SeqAccess<'__de>,
                        {
                            match __tag {
                                #(#cold_seq_arms,)*
                                #unknown_version_arm
                            }
                        }
                    });
                    (
                        TokenStream::new(),
                        quote! {
                            match __tag {
                                #(#warm_seq_arms,)*
                                _ => self.__bc_de_seq_cold(__tag, &mut __seq),
                            }
                        },
                    )
                };

                quote! {
                    fn visit_newtype_struct<__D2>(
                        self,
                        __deserializer: __D2,
                    ) -> ::core::result::Result<Self::Value, __D2::Error>
                    where
                        __D2: ::serde::Deserializer<'__de>,
                    {
                        __deserializer.deserialize_struct("", &[#tag_field, #content_field], self)
                    }

                    #visit_seq_cold_attr
                    fn visit_seq<__A>(self, mut __seq: __A) -> ::core::result::Result<Self::Value, __A::Error>
                    where
                        __A: ::serde::de::SeqAccess<'__de>,
                    {
                        let ::core::option::Option::Some(__tag_val) =
                            __seq.next_element::<#tag_de_ty>()?
                        else {
                            return ::core::result::Result::Err(::serde::de::Error::invalid_length(0, &self));
                        };
                        let __tag = #tag_val_arg;
                        #seq_body
                    }
                }
            },
        );

        let visitor_impl = quote! {
            impl #visitor_impl_generics ::serde::de::Visitor<'__de> for __BcVisitor #visitor_ty_generics #visitor_where_clause {
                type Value = #value_ty;

                fn expecting(&self, __formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    __formatter.write_str(#expecting_msg)
                }

                #visit_map_method
                #extra_visit_methods
            }
        };
        let drive = content_field_opt.map_or_else(
            || quote!(__deserializer.deserialize_any(__visitor)),
            |content_field| {
                quote!(__deserializer.deserialize_struct("", &[#tag_field, #content_field], __visitor))
            },
        );
        (visitor_impl, drive)
    } else if is_single_unconditional_untagged {
        let arm = ctx
            .untagged_arms
            .first()
            .expect("single unconditional untagged arm");
        let de_ty = &arm.de_ty;
        let conv = &arm.conv_stmts;
        let wrap = wrap_untagged_ok();
        let cold_attrs = if arm.de_cold {
            quote! {
                #[cold]
                #[inline(never)]
            }
        } else {
            TokenStream::new()
        };

        let dispatch_impl = quote! {
            impl #visitor_impl_generics ::backwards_compat::__private::UntaggedSingleDispatch<'__de>
                for __BcVisitor #visitor_ty_generics #visitor_where_clause
            {
                type Value = #value_ty;

                fn expecting(&self, __formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    __formatter.write_str(#expecting_msg)
                }

                #visit_map_method

                #cold_attrs
                fn dispatch_de<__D2>(
                    self,
                    __d: __D2,
                ) -> ::core::result::Result<Self::Value, __D2::Error>
                where
                    __D2: ::serde::Deserializer<'__de>,
                {
                    let __val = <#de_ty as ::serde::Deserialize<'__de>>::deserialize(__d)?;
                    #conv
                    #wrap
                }
            }
        };
        let drive = quote! {
            __deserializer.deserialize_any(
                ::backwards_compat::__private::UntaggedSingleVisitor(__visitor),
            )
        };
        (dispatch_impl, drive)
    } else {
        let wrap = wrap_untagged_ok();
        let num_arms = ctx.untagged_arms.len();
        // Find the start of any trailing suffix of cold untagged arms so they can share
        // a single `#[cold] #[inline(never)]` fallback along with the mismatch error.
        let first_trailing_cold = ctx
            .untagged_arms
            .iter()
            .rposition(|arm| !arm.de_cold)
            .map_or(0, |last_warm| last_warm + 1);

        let emit_inline_untagged_arm = |arm: &UntaggedArm| -> TokenStream {
            let cfg_tokens = cfg_attr(arm.cfg);
            arm.arm_trait.as_ref().map_or_else(
                || {
                    let de_ty = &arm.de_ty;
                    let conv = &arm.conv_stmts;
                    quote! {
                        #cfg_tokens
                        if let ::core::result::Result::Ok(__val) =
                            <#de_ty as ::serde::Deserialize<'__de>>::deserialize(
                                ::backwards_compat::__private::ContentRefDeserializer::<
                                    ::backwards_compat::__private::ContentError,
                                >::new(&__content),
                            )
                        {
                            #conv
                            return #wrap;
                        }
                    }
                },
                |arm_trait| {
                    quote! {
                        #cfg_tokens
                        if let ::core::option::Option::Some(__val) =
                            <#target_ty as #arm_trait<'__de>>::__bc_try_untagged(
                                ::backwards_compat::__private::ContentRefDeserializer::<
                                    ::backwards_compat::__private::ContentError,
                                >::new(&__content),
                            )?
                        {
                            return #wrap;
                        }
                    }
                },
            )
        };

        let leading_try_arms: Vec<TokenStream> = ctx
            .untagged_arms
            .iter()
            .take(first_trailing_cold)
            .enumerate()
            .map(|(idx, arm)| {
                if arm.de_cold && arm.arm_trait.is_none() {
                    let cfg_tokens = cfg_attr(arm.cfg);
                    let de_ty = &arm.de_ty;
                    let conv = &arm.conv_stmts;
                    let helper_ident = format_ident!("__bc_de_untagged_cold_{idx}");
                    cold_visitor_methods.push(quote! {
                        #cfg_tokens
                        #[cold]
                        #[inline(never)]
                        fn #helper_ident(
                            __content: &::backwards_compat::__private::Content<'__de>,
                        ) -> ::core::result::Result<
                            ::core::option::Option<#target_ty>,
                            ::backwards_compat::__private::ContentError,
                        > {
                            if let ::core::result::Result::Ok(__val) =
                                <#de_ty as ::serde::Deserialize<'__de>>::deserialize(
                                    ::backwards_compat::__private::ContentRefDeserializer::<
                                        ::backwards_compat::__private::ContentError,
                                    >::new(__content),
                                )
                            {
                                #conv
                                return ::core::result::Result::Ok(::core::option::Option::Some(__val));
                            }
                            ::core::result::Result::Ok(::core::option::Option::None)
                        }
                    });
                    quote! {
                        #cfg_tokens
                        if let ::core::option::Option::Some(__val) = Self::#helper_ident(&__content)? {
                            return #wrap;
                        }
                    }
                } else {
                    emit_inline_untagged_arm(arm)
                }
            })
            .collect();

        let (dispatch_content_cold_attr, dispatch_content_body) = if first_trailing_cold == 0 {
            let trailing_cold_arms: Vec<TokenStream> =
                ctx.untagged_arms.iter().map(emit_inline_untagged_arm).collect();
            (
                quote!(#[cold]),
                quote! {
                    #(#trailing_cold_arms)*
                    ::core::result::Result::Err(::serde::de::Error::custom(
                        "data did not match any unversioned schema variant",
                    ))
                },
            )
        } else if first_trailing_cold < num_arms {
            let trailing_cold_arms: Vec<TokenStream> = ctx
                .untagged_arms
                .iter()
                .skip(first_trailing_cold)
                .map(emit_inline_untagged_arm)
                .collect();
            cold_visitor_methods.push(quote! {
                #[cold]
                #[inline(never)]
                fn __bc_de_untagged_cold(
                    __content: ::backwards_compat::__private::Content<'__de>,
                ) -> ::core::result::Result<#value_ty, ::backwards_compat::__private::ContentError> {
                    #(#trailing_cold_arms)*
                    ::core::result::Result::Err(::serde::de::Error::custom(
                        "data did not match any unversioned schema variant",
                    ))
                }
            });
            (
                TokenStream::new(),
                quote! {
                    #(#leading_try_arms)*
                    Self::__bc_de_untagged_cold(__content)
                },
            )
        } else {
            (
                TokenStream::new(),
                quote! {
                    #(#leading_try_arms)*
                    ::core::result::Result::Err(::serde::de::Error::custom(
                        "data did not match any unversioned schema variant",
                    ))
                },
            )
        };

        let dispatch_impl = quote! {
            impl #visitor_impl_generics ::backwards_compat::__private::UntaggedMultiDispatch<'__de>
                for __BcVisitor #visitor_ty_generics #visitor_where_clause
            {
                type Value = #value_ty;

                fn expecting(&self, __formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    __formatter.write_str(#expecting_msg)
                }

                #visit_map_method

                #dispatch_content_cold_attr
                fn dispatch_content(
                    self,
                    __content: ::backwards_compat::__private::Content<'__de>,
                ) -> ::core::result::Result<Self::Value, ::backwards_compat::__private::ContentError> {
                    #dispatch_content_body
                }
            }
        };
        let drive = quote! {
            __deserializer.deserialize_any(
                ::backwards_compat::__private::UntaggedMultiVisitor(__visitor),
            )
        };
        (dispatch_impl, drive)
    };

    let cold_visitor_impl = if cold_visitor_methods.is_empty() {
        TokenStream::new()
    } else {
        quote! {
            impl #visitor_impl_generics __BcVisitor #visitor_ty_generics #visitor_where_clause {
                #(#cold_visitor_methods)*
            }
        }
    };

    let (visitor_struct_def, visitor_init) = if ctx.track_migrated {
        (
            quote! {
                #[allow(non_camel_case_types, dead_code, reason = "internal streaming visitor")]
                struct __BcVisitor #visitor_impl_generics (
                    ::core::option::Option<&'__v mut ::core::option::Option<#version_ty>>,
                    ::core::marker::PhantomData<fn() -> #target_ty>,
                    ::core::marker::PhantomData<&'__de ()>,
                ) #de_orig_where_clause;
            },
            quote! {
                let __visitor = __BcVisitor(
                    __out_ver,
                    ::core::marker::PhantomData::<fn() -> #target_ty>,
                    ::core::marker::PhantomData::<&'__de ()>,
                );
            },
        )
    } else {
        (
            quote! {
                #[allow(non_camel_case_types, dead_code, reason = "internal streaming visitor")]
                struct __BcVisitor #visitor_impl_generics (
                    ::core::marker::PhantomData<fn() -> #target_ty>,
                    ::core::marker::PhantomData<&'__de ()>,
                ) #de_orig_where_clause;
            },
            quote! {
                let __visitor: __BcVisitor #visitor_ty_generics = __BcVisitor(
                    ::core::marker::PhantomData,
                    ::core::marker::PhantomData,
                );
            },
        )
    };

    quote! {
        #visitor_struct_def

        #cold_visitor_impl

        #internal_dispatch_impl
        #adjacent_dispatch_impl

        #trait_impl

        #visitor_init
        #outer_drive
    }
}

pub fn generate_deserialize_core(
    input: &BackwardsCompatInput,
    dag_plan: &DagPlan,
    wire_mode: SelfWireMode<'_>,
    track_migrated: bool,
) -> syn::Result<DeserializeCore> {
    let target_ty = &input.target_ty;
    let version_mode = VersionMode::from_input(input);
    let (orig_impl_generics, ty_generics, orig_where_clause) = input.generics.split_for_impl();
    let is_generic = input.generics.type_params().next().is_some();
    let tagging_kind = if input.external {
        ArmTaggingKind::External
    } else if input.content_field.is_some() {
        ArmTaggingKind::Adjacent
    } else {
        ArmTaggingKind::Internal
    };

    let de_generics = build_de_generics(&input.generics);
    let (de_impl_generics, _, de_orig_where_clause) = de_generics.split_for_impl();
    let mut visitor_generics = de_generics.clone();
    if track_migrated {
        visitor_generics.params.insert(0, syn::parse_quote!('__v));
    }
    let (visitor_impl_generics, visitor_ty_generics, _) = visitor_generics.split_for_impl();

    let mut tagged_arms = Vec::new();
    let mut supported_str_items = Vec::new();
    let mut supported_str_raw = Vec::new();
    let mut disabled_checks = Vec::new();
    let mut has_any_gated_tagged = false;
    let mut helper_defs_list = Vec::new();
    let mut migration_pool = MigrationHelperPool::new();

    let mut base_wc = de_orig_where_clause.cloned().unwrap_or_else(|| syn::WhereClause {
        where_token: syn::token::Where::default(),
        predicates: syn::punctuated::Punctuated::new(),
    });
    let mut seen_de_tys: HashSet<String> = HashSet::new();
    let mut seen_tagged_arm_traits: HashMap<(String, String, String, bool), syn::Ident> = HashMap::new();

    for (i, v) in input.versions.iter().enumerate() {
        if v.tag.is_untagged() {
            continue;
        }
        let Some(path) = dag_plan.paths.get(i) else {
            continue;
        };
        let cfg_tokens = cfg_attr(path.cfg.as_ref());
        let de_ty = resolve_de_ty(
            &v.ty,
            target_ty,
            &ty_generics,
            wire_mode,
            "using the domain struct as the active wire format is only supported when using the #[backwards_compat] attribute macro",
        )?;
        let conv_stmts = generate_arm_conversion_stmts(
            &v.ty,
            target_ty,
            Some(path),
            wire_mode,
            &mut migration_pool,
            v.de_cold,
        );

        let arm_trait = if is_generic {
            if let Some(ref pred) = path.cfg {
                let key = (
                    pred.to_string(),
                    de_ty.to_string(),
                    conv_stmts.to_string(),
                    v.de_cold,
                );
                let trait_ident = match seen_tagged_arm_traits.entry(key) {
                    Entry::Occupied(entry) => entry.get().clone(),
                    Entry::Vacant(entry) => {
                        let trait_ident = format_ident!("__BcArm_{i}");
                        helper_defs_list.push(emit_tagged_arm_trait(
                            &trait_ident,
                            pred,
                            &de_ty,
                            &conv_stmts,
                            target_ty,
                            &de_impl_generics,
                            de_orig_where_clause,
                            tagging_kind,
                            v.de_cold,
                        ));
                        base_wc
                            .predicates
                            .push(syn::parse_quote!(#target_ty: #trait_ident<'__de>));
                        entry.insert(trait_ident).clone()
                    }
                };
                Some(trait_ident)
            } else {
                let key = de_ty.to_string();
                if seen_de_tys.insert(key) {
                    base_wc
                        .predicates
                        .push(syn::parse_quote!(#de_ty: ::serde::Deserialize<'__de>));
                }
                None
            }
        } else {
            None
        };

        tagged_arms.push(TaggedArm {
            tag: &v.tag,
            is_alias: v.is_alias,
            is_current: v.tag.matches(&input.current_version),
            hop_count: path.steps.len(),
            decl_idx: i,
            de_cold: v.de_cold,
            de_ty,
            conv_stmts,
            cfg: path.cfg.as_ref(),
            arm_trait,
        });

        let disp = tag_display_str(&v.tag);
        supported_str_items.push(quote! { #cfg_tokens #disp });
        supported_str_raw.push(disp);

        if let Some(ref pred) = path.cfg {
            has_any_gated_tagged = true;
            disabled_checks.push(quote! { #[cfg(not(#pred))] () });
        }
    }

    let has_declared_current = input
        .versions
        .iter()
        .any(|v| v.tag.matches(&input.current_version));

    if dag_plan.target_is_wire && !has_declared_current {
        let de_ty = resolve_de_ty(
            target_ty,
            target_ty,
            &ty_generics,
            wire_mode,
            "using the domain struct as the active wire format is only supported when using the #[backwards_compat] attribute macro",
        )?;
        let conv_stmts =
            generate_arm_conversion_stmts(target_ty, target_ty, None, wire_mode, &mut migration_pool, false);

        if is_generic {
            let key = de_ty.to_string();
            if seen_de_tys.insert(key) {
                base_wc
                    .predicates
                    .push(syn::parse_quote!(#de_ty: ::serde::Deserialize<'__de>));
            }
        }

        tagged_arms.push(TaggedArm {
            tag: &input.current_version,
            is_alias: false,
            is_current: true,
            hop_count: 0,
            decl_idx: input.versions.len(),
            de_cold: false,
            de_ty,
            conv_stmts,
            cfg: None,
            arm_trait: None,
        });

        let disp = tag_display_str(&input.current_version);
        supported_str_items.push(quote!(#disp));
        supported_str_raw.push(disp);
    }

    let untagged_entries: Vec<_> = input
        .versions
        .iter()
        .enumerate()
        .filter(|(_, v)| v.tag.is_untagged())
        .collect();

    let mut untagged_arms = Vec::new();
    let mut untagged_wc = base_wc.clone();
    let mut seen_untagged_de_tys = seen_de_tys;

    for &(idx, untagged_v) in &untagged_entries {
        let path = dag_plan.paths.get(idx);
        let cfg = path.and_then(|p| p.cfg.as_ref());
        let de_ty = resolve_de_ty(
            &untagged_v.ty,
            target_ty,
            &ty_generics,
            wire_mode,
            "using the domain struct as the unversioned wire format is only supported when using the #[backwards_compat] attribute macro",
        )?;
        let conv_stmts = generate_arm_conversion_stmts(
            &untagged_v.ty,
            target_ty,
            path,
            wire_mode,
            &mut migration_pool,
            untagged_v.de_cold,
        );

        let arm_trait = if is_generic {
            if let Some(pred) = cfg {
                let trait_ident = format_ident!("__BcArm_{}", idx);
                helper_defs_list.push(emit_untagged_arm_trait(
                    &trait_ident,
                    pred,
                    &de_ty,
                    &conv_stmts,
                    target_ty,
                    &de_impl_generics,
                    de_orig_where_clause,
                    untagged_v.de_cold,
                ));
                untagged_wc
                    .predicates
                    .push(syn::parse_quote!(#target_ty: #trait_ident<'__de>));
                Some(trait_ident)
            } else {
                let key = de_ty.to_string();
                if seen_untagged_de_tys.insert(key) {
                    untagged_wc
                        .predicates
                        .push(syn::parse_quote!(#de_ty: ::serde::Deserialize<'__de>));
                }
                None
            }
        } else {
            None
        };

        untagged_arms.push(UntaggedArm {
            de_cold: untagged_v.de_cold,
            de_ty,
            conv_stmts,
            cfg,
            arm_trait,
        });
    }

    let migration_helpers = migration_pool.emit_helpers(target_ty, &orig_impl_generics, orig_where_clause);
    if !migration_helpers.is_empty() {
        helper_defs_list.push(migration_helpers);
    }

    let current_int = match input.current_version {
        VersionTag::Int(n) => n,
        VersionTag::String(_) | VersionTag::Untagged => 0,
    };

    let has_disabled_init = if has_any_gated_tagged {
        quote! {
            let __disabled: &[()] = &[#(#disabled_checks,)*];
            let __has_disabled = !__disabled.is_empty();
        }
    } else {
        quote! {
            let __has_disabled = false;
        }
    };

    let base_where_clause = non_empty_where_clause(base_wc);
    let untagged_where_clause = non_empty_where_clause(untagged_wc);

    let supported_joined_owned = (!has_any_gated_tagged).then(|| supported_str_raw.join(", "));

    let visitor_ctx = VisitorContext {
        input,
        version_mode,
        visitor_impl_generics: &visitor_impl_generics,
        visitor_ty_generics: &visitor_ty_generics,
        de_orig_where_clause,
        tagged_arms: &tagged_arms,
        untagged_arms: &untagged_arms,
        supported_str_items: &supported_str_items,
        supported_joined: supported_joined_owned.as_deref(),
        current_int,
        has_disabled_init: &has_disabled_init,
        track_migrated,
    };

    let untagged_overall_cfg =
        if untagged_arms.is_empty() || untagged_arms.iter().any(|arm| arm.cfg.is_none()) {
            None
        } else {
            combine_cfg_any(untagged_arms.iter().filter_map(|arm| arm.cfg))
        };

    let base_body = if untagged_arms.is_empty() || untagged_overall_cfg.is_some() {
        emit_visitor_body(&visitor_ctx, base_where_clause.as_ref(), false)
    } else {
        TokenStream::new()
    };

    let untagged = if untagged_arms.is_empty() {
        None
    } else {
        let body = emit_visitor_body(&visitor_ctx, untagged_where_clause.as_ref(), true);
        Some(UntaggedDeserializeCore {
            overall_cfg: untagged_overall_cfg,
            where_clause: untagged_where_clause,
            body,
        })
    };

    Ok(DeserializeCore {
        helper_defs: quote!(#(#helper_defs_list)*),
        base_where_clause,
        base_body,
        untagged,
    })
}
