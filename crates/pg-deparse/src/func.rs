//! Functions and their kin: CREATE FUNCTION and CREATE PROCEDURE, with
//! the body that SQL writes (`RETURN expr`, or `BEGIN ATOMIC ... END`);
//! ALTER FUNCTION, PROCEDURE and ROUTINE; CREATE CAST, CREATE
//! CONVERSION, CREATE TRANSFORM and CREATE LANGUAGE.
//!
//! RETURNS TABLE leaves no node of its own: gram.y appends its columns to
//! the parameters, in mode TABLE, and makes the return type from them, so
//! the printer finds the columns at the end of the list and checks the
//! type against the one they make.
//!
//! ```text
//!   CREATE FUNCTION f(a int) RETURNS TABLE (x int, y text) ...
//!     parameters   [a (no mode), x (TABLE), y (TABLE)]   mergeTableFuncParameters
//!     returnType   SETOF pg_catalog.record               TableFuncTypeName
//! ```

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::walk;
use pg_ast::{
    AlterFunctionStmt, CoercionContext, CreateCastStmt, CreateConversionStmt, CreateFunctionStmt,
    CreatePLangStmt, CreateTransformStmt, FunctionParameter, FunctionParameterMode as Mode,
    NodeTag, ObjectType, ReturnStmt, TransactionStmtKind, TypeName,
};

use crate::DeparseError;
use crate::expr;
use crate::machine::{Printer, R, Role, invalid};
use crate::object::{self, Param};
use crate::out::{Class, Punct};
use crate::parts::{self, raw, typename};
use crate::prec::Ex;

/// A column of RETURNS TABLE: a parameter of mode TABLE
/// (`table_func_column`, gram.y L8889-L8900).
fn is_column(node: Option<NodeRef<'_>>) -> bool {
    matches!(node, Some(NodeRef::FunctionParameter(f)) if f.mode() == Mode::FuncParamTable)
}

/// `CREATE [OR REPLACE] FUNCTION|PROCEDURE name (parameters) [RETURNS
/// ...] option ... [body]` (`CreateFunctionStmt`, gram.y L8360-L8418;
/// `func_args_with_defaults` and its list, L8486-L8495). A procedure
/// returns nothing, and neither does a function whose OUT parameters say
/// what it returns.
pub(crate) fn create_function_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateFunctionStmt>) -> R {
    let tag = NodeTag::CreateFunctionStmt;
    let params = s.parameters();
    let split = params
        .iter()
        .position(is_column)
        .unwrap_or_else(|| params.len());
    p.kw("CREATE");
    if s.replace() {
        p.kw("OR REPLACE");
    }
    p.kw(if s.is_procedure() {
        "PROCEDURE"
    } else {
        "FUNCTION"
    });
    expr::func_name(p, s.funcname(), tag)?;
    p.p(Punct::Call);
    for (i, node) in params.iter().take(split).enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        object::func_arg(p, node, Param::Definition)?;
    }
    p.p(Punct::Close);
    match (s.return_type(), split < params.len()) {
        (None, false) => {}
        (Some(t), false) if !s.is_procedure() => {
            // `func_return` (L8579-L8588): a `func_type`.
            p.kw("RETURNS");
            p.node(NodeRef::TypeName(t), Role::Type);
        }
        (Some(t), true) if !s.is_procedure() => returns_table(p, params, split, t)?,
        _ => {
            return Err(invalid(
                Some(tag),
                "a return type that the statement's rule does not give",
            ));
        }
    }
    for option in s.options().iter() {
        func_option(p, option, true)?;
    }
    if let Some(body) = s.sql_body() {
        routine_body(p, body)?;
    }
    Ok(())
}

/// `RETURNS TABLE (name type, ...)` (gram.y L8375-L8389). Its columns are
/// the parameters from `split` on, and those before them have no mode,
/// IN or VARIADIC (`mergeTableFuncParameters`, L19280-L19300); the return
/// type is SETOF the one column's type, or SETOF `pg_catalog.record`
/// (`TableFuncTypeName`, L19306-L19323).
fn returns_table<'a>(
    p: &mut Printer<'a>,
    params: ListRef<'a>,
    split: usize,
    t: View<'a, TypeName>,
) -> R {
    let tag = NodeTag::CreateFunctionStmt;
    for node in params.iter().take(split) {
        let Some(NodeRef::FunctionParameter(f)) = node else {
            return Err(invalid(
                Some(tag),
                "a parameter that is not a FunctionParameter",
            ));
        };
        if !matches!(
            f.mode(),
            Mode::FuncParamDefault | Mode::FuncParamIn | Mode::FuncParamVariadic
        ) {
            return Err(invalid(
                Some(tag),
                "an OUT or INOUT parameter with RETURNS TABLE",
            ));
        }
    }
    let mut columns: Vec<(&'a str, View<'a, TypeName>)> = Vec::new();
    for node in params.iter().skip(split) {
        let Some(NodeRef::FunctionParameter(f)) = node else {
            return Err(invalid(
                Some(tag),
                "a parameter that is not a FunctionParameter",
            ));
        };
        columns.push(column(f)?);
    }
    if !table_type(p, t, &columns)? {
        return Err(invalid(
            Some(NodeTag::TypeName),
            "a return type that RETURNS TABLE's columns do not make",
        ));
    }
    p.kw("RETURNS TABLE");
    p.p(Punct::Open);
    for (i, (name, t)) in columns.into_iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        // `param_name func_type`.
        p.name(name, Class::TypeFunc)?;
        p.node(NodeRef::TypeName(t), Role::Type);
    }
    p.p(Punct::Close);
    Ok(())
}

/// A column of RETURNS TABLE, which has a name and a type and no default.
fn column<'a>(
    f: View<'a, FunctionParameter>,
) -> Result<(&'a str, View<'a, TypeName>), DeparseError> {
    let tag = NodeTag::FunctionParameter;
    match (f.mode(), f.name(), f.arg_type(), f.defexpr()) {
        (Mode::FuncParamTable, Some(name), Some(t), None) => Ok((name, t)),
        _ => Err(invalid(
            Some(tag),
            "a parameter after RETURNS TABLE's first column that is not a column",
        )),
    }
}

/// Whether `t` is the type that `TableFuncTypeName` makes of `columns`:
/// a copy of the one column's type, or `pg_catalog.record`, with SETOF.
fn table_type<'a>(
    p: &Printer<'a>,
    t: View<'a, TypeName>,
    columns: &[(&'a str, View<'a, TypeName>)],
) -> Result<bool, DeparseError> {
    let tag = NodeTag::TypeName;
    let rt: TypeName = raw(p.ast, t.id().node(), tag)?;
    if let [(_, c)] = columns {
        let ct: TypeName = raw(p.ast, c.id().node(), tag)?;
        return Ok(rt.setof
            && rt.type_oid == ct.type_oid
            && rt.pct_type == ct.pct_type
            && rt.typemod == ct.typemod
            && same_list(p, t.names(), c.names())
            && same_list(p, t.typmods(), c.typmods())
            && same_list(p, t.array_bounds(), c.array_bounds()));
    }
    let names: Vec<_> = t.names().iter().collect();
    let record = matches!(
        names.as_slice(),
        [Some(NodeRef::String(a)), Some(NodeRef::String(b))]
            if a.sval() == "pg_catalog" && b.sval() == "record"
    );
    Ok(record
        && rt.setof
        && rt.type_oid == 0
        && !rt.pct_type
        && rt.typemod == -1
        && t.typmods().is_empty()
        && t.array_bounds().is_empty())
}

/// Two lists of equal nodes.
fn same_list(p: &Printer<'_>, a: ListRef<'_>, b: ListRef<'_>) -> bool {
    a.len() == b.len()
        && a.iter().zip(b.iter()).all(|pair| match pair {
            (Some(x), Some(y)) => walk::equal_except_locations(p.ast, x.id(), p.ast, y.id()),
            (None, None) => true,
            _ => false,
        })
}

/// The body that SQL writes (`opt_routine_body`, gram.y L8838-L8857):
/// `RETURN expr`, or `BEGIN ATOMIC stmt; ... END`, whose statements are
/// in a list of one list, which is NIL when there are none, so that an
/// empty body is told from none.
fn routine_body<'a>(p: &mut Printer<'a>, body: NodeRef<'a>) -> R {
    let tag = NodeTag::CreateFunctionStmt;
    let bad = || invalid(Some(tag), "a body that opt_routine_body does not give");
    let outer = match body {
        NodeRef::ReturnStmt(r) => return return_stmt(p, r),
        NodeRef::List(outer) => outer.items(),
        _ => return Err(bad()),
    };
    let stmts = match (outer.len(), outer.first()) {
        (1, Some(None)) => None,
        (1, Some(Some(NodeRef::List(inner)))) if !inner.items().is_empty() => Some(inner.items()),
        _ => return Err(bad()),
    };
    p.kw("BEGIN ATOMIC");
    for node in stmts.iter().flat_map(|l| l.iter()) {
        // `routine_body_stmt` (L8874-L8877): a statement or RETURN; the
        // list drops the empty statements (L8859-L8872).
        match node {
            Some(NodeRef::ReturnStmt(r)) => return_stmt(p, r)?,
            // BEGIN is `TransactionStmtLegacy`'s, which only
            // `toplevel_stmt` takes (L986-L989).
            Some(NodeRef::TransactionStmt(t))
                if t.kind() == TransactionStmtKind::TransStmtBegin =>
            {
                return Err(invalid(
                    Some(NodeTag::TransactionStmt),
                    "BEGIN in a function's body",
                ));
            }
            Some(n) => p.node(n, Role::Stmt),
            None => {
                return Err(invalid(
                    Some(tag),
                    "an empty statement in BEGIN ATOMIC, which gram.y drops",
                ));
            }
        }
        p.p(Punct::Semi);
    }
    p.kw("END");
    Ok(())
}

/// `RETURN expr` (`ReturnStmt`, gram.y L8829-L8836), which only a
/// function's body holds.
fn return_stmt<'a>(p: &mut Printer<'a>, r: View<'a, ReturnStmt>) -> R {
    p.kw("RETURN");
    p.req(r.returnval(), NodeTag::ReturnStmt, Role::Expr(Ex::TOP))
}

/// An option of CREATE FUNCTION (`createfunc_opt_item`, gram.y
/// L8799-L8820), or, when `create` is false, of ALTER FUNCTION, which
/// takes those of `common_func_opt_item` alone (L8727-L8797). STRICT
/// prints for `RETURNS NULL ON NULL INPUT` too, and SECURITY DEFINER and
/// INVOKER for their EXTERNAL spellings.
fn func_option<'a>(p: &mut Printer<'a>, node: Option<NodeRef<'a>>, create: bool) -> R {
    let tag = NodeTag::DefElem;
    let bad = || invalid(Some(tag), "a function's option that its rule does not give");
    let node = node.ok_or_else(bad)?;
    let d = parts::plain_def_elem(node, "a function's option that is not a DefElem")?;
    let name = d.defname().ok_or_else(bad)?;
    match (name, d.arg()) {
        ("strict", Some(NodeRef::Boolean(b))) => p.kw(if b.boolval() {
            "STRICT"
        } else {
            "CALLED ON NULL INPUT"
        }),
        ("volatility", Some(NodeRef::String(s))) => p.kw(match s.sval() {
            "immutable" => "IMMUTABLE",
            "stable" => "STABLE",
            "volatile" => "VOLATILE",
            _ => return Err(bad()),
        }),
        ("security", Some(NodeRef::Boolean(b))) => p.kw(if b.boolval() {
            "SECURITY DEFINER"
        } else {
            "SECURITY INVOKER"
        }),
        ("leakproof", Some(NodeRef::Boolean(b))) => p.kw(if b.boolval() {
            "LEAKPROOF"
        } else {
            "NOT LEAKPROOF"
        }),
        ("cost", Some(n)) => {
            p.kw("COST");
            parts::numeric_only(p, n)?;
        }
        ("rows", Some(n)) => {
            p.kw("ROWS");
            parts::numeric_only(p, n)?;
        }
        ("support", Some(NodeRef::List(l))) => {
            // `any_name`.
            p.kw("SUPPORT");
            p.dotted(l.items(), Class::ColId, tag)?;
        }
        ("set", Some(n)) => parts::function_set_reset(p, n)?,
        ("parallel", Some(NodeRef::String(s))) => {
            p.kw("PARALLEL");
            p.name(s.sval(), Class::ColId)?;
        }
        ("as", Some(NodeRef::List(l))) if create => func_as(p, l.items())?,
        ("language", Some(NodeRef::String(s))) if create => {
            // `NonReservedWord_or_Sconst` gives the same String for a
            // word as for a string, and a string may be longer than a
            // name.
            p.kw("LANGUAGE");
            p.string(s.sval());
        }
        ("transform", Some(NodeRef::List(l))) if create => {
            // `transform_type_list` (L8879-L8882).
            if l.items().is_empty() {
                return Err(bad());
            }
            p.kw("TRANSFORM");
            for (i, t) in l.items().iter().enumerate() {
                if i > 0 {
                    p.p(Punct::Comma);
                }
                let Some(NodeRef::TypeName(t)) = t else {
                    return Err(bad());
                };
                p.kw("FOR TYPE");
                typename(p, t)?;
            }
        }
        ("window", Some(NodeRef::Boolean(b))) if create && b.boolval() => p.kw("WINDOW"),
        _ => return Err(bad()),
    }
    Ok(())
}

/// `AS func_as` (gram.y L8822-L8827): a string, or two, the object file
/// and the link symbol.
fn func_as<'a>(p: &mut Printer<'a>, items: ListRef<'a>) -> R {
    if !(1..=2).contains(&items.len()) {
        return Err(invalid(
            Some(NodeTag::DefElem),
            "AS with no string, or more than two",
        ));
    }
    p.kw("AS");
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        let Some(NodeRef::String(s)) = item else {
            return Err(invalid(
                Some(NodeTag::DefElem),
                "AS with something other than a string",
            ));
        };
        p.string(s.sval());
    }
    Ok(())
}

/// `ALTER FUNCTION|PROCEDURE|ROUTINE signature option ...`
/// (`AlterFunctionStmt`, gram.y L8921-L8949; `alterfunc_opt_list`,
/// L8951-L8955, has one at least), whose RESTRICT (`opt_restrict`,
/// L8958-L8961) adds nothing.
pub(crate) fn alter_function_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterFunctionStmt>) -> R {
    let tag = NodeTag::AlterFunctionStmt;
    let words = match s.objtype() {
        ObjectType::ObjectFunction => "FUNCTION",
        ObjectType::ObjectProcedure => "PROCEDURE",
        ObjectType::ObjectRoutine => "ROUTINE",
        _ => {
            return Err(invalid(
                Some(tag),
                "an object type that ALTER FUNCTION's rule does not give",
            ));
        }
    };
    if s.actions().is_empty() {
        return Err(invalid(Some(tag), "ALTER FUNCTION without an option"));
    }
    let func = s
        .func()
        .ok_or_else(|| invalid(Some(tag), "ALTER FUNCTION without a function"))?;
    p.kw("ALTER");
    p.kw(words);
    object::function_with_argtypes(p, func)?;
    for action in s.actions().iter() {
        func_option(p, action, false)?;
    }
    Ok(())
}

/// `CREATE CAST (type AS type)`, then `WITH FUNCTION signature`,
/// `WITHOUT FUNCTION` or `WITH INOUT`, and the context (`CreateCastStmt`,
/// gram.y L9176-L9212; `cast_context`, L9214-L9217, whose empty form is
/// the explicit cast).
pub(crate) fn create_cast_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateCastStmt>) -> R {
    let tag = NodeTag::CreateCastStmt;
    let context = match s.context() {
        CoercionContext::CoercionImplicit => Some("AS IMPLICIT"),
        CoercionContext::CoercionAssignment => Some("AS ASSIGNMENT"),
        CoercionContext::CoercionExplicit => None,
        CoercionContext::CoercionPlpgsql => {
            return Err(invalid(Some(tag), "a cast in PL/pgSQL's context"));
        }
    };
    let (Some(source), Some(target)) = (s.sourcetype(), s.targettype()) else {
        return Err(invalid(Some(tag), "a cast without its two types"));
    };
    p.kw("CREATE CAST");
    p.p(Punct::Open);
    typename(p, source)?;
    p.kw("AS");
    typename(p, target)?;
    p.p(Punct::Close);
    match (s.func(), s.inout()) {
        (Some(f), false) => {
            p.kw("WITH FUNCTION");
            object::function_with_argtypes(p, f)?;
        }
        (None, false) => p.kw("WITHOUT FUNCTION"),
        (None, true) => p.kw("WITH INOUT"),
        (Some(_), true) => {
            return Err(invalid(Some(tag), "a cast with a function and INOUT"));
        }
    }
    if let Some(context) = context {
        p.kw(context);
    }
    Ok(())
}

/// `CREATE [DEFAULT] CONVERSION any_name FOR 'encoding' TO 'encoding'
/// FROM any_name`, the function that converts (`CreateConversionStmt`,
/// gram.y L11813-L11826).
pub(crate) fn create_conversion_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, CreateConversionStmt>,
) -> R {
    let tag = NodeTag::CreateConversionStmt;
    let (Some(from), Some(to)) = (s.for_encoding_name(), s.to_encoding_name()) else {
        return Err(invalid(Some(tag), "a conversion without its two encodings"));
    };
    p.kw("CREATE");
    if s.def() {
        p.kw("DEFAULT");
    }
    p.kw("CONVERSION");
    p.dotted(s.conversion_name(), Class::ColId, tag)?;
    p.kw("FOR");
    p.string(from);
    p.kw("TO");
    p.string(to);
    p.kw("FROM");
    p.dotted(s.func_name(), Class::ColId, tag)
}

/// `CREATE [OR REPLACE] TRANSFORM FOR type LANGUAGE name (FROM SQL WITH
/// FUNCTION ..., TO SQL WITH FUNCTION ...)` (`CreateTransformStmt`,
/// gram.y L9244-L9255; `transform_element_list`, L9257-L9273, which
/// takes either or both, in either order).
pub(crate) fn create_transform_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, CreateTransformStmt>,
) -> R {
    let tag = NodeTag::CreateTransformStmt;
    let t = s
        .type_name()
        .ok_or_else(|| invalid(Some(tag), "a transform without a type"))?;
    p.kw("CREATE");
    if s.replace() {
        p.kw("OR REPLACE");
    }
    p.kw("TRANSFORM FOR");
    typename(p, t)?;
    p.kw("LANGUAGE");
    p.req_name(s.lang(), tag, Class::ColId)?;
    p.p(Punct::Open);
    match (s.fromsql(), s.tosql()) {
        (None, None) => {
            return Err(invalid(Some(tag), "a transform with neither function"));
        }
        (from, to) => {
            if let Some(f) = from {
                p.kw("FROM SQL WITH FUNCTION");
                object::function_with_argtypes(p, f)?;
            }
            if let Some(f) = to {
                if from.is_some() {
                    p.p(Punct::Comma);
                }
                p.kw("TO SQL WITH FUNCTION");
                object::function_with_argtypes(p, f)?;
            }
        }
    }
    p.p(Punct::Close);
    Ok(())
}

/// `CREATE [OR REPLACE] [TRUSTED] LANGUAGE name HANDLER handler [INLINE
/// handler] [VALIDATOR handler]` (`CreatePLangStmt`, gram.y
/// L5100-L5130; `handler_name` and the clauses after it, L5141-L5159).
/// PROCEDURAL adds nothing, and `NO VALIDATOR` gives what no VALIDATOR
/// gives.
pub(crate) fn create_plang_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreatePLangStmt>) -> R {
    let tag = NodeTag::CreatePlangStmt;
    p.kw("CREATE");
    if s.replace() {
        p.kw("OR REPLACE");
    }
    if s.pltrusted() {
        p.kw("TRUSTED");
    }
    p.kw("LANGUAGE");
    p.req_name(s.plname(), tag, Class::ColId)?;
    p.kw("HANDLER");
    p.dotted(s.plhandler(), Class::ColId, tag)?;
    if !s.plinline().is_empty() {
        p.kw("INLINE");
        p.dotted(s.plinline(), Class::ColId, tag)?;
    }
    if !s.plvalidator().is_empty() {
        p.kw("VALIDATOR");
        p.dotted(s.plvalidator(), Class::ColId, tag)?;
    }
    Ok(())
}
