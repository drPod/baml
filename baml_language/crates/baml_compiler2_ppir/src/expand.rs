//! Stream expansion algorithm (BEP-006 v12).
//!
//! Implements `stream_expand` and `expand_partial` from the spec.

use baml_base::{Name, attr::TyAttrValue};
use baml_compiler2_hir::{contributions::Definition, package::PackageItems};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::ty::{PpirRawField, PpirTy, PpirTypeAttrs};

// ── Symbol Classification ────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    Class,
    Enum,
    TypeAlias,
}

pub fn classify_type(package_items: &PackageItems<'_>, path: &[Name]) -> Option<SymbolKind> {
    package_items.lookup_type(path).and_then(|def| match def {
        Definition::Class(_) => Some(SymbolKind::Class),
        Definition::Enum(_) => Some(SymbolKind::Enum),
        Definition::TypeAlias(_) => Some(SymbolKind::TypeAlias),
        _ => None,
    })
}

// ── Output Types ─────────────────────────────────────────────────────────────

/// Generated SAP attributes for a stream-expanded field.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SapAttrs {
    pub parse_without_null: TyAttrValue,
    pub pending_never: TyAttrValue,
    pub in_progress_never: TyAttrValue,
}

// ── Pending Default ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingDefault {
    Never,
    Null,
    EmptyArray,
    EmptyMap,
}

fn pending_default(
    ty: &PpirTy,
    package_items: &PackageItems<'_>,
    block_attrs: &FxHashMap<Vec<Name>, Vec<Name>>,
) -> PendingDefault {
    match ty {
        PpirTy::StringLiteral { .. }
        | PpirTy::IntLiteral { .. }
        | PpirTy::BoolLiteral { .. } => PendingDefault::Never,

        PpirTy::Never { .. } => PendingDefault::Never,

        PpirTy::RustType { .. } | PpirTy::Media { .. } => PendingDefault::Never,

        PpirTy::List { .. } => PendingDefault::EmptyArray,

        PpirTy::Map { .. } => PendingDefault::EmptyMap,

        PpirTy::Union { variants, .. } => union_pending_default(variants, package_items, block_attrs),

        PpirTy::Named { path, .. } => {
            // Check if the named type has @@stream.must_exist
            if let Some(attrs) = block_attrs.get(path) {
                if attrs.iter().any(|a| a.as_str() == "stream.must_exist") {
                    return PendingDefault::Never;
                }
            }
            match classify_type(package_items, path) {
                Some(SymbolKind::TypeAlias) => {
                    // For type aliases, we'd need to resolve — for now treat as Null
                    // (alias resolution happens during stream_expand)
                    PendingDefault::Null
                }
                _ => PendingDefault::Null, // class, enum, unknown
            }
        }

        // int, float, bool, string, null, optional, T$stream, unknown
        _ => PendingDefault::Null,
    }
}

fn union_pending_default(
    variants: &[PpirTy],
    package_items: &PackageItems<'_>,
    block_attrs: &FxHashMap<Vec<Name>, Vec<Name>>,
) -> PendingDefault {
    for v in variants {
        let pd = pending_default(v, package_items, block_attrs);
        if pd != PendingDefault::Never {
            return pd;
        }
    }
    PendingDefault::Never
}

// ── expand_partial ───────────────────────────────────────────────────────────

/// Recursive type expansion for "inside containers".
/// Per the BEP-006 v12 `expand_partial` table.
pub fn expand_partial(ty: &PpirTy, package_items: &PackageItems<'_>) -> PpirTy {
    let d = PpirTypeAttrs::default();
    match ty {
        // Primitives/literals/never/opaque/enum → unchanged
        PpirTy::Int { .. }
        | PpirTy::Float { .. }
        | PpirTy::String { .. }
        | PpirTy::Bool { .. }
        | PpirTy::Null { .. }
        | PpirTy::Never { .. }
        | PpirTy::StringLiteral { .. }
        | PpirTy::IntLiteral { .. }
        | PpirTy::BoolLiteral { .. }
        | PpirTy::Media { .. }
        | PpirTy::RustType { .. }
        | PpirTy::Unknown { .. } => ty.clone_without_attrs(),

        // Named types — depends on classification
        PpirTy::Named { path, .. } => {
            // Already *$stream → unchanged
            if path
                .last()
                .is_some_and(|n| n.as_str().ends_with("$stream"))
            {
                return ty.clone_without_attrs();
            }
            match classify_type(package_items, path) {
                Some(SymbolKind::Enum) => ty.clone_without_attrs(),
                Some(SymbolKind::Class | SymbolKind::TypeAlias) => {
                    let (bare_name, prefix) = path.split_last().expect("non-empty path");
                    PpirTy::Named {
                        path: prefix
                            .iter()
                            .cloned()
                            .chain(std::iter::once(SmolStr::new(format!(
                                "{bare_name}$stream"
                            ))))
                            .collect(),
                        attrs: d,
                    }
                }
                None => ty.clone_without_attrs(),
            }
        }

        // Containers → recurse into inner types
        PpirTy::List { inner, .. } => PpirTy::List {
            inner: Box::new(expand_partial(inner, package_items)),
            attrs: d,
        },

        PpirTy::Map { key, value, .. } => PpirTy::Map {
            key: key.clone(),
            value: Box::new(expand_partial(value, package_items)),
            attrs: d,
        },

        // Optional → null | expand_partial(inner)
        PpirTy::Optional { inner, .. } => PpirTy::Union {
            variants: vec![
                PpirTy::Null { attrs: d.clone() },
                expand_partial(inner, package_items),
            ],
            attrs: d,
        },

        // Union → expand each variant
        PpirTy::Union { variants, .. } => PpirTy::Union {
            variants: variants
                .iter()
                .map(|v| expand_partial(v, package_items))
                .collect(),
            attrs: d,
        },
    }
}

// ── stream_expand ────────────────────────────────────────────────────────────

/// Internal enums for the stream_expand algorithm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DefaultWhenPending {
    PrependNull,
    HasDefault,
    InherentlyNever,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InProgress {
    NotAllowed,
    Allowed,
}

/// The full BEP-006 v12 stream_expand algorithm.
///
/// Given `class C { f: T @stream.must_exist? @stream.done? }`, produces the
/// type and SAP attributes for `class C$stream { f: <type> <attrs> }`.
pub fn stream_expand(
    ty: &PpirTy,
    package_items: &PackageItems<'_>,
    block_attrs: &FxHashMap<Vec<Name>, Vec<Name>>,
    alias_bodies: &FxHashMap<Vec<Name>, PpirTy>,
) -> (PpirTy, SapAttrs) {
    stream_expand_inner(ty, package_items, block_attrs, alias_bodies, 0)
}

/// Max alias resolution depth to prevent infinite loops on cyclic aliases.
const MAX_ALIAS_DEPTH: u32 = 32;

fn stream_expand_inner(
    ty: &PpirTy,
    package_items: &PackageItems<'_>,
    block_attrs: &FxHashMap<Vec<Name>, Vec<Name>>,
    alias_bodies: &FxHashMap<Vec<Name>, PpirTy>,
    depth: u32,
) -> (PpirTy, SapAttrs) {
    let mut must_exist = ty.attrs().stream_must_exist;
    let mut done = ty.attrs().stream_done;
    let d = PpirTypeAttrs::default();

    let (mut stream_type, default_when_pending, in_progress) = match ty {
        // Primitive/atomic types
        PpirTy::Int { .. } | PpirTy::Float { .. } | PpirTy::Bool { .. } => {
            (ty.clone_without_attrs(), DefaultWhenPending::PrependNull, InProgress::NotAllowed)
        }
        PpirTy::String { .. } => {
            (PpirTy::String { attrs: d.clone() }, DefaultWhenPending::PrependNull, InProgress::Allowed)
        }
        PpirTy::Null { .. } => {
            (PpirTy::Null { attrs: d.clone() }, DefaultWhenPending::HasDefault, InProgress::Allowed)
        }
        PpirTy::StringLiteral { .. } | PpirTy::IntLiteral { .. } | PpirTy::BoolLiteral { .. } => {
            (ty.clone_without_attrs(), DefaultWhenPending::InherentlyNever, InProgress::NotAllowed)
        }
        PpirTy::Never { .. } => {
            (PpirTy::Never { attrs: d.clone() }, DefaultWhenPending::InherentlyNever, InProgress::NotAllowed)
        }
        PpirTy::RustType { .. } | PpirTy::Media { .. } => {
            (ty.clone_without_attrs(), DefaultWhenPending::InherentlyNever, InProgress::NotAllowed)
        }

        // Named types
        PpirTy::Named { path, .. } => {
            // Already *$stream → treat like T$stream
            if path.last().is_some_and(|n| n.as_str().ends_with("$stream")) {
                (ty.clone_without_attrs(), DefaultWhenPending::PrependNull, InProgress::Allowed)
            } else {
                match classify_type(package_items, path) {
                    Some(SymbolKind::Enum) => {
                        // Merge @@stream.* block attrs
                        merge_block_attrs(path, block_attrs, &mut must_exist, &mut done);
                        (ty.clone_without_attrs(), DefaultWhenPending::PrependNull, InProgress::NotAllowed)
                    }
                    Some(SymbolKind::Class) => {
                        // Merge @@stream.* block attrs
                        merge_block_attrs(path, block_attrs, &mut must_exist, &mut done);
                        let (bare_name, prefix) = path.split_last().expect("non-empty path");
                        let stream_path: Vec<Name> = prefix
                            .iter()
                            .cloned()
                            .chain(std::iter::once(SmolStr::new(format!("{bare_name}$stream"))))
                            .collect();
                        (PpirTy::Named { path: stream_path, attrs: d.clone() }, DefaultWhenPending::PrependNull, InProgress::Allowed)
                    }
                    Some(SymbolKind::TypeAlias) => {
                        // Merge @@stream.* block attrs, then resolve alias recursively
                        merge_block_attrs(path, block_attrs, &mut must_exist, &mut done);
                        if depth < MAX_ALIAS_DEPTH {
                            if let Some(body) = alias_bodies.get(path) {
                                // Set merged attrs on the resolved body and recurse
                                let mut resolved = body.clone();
                                resolved.attrs_mut().stream_must_exist = must_exist;
                                resolved.attrs_mut().stream_done = done;
                                return stream_expand_inner(
                                    &resolved, package_items, block_attrs,
                                    alias_bodies, depth + 1,
                                );
                            }
                        }
                        // Fallback: treat like class (Name$stream)
                        let (bare_name, prefix) = path.split_last().expect("non-empty path");
                        let stream_path: Vec<Name> = prefix
                            .iter()
                            .cloned()
                            .chain(std::iter::once(SmolStr::new(format!("{bare_name}$stream"))))
                            .collect();
                        (PpirTy::Named { path: stream_path, attrs: d.clone() }, DefaultWhenPending::PrependNull, InProgress::Allowed)
                    }
                    None => {
                        // Unknown — treat conservatively
                        (ty.clone_without_attrs(), DefaultWhenPending::PrependNull, InProgress::Allowed)
                    }
                }
            }
        }

        // Composites
        PpirTy::List { inner, .. } => {
            (PpirTy::List {
                inner: Box::new(expand_partial(inner, package_items)),
                attrs: d.clone(),
            }, DefaultWhenPending::HasDefault, InProgress::Allowed)
        }
        PpirTy::Map { key, value, .. } => {
            (PpirTy::Map {
                key: key.clone(),
                value: Box::new(expand_partial(value, package_items)),
                attrs: d.clone(),
            }, DefaultWhenPending::HasDefault, InProgress::Allowed)
        }

        // Optional → null | expand_partial(inner)
        PpirTy::Optional { inner, .. } => {
            (PpirTy::Union {
                variants: vec![
                    PpirTy::Null { attrs: d.clone() },
                    expand_partial(inner, package_items),
                ],
                attrs: d.clone(),
            }, DefaultWhenPending::HasDefault, InProgress::Allowed)
        }

        // Union — special case
        PpirTy::Union { variants, .. } => {
            let expanded: Vec<PpirTy> = variants
                .iter()
                .map(|v| expand_partial(v, package_items))
                .collect();
            let pd = union_pending_default(variants, package_items, block_attrs);
            let dwp = match pd {
                PendingDefault::Never => DefaultWhenPending::InherentlyNever,
                PendingDefault::Null => {
                    let expanded_union = PpirTy::Union {
                        variants: expanded.clone(),
                        attrs: d.clone(),
                    };
                    if expanded_union.contains_null() {
                        DefaultWhenPending::HasDefault
                    } else {
                        DefaultWhenPending::PrependNull
                    }
                }
                PendingDefault::EmptyArray | PendingDefault::EmptyMap => {
                    DefaultWhenPending::HasDefault
                }
            };
            (PpirTy::Union { variants: expanded, attrs: d.clone() }, dwp, InProgress::Allowed)
        }

        PpirTy::Unknown { .. } => {
            (ty.clone_without_attrs(), DefaultWhenPending::PrependNull, InProgress::Allowed)
        }
    };

    // Compute attrs uniformly.
    let mut sap_attrs = SapAttrs::default();

    if must_exist == TyAttrValue::Set {
        sap_attrs.pending_never = TyAttrValue::Set;
    } else {
        match default_when_pending {
            DefaultWhenPending::PrependNull => {
                // Prepend null | stream_type
                stream_type = PpirTy::Union {
                    variants: vec![PpirTy::Null { attrs: d }, stream_type],
                    attrs: PpirTypeAttrs::default(),
                };
                sap_attrs.parse_without_null = TyAttrValue::Set;
            }
            DefaultWhenPending::InherentlyNever => {
                sap_attrs.pending_never = TyAttrValue::Set;
            }
            DefaultWhenPending::HasDefault => {
                // Nothing — default is already a member of the type
            }
        }
    }

    if done == TyAttrValue::Set || in_progress == InProgress::NotAllowed {
        sap_attrs.in_progress_never = TyAttrValue::Set;
    }

    (stream_type, sap_attrs)
}

/// Merge @@stream.must_exist / @@stream.done block attributes.
fn merge_block_attrs(
    path: &[Name],
    block_attrs: &FxHashMap<Vec<Name>, Vec<Name>>,
    must_exist: &mut TyAttrValue,
    done: &mut TyAttrValue,
) {
    if let Some(attrs) = block_attrs.get(path) {
        for attr in attrs {
            match attr.as_str() {
                "stream.must_exist" => *must_exist = must_exist.or(TyAttrValue::Set),
                "stream.done" => *done = done.or(TyAttrValue::Set),
                _ => {}
            }
        }
    }
}

// ── Build PPIR Fields ────────────────────────────────────────────────────────

/// Build a `PpirRawField` from a compiler2 AST `FieldDef`.
pub fn build_ppir_field(field: &baml_compiler2_ast::FieldDef) -> PpirRawField {
    let fallback = baml_compiler2_ast::TypeExpr::Unknown { attrs: vec![] };
    let type_expr = field
        .type_expr
        .as_ref()
        .map(|s| &s.expr)
        .unwrap_or(&fallback);

    let ty = PpirTy::from_type_expr(type_expr);

    PpirRawField {
        name: field.name.clone(),
        ty,
    }
}

