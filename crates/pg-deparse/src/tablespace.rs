//! Tablespaces: CREATE and DROP TABLESPACE, and ALTER TABLESPACE's SET
//! and RESET.

use pg_ast::view::{NodeRef, View};
use pg_ast::{AlterTableSpaceOptionsStmt, CreateTableSpaceStmt, DropTableSpaceStmt, NodeTag};

use crate::machine::{Printer, R, Role, invalid};
use crate::out::Class;
use crate::parts::{if_exists, reloptions};
use crate::table::with_reloptions;

/// `CREATE TABLESPACE` (gram.y L5173-L5183):
///
/// ```text
/// CREATE TABLESPACE name [OWNER role] LOCATION 'directory'
///   [WITH (option, ...)]
/// ```
///
/// The owner is an `OptTableSpaceOwner` (L5185-L5187), and the options
/// an `opt_reloptions` (L3072-L3074).
pub(crate) fn create_table_space_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, CreateTableSpaceStmt>,
) -> R {
    let tag = NodeTag::CreateTableSpaceStmt;
    p.kw("CREATE TABLESPACE");
    p.req_name(s.tablespacename(), tag, Class::ColId)?;
    if let Some(owner) = s.owner() {
        p.kw("OWNER");
        p.node(NodeRef::RoleSpec(owner), Role::RoleSpec);
    }
    let location = s
        .location()
        .ok_or_else(|| invalid(Some(tag), "a tablespace without its location"))?;
    p.kw("LOCATION");
    p.string(location);
    with_reloptions(p, s.options());
    Ok(())
}

/// `DROP TABLESPACE [IF EXISTS] name` (gram.y L5199-L5215).
pub(crate) fn drop_table_space_stmt<'a>(p: &mut Printer<'a>, s: View<'a, DropTableSpaceStmt>) -> R {
    p.kw("DROP TABLESPACE");
    if_exists(p, s.missing_ok());
    p.req_name(
        s.tablespacename(),
        NodeTag::DropTableSpaceStmt,
        Class::ColId,
    )
}

/// `ALTER TABLESPACE name {SET | RESET} (option, ...)` (`AlterTblSpcStmt`,
/// gram.y L9357-L9378). Both take a `reloptions` (L3068-L3070), which
/// has at least one option, and RESET's may have values too.
pub(crate) fn alter_table_space_options_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, AlterTableSpaceOptionsStmt>,
) -> R {
    let tag = NodeTag::AlterTableSpaceOptionsStmt;
    p.kw("ALTER TABLESPACE");
    p.req_name(s.tablespacename(), tag, Class::ColId)?;
    let options = s.options();
    if options.is_empty() {
        return Err(invalid(Some(tag), "ALTER TABLESPACE without options"));
    }
    p.kw(if s.is_reset() { "RESET" } else { "SET" });
    reloptions(p, options);
    Ok(())
}
