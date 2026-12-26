//! SQL/JSON: the predicate `IS JSON` (gram.y L15394-L15418), the
//! constructors and functions of `func_expr_common_subexpr`
//! (L16107-L16207, L16216-L16271), the aggregates (`json_aggregate_func`,
//! L17193-L17229) and JSON_TABLE in FROM (`json_table`, L14303-L14447),
//! with the clauses they share (L16987-L17234).
//!
//! Each prints in one spelling: a pair as `key : value`, never `key VALUE
//! value`; `IS JSON` for `IS JSON VALUE`; `WITH UNIQUE KEYS` with its
//! noise word; `WITH WRAPPER` for `WITH UNCONDITIONAL [ARRAY] WRAPPER`, and
//! neither wrapper nor quotes with `ARRAY` or `ON SCALAR STRING`; `EMPTY
//! ARRAY` for `EMPTY`; `NESTED PATH` with its noise word; the default of
//! an optional clause not at all, so that `JSON_ARRAY` prints `NULL ON
//! NULL` and `JSON_OBJECT` `ABSENT ON NULL`, each the one that is not its
//! default.

use pg_ast::view::{ListRef, NodeRef, View, a_const};
use pg_ast::{
    JsonAggConstructor, JsonArrayAgg, JsonArrayConstructor, JsonArrayQueryConstructor,
    JsonBehavior, JsonBehaviorType, JsonEncoding, JsonExprOp, JsonFormat, JsonFormatType,
    JsonFuncExpr, JsonIsPredicate, JsonObjectAgg, JsonObjectConstructor, JsonOutput, JsonParseExpr,
    JsonQuotes, JsonScalarExpr, JsonSerializeExpr, JsonTable, JsonTableColumnType,
    JsonTablePathSpec, JsonValueType, JsonWrapper, NodeTag,
};

use crate::DeparseError;
use crate::expr::{over, parens, wrap};
use crate::machine::{Printer, R, Role, Sel, Sep, invalid};
use crate::out::{Class, Punct};
use crate::prec::{Cat, Ex, Form, IS, WITH};
use crate::select::alias;

/// Prints the expressions that [`crate::expr::expr`] leaves.
pub(crate) fn expr<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, ex: Ex) -> R {
    match node {
        NodeRef::JsonIsPredicate(j) => is_json(p, node, j, ex),
        NodeRef::JsonObjectConstructor(c) => object(p, node, c, ex),
        NodeRef::JsonArrayConstructor(c) => array(p, node, c, ex),
        NodeRef::JsonArrayQueryConstructor(c) => array_query(p, node, c, ex),
        NodeRef::JsonParseExpr(j) => parse(p, node, j, ex),
        NodeRef::JsonScalarExpr(s) => scalar(p, node, s, ex),
        NodeRef::JsonSerializeExpr(s) => serialize(p, node, s, ex),
        NodeRef::JsonObjectAgg(a) => object_agg(p, node, a, ex),
        NodeRef::JsonArrayAgg(a) => array_agg(p, node, a, ex),
        NodeRef::JsonFuncExpr(f) => func(p, node, f, ex),
        _ => Err(invalid(
            Some(node.tag()),
            "a node that is not an expression where gram.y puts one",
        )),
    }
}

/// How to print a query that a `WITH` follows: CREATE VIEW's `WITH CHECK
/// OPTION` or CREATE TABLE AS's `WITH NO DATA` (gram.y L11354-L11359,
/// L4853-L4857). An `IS JSON` without its uniqueness clause that ended the
/// query's text would take the `WITH` as the start of that clause
/// ([`WITH`]), so a query that holds one goes in parentheses, which
/// `select_with_parens` drops (L12827-L12830). To know whether the
/// predicate ends the text would take the SELECT printer's order of
/// clauses, and the parentheses are harmless wherever it stands.
pub(crate) fn query_before_with(query: NodeRef<'_>) -> Sel {
    let open = query
        .descendants()
        .any(|n| matches!(n, NodeRef::JsonIsPredicate(j) if !j.unique_keys()));
    if open { Sel::Parens } else { Sel::Plain }
}

/// `a_expr IS [NOT] json_predicate_type_constraint
/// json_key_uniqueness_constraint_opt` (gram.y L15394-L15400,
/// L15411-L15418; L17134-L17153). IS NOT is a NOT over the predicate
/// (`makeNotExpr`), which `ex.not` says.
fn is_json<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, j: View<'a, JsonIsPredicate>, ex: Ex) -> R {
    let tag = NodeTag::JsonIsPredicate;
    // The action gives every predicate the empty format (L15397).
    match j.format() {
        None => return Err(invalid(Some(tag), "no format, where gram.y puts one")),
        Some(f) if !is_default(f) => {
            return Err(invalid(Some(tag), "a format, which gram.y never sets"));
        }
        Some(_) => {}
    }
    // Analysis sets the expression's type in PostgreSQL 19.
    #[cfg(not(feature = "pg18"))]
    if j.expr_base_type() != 0 {
        return Err(invalid(Some(tag), "a base type, which analysis sets"));
    }
    if !j.unique_keys() && ex.right == WITH {
        return parens(p, node, ex);
    }
    if wrap(p, node, ex, Form::postfix(IS, Cat::A))? {
        return Ok(());
    }
    p.req(j.expr(), tag, Role::Expr(ex.at(ex.left, IS)))?;
    p.kw(if ex.not { "IS NOT" } else { "IS" });
    p.kw(match j.item_type() {
        JsonValueType::JsTypeAny => "JSON",
        JsonValueType::JsTypeObject => "JSON OBJECT",
        JsonValueType::JsTypeArray => "JSON ARRAY",
        JsonValueType::JsTypeScalar => "JSON SCALAR",
    });
    if j.unique_keys() {
        p.kw("WITH UNIQUE KEYS");
    }
    Ok(())
}

/// `JSON_OBJECT(pairs [ABSENT ON NULL] [WITH UNIQUE KEYS] [RETURNING
/// ...])`, or with RETURNING alone (gram.y L16113-L16137;
/// `json_object_constructor_null_clause_opt`, L17176-L17180, where NULL ON
/// NULL is the default). The legacy form with a function's arguments is a
/// call of `json_object` (L16107-L16112), which prints as one.
fn object<'a>(
    p: &mut Printer<'a>,
    node: NodeRef<'a>,
    c: View<'a, JsonObjectConstructor>,
    ex: Ex,
) -> R {
    let tag = NodeTag::JsonObjectConstructor;
    let pairs = c.exprs();
    if pairs.is_empty() && (c.absent_on_null() || c.unique()) {
        return Err(invalid(
            Some(tag),
            "JSON_OBJECT without pairs, with ABSENT ON NULL or WITH UNIQUE KEYS",
        ));
    }
    if wrap(p, node, ex, Form::FUNC)? {
        return Ok(());
    }
    p.kw("JSON_OBJECT");
    p.p(Punct::Call);
    if !pairs.is_empty() {
        // `WITH UNIQUE KEYS` right after the last value would be an `IS
        // JSON`'s that ends it.
        let last = if c.unique() && !c.absent_on_null() {
            Ex::TOP.at(0, WITH)
        } else {
            Ex::TOP
        };
        list_last(
            p,
            pairs,
            Role::JsonKeyValue(Ex::TOP),
            Role::JsonKeyValue(last),
            tag,
        )?;
        uniqueness(p, c.absent_on_null(), c.unique());
    }
    returning(p, c.output())?;
    p.p(Punct::Close);
    Ok(())
}

/// `JSON_ARRAY(values [NULL ON NULL] [RETURNING ...])`, or with RETURNING
/// alone (gram.y L16138-L16151, L16168-L16179;
/// `json_array_constructor_null_clause_opt`, L17182-L17186, where ABSENT
/// ON NULL is the default and the form without values sets it).
fn array<'a>(
    p: &mut Printer<'a>,
    node: NodeRef<'a>,
    c: View<'a, JsonArrayConstructor>,
    ex: Ex,
) -> R {
    let tag = NodeTag::JsonArrayConstructor;
    if c.exprs().is_empty() && !c.absent_on_null() {
        return Err(invalid(
            Some(tag),
            "JSON_ARRAY without values, with NULL ON NULL",
        ));
    }
    if wrap(p, node, ex, Form::FUNC)? {
        return Ok(());
    }
    p.kw("JSON_ARRAY");
    p.p(Punct::Call);
    p.list(c.exprs(), Sep::Comma, Role::JsonValue(Ex::TOP));
    if !c.absent_on_null() {
        p.kw("NULL ON NULL");
    }
    returning(p, c.output())?;
    p.p(Punct::Close);
    Ok(())
}

/// `JSON_ARRAY(select_no_parens [FORMAT ...] [RETURNING ...])` (gram.y
/// L16152-L16167). The query prints as it stands: in parentheses it would
/// be a subquery among values. The action always sets absent_on_null.
fn array_query<'a>(
    p: &mut Printer<'a>,
    node: NodeRef<'a>,
    c: View<'a, JsonArrayQueryConstructor>,
    ex: Ex,
) -> R {
    let tag = NodeTag::JsonArrayQueryConstructor;
    if !c.absent_on_null() {
        return Err(invalid(
            Some(tag),
            "absent_on_null unset, which gram.y sets",
        ));
    }
    let query = match c.query() {
        Some(q @ NodeRef::SelectStmt(_)) => q,
        _ => return Err(invalid(Some(tag), "a query that is not a SELECT")),
    };
    if wrap(p, node, ex, Form::FUNC)? {
        return Ok(());
    }
    p.kw("JSON_ARRAY");
    p.p(Punct::Call);
    p.node(query, Role::Select(Sel::Plain));
    format(p, c.format(), tag)?;
    returning(p, c.output())?;
    p.p(Punct::Close);
    Ok(())
}

/// `JSON(value [WITH UNIQUE KEYS])` (gram.y L16180-L16189).
fn parse<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, j: View<'a, JsonParseExpr>, ex: Ex) -> R {
    let tag = NodeTag::JsonParseExpr;
    if j.output().is_some() {
        return Err(invalid(
            Some(tag),
            "JSON() with RETURNING, which gram.y does not take",
        ));
    }
    let value = j
        .expr()
        .ok_or_else(|| invalid(Some(tag), "JSON() without a value"))?;
    if wrap(p, node, ex, Form::FUNC)? {
        return Ok(());
    }
    p.kw("JSON");
    p.p(Punct::Call);
    let value_ex = if j.unique_keys() {
        Ex::TOP.at(0, WITH)
    } else {
        Ex::TOP
    };
    p.node(NodeRef::JsonValueExpr(value), Role::JsonValue(value_ex));
    if j.unique_keys() {
        p.kw("WITH UNIQUE KEYS");
    }
    p.p(Punct::Close);
    Ok(())
}

/// `JSON_SCALAR(a_expr)` (gram.y L16190-L16198).
fn scalar<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, s: View<'a, JsonScalarExpr>, ex: Ex) -> R {
    let tag = NodeTag::JsonScalarExpr;
    if s.output().is_some() {
        return Err(invalid(
            Some(tag),
            "JSON_SCALAR with RETURNING, which gram.y does not take",
        ));
    }
    if wrap(p, node, ex, Form::FUNC)? {
        return Ok(());
    }
    p.kw("JSON_SCALAR");
    p.p(Punct::Call);
    p.req(s.expr(), tag, Role::Expr(Ex::TOP))?;
    p.p(Punct::Close);
    Ok(())
}

/// `JSON_SERIALIZE(value [RETURNING ...])` (gram.y L16199-L16207).
fn serialize<'a>(
    p: &mut Printer<'a>,
    node: NodeRef<'a>,
    s: View<'a, JsonSerializeExpr>,
    ex: Ex,
) -> R {
    let tag = NodeTag::JsonSerializeExpr;
    let value = s
        .expr()
        .ok_or_else(|| invalid(Some(tag), "JSON_SERIALIZE without a value"))?;
    if wrap(p, node, ex, Form::FUNC)? {
        return Ok(());
    }
    p.kw("JSON_SERIALIZE");
    p.p(Punct::Call);
    p.node(NodeRef::JsonValueExpr(value), Role::JsonValue(Ex::TOP));
    returning(p, s.output())?;
    p.p(Punct::Close);
    Ok(())
}

/// `JSON_OBJECTAGG(key : value [ABSENT ON NULL] [WITH UNIQUE KEYS]
/// [RETURNING ...])` (gram.y L17194-L17211), with the FILTER and OVER that
/// `func_expr` adds (L15783-L15792).
fn object_agg<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, a: View<'a, JsonObjectAgg>, ex: Ex) -> R {
    let tag = NodeTag::JsonObjectAgg;
    let c = constructor(a.constructor(), tag)?;
    if !c.agg_order().is_empty() {
        return Err(invalid(Some(tag), "JSON_OBJECTAGG with ORDER BY"));
    }
    let pair = a
        .arg()
        .ok_or_else(|| invalid(Some(tag), "JSON_OBJECTAGG without a pair"))?;
    if wrap(p, node, ex, aggregate_form(c))? {
        return Ok(());
    }
    p.kw("JSON_OBJECTAGG");
    p.p(Punct::Call);
    let value_ex = if a.unique() && !a.absent_on_null() {
        Ex::TOP.at(0, WITH)
    } else {
        Ex::TOP
    };
    p.node(NodeRef::JsonKeyValue(pair), Role::JsonKeyValue(value_ex));
    uniqueness(p, a.absent_on_null(), a.unique());
    returning(p, c.output())?;
    p.p(Punct::Close);
    filter_and_over(p, c)
}

/// `JSON_ARRAYAGG(value [ORDER BY ...] [NULL ON NULL] [RETURNING ...])`
/// (gram.y L17212-L17228; `json_array_aggregate_order_by_clause_opt`,
/// L17231-L17234), with the FILTER and OVER that `func_expr` adds
/// (L15783-L15792).
fn array_agg<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, a: View<'a, JsonArrayAgg>, ex: Ex) -> R {
    let tag = NodeTag::JsonArrayAgg;
    let c = constructor(a.constructor(), tag)?;
    let value = a
        .arg()
        .ok_or_else(|| invalid(Some(tag), "JSON_ARRAYAGG without a value"))?;
    if wrap(p, node, ex, aggregate_form(c))? {
        return Ok(());
    }
    p.kw("JSON_ARRAYAGG");
    p.p(Punct::Call);
    p.node(NodeRef::JsonValueExpr(value), Role::JsonValue(Ex::TOP));
    if !c.agg_order().is_empty() {
        p.kw("ORDER BY");
        p.list(c.agg_order(), Sep::Comma, Role::Sort);
    }
    if !a.absent_on_null() {
        p.kw("NULL ON NULL");
    }
    returning(p, c.output())?;
    p.p(Punct::Close);
    filter_and_over(p, c)
}

/// `JSON_QUERY`, `JSON_VALUE` and `JSON_EXISTS` (gram.y L16216-L16271):
/// the context item, the path and the clauses that each takes, in
/// gram.y's order. The path is an `a_expr`, which a wrapper's `WITH` or
/// `WITHOUT` follows when there is no PASSING and no RETURNING.
fn func<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, f: View<'a, JsonFuncExpr>, ex: Ex) -> R {
    let tag = NodeTag::JsonFuncExpr;
    // gram.y's three actions (L16224, L16243, L16260) give no function
    // the name of a column of JSON_TABLE (parsenodes.h L1857-L1858), and
    // none JSON_TABLE_OP.
    if f.column_name().is_some() {
        return Err(invalid(
            Some(tag),
            "a column's name, which gram.y never sets",
        ));
    }
    let (name, takes_output, takes_on_empty, takes_wrapper) = match f.op() {
        JsonExprOp::JsonQueryOp => ("JSON_QUERY", true, true, true),
        JsonExprOp::JsonValueOp => ("JSON_VALUE", true, true, false),
        JsonExprOp::JsonExistsOp => ("JSON_EXISTS", false, false, false),
        JsonExprOp::JsonTableOp => {
            return Err(invalid(Some(tag), "JSON_TABLE_OP, which gram.y never sets"));
        }
    };
    if (!takes_output && f.output().is_some())
        || (!takes_on_empty && f.on_empty().is_some())
        || (!takes_wrapper
            && (f.wrapper() != JsonWrapper::JswUnspec || f.quotes() != JsonQuotes::JsQuotesUnspec))
    {
        return Err(invalid(
            Some(tag),
            "a clause that the function does not take",
        ));
    }
    let context = f
        .context_item()
        .ok_or_else(|| invalid(Some(tag), "a function without its context item"))?;
    if wrap(p, node, ex, Form::FUNC)? {
        return Ok(());
    }
    p.kw(name);
    p.p(Punct::Call);
    p.node(NodeRef::JsonValueExpr(context), Role::JsonValue(Ex::TOP));
    p.p(Punct::Comma);
    let path = if f.passing().is_empty()
        && f.output().is_none()
        && f.wrapper() != JsonWrapper::JswUnspec
    {
        Ex::TOP.at(0, WITH)
    } else {
        Ex::TOP
    };
    p.req(f.pathspec(), tag, Role::Expr(path))?;
    passing(p, f.passing());
    returning(p, f.output())?;
    wrapper(p, f.wrapper());
    quotes(p, f.quotes());
    behavior(p, f.on_empty(), "ON EMPTY")?;
    behavior(p, f.on_error(), "ON ERROR")?;
    p.p(Punct::Close);
    Ok(())
}

/// `[LATERAL] JSON_TABLE(context, 'path' [AS name] [PASSING ...] COLUMNS
/// (columns) [behavior ON ERROR]) [alias]` (`table_ref`, gram.y
/// L13684-L13698, and `json_table`, L14303-L14334). The action takes
/// only a string constant for the path, and keeps its text.
pub(crate) fn json_table<'a>(p: &mut Printer<'a>, t: View<'a, JsonTable>) -> R {
    let tag = NodeTag::JsonTable;
    if t.columns().is_empty() {
        return Err(invalid(Some(tag), "JSON_TABLE without columns"));
    }
    let context = t
        .context_item()
        .ok_or_else(|| invalid(Some(tag), "JSON_TABLE without its context item"))?;
    let spec = t
        .pathspec()
        .ok_or_else(|| invalid(Some(tag), "JSON_TABLE without its path"))?;
    if t.lateral() {
        p.kw("LATERAL");
    }
    p.kw("JSON_TABLE");
    p.p(Punct::Call);
    p.node(NodeRef::JsonValueExpr(context), Role::JsonValue(Ex::TOP));
    p.p(Punct::Comma);
    path_spec(p, spec)?;
    passing(p, t.passing());
    p.kw("COLUMNS");
    p.paren_list(t.columns(), Role::JsonTableColumn);
    behavior(p, t.on_error(), "ON ERROR")?;
    p.p(Punct::Close);
    if let Some(a) = t.alias() {
        alias(p, a)?;
    }
    Ok(())
}

/// A column of JSON_TABLE, a `JsonTableColumn`
/// (`json_table_column_definition`, gram.y L14343-L14447): `name FOR
/// ORDINALITY`; `name type [FORMAT JSON ...] [PATH 'path']` and the
/// clauses of JSON_QUERY, a wrapper, quotes and behaviors; `name type
/// EXISTS [PATH 'path']` and a behavior on error; or `NESTED PATH 'path'
/// [AS name] COLUMNS (columns)`.
pub(crate) fn table_column<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::JsonTableColumn;
    let NodeRef::JsonTableColumn(c) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a column of JSON_TABLE that is not a JsonTableColumn",
        ));
    };
    let clauses = c.wrapper() != JsonWrapper::JswUnspec
        || c.quotes() != JsonQuotes::JsQuotesUnspec
        || c.on_empty().is_some()
        || c.on_error().is_some();
    if c.coltype() == JsonTableColumnType::JtcNested {
        if c.name().is_some() || c.type_name().is_some() || c.format().is_some() || clauses {
            return Err(invalid(
                Some(tag),
                "NESTED with a name, a type, a format or a clause of another column",
            ));
        }
        if c.columns().is_empty() {
            return Err(invalid(Some(tag), "NESTED without columns"));
        }
        let spec = c
            .pathspec()
            .ok_or_else(|| invalid(Some(tag), "NESTED without its path"))?;
        p.kw("NESTED PATH");
        path_spec(p, spec)?;
        p.kw("COLUMNS");
        p.paren_list(c.columns(), Role::JsonTableColumn);
        return Ok(());
    }
    if !c.columns().is_empty() {
        return Err(invalid(Some(tag), "columns in a column that is not NESTED"));
    }
    let name = c
        .name()
        .ok_or_else(|| invalid(Some(tag), "a column without a name"))?;
    // `NESTED` before `PATH` is the start of a NESTED column, which
    // shifts the `PATH` (L878-L883), so a column named "nested" of the
    // type `path` needs the quotes. This gives them every column named
    // so.
    p.name(
        name,
        if name == "nested" {
            Class::Ident
        } else {
            Class::ColId
        },
    )?;
    if c.coltype() == JsonTableColumnType::JtcForOrdinality {
        if c.type_name().is_some() || c.pathspec().is_some() || c.format().is_some() || clauses {
            return Err(invalid(
                Some(tag),
                "FOR ORDINALITY with a type, a path, a format or a clause",
            ));
        }
        p.kw("FOR ORDINALITY");
        return Ok(());
    }
    let ty = c
        .type_name()
        .ok_or_else(|| invalid(Some(tag), "a column without a type"))?;
    // Each of the three actions sets a format (L14364, L14384, L14402).
    let f = c
        .format()
        .ok_or_else(|| invalid(Some(tag), "a column without its format"))?;
    p.node(NodeRef::TypeName(ty), Role::Type);
    match c.coltype() {
        JsonTableColumnType::JtcExists => {
            if !is_default(f)
                || c.wrapper() != JsonWrapper::JswNone
                || c.quotes() != JsonQuotes::JsQuotesUnspec
                || c.on_empty().is_some()
            {
                return Err(invalid(
                    Some(tag),
                    "EXISTS with a format, quotes or a behavior on empty, or without WITHOUT WRAPPER",
                ));
            }
            p.kw("EXISTS");
            column_path(p, c.pathspec())?;
            return behavior(p, c.on_error(), "ON ERROR");
        }
        JsonTableColumnType::JtcFormatted if f.format_type() == JsonFormatType::JsFormatJson => {
            format(p, Some(f), tag)?;
        }
        JsonTableColumnType::JtcRegular if is_default(f) => {}
        _ => {
            return Err(invalid(
                Some(tag),
                "a column's type that does not match its format",
            ));
        }
    }
    column_path(p, c.pathspec())?;
    wrapper(p, c.wrapper());
    quotes(p, c.quotes());
    behavior(p, c.on_empty(), "ON EMPTY")?;
    behavior(p, c.on_error(), "ON ERROR")
}

/// A column's `PATH 'path'` (`json_table_column_path_clause_opt`, gram.y
/// L14442-L14447), whose action gives the path no name.
fn column_path<'a>(p: &mut Printer<'a>, spec: Option<View<'a, JsonTablePathSpec>>) -> R {
    let Some(spec) = spec else {
        return Ok(());
    };
    if spec.name().is_some() {
        return Err(invalid(
            Some(NodeTag::JsonTablePathSpec),
            "a column's path with a name",
        ));
    }
    p.kw("PATH");
    path_spec(p, spec)
}

/// A `JsonTablePathSpec` (`makeJsonTablePathSpec`, makefuncs.c
/// L1006-L1021): the path, a string constant, and `AS name` if it has one
/// (`json_table_path_name_opt`, gram.y L14331-L14334).
fn path_spec<'a>(p: &mut Printer<'a>, spec: View<'a, JsonTablePathSpec>) -> R {
    let tag = NodeTag::JsonTablePathSpec;
    let path = match spec.string() {
        Some(NodeRef::AConst(c)) => match c.val() {
            Some(a_const::Val::Sval(s)) => s,
            _ => return Err(invalid(Some(tag), "a path that is not a string")),
        },
        _ => return Err(invalid(Some(tag), "a path that is not a constant")),
    };
    p.string(path);
    if let Some(name) = spec.name() {
        p.kw("AS");
        p.name(name, Class::ColId)?;
    }
    Ok(())
}

/// `PASSING value AS name, ...` (`json_passing_clause_opt`, gram.y
/// L16987-L16995), if there are any.
fn passing<'a>(p: &mut Printer<'a>, args: ListRef<'a>) {
    if !args.is_empty() {
        p.kw("PASSING");
        p.list(args, Sep::Comma, Role::JsonArgument);
    }
}

/// A `JsonArgument` (`json_argument`, gram.y L16997-L17006): `value AS
/// ColLabel`.
pub(crate) fn argument<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::JsonArgument;
    let NodeRef::JsonArgument(a) = node else {
        return Err(invalid(
            Some(node.tag()),
            "an argument of PASSING that is not a JsonArgument",
        ));
    };
    let value = a
        .val()
        .ok_or_else(|| invalid(Some(tag), "an argument without a value"))?;
    let name = a
        .name()
        .ok_or_else(|| invalid(Some(tag), "an argument without a name"))?;
    p.node(NodeRef::JsonValueExpr(value), Role::JsonValue(Ex::TOP));
    p.kw("AS");
    p.name(name, Class::ColLabel)
}

/// `json_wrapper_behavior` (gram.y L17008-L17019), whose `ARRAY` is a
/// noise word.
fn wrapper(p: &mut Printer<'_>, w: JsonWrapper) {
    match w {
        JsonWrapper::JswUnspec => {}
        JsonWrapper::JswNone => p.kw("WITHOUT WRAPPER"),
        JsonWrapper::JswConditional => p.kw("WITH CONDITIONAL WRAPPER"),
        JsonWrapper::JswUnconditional => p.kw("WITH WRAPPER"),
    }
}

/// `json_quotes_clause_opt` (gram.y L17103-L17109), whose `ON SCALAR
/// STRING` sets nothing.
fn quotes(p: &mut Printer<'_>, q: JsonQuotes) {
    match q {
        JsonQuotes::JsQuotesUnspec => {}
        JsonQuotes::JsQuotesKeep => p.kw("KEEP QUOTES"),
        JsonQuotes::JsQuotesOmit => p.kw("OMIT QUOTES"),
    }
}

/// `behavior ON EMPTY` or `behavior ON ERROR` (`json_behavior` and
/// `json_behavior_type`, gram.y L17021-L17038; `makeJsonBehavior`,
/// makefuncs.c L954-L964, leaves `coerce` false), if there is one. `EMPTY`
/// alone is `EMPTY ARRAY`'s spelling, and gram.y never builds
/// JSON_BEHAVIOR_EMPTY.
fn behavior<'a>(p: &mut Printer<'a>, b: Option<View<'a, JsonBehavior>>, on: &'static str) -> R {
    let Some(b) = b else {
        return Ok(());
    };
    let tag = NodeTag::JsonBehavior;
    if b.coerce() {
        return Err(invalid(Some(tag), "coerce, which analysis sets"));
    }
    let word = match b.btype() {
        JsonBehaviorType::JsonBehaviorDefault => {
            let e = b
                .expr()
                .ok_or_else(|| invalid(Some(tag), "DEFAULT without an expression"))?;
            p.kw("DEFAULT");
            p.node(e, Role::Expr(Ex::TOP));
            p.kw(on);
            return Ok(());
        }
        JsonBehaviorType::JsonBehaviorNull => "NULL",
        JsonBehaviorType::JsonBehaviorError => "ERROR",
        JsonBehaviorType::JsonBehaviorTrue => "TRUE",
        JsonBehaviorType::JsonBehaviorFalse => "FALSE",
        JsonBehaviorType::JsonBehaviorUnknown => "UNKNOWN",
        JsonBehaviorType::JsonBehaviorEmptyArray => "EMPTY ARRAY",
        JsonBehaviorType::JsonBehaviorEmptyObject => "EMPTY OBJECT",
        JsonBehaviorType::JsonBehaviorEmpty => {
            return Err(invalid(
                Some(tag),
                "JSON_BEHAVIOR_EMPTY, which gram.y never builds",
            ));
        }
    };
    if b.expr().is_some() {
        return Err(invalid(Some(tag), "an expression without DEFAULT"));
    }
    p.kw(word);
    p.kw(on);
    Ok(())
}

fn constructor<'a>(
    c: Option<View<'a, JsonAggConstructor>>,
    tag: NodeTag,
) -> Result<View<'a, JsonAggConstructor>, DeparseError> {
    c.ok_or_else(|| invalid(Some(tag), "an aggregate without its JsonAggConstructor"))
}

/// An aggregate with FILTER or OVER is `func_expr` alone, which FROM does
/// not take; without them it is `func_expr_windowless` too (gram.y
/// L15803-L15807).
fn aggregate_form(c: View<'_, JsonAggConstructor>) -> Form {
    if c.agg_filter().is_some() || c.over().is_some() {
        Form::ATOM
    } else {
        Form::FUNC
    }
}

/// `filter_clause` and `over_clause` (gram.y L16367-L16370,
/// L16397-L16415).
fn filter_and_over<'a>(p: &mut Printer<'a>, c: View<'a, JsonAggConstructor>) -> R {
    if let Some(filter) = c.agg_filter() {
        p.kw("FILTER");
        p.p(Punct::Open);
        p.kw("WHERE");
        p.node(filter, Role::Expr(Ex::TOP));
        p.p(Punct::Close);
    }
    if let Some(w) = c.over() {
        over(p, w)?;
    }
    Ok(())
}

/// The null clause of JSON_OBJECT and JSON_OBJECTAGG, then their
/// uniqueness clause (`json_object_constructor_null_clause_opt` and
/// `json_key_uniqueness_constraint_opt`, gram.y L17147-L17153,
/// L17176-L17180): each printed only when it is not the default.
fn uniqueness(p: &mut Printer<'_>, absent_on_null: bool, unique: bool) {
    if absent_on_null {
        p.kw("ABSENT ON NULL");
    }
    if unique {
        p.kw("WITH UNIQUE KEYS");
    }
}

/// The elements of `list`, commas between, each in `role` but the last,
/// which takes `last`.
fn list_last<'a>(
    p: &mut Printer<'a>,
    list: ListRef<'a>,
    role: Role,
    last: Role,
    tag: NodeTag,
) -> R {
    let end = list.len().checked_sub(1);
    let (Some(end), Some(Some(end_node))) = (end, end.and_then(|i| list.get(i))) else {
        return Err(invalid(
            Some(tag),
            "an empty list, or one that ends with NULL",
        ));
    };
    p.list_range(list, 0, end, Sep::Comma, role);
    if end > 0 {
        p.p(Punct::Comma);
    }
    p.node(end_node, last);
    Ok(())
}

/// A `JsonValueExpr` (`json_value_expr`, gram.y L17058-L17065): the
/// expression, in `ex` when it ends the text, and its format.
pub(crate) fn value<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, ex: Ex) -> R {
    let tag = NodeTag::JsonValueExpr;
    let NodeRef::JsonValueExpr(v) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a JSON value that is not a JsonValueExpr",
        ));
    };
    if v.formatted_expr().is_some() {
        return Err(invalid(
            Some(tag),
            "a formatted expression, which analysis sets",
        ));
    }
    let f = v
        .format()
        .ok_or_else(|| invalid(Some(tag), "a value without a format"))?;
    let raw_ex = if is_default(f) { ex } else { ex.at(ex.left, 0) };
    p.req(v.raw_expr(), tag, Role::Expr(raw_ex))?;
    format(p, Some(f), tag)
}

/// A `JsonKeyValue` (`json_name_and_value`, gram.y L17162-L17173) as `key
/// : value`, the value in `ex`. `:` stands apart, which keeps psql from
/// reading `:name` as a variable.
pub(crate) fn key_value<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, ex: Ex) -> R {
    let tag = NodeTag::JsonKeyValue;
    let NodeRef::JsonKeyValue(kv) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a JSON pair that is not a JsonKeyValue",
        ));
    };
    p.req(kv.key(), tag, Role::Expr(Ex::TOP))?;
    p.op(":");
    let value = kv
        .value()
        .ok_or_else(|| invalid(Some(tag), "a pair without a value"))?;
    p.node(NodeRef::JsonValueExpr(value), Role::JsonValue(ex));
    Ok(())
}

fn is_default(f: View<'_, JsonFormat>) -> bool {
    f.format_type() == JsonFormatType::JsFormatDefault && f.encoding() == JsonEncoding::JsEncDefault
}

/// `json_format_clause_opt` (gram.y L17067-L17101): nothing for the empty
/// format, `FORMAT JSON [ENCODING name]` for the others. JSONB is
/// analysis's, and an encoding comes only with FORMAT JSON.
fn format(p: &mut Printer<'_>, f: Option<View<'_, JsonFormat>>, tag: NodeTag) -> R {
    let f = f.ok_or_else(|| invalid(Some(tag), "no format, where gram.y always puts one"))?;
    match (f.format_type(), f.encoding()) {
        (JsonFormatType::JsFormatDefault, JsonEncoding::JsEncDefault) => {}
        (JsonFormatType::JsFormatJson, encoding) => {
            p.kw("FORMAT JSON");
            match encoding {
                JsonEncoding::JsEncDefault => {}
                JsonEncoding::JsEncUtf8 => p.kw("ENCODING UTF8"),
                JsonEncoding::JsEncUtf16 => p.kw("ENCODING UTF16"),
                JsonEncoding::JsEncUtf32 => p.kw("ENCODING UTF32"),
            }
        }
        _ => {
            return Err(invalid(
                Some(NodeTag::JsonFormat),
                "a format that gram.y does not build",
            ));
        }
    }
    Ok(())
}

/// `json_returning_clause_opt` (gram.y L17111-L17122): `RETURNING Typename
/// [FORMAT JSON ...]`, if there is one. Analysis sets the type's OID and
/// modifier.
fn returning<'a>(p: &mut Printer<'a>, o: Option<View<'a, JsonOutput>>) -> R {
    let Some(o) = o else {
        return Ok(());
    };
    let tag = NodeTag::JsonOutput;
    let ty = o
        .type_name()
        .ok_or_else(|| invalid(Some(tag), "RETURNING without a type"))?;
    let r = o
        .returning()
        .ok_or_else(|| invalid(Some(tag), "RETURNING without its JsonReturning"))?;
    if r.typid() != 0 || r.typmod() != 0 {
        return Err(invalid(
            Some(NodeTag::JsonReturning),
            "a type's OID or modifier, which analysis sets",
        ));
    }
    p.kw("RETURNING");
    p.node(NodeRef::TypeName(ty), Role::Type);
    format(p, r.format(), NodeTag::JsonReturning)
}
