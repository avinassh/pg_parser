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

/// An operator's name: one `String`, or qualified ones.
enum OpName<'a> {
    Bare(&'a str),
    Qualified(ListRef<'a>),
}

fn op_name<'a>(names: ListRef<'a>, tag: NodeTag) -> Result<OpName<'a>, DeparseError> {
    let mut last = None;
    for n in names.iter() {
        match n {
            Some(NodeRef::String(s)) if !s.sval().is_empty() => last = Some(s.sval()),
            _ => {
                return Err(invalid(
                    Some(tag),
                    "an operator name that is not a list of names",
                ));
            }
        }
    }
    match (names.len(), last) {
        (_, Some(op)) if !is_operator(op) => Err(invalid(
            Some(tag),
            "an operator name that the scanner does not read back as one",
        )),
        (1, Some(op)) => Ok(OpName::Bare(op)),
        (_, Some(_)) => Ok(OpName::Qualified(names)),
        _ => Err(invalid(Some(tag), "an empty operator name")),
    }
}

/// An operator that the scanner returns as itself, not as `Op` (scan.l
/// L366, L881-L992): it has a line of its own in the precedence
/// table, and no rule takes it as a prefix operator but `+` and `-`.
fn is_math_op(op: &str) -> bool {
    matches!(
        op,
        "+" | "-" | "*" | "/" | "%" | "^" | "<" | ">" | "=" | "<=" | ">=" | "<>"
    )
}

/// `OPERATOR(schema.op)` (`qual_Op`, gram.y L16658-L16662).
fn qualified_op<'a>(p: &mut Printer<'a>, names: ListRef<'a>, tag: NodeTag) -> R {
    p.kw("OPERATOR");
    p.p(Punct::Call);
    let last = names.len().saturating_sub(1);
    for (i, n) in names.iter().enumerate() {
        let Some(NodeRef::String(s)) = n else {
            return Err(invalid(
                Some(tag),
                "an operator name that is not a list of names",
            ));
        };
        if i == last {
            p.op(s.sval());
        } else {
            p.name(s.sval(), Class::ColId)?;
            p.p(Punct::Dot);
        }
    }
    p.p(Punct::Close);
    Ok(())
}

/// An operator as `subquery_Op` or `qual_all_Op` take it: bare, or
/// `OPERATOR(...)`. The level is that of its token.
pub(crate) fn any_op<'a>(
    p: &mut Printer<'a>,
    names: ListRef<'a>,
    tag: NodeTag,
) -> Result<Level, DeparseError> {
    match op_name(names, tag)? {
        OpName::Bare(op) => {
            p.op(op);
            Ok(binary_level(op))
        }
        OpName::Qualified(names) => {
            qualified_op(p, names, tag)?;
            Ok(OP)
        }
    }
}

/// The level of an operator's token, as [`any_op`] prints it.
fn op_level(names: ListRef<'_>, tag: NodeTag) -> Result<Level, DeparseError> {
    Ok(match op_name(names, tag)? {
        OpName::Bare(op) => binary_level(op),
        OpName::Qualified(_) => OP,
    })
}

/// `name` is the one-element name list `[op]`.
fn named(names: ListRef<'_>, op: &str) -> bool {
    names.len() == 1 && matches!(names.first(), Some(Some(NodeRef::String(s))) if s.sval() == op)
}

fn a_expr<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, e: View<'a, AExpr>, ex: Ex) -> R {
    let tag = NodeTag::AExpr;
    match e.kind() {
        AExprKind::AexprOp => {
            let rexpr = e
                .rexpr()
                .ok_or_else(|| invalid(Some(tag), "an operator without a right operand"))?;
            let name = op_name(e.name(), tag)?;
            match e.lexpr() {
                Some(lexpr) => {
                    let level = match name {
                        OpName::Bare(op) => binary_level(op),
                        OpName::Qualified(_) => OP,
                    };
                    if wrap(p, node, ex, Form::binary(level, Cat::B))? {
                        return Ok(());
                    }
                    p.node(lexpr, Role::Expr(ex.at(ex.left, level)));
                    match name {
                        OpName::Bare(op) => p.op(op),
                        OpName::Qualified(names) => qualified_op(p, names, tag)?,
                    }
                    p.node(rexpr, Role::Expr(ex.at(level, ex.right)));
                    Ok(())
                }
                None => {
                    // `'+' a_expr` and `'-' a_expr` are UMINUS's; every other
                    // prefix operator is `qual_Op a_expr %prec Op` (gram.y
                    // L14980-L14983, L15011-L15012). `'-' a_expr` folds the
                    // minus into a number (`doNegate`, gram.y L19153-L19188),
                    // and `qual_Op a_expr` does not: a minus on a number is
                    // written `OPERATOR(-) 1`.
                    let number = match rexpr {
                        NodeRef::AConst(c) => matches!(c.val(), Some(Val::Ival(_) | Val::Fval(_))),
                        _ => false,
                    };
                    let level = match name {
                        OpName::Bare("+") => UMINUS,
                        OpName::Bare("-") if !number => UMINUS,
                        _ => OP,
                    };
                    if wrap(p, node, ex, Form::prefix(level, Cat::B))? {
                        return Ok(());
                    }
                    match name {
                        OpName::Bare(op) if level == UMINUS || !is_math_op(op) => p.prefix(op),
                        // `*`, `=` and the rest have no prefix rule:
                        // `OPERATOR(*) x` builds the bare name.
                        OpName::Bare(op) => {
                            p.kw("OPERATOR");
                            p.p(Punct::Call);
                            p.op(op);
                            p.p(Punct::Close);
                        }
                        OpName::Qualified(names) => qualified_op(p, names, tag)?,
                    }
                    p.node(rexpr, Role::Expr(ex.at(level, ex.right)));
                    Ok(())
                }
            }
        }
        AExprKind::AexprOpAny | AExprKind::AexprOpAll => {
            // `a_expr subquery_Op sub_type '(' a_expr ')'` (gram.y
            // L15330-L15336).
            let level = op_level(e.name(), tag)?;
            if wrap(p, node, ex, Form::postfix(level, Cat::A))? {
                return Ok(());
            }
            p.req(e.lexpr(), tag, Role::Expr(ex.at(ex.left, level)))?;
            any_op(p, e.name(), tag)?;
            p.kw(if e.kind() == AExprKind::AexprOpAny {
                "ANY"
            } else {
                "ALL"
            });
            p.p(Punct::Open);
            p.req(e.rexpr(), tag, Role::Expr(Ex::TOP))?;
            p.p(Punct::Close);
            Ok(())
        }
        AExprKind::AexprDistinct | AExprKind::AexprNotDistinct => {
            if !named(e.name(), "=") {
                return Err(invalid(
                    Some(tag),
                    "IS DISTINCT FROM with an operator other than =",
                ));
            }
            if wrap(p, node, ex, Form::binary(IS, Cat::B))? {
                return Ok(());
            }
            p.req(e.lexpr(), tag, Role::Expr(ex.at(ex.left, IS)))?;
            p.kw(if e.kind() == AExprKind::AexprDistinct {
                "IS DISTINCT FROM"
            } else {
                "IS NOT DISTINCT FROM"
            });
            p.req(e.rexpr(), tag, Role::Expr(ex.at(IS, ex.right)))
        }
        AExprKind::AexprNullif => {
            if !named(e.name(), "=") {
                return Err(invalid(Some(tag), "NULLIF with an operator other than ="));
            }
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            p.kw("NULLIF");
            p.p(Punct::Call);
            p.req(e.lexpr(), tag, Role::Expr(Ex::TOP))?;
            p.p(Punct::Comma);
            p.req(e.rexpr(), tag, Role::Expr(Ex::TOP))?;
            p.p(Punct::Close);
            Ok(())
        }
        AExprKind::AexprIn => {
            let not = if named(e.name(), "=") {
                false
            } else if named(e.name(), "<>") {
                true
            } else {
                return Err(invalid(Some(tag), "IN with an operator other than = or <>"));
            };
            let Some(NodeRef::List(items)) = e.rexpr() else {
                return Err(invalid(Some(tag), "IN without a list"));
            };
            if items.items().is_empty() {
                return Err(invalid(Some(tag), "IN with an empty list"));
            }
            if wrap(p, node, ex, Form::postfix(LIKE, Cat::A))? {
                return Ok(());
            }
            p.req(e.lexpr(), tag, Role::Expr(ex.at(ex.left, LIKE)))?;
            p.kw(if not { "NOT IN" } else { "IN" });
            p.paren_list(items.items(), Role::Expr(Ex::TOP));
            Ok(())
        }
        AExprKind::AexprLike | AExprKind::AexprIlike | AExprKind::AexprSimilar => {
            like(p, node, e, ex)
        }
        AExprKind::AexprBetween
        | AExprKind::AexprNotBetween
        | AExprKind::AexprBetweenSym
        | AExprKind::AexprNotBetweenSym => {
            let (name, kw) = match e.kind() {
                AExprKind::AexprBetween => ("BETWEEN", "BETWEEN"),
                AExprKind::AexprNotBetween => ("NOT BETWEEN", "NOT BETWEEN"),
                AExprKind::AexprBetweenSym => ("BETWEEN SYMMETRIC", "BETWEEN SYMMETRIC"),
                _ => ("NOT BETWEEN SYMMETRIC", "NOT BETWEEN SYMMETRIC"),
            };
            if !named(e.name(), name) {
                return Err(invalid(Some(tag), "BETWEEN whose name is not its kind's"));
            }
            let Some(NodeRef::List(bounds)) = e.rexpr() else {
                return Err(invalid(Some(tag), "BETWEEN without a list of bounds"));
            };
            let (Some(Some(lower)), Some(Some(upper)), 2) = (
                bounds.items().get(0),
                bounds.items().get(1),
                bounds.items().len(),
            ) else {
                return Err(invalid(Some(tag), "BETWEEN without exactly two bounds"));
            };
            // `a_expr BETWEEN opt_asymmetric b_expr AND a_expr %prec
            // BETWEEN` (gram.y L15241-L15272).
            if wrap(p, node, ex, Form::binary(LIKE, Cat::A))? {
                return Ok(());
            }
            p.req(e.lexpr(), tag, Role::Expr(ex.at(ex.left, LIKE)))?;
            p.kw(kw);
            p.node(lower, Role::Expr(Ex::B));
            p.kw("AND");
            p.node(upper, Role::Expr(ex.at(LIKE, ex.right)));
            Ok(())
        }
    }
}

/// `LIKE`, `ILIKE` and `SIMILAR TO`, with `NOT` and `ESCAPE` (gram.y
/// L15023-L15115).
fn like<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, e: View<'a, AExpr>, ex: Ex) -> R {
    let tag = NodeTag::AExpr;
    let (kind, op_kw, not_kw, op, not_op) = match e.kind() {
        AExprKind::AexprLike => ("like", "LIKE", "NOT LIKE", "~~", "!~~"),
        AExprKind::AexprIlike => ("ilike", "ILIKE", "NOT ILIKE", "~~*", "!~~*"),
        _ => ("similar", "SIMILAR TO", "NOT SIMILAR TO", "~", "!~"),
    };
    let kw = if named(e.name(), op) {
        op_kw
    } else if named(e.name(), not_op) {
        not_kw
    } else {
        return Err(invalid(
            Some(tag),
            "LIKE, ILIKE or SIMILAR TO with another operator",
        ));
    };
    let rexpr = e
        .rexpr()
        .ok_or_else(|| invalid(Some(tag), "LIKE without a pattern"))?;
    // gram.y puts an ESCAPE into `like_escape(pattern, escape)`, and every
    // SIMILAR TO pattern into `similar_to_escape(pattern[, escape])`, both
    // plain calls.
    let escape_fn = if kind == "similar" {
        "similar_to_escape"
    } else {
        "like_escape"
    };
    let (pattern, escape) = match system_call(rexpr, escape_fn, CoercionForm::CoerceExplicitCall) {
        Some(args) if kind == "similar" && (args.len() == 1 || args.len() == 2) => {
            (args.get(0).flatten(), args.get(1).flatten())
        }
        Some(args) if kind != "similar" && args.len() == 2 => {
            (args.get(0).flatten(), args.get(1).flatten())
        }
        _ if kind == "similar" => {
            return Err(invalid(
                Some(tag),
                "SIMILAR TO whose pattern is not similar_to_escape(...)",
            ));
        }
        _ => (Some(rexpr), None),
    };
    let pattern = pattern.ok_or_else(|| invalid(Some(tag), "a NULL pattern"))?;
    if wrap(p, node, ex, Form::binary(LIKE, Cat::A))? {
        return Ok(());
    }
    p.req(e.lexpr(), tag, Role::Expr(ex.at(ex.left, LIKE)))?;
    p.kw(kw);
    match escape {
        Some(escape) => {
            p.node(pattern, Role::Expr(ex.at(LIKE, ESCAPE)));
            p.kw("ESCAPE");
            p.node(escape, Role::Expr(ex.at(LIKE, ex.right)));
        }
        None => p.node(pattern, Role::Expr(ex.at(LIKE, ex.right))),
    }
    Ok(())
}

/// The arguments of `node` if it is a call of `pg_catalog.name` in the
/// given form, with nothing else set.
fn system_call<'a>(node: NodeRef<'a>, name: &str, form: CoercionForm) -> Option<ListRef<'a>> {
    let NodeRef::FuncCall(f) = node else {
        return None;
    };
    if f.funcformat() != form || !plain_call(f) || system_name(f.funcname()) != Some(name) {
        return None;
    }
    Some(f.args())
}

/// The name of a `SystemFuncName` (`pg_catalog.name`, gram.y L19121-L19124).
fn system_name<'a>(names: ListRef<'a>) -> Option<&'a str> {
    match (names.len(), names.get(0), names.get(1)) {
        (2, Some(Some(NodeRef::String(s))), Some(Some(NodeRef::String(n))))
            if s.sval() == "pg_catalog" =>
        {
            Some(n.sval())
        }
        _ => None,
    }
}

/// The keyword that spells `f`, a call with nothing but a name and
/// arguments, where gram.y has one: `OVERLAY(...)` and `SUBSTRING(...)`
/// call `overlay` and `substring` (gram.y L15917-L15927,
/// L15952-L15962), and `JSON_OBJECT(...)` with arguments calls
/// `pg_catalog.json_object` (L16107-L16112). Each takes less of Bison's
/// stack than the name would, in quotes or qualified.
fn keyword_call(f: View<'_, FuncCall>) -> Option<&'static str> {
    if !plain_call(f) {
        return None;
    }
    let names = f.funcname();
    match (names.len(), names.first()) {
        (1, Some(Some(NodeRef::String(s)))) => match s.sval() {
            "overlay" => Some("OVERLAY"),
            "substring" => Some("SUBSTRING"),
            _ => None,
        },
        _ if system_name(names) == Some("json_object") && !f.args().is_empty() => {
            Some("JSON_OBJECT")
        }
        _ => None,
    }
}

/// A call with nothing but a name and arguments.
fn plain_call(f: View<'_, FuncCall>) -> bool {
    f.agg_order().is_empty()
        && f.agg_filter().is_none()
        && f.over().is_none()
        && !f.agg_within_group()
        && !f.agg_star()
        && !f.agg_distinct()
        && !f.func_variadic()
        && null_treatment(f) == 0
}

#[cfg(feature = "pg18")]
fn null_treatment(_: View<'_, FuncCall>) -> i32 {
    0
}

/// `null_treatment` (gram.y L16668-L16672 at REL_19_0): 0, or
/// `PARSER_IGNORE_NULLS` (1) or `PARSER_RESPECT_NULLS` (2).
#[cfg(not(feature = "pg18"))]
fn null_treatment(f: View<'_, FuncCall>) -> i32 {
    f.ignore_nulls()
}

fn bool_expr<'a>(
    p: &mut Printer<'a>,
    node: NodeRef<'a>,
    op: BoolExprType,
    args: ListRef<'a>,
    ex: Ex,
) -> R {
    let tag = NodeTag::BoolExpr;
    let (level, sep, kw) = match op {
        BoolExprType::AndExpr => (AND, Sep::And, "AND"),
        BoolExprType::OrExpr => (OR, Sep::Or, "OR"),
        BoolExprType::NotExpr => {
            let (1, Some(Some(arg))) = (args.len(), args.get(0)) else {
                return Err(invalid(Some(tag), "NOT without exactly one argument"));
            };
            if wrap(p, node, ex, Form::prefix(NOT, Cat::A))? {
                return Ok(());
            }
            p.kw("NOT");
            p.node(arg, Role::Expr(ex.at(NOT, ex.right)));
            return Ok(());
        }
    };
    let n = args.len();
    let (Some(Some(first)), Some(Some(last))) = (args.first(), args.last()) else {
        return Err(invalid(Some(tag), "AND or OR without arguments"));
    };
    if n < 2 {
        return Err(invalid(
            Some(tag),
            "AND or OR with fewer than two arguments",
        ));
    }
    // `makeAndExpr` and `makeOrExpr` (gram.y L19191-L19222) append to a
    // left argument of the same kind, so no parse puts one first.
    if matches!(first, NodeRef::BoolExpr(b) if b.boolop() == op) {
        return Err(invalid(
            Some(tag),
            "AND or OR whose first argument is the same operator",
        ));
    }
    if wrap(p, node, ex, Form::binary(level, Cat::A))? {
        return Ok(());
    }
    p.node(first, Role::Expr(ex.at(ex.left, level)));
    p.kw(kw);
    if n > 2 {
        p.list_range(args, 1, n - 1, sep, Role::Expr(ex.at(level, level)));
        p.kw(kw);
    }
    p.node(last, Role::Expr(ex.at(level, ex.right)));
    Ok(())
}

fn sub_link<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, s: View<'a, pg_ast::SubLink>, ex: Ex) -> R {
    let tag = NodeTag::SubLink;
    let select = s
        .subselect()
        .ok_or_else(|| invalid(Some(tag), "a sublink without a query"))?;
    let bare = s.testexpr().is_none() && s.oper_name().is_empty();
    match s.sub_link_type() {
        SubLinkType::ExistsSublink | SubLinkType::ArraySublink | SubLinkType::ExprSublink
            if bare =>
        {
            if wrap(p, node, ex, Form::ATOM)? {
                return Ok(());
            }
            match s.sub_link_type() {
                SubLinkType::ExistsSublink => p.kw("EXISTS"),
                SubLinkType::ArraySublink => {
                    p.kw("ARRAY");
                    p.p(Punct::Call);
                    p.node(select, Role::Select(Sel::Plain));
                    p.p(Punct::Close);
                    return Ok(());
                }
                _ => {}
            }
            p.node(select, Role::Select(Sel::Parens));
            Ok(())
        }
        SubLinkType::AnySublink if s.oper_name().is_empty() => {
            // `a_expr IN_P select_with_parens` (gram.y L15273-L15285).
            if wrap(p, node, ex, Form::postfix(LIKE, Cat::A))? {
                return Ok(());
            }
            p.req(s.testexpr(), tag, Role::Expr(ex.at(ex.left, LIKE)))?;
            p.kw("IN");
            p.node(select, Role::Select(Sel::Parens));
            Ok(())
        }
        SubLinkType::AnySublink | SubLinkType::AllSublink => {
            // `a_expr subquery_Op sub_type select_with_parens` (gram.y
            // L15318-L15329).
            let level = op_level(s.oper_name(), tag)?;
            if wrap(p, node, ex, Form::postfix(level, Cat::A))? {
                return Ok(());
            }
            p.req(s.testexpr(), tag, Role::Expr(ex.at(ex.left, level)))?;
            any_op(p, s.oper_name(), tag)?;
            p.kw(if s.sub_link_type() == SubLinkType::AnySublink {
                "ANY"
            } else {
                "ALL"
            });
            p.node(select, Role::Select(Sel::Parens));
            Ok(())
        }
        _ => Err(invalid(Some(tag), "a sublink type gram.y does not build")),
    }
}
