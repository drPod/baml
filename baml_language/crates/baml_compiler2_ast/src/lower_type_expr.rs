//! CST `TypeExpr` node → `ast::TypeExpr` recursive enum.
//!
//! Adapts the logic from `TypeRef::from_ast()` in `baml_compiler_hir/src/type_ref.rs`.
//! The output is the same recursive structure but as `ast::TypeExpr` instead of `TypeRef`.
//!
//! Each `TypeExpr` variant carries `attrs: Vec<RawAttribute>` populated from
//! ATTRIBUTE children of the corresponding CST `TYPE_EXPR` node.

use baml_base::Name;
use baml_compiler_syntax::{FunctionTypeParam, ast::TypeExpr as CstTypeExpr};
use rowan::ast::AstNode;

use crate::ast::{FunctionTypeParam as AstFunctionTypeParam, RawAttribute, TypeExpr};
use crate::lower_cst::lower_attribute;

/// Collect ATTRIBUTE children from a CST `TypeExpr` node.
fn collect_type_attrs(type_expr: &CstTypeExpr) -> Vec<RawAttribute> {
    type_expr
        .syntax()
        .children()
        .filter_map(baml_compiler_syntax::ast::Attribute::cast)
        .filter_map(|attr| lower_attribute(&attr))
        .collect()
}

/// Convert a CST `TypeExpr` node to our `ast::TypeExpr` recursive enum.
pub(crate) fn lower_type_expr_node(type_expr: &CstTypeExpr) -> TypeExpr {
    let attrs = collect_type_attrs(type_expr);

    // Handle optional modifier (outermost)
    // For `int[]?`, optional wraps the array
    if type_expr.is_optional() {
        let inner = lower_without_optional(type_expr);
        return TypeExpr::Optional {
            inner: Box::new(inner),
            attrs,
        };
    }

    lower_without_optional_with_attrs(type_expr, attrs)
}

/// Parse a `TypeExpr` assuming the optional modifier has been handled.
fn lower_without_optional(type_expr: &CstTypeExpr) -> TypeExpr {
    lower_without_optional_with_attrs(type_expr, vec![])
}

fn lower_without_optional_with_attrs(
    type_expr: &CstTypeExpr,
    attrs: Vec<RawAttribute>,
) -> TypeExpr {
    // Handle union FIRST (top-level PIPE separators)
    // For `int[] | string[]`, this is a union of arrays, not an array of unions
    if type_expr.is_union() {
        let member_parts = type_expr.union_member_parts();
        let variants: Vec<TypeExpr> = member_parts.iter().map(lower_union_member).collect();
        return TypeExpr::Union { variants, attrs };
    }

    // Handle array modifier
    if type_expr.is_array() {
        let element = lower_array_element(type_expr);
        return TypeExpr::List {
            inner: Box::new(element),
            attrs,
        };
    }

    lower_base_with_attrs(type_expr, attrs)
}

/// Get the element type for an array `TypeExpr`.
fn lower_array_element(type_expr: &CstTypeExpr) -> TypeExpr {
    // For parenthesized arrays like `(int | string)[]`, the element is the inner TypeExpr
    if let Some(inner) = type_expr.inner_type_expr() {
        return lower_type_expr_node(&inner);
    }

    // For non-parenthesized arrays like `int[]`, `string[][]`:
    // Use array_depth() to count nesting levels and lower_base_type() for the base.
    // For `int[][]`: depth=2, base=Int -> element is List(Int) i.e. `int[]`
    // For `int[]`: depth=1, base=Int -> element is Int
    let depth = type_expr.array_depth();
    let base = lower_base_type(type_expr);

    // Wrap base type in (depth-1) List layers to get the element type
    let mut result = base;
    for _ in 0..depth.saturating_sub(1) {
        result = TypeExpr::List {
            inner: Box::new(result),
            attrs: vec![],
        };
    }
    result
}

/// Parse the base type (no optional, array, or union modifiers).
fn lower_base_with_attrs(type_expr: &CstTypeExpr, attrs: Vec<RawAttribute>) -> TypeExpr {
    // Handle function types like `(x: int, y: int) -> bool`
    if type_expr.is_function_type() {
        let params = type_expr
            .function_type_params()
            .iter()
            .map(|p| {
                let name = p.name().map(|s| Name::new(&s));
                let ty = p
                    .ty()
                    .map(|t| lower_type_expr_node(&t))
                    .unwrap_or(TypeExpr::Unknown { attrs: vec![] });
                AstFunctionTypeParam { name, ty }
            })
            .collect();
        let ret = type_expr
            .function_return_type()
            .map(|t| lower_type_expr_node(&t))
            .unwrap_or(TypeExpr::Unknown { attrs: vec![] });
        return TypeExpr::Function {
            params,
            ret: Box::new(ret),
            attrs,
        };
    }

    // Handle parenthesized types like `(int | string)`
    if let Some(inner) = type_expr.inner_type_expr() {
        // For parenthesized types, attrs go on the inner type via recursive lowering.
        // If the outer node had attrs collected, we'd need to merge, but in practice
        // the parser puts attrs at the outermost level.
        return lower_type_expr_node(&inner);
    }

    // Handle parenthesized unions: `(A | B)` where the union is inside parens
    if type_expr.is_parenthesized() && !type_expr.is_function_type() {
        let params = type_expr.function_type_params();
        if params.len() > 1 {
            let members: Vec<TypeExpr> = params
                .iter()
                .filter_map(FunctionTypeParam::ty)
                .map(|t| lower_type_expr_node(&t))
                .collect();
            if !members.is_empty() {
                return TypeExpr::Union {
                    variants: members,
                    attrs,
                };
            }
        }
    }

    lower_base_type_with_attrs(type_expr, attrs)
}

/// Parse a base type (no modifiers, not a union).
fn lower_base_type(type_expr: &CstTypeExpr) -> TypeExpr {
    lower_base_type_with_attrs(type_expr, vec![])
}

fn lower_base_type_with_attrs(
    type_expr: &CstTypeExpr,
    attrs: Vec<RawAttribute>,
) -> TypeExpr {
    if let Some(s) = type_expr.string_literal() {
        return TypeExpr::Literal {
            value: baml_base::Literal::String(s),
            attrs,
        };
    }

    if let Some(i) = type_expr.integer_literal() {
        return TypeExpr::Literal {
            value: baml_base::Literal::Int(i),
            attrs,
        };
    }

    if let Some(f) = type_expr.float_literal() {
        return TypeExpr::Literal {
            value: baml_base::Literal::Float(f),
            attrs,
        };
    }

    if let Some(b) = type_expr.bool_literal() {
        return TypeExpr::Literal {
            value: baml_base::Literal::Bool(b),
            attrs,
        };
    }

    // Check for map type with type args
    if let Some(name) = type_expr.dotted_name() {
        if name == "map" {
            let args = type_expr.type_arg_exprs();
            if args.len() == 2 {
                let key = lower_type_expr_node(&args[0]);
                let value = lower_type_expr_node(&args[1]);
                return TypeExpr::Map {
                    key: Box::new(key),
                    value: Box::new(value),
                    attrs,
                };
            }
        }

        // Named type (primitive or user-defined)
        return lower_from_type_name_with_attrs(&name, attrs);
    }

    TypeExpr::Unknown { attrs }
}

/// Parse a union member from its structured parts.
fn lower_union_member(parts: &baml_compiler_syntax::ast::UnionMemberParts) -> TypeExpr {
    // Collect attributes from the union member's CST subtree
    let attrs = parts.attributes().filter_map(|attr| lower_attribute(&attr)).collect();

    // Check for parenthesized type first (e.g., `(int | string)` in `A | (int | string)`)
    if let Some(type_expr) = parts.type_expr() {
        let inner = lower_type_expr_node(&type_expr);
        return apply_modifiers_from_parts(inner, parts, attrs);
    }

    // Check for FUNCTION_TYPE_PARAM child (new parser structure for parenthesized types)
    if let Some(func_param) = parts.function_type_param() {
        if let Some(inner_type_expr) = func_param
            .children()
            .find(|n| n.kind() == baml_compiler_syntax::SyntaxKind::TYPE_EXPR)
        {
            if let Some(type_expr) = baml_compiler_syntax::ast::TypeExpr::cast(inner_type_expr) {
                let inner = lower_type_expr_node(&type_expr);
                return apply_modifiers_from_parts(inner, parts, attrs);
            }
        }
    }

    if let Some(s) = parts.string_literal() {
        let base = TypeExpr::Literal {
            value: baml_base::Literal::String(s),
            attrs,
        };
        return apply_modifiers_from_parts(base, parts, vec![]);
    }

    if let Some(i) = parts.integer_literal() {
        let base = TypeExpr::Literal {
            value: baml_base::Literal::Int(i),
            attrs,
        };
        return apply_modifiers_from_parts(base, parts, vec![]);
    }

    if let Some(f) = parts.float_literal() {
        let base = TypeExpr::Literal {
            value: baml_base::Literal::Float(f),
            attrs,
        };
        return apply_modifiers_from_parts(base, parts, vec![]);
    }

    // Check for named/primitive type or map type
    if let Some(name) = parts.dotted_name() {
        if name == "map" {
            if let Some(type_args_node) = parts.type_args() {
                let type_arg_exprs: Vec<_> = type_args_node
                    .children()
                    .filter(|n| n.kind() == baml_compiler_syntax::SyntaxKind::TYPE_EXPR)
                    .map(|n| baml_compiler_syntax::ast::TypeExpr::cast(n).unwrap())
                    .collect();

                if type_arg_exprs.len() == 2 {
                    let key = lower_type_expr_node(&type_arg_exprs[0]);
                    let value = lower_type_expr_node(&type_arg_exprs[1]);
                    let base = TypeExpr::Map {
                        key: Box::new(key),
                        value: Box::new(value),
                        attrs,
                    };
                    return apply_modifiers_from_parts(base, parts, vec![]);
                }
            }
        }

        let base = match name.as_str() {
            "true" => TypeExpr::Literal {
                value: baml_base::Literal::Bool(true),
                attrs,
            },
            "false" => TypeExpr::Literal {
                value: baml_base::Literal::Bool(false),
                attrs,
            },
            _ => lower_from_type_name_with_attrs(&name, attrs),
        };
        return apply_modifiers_from_parts(base, parts, vec![]);
    }

    TypeExpr::Unknown { attrs }
}

/// Apply array and optional modifiers from `UnionMemberParts` to a base type.
fn apply_modifiers_from_parts(
    base: TypeExpr,
    parts: &baml_compiler_syntax::ast::UnionMemberParts,
    outermost_attrs: Vec<RawAttribute>,
) -> TypeExpr {
    let modifiers: Vec<_> = parts.postfix_modifiers().into_iter().collect();
    let len = modifiers.len();
    let mut result = base;
    for (i, modifier) in modifiers.into_iter().enumerate() {
        // The outermost modifier gets the attrs (if any)
        let attrs = if i == len - 1 { outermost_attrs.clone() } else { vec![] };
        match modifier {
            baml_compiler_syntax::ast::TypePostFixModifier::Optional => {
                result = TypeExpr::Optional {
                    inner: Box::new(result),
                    attrs,
                };
            }
            baml_compiler_syntax::ast::TypePostFixModifier::Array => {
                result = TypeExpr::List {
                    inner: Box::new(result),
                    attrs,
                };
            }
        }
    }

    result
}

/// Create a `TypeExpr` from a type name string (primitive or user-defined).
fn lower_from_type_name_with_attrs(name: &str, attrs: Vec<RawAttribute>) -> TypeExpr {
    match name {
        "int" => TypeExpr::Int { attrs },
        "float" => TypeExpr::Float { attrs },
        "string" => TypeExpr::String { attrs },
        "bool" => TypeExpr::Bool { attrs },
        "null" => TypeExpr::Null { attrs },
        "never" => TypeExpr::Never { attrs },
        "unknown" => TypeExpr::BuiltinUnknown { attrs },
        "type" => TypeExpr::Type { attrs },
        "$rust_type" => TypeExpr::Rust { attrs },
        "image" => TypeExpr::Media {
            kind: baml_base::MediaKind::Image,
            attrs,
        },
        "audio" => TypeExpr::Media {
            kind: baml_base::MediaKind::Audio,
            attrs,
        },
        "video" => TypeExpr::Media {
            kind: baml_base::MediaKind::Video,
            attrs,
        },
        "pdf" => TypeExpr::Media {
            kind: baml_base::MediaKind::Pdf,
            attrs,
        },
        _ => {
            if name.contains('.') {
                let segments: Vec<Name> = name.split('.').map(Name::new).collect();
                TypeExpr::Path { segments, attrs }
            } else {
                TypeExpr::Path {
                    segments: vec![Name::new(name)],
                    attrs,
                }
            }
        }
    }
}
