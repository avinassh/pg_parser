//! The hand-written output functions of outfuncs.c that raw parse trees
//! reach, and what the reader needs to undo them. Line numbers are those
//! of `vendor/postgres/pg18/src/backend/nodes/outfuncs.c`; the readers are
//! in `src/backend/nodes/readfuncs.c` at the pin, which is not vendored.
//!
//! * The value nodes print bare (`outNode` L740-L750): `_outInteger`
//!   (L661-L665) `%d`; `_outFloat` (L667-L675) the text verbatim;
//!   `_outBoolean` (L677-L681) `true` or `false`; `_outString` (L683-L695)
//!   `"` + `outToken` + `"`, with nothing between the quotes for an empty
//!   string; `_outBitString` (L697-L707) `outToken`.
//! * `_outA_Const` (L709-L722): `{A_CONST :val <value> :location N}`, or
//!   ` NULL` instead of ` :val <value>`.
//! * `_outA_Expr` (L587-L659) writes the generated fields in header order,
//!   but the enum `kind` as a keyword before `:name` (none for `AEXPR_OP`)
//!   rather than as ` :kind N`.
//! * `_outBoolExpr` (L407-L432) writes `boolop` as ` :boolop and`, `or` or
//!   `not`.
//!
//! `gen-node-text` checks that `A_Expr` and `BoolExpr` still have the
//! fields, in the order, that these ports assume. Lists (`_outList`,
//! L280-L319) are in `write.rs`.

use std::io::Write as _;

use pg_ast::{AConst, AExprKind, Ast, BitString, BoolExprType, Boolean, Float, Integer, NodeId};
use pg_ast::{NodeTag, PgString, StrId, Value};

use crate::fields::Field;
use crate::token::out_token;

/// The value node or `A_Const` at `id`, written; `false` for any other
/// type.
pub(crate) fn out_special(out: &mut Vec<u8>, ast: &Ast, id: NodeId) -> bool {
    if let Some(v) = value_node(ast, id) {
        out_value(out, ast, &v);
    } else if let Some(c) = ast.try_get::<AConst>(id) {
        out_a_const(out, ast, c);
    } else {
        return false;
    }
    true
}

/// The value node at `id`, if it is one.
fn value_node(ast: &Ast, id: NodeId) -> Option<Value> {
    Some(match ast.tag(id) {
        NodeTag::Integer => Value::Integer(*ast.try_get::<Integer>(id)?),
        NodeTag::Float => Value::Float(*ast.try_get::<Float>(id)?),
        NodeTag::Boolean => Value::Boolean(*ast.try_get::<Boolean>(id)?),
        NodeTag::String => Value::String(*ast.try_get::<PgString>(id)?),
        NodeTag::BitString => Value::BitString(*ast.try_get::<BitString>(id)?),
        _ => return None,
    })
}

/// A string as C sees it: up to its first NUL.
fn c_str(ast: &Ast, s: StrId) -> &[u8] {
    let b = ast.strs().bytes(s);
    b.split(|&c| c == 0).next().unwrap_or_default()
}

/// A value node, bare.
pub(crate) fn out_value(out: &mut Vec<u8>, ast: &Ast, value: &Value) {
    match value {
        Value::Integer(i) => {
            let _ = write!(out, "{}", i.ival);
        }
        // "We assume the value is a valid numeric literal and so does not
        // need quoting" (L671-L672).
        Value::Float(f) => out.extend_from_slice(c_str(ast, f.fval)),
        Value::Boolean(b) => out.extend_from_slice(bool_text(b.boolval)),
        Value::String(s) => {
            out.push(b'"');
            let text = c_str(ast, s.sval);
            if !text.is_empty() {
                out_token(out, Some(text));
            }
            out.push(b'"');
        }
        Value::BitString(b) => out_token(out, Some(c_str(ast, b.bsval))),
    }
}

/// `_outA_Const`, braces included (`outNode` writes them around every
/// node it does not special-case, L755 and L770).
pub(crate) fn out_a_const(out: &mut Vec<u8>, ast: &Ast, node: &AConst) {
    out.extend_from_slice(b"{A_CONST");
    match &node.val {
        None => out.extend_from_slice(b" NULL"),
        Some(v) => {
            out.extend_from_slice(b" :val ");
            out_value(out, ast, v);
        }
    }
    let _ = write!(out, " :location {}}}", node.location.0);
}

/// `booltostr`.
pub(crate) fn bool_text(b: bool) -> &'static [u8] {
    if b { b"true" } else { b"false" }
}

/// Write field `c_name` of a `Custom` node type the way its hand-written
/// `_out` function does, if that differs from the generated way; `false`
/// if the field is written as usual.
pub(crate) fn out_custom_field(
    out: &mut Vec<u8>,
    tag: NodeTag,
    c_name: &str,
    value: Field,
) -> bool {
    let Field::Int(v) = value else {
        return false;
    };
    let v = i32::try_from(v).unwrap_or(-1);
    match (tag, c_name) {
        (NodeTag::AExpr, "kind") => {
            match AExprKind::from_c(v) {
                Some(kind) => {
                    if let Some(word) = a_expr_keyword(kind) {
                        out.push(b' ');
                        out.extend_from_slice(word.as_bytes());
                    }
                }
                // C raises "unrecognized A_Expr_Kind" (L650); a Rust enum
                // cannot hold such a value, so this cannot happen.
                None => {
                    let _ = write!(out, " <unrecognized A_Expr_Kind {v}>");
                }
            }
            true
        }
        (NodeTag::BoolExpr, "boolop") => {
            // An unknown boolop leaves `opstr` NULL, which outToken writes
            // as `<>`.
            out.extend_from_slice(b" :boolop ");
            let word = BoolExprType::from_c(v).map(bool_expr_word);
            out_token(out, word.map(str::as_bytes));
            true
        }
        _ => false,
    }
}

/// The keyword `_outA_Expr` writes before `:name` (L592-L652); `None` for
/// `AEXPR_OP`, which has none.
pub(crate) fn a_expr_keyword(kind: AExprKind) -> Option<&'static str> {
    Some(match kind {
        AExprKind::AexprOp => return None,
        AExprKind::AexprOpAny => "ANY",
        AExprKind::AexprOpAll => "ALL",
        AExprKind::AexprDistinct => "DISTINCT",
        AExprKind::AexprNotDistinct => "NOT_DISTINCT",
        AExprKind::AexprNullif => "NULLIF",
        AExprKind::AexprIn => "IN",
        AExprKind::AexprLike => "LIKE",
        AExprKind::AexprIlike => "ILIKE",
        AExprKind::AexprSimilar => "SIMILAR",
        AExprKind::AexprBetween => "BETWEEN",
        AExprKind::AexprNotBetween => "NOT_BETWEEN",
        AExprKind::AexprBetweenSym => "BETWEEN_SYM",
        AExprKind::AexprNotBetweenSym => "NOT_BETWEEN_SYM",
    })
}

/// `_readA_Expr` (readfuncs.c L447-L534): the kind a keyword names.
pub(crate) fn a_expr_kind(keyword: &[u8]) -> Option<AExprKind> {
    Some(match keyword {
        b"ANY" => AExprKind::AexprOpAny,
        b"ALL" => AExprKind::AexprOpAll,
        b"DISTINCT" => AExprKind::AexprDistinct,
        b"NOT_DISTINCT" => AExprKind::AexprNotDistinct,
        b"NULLIF" => AExprKind::AexprNullif,
        b"IN" => AExprKind::AexprIn,
        b"LIKE" => AExprKind::AexprLike,
        b"ILIKE" => AExprKind::AexprIlike,
        b"SIMILAR" => AExprKind::AexprSimilar,
        b"BETWEEN" => AExprKind::AexprBetween,
        b"NOT_BETWEEN" => AExprKind::AexprNotBetween,
        b"BETWEEN_SYM" => AExprKind::AexprBetweenSym,
        b"NOT_BETWEEN_SYM" => AExprKind::AexprNotBetweenSym,
        _ => return None,
    })
}

/// `_outBoolExpr`'s `opstr` (L415-L426).
pub(crate) fn bool_expr_word(op: BoolExprType) -> &'static str {
    match op {
        BoolExprType::AndExpr => "and",
        BoolExprType::OrExpr => "or",
        BoolExprType::NotExpr => "not",
    }
}

/// `_readBoolExpr` (readfuncs.c L286-L307): the operator a word names.
pub(crate) fn bool_expr_type(word: &[u8]) -> Option<BoolExprType> {
    Some(match word {
        b"and" => BoolExprType::AndExpr,
        b"or" => BoolExprType::OrExpr,
        b"not" => BoolExprType::NotExpr,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_a_expr_kind_reads_back() {
        let mut seen = 0;
        for v in 0..64 {
            let Some(kind) = AExprKind::from_c(v) else {
                continue;
            };
            seen += 1;
            match a_expr_keyword(kind) {
                None => assert_eq!(kind, AExprKind::AexprOp),
                Some(word) => assert_eq!(a_expr_kind(word.as_bytes()), Some(kind)),
            }
        }
        assert_eq!(seen, 14);
    }

    #[test]
    fn every_boolop_reads_back() {
        for op in [
            BoolExprType::AndExpr,
            BoolExprType::OrExpr,
            BoolExprType::NotExpr,
        ] {
            assert_eq!(bool_expr_type(bool_expr_word(op).as_bytes()), Some(op));
        }
        assert_eq!(BoolExprType::from_c(3), None);
    }

    #[test]
    fn custom_fields() {
        let mut out = Vec::new();
        assert!(out_custom_field(
            &mut out,
            NodeTag::AExpr,
            "kind",
            Field::Int(0)
        ));
        assert!(out_custom_field(
            &mut out,
            NodeTag::AExpr,
            "kind",
            Field::Int(6)
        ));
        assert!(out_custom_field(
            &mut out,
            NodeTag::BoolExpr,
            "boolop",
            Field::Int(1)
        ));
        assert!(out_custom_field(
            &mut out,
            NodeTag::BoolExpr,
            "boolop",
            Field::Int(9)
        ));
        assert!(!out_custom_field(
            &mut out,
            NodeTag::AExpr,
            "location",
            Field::Int(0)
        ));
        assert_eq!(out, b" IN :boolop or :boolop <>");
    }
}
