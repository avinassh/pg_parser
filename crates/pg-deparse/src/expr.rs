//! Expressions (`a_expr`, `b_expr`, `c_expr`; gram.y L14945-L15656) and
//! type names (`Typename`, gram.y L14459-L14907).
//!
//! Each node prints as the one form that gram.y builds it from, or, where
//! several build the same tree, as the one that is simplest to get right:
//! a type name always as its generic, qualified spelling
//! (`pg_catalog.int4`, `pg_catalog.interval(32767, 3)`), a constant with a
//! type as a cast (`'1'::pg_catalog.int4`), `x NOT IN (SELECT ...)` as
//! `NOT x IN (SELECT ...)`, `a LIKE b` with an operator name as written in
//! the tree (`a ~~ ANY (...)`). The [`prec`](crate::prec) module decides
//! the parentheses.

use pg_ast::view::{ListRef, NodeRef, View, a_const::Val};
use pg_ast::{
    AConst, AExpr, AExprKind, BoolExprType, BoolTestType, CoercionForm, FuncCall, MinMaxOp,
    NodeTag, NullTestType, SqlValueFunctionOp, SubLinkType, TypeName, WindowDef, XmlExprOp,
    XmlOptionType,
};

use crate::DeparseError;
use crate::machine::{Printer, R, Role, Sel, Sep, invalid};
use crate::out::{Class, Punct, is_float_text, is_operator};
use crate::prec::{
    AND, AT, COLLATE, Cat, ESCAPE, Ex, Form, IS, LIKE, Level, NOT, OP, OR, TYPECAST, UMINUS,
    binary_level,
};

/// The frame options of a window (parsenodes.h L607-L636).
mod frame {
    pub const NONDEFAULT: i32 = 0x1;
    pub const RANGE: i32 = 0x2;
    pub const ROWS: i32 = 0x4;
    pub const GROUPS: i32 = 0x8;
    pub const BETWEEN: i32 = 0x10;
    pub const START_UNBOUNDED_PRECEDING: i32 = 0x20;
    pub const END_UNBOUNDED_PRECEDING: i32 = 0x40;
    pub const START_UNBOUNDED_FOLLOWING: i32 = 0x80;
    pub const END_UNBOUNDED_FOLLOWING: i32 = 0x100;
    pub const START_CURRENT_ROW: i32 = 0x200;
    pub const END_CURRENT_ROW: i32 = 0x400;
    pub const START_OFFSET_PRECEDING: i32 = 0x800;
    pub const END_OFFSET_PRECEDING: i32 = 0x1000;
    pub const START_OFFSET_FOLLOWING: i32 = 0x2000;
    pub const END_OFFSET_FOLLOWING: i32 = 0x4000;
    pub const EXCLUDE_CURRENT_ROW: i32 = 0x8000;
    pub const EXCLUDE_GROUP: i32 = 0x10000;
    pub const EXCLUDE_TIES: i32 = 0x20000;
    /// `FRAMEOPTION_DEFAULTS`: RANGE UNBOUNDED PRECEDING, the frame of a
    /// window without a frame clause.
    pub const DEFAULTS: i32 = RANGE | START_UNBOUNDED_PRECEDING | END_CURRENT_ROW;
    /// The start's bits; the end's are these shifted left by one
    /// (`frame_extent`, gram.y L16493-L16549).
    pub const START: i32 = START_UNBOUNDED_PRECEDING
        | START_UNBOUNDED_FOLLOWING
        | START_CURRENT_ROW
        | START_OFFSET_PRECEDING
        | START_OFFSET_FOLLOWING;
    pub const END: i32 = END_UNBOUNDED_PRECEDING
        | END_UNBOUNDED_FOLLOWING
        | END_CURRENT_ROW
        | END_OFFSET_PRECEDING
        | END_OFFSET_FOLLOWING;
    pub const ALL: i32 = NONDEFAULT
        | RANGE
        | ROWS
        | GROUPS
        | BETWEEN
        | START
        | END
        | EXCLUDE_CURRENT_ROW
        | EXCLUDE_GROUP
        | EXCLUDE_TIES;
}

/// Puts `node` in parentheses when `form` cannot stand in `ex`, and says
/// whether it did. `'(' a_expr ')'` adds no node (gram.y L15540-L15552),
/// so the text inside is the node again, in a delimited position.
fn wrap<'a>(
    p: &mut Printer<'a>,
    node: NodeRef<'a>,
    ex: Ex,
    form: Form,
) -> Result<bool, DeparseError> {
    if ex.fits(form) {
        return Ok(false);
    }
    if ex.cat == Cat::Func {
        return Err(invalid(
            Some(node.tag()),
            "FROM takes a function call here, and nothing else",
        ));
    }
    p.p(Punct::Open);
    p.node(node, Role::Expr(Ex::TOP));
    p.p(Punct::Close);
    Ok(true)
}

/// Prints `node` as an expression in the context `ex`.
pub(crate) fn expr<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, ex: Ex) -> R {
    match node {
        NodeRef::AConst(c) => a_const(p, node, c, ex),
        NodeRef::ColumnRef(c) => {
            if wrap(p, node, ex, Form::ATOM)? {
                return Ok(());
            }
            column_ref(p, c.fields())
        }
        NodeRef::ParamRef(r) => {
            if wrap(p, node, ex, Form::ATOM)? {
                return Ok(());
            }
            p.param(r.number())
        }
        NodeRef::AExpr(e) => a_expr(p, node, e, ex),
        NodeRef::BoolExpr(b) => bool_expr(p, node, b.boolop(), b.args(), ex),
        NodeRef::FuncCall(f) => func_call(p, node, f, ex),
        NodeRef::TypeCast(c) => {
            let ty = c
                .type_name()
                .ok_or_else(|| invalid(Some(NodeTag::TypeCast), "a cast without a type"))?;
            if ex.cat <= Cat::C {
                // CAST(x AS t), a function to gram.y, gives the same tree as
                // x::t (gram.y L15887-L15888, L14946-L14947).
                p.kw("CAST");
                p.p(Punct::Call);
                p.req(c.arg(), NodeTag::TypeCast, Role::Expr(Ex::TOP))?;
                p.kw("AS");
                p.node(NodeRef::TypeName(ty), Role::Type);
                p.p(Punct::Close);
                return Ok(());
            }
            if wrap(p, node, ex, Form::postfix(TYPECAST, Cat::B))? {
                return Ok(());
            }
            p.req(
                c.arg(),
                NodeTag::TypeCast,
                Role::Expr(ex.at(ex.left, TYPECAST)),
            )?;
            p.p(Punct::Cast);
            p.node(NodeRef::TypeName(ty), Role::Type);
            Ok(())
        }
        NodeRef::CollateClause(c) => {
            if wrap(p, node, ex, Form::postfix(COLLATE, Cat::A))? {
                return Ok(());
            }
            p.req(
                c.arg(),
                NodeTag::CollateClause,
                Role::Expr(ex.at(ex.left, COLLATE)),
            )?;
            p.kw("COLLATE");
            p.dotted(c.collname(), Class::ColId, NodeTag::CollateClause)
        }
        NodeRef::NullTest(t) => {
            if t.argisrow() {
                return Err(invalid(
                    Some(NodeTag::NullTest),
                    "argisrow, which gram.y never sets",
                ));
            }
            if wrap(p, node, ex, Form::postfix(IS, Cat::A))? {
                return Ok(());
            }
            p.req(t.arg(), NodeTag::NullTest, Role::Expr(ex.at(ex.left, IS)))?;
            p.kw(match t.nulltesttype() {
                NullTestType::IsNull => "IS NULL",
                NullTestType::IsNotNull => "IS NOT NULL",
            });
            Ok(())
        }
        NodeRef::BooleanTest(t) => {
            if wrap(p, node, ex, Form::postfix(IS, Cat::A))? {
                return Ok(());
            }
            p.req(
                t.arg(),
                NodeTag::BooleanTest,
                Role::Expr(ex.at(ex.left, IS)),
            )?;
            p.kw(match t.booltesttype() {
                BoolTestType::IsTrue => "IS TRUE",
                BoolTestType::IsNotTrue => "IS NOT TRUE",
                BoolTestType::IsFalse => "IS FALSE",
                BoolTestType::IsNotFalse => "IS NOT FALSE",
                BoolTestType::IsUnknown => "IS UNKNOWN",
                BoolTestType::IsNotUnknown => "IS NOT UNKNOWN",
            });
            Ok(())
        }
        NodeRef::SubLink(s) => sub_link(p, node, s, ex),
        NodeRef::CaseExpr(c) => {
            if wrap(p, node, ex, Form::ATOM)? {
                return Ok(());
            }
            p.kw("CASE");
            if let Some(arg) = c.arg() {
                p.node(arg, Role::Expr(Ex::TOP));
            }
            if c.args().is_empty() {
                return Err(invalid(Some(NodeTag::CaseExpr), "a CASE without WHEN"));
            }
            p.list(c.args(), Sep::Nothing, Role::When);
            if let Some(d) = c.defresult() {
                p.kw("ELSE");
                p.node(d, Role::Expr(Ex::TOP));
            }
            p.kw("END");
            Ok(())
        }
        NodeRef::CoalesceExpr(c) => {
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            p.kw("COALESCE");
            call_args(p, c.args(), NodeTag::CoalesceExpr)
        }
        NodeRef::MinMaxExpr(m) => {
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            p.kw(match m.op() {
                MinMaxOp::IsGreatest => "GREATEST",
                MinMaxOp::IsLeast => "LEAST",
            });
            call_args(p, m.args(), NodeTag::MinMaxExpr)
        }
        NodeRef::RowExpr(r) => {
            if !r.colnames().is_empty() {
                return Err(invalid(
                    Some(NodeTag::RowExpr),
                    "column names, which gram.y never sets",
                ));
            }
            if wrap(p, node, ex, Form::ATOM)? {
                return Ok(());
            }
            match r.row_format() {
                // `explicit_row` (gram.y L16628-L16630).
                CoercionForm::CoerceExplicitCall => {
                    p.kw("ROW");
                    p.p(Punct::Call);
                    p.list(r.args(), Sep::Comma, Role::Expr(Ex::TOP));
                    p.p(Punct::Close);
                }
                // `implicit_row` (gram.y L16632-L16633): two or more.
                CoercionForm::CoerceImplicitCast if r.args().len() >= 2 => {
                    p.paren_list(r.args(), Role::Expr(Ex::TOP));
                }
                _ => {
                    return Err(invalid(
                        Some(NodeTag::RowExpr),
                        "a row that is neither ROW(...) nor two or more values in parentheses",
                    ));
                }
            }
            Ok(())
        }
        NodeRef::AArrayExpr(a) => {
            if wrap(p, node, ex, Form::ATOM)? {
                return Ok(());
            }
            p.kw("ARRAY");
            p.p(Punct::LBracket);
            array_elements(p, a.elements());
            Ok(())
        }
        NodeRef::AIndirection(i) => {
            let tag = NodeTag::AIndirection;
            if wrap(p, node, ex, Form::ATOM)? {
                return Ok(());
            }
            let indirection = i.indirection();
            if indirection.is_empty() {
                return Err(invalid(Some(tag), "an empty indirection"));
            }
            let arg = i
                .arg()
                .ok_or_else(|| invalid(Some(tag), "an indirection of nothing"))?;
            // `'(' a_expr ')' opt_indirection` builds this node (gram.y
            // L15540-L15552), and so do a parameter's indirection, `PARAM
            // opt_indirection` (L15523-L15539), and a column's subscripts,
            // `ColId indirection` (makeColumnRef, L18725-L18772), with less
            // of Bison's stack. A column keeps the names before its first
            // subscript, so without the parentheses its indirection has to
            // start with one (`(a).b` is not `a.b`), and a `*` has to end
            // the column (`(t.*)[1]` cannot lose them).
            let bare = match arg {
                NodeRef::ParamRef(_) => true,
                NodeRef::ColumnRef(c) => {
                    matches!(indirection.first(), Some(Some(NodeRef::AIndices(_))))
                        && c.fields()
                            .iter()
                            .all(|f| matches!(f, Some(NodeRef::String(_))))
                }
                _ => false,
            };
            if bare {
                p.node(arg, Role::Expr(Ex::C));
            } else {
                p.p(Punct::Open);
                p.node(arg, Role::Expr(Ex::TOP));
                p.p(Punct::Close);
            }
            p.list(indirection, Sep::Nothing, Role::Indirection);
            Ok(())
        }
        NodeRef::SqlvalueFunction(f) => {
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            use SqlValueFunctionOp as Op;
            let (kw, typmod) = match f.op() {
                Op::SvfopCurrentDate => ("CURRENT_DATE", false),
                Op::SvfopCurrentTime => ("CURRENT_TIME", false),
                Op::SvfopCurrentTimeN => ("CURRENT_TIME", true),
                Op::SvfopCurrentTimestamp => ("CURRENT_TIMESTAMP", false),
                Op::SvfopCurrentTimestampN => ("CURRENT_TIMESTAMP", true),
                Op::SvfopLocaltime => ("LOCALTIME", false),
                Op::SvfopLocaltimeN => ("LOCALTIME", true),
                Op::SvfopLocaltimestamp => ("LOCALTIMESTAMP", false),
                Op::SvfopLocaltimestampN => ("LOCALTIMESTAMP", true),
                Op::SvfopCurrentRole => ("CURRENT_ROLE", false),
                Op::SvfopCurrentUser => ("CURRENT_USER", false),
                Op::SvfopUser => ("USER", false),
                Op::SvfopSessionUser => ("SESSION_USER", false),
                Op::SvfopCurrentCatalog => ("CURRENT_CATALOG", false),
                Op::SvfopCurrentSchema => ("CURRENT_SCHEMA", false),
            };
            p.kw(kw);
            if typmod {
                if f.typmod() < 0 {
                    return Err(invalid(
                        Some(NodeTag::SqlvalueFunction),
                        "a negative precision",
                    ));
                }
                p.p(Punct::Call);
                p.int(i64::from(f.typmod()));
                p.p(Punct::Close);
            } else if f.typmod() != -1 {
                return Err(invalid(
                    Some(NodeTag::SqlvalueFunction),
                    "a precision gram.y does not set",
                ));
            }
            Ok(())
        }
        NodeRef::GroupingFunc(g) => {
            if wrap(p, node, ex, Form::ATOM)? {
                return Ok(());
            }
            p.kw("GROUPING");
            call_args(p, g.args(), NodeTag::GroupingFunc)
        }
        NodeRef::MergeSupportFunc(_) => {
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            p.kw("MERGE_ACTION");
            p.p(Punct::Call);
            p.p(Punct::Close);
            Ok(())
        }
        NodeRef::SetToDefault(_) => {
            if wrap(p, node, ex, Form::CLOSED)? {
                return Ok(());
            }
            p.kw("DEFAULT");
            Ok(())
        }
        NodeRef::XmlExpr(x) => xml_expr(p, node, x, ex),
        NodeRef::XmlSerialize(x) => {
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            p.kw("XMLSERIALIZE");
            p.p(Punct::Call);
            p.kw(document_or_content(x.xmloption()));
            p.req(x.expr(), NodeTag::XmlSerialize, Role::Expr(Ex::TOP))?;
            p.kw("AS");
            let ty = x
                .type_name()
                .ok_or_else(|| invalid(Some(NodeTag::XmlSerialize), "no type"))?;
            p.node(NodeRef::TypeName(ty), Role::Type);
            if x.indent() {
                p.kw("INDENT");
            }
            p.p(Punct::Close);
            Ok(())
        }
        _ => crate::json::expr(p, node, ex),
    }
}

fn document_or_content(o: XmlOptionType) -> &'static str {
    match o {
        XmlOptionType::XmloptionDocument => "DOCUMENT",
        XmlOptionType::XmloptionContent => "CONTENT",
    }
}

/// `(a, b, ...)` after a keyword, which must have at least one.
fn call_args<'a>(p: &mut Printer<'a>, args: ListRef<'a>, tag: NodeTag) -> R {
    if args.is_empty() {
        return Err(invalid(Some(tag), "no arguments where gram.y takes a list"));
    }
    p.p(Punct::Call);
    p.list(args, Sep::Comma, Role::Expr(Ex::TOP));
    p.p(Punct::Close);
    Ok(())
}

fn a_const<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, c: View<'a, AConst>, ex: Ex) -> R {
    let val = c.val();
    // A sign is a prefix minus to gram.y, which folds it into the
    // constant (`doNegate` and `doNegateFloat`, gram.y L19153-L19188).
    let negative = match val {
        Some(Val::Ival(i)) => i < 0,
        Some(Val::Fval(f)) => f.starts_with('-'),
        _ => false,
    };
    let form = if negative {
        Form::prefix(UMINUS, Cat::B)
    } else {
        Form::ATOM
    };
    if wrap(p, node, ex, form)? {
        return Ok(());
    }
    match val {
        None => p.kw("NULL"),
        Some(Val::Ival(i)) => {
            // -2147483648 is too long for an integer token, so gram.y
            // reads it as a Float.
            if i == i32::MIN {
                return Err(invalid(Some(NodeTag::AConst), "-2147483648 as an Integer"));
            }
            p.int(i64::from(i));
        }
        Some(Val::Fval(f)) => {
            if !is_float_text(f) {
                return Err(invalid(
                    Some(NodeTag::AConst),
                    "a Float whose text is no number that the scanner keeps as text",
                ));
            }
            p.num(f);
        }
        Some(Val::Boolval(b)) => p.kw(if b { "TRUE" } else { "FALSE" }),
        Some(Val::Sval(s)) => p.string(s),
        Some(Val::Bsval(b)) => p.bits(b),
    }
    Ok(())
}

/// `columnref` (gram.y L16928-L16936): a `ColId`, then `attr_name`s and
/// maybe a last `*`; or `*` alone, from a target list.
pub(crate) fn column_ref<'a>(p: &mut Printer<'a>, fields: ListRef<'a>) -> R {
    if fields.is_empty() {
        return Err(invalid(
            Some(NodeTag::ColumnRef),
            "a column reference without fields",
        ));
    }
    let last = fields.len() - 1;
    for (i, f) in fields.iter().enumerate() {
        if i > 0 {
            p.p(Punct::Dot);
        }
        match f {
            Some(NodeRef::String(s)) => p.name(
                s.sval(),
                if i == 0 {
                    Class::ColId
                } else {
                    Class::ColLabel
                },
            )?,
            Some(NodeRef::AStar(_)) if i == last => p.p(Punct::Star),
            _ => {
                return Err(invalid(
                    Some(NodeTag::ColumnRef),
                    "a field that is neither a name nor a last *",
                ));
            }
        }
    }
    Ok(())
}

/// The brackets of an `A_ArrayExpr` and what they hold (`array_expr`,
/// gram.y L16749-L16765). When every element is an array, each prints as
/// a bare `[...]` (`array_expr_list`): an inner `ARRAY[...]` builds the
/// same node with more of Bison's stack.
fn array_elements<'a>(p: &mut Printer<'a>, elements: ListRef<'a>) {
    let inner = !elements.is_empty()
        && elements
            .iter()
            .all(|e| matches!(e, Some(NodeRef::AArrayExpr(_))));
    p.list(
        elements,
        Sep::Comma,
        if inner {
            Role::SubArray
        } else {
            Role::Expr(Ex::TOP)
        },
    );
    p.p(Punct::RBracket);
}

/// An element of `array_expr_list`: an inner array as `[...]`.
pub(crate) fn sub_array<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let NodeRef::AArrayExpr(a) = node else {
        return Err(invalid(
            Some(node.tag()),
            "an inner array that is not an array",
        ));
    };
    p.p(Punct::Bracket);
    array_elements(p, a.elements());
    Ok(())
}
