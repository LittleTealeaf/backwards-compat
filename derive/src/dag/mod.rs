use quote::ToTokens as _;
use std::collections::{HashMap, HashSet};
use syn::{Error, Result, Type};

use crate::parse::{
    BackwardsCompatInput, ExplicitNext, LegacyAttrWarning, SerializeConvertMode, VersionEntry, VersionTag,
};

#[derive(Debug, Clone)]
#[allow(dead_code, reason = "debug and DAG introspection fields")]
pub struct MigrationStep {
    pub from_ty: Type,
    pub to_ty: Type,
    pub fallible: bool,
    pub with_fn: Option<syn::ExprPath>,
}

#[derive(Debug, Clone)]
#[allow(dead_code, reason = "debug and DAG introspection fields")]
pub struct ResolvedPath {
    pub tag: VersionTag,
    pub steps: Vec<MigrationStep>,
    pub cfg: Option<proc_macro2::TokenStream>,
}

fn dedup_predicates<'a, I>(predicates: I) -> Vec<&'a proc_macro2::TokenStream>
where
    I: IntoIterator<Item = &'a proc_macro2::TokenStream>,
{
    let mut seen = HashSet::new();
    let mut deduped = Vec::new();
    for p in predicates {
        if seen.insert(p.to_string()) {
            deduped.push(p);
        }
    }
    deduped
}

/// Combines zero or more `#[cfg(...)]` predicates with `all(...)`, deduplicating in insertion order.
pub fn combine_cfg_all<'a, I>(predicates: I) -> Option<proc_macro2::TokenStream>
where
    I: IntoIterator<Item = &'a proc_macro2::TokenStream>,
{
    let deduped = dedup_predicates(predicates);
    match deduped.as_slice() {
        [] => None,
        [single] => Some((*single).clone()),
        many => Some(quote::quote!(all(#(#many),*))),
    }
}

/// Combines zero or more `#[cfg(...)]` predicates with `any(...)`, deduplicating in insertion order.
pub fn combine_cfg_any<'a, I>(predicates: I) -> Option<proc_macro2::TokenStream>
where
    I: IntoIterator<Item = &'a proc_macro2::TokenStream>,
{
    let deduped = dedup_predicates(predicates);
    match deduped.as_slice() {
        [] => None,
        [single] => Some((*single).clone()),
        many => Some(quote::quote!(any(#(#many),*))),
    }
}

impl ResolvedPath {
    #[allow(dead_code, reason = "used by DAG unit tests")]
    pub fn is_fallible(&self) -> bool {
        self.steps.iter().any(|s| s.fallible)
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code, reason = "fields used in macro code generation")]
pub struct DagPlan {
    pub paths: Vec<ResolvedPath>,
    pub target_is_wire: bool,
    pub serialize_wire_ty: Type,
    pub serialize_target_is_wire: bool,
    pub serialize_mode: SerializeConvertMode,
    pub warnings: Vec<LegacyAttrWarning>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum NextTarget {
    TerminalTarget,
    VersionIndex(usize),
}

#[derive(PartialEq, Eq, Hash)]
enum SerializeModeKey {
    Into,
    TryInto,
    With(String),
    TryWith(String),
}

impl SerializeModeKey {
    fn from_mode(mode: &SerializeConvertMode) -> Self {
        match mode {
            SerializeConvertMode::Into => Self::Into,
            SerializeConvertMode::TryInto => Self::TryInto,
            SerializeConvertMode::With(p) => Self::With(p.to_token_stream().to_string()),
            SerializeConvertMode::TryWith(p) => Self::TryWith(p.to_token_stream().to_string()),
        }
    }
}

#[derive(PartialEq, Eq, Hash)]
struct IdenticalRowKey<'a> {
    ty: &'a Type,
    next_target: NextTarget,
    with_fn: Option<String>,
    cfgs: Vec<String>,
    serialize: Option<SerializeModeKey>,
    serializable: Option<SerializeModeKey>,
    /// Bitmask of `(fallible, is_current, de_cold, ser_cold, de_hot, ser_hot)`.
    flags: u8,
}

/// Resolves an explicit `=> <Type>` transition target to either `TerminalTarget` or a concrete
/// version entry index.
///
/// Resolution order:
/// 1. Matches `input.target_ty` (`Self`) -> `NextTarget::TerminalTarget`.
/// 2. Matches the source entry's own type -> self-loop error.
/// 3. Matches the first concrete (non-untagged) entry per pipe-alias group with `cand.ty == *next_ty`:
///    - Rejects types that only appear on unversioned `_` entries or match no declared version.
///    - For unconditional sources, prefers unconditional candidates when present.
///    - Returns an ambiguity error whenever more than one candidate row matches.
fn resolve_type_target(
    input: &BackwardsCompatInput,
    v: &VersionEntry,
    next_ty: &Type,
    next_span: proc_macro2::Span,
) -> Result<NextTarget> {
    if next_ty == &input.target_ty {
        return Ok(NextTarget::TerminalTarget);
    }
    if next_ty == &v.ty {
        return Err(Error::new(
            next_span,
            format!("self-loop transition in version `{}`", v.tag),
        ));
    }

    let mut all_tagged_primary: Vec<(usize, &VersionEntry)> = Vec::new();
    let mut group_has_concrete = false;
    for (idx, cand) in input.versions.iter().enumerate() {
        if !cand.is_alias {
            group_has_concrete = false;
        }
        if !group_has_concrete && !cand.tag.is_untagged() {
            group_has_concrete = true;
            if cand.ty == *next_ty {
                all_tagged_primary.push((idx, cand));
            }
        }
    }

    if all_tagged_primary.is_empty() {
        if input
            .versions
            .iter()
            .any(|cand| cand.tag.is_untagged() && cand.ty == *next_ty)
        {
            return Err(Error::new(
                next_span,
                format!(
                    "target type `{}` only appears on unversioned `_` entries and cannot be targeted by `=>`",
                    next_ty.to_token_stream()
                ),
            ));
        }
        return Err(Error::new(
            next_span,
            format!(
                "target type `{}` does not match any declared version or `Self`",
                next_ty.to_token_stream()
            ),
        ));
    }

    let candidates: Vec<(usize, &VersionEntry)> = if v.cfgs.is_empty() {
        let unconditional: Vec<(usize, &VersionEntry)> = all_tagged_primary
            .iter()
            .copied()
            .filter(|(_, cand)| cand.cfgs.is_empty())
            .collect();
        if unconditional.is_empty() {
            all_tagged_primary
        } else {
            unconditional
        }
    } else {
        all_tagged_primary
    };

    if let [(idx, _)] = candidates.as_slice() {
        return Ok(NextTarget::VersionIndex(*idx));
    }

    let tags = candidates
        .iter()
        .map(|(_, cand)| format!("`{}`", cand.tag))
        .collect::<Vec<_>>()
        .join(", ");
    Err(Error::new(
        next_span,
        format!(
            "target type `{}` is ambiguous (matched by versions {tags}); specify a version tag with `=>` instead",
            next_ty.to_token_stream()
        ),
    ))
}

pub fn resolve_dag(input: &BackwardsCompatInput) -> Result<DagPlan> {
    let n = input.versions.len();
    if n == 0 {
        return Ok(DagPlan {
            paths: Vec::new(),
            target_is_wire: true,
            serialize_wire_ty: input.target_ty.clone(),
            serialize_target_is_wire: true,
            serialize_mode: SerializeConvertMode::Into,
            warnings: Vec::new(),
        });
    }

    // Pre-index first occurrence of each version tag in O(N) for O(1) tag lookups.
    let mut tag_to_first_idx: HashMap<&VersionTag, usize> = HashMap::with_capacity(n);
    for (idx, v) in input.versions.iter().enumerate() {
        tag_to_first_idx.entry(&v.tag).or_insert(idx);
    }

    let current_idx_opt = tag_to_first_idx.get(&input.current_version).copied();

    // Group pipe-aliased entries (`1 | 2: Type`) under a shared row ID and precompute
    // the first entry index of the next row in O(N) so sequential hops never step between
    // sibling aliases on the same row.
    let mut row_ids: Vec<usize> = Vec::with_capacity(n);
    let mut current_row = 0usize;
    for (idx, v) in input.versions.iter().enumerate() {
        if idx > 0 && !v.is_alias {
            current_row += 1;
        }
        row_ids.push(current_row);
    }

    let current_row_id = current_idx_opt.and_then(|idx| row_ids.get(idx).copied());
    let is_on_current_row =
        |idx: usize| current_row_id.is_some() && row_ids.get(idx).copied() == current_row_id;

    let mut next_row_start: Vec<Option<usize>> = vec![None; n];
    let mut next_start: Option<usize> = None;
    for idx in (0..n).rev() {
        if let Some(slot) = next_row_start.get_mut(idx) {
            *slot = next_start;
        }
        if idx > 0 && row_ids.get(idx) != row_ids.get(idx - 1) {
            next_start = Some(idx);
        }
    }

    // Determine the next step for each version
    let mut next_targets: Vec<NextTarget> = Vec::with_capacity(n);

    for (i, v) in input.versions.iter().enumerate() {
        if let Some(ref explicit_next) = v.explicit_next {
            match explicit_next {
                ExplicitNext::SelfTarget(_) => {
                    next_targets.push(NextTarget::TerminalTarget);
                }
                ExplicitNext::Type(next_ty, next_span) => {
                    next_targets.push(resolve_type_target(input, v, next_ty, *next_span)?);
                }
                ExplicitNext::Tag(next_tag, next_span) => {
                    let next_span = *next_span;
                    if next_tag.matches(&v.tag) {
                        return Err(Error::new(
                            next_span,
                            format!("self-loop transition in version `{}`", v.tag),
                        ));
                    }

                    if next_tag.matches(&input.current_version) {
                        if let Some(target_idx) = current_idx_opt {
                            if target_idx == i {
                                return Err(Error::new(
                                    next_span,
                                    format!("self-loop transition in version `{}`", v.tag),
                                ));
                            }
                            next_targets.push(NextTarget::VersionIndex(target_idx));
                        } else {
                            next_targets.push(NextTarget::TerminalTarget);
                        }
                    } else if let Some(&target_idx) = tag_to_first_idx.get(next_tag) {
                        next_targets.push(NextTarget::VersionIndex(target_idx));
                    } else {
                        return Err(Error::new(
                            next_span,
                            format!("target version `{next_tag}` does not exist"),
                        ));
                    }
                }
            }
        } else {
            // explicit_next is None
            if is_on_current_row(i) || v.tag.matches(&input.current_version) {
                next_targets.push(NextTarget::TerminalTarget);
            } else if let Some(next_row_idx) = next_row_start.get(i).copied().flatten() {
                next_targets.push(NextTarget::VersionIndex(next_row_idx));
            } else if let Some(target_idx) = current_idx_opt {
                if target_idx == i {
                    next_targets.push(NextTarget::TerminalTarget);
                } else {
                    next_targets.push(NextTarget::VersionIndex(target_idx));
                }
            } else {
                next_targets.push(NextTarget::TerminalTarget);
            }
        }
    }

    // Pre-index latest occurrences of each type (explicit/any, unconditional/any) in O(N).
    let mut last_explicit_any: HashMap<&Type, usize> = HashMap::with_capacity(n);
    let mut last_explicit_uncond: HashMap<&Type, usize> = HashMap::with_capacity(n);
    let mut last_any: HashMap<&Type, usize> = HashMap::with_capacity(n);
    let mut last_uncond: HashMap<&Type, usize> = HashMap::with_capacity(n);
    for (idx, cand) in input.versions.iter().enumerate() {
        last_any.insert(&cand.ty, idx);
        if cand.cfgs.is_empty() {
            last_uncond.insert(&cand.ty, idx);
        }
        if cand.explicit_next.is_some() {
            last_explicit_any.insert(&cand.ty, idx);
            if cand.cfgs.is_empty() {
                last_explicit_uncond.insert(&cand.ty, idx);
            }
        }
    }

    // Guard against duplicate-type transition inheritance jumping over an intermediate row of the
    // same type that defines a `with`/`try_with` migration function.
    let has_intermediate_with_fn = |from_idx: usize, to_idx: usize, ty: &Type, uncond_only: bool| {
        let from_row = row_ids.get(from_idx).copied();
        ((from_idx + 1)..to_idx).any(|mid| {
            row_ids.get(mid).copied() != from_row
                && input.versions.get(mid).is_some_and(|cand| {
                    cand.ty == *ty && cand.with_fn.is_some() && (!uncond_only || cand.cfgs.is_empty())
                })
        })
    };

    // Separate rows sharing a wire type without an explicit `=>` or `#[migrate(...)]` inherit
    // the transition target and converter from a matching row of the same type. This enables
    // per-row attributes (such as `#[serialize]`, `#[cfg(...)]`, or unversioned `_`) without
    // duplicating transitions.
    let mut transition_sources: Vec<usize> = (0..n).collect();
    for (i, v) in input.versions.iter().enumerate() {
        if v.explicit_next.is_none()
            && !is_on_current_row(i)
            && !v.tag.matches(&input.current_version)
            && !v.has_migrate_attr
            && v.with_fn.is_none()
        {
            let uncond_only = v.cfgs.is_empty();
            let explicit_same_idx = if uncond_only {
                last_explicit_uncond.get(&v.ty).copied()
            } else {
                last_explicit_any.get(&v.ty).copied()
            };
            if let Some(src_idx) = explicit_same_idx
                && !has_intermediate_with_fn(i, src_idx, &v.ty, uncond_only)
                && let Some(target) = next_targets.get(src_idx).copied()
                && target != NextTarget::VersionIndex(i)
                && let Some(slot) = next_targets.get_mut(i)
            {
                *slot = target;
                if let Some(src_slot) = transition_sources.get_mut(i) {
                    *src_slot = src_idx;
                }
            } else if explicit_same_idx.is_none() {
                let last_same_idx = if uncond_only {
                    last_uncond.get(&v.ty).copied().unwrap_or(i)
                } else {
                    last_any.get(&v.ty).copied().unwrap_or(i)
                };
                if last_same_idx > i
                    && !has_intermediate_with_fn(i, last_same_idx, &v.ty, uncond_only)
                    && let Some(target) = next_targets.get(last_same_idx).copied()
                    && target != NextTarget::VersionIndex(i)
                    && let Some(slot) = next_targets.get_mut(i)
                {
                    *slot = target;
                    if let Some(src_slot) = transition_sources.get_mut(i) {
                        *src_slot = last_same_idx;
                    }
                }
            }
        }
    }

    // Warn when two separate rows have zero differences (same wire type, resolved transition,
    // converter, cfgs, temperature, and serialization/current attributes) and can be combined
    // into a single `|`-delimited row.
    let mut warnings: Vec<LegacyAttrWarning> = Vec::new();
    let mut seen_rows: HashSet<IdenticalRowKey<'_>> = HashSet::with_capacity(n);
    for (i, v) in input.versions.iter().enumerate() {
        if i > 0 && v.is_alias {
            continue;
        }
        let Some(&next_target) = next_targets.get(i) else {
            continue;
        };
        let src_idx = transition_sources.get(i).copied().unwrap_or(i);
        let src_entry = input.versions.get(src_idx).unwrap_or(v);
        let flags = u8::from(src_entry.fallible)
            | (u8::from(v.is_current) << 1)
            | (u8::from(v.de_cold) << 2)
            | (u8::from(v.ser_cold) << 3)
            | (u8::from(v.de_hot) << 4)
            | (u8::from(v.ser_hot) << 5);
        let key = IdenticalRowKey {
            ty: &v.ty,
            next_target,
            with_fn: src_entry
                .with_fn
                .as_ref()
                .map(|p| p.to_token_stream().to_string()),
            cfgs: v.cfgs.iter().map(|c| c.tokens.to_string()).collect(),
            serialize: v.serialize.as_ref().map(SerializeModeKey::from_mode),
            serializable: v.serializable.as_ref().map(SerializeModeKey::from_mode),
            flags,
        };
        if !seen_rows.insert(key) {
            warnings.push(LegacyAttrWarning {
                span: v.tag_span,
                note: "combine identical items in the same list (e.g. `1 | 2: Type`)",
            });
        }
    }

    // Cycle detection via O(N) 3-color traversal (0 = unvisited, 1 = visiting, 2 = acyclic).
    let mut visit_state = vec![0u8; n];
    let mut path_nodes = Vec::new();
    for (i, v) in input.versions.iter().enumerate() {
        if visit_state.get(i).copied() == Some(2) {
            continue;
        }
        path_nodes.clear();
        let mut curr = i;
        while let Some(&state) = visit_state.get(curr) {
            if state == 2 {
                break;
            }
            if state == 1 {
                return Err(Error::new(
                    v.tag_span,
                    format!(
                        "cycle detected in backwards_compat migration graph starting at version `{}`",
                        v.tag
                    ),
                ));
            }
            if let Some(slot) = visit_state.get_mut(curr) {
                *slot = 1;
            }
            path_nodes.push(curr);
            match next_targets.get(curr).copied() {
                Some(NextTarget::VersionIndex(next_idx)) => curr = next_idx,
                Some(NextTarget::TerminalTarget) | None => break,
            }
        }
        for &node in &path_nodes {
            if let Some(slot) = visit_state.get_mut(node) {
                *slot = 2;
            }
        }
    }

    // Build resolved paths
    let mut paths = Vec::with_capacity(n);
    for (i, v) in input.versions.iter().enumerate() {
        let mut steps = Vec::new();
        let mut path_cfgs: Vec<&proc_macro2::TokenStream> = v.cfgs.iter().map(|c| &c.tokens).collect();
        let mut curr_node = i;
        let mut curr_ty = v.ty.clone();

        while let Some(&target) = next_targets.get(curr_node) {
            match target {
                NextTarget::TerminalTarget => {
                    let transition_node = transition_sources.get(curr_node).copied().unwrap_or(curr_node);
                    let transition_entry = input.versions.get(transition_node);
                    let fallible = transition_entry.is_some_and(|node| node.fallible);
                    let with_fn = transition_entry.and_then(|node| node.with_fn.clone());
                    let has_migrate_attr = transition_entry.is_some_and(|node| node.has_migrate_attr);
                    if curr_ty != input.target_ty {
                        steps.push(MigrationStep {
                            from_ty: curr_ty,
                            to_ty: input.target_ty.clone(),
                            fallible,
                            with_fn,
                        });
                    } else if with_fn.is_some() || has_migrate_attr {
                        let err_span = transition_entry.map_or(v.tag_span, |node| node.tag_span);
                        let err_tag = transition_entry.map_or(&v.tag, |node| &node.tag);
                        if is_on_current_row(curr_node) {
                            return Err(Error::new(
                                err_span,
                                format!(
                                    "current version `{err_tag}` has the same type as `Self` and cannot specify a migration"
                                ),
                            ));
                        }
                        if with_fn.is_some() {
                            steps.push(MigrationStep {
                                from_ty: curr_ty,
                                to_ty: input.target_ty.clone(),
                                fallible,
                                with_fn,
                            });
                        } else {
                            return Err(Error::new(
                                err_span,
                                format!(
                                    "same-type migration on version `{err_tag}` cannot use `#[migrate(from)]` or `#[migrate(try_from)]`; use `#[migrate(with = ...)]` or `#[migrate(try_with = ...)]` instead"
                                ),
                            ));
                        }
                    }
                    break;
                }
                NextTarget::VersionIndex(next_idx) => {
                    let Some(next_version) = input.versions.get(next_idx) else {
                        break;
                    };
                    if input.deserialize {
                        if v.cfgs.is_empty() && !next_version.cfgs.is_empty() {
                            return Err(Error::new(
                                v.tag_span,
                                format!(
                                    "unconditional version `{}` cannot migrate through conditionally compiled version `{}`; add `#[cfg(...)]` or use an explicit `=>` transition to an unconditional target",
                                    v.tag, next_version.tag
                                ),
                            ));
                        }
                        path_cfgs.extend(next_version.cfgs.iter().map(|c| &c.tokens));
                    }
                    let next_ty = next_version.ty.clone();
                    let transition_node = transition_sources.get(curr_node).copied().unwrap_or(curr_node);
                    let transition_entry = input.versions.get(transition_node);
                    let fallible = transition_entry.is_some_and(|node| node.fallible);
                    let with_fn = transition_entry.and_then(|node| node.with_fn.clone());
                    let has_migrate_attr = transition_entry.is_some_and(|node| node.has_migrate_attr);
                    if next_ty != curr_ty || with_fn.is_some() {
                        steps.push(MigrationStep {
                            from_ty: curr_ty,
                            to_ty: next_ty.clone(),
                            fallible,
                            with_fn,
                        });
                    } else if has_migrate_attr {
                        let err_span = transition_entry.map_or(v.tag_span, |node| node.tag_span);
                        let err_tag = transition_entry.map_or(&v.tag, |node| &node.tag);
                        return Err(Error::new(
                            err_span,
                            format!(
                                "same-type migration on version `{err_tag}` cannot use `#[migrate(from)]` or `#[migrate(try_from)]`; use `#[migrate(with = ...)]` or `#[migrate(try_with = ...)]` instead"
                            ),
                        ));
                    }
                    curr_node = next_idx;
                    curr_ty = next_ty;
                }
            }
        }

        paths.push(ResolvedPath {
            tag: v.tag.clone(),
            steps,
            cfg: combine_cfg_all(path_cfgs),
        });
    }

    let target_is_wire = current_idx_opt
        .and_then(|idx| input.versions.get(idx))
        .is_none_or(|v| v.ty == input.target_ty);

    let serialize_idx_opt = input
        .versions
        .iter()
        .position(|v| v.tag.matches(&input.serialize_version));
    let (serialize_wire_ty, serialize_target_is_wire) = serialize_idx_opt
        .and_then(|idx| input.versions.get(idx))
        .map_or_else(
            || (input.target_ty.clone(), true),
            |v| (v.ty.clone(), v.ty == input.target_ty),
        );

    Ok(DagPlan {
        paths,
        target_is_wire,
        serialize_wire_ty,
        serialize_target_is_wire,
        serialize_mode: input.serialize_mode.clone(),
        warnings,
    })
}

#[cfg(test)]
mod tests;
