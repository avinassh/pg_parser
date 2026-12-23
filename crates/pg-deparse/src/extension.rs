//! Extensions and access methods: CREATE EXTENSION, ALTER EXTENSION's
//! UPDATE, and CREATE ACCESS METHOD.

use pg_ast::view::{NodeRef, View};
use pg_ast::{AlterExtensionStmt, CreateAmStmt, CreateExtensionStmt, DefElem, NodeTag};
use pg_parser::actions::support::{AMTYPE_INDEX, AMTYPE_TABLE};

use crate::machine::{Printer, R, invalid};
use crate::out::Class;
use crate::parts::plain_def_elem;

/// `CREATE EXTENSION` (gram.y L5225-L5243):
///
/// ```text
/// CREATE EXTENSION [IF NOT EXISTS] name [SCHEMA name] [VERSION 'version']
///   [CASCADE]
/// ```
///
/// Each option is a `create_extension_opt_item` (L5252-L5272), and may
/// come more than once. `WITH` before them (`opt_with`, L1178-L1181)
/// leaves nothing in the tree, and a version written as a word gives
/// the tree of the same text in quotes (`NonReservedWord_or_Sconst`,
/// L1893-L1896).
pub(crate) fn create_extension_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, CreateExtensionStmt>,
) -> R {
    let tag = NodeTag::CreateExtensionStmt;
    p.kw("CREATE EXTENSION");
    if s.if_not_exists() {
        p.kw("IF NOT EXISTS");
    }
    p.req_name(s.extname(), tag, Class::ColId)?;
    for option in s.options().iter() {
        let d = option_elem(option)?;
        match (d.defname(), d.arg()) {
            (Some("schema"), Some(NodeRef::String(schema))) => {
                p.kw("SCHEMA");
                p.name(schema.sval(), Class::ColId)?;
            }
            (Some("new_version"), Some(NodeRef::String(version))) => {
                p.kw("VERSION");
                p.string(version.sval());
            }
            (Some("cascade"), Some(NodeRef::Boolean(b))) if b.boolval() => p.kw("CASCADE"),
            _ => {
                return Err(invalid(
                    Some(NodeTag::DefElem),
                    "an option that create_extension_opt_item does not give",
                ));
            }
        }
    }
    Ok(())
}

/// `ALTER EXTENSION name UPDATE [TO 'version' ...]` (gram.y
/// L5280-L5288), each `TO` an `alter_extension_opt_item`
/// (L5297-L5302).
pub(crate) fn alter_extension_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterExtensionStmt>) -> R {
    p.kw("ALTER EXTENSION");
    p.req_name(s.extname(), NodeTag::AlterExtensionStmt, Class::ColId)?;
    p.kw("UPDATE");
    for option in s.options().iter() {
        let d = option_elem(option)?;
        let (Some("new_version"), Some(NodeRef::String(version))) = (d.defname(), d.arg()) else {
            return Err(invalid(
                Some(NodeTag::DefElem),
                "an option that alter_extension_opt_item does not give",
            ));
        };
        p.kw("TO");
        p.string(version.sval());
    }
    Ok(())
}

/// An option of CREATE or ALTER EXTENSION: a `DefElem` without a
/// namespace or an action.
fn option_elem(option: Option<NodeRef<'_>>) -> Result<View<'_, DefElem>, crate::DeparseError> {
    let option = option.ok_or_else(|| invalid(Some(NodeTag::DefElem), "an option that is NULL"))?;
    plain_def_elem(option, "an extension's option that is not a DefElem")
}

/// `CREATE ACCESS METHOD name TYPE {INDEX | TABLE} HANDLER handler_name`
/// (gram.y L5991-L6000, with `am_type`, L6002-L6005). The handler is a
/// `handler_name` (L5141-L5144): a `name`, then `attrs`.
pub(crate) fn create_am_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateAmStmt>) -> R {
    let tag = NodeTag::CreateAmStmt;
    let kind = match s.amtype() {
        AMTYPE_INDEX => "INDEX",
        AMTYPE_TABLE => "TABLE",
        _ => {
            return Err(invalid(
                Some(tag),
                "an access method of a type that am_type does not give",
            ));
        }
    };
    p.kw("CREATE ACCESS METHOD");
    p.req_name(s.amname(), tag, Class::ColId)?;
    p.kw("TYPE");
    p.kw(kind);
    p.kw("HANDLER");
    p.dotted(s.handler_name(), Class::ColId, tag)
}
