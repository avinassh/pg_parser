//! CREATE AGGREGATE, OPERATOR, TYPE, TEXT SEARCH PARSER, DICTIONARY,
//! TEMPLATE and CONFIGURATION, and COLLATION, which gram.y builds as one
//! node (`DefineStmt`); the other CREATE TYPEs (composite, enum and
//! range); ALTER TYPE's enum values and options, and ALTER OPERATOR's
//! options; CREATE and ALTER DOMAIN; ALTER TEXT SEARCH DICTIONARY and
//! CONFIGURATION, and ALTER COLLATION.
//!
//! An aggregate's arguments leave a `List` of two: the parameters, NIL
//! for `*`, and how many come before ORDER BY, -1 for an aggregate that
//! is not ordered-set. After a VARIADIC direct argument, ORDER BY takes
//! one VARIADIC argument of the same type, which makeOrderedSetArgs
//! drops, so the printer writes it again.
//!
//! ```text
//!   CREATE AGGREGATE a(*)                       [NIL, -1]
//!   CREATE AGGREGATE a(int, text)               [[int, text], -1]
//!   CREATE AGGREGATE a(ORDER BY int)            [[int], 0]
//!   CREATE AGGREGATE a(int ORDER BY text)       [[int, text], 1]
//!   CREATE AGGREGATE a(VARIADIC "any" ORDER BY VARIADIC "any")
//!                                               [[VARIADIC "any"], 1]
//! ```

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{
    AlterCollationStmt, AlterDomainStmt, AlterEnumStmt, AlterOperatorStmt, AlterTsConfigType,
    AlterTsConfigurationStmt, AlterTsDictionaryStmt, AlterTypeStmt, CompositeTypeStmt, ConstrType,
    Constraint, CreateDomainStmt, CreateEnumStmt, CreateRangeStmt, DefElemAction, DefineStmt,
    FunctionParameterMode as Mode, NodeTag, ObjectType, RangeVar,
};

use crate::expr;
use crate::machine::{Printer, R, Role, Sep, invalid};
use crate::object::{self, Param};
use crate::out::{Class, Punct};
use crate::parts::{self, built, drop_behavior, plain_def_elem, raw, typename};
use crate::prec::Ex;
use crate::select::{self, PERMANENT};
use crate::table;

/// `DefineStmt` (gram.y L6353-L6520): CREATE AGGREGATE, OPERATOR, TYPE,
/// TEXT SEARCH PARSER, DICTIONARY, TEMPLATE and CONFIGURATION, and
/// COLLATION. Only an aggregate takes OR REPLACE, arguments and the
/// definition of before 8.2, and only a collation IF NOT EXISTS.
pub(crate) fn define_stmt<'a>(p: &mut Printer<'a>, s: View<'a, DefineStmt>) -> R {
    use ObjectType as O;
    let tag = NodeTag::DefineStmt;
    let kind = s.kind();
    let aggregate = kind == O::ObjectAggregate;
    if (s.replace() || s.oldstyle()) && !aggregate {
        return Err(invalid(
            Some(tag),
            "OR REPLACE or an old-style definition of what is not an aggregate",
        ));
    }
    if s.if_not_exists() && kind != O::ObjectCollation {
        return Err(invalid(
            Some(tag),
            "IF NOT EXISTS of what is not a collation",
        ));
    }
    if !s.args().is_empty() && (!aggregate || s.oldstyle()) {
        return Err(invalid(Some(tag), "arguments where gram.y takes none"));
    }
    let names = s.defnames();
    let def = s.definition();
    p.kw("CREATE");
    if s.replace() {
        p.kw("OR REPLACE");
    }
    match kind {
        O::ObjectAggregate => {
            p.kw("AGGREGATE");
            expr::func_name(p, names, tag)?;
            if s.oldstyle() {
                old_aggr_definition(p, def)
            } else {
                aggr_args(p, s.args())?;
                definition(p, def, tag)
            }
        }
        O::ObjectOperator => {
            p.kw("OPERATOR");
            object::any_operator(p, names, tag)?;
            definition(p, def, tag)
        }
        O::ObjectType => {
            p.kw("TYPE");
            p.dotted(names, Class::ColId, tag)?;
            // A shell type has no definition (L6401-L6412).
            if def.is_empty() {
                Ok(())
            } else {
                definition(p, def, tag)
            }
        }
        O::ObjectTsparser | O::ObjectTsdictionary | O::ObjectTstemplate => {
            p.kw("TEXT SEARCH");
            p.kw(match kind {
                O::ObjectTsparser => "PARSER",
                O::ObjectTsdictionary => "DICTIONARY",
                _ => "TEMPLATE",
            });
            p.dotted(names, Class::ColId, tag)?;
            definition(p, def, tag)
        }
        O::ObjectTsconfiguration => {
            p.kw("TEXT SEARCH CONFIGURATION");
            p.dotted(names, Class::ColId, tag)?;
            definition(p, def, tag)
        }
        O::ObjectCollation => {
            p.kw("COLLATION");
            if s.if_not_exists() {
                p.kw("IF NOT EXISTS");
            }
            p.dotted(names, Class::ColId, tag)?;
            match collation_from(def) {
                Some(from) => {
                    p.kw("FROM");
                    p.dotted(from, Class::ColId, tag)
                }
                None => definition(p, def, tag),
            }
        }
        _ => Err(invalid(
            Some(tag),
            "an object type that DefineStmt does not create",
        )),
    }
}

/// `definition` (gram.y L6522-L6537): `(name [= value], ...)`, with one
/// element at least.
fn definition<'a>(p: &mut Printer<'a>, list: ListRef<'a>, tag: NodeTag) -> R {
    if list.is_empty() {
        return Err(invalid(Some(tag), "an empty definition"));
    }
    p.paren_list(list, Role::DefElem);
    Ok(())
}

/// What `CREATE COLLATION name FROM any_name` (gram.y L6499-L6519)
/// builds: a definition of one `from`, whose value is the name's `List`.
/// `(from = OPERATOR(...))` builds such a definition too, but of an
/// operator's name only, so FROM prints every one.
fn collation_from(list: ListRef<'_>) -> Option<ListRef<'_>> {
    match (list.len(), list.first()) {
        (1, Some(Some(NodeRef::DefElem(d))))
            if d.defname() == Some("from")
                && d.defnamespace().is_none()
                && d.defaction() == DefElemAction::DefelemUnspec =>
        {
            match d.arg() {
                Some(NodeRef::List(l)) => Some(l.items()),
                _ => None,
            }
        }
        _ => None,
    }
}

/// `old_aggr_definition` (gram.y L6548-L6564): CREATE AGGREGATE's form
/// before 8.2, `(name = value, ...)`, whose names are identifiers, not
/// keywords, and each with a value.
fn old_aggr_definition<'a>(p: &mut Printer<'a>, list: ListRef<'a>) -> R {
    let tag = NodeTag::DefElem;
    if list.is_empty() {
        return Err(invalid(Some(NodeTag::DefineStmt), "an empty definition"));
    }
    p.p(Punct::Open);
    for (i, node) in list.iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        let node = node.ok_or_else(|| invalid(Some(tag), "a NULL element of a definition"))?;
        let d = plain_def_elem(node, "an element of a definition that is not a DefElem")?;
        let arg = d.arg().ok_or_else(|| {
            invalid(
                Some(tag),
                "an option of an old-style aggregate without a value",
            )
        })?;
        p.req_name(d.defname(), tag, Class::Ident)?;
        p.op("=");
        parts::def_arg(p, arg)?;
    }
    p.p(Punct::Close);
    Ok(())
}

/// `aggr_args` (gram.y L8671-L8693): `(*)`, `(args)`, `(ORDER BY args)`
/// or `(args ORDER BY args)`, which keep the parameters, NIL for `*`, and
/// an `Integer`: -1, 0 after ORDER BY alone, or how many come before
/// ORDER BY (makeOrderedSetArgs, L18985-L19018).
fn aggr_args<'a>(p: &mut Printer<'a>, args: ListRef<'a>) -> R {
    let tag = NodeTag::DefineStmt;
    let bad = || {
        invalid(
            Some(tag),
            "an aggregate's arguments that aggr_args does not build",
        )
    };
    let (params, n) = match (args.len(), args.get(0), args.get(1)) {
        (2, Some(params), Some(Some(NodeRef::Integer(n)))) => (params, n.ival()),
        _ => return Err(bad()),
    };
    let params = match params {
        None => None,
        Some(NodeRef::List(l)) if !l.items().is_empty() => Some(l.items()),
        Some(_) => return Err(bad()),
    };
    p.p(Punct::Call);
    match (params, n) {
        (None, -1) => p.p(Punct::Star),
        (Some(params), -1) => aggr_arg_list(p, params, 0, params.len())?,
        (Some(params), 0) => {
            p.kw("ORDER BY");
            aggr_arg_list(p, params, 0, params.len())?;
        }
        (Some(params), n) => {
            let direct = usize::try_from(n)
                .ok()
                .filter(|&n| n <= params.len())
                .ok_or_else(bad)?;
            let last = match direct.checked_sub(1).and_then(|i| params.get(i)) {
                Some(Some(NodeRef::FunctionParameter(f))) => f,
                _ => return Err(bad()),
            };
            let variadic = last.mode() == Mode::FuncParamVariadic;
            aggr_arg_list(p, params, 0, direct)?;
            p.kw("ORDER BY");
            match (variadic, direct < params.len()) {
                (false, true) => aggr_arg_list(p, params, direct, params.len())?,
                // The argument that makeOrderedSetArgs dropped, of the
                // type that it compared.
                (true, false) => {
                    let t = last.arg_type().ok_or_else(bad)?;
                    p.kw("VARIADIC");
                    p.node(NodeRef::TypeName(t), Role::Type);
                }
                (true, true) => {
                    return Err(invalid(
                        Some(tag),
                        "arguments after ORDER BY that makeOrderedSetArgs drops",
                    ));
                }
                (false, false) => {
                    return Err(invalid(
                        Some(tag),
                        "an ordered-set aggregate without arguments after ORDER BY",
                    ));
                }
            }
        }
        (None, _) => return Err(bad()),
    }
    p.p(Punct::Close);
    Ok(())
}

/// The parameters `from..to`, commas between them (`aggr_args_list`,
/// gram.y L8690-L8693).
fn aggr_arg_list<'a>(p: &mut Printer<'a>, params: ListRef<'a>, from: usize, to: usize) -> R {
    for (i, node) in params.iter().enumerate().take(to).skip(from) {
        if i > from {
            p.p(Punct::Comma);
        }
        object::func_arg(p, node, Param::Aggregate)?;
    }
    Ok(())
}

/// `CREATE TYPE any_name AS (columns)` (gram.y L6413-L6421): a
/// `RangeVar` that makeRangeVarFromAnyName (L19330-L19365) makes of the
/// name with `makeNode`, so that `inh` stays false, and the columns of
/// `OptTableFuncElementList` (L14095-L14130), which may be none.
pub(crate) fn composite_type_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CompositeTypeStmt>) -> R {
    let tag = NodeTag::RangeVar;
    let rel = s.typevar().ok_or_else(|| {
        invalid(
            Some(NodeTag::CompositeTypeStmt),
            "a composite type without a name",
        )
    })?;
    let node: RangeVar = raw(p.ast, rel.id().node(), tag)?;
    let gram = RangeVar {
        catalogname: node.catalogname,
        schemaname: node.schemaname,
        relname: node.relname,
        relpersistence: PERMANENT,
        location: node.location,
        ..Default::default()
    };
    built(
        &node,
        &gram,
        tag,
        "a type's name with what makeRangeVarFromAnyName does not set",
    )?;
    p.kw("CREATE TYPE");
    select::qualified_name(p, rel)?;
    p.kw("AS");
    p.paren_list(s.coldeflist(), Role::ColDef);
    Ok(())
}

/// `CREATE TYPE any_name AS ENUM (labels)` (gram.y L6422-L6429, with
/// `opt_enum_val_list`, L6566-L6575): string constants, or none.
pub(crate) fn create_enum_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateEnumStmt>) -> R {
    let tag = NodeTag::CreateEnumStmt;
    p.kw("CREATE TYPE");
    p.dotted(s.type_name(), Class::ColId, tag)?;
    p.kw("AS ENUM");
    p.p(Punct::Open);
    for (i, label) in s.vals().iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        let Some(NodeRef::String(label)) = label else {
            return Err(invalid(Some(tag), "an enum's label that is not a String"));
        };
        p.string(label.sval());
    }
    p.p(Punct::Close);
    Ok(())
}

/// `CREATE TYPE any_name AS RANGE definition` (gram.y L6430-L6437).
pub(crate) fn create_range_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateRangeStmt>) -> R {
    let tag = NodeTag::CreateRangeStmt;
    p.kw("CREATE TYPE");
    p.dotted(s.type_name(), Class::ColId, tag)?;
    p.kw("AS RANGE");
    definition(p, s.params(), tag)
}

/// ALTER TYPE's ADD VALUE and RENAME VALUE (`AlterEnumStmt`, gram.y
/// L6583-L6659): ADD VALUE without BEFORE sets `newValIsAfter`, and
/// RENAME VALUE sets no more than the two labels.
pub(crate) fn alter_enum_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterEnumStmt>) -> R {
    let tag = NodeTag::AlterEnumStmt;
    let new = s
        .new_val()
        .ok_or_else(|| invalid(Some(tag), "an enum's change without a new label"))?;
    p.kw("ALTER TYPE");
    p.dotted(s.type_name(), Class::ColId, tag)?;
    match (
        s.old_val(),
        s.new_val_neighbor(),
        s.new_val_is_after(),
        s.skip_if_new_val_exists(),
    ) {
        (Some(old), None, false, false) => {
            p.kw("RENAME VALUE");
            p.string(old);
            p.kw("TO");
            p.string(new);
        }
        (None, neighbor, after, skip) => {
            p.kw("ADD VALUE");
            if skip {
                p.kw("IF NOT EXISTS");
            }
            p.string(new);
            match (neighbor, after) {
                (None, true) => {}
                (Some(neighbor), after) => {
                    p.kw(if after { "AFTER" } else { "BEFORE" });
                    p.string(neighbor);
                }
                (None, false) => {
                    return Err(invalid(
                        Some(tag),
                        "ADD VALUE that is neither AFTER a label nor at the end",
                    ));
                }
            }
        }
        (Some(_), ..) => {
            return Err(invalid(
                Some(tag),
                "RENAME VALUE with what only ADD VALUE sets",
            ));
        }
    }
    Ok(())
}

/// `ALTER TYPE any_name SET (options)` (`AlterTypeStmt`, gram.y
/// L10381-L10390).
pub(crate) fn alter_type_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterTypeStmt>) -> R {
    let tag = NodeTag::AlterTypeStmt;
    p.kw("ALTER TYPE");
    p.dotted(s.type_name(), Class::ColId, tag)?;
    p.kw("SET");
    operator_def_list(p, s.options(), tag)
}

/// `ALTER OPERATOR op (types) SET (options)` (`AlterOperatorStmt`,
/// gram.y L10341-L10350).
pub(crate) fn alter_operator_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterOperatorStmt>) -> R {
    let tag = NodeTag::AlterOperatorStmt;
    let o = s
        .opername()
        .ok_or_else(|| invalid(Some(tag), "ALTER OPERATOR without an operator"))?;
    p.kw("ALTER OPERATOR");
    object::operator_with_argtypes(p, o)?;
    p.kw("SET");
    operator_def_list(p, s.options(), tag)
}

/// `operator_def_list` (gram.y L10352-L10371): `(name = value, ...)`.
/// `name = NONE` and `name` alone both give a `DefElem` without a value,
/// which prints as the first; a value prints as `def_arg` prints it,
/// which takes everything that `operator_def_arg` does.
fn operator_def_list<'a>(p: &mut Printer<'a>, list: ListRef<'a>, tag: NodeTag) -> R {
    if list.is_empty() {
        return Err(invalid(Some(tag), "SET without options"));
    }
    p.p(Punct::Open);
    for (i, node) in list.iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        let node =
            node.ok_or_else(|| invalid(Some(NodeTag::DefElem), "a NULL element of a definition"))?;
        let d = plain_def_elem(node, "an option that is not a DefElem")?;
        p.req_name(d.defname(), NodeTag::DefElem, Class::ColLabel)?;
        p.op("=");
        match d.arg() {
            None => p.kw("NONE"),
            Some(arg) => parts::def_arg(p, arg)?,
        }
    }
    p.p(Punct::Close);
    Ok(())
}

/// `CREATE DOMAIN any_name AS Typename [COLLATE x] [constraints]`
/// (`CreateDomainStmt`, gram.y L11617-L11628). SplitColQualList
/// (L19405-L19439) keeps the COLLATE clause apart from the constraints,
/// wherever it stood among them; the constraints are a column's.
pub(crate) fn create_domain_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateDomainStmt>) -> R {
    let tag = NodeTag::CreateDomainStmt;
    let t = s
        .type_name()
        .ok_or_else(|| invalid(Some(tag), "a domain without a type"))?;
    p.kw("CREATE DOMAIN");
    p.dotted(s.domainname(), Class::ColId, tag)?;
    p.kw("AS");
    typename(p, t)?;
    if let Some(coll) = s.coll_clause() {
        if coll.arg().is_some() {
            return Err(invalid(
                Some(NodeTag::CollateClause),
                "a domain's COLLATE with an argument",
            ));
        }
        p.kw("COLLATE");
        p.dotted(coll.collname(), Class::ColId, NodeTag::CollateClause)?;
    }
    p.list(s.constraints(), Sep::Nothing, Role::ColConstraint);
    Ok(())
}

/// ALTER DOMAIN (`AlterDomainStmt`, gram.y L11630-L11703), whose
/// command is a letter, which PostgreSQL 19 names (`AlterDomainType`):
/// `T` sets or drops the default, `N` and `O` drop and set NOT NULL, `C`
/// adds a constraint, `X` drops one and `V` validates one.
pub(crate) fn alter_domain_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterDomainStmt>) -> R {
    let tag = NodeTag::AlterDomainStmt;
    let node: AlterDomainStmt = raw(p.ast, s.id().node(), tag)?;
    let base = AlterDomainStmt {
        subtype: node.subtype,
        type_name: node.type_name,
        ..Default::default()
    };
    let command = subtype(s);
    let gram = match command {
        b'T' | b'C' => AlterDomainStmt {
            def: node.def,
            ..base
        },
        b'N' | b'O' => base,
        b'X' => AlterDomainStmt {
            name: node.name,
            behavior: node.behavior,
            missing_ok: node.missing_ok,
            ..base
        },
        b'V' => AlterDomainStmt {
            name: node.name,
            ..base
        },
        _ => {
            return Err(invalid(
                Some(tag),
                "a command that ALTER DOMAIN does not have",
            ));
        }
    };
    built(
        &node,
        &gram,
        tag,
        "an ALTER DOMAIN with what its command does not set",
    )?;
    p.kw("ALTER DOMAIN");
    p.dotted(s.type_name(), Class::ColId, tag)?;
    match command {
        // `alter_column_default` (L3010-L3013).
        b'T' => match s.def() {
            Some(e) => {
                p.kw("SET DEFAULT");
                p.node(e, Role::Expr(Ex::TOP));
            }
            None => p.kw("DROP DEFAULT"),
        },
        b'N' => p.kw("DROP NOT NULL"),
        b'O' => p.kw("SET NOT NULL"),
        b'C' => {
            p.kw("ADD");
            domain_constraint(p, s.def())?;
        }
        b'X' => {
            p.kw("DROP CONSTRAINT");
            parts::if_exists(p, s.missing_ok());
            p.req_name(s.name(), tag, Class::ColId)?;
            drop_behavior(p, s.behavior());
        }
        _ => {
            p.kw("VALIDATE CONSTRAINT");
            p.req_name(s.name(), tag, Class::ColId)?;
        }
    }
    Ok(())
}

/// The letter of an ALTER DOMAIN's command.
#[cfg(feature = "pg18")]
fn subtype(s: View<'_, AlterDomainStmt>) -> u8 {
    s.subtype()
}

/// The letter of an ALTER DOMAIN's command, the value of its
/// `AlterDomainType` (parsenodes.h L2545-L2553 at REL_19_0).
#[cfg(not(feature = "pg18"))]
fn subtype(s: View<'_, AlterDomainStmt>) -> u8 {
    u8::try_from(s.subtype() as i32).unwrap_or(0)
}

/// `DomainConstraint` (gram.y L4363-L4405): `[CONSTRAINT name]`, then
/// CHECK, which keeps NOT VALID and NO INHERIT of its attributes, or NOT
/// NULL, which keeps none and whose key is `value`. NOT DEFERRABLE and
/// INITIALLY IMMEDIATE set nothing, and the other attributes raise an
/// error (processCASbits, L19446-L19547).
fn domain_constraint<'a>(p: &mut Printer<'a>, node: Option<NodeRef<'a>>) -> R {
    let tag = NodeTag::Constraint;
    let Some(NodeRef::Constraint(c)) = node else {
        return Err(invalid(Some(tag), "ADD without a Constraint"));
    };
    let n: Constraint = raw(p.ast, c.id().node(), tag)?;
    let base = Constraint {
        contype: n.contype,
        conname: n.conname,
        location: n.location,
        ..Default::default()
    };
    let gram = match n.contype {
        ConstrType::ConstrCheck => Constraint {
            raw_expr: n.raw_expr,
            skip_validation: n.skip_validation,
            is_no_inherit: n.is_no_inherit,
            is_enforced: true,
            initially_valid: !n.skip_validation,
            ..base
        },
        ConstrType::ConstrNotnull => Constraint {
            keys: n.keys,
            initially_valid: true,
            ..base
        },
        _ => {
            return Err(invalid(
                Some(tag),
                "a domain's constraint that is neither CHECK nor NOT NULL",
            ));
        }
    };
    built(
        &n,
        &gram,
        tag,
        "a domain's constraint with what DomainConstraintElem does not set",
    )?;
    table::conname(p, c.conname())?;
    if n.contype == ConstrType::ConstrCheck {
        table::check(p, c.raw_expr())?;
        table::no_inherit(p, c.is_no_inherit());
        if c.skip_validation() {
            p.kw("NOT VALID");
        }
    } else {
        let keys = c.keys();
        if !matches!(
            (keys.len(), keys.first()),
            (1, Some(Some(NodeRef::String(k)))) if k.sval() == "value"
        ) {
            return Err(invalid(
                Some(tag),
                "a domain's NOT NULL whose key is not value",
            ));
        }
        p.kw("NOT NULL");
    }
    Ok(())
}

/// `ALTER TEXT SEARCH DICTIONARY any_name definition`
/// (`AlterTSDictionaryStmt`, gram.y L11716-L11725).
pub(crate) fn alter_ts_dictionary_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, AlterTsDictionaryStmt>,
) -> R {
    let tag = NodeTag::AlterTsdictionaryStmt;
    p.kw("ALTER TEXT SEARCH DICTIONARY");
    p.dotted(s.dictname(), Class::ColId, tag)?;
    definition(p, s.options(), tag)
}

/// `ALTER TEXT SEARCH CONFIGURATION any_name` and a change to its
/// mappings (`AlterTSConfigurationStmt`, gram.y L11727-L11796). Each
/// form sets its kind and its own fields, and `any_with` is WITH or the
/// WITH_LA that the filter makes of WITH before TIME or ORDINALITY:
///
/// ```text
///   ADD MAPPING FOR tokens WITH dicts               ADD_MAPPING
///   ALTER MAPPING FOR tokens WITH dicts             ALTER_MAPPING_FOR_TOKEN, override
///   ALTER MAPPING REPLACE old WITH new              REPLACE_DICT, replace
///   ALTER MAPPING FOR tokens REPLACE old WITH new   REPLACE_DICT_FOR_TOKEN, replace
///   DROP MAPPING [IF EXISTS] FOR tokens             DROP_MAPPING, missing_ok
/// ```
pub(crate) fn alter_ts_configuration_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, AlterTsConfigurationStmt>,
) -> R {
    use AlterTsConfigType as K;
    let tag = NodeTag::AlterTsconfigurationStmt;
    let node: AlterTsConfigurationStmt = raw(p.ast, s.id().node(), tag)?;
    let base = AlterTsConfigurationStmt {
        kind: node.kind,
        cfgname: node.cfgname,
        tokentype: node.tokentype,
        ..Default::default()
    };
    let gram = match node.kind {
        K::AlterTsconfigAddMapping => AlterTsConfigurationStmt {
            dicts: node.dicts,
            ..base
        },
        K::AlterTsconfigAlterMappingForToken => AlterTsConfigurationStmt {
            dicts: node.dicts,
            r#override: true,
            ..base
        },
        K::AlterTsconfigReplaceDict | K::AlterTsconfigReplaceDictForToken => {
            AlterTsConfigurationStmt {
                dicts: node.dicts,
                replace: true,
                ..base
            }
        }
        K::AlterTsconfigDropMapping => AlterTsConfigurationStmt {
            missing_ok: node.missing_ok,
            ..base
        },
    };
    built(
        &node,
        &gram,
        tag,
        "a change of mappings with what its kind does not set",
    )?;
    // Every form names tokens (`name_list`, L17320-L17324) but REPLACE
    // without FOR.
    let tokens = s.tokentype();
    let for_tokens = node.kind != K::AlterTsconfigReplaceDict;
    if tokens.is_empty() == for_tokens {
        return Err(invalid(
            Some(tag),
            "tokens where the form takes none, or none where it takes them",
        ));
    }
    p.kw("ALTER TEXT SEARCH CONFIGURATION");
    p.dotted(s.cfgname(), Class::ColId, tag)?;
    match node.kind {
        K::AlterTsconfigAddMapping => p.kw("ADD MAPPING"),
        K::AlterTsconfigDropMapping => {
            p.kw("DROP MAPPING");
            parts::if_exists(p, s.missing_ok());
        }
        _ => p.kw("ALTER MAPPING"),
    }
    if for_tokens {
        p.kw("FOR");
        p.list(tokens, Sep::Comma, Role::Name(Class::ColId));
    }
    let dicts = s.dicts();
    match node.kind {
        K::AlterTsconfigAddMapping | K::AlterTsconfigAlterMappingForToken => {
            // `any_name_list` (L7099-L7102): one name at least.
            if dicts.is_empty() {
                return Err(invalid(Some(tag), "a mapping without dictionaries"));
            }
            p.kw("WITH");
            for (i, d) in dicts.iter().enumerate() {
                if i > 0 {
                    p.p(Punct::Comma);
                }
                dictionary(p, d, tag)?;
            }
        }
        K::AlterTsconfigReplaceDict | K::AlterTsconfigReplaceDictForToken => {
            // `list_make2($old, $new)`.
            let (2, Some(old), Some(new)) = (dicts.len(), dicts.get(0), dicts.get(1)) else {
                return Err(invalid(
                    Some(tag),
                    "REPLACE without a dictionary to replace and one to put in its place",
                ));
            };
            p.kw("REPLACE");
            dictionary(p, old, tag)?;
            p.kw("WITH");
            dictionary(p, new, tag)?;
        }
        K::AlterTsconfigDropMapping => {}
    }
    Ok(())
}

/// A dictionary's name: an `any_name` (gram.y L7104-L7112), a `List` of
/// its own in the list of dictionaries.
fn dictionary<'a>(p: &mut Printer<'a>, node: Option<NodeRef<'a>>, tag: NodeTag) -> R {
    match node {
        Some(NodeRef::List(l)) => p.dotted(l.items(), Class::ColId, tag),
        _ => Err(invalid(Some(tag), "a dictionary's name that is not a List")),
    }
}

/// `ALTER COLLATION any_name REFRESH VERSION` (`AlterCollationStmt`,
/// gram.y L11576-L11583).
pub(crate) fn alter_collation_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterCollationStmt>) -> R {
    p.kw("ALTER COLLATION");
    p.dotted(s.collname(), Class::ColId, NodeTag::AlterCollationStmt)?;
    p.kw("REFRESH VERSION");
    Ok(())
}
