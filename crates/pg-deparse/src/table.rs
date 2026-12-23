//! Table DDL (the `table_ddl` class of `pg-difftest check`): CREATE
//! TABLE and CREATE FOREIGN TABLE, CREATE TABLE AS and CREATE
//! MATERIALIZED VIEW, CREATE INDEX, ALTER TABLE with the statements that
//! take its commands (ALTER INDEX, SEQUENCE, VIEW, MATERIALIZED VIEW,
//! FOREIGN TABLE and TYPE), and ALTER ... ALL IN TABLESPACE.
//!
//! gram.y builds these nodes with `makeNode`, which zeroes them, and sets
//! some fields. A printer compares each node with what the rule that it
//! prints builds from the same values, every other field zero, and
//! refuses one that differs: no text gives that tree back.
//!
//! ```text
//!   Constraint{CHECK, raw_expr: e, is_enforced, skip_validation, ...}
//!     == Constraint{CHECK, raw_expr: e, is_enforced, skip_validation,
//!                   initially_valid: !skip_validation, ..zero}
//!     ?  CHECK (e) [NOT ENFORCED | NOT VALID] [NO INHERIT]
//!     :  refused
//! ```

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{
    Ast, ColumnDef, ConstrType, Constraint, CreateForeignTableStmt, CreateStmt, CreateTableAsStmt,
    ExecuteStmt, FKCONSTR_ACTION_CASCADE, FKCONSTR_ACTION_NOACTION, FKCONSTR_ACTION_RESTRICT,
    FKCONSTR_ACTION_SETDEFAULT, FKCONSTR_ACTION_SETNULL, FKCONSTR_MATCH_FULL,
    FKCONSTR_MATCH_SIMPLE, Id, IndexStmt, IntoClause, NodeId, NodeKind, NodeTag, ObjectType,
    OnCommitAction, PartitionBoundSpec, PartitionSpec, PartitionStrategy, RangeVar,
    TableLikeClause, TableLikeOption, TypeName,
};
use pg_parser::actions::support::{
    ATTRIBUTE_GENERATED_STORED, ATTRIBUTE_GENERATED_VIRTUAL, ATTRIBUTE_IDENTITY_ALWAYS,
    ATTRIBUTE_IDENTITY_BY_DEFAULT, DEFAULT_INDEX_TYPE,
};

use crate::DeparseError;
use crate::expr;
use crate::machine::{Printer, R, Role, Sel, Sep, invalid};
use crate::out::{Class, Punct};
use crate::parts;
use crate::prec::Ex;
use crate::select::{self, PERMANENT, TEMP, UNLOGGED};

/// The node `id`'s own struct, which the printers compare with what
/// gram.y builds.
fn raw<T: NodeKind + Copy>(ast: &Ast, id: NodeId, tag: NodeTag) -> Result<T, DeparseError> {
    ast.try_get::<T>(id)
        .copied()
        .ok_or_else(|| invalid(Some(tag), "a node that the tree does not hold"))
}

/// `node` is what gram.y builds, or the error says what is not.
fn built<T: PartialEq>(node: &T, gram: &T, tag: NodeTag, what: &'static str) -> R {
    if node == gram {
        Ok(())
    } else {
        Err(invalid(Some(tag), what))
    }
}

/// A view of a child that a struct embedded in a node names by id: a
/// foreign table's `CreateStmt`.
fn child<T: NodeKind>(
    ast: &Ast,
    id: Option<Id<T>>,
    tag: NodeTag,
) -> Result<Option<View<'_, T>>, DeparseError> {
    match id {
        None => Ok(None),
        Some(id) => View::new(ast, id)
            .map(Some)
            .ok_or_else(|| invalid(Some(tag), "a child that the tree does not hold")),
    }
}

/// A `Typename` (gram.y L14459-L14493), which takes no `%TYPE`: only
/// `func_type` does.
fn typename<'a>(p: &mut Printer<'a>, t: View<'a, TypeName>) -> R {
    if t.pct_type() {
        return Err(invalid(
            Some(NodeTag::TypeName),
            "%TYPE where gram.y takes a Typename",
        ));
    }
    p.node(NodeRef::TypeName(t), Role::Type);
    Ok(())
}

/// A table that the statement creates: `qualified_name` (gram.y
/// L17309-L17318), whose `RangeVar` OptTemp's persistence is the only
/// field that the statement sets. `persistence` lists the ones that the
/// statement's rule takes besides permanent.
fn created<'a>(p: &mut Printer<'a>, rel: View<'a, RangeVar>, persistence: &[u8]) -> R {
    let tag = NodeTag::RangeVar;
    if !rel.inh() || rel.alias().is_some() {
        return Err(invalid(Some(tag), "a created table with ONLY or an alias"));
    }
    match rel.relpersistence() {
        PERMANENT => {}
        r if !persistence.contains(&r) => {
            return Err(invalid(
                Some(tag),
                "a persistence that the statement's rule does not give",
            ));
        }
        TEMP => p.kw("TEMPORARY"),
        _ => p.kw("UNLOGGED"),
    }
    Ok(())
}

/// `relation_expr` (gram.y L13922-L13958) where no alias may follow:
/// `[ONLY] qualified_name`.
fn relation_expr<'a>(p: &mut Printer<'a>, rel: View<'a, RangeVar>) -> R {
    if rel.relpersistence() != PERMANENT || rel.alias().is_some() {
        return Err(invalid(
            Some(NodeTag::RangeVar),
            "a table name with a persistence or an alias",
        ));
    }
    if !rel.inh() {
        p.kw("ONLY");
    }
    select::qualified_name(p, rel)
}

/// A `TypeName` that `makeTypeNameFromNameList` built from `any_name`
/// (gram.y L7104-L7112; makefuncs.c L530-L540): `OF type`.
fn any_name_type<'a>(p: &mut Printer<'a>, t: View<'a, TypeName>) -> R {
    let tag = NodeTag::TypeName;
    let node: TypeName = raw(p.ast, t.id().node(), tag)?;
    let gram = TypeName {
        names: node.names,
        typemod: -1,
        location: node.location,
        ..Default::default()
    };
    built(&node, &gram, tag, "a type of OF with more than a name")?;
    p.dotted(t.names(), Class::ColId, tag)
}

// CREATE TABLE and CREATE FOREIGN TABLE.

/// What CREATE TABLE and CREATE FOREIGN TABLE share after `TABLE`.
struct Head<'a> {
    rel: View<'a, RangeVar>,
    if_not_exists: bool,
    elts: ListRef<'a>,
    inh: ListRef<'a>,
    bound: Option<View<'a, PartitionBoundSpec>>,
    of: Option<View<'a, TypeName>>,
}

/// `[IF NOT EXISTS] name`, then the columns of one of the three forms:
/// `(elements) [INHERITS (...)]`, `OF type [(elements)]` or
/// `PARTITION OF parent [(elements)] bound` (gram.y L3612-L3736,
/// L5669-L5756).
fn head<'a>(p: &mut Printer<'a>, h: Head<'a>) -> R {
    let tag = NodeTag::CreateStmt;
    if h.if_not_exists {
        p.kw("IF NOT EXISTS");
    }
    select::qualified_name(p, h.rel)?;
    match (h.bound, h.of) {
        (None, None) => {
            p.paren_list(h.elts, Role::TableElement);
            if !h.inh.is_empty() {
                p.kw("INHERITS");
                p.paren_list(h.inh, Role::Rel);
            }
        }
        (None, Some(of)) => {
            if !h.inh.is_empty() {
                return Err(invalid(Some(tag), "a typed table that inherits"));
            }
            p.kw("OF");
            any_name_type(p, of)?;
            typed_elements(p, h.elts);
        }
        (Some(bound), None) => {
            let parent = match (h.inh.len(), h.inh.first()) {
                (1, Some(Some(parent))) => parent,
                _ => {
                    return Err(invalid(Some(tag), "a partition without exactly one parent"));
                }
            };
            p.kw("PARTITION OF");
            p.node(parent, Role::Rel);
            typed_elements(p, h.elts);
            partition_bound(p, bound)?;
        }
        (Some(_), Some(_)) => {
            return Err(invalid(Some(tag), "a partition of a typed table"));
        }
    }
    Ok(())
}

/// `OptTypedTableElementList` (gram.y L3776-L3779): nothing, or
/// `(elements)`.
fn typed_elements<'a>(p: &mut Printer<'a>, elts: ListRef<'a>) {
    if !elts.is_empty() {
        p.paren_list(elts, Role::TypedTableElement);
    }
}

/// CREATE TABLE (`CreateStmt`, gram.y L3612-L3736).
pub(crate) fn create_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateStmt>) -> R {
    let tag = NodeTag::CreateStmt;
    // Every field but these two comes from the statement's text.
    if !s.constraints().is_empty() || !s.nnconstraints().is_empty() {
        return Err(invalid(
            Some(tag),
            "constraints apart from the table's elements",
        ));
    }
    let rel = s
        .relation()
        .ok_or_else(|| invalid(Some(tag), "CREATE TABLE without a table"))?;
    p.kw("CREATE");
    created(p, rel, &[TEMP, UNLOGGED])?;
    p.kw("TABLE");
    head(
        p,
        Head {
            rel,
            if_not_exists: s.if_not_exists(),
            elts: s.table_elts(),
            inh: s.inh_relations(),
            bound: s.partbound(),
            of: s.of_typename(),
        },
    )?;
    if let Some(spec) = s.partspec() {
        partition_spec(p, spec)?;
    }
    access_method(p, s.access_method())?;
    with_reloptions(p, s.options());
    on_commit(p, s.oncommit());
    tablespace(p, s.tablespacename())
}

/// CREATE FOREIGN TABLE (`CreateForeignTableStmt`, gram.y L5669-L5756):
/// a `CreateStmt` with the fields that its rule sets, then `SERVER` and
/// the options.
pub(crate) fn create_foreign_table_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, CreateForeignTableStmt>,
) -> R {
    let tag = NodeTag::CreateForeignTableStmt;
    let base = s.base_stmt();
    let gram = CreateStmt {
        relation: base.relation,
        table_elts: base.table_elts,
        inh_relations: base.inh_relations,
        partbound: base.partbound,
        if_not_exists: base.if_not_exists,
        ..Default::default()
    };
    built(
        base,
        &gram,
        tag,
        "a foreign table with clauses that only CREATE TABLE takes",
    )?;
    let ast = p.ast;
    let rel = child(ast, base.relation, tag)?
        .ok_or_else(|| invalid(Some(tag), "CREATE FOREIGN TABLE without a table"))?;
    p.kw("CREATE FOREIGN TABLE");
    created(p, rel, &[])?;
    head(
        p,
        Head {
            rel,
            if_not_exists: base.if_not_exists,
            elts: ListRef::new(ast, base.table_elts),
            inh: ListRef::new(ast, base.inh_relations),
            bound: child(ast, base.partbound, tag)?,
            of: None,
        },
    )?;
    p.kw("SERVER");
    p.req_name(s.servername(), tag, Class::ColId)?;
    generic_options(p, s.options());
    Ok(())
}

/// `table_access_method_clause` (gram.y L4662-L4665): `USING name`.
fn access_method<'a>(p: &mut Printer<'a>, am: Option<&'a str>) -> R {
    if let Some(am) = am {
        p.kw("USING");
        p.name(am, Class::ColId)?;
    }
    Ok(())
}

/// `OptWith` and `opt_reloptions` (gram.y L4668-L4672, L3072-L3074):
/// `WITH (options)`. `WITHOUT OIDS` gives no options, as nothing does.
fn with_reloptions<'a>(p: &mut Printer<'a>, options: ListRef<'a>) {
    if !options.is_empty() {
        p.kw("WITH");
        parts::reloptions(p, options);
    }
}

/// `OnCommitOption` (gram.y L4674-L4678).
fn on_commit(p: &mut Printer<'_>, on: OnCommitAction) {
    match on {
        OnCommitAction::OncommitNoop => {}
        OnCommitAction::OncommitPreserveRows => p.kw("ON COMMIT PRESERVE ROWS"),
        OnCommitAction::OncommitDeleteRows => p.kw("ON COMMIT DELETE ROWS"),
        OnCommitAction::OncommitDrop => p.kw("ON COMMIT DROP"),
    }
}

/// `OptTableSpace` (gram.y L4680-L4682): `TABLESPACE name`.
fn tablespace<'a>(p: &mut Printer<'a>, ts: Option<&'a str>) -> R {
    if let Some(ts) = ts {
        p.kw("TABLESPACE");
        p.name(ts, Class::ColId)?;
    }
    Ok(())
}

/// `create_generic_options` (gram.y L5506-L5509): `OPTIONS (name
/// 'value', ...)`.
fn generic_options<'a>(p: &mut Printer<'a>, options: ListRef<'a>) {
    if !options.is_empty() {
        p.kw("OPTIONS");
        p.paren_list(options, Role::GenericOption);
    }
}

/// An element of CREATE TABLE's list (`TableElement`, gram.y
/// L3803-L3807): a column, LIKE, or a table constraint.
pub(crate) fn table_element<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    match node {
        NodeRef::ColumnDef(c) => column_def(p, c),
        NodeRef::TableLikeClause(l) => like(p, l),
        NodeRef::Constraint(c) => table_constraint(p, c),
        _ => Err(invalid(
            Some(node.tag()),
            "a table element that is no column, LIKE or constraint",
        )),
    }
}

/// An element of a typed table's or a partition's list
/// (`TypedTableElement`, gram.y L3809-L3812): a column's options, or a
/// table constraint.
pub(crate) fn typed_table_element<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    match node {
        NodeRef::ColumnDef(c) => column_options(p, c),
        NodeRef::Constraint(c) => table_constraint(p, c),
        _ => Err(invalid(
            Some(node.tag()),
            "a typed table's element that is no column or constraint",
        )),
    }
}

/// `columnDef` (gram.y L3814-L3836): `name type [STORAGE s]
/// [COMPRESSION c] [OPTIONS (...)] [COLLATE x] [constraints]`.
/// SplitColQualList (gram.y L19405-L19439) keeps the COLLATE clause apart
/// from the constraints, wherever it stood among them.
fn column_def<'a>(p: &mut Printer<'a>, c: View<'a, ColumnDef>) -> R {
    let tag = NodeTag::ColumnDef;
    let node: ColumnDef = raw(p.ast, c.id().node(), tag)?;
    let gram = ColumnDef {
        colname: node.colname,
        type_name: node.type_name,
        storage_name: node.storage_name,
        compression: node.compression,
        is_local: true,
        fdwoptions: node.fdwoptions,
        constraints: node.constraints,
        coll_clause: node.coll_clause,
        location: node.location,
        ..Default::default()
    };
    built(
        &node,
        &gram,
        tag,
        "a column with what columnDef does not set",
    )?;
    p.req_name(c.colname(), tag, Class::ColId)?;
    let ty = c
        .type_name()
        .ok_or_else(|| invalid(Some(tag), "a column without a type"))?;
    typename(p, ty)?;
    if let Some(s) = c.storage_name() {
        p.kw("STORAGE");
        default_or_name(p, s)?;
    }
    if let Some(m) = c.compression() {
        p.kw("COMPRESSION");
        default_or_name(p, m)?;
    }
    generic_options(p, c.fdwoptions());
    column_quals(p, c)
}

/// `columnOptions` (gram.y L3838-L3876): a typed table's or a
/// partition's column, `name [COLLATE x] [constraints]`. `WITH OPTIONS`
/// adds nothing to the tree.
fn column_options<'a>(p: &mut Printer<'a>, c: View<'a, ColumnDef>) -> R {
    let tag = NodeTag::ColumnDef;
    let node: ColumnDef = raw(p.ast, c.id().node(), tag)?;
    let gram = ColumnDef {
        colname: node.colname,
        is_local: true,
        constraints: node.constraints,
        coll_clause: node.coll_clause,
        location: node.location,
        ..Default::default()
    };
    built(
        &node,
        &gram,
        tag,
        "a typed table's column with what columnOptions does not set",
    )?;
    p.req_name(c.colname(), tag, Class::ColId)?;
    column_quals(p, c)
}

/// A column's COLLATE clause and its constraints (`ColQualList`, gram.y
/// L3898-L3901).
fn column_quals<'a>(p: &mut Printer<'a>, c: View<'a, ColumnDef>) -> R {
    if let Some(coll) = c.coll_clause() {
        if coll.arg().is_some() {
            return Err(invalid(
                Some(NodeTag::CollateClause),
                "a column's COLLATE with an argument",
            ));
        }
        p.kw("COLLATE");
        p.dotted(coll.collname(), Class::ColId, NodeTag::CollateClause)?;
    }
    p.list(c.constraints(), Sep::Nothing, Role::ColConstraint);
    Ok(())
}

/// `column_storage` and `column_compression` (gram.y L3878-L3891): a
/// name, or DEFAULT, which gives the name `default`.
fn default_or_name<'a>(p: &mut Printer<'a>, name: &'a str) -> R {
    if name == "default" {
        p.kw("DEFAULT");
        Ok(())
    } else {
        p.name(name, Class::ColId)
    }
}

/// `TableLikeClause` (gram.y L4154-L4183): `LIKE table` and the options,
/// whose bits INCLUDING sets and EXCLUDING clears. ALL sets every bit
/// that an `int` has, so the bits above the nine options are all set or
/// all clear: `INCLUDING` each option, or `INCLUDING ALL` and
/// `EXCLUDING` each option that is clear.
fn like<'a>(p: &mut Printer<'a>, l: View<'a, TableLikeClause>) -> R {
    let tag = NodeTag::TableLikeClause;
    const OPTIONS: [(TableLikeOption, &str); 9] = [
        (TableLikeOption::CreateTableLikeComments, "COMMENTS"),
        (TableLikeOption::CreateTableLikeCompression, "COMPRESSION"),
        (TableLikeOption::CreateTableLikeConstraints, "CONSTRAINTS"),
        (TableLikeOption::CreateTableLikeDefaults, "DEFAULTS"),
        (TableLikeOption::CreateTableLikeGenerated, "GENERATED"),
        (TableLikeOption::CreateTableLikeIdentity, "IDENTITY"),
        (TableLikeOption::CreateTableLikeIndexes, "INDEXES"),
        (TableLikeOption::CreateTableLikeStatistics, "STATISTICS"),
        (TableLikeOption::CreateTableLikeStorage, "STORAGE"),
    ];
    let all = TableLikeOption::CreateTableLikeAll as u32;
    let known = OPTIONS.iter().fold(0, |bits, &(o, _)| bits | o as u32);
    if l.relation_oid() != 0 {
        return Err(invalid(Some(tag), "a LIKE with a relation's OID"));
    }
    let rel = l
        .relation()
        .ok_or_else(|| invalid(Some(tag), "LIKE without a table"))?;
    p.kw("LIKE");
    p.node(NodeRef::RangeVar(rel), Role::Rel);
    let options = l.options();
    let rest = options & !known;
    if rest == 0 {
        for (o, word) in OPTIONS {
            if options & o as u32 != 0 {
                p.kw("INCLUDING");
                p.kw(word);
            }
        }
    } else if rest == all & !known {
        p.kw("INCLUDING ALL");
        for (o, word) in OPTIONS {
            if options & o as u32 == 0 {
                p.kw("EXCLUDING");
                p.kw(word);
            }
        }
    } else {
        return Err(invalid(
            Some(tag),
            "LIKE options that INCLUDING and EXCLUDING do not give",
        ));
    }
    Ok(())
}

// Constraints.

/// A column's constraint (`ColConstraint`, gram.y L3903-L3928, and
/// `ColConstraintElem`, L3945-L4068), or a `ConstraintAttr` (L4102-L4151):
/// a column's list keeps DEFERRABLE and the like as constraints of their
/// own, after the one they qualify.
pub(crate) fn col_constraint<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::Constraint;
    let NodeRef::Constraint(c) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a column's constraint that is not a Constraint",
        ));
    };
    let n: Constraint = raw(p.ast, c.id().node(), tag)?;
    let base = Constraint {
        contype: n.contype,
        conname: n.conname,
        location: n.location,
        ..Default::default()
    };
    let gram = match n.contype {
        ConstrType::ConstrNotnull => Constraint {
            is_no_inherit: n.is_no_inherit,
            is_enforced: true,
            initially_valid: true,
            ..base
        },
        ConstrType::ConstrNull => base,
        ConstrType::ConstrUnique => Constraint {
            nulls_not_distinct: n.nulls_not_distinct,
            options: n.options,
            indexspace: n.indexspace,
            ..base
        },
        ConstrType::ConstrPrimary => Constraint {
            options: n.options,
            indexspace: n.indexspace,
            ..base
        },
        ConstrType::ConstrCheck => Constraint {
            is_no_inherit: n.is_no_inherit,
            raw_expr: n.raw_expr,
            is_enforced: true,
            initially_valid: true,
            ..base
        },
        ConstrType::ConstrDefault => Constraint {
            raw_expr: n.raw_expr,
            ..base
        },
        ConstrType::ConstrIdentity => Constraint {
            generated_when: n.generated_when,
            options: n.options,
            ..base
        },
        ConstrType::ConstrGenerated => Constraint {
            generated_when: n.generated_when,
            raw_expr: n.raw_expr,
            generated_kind: n.generated_kind,
            ..base
        },
        ConstrType::ConstrForeign => Constraint {
            pktable: n.pktable,
            pk_attrs: n.pk_attrs,
            fk_matchtype: n.fk_matchtype,
            fk_upd_action: n.fk_upd_action,
            fk_del_action: n.fk_del_action,
            fk_del_set_cols: n.fk_del_set_cols,
            is_enforced: true,
            initially_valid: true,
            ..base
        },
        // `ConstraintAttr`: no name, nothing but the type.
        ConstrType::ConstrAttrDeferrable
        | ConstrType::ConstrAttrNotDeferrable
        | ConstrType::ConstrAttrDeferred
        | ConstrType::ConstrAttrImmediate
        | ConstrType::ConstrAttrEnforced
        | ConstrType::ConstrAttrNotEnforced => Constraint {
            contype: n.contype,
            location: n.location,
            ..Default::default()
        },
        ConstrType::ConstrExclusion => {
            return Err(invalid(Some(tag), "EXCLUDE as a column's constraint"));
        }
    };
    built(
        &n,
        &gram,
        tag,
        "a column's constraint with what its rule does not set",
    )?;
    conname(p, c.conname())?;
    match n.contype {
        ConstrType::ConstrNotnull => {
            p.kw("NOT NULL");
            no_inherit(p, c.is_no_inherit());
        }
        ConstrType::ConstrNull => p.kw("NULL"),
        ConstrType::ConstrUnique => {
            p.kw("UNIQUE");
            nulls_not_distinct(p, c.nulls_not_distinct());
            index_parameters(p, c.options(), c.indexspace())?;
        }
        ConstrType::ConstrPrimary => {
            p.kw("PRIMARY KEY");
            index_parameters(p, c.options(), c.indexspace())?;
        }
        ConstrType::ConstrCheck => {
            check(p, c.raw_expr())?;
            no_inherit(p, c.is_no_inherit());
        }
        ConstrType::ConstrDefault => {
            p.kw("DEFAULT");
            p.req(c.raw_expr(), tag, Role::Expr(Ex::B))?;
        }
        ConstrType::ConstrIdentity => identity(p, c.generated_when(), c.options())?,
        ConstrType::ConstrGenerated => {
            // gram.y refuses BY DEFAULT here (L4042-L4046).
            if c.generated_when() != ATTRIBUTE_IDENTITY_ALWAYS {
                return Err(invalid(Some(tag), "a generated column not ALWAYS"));
            }
            p.kw("GENERATED ALWAYS AS");
            p.p(Punct::Open);
            p.req(c.raw_expr(), tag, Role::Expr(Ex::TOP))?;
            p.p(Punct::Close);
            match c.generated_kind() {
                ATTRIBUTE_GENERATED_STORED => p.kw("STORED"),
                ATTRIBUTE_GENERATED_VIRTUAL => p.kw("VIRTUAL"),
                _ => {
                    return Err(invalid(
                        Some(tag),
                        "a generated column neither STORED nor VIRTUAL",
                    ));
                }
            }
        }
        ConstrType::ConstrForeign => {
            references(p, c, false)?;
        }
        ConstrType::ConstrAttrDeferrable => p.kw("DEFERRABLE"),
        ConstrType::ConstrAttrNotDeferrable => p.kw("NOT DEFERRABLE"),
        ConstrType::ConstrAttrDeferred => p.kw("INITIALLY DEFERRED"),
        ConstrType::ConstrAttrImmediate => p.kw("INITIALLY IMMEDIATE"),
        ConstrType::ConstrAttrEnforced => p.kw("ENFORCED"),
        ConstrType::ConstrAttrNotEnforced => p.kw("NOT ENFORCED"),
        ConstrType::ConstrExclusion => {}
    }
    Ok(())
}

/// A table constraint (`TableConstraint` and `ConstraintElem`, gram.y
/// L4190-L4350). Each form passes processCASbits (L19446-L19547) the
/// flags that it keeps of `ConstraintAttributeSpec`, and the others raise
/// an error, so the flags that a form keeps print as the attributes that
/// set them.
fn table_constraint<'a>(p: &mut Printer<'a>, c: View<'a, Constraint>) -> R {
    let tag = NodeTag::Constraint;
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
            is_enforced: n.is_enforced,
            skip_validation: n.skip_validation,
            is_no_inherit: n.is_no_inherit,
            initially_valid: !n.skip_validation,
            ..base
        },
        // processCASbits gets no pointer to is_enforced: it stays false.
        ConstrType::ConstrNotnull => Constraint {
            keys: n.keys,
            skip_validation: n.skip_validation,
            is_no_inherit: n.is_no_inherit,
            initially_valid: !n.skip_validation,
            ..base
        },
        ConstrType::ConstrUnique | ConstrType::ConstrPrimary if n.indexname.is_some() => {
            Constraint {
                indexname: n.indexname,
                deferrable: n.deferrable,
                initdeferred: n.initdeferred,
                ..base
            }
        }
        ConstrType::ConstrUnique | ConstrType::ConstrPrimary => Constraint {
            nulls_not_distinct: if n.contype == ConstrType::ConstrUnique {
                n.nulls_not_distinct
            } else {
                false
            },
            keys: n.keys,
            without_overlaps: n.without_overlaps,
            including: n.including,
            options: n.options,
            indexspace: n.indexspace,
            deferrable: n.deferrable,
            initdeferred: n.initdeferred,
            ..base
        },
        ConstrType::ConstrExclusion => Constraint {
            access_method: n.access_method,
            exclusions: n.exclusions,
            including: n.including,
            options: n.options,
            indexspace: n.indexspace,
            where_clause: n.where_clause,
            deferrable: n.deferrable,
            initdeferred: n.initdeferred,
            ..base
        },
        ConstrType::ConstrForeign => Constraint {
            pktable: n.pktable,
            fk_attrs: n.fk_attrs,
            fk_with_period: n.fk_with_period,
            pk_attrs: n.pk_attrs,
            pk_with_period: n.pk_with_period,
            fk_matchtype: n.fk_matchtype,
            fk_upd_action: n.fk_upd_action,
            fk_del_action: n.fk_del_action,
            fk_del_set_cols: n.fk_del_set_cols,
            deferrable: n.deferrable,
            initdeferred: n.initdeferred,
            is_enforced: n.is_enforced,
            skip_validation: n.skip_validation,
            initially_valid: !n.skip_validation,
            ..base
        },
        _ => {
            return Err(invalid(
                Some(tag),
                "a column's constraint where a table constraint stands",
            ));
        }
    };
    built(
        &n,
        &gram,
        tag,
        "a table constraint with what its rule does not set",
    )?;
    conname(p, c.conname())?;
    match n.contype {
        ConstrType::ConstrCheck => {
            check(p, c.raw_expr())?;
            validity(p, c.is_enforced(), c.skip_validation())?;
            no_inherit(p, c.is_no_inherit());
        }
        ConstrType::ConstrNotnull => {
            p.kw("NOT NULL");
            match (c.keys().len(), c.keys().first()) {
                (1, Some(Some(key))) => p.node(key, Role::Name(Class::ColId)),
                _ => {
                    return Err(invalid(
                        Some(tag),
                        "a table's NOT NULL without exactly one column",
                    ));
                }
            }
            if c.skip_validation() {
                p.kw("NOT VALID");
            }
            no_inherit(p, c.is_no_inherit());
        }
        ConstrType::ConstrUnique | ConstrType::ConstrPrimary => {
            if n.contype == ConstrType::ConstrUnique {
                p.kw("UNIQUE");
            } else {
                p.kw("PRIMARY KEY");
            }
            if let Some(index) = c.indexname() {
                // `ExistingIndex` (gram.y L4688-L4689).
                p.kw("USING INDEX");
                p.name(index, Class::ColId)?;
            } else {
                nulls_not_distinct(p, c.nulls_not_distinct());
                if c.keys().is_empty() {
                    return Err(invalid(Some(tag), "a key without columns"));
                }
                p.p(Punct::Open);
                p.list(c.keys(), Sep::Comma, Role::Name(Class::ColId));
                if c.without_overlaps() {
                    p.kw("WITHOUT OVERLAPS");
                }
                p.p(Punct::Close);
                include(p, c.including());
                index_parameters(p, c.options(), c.indexspace())?;
            }
            deferrable(p, c.deferrable(), c.initdeferred())?;
        }
        ConstrType::ConstrExclusion => {
            p.kw("EXCLUDE");
            let am = c
                .access_method()
                .ok_or_else(|| invalid(Some(tag), "EXCLUDE without an access method"))?;
            index_method(p, am)?;
            if c.exclusions().is_empty() {
                return Err(invalid(Some(tag), "EXCLUDE without elements"));
            }
            p.paren_list(c.exclusions(), Role::ExclusionElem);
            include(p, c.including());
            index_parameters(p, c.options(), c.indexspace())?;
            if let Some(w) = c.where_clause() {
                // `OptWhereClause` (gram.y L4485-L4488).
                p.kw("WHERE");
                p.p(Punct::Open);
                p.node(w, Role::Expr(Ex::TOP));
                p.p(Punct::Close);
            }
            deferrable(p, c.deferrable(), c.initdeferred())?;
        }
        ConstrType::ConstrForeign => {
            p.kw("FOREIGN KEY");
            columns_with_period(p, c.fk_attrs(), c.fk_with_period(), tag)?;
            references(p, c, true)?;
            deferrable(p, c.deferrable(), c.initdeferred())?;
            validity(p, c.is_enforced(), c.skip_validation())?;
        }
        _ => {}
    }
    Ok(())
}

/// `CONSTRAINT name`, before a constraint that has one.
fn conname<'a>(p: &mut Printer<'a>, name: Option<&'a str>) -> R {
    if let Some(name) = name {
        p.kw("CONSTRAINT");
        p.name(name, Class::ColId)?;
    }
    Ok(())
}

/// `CHECK (expr)`.
fn check<'a>(p: &mut Printer<'a>, e: Option<NodeRef<'a>>) -> R {
    p.kw("CHECK");
    p.p(Punct::Open);
    p.req(e, NodeTag::Constraint, Role::Expr(Ex::TOP))?;
    p.p(Punct::Close);
    Ok(())
}

/// `opt_no_inherit` (gram.y L4407-L4409), or NO INHERIT of
/// `ConstraintAttributeSpec`.
fn no_inherit(p: &mut Printer<'_>, no_inherit: bool) {
    if no_inherit {
        p.kw("NO INHERIT");
    }
}

/// `opt_unique_null_treatment` (gram.y L4070-L4074): NULLS DISTINCT is
/// the default.
fn nulls_not_distinct(p: &mut Printer<'_>, not_distinct: bool) {
    if not_distinct {
        p.kw("NULLS NOT DISTINCT");
    }
}

/// `opt_definition` and `OptConsTableSpace` (gram.y L8884-L8887,
/// L4684-L4686): `WITH (definition)` and `USING INDEX TABLESPACE name`.
fn index_parameters<'a>(p: &mut Printer<'a>, options: ListRef<'a>, space: Option<&'a str>) -> R {
    if !options.is_empty() {
        p.kw("WITH");
        p.paren_list(options, Role::DefElem);
    }
    if let Some(space) = space {
        p.kw("USING INDEX TABLESPACE");
        p.name(space, Class::ColId)?;
    }
    Ok(())
}

/// `opt_c_include` (gram.y L4442-L4444): `INCLUDE (columns)`.
fn include<'a>(p: &mut Printer<'a>, columns: ListRef<'a>) {
    if !columns.is_empty() {
        p.kw("INCLUDE");
        p.name_list(columns, Class::ColId);
    }
}

/// `access_method_clause` (gram.y L8266-L8269): `USING name`, whose
/// absence gives btree (`DEFAULT_INDEX_TYPE`).
fn index_method<'a>(p: &mut Printer<'a>, am: &'a str) -> R {
    if am != DEFAULT_INDEX_TYPE {
        p.kw("USING");
        p.name(am, Class::ColId)?;
    }
    Ok(())
}

/// What `DEFERRABLE`, `NOT DEFERRABLE`, `INITIALLY DEFERRED` and
/// `INITIALLY IMMEDIATE` leave in the two flags: INITIALLY DEFERRED sets
/// both, so `initdeferred` alone has no text.
fn deferrable(p: &mut Printer<'_>, deferrable: bool, initdeferred: bool) -> R {
    match (deferrable, initdeferred) {
        (false, false) => {}
        (true, false) => p.kw("DEFERRABLE"),
        (true, true) => p.kw("DEFERRABLE INITIALLY DEFERRED"),
        (false, true) => {
            return Err(invalid(
                Some(NodeTag::Constraint),
                "INITIALLY DEFERRED without DEFERRABLE",
            ));
        }
    }
    Ok(())
}

/// What `NOT VALID` and `NOT ENFORCED` leave: NOT ENFORCED sets
/// `skip_validation` too, so `is_enforced` false alone has no text.
fn validity(p: &mut Printer<'_>, is_enforced: bool, skip_validation: bool) -> R {
    match (is_enforced, skip_validation) {
        (true, false) => {}
        (true, true) => p.kw("NOT VALID"),
        (false, true) => p.kw("NOT ENFORCED"),
        (false, false) => {
            return Err(invalid(
                Some(NodeTag::Constraint),
                "NOT ENFORCED that is still valid",
            ));
        }
    }
    Ok(())
}

/// `GENERATED {ALWAYS | BY DEFAULT} AS IDENTITY [(options)]`
/// (`generated_when`, gram.y L4076-L4079, and
/// `OptParenthesizedSeqOptList`, L4997-L4999).
fn identity<'a>(p: &mut Printer<'a>, when: u8, options: ListRef<'a>) -> R {
    p.kw("GENERATED");
    generated_when(p, when)?;
    p.kw("AS IDENTITY");
    if !options.is_empty() {
        p.p(Punct::Open);
        p.list(options, Sep::Nothing, Role::SeqOption);
        p.p(Punct::Close);
    }
    Ok(())
}

/// `generated_when` (gram.y L4076-L4079).
fn generated_when(p: &mut Printer<'_>, when: u8) -> R {
    match when {
        ATTRIBUTE_IDENTITY_ALWAYS => p.kw("ALWAYS"),
        ATTRIBUTE_IDENTITY_BY_DEFAULT => p.kw("BY DEFAULT"),
        _ => {
            return Err(invalid(
                Some(NodeTag::Constraint),
                "GENERATED neither ALWAYS nor BY DEFAULT",
            ));
        }
    }
    Ok(())
}

/// `(columns [, PERIOD column])` (`columnList` and `optionalPeriodName`,
/// gram.y L4421-L4429): PERIOD's column is the list's last, and
/// `with_period` says that it is one.
fn columns_with_period<'a>(
    p: &mut Printer<'a>,
    columns: ListRef<'a>,
    with_period: bool,
    tag: NodeTag,
) -> R {
    let n = columns.len();
    if n == 0 || (with_period && n < 2) {
        return Err(invalid(Some(tag), "a key's columns missing"));
    }
    p.p(Punct::Open);
    if with_period {
        p.list_range(columns, 0, n - 1, Sep::Comma, Role::Name(Class::ColId));
        p.p(Punct::Comma);
        p.kw("PERIOD");
        p.list_range(columns, n - 1, n, Sep::Comma, Role::Name(Class::ColId));
    } else {
        p.list(columns, Sep::Comma, Role::Name(Class::ColId));
    }
    p.p(Punct::Close);
    Ok(())
}

/// `REFERENCES table [(columns)] [MATCH FULL] [ON UPDATE action] [ON
/// DELETE action]` (`key_match` and `key_actions`, gram.y L4446-L4466,
/// L4490-L4600). MATCH SIMPLE and NO ACTION are
/// what their absence gives. A column's REFERENCES takes no PERIOD.
fn references<'a>(p: &mut Printer<'a>, c: View<'a, Constraint>, table: bool) -> R {
    let tag = NodeTag::Constraint;
    let pk = c
        .pktable()
        .ok_or_else(|| invalid(Some(tag), "REFERENCES without a table"))?;
    p.kw("REFERENCES");
    p.node(NodeRef::RangeVar(pk), Role::Rel);
    if !c.pk_attrs().is_empty() {
        columns_with_period(p, c.pk_attrs(), table && c.pk_with_period(), tag)?;
    } else if c.pk_with_period() {
        return Err(invalid(Some(tag), "PERIOD without the referenced columns"));
    }
    match c.fk_matchtype() {
        FKCONSTR_MATCH_SIMPLE => {}
        FKCONSTR_MATCH_FULL => p.kw("MATCH FULL"),
        _ => {
            return Err(invalid(Some(tag), "a match type that gram.y does not give"));
        }
    }
    if c.fk_upd_action() != FKCONSTR_ACTION_NOACTION {
        p.kw("ON UPDATE");
        key_action(p, c.fk_upd_action())?;
    }
    let set_cols = c.fk_del_set_cols();
    if c.fk_del_action() != FKCONSTR_ACTION_NOACTION {
        p.kw("ON DELETE");
        key_action(p, c.fk_del_action())?;
    }
    if !set_cols.is_empty() {
        // `SET NULL` and `SET DEFAULT` take columns on DELETE alone
        // (gram.y L4541-L4551).
        if !matches!(
            c.fk_del_action(),
            FKCONSTR_ACTION_SETNULL | FKCONSTR_ACTION_SETDEFAULT
        ) {
            return Err(invalid(Some(tag), "columns for an action that takes none"));
        }
        p.name_list(set_cols, Class::ColId);
    }
    Ok(())
}

/// `key_action` (gram.y L4559-L4600), without its columns.
fn key_action(p: &mut Printer<'_>, action: u8) -> R {
    match action {
        FKCONSTR_ACTION_NOACTION => p.kw("NO ACTION"),
        FKCONSTR_ACTION_RESTRICT => p.kw("RESTRICT"),
        FKCONSTR_ACTION_CASCADE => p.kw("CASCADE"),
        FKCONSTR_ACTION_SETNULL => p.kw("SET NULL"),
        FKCONSTR_ACTION_SETDEFAULT => p.kw("SET DEFAULT"),
        _ => {
            return Err(invalid(
                Some(NodeTag::Constraint),
                "a referential action that gram.y does not give",
            ));
        }
    }
    Ok(())
}

/// An element of EXCLUDE (`ExclusionConstraintElem`, gram.y
/// L4474-L4483): `index_elem WITH operator`, a two-element list.
pub(crate) fn exclusion_elem<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::List;
    let NodeRef::List(l) = node else {
        return Err(invalid(
            Some(node.tag()),
            "an EXCLUDE element that is not a List",
        ));
    };
    let items = l.items();
    match (items.len(), items.get(0), items.get(1)) {
        (2, Some(Some(elem @ NodeRef::IndexElem(_))), Some(Some(NodeRef::List(op)))) => {
            p.node(elem, Role::IndexElem);
            p.kw("WITH");
            expr::any_op(p, op.items(), tag)?;
            Ok(())
        }
        _ => Err(invalid(
            Some(tag),
            "an EXCLUDE element that is not an index element and an operator",
        )),
    }
}

// Partitions.

/// `PartitionSpec` (gram.y L4611-L4621): `PARTITION BY strategy
/// (elements)`. parsePartitionStrategy (L19553-L19569) reads the
/// strategy's name in any case.
fn partition_spec<'a>(p: &mut Printer<'a>, s: View<'a, PartitionSpec>) -> R {
    let tag = NodeTag::PartitionSpec;
    p.kw("PARTITION BY");
    match s.strategy() {
        PartitionStrategy::List => p.kw("LIST"),
        PartitionStrategy::Range => p.kw("RANGE"),
        PartitionStrategy::Hash => p.kw("HASH"),
        PartitionStrategy::Undefined => {
            return Err(invalid(Some(tag), "PARTITION BY without a strategy"));
        }
    }
    if s.part_params().is_empty() {
        return Err(invalid(Some(tag), "PARTITION BY without elements"));
    }
    p.paren_list(s.part_params(), Role::PartElem);
    Ok(())
}

/// `part_elem` (gram.y L4627-L4660): a column, or an expression, which
/// prints in brackets as the third form takes it; then `COLLATE` and an
/// operator class.
pub(crate) fn part_elem<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::PartitionElem;
    let NodeRef::PartitionElem(e) = node else {
        return Err(invalid(
            Some(node.tag()),
            "a partition key element that is not a PartitionElem",
        ));
    };
    match (e.name(), e.expr()) {
        (Some(name), None) => p.name(name, Class::ColId)?,
        (None, Some(x)) => {
            p.p(Punct::Open);
            p.node(x, Role::Expr(Ex::TOP));
            p.p(Punct::Close);
        }
        _ => {
            return Err(invalid(
                Some(tag),
                "a partition key element that is not one column or expression",
            ));
        }
    }
    if !e.collation().is_empty() {
        p.kw("COLLATE");
        p.dotted(e.collation(), Class::ColId, tag)?;
    }
    if !e.opclass().is_empty() {
        p.dotted(e.opclass(), Class::ColId, tag)?;
    }
    Ok(())
}

/// `PartitionBoundSpec` (gram.y L3145-L3238): `FOR VALUES WITH (modulus
/// m, remainder r)`, `FOR VALUES IN (...)`, `FOR VALUES FROM (...) TO
/// (...)`, or `DEFAULT`. MINVALUE and MAXVALUE are column references
/// here, which the expressions' printer writes as names.
fn partition_bound<'a>(p: &mut Printer<'a>, b: View<'a, PartitionBoundSpec>) -> R {
    let tag = NodeTag::PartitionBoundSpec;
    let n: PartitionBoundSpec = raw(p.ast, b.id().node(), tag)?;
    let base = PartitionBoundSpec {
        strategy: n.strategy,
        location: n.location,
        ..Default::default()
    };
    let gram = if n.is_default {
        PartitionBoundSpec {
            is_default: true,
            location: n.location,
            ..Default::default()
        }
    } else {
        match PartitionStrategy::from_c(i32::from(n.strategy)) {
            Some(PartitionStrategy::Hash) => PartitionBoundSpec {
                modulus: n.modulus,
                remainder: n.remainder,
                ..base
            },
            Some(PartitionStrategy::List) => PartitionBoundSpec {
                listdatums: n.listdatums,
                ..base
            },
            Some(PartitionStrategy::Range) => PartitionBoundSpec {
                lowerdatums: n.lowerdatums,
                upperdatums: n.upperdatums,
                ..base
            },
            _ => {
                return Err(invalid(Some(tag), "a partition bound without a strategy"));
            }
        }
    };
    built(
        &n,
        &gram,
        tag,
        "a partition bound with what its rule does not set",
    )?;
    if n.is_default {
        p.kw("DEFAULT");
        return Ok(());
    }
    p.kw("FOR VALUES");
    match PartitionStrategy::from_c(i32::from(n.strategy)) {
        Some(PartitionStrategy::Hash) => {
            // `hash_partbound` (gram.y L3240-L3256): two Iconsts.
            if n.modulus < 0 || n.remainder < 0 {
                return Err(invalid(Some(tag), "a negative modulus or remainder"));
            }
            p.kw("WITH");
            p.p(Punct::Open);
            p.name("modulus", Class::NonReserved)?;
            p.int(i64::from(n.modulus));
            p.p(Punct::Comma);
            p.name("remainder", Class::NonReserved)?;
            p.int(i64::from(n.remainder));
            p.p(Punct::Close);
        }
        Some(PartitionStrategy::List) => {
            p.kw("IN");
            datums(p, b.listdatums(), tag)?;
        }
        _ => {
            p.kw("FROM");
            datums(p, b.lowerdatums(), tag)?;
            p.kw("TO");
            datums(p, b.upperdatums(), tag)?;
        }
    }
    Ok(())
}

/// `(expr_list)`, which has an element.
fn datums<'a>(p: &mut Printer<'a>, list: ListRef<'a>, tag: NodeTag) -> R {
    if list.is_empty() {
        return Err(invalid(Some(tag), "a partition bound without values"));
    }
    p.paren_list(list, Role::Expr(Ex::TOP));
    Ok(())
}

// CREATE TABLE AS and CREATE MATERIALIZED VIEW.

/// `CREATE TABLE ... AS` (`CreateAsStmt`, gram.y L4806-L4835, and the
/// EXECUTE form of `ExecuteStmt`, L12137-L12181) and `CREATE
/// MATERIALIZED VIEW` (`CreateMatViewStmt`, L4867-L4896).
pub(crate) fn create_table_as_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateTableAsStmt>) -> R {
    let tag = NodeTag::CreateTableAsStmt;
    if s.is_select_into() {
        return Err(invalid(
            Some(tag),
            "SELECT INTO's statement, which analysis makes",
        ));
    }
    let into = s
        .into()
        .ok_or_else(|| invalid(Some(tag), "CREATE TABLE AS without a table"))?;
    let i: IntoClause = raw(p.ast, into.id().node(), NodeTag::IntoClause)?;
    let gram = IntoClause {
        rel: i.rel,
        col_names: i.col_names,
        access_method: i.access_method,
        options: i.options,
        on_commit: i.on_commit,
        table_space_name: i.table_space_name,
        skip_data: i.skip_data,
        ..Default::default()
    };
    built(
        &i,
        &gram,
        NodeTag::IntoClause,
        "a target with what create_as_target does not set",
    )?;
    let rel = into
        .rel()
        .ok_or_else(|| invalid(Some(tag), "CREATE TABLE AS without a table"))?;
    let query = s
        .query()
        .ok_or_else(|| invalid(Some(tag), "CREATE TABLE AS without a query"))?;
    p.kw("CREATE");
    match s.objtype() {
        ObjectType::ObjectTable => {
            created(p, rel, &[TEMP, UNLOGGED])?;
            p.kw("TABLE");
        }
        ObjectType::ObjectMatview => {
            // `create_mv_target` (gram.y L4898-L4911) has no ON COMMIT,
            // and `OptNoLog` (L4913-L4915) no TEMPORARY.
            if into.on_commit() != OnCommitAction::OncommitNoop {
                return Err(invalid(Some(tag), "a materialized view with ON COMMIT"));
            }
            created(p, rel, &[UNLOGGED])?;
            p.kw("MATERIALIZED VIEW");
        }
        _ => {
            return Err(invalid(
                Some(tag),
                "CREATE ... AS of neither a table nor a materialized view",
            ));
        }
    }
    if s.if_not_exists() {
        p.kw("IF NOT EXISTS");
    }
    select::qualified_name(p, rel)?;
    if !into.col_names().is_empty() {
        p.column_names(into.col_names());
    }
    access_method(p, into.access_method())?;
    with_reloptions(p, into.options());
    on_commit(p, into.on_commit());
    tablespace(p, into.table_space_name())?;
    p.kw("AS");
    match query {
        NodeRef::SelectStmt(_) => p.node(query, Role::Select(Sel::Plain)),
        NodeRef::ExecuteStmt(e) if s.objtype() == ObjectType::ObjectTable => execute(p, e)?,
        _ => {
            return Err(invalid(
                Some(tag),
                "a query that is neither a SELECT nor a table's EXECUTE",
            ));
        }
    }
    // `opt_with_data` (gram.y L4853-L4857): WITH DATA is the default.
    if into.skip_data() {
        p.kw("WITH NO DATA");
    }
    Ok(())
}

/// `EXECUTE name [(params)]` (`ExecuteStmt`, gram.y L12137-L12181, and
/// `execute_param_clause`, L12183-L12185).
pub(crate) fn execute<'a>(p: &mut Printer<'a>, e: View<'a, ExecuteStmt>) -> R {
    let tag = NodeTag::ExecuteStmt;
    p.kw("EXECUTE");
    p.req_name(e.name(), tag, Class::ColId)?;
    if !e.params().is_empty() {
        p.paren_list(e.params(), Role::Expr(Ex::TOP));
    }
    Ok(())
}

// CREATE INDEX.

/// CREATE INDEX (`IndexStmt`, gram.y L8195-L8259).
pub(crate) fn index_stmt<'a>(p: &mut Printer<'a>, s: View<'a, IndexStmt>) -> R {
    let tag = NodeTag::IndexStmt;
    let n: IndexStmt = raw(p.ast, s.id().node(), tag)?;
    let gram = IndexStmt {
        idxname: n.idxname,
        relation: n.relation,
        access_method: n.access_method,
        table_space: n.table_space,
        index_params: n.index_params,
        index_including_params: n.index_including_params,
        options: n.options,
        where_clause: n.where_clause,
        unique: n.unique,
        nulls_not_distinct: n.nulls_not_distinct,
        concurrent: n.concurrent,
        if_not_exists: n.if_not_exists,
        ..Default::default()
    };
    built(
        &n,
        &gram,
        tag,
        "an index with what CREATE INDEX does not set",
    )?;
    let rel = s
        .relation()
        .ok_or_else(|| invalid(Some(tag), "CREATE INDEX without a table"))?;
    let am = s
        .access_method()
        .ok_or_else(|| invalid(Some(tag), "CREATE INDEX without an access method"))?;
    p.kw("CREATE");
    if s.unique() {
        p.kw("UNIQUE");
    }
    p.kw("INDEX");
    if s.concurrent() {
        p.kw("CONCURRENTLY");
    }
    match (s.if_not_exists(), s.idxname()) {
        (true, Some(name)) => {
            p.kw("IF NOT EXISTS");
            p.name(name, Class::ColId)?;
        }
        (false, Some(name)) => p.name(name, Class::ColId)?,
        (false, None) => {}
        (true, None) => {
            return Err(invalid(Some(tag), "IF NOT EXISTS without the index's name"));
        }
    }
    p.kw("ON");
    relation_expr(p, rel)?;
    index_method(p, am)?;
    if s.index_params().is_empty() {
        return Err(invalid(Some(tag), "an index without elements"));
    }
    p.paren_list(s.index_params(), Role::IndexElem);
    if !s.index_including_params().is_empty() {
        // `opt_include` and `index_including_params` (gram.y L8325-L8331).
        p.kw("INCLUDE");
        p.paren_list(s.index_including_params(), Role::IndexElem);
    }
    nulls_not_distinct(p, s.nulls_not_distinct());
    with_reloptions(p, s.options());
    tablespace(p, s.table_space())?;
    if let Some(w) = s.where_clause() {
        p.kw("WHERE");
        p.node(w, Role::Expr(Ex::TOP));
    }
    Ok(())
}
