//! Publications: CREATE and ALTER PUBLICATION, with the objects that
//! they publish.

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{
    AlterPublicationAction as Action, AlterPublicationStmt, CreatePublicationStmt, NodeTag,
    PublicationObjSpecType as Obj, PublicationTable,
};

use crate::DeparseError;
use crate::machine::{Printer, R, Role, invalid};
use crate::out::{Class, Punct};
use crate::parts::{definition, opt_definition, relation_expr};
use crate::prec::Ex;

/// `CREATE PUBLICATION` (gram.y L10632-L10660):
///
/// ```text
/// CREATE PUBLICATION name [FOR ALL TABLES | FOR object [, ...]]
///   [WITH (option [= value], ...)]
/// ```
///
/// PostgreSQL 19's FOR ALL takes a list (L10772-L10803 at REL_19_0),
/// which `preprocess_pub_all_objtype_list` (L19881-L19918 at REL_19_0)
/// turns into a flag for the tables, a flag for the sequences and the
/// tables left out ([`all_objects`]).
pub(crate) fn create_publication_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, CreatePublicationStmt>,
) -> R {
    let tag = NodeTag::CreatePublicationStmt;
    p.kw("CREATE PUBLICATION");
    p.req_name(s.pubname(), tag, Class::ColId)?;
    let all = All::of_create(s);
    let objects = s.pubobjects();
    if all.any() {
        p.kw("FOR");
        all_objects(p, all, objects, tag)?;
    } else if !objects.is_empty() {
        p.kw("FOR");
        pub_obj_list(p, objects)?;
    }
    opt_definition(p, s.options());
    Ok(())
}

/// `ALTER PUBLICATION` (gram.y L10776-L10815):
///
/// ```text
/// ALTER PUBLICATION name SET (option [= value], ...)
/// ALTER PUBLICATION name {ADD | SET | DROP} object [, ...]
/// ```
///
/// SET of options leaves the action at zero, `AP_AddObjects`.
/// PostgreSQL 19 also takes SET with FOR ALL's list (L11003-L11014 at
/// REL_19_0).
pub(crate) fn alter_publication_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, AlterPublicationStmt>,
) -> R {
    let tag = NodeTag::AlterPublicationStmt;
    p.kw("ALTER PUBLICATION");
    p.req_name(s.pubname(), tag, Class::ColId)?;
    let all = All::of_alter(s)?;
    let objects = s.pubobjects();
    let options = s.options();
    let action = s.action();
    if !options.is_empty() {
        if action != Action::ApAddObjects || !objects.is_empty() || all.any() {
            return Err(invalid(
                Some(tag),
                "ALTER PUBLICATION's SET of options with objects or an action",
            ));
        }
        p.kw("SET");
        return definition(p, options, tag);
    }
    if all.any() {
        if action != Action::ApSetObjects {
            return Err(invalid(Some(tag), "ALL TABLES or SEQUENCES without SET"));
        }
        p.kw("SET");
        return all_objects(p, all, objects, tag);
    }
    if objects.is_empty() {
        return Err(invalid(
            Some(tag),
            "ALTER PUBLICATION without options or objects",
        ));
    }
    p.kw(match action {
        Action::ApAddObjects => "ADD",
        Action::ApDropObjects => "DROP",
        Action::ApSetObjects => "SET",
    });
    pub_obj_list(p, objects)
}

/// What FOR ALL takes: all tables, and in PostgreSQL 19 all sequences.
#[derive(Clone, Copy)]
struct All {
    tables: bool,
    sequences: bool,
}

impl All {
    fn any(self) -> bool {
        self.tables || self.sequences
    }

    fn of_create(s: View<'_, CreatePublicationStmt>) -> All {
        All {
            tables: s.for_all_tables(),
            #[cfg(feature = "pg18")]
            sequences: false,
            #[cfg(not(feature = "pg18"))]
            sequences: s.for_all_sequences(),
        }
    }

    /// PostgreSQL 18's ALTER PUBLICATION takes no FOR ALL.
    #[cfg(feature = "pg18")]
    fn of_alter(s: View<'_, AlterPublicationStmt>) -> Result<All, DeparseError> {
        if s.for_all_tables() {
            return Err(invalid(
                Some(NodeTag::AlterPublicationStmt),
                "ALTER PUBLICATION of all tables, which PostgreSQL 18 does not take",
            ));
        }
        Ok(All {
            tables: false,
            sequences: false,
        })
    }

    #[cfg(not(feature = "pg18"))]
    fn of_alter(s: View<'_, AlterPublicationStmt>) -> Result<All, DeparseError> {
        Ok(All {
            tables: s.for_all_tables(),
            sequences: s.for_all_sequences(),
        })
    }
}

/// FOR ALL's objects: `ALL TABLES` (gram.y L10641-L10649). PostgreSQL
/// 19 takes a list of `ALL TABLES [EXCEPT (TABLE table [, ...])]` and
/// `ALL SEQUENCES` (`pub_all_obj_type_list` and `PublicationAllObjSpec`,
/// L10907-L10927 at REL_19_0), each once at most and in either order.
/// The tree keeps two flags, not the order, so ALL TABLES prints first.
fn all_objects<'a>(p: &mut Printer<'a>, all: All, except: ListRef<'a>, tag: NodeTag) -> R {
    if all.tables {
        p.kw("ALL TABLES");
        except_tables(p, except, tag)?;
    } else if !except.is_empty() {
        return Err(invalid(Some(tag), "tables left out of no ALL TABLES"));
    }
    if all.sequences {
        if all.tables {
            p.p(Punct::Comma);
        }
        p.kw("ALL SEQUENCES");
    }
    Ok(())
}

/// PostgreSQL 18's ALL TABLES leaves no table out.
#[cfg(feature = "pg18")]
fn except_tables(_: &mut Printer<'_>, except: ListRef<'_>, tag: NodeTag) -> R {
    if except.is_empty() {
        Ok(())
    } else {
        Err(invalid(Some(tag), "ALL TABLES with tables of its own"))
    }
}

/// `EXCEPT (TABLE table [, ...])` (`opt_pub_except_clause`, gram.y
/// L10902-L10905 at REL_19_0): each a `PublicationExceptObjSpec`
/// (L10929-L10939 at REL_19_0), and `TABLE` after a comma
/// (`pub_except_obj_list`, L10941-L10945 at REL_19_0) leaves nothing in
/// the tree.
#[cfg(not(feature = "pg18"))]
fn except_tables<'a>(p: &mut Printer<'a>, except: ListRef<'a>, tag: NodeTag) -> R {
    if except.is_empty() {
        return Ok(());
    }
    p.kw("EXCEPT");
    p.p(Punct::Open);
    p.kw("TABLE");
    for (i, node) in except.iter().enumerate() {
        let table = match node {
            Some(NodeRef::PublicationObjSpec(o))
                if o.pubobjtype() == Obj::PublicationobjExceptTable && o.name().is_none() =>
            {
                o.pubtable()
            }
            _ => None,
        };
        let Some(table) =
            table.filter(|t| t.except() && t.columns().is_empty() && t.where_clause().is_none())
        else {
            return Err(invalid(
                Some(tag),
                "a table left out of ALL TABLES that PublicationExceptObjSpec does not give",
            ));
        };
        if i > 0 {
            p.p(Punct::Comma);
        }
        table_name(p, table)?;
    }
    p.p(Punct::Close);
    Ok(())
}

/// `pub_obj_list` (gram.y L10753-L10757).
fn pub_obj_list<'a>(p: &mut Printer<'a>, objects: ListRef<'a>) -> R {
    for (i, node) in objects.iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        pub_obj(p, node)?;
    }
    Ok(())
}

/// A `PublicationObjSpec` (gram.y L10675-L10751) as
/// `preprocess_pubobj_list` (L19575-L19654) leaves it:
///
/// ```text
/// TABLE table [(column, ...)] [WHERE (condition)]
/// TABLES IN SCHEMA {name | CURRENT_SCHEMA}
/// ```
///
/// That function gives an object written without its keyword, after a
/// comma, the type of the object before it, and a table's name its
/// `PublicationTable`, so each object prints with its keyword. A schema
/// named `current_schema` prints quoted, since `CURRENT_SCHEMA` is a
/// keyword that no `ColId` takes.
fn pub_obj<'a>(p: &mut Printer<'a>, node: Option<NodeRef<'a>>) -> R {
    let tag = NodeTag::PublicationObjSpec;
    let Some(NodeRef::PublicationObjSpec(o)) = node else {
        return Err(invalid(
            node.map(|n| n.tag()),
            "a publication object that is not a PublicationObjSpec",
        ));
    };
    match (o.pubobjtype(), o.name(), o.pubtable()) {
        (Obj::PublicationobjTable, None, Some(table)) if !left_out(table) => {
            p.kw("TABLE");
            table_name(p, table)?;
            let columns = table.columns();
            if !columns.is_empty() {
                p.name_list(columns, Class::ColId);
            }
            if let Some(condition) = table.where_clause() {
                p.kw("WHERE");
                p.p(Punct::Open);
                p.node(condition, Role::Expr(Ex::TOP));
                p.p(Punct::Close);
            }
            Ok(())
        }
        (Obj::PublicationobjTablesInSchema, Some(name), None) => {
            p.kw("TABLES IN SCHEMA");
            p.name(name, Class::ColId)
        }
        (Obj::PublicationobjTablesInCurSchema, None, None) => {
            p.kw("TABLES IN SCHEMA CURRENT_SCHEMA");
            Ok(())
        }
        _ => Err(invalid(
            Some(tag),
            "a publication object that preprocess_pubobj_list does not leave",
        )),
    }
}

/// Whether ALL TABLES leaves the table out, which only PostgreSQL 19's
/// tables can say.
#[cfg(feature = "pg18")]
fn left_out(_: View<'_, PublicationTable>) -> bool {
    false
}

#[cfg(not(feature = "pg18"))]
fn left_out(table: View<'_, PublicationTable>) -> bool {
    table.except()
}

/// A published table's name: a `relation_expr`, which the forms
/// without `TABLE` build the same way (`makeRangeVar`).
fn table_name<'a>(p: &mut Printer<'a>, table: View<'a, PublicationTable>) -> R {
    let relation = table.relation().ok_or_else(|| {
        invalid(
            Some(NodeTag::PublicationTable),
            "a published table without its name",
        )
    })?;
    relation_expr(p, relation)
}
