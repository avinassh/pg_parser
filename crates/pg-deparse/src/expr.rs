//! Expressions (`a_expr`, `b_expr`, `c_expr`; gram.y L14945-L15656) and
//! type names (`Typename`, gram.y L14459-L14907).
//!
//! Each node prints as the one form that gram.y builds it from, or, where
//! several build the same tree, as the one that is simplest to get right:
//! a type name always as its generic, qualified spelling
//! (`pg_catalog.int4`, `pg_catalog.interval(32767, 3)`), a constant with a
//! type as a cast (`'1'::pg_catalog.int4`), `a LIKE b` with an operator
//! name as written in the tree (`a ~~ ANY (...)`). A NOT over one of the
//! four predicates that take it in their middle too (`x NOT IN (SELECT
//! ...)`, `x IS NOT DOCUMENT`, `x IS NOT [form] NORMALIZED`, `x IS NOT
//! JSON`) prints there, so that a chain of them needs no parentheses,
//! unless only the NOT in front fits without them (`y || NOT x IN (SELECT
//! ...)`). The [`prec`](crate::prec) module decides the parentheses.

use pg_ast::view::{ListRef, NodeRef, View, a_const::Val};
use pg_ast::{
    AConst, AExpr, AExprKind, BoolExprType, BoolTestType, CoercionForm, FuncCall, MinMaxOp,
    NodeTag, NullTestType, SqlValueFunctionOp, SubLinkType, TypeName, WindowDef, XmlExprOp,
    XmlOptionType,
};
use pg_parser::actions::support::TEXTOID;

use crate::DeparseError;
use crate::machine::{Printer, R, Role, Sel, Sep, invalid, never_set};
use crate::out::{Class, Punct, is_float_text, is_operator};
use crate::parts;
use crate::prec::{
    AND, AT, COLLATE, Cat, ESCAPE, Ex, Form, IS, LIKE, Level, NOT, OP, OR, TYPECAST, UMINUS, WITH,
    binary_level,
};

/// The frame options of a window (parsenodes.h L607-L636), without the
/// `FRAMEOPTION_` of their names. `DEFAULTS` is RANGE UNBOUNDED PRECEDING,
/// the frame of a window without a frame clause.
mod frame {
    pub use pg_ast::{
        FRAMEOPTION_BETWEEN as BETWEEN, FRAMEOPTION_DEFAULTS as DEFAULTS,
        FRAMEOPTION_END_CURRENT_ROW as END_CURRENT_ROW,
        FRAMEOPTION_EXCLUDE_CURRENT_ROW as EXCLUDE_CURRENT_ROW,
        FRAMEOPTION_EXCLUDE_GROUP as EXCLUDE_GROUP, FRAMEOPTION_EXCLUDE_TIES as EXCLUDE_TIES,
        FRAMEOPTION_GROUPS as GROUPS, FRAMEOPTION_NONDEFAULT as NONDEFAULT,
        FRAMEOPTION_RANGE as RANGE, FRAMEOPTION_ROWS as ROWS,
        FRAMEOPTION_START_CURRENT_ROW as START_CURRENT_ROW,
        FRAMEOPTION_START_OFFSET_FOLLOWING as START_OFFSET_FOLLOWING,
        FRAMEOPTION_START_OFFSET_PRECEDING as START_OFFSET_PRECEDING,
        FRAMEOPTION_START_UNBOUNDED_FOLLOWING as START_UNBOUNDED_FOLLOWING,
        FRAMEOPTION_START_UNBOUNDED_PRECEDING as START_UNBOUNDED_PRECEDING,
    };
    /// The start's bits; the end's are these shifted left by one
    /// (`frame_extent`, gram.y L16493-L16549).
    pub const START: i32 = START_UNBOUNDED_PRECEDING
        | START_UNBOUNDED_FOLLOWING
        | START_CURRENT_ROW
        | START_OFFSET_PRECEDING
        | START_OFFSET_FOLLOWING;
    pub const END: i32 = START << 1;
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
/// whether it did.
pub(crate) fn wrap<'a>(
    p: &mut Printer<'a>,
    node: NodeRef<'a>,
    ex: Ex,
    form: Form,
) -> Result<bool, DeparseError> {
    if ex.fits(form) {
        return Ok(false);
    }
    parens(p, node, ex)?;
    Ok(true)
}

/// Puts `node` in parentheses. `'(' a_expr ')'` adds no node (gram.y
/// L15540-L15552), so the text inside is the node again, in a delimited
/// position.
pub(crate) fn parens<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, ex: Ex) -> R {
    if ex.cat == Cat::Func {
        return Err(invalid(
            Some(node.tag()),
            "FROM takes a function call here, and nothing else",
        ));
    }
    p.p(Punct::Open);
    p.node(
        node,
        Role::Expr(Ex {
            not: ex.not,
            ..Ex::TOP
        }),
    );
    p.p(Punct::Close);
    Ok(())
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
                parts::typename(p, ty)?;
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
            parts::typename(p, ty)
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
            if c.casetype() != 0 || c.casecollid() != 0 {
                return Err(never_set(NodeTag::CaseExpr));
            }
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
            if c.coalescetype() != 0 || c.coalescecollid() != 0 {
                return Err(never_set(NodeTag::CoalesceExpr));
            }
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            p.kw("COALESCE");
            call_args(p, c.args(), NodeTag::CoalesceExpr)
        }
        NodeRef::MinMaxExpr(m) => {
            if m.minmaxtype() != 0 || m.minmaxcollid() != 0 || m.inputcollid() != 0 {
                return Err(never_set(NodeTag::MinMaxExpr));
            }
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
            if r.row_typeid() != 0 || !r.colnames().is_empty() {
                return Err(never_set(NodeTag::RowExpr));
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
            check_indirection(indirection, tag)?;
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
            // the column (`(t.*)[1]` cannot lose them). A scalar subquery
            // has parentheses of its own, which are enough: gram.y has
            // `select_with_parens indirection` (L15569-L15593). The other
            // sublinks take no indirection without a pair.
            let bare = match arg {
                NodeRef::ParamRef(_) => true,
                NodeRef::SubLink(s) => s.sub_link_type() == SubLinkType::ExprSublink,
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
            if f.r#type() != 0 {
                return Err(never_set(NodeTag::SqlvalueFunction));
            }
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
            if !g.refs().is_empty() || !g.cols().is_empty() || g.agglevelsup() != 0 {
                return Err(never_set(NodeTag::GroupingFunc));
            }
            if wrap(p, node, ex, Form::ATOM)? {
                return Ok(());
            }
            p.kw("GROUPING");
            call_args(p, g.args(), NodeTag::GroupingFunc)
        }
        NodeRef::MergeSupportFunc(m) => {
            // The one type that gram.y sets (L16212).
            if m.msftype() != TEXTOID || m.msfcollid() != 0 {
                return Err(never_set(NodeTag::MergeSupportFunc));
            }
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            p.kw("MERGE_ACTION");
            p.p(Punct::Call);
            p.p(Punct::Close);
            Ok(())
        }
        NodeRef::SetToDefault(d) => {
            if d.type_id() != 0 || d.type_mod() != 0 || d.collation() != 0 {
                return Err(never_set(NodeTag::SetToDefault));
            }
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
            parts::simple_typename(p, ty)?;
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
        Some(Val::Bsval(b)) => p.bits(b)?,
    }
    Ok(())
}

/// `columnref` (gram.y L16928-L16936): a `ColId`, then `attr_name`s and
/// maybe a last `*`. A `*` alone is a target ([`is_star`]), and no
/// expression.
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
            Some(NodeRef::AStar(_)) if i == 0 => {
                return Err(invalid(
                    Some(NodeTag::ColumnRef),
                    "a * without a name before it where gram.y takes an expression",
                ));
            }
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

/// Whether `node` is the `*` of a target list (`target_el`, gram.y
/// L17275-L17287).
pub(crate) fn is_star(node: NodeRef<'_>) -> bool {
    let NodeRef::ColumnRef(c) = node else {
        return false;
    };
    c.fields().len() == 1 && matches!(c.fields().first(), Some(Some(NodeRef::AStar(_))))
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

/// An operator as `qual_all_Op` takes it in `def_arg` (gram.y
/// L16664-L16669): as `OPERATOR(...)`, which takes every operator's
/// name, qualified or not.
pub(crate) fn operator<'a>(p: &mut Printer<'a>, names: ListRef<'a>, tag: NodeTag) -> R {
    op_name(names, tag)?;
    qualified_op(p, names, tag)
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
            if e.rexpr().is_some_and(is_scalar_subquery) {
                return Err(invalid(
                    Some(tag),
                    "ANY or ALL with a scalar subquery as its array",
                ));
            }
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
            let items = items.items();
            if items.is_empty() {
                return Err(invalid(Some(tag), "IN with an empty list"));
            }
            if items.len() == 1 && items.first().flatten().is_some_and(is_scalar_subquery) {
                return Err(invalid(
                    Some(tag),
                    "IN with a scalar subquery as its only item",
                ));
            }
            if wrap(p, node, ex, Form::postfix(LIKE, Cat::A))? {
                return Ok(());
            }
            p.req(e.lexpr(), tag, Role::Expr(ex.at(ex.left, LIKE)))?;
            p.kw(if not { "NOT IN" } else { "IN" });
            p.paren_list(items, Role::Expr(Ex::TOP));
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

/// Whether `node` is a scalar subquery. Alone after ANY, ALL or IN it is
/// the subquery of a `SubLink`, however many parentheses are around it:
/// `select_with_parens` takes them all (gram.y L12790-L12813).
fn is_scalar_subquery(node: NodeRef<'_>) -> bool {
    matches!(node, NodeRef::SubLink(s) if s.sub_link_type() == SubLinkType::ExprSublink)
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
    // plain calls without named arguments. Any other call of `like_escape`
    // is a pattern that the statement itself wrote.
    let escape_fn = if kind == "similar" {
        "similar_to_escape"
    } else {
        "like_escape"
    };
    let (pattern, escape) = match system_call(rexpr, escape_fn, CoercionForm::CoerceExplicitCall) {
        Some(args) if kind == "similar" && (args.len() == 1 || args.len() == 2) => {
            (args.get(0).flatten(), args.get(1))
        }
        Some(args) if kind != "similar" && args.len() == 2 => (args.get(0).flatten(), args.get(1)),
        _ if kind == "similar" => {
            return Err(invalid(
                Some(tag),
                "SIMILAR TO whose pattern is not the similar_to_escape(...) that gram.y builds",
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
            p.req(escape, tag, Role::Expr(ex.at(LIKE, ex.right)))?;
        }
        None => p.node(pattern, Role::Expr(ex.at(LIKE, ex.right))),
    }
    Ok(())
}

/// The arguments of `node` if it is a call of `pg_catalog.name` in the
/// given form, with nothing else set and no argument by name, which the
/// syntax that builds such a call cannot spell.
fn system_call<'a>(node: NodeRef<'a>, name: &str, form: CoercionForm) -> Option<ListRef<'a>> {
    let NodeRef::FuncCall(f) = node else {
        return None;
    };
    if f.funcformat() != form || !plain_call(f) || system_name(f.funcname()) != Some(name) {
        return None;
    }
    let args = f.args();
    let by_name = args
        .iter()
        .any(|a| matches!(a, Some(NodeRef::NamedArgExpr(_))));
    (!by_name).then_some(args)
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
            // The NOT in the middle where that form fits, or where the
            // NOT in front does not fit either; in front where only it
            // fits, as after an operator that binds tighter than the
            // predicate (`y || NOT x IN (SELECT 1)`), where the NOT in the
            // middle would need parentheses.
            let front = Form::prefix(NOT, Cat::A);
            if not_form(arg, ex).is_some_and(|middle| ex.fits(middle) || !ex.fits(front)) {
                p.node(arg, Role::Expr(Ex { not: true, ..ex }));
                return Ok(());
            }
            if wrap(p, node, ex, front)? {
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

/// The form of `node` in `ex` with a NOT in its middle, where gram.y has
/// one that builds the same tree as the NOT in front (`makeNotExpr`): `x
/// NOT IN (SELECT ...)`, `x IS NOT DOCUMENT`, a `b_expr` too, `x IS NOT
/// [form] NORMALIZED` and `x IS NOT JSON` (gram.y L15295-L15308,
/// L15358-L15363 and L15505-L15510, L15378-L15393, L15411-L15418). It is
/// the form that the predicate's printer gives it. A chain of them needs
/// no more of Bison's stack than one of them. With the NOT in front, each
/// needs parentheses around the one before it.
fn not_form(node: NodeRef<'_>, ex: Ex) -> Option<Form> {
    match node {
        NodeRef::SubLink(s)
            if s.sub_link_type() == SubLinkType::AnySublink && s.oper_name().is_empty() =>
        {
            Some(Form::postfix(LIKE, Cat::A))
        }
        NodeRef::XmlExpr(x) if x.op() == XmlExprOp::IsDocument => Some(Form::postfix(IS, Cat::B)),
        // Before a WITH, an `IS JSON` without its uniqueness clause goes
        // in parentheses wherever it stands, which with the NOT in front
        // would go inside the NOT: `NOT (x IS JSON) WITH WRAPPER`.
        NodeRef::JsonIsPredicate(j) if !j.unique_keys() && ex.right == WITH => Some(Form::ATOM),
        NodeRef::JsonIsPredicate(_) => Some(Form::postfix(IS, Cat::A)),
        _ => system_call(node, "is_normalized", CoercionForm::CoerceSqlSyntax)
            .map(|_| Form::postfix(IS, Cat::A)),
    }
}

fn sub_link<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, s: View<'a, pg_ast::SubLink>, ex: Ex) -> R {
    let tag = NodeTag::SubLink;
    if s.sub_link_id() != 0 {
        return Err(never_set(tag));
    }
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
            // `a_expr [NOT_LA] IN_P select_with_parens` (gram.y
            // L15273-L15285, L15295-L15308).
            if wrap(p, node, ex, Form::postfix(LIKE, Cat::A))? {
                return Ok(());
            }
            p.req(s.testexpr(), tag, Role::Expr(ex.at(ex.left, LIKE)))?;
            p.kw(if ex.not { "NOT IN" } else { "IN" });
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

fn func_call<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, f: View<'a, FuncCall>, ex: Ex) -> R {
    match f.funcformat() {
        CoercionForm::CoerceExplicitCall => call(p, node, f, ex),
        CoercionForm::CoerceSqlSyntax => sql_syntax(p, node, f, ex),
        _ => Err(invalid(
            Some(NodeTag::FuncCall),
            "a call form gram.y does not build",
        )),
    }
}

/// A function name: `type_function_name`, or `ColId indirection`
/// (`func_name`, gram.y L17341-L17348).
pub(crate) fn func_name<'a>(p: &mut Printer<'a>, names: ListRef<'a>, tag: NodeTag) -> R {
    if names.len() == 1 {
        let Some(Some(NodeRef::String(s))) = names.first() else {
            return Err(invalid(Some(tag), "a function name that is not a name"));
        };
        p.name(s.sval(), Class::FuncName)
    } else {
        p.dotted(names, Class::ColId, tag)
    }
}

/// `func_application` and `func_expr` (gram.y L15658-L15795).
fn call<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, f: View<'a, FuncCall>, ex: Ex) -> R {
    let tag = NodeTag::FuncCall;
    let windowed = f.over().is_some()
        || f.agg_filter().is_some()
        || f.agg_within_group()
        || null_treatment(f) != 0;
    check_call(f)?;
    if wrap(p, node, ex, if windowed { Form::ATOM } else { Form::FUNC })? {
        return Ok(());
    }
    match keyword_call(f) {
        Some(kw) => p.kw(kw),
        None => func_name(p, f.funcname(), tag)?,
    }
    arguments(p, f);
    if f.agg_within_group() {
        p.kw("WITHIN GROUP");
        p.p(Punct::Open);
        p.kw("ORDER BY");
        p.list(f.agg_order(), Sep::Comma, Role::Sort);
        p.p(Punct::Close);
    }
    let nulls = match null_treatment(f) {
        0 => None,
        1 => Some("IGNORE NULLS"),
        2 => Some("RESPECT NULLS"),
        _ => return Err(invalid(Some(tag), "a null treatment gram.y does not set")),
    };
    filter_and_over(p, f.agg_filter(), nulls, f.over())
}

/// `func_application` alone, as CALL takes it (gram.y L1150-L1157): a
/// call by its name, without the `WITHIN GROUP`, `FILTER`, `OVER` and,
/// in PostgreSQL 19, null treatment that `func_expr` adds
/// (L15747-L15795).
pub(crate) fn func_application<'a>(p: &mut Printer<'a>, f: View<'a, FuncCall>) -> R {
    let tag = NodeTag::FuncCall;
    if f.funcformat() != CoercionForm::CoerceExplicitCall
        || f.agg_within_group()
        || f.agg_filter().is_some()
        || f.over().is_some()
        || null_treatment(f) != 0
    {
        return Err(invalid(
            Some(tag),
            "WITHIN GROUP, FILTER, OVER, a null treatment or SQL's syntax, which func_application does not give",
        ));
    }
    check_call(f)?;
    func_name(p, f.funcname(), tag)?;
    arguments(p, f);
    Ok(())
}

/// Refuses what `func_application` and `func_expr` never build
/// (gram.y L15658-L15795).
fn check_call(f: View<'_, FuncCall>) -> R {
    let tag = NodeTag::FuncCall;
    let args = f.args();
    let order = f.agg_order();
    if f.agg_star()
        && (!args.is_empty()
            || f.agg_distinct()
            || f.func_variadic()
            || (!order.is_empty() && !f.agg_within_group()))
    {
        return Err(invalid(
            Some(tag),
            "f(*) with arguments, DISTINCT, VARIADIC or ORDER BY",
        ));
    }
    if (f.agg_distinct() || f.func_variadic() || (!order.is_empty() && !f.agg_within_group()))
        && args.is_empty()
    {
        return Err(invalid(
            Some(tag),
            "DISTINCT, VARIADIC or ORDER BY without arguments",
        ));
    }
    if f.agg_within_group() && (order.is_empty() || f.agg_distinct() || f.func_variadic()) {
        return Err(invalid(
            Some(tag),
            "WITHIN GROUP without ORDER BY, or with DISTINCT or VARIADIC",
        ));
    }
    if f.agg_distinct() && f.func_variadic() {
        return Err(invalid(Some(tag), "DISTINCT and VARIADIC together"));
    }
    Ok(())
}

/// The parentheses of `func_application` (gram.y L15658-L15735) and
/// what they hold: `*`, or the arguments, after `DISTINCT` and with
/// `VARIADIC` before the last, then `ORDER BY` unless the order is
/// WITHIN GROUP's.
fn arguments<'a>(p: &mut Printer<'a>, f: View<'a, FuncCall>) {
    let args = f.args();
    let order = f.agg_order();
    p.p(Punct::Call);
    if f.agg_star() {
        p.p(Punct::Star);
    } else {
        if f.agg_distinct() {
            p.kw("DISTINCT");
        }
        let n = args.len();
        if f.func_variadic() {
            p.list_range(args, 0, n - 1, Sep::Comma, Role::Arg);
            if n > 1 {
                p.p(Punct::Comma);
            }
            p.kw("VARIADIC");
            p.list_range(args, n - 1, n, Sep::Comma, Role::Arg);
        } else {
            p.list(args, Sep::Comma, Role::Arg);
        }
        if !f.agg_within_group() && !order.is_empty() {
            p.kw("ORDER BY");
            p.list(order, Sep::Comma, Role::Sort);
        }
    }
    p.p(Punct::Close);
}

/// The end of `func_expr` (gram.y L15747-L15795): `filter_clause`
/// (L16367-L16370), the words of `null_treatment`, which PostgreSQL 18 and
/// the JSON aggregates do not have, and `over_clause`.
pub(crate) fn filter_and_over<'a>(
    p: &mut Printer<'a>,
    filter: Option<NodeRef<'a>>,
    nulls: Option<&'static str>,
    window: Option<View<'a, WindowDef>>,
) -> R {
    if let Some(filter) = filter {
        p.kw("FILTER");
        p.p(Punct::Open);
        p.kw("WHERE");
        p.node(filter, Role::Expr(Ex::TOP));
        p.p(Punct::Close);
    }
    if let Some(nulls) = nulls {
        p.kw(nulls);
    }
    window.map_or(Ok(()), |w| over(p, w))
}

/// `over_clause` (gram.y L16397-L16415).
fn over<'a>(p: &mut Printer<'a>, w: View<'a, WindowDef>) -> R {
    p.kw("OVER");
    match w.name() {
        Some(name) => {
            // `OVER ColId`: nothing else is set.
            if w.refname().is_some()
                || !w.partition_clause().is_empty()
                || !w.order_clause().is_empty()
                || w.frame_options() != frame::DEFAULTS
                || w.start_offset().is_some()
                || w.end_offset().is_some()
            {
                return Err(invalid(
                    Some(NodeTag::WindowDef),
                    "OVER name with a specification",
                ));
            }
            p.name(name, Class::ColId)
        }
        None => window_spec(p, w),
    }
}

/// `window_specification` (gram.y L16417-L16433), with the frame clause
/// read back from its options (gram.y L16457-L16610).
pub(crate) fn window_spec<'a>(p: &mut Printer<'a>, w: View<'a, WindowDef>) -> R {
    let tag = NodeTag::WindowDef;
    p.p(Punct::Open);
    if let Some(r) = w.refname() {
        p.name(r, Class::WindowRef)?;
    }
    if !w.partition_clause().is_empty() {
        p.kw("PARTITION BY");
        p.list(w.partition_clause(), Sep::Comma, Role::Expr(Ex::TOP));
    }
    if !w.order_clause().is_empty() {
        p.kw("ORDER BY");
        p.list(w.order_clause(), Sep::Comma, Role::Sort);
    }
    let o = w.frame_options();
    if o & !frame::ALL != 0 {
        return Err(invalid(Some(tag), "frame options gram.y does not set"));
    }
    if o & frame::NONDEFAULT == 0 {
        if o != frame::DEFAULTS || w.start_offset().is_some() || w.end_offset().is_some() {
            return Err(invalid(Some(tag), "a default frame with options"));
        }
    } else {
        // `frame_extent` raises an error for these (gram.y L16493-L16549).
        // A bound alone has the current row as its end.
        if matches!(
            (o & frame::START, (o & frame::END) >> 1),
            (frame::START_UNBOUNDED_FOLLOWING, _)
                | (_, frame::START_UNBOUNDED_PRECEDING)
                | (
                    frame::START_CURRENT_ROW | frame::START_OFFSET_FOLLOWING,
                    frame::START_OFFSET_PRECEDING
                )
                | (frame::START_OFFSET_FOLLOWING, frame::START_CURRENT_ROW)
        ) {
            return Err(invalid(Some(tag), "frame bounds that gram.y refuses"));
        }
        p.kw(match o & (frame::RANGE | frame::ROWS | frame::GROUPS) {
            frame::RANGE => "RANGE",
            frame::ROWS => "ROWS",
            frame::GROUPS => "GROUPS",
            _ => {
                return Err(invalid(
                    Some(tag),
                    "a frame that is not one of RANGE, ROWS and GROUPS",
                ));
            }
        });
        if o & frame::BETWEEN != 0 {
            p.kw("BETWEEN");
            frame_bound(p, o & frame::START, w.start_offset())?;
            p.kw("AND");
            frame_bound(p, (o & frame::END) >> 1, w.end_offset())?;
        } else {
            // A lone bound starts the frame, which ends at the current row.
            if o & frame::END != frame::END_CURRENT_ROW || w.end_offset().is_some() {
                return Err(invalid(
                    Some(tag),
                    "a frame without BETWEEN that does not end at the current row",
                ));
            }
            frame_bound(p, o & frame::START, w.start_offset())?;
        }
        match o & (frame::EXCLUDE_CURRENT_ROW | frame::EXCLUDE_GROUP | frame::EXCLUDE_TIES) {
            0 => {}
            frame::EXCLUDE_CURRENT_ROW => p.kw("EXCLUDE CURRENT ROW"),
            frame::EXCLUDE_GROUP => p.kw("EXCLUDE GROUP"),
            frame::EXCLUDE_TIES => p.kw("EXCLUDE TIES"),
            _ => return Err(invalid(Some(tag), "more than one frame exclusion")),
        }
    }
    p.p(Punct::Close);
    Ok(())
}

/// One bound of a frame, from its start bits (an end's shifted down).
fn frame_bound<'a>(p: &mut Printer<'a>, bits: i32, offset: Option<NodeRef<'a>>) -> R {
    let tag = NodeTag::WindowDef;
    let needs_offset = matches!(
        bits,
        frame::START_OFFSET_PRECEDING | frame::START_OFFSET_FOLLOWING
    );
    if needs_offset != offset.is_some() {
        return Err(invalid(
            Some(tag),
            "a frame offset where its bound has none, or none where it has",
        ));
    }
    match bits {
        frame::START_UNBOUNDED_PRECEDING => p.kw("UNBOUNDED PRECEDING"),
        frame::START_UNBOUNDED_FOLLOWING => p.kw("UNBOUNDED FOLLOWING"),
        frame::START_CURRENT_ROW => p.kw("CURRENT ROW"),
        frame::START_OFFSET_PRECEDING | frame::START_OFFSET_FOLLOWING => {
            if let Some(offset) = offset {
                // `a_expr PRECEDING`: the bare name `unbounded` would be
                // `UNBOUNDED PRECEDING`, which gram.y prefers (gram.y
                // L856-L863), so that column goes in parentheses.
                let unbounded = match offset {
                    NodeRef::ColumnRef(c) => {
                        c.fields().len() == 1
                            && matches!(c.fields().first(), Some(Some(NodeRef::String(s))) if s.sval() == "unbounded")
                    }
                    _ => false,
                };
                if unbounded {
                    p.p(Punct::Open);
                    p.node(offset, Role::Expr(Ex::TOP));
                    p.p(Punct::Close);
                } else {
                    p.node(offset, Role::Expr(Ex::TOP));
                }
            }
            p.kw(if bits == frame::START_OFFSET_PRECEDING {
                "PRECEDING"
            } else {
                "FOLLOWING"
            });
        }
        _ => return Err(invalid(Some(tag), "a frame bound that is not one bound")),
    }
    Ok(())
}

/// Calls gram.y builds for SQL's own syntax (`COERCE_SQL_SYNTAX`), each
/// printed in that syntax.
fn sql_syntax<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, f: View<'a, FuncCall>, ex: Ex) -> R {
    let tag = NodeTag::FuncCall;
    let bad = || invalid(Some(tag), "a call in SQL syntax that gram.y does not build");
    if !plain_call(f) {
        return Err(bad());
    }
    let name = system_name(f.funcname()).ok_or_else(bad)?;
    let args = f.args();
    let arg = |i: usize| args.get(i).flatten().ok_or_else(bad);
    let n = args.len();
    let top = Role::Expr(Ex::TOP);
    match (name, n) {
        // COLLATION FOR (x) (gram.y L15813-L15819).
        ("pg_collation_for", 1) => {
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            p.kw("COLLATION FOR");
            p.p(Punct::Open);
            p.node(arg(0)?, top);
            p.p(Punct::Close);
        }
        ("system_user", 0) => {
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            p.kw("SYSTEM_USER");
        }
        // EXTRACT(field FROM x), the field as a string (`extract_list`
        // and `extract_arg`, gram.y L16768-L16787).
        ("extract", 2) => {
            let NodeRef::AConst(field) = arg(0)? else {
                return Err(bad());
            };
            let Some(Val::Sval(field)) = field.val() else {
                return Err(bad());
            };
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            p.kw("EXTRACT");
            p.p(Punct::Call);
            p.string(field);
            p.kw("FROM");
            p.node(arg(1)?, top);
            p.p(Punct::Close);
        }
        ("normalize", 1 | 2) => {
            let form = if n == 2 {
                Some(normal_form(arg(1)?).ok_or_else(bad)?)
            } else {
                None
            };
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            p.kw("NORMALIZE");
            p.p(Punct::Call);
            p.node(arg(0)?, top);
            if let Some(form) = form {
                p.p(Punct::Comma);
                p.kw(form);
            }
            p.p(Punct::Close);
        }
        ("is_normalized", 1 | 2) => {
            let form = if n == 2 {
                Some(normal_form(arg(1)?).ok_or_else(bad)?)
            } else {
                None
            };
            if wrap(p, node, ex, Form::postfix(IS, Cat::A))? {
                return Ok(());
            }
            p.node(arg(0)?, Role::Expr(ex.at(ex.left, IS)));
            p.kw(if ex.not { "IS NOT" } else { "IS" });
            if let Some(form) = form {
                p.kw(form);
            }
            p.kw("NORMALIZED");
        }
        // OVERLAY(a PLACING b FROM c [FOR d]) (`overlay_list`).
        ("overlay", 3 | 4) => {
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            p.kw("OVERLAY");
            p.p(Punct::Call);
            p.node(arg(0)?, top);
            p.kw("PLACING");
            p.node(arg(1)?, top);
            p.kw("FROM");
            p.node(arg(2)?, top);
            if n == 4 {
                p.kw("FOR");
                p.node(arg(3)?, top);
            }
            p.p(Punct::Close);
        }
        // POSITION(b IN a) is position(a, b) (`position_list`, gram.y
        // L16811-L16813), both `b_expr`s.
        ("position", 2) => {
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            p.kw("POSITION");
            p.p(Punct::Call);
            p.node(arg(1)?, Role::Expr(Ex::B));
            p.kw("IN");
            p.node(arg(0)?, Role::Expr(Ex::B));
            p.p(Punct::Close);
        }
        // SUBSTRING(a FROM b [FOR c]) and SUBSTRING(a FOR c)
        // (`substr_list`).
        ("substring", 2 | 3) => {
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            p.kw("SUBSTRING");
            p.p(Punct::Call);
            p.node(arg(0)?, top);
            if let Some(length) = length_alone(args) {
                p.kw("FOR");
                p.node(length, top);
            } else {
                p.kw("FROM");
                p.node(arg(1)?, top);
                if n == 3 {
                    p.kw("FOR");
                    p.node(arg(2)?, top);
                }
            }
            p.p(Punct::Close);
        }
        // TRIM(c FROM a, b) is btrim(a, b, c), and TRIM(a) is btrim(a)
        // (gram.y L15979-L16009, `trim_list` L16876-L16879). BOTH builds
        // the same call with more of Bison's stack, so btrim's goes
        // without it.
        ("btrim" | "ltrim" | "rtrim", 1..) => {
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            p.kw("TRIM");
            p.p(Punct::Call);
            match name {
                "ltrim" => p.kw("LEADING"),
                "rtrim" => p.kw("TRAILING"),
                _ => {}
            }
            if n == 1 {
                p.node(arg(0)?, top);
            } else {
                p.node(arg(n - 1)?, top);
                p.kw("FROM");
                p.list_range(args, 0, n - 1, Sep::Comma, top);
            }
            p.p(Punct::Close);
        }
        // XMLEXISTS(a PASSING b), both `c_expr`s.
        ("xmlexists", 2) => {
            if wrap(p, node, ex, Form::FUNC)? {
                return Ok(());
            }
            p.kw("XMLEXISTS");
            p.p(Punct::Call);
            p.node(arg(0)?, Role::Expr(Ex::C));
            p.kw("PASSING");
            p.node(arg(1)?, Role::Expr(Ex::C));
            p.p(Punct::Close);
        }
        // x AT TIME ZONE z is timezone(z, x); x AT LOCAL is timezone(x)
        // (gram.y L14957-L14970).
        ("timezone", 2) => {
            if wrap(p, node, ex, Form::binary(AT, Cat::A))? {
                return Ok(());
            }
            p.node(arg(1)?, Role::Expr(ex.at(ex.left, AT)));
            p.kw("AT TIME ZONE");
            p.node(arg(0)?, Role::Expr(ex.at(AT, ex.right)));
        }
        ("timezone", 1) => {
            if wrap(p, node, ex, Form::postfix(AT, Cat::A))? {
                return Ok(());
            }
            p.node(arg(0)?, Role::Expr(ex.at(ex.left, AT)));
            p.kw("AT LOCAL");
        }
        // (a, b) OVERLAPS (c, d) (gram.y L15162-L15178).
        ("overlaps", 4) => {
            if wrap(p, node, ex, Form::CLOSED)? {
                return Ok(());
            }
            p.p(Punct::Open);
            p.node(arg(0)?, top);
            p.p(Punct::Comma);
            p.node(arg(1)?, top);
            p.p(Punct::Close);
            p.kw("OVERLAPS");
            p.p(Punct::Open);
            p.node(arg(2)?, top);
            p.p(Punct::Comma);
            p.node(arg(3)?, top);
            p.p(Punct::Close);
        }
        _ => return Err(bad()),
    }
    Ok(())
}

/// The length of `SUBSTRING(a FOR length)`, if `args` are what gram.y
/// builds for it (L16853-L16869): the start 1, and a cast of the length to
/// `SystemTypeName("int4")`, which take more of Bison's stack written out.
fn length_alone<'a>(args: ListRef<'a>) -> Option<NodeRef<'a>> {
    let (Some(NodeRef::AConst(start)), Some(NodeRef::TypeCast(length))) =
        (args.get(1).flatten(), args.get(2).flatten())
    else {
        return None;
    };
    let t = length.type_name()?;
    if start.val() != Some(Val::Ival(1))
        || system_name(t.names()) != Some("int4")
        || t.type_oid() != 0
        || t.setof()
        || t.pct_type()
        || !t.typmods().is_empty()
        || t.typemod() != -1
        || !t.array_bounds().is_empty()
    {
        return None;
    }
    length.arg()
}

/// `unicode_normal_form` (gram.y L16789-L16794), as the string constant
/// gram.y makes of it.
fn normal_form(node: NodeRef<'_>) -> Option<&'static str> {
    let NodeRef::AConst(c) = node else {
        return None;
    };
    match c.val() {
        Some(Val::Sval("NFC")) => Some("NFC"),
        Some(Val::Sval("NFD")) => Some("NFD"),
        Some(Val::Sval("NFKC")) => Some("NFKC"),
        Some(Val::Sval("NFKD")) => Some("NFKD"),
        _ => None,
    }
}

fn xml_expr<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, x: View<'a, pg_ast::XmlExpr>, ex: Ex) -> R {
    use XmlExprOp as Op;
    let tag = NodeTag::XmlExpr;
    let bad = || invalid(Some(tag), "an XML expression gram.y does not build");
    let args = x.args();
    // `makeXmlExpr` (gram.y L19254-L19275) takes the name and the lists,
    // and XMLPARSE's action adds the option (L16080).
    if x.r#type() != 0
        || x.typmod() != 0
        || x.indent()
        || !x.arg_names().is_empty()
        || x.name().is_some() && !matches!(x.op(), Op::IsXmlelement | Op::IsXmlpi)
        || !x.named_args().is_empty() && !matches!(x.op(), Op::IsXmlelement | Op::IsXmlforest)
        || !args.is_empty() && x.op() == Op::IsXmlforest
        || x.xmloption() != XmlOptionType::XmloptionDocument && x.op() != Op::IsXmlparse
    {
        return Err(never_set(tag));
    }
    let top = Role::Expr(Ex::TOP);
    if x.op() == XmlExprOp::IsDocument {
        let (1, Some(Some(arg))) = (args.len(), args.get(0)) else {
            return Err(bad());
        };
        if wrap(p, node, ex, Form::postfix(IS, Cat::B))? {
            return Ok(());
        }
        p.node(arg, Role::Expr(ex.at(ex.left, IS)));
        p.kw(if ex.not { "IS NOT" } else { "IS" });
        p.kw("DOCUMENT");
        return Ok(());
    }
    if wrap(p, node, ex, Form::FUNC)? {
        return Ok(());
    }
    match x.op() {
        XmlExprOp::IsXmlconcat => {
            p.kw("XMLCONCAT");
            call_args(p, args, tag)?;
        }
        XmlExprOp::IsXmlelement => {
            p.kw("XMLELEMENT");
            p.p(Punct::Call);
            p.kw("NAME");
            p.req_name(x.name(), tag, Class::ColLabel)?;
            if !x.named_args().is_empty() {
                p.p(Punct::Comma);
                p.kw("XMLATTRIBUTES");
                p.p(Punct::Call);
                p.list(x.named_args(), Sep::Comma, Role::XmlAttr);
                p.p(Punct::Close);
            }
            if !args.is_empty() {
                p.p(Punct::Comma);
                p.list(args, Sep::Comma, top);
            }
            p.p(Punct::Close);
        }
        XmlExprOp::IsXmlforest => {
            if x.named_args().is_empty() {
                return Err(bad());
            }
            p.kw("XMLFOREST");
            p.p(Punct::Call);
            p.list(x.named_args(), Sep::Comma, Role::XmlAttr);
            p.p(Punct::Close);
        }
        XmlExprOp::IsXmlparse => {
            // args: the text, and `PRESERVE WHITESPACE` as a boolean
            // constant (gram.y L16073-L16082).
            let (2, Some(Some(text)), Some(Some(NodeRef::AConst(ws)))) =
                (args.len(), args.get(0), args.get(1))
            else {
                return Err(bad());
            };
            let Some(Val::Boolval(preserve)) = ws.val() else {
                return Err(bad());
            };
            p.kw("XMLPARSE");
            p.p(Punct::Call);
            p.kw(document_or_content(x.xmloption()));
            p.node(text, top);
            if preserve {
                p.kw("PRESERVE WHITESPACE");
            }
            p.p(Punct::Close);
        }
        XmlExprOp::IsXmlpi => {
            p.kw("XMLPI");
            p.p(Punct::Call);
            p.kw("NAME");
            p.req_name(x.name(), tag, Class::ColLabel)?;
            match (args.len(), args.get(0)) {
                (0, _) => {}
                (1, Some(Some(a))) => {
                    p.p(Punct::Comma);
                    p.node(a, top);
                }
                _ => return Err(bad()),
            }
            p.p(Punct::Close);
        }
        XmlExprOp::IsXmlroot => {
            // args: the XML, the version (a NULL constant for NO VALUE),
            // and the standalone option as an integer constant (gram.y
            // L16091-L16095, L16278-L16292).
            let (3, Some(Some(xml)), Some(Some(version)), Some(Some(NodeRef::AConst(sa)))) =
                (args.len(), args.get(0), args.get(1), args.get(2))
            else {
                return Err(bad());
            };
            let Some(Val::Ival(standalone)) = sa.val() else {
                return Err(bad());
            };
            p.kw("XMLROOT");
            p.p(Punct::Call);
            p.node(xml, top);
            p.p(Punct::Comma);
            p.kw("VERSION");
            match version {
                NodeRef::AConst(v) if v.val().is_none() => p.kw("NO VALUE"),
                _ => p.node(version, top),
            }
            // `opt_xml_root_standalone` (gram.y L16284-L16292), whose
            // values are `XmlStandaloneType`'s (xml.h L25-L31 at the pin,
            // not vendored).
            let standalone = match standalone {
                0 => Some("STANDALONE YES"),
                1 => Some("STANDALONE NO"),
                2 => Some("STANDALONE NO VALUE"),
                3 => None,
                _ => return Err(bad()),
            };
            if let Some(kw) = standalone {
                p.p(Punct::Comma);
                p.kw(kw);
            }
            p.p(Punct::Close);
        }
        _ => return Err(bad()),
    }
    Ok(())
}

/// A function's argument (`func_arg_expr`, gram.y L16715-L16739):
/// `name => value`, or an expression.
pub(crate) fn func_arg<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    match node {
        NodeRef::NamedArgExpr(a) => {
            if a.argnumber() != -1 {
                return Err(invalid(
                    Some(NodeTag::NamedArgExpr),
                    "an argument number gram.y does not set",
                ));
            }
            p.req_name(a.name(), NodeTag::NamedArgExpr, Class::TypeFunc)?;
            p.op("=>");
            p.req(a.arg(), NodeTag::NamedArgExpr, Role::Expr(Ex::TOP))
        }
        _ => expr(p, node, Ex::TOP),
    }
}

/// gram.y's `check_indirection` (L18932-L18946), which takes `.*` only at
/// the end.
pub(crate) fn check_indirection(indirection: ListRef<'_>, tag: NodeTag) -> R {
    let last = indirection.len().saturating_sub(1);
    if indirection
        .iter()
        .take(last)
        .any(|n| matches!(n, Some(NodeRef::AStar(_))))
    {
        return Err(invalid(Some(tag), "a * before the end of an indirection"));
    }
    Ok(())
}

/// An element of an indirection (`indirection_el`, gram.y L16938-L16965).
pub(crate) fn indirection_el<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    match node {
        NodeRef::String(s) => {
            p.p(Punct::Dot);
            p.name(s.sval(), Class::ColLabel)
        }
        NodeRef::AStar(_) => {
            p.p(Punct::Dot);
            p.p(Punct::Star);
            Ok(())
        }
        NodeRef::AIndices(i) => {
            p.p(Punct::LBracket);
            if i.is_slice() {
                if let Some(l) = i.lidx() {
                    p.node(l, Role::Expr(Ex::TOP));
                }
                p.p(Punct::Colon);
                if let Some(u) = i.uidx() {
                    p.node(u, Role::Expr(Ex::TOP));
                }
            } else {
                if i.lidx().is_some() {
                    return Err(invalid(
                        Some(NodeTag::AIndices),
                        "a lower bound without a slice",
                    ));
                }
                p.req(i.uidx(), NodeTag::AIndices, Role::Expr(Ex::TOP))?;
            }
            p.p(Punct::RBracket);
            Ok(())
        }
        _ => Err(invalid(
            Some(node.tag()),
            "an indirection element that is no name, * or subscript",
        )),
    }
}

/// A `CaseWhen`: `WHEN expr THEN result`.
pub(crate) fn case_when<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let NodeRef::CaseWhen(w) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a CASE arm that is not a CaseWhen",
        ));
    };
    p.kw("WHEN");
    p.req(w.expr(), NodeTag::CaseWhen, Role::Expr(Ex::TOP))?;
    p.kw("THEN");
    p.req(w.result(), NodeTag::CaseWhen, Role::Expr(Ex::TOP))
}

/// An attribute of `XMLATTRIBUTES` or `XMLFOREST`: a `ResTarget`, `value
/// [AS name]` (`xml_attribute_el`, gram.y L16301-L16317).
pub(crate) fn xml_attr<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let NodeRef::ResTarget(t) = node else {
        return Err(invalid(
            Some(node.tag()),
            "an XML attribute that is not a ResTarget",
        ));
    };
    if !t.indirection().is_empty() {
        return Err(invalid(
            Some(NodeTag::ResTarget),
            "an XML attribute with an indirection",
        ));
    }
    p.req(t.val(), NodeTag::ResTarget, Role::Expr(Ex::TOP))?;
    if let Some(name) = t.name() {
        p.kw("AS");
        p.name(name, Class::ColLabel)?;
    }
    Ok(())
}

/// A type name, in its generic spelling: `[SETOF] name[.name...]
/// [(typmods)] [[n]...]`, or `name.name%TYPE` (`Typename`, `GenericType`
/// and `func_type`, gram.y L14459-L14493, L14550-L14563, L8595-L8609).
/// Every special spelling (`int`, `varchar(10)`, `timestamp with time
/// zone`, `interval day`) builds a `pg_catalog.` name with integer typmods,
/// which the generic spelling gives back.
pub(crate) fn type_name<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let NodeRef::TypeName(t) = node else {
        return Err(invalid(Some(node.tag()), "a type that is not a TypeName"));
    };
    type_name_view(p, t)
}

pub(crate) fn type_name_view<'a>(p: &mut Printer<'a>, t: View<'a, TypeName>) -> R {
    let tag = NodeTag::TypeName;
    if t.type_oid() != 0 || t.typemod() != -1 {
        return Err(invalid(
            Some(tag),
            "a type OID or typmod, which gram.y never sets",
        ));
    }
    if t.setof() {
        p.kw("SETOF");
    }
    let names = t.names();
    if names.is_empty() {
        return Err(invalid(Some(tag), "a type without a name"));
    }
    // Where a definition's value stands (`def_arg` and `operator_def_arg`,
    // gram.y L6540-L6546 and L10365-L10371), `OPERATOR (` starts an
    // operator, since `(` outranks the reduction to a name (L884, L893).
    // The other places that take a type get the quotes without need. No
    // other keyword needs them: `CUBE (` and `ROLLUP (` are grouping sets
    // in GROUP BY only.
    let class = if named(names, "operator") && !t.typmods().is_empty() {
        Class::Ident
    } else {
        Class::TypeFunc
    };
    p.dotted(names, class, tag)?;
    if t.pct_type() {
        // `type_function_name attrs '%' TYPE_P`: qualified, and nothing
        // else.
        if names.len() < 2 || !t.typmods().is_empty() || !t.array_bounds().is_empty() {
            return Err(invalid(
                Some(tag),
                "%TYPE of an unqualified name, or with typmods or bounds",
            ));
        }
        p.p(Punct::Percent);
        p.kw("TYPE");
        return Ok(());
    }
    if !t.typmods().is_empty() {
        p.p(Punct::Call);
        p.list(t.typmods(), Sep::Comma, Role::Expr(Ex::TOP));
        p.p(Punct::Close);
    }
    for b in t.array_bounds().iter() {
        let Some(NodeRef::Integer(i)) = b else {
            return Err(invalid(Some(tag), "an array bound that is not an Integer"));
        };
        p.p(Punct::LBracket);
        match i.ival() {
            -1 => {}
            n if n >= 0 => p.int(i64::from(n)),
            _ => return Err(invalid(Some(tag), "a negative array bound")),
        }
        p.p(Punct::RBracket);
    }
    Ok(())
}

/// A constant as `AexprConst` writes it (gram.y L17354-L17450): a constant,
/// or a cast of a string constant written `type 'text'`. CYCLE's mark
/// values take nothing else.
pub(crate) fn aexpr_const<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = node.tag();
    let bad = || {
        invalid(
            Some(tag),
            "a value that is not a constant where gram.y takes one",
        )
    };
    match node {
        NodeRef::AConst(c) => {
            if matches!(c.val(), Some(Val::Ival(i)) if i < 0)
                || matches!(c.val(), Some(Val::Fval(f)) if f.starts_with('-'))
            {
                return Err(bad());
            }
            a_const(p, node, c, Ex::C)
        }
        NodeRef::TypeCast(c) => {
            let (Some(NodeRef::AConst(s)), Some(t)) = (c.arg(), c.type_name()) else {
                return Err(bad());
            };
            let Some(Val::Sval(text)) = s.val() else {
                return Err(bad());
            };
            // `func_name Sconst` and `func_name '(' func_arg_list ')'
            // Sconst`: the first name is a ColId when qualified and a
            // type_function_name when not; an unreserved keyword is both.
            if t.type_oid() != 0
                || t.typemod() != -1
                || t.setof()
                || t.pct_type()
                || !t.array_bounds().is_empty()
            {
                return Err(bad());
            }
            let names = t.names();
            if names.len() == 1 {
                let Some(Some(NodeRef::String(s))) = names.first() else {
                    return Err(bad());
                };
                p.name(s.sval(), Class::FuncName)?;
            } else {
                p.dotted(names, Class::ColId, NodeTag::TypeName)?;
            }
            if !t.typmods().is_empty() {
                p.p(Punct::Call);
                p.list(t.typmods(), Sep::Comma, Role::Expr(Ex::TOP));
                p.p(Punct::Close);
            }
            p.string(text);
            Ok(())
        }
        _ => Err(bad()),
    }
}
