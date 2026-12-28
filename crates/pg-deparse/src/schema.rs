//! CREATE SCHEMA, with the statements that create objects in it.

use pg_ast::view::{NodeRef, View};
use pg_ast::{CreateSchemaStmt, NodeTag};

use crate::machine::{Printer, R, Role, Sep, invalid};
use crate::out::Class;

/// `CREATE SCHEMA [IF NOT EXISTS] [name] [AUTHORIZATION RoleSpec]
/// [elements]` (`CreateSchemaStmt`, gram.y L1517-L1572): a name, a
/// role, or both (`opt_single_name`, L1123-L1126).
///
/// The elements follow one another with nothing between them
/// (`OptSchemaEltList`, L1574-L1581), each a CREATE TABLE, CREATE INDEX,
/// CREATE SEQUENCE, CREATE TRIGGER, GRANT or CREATE VIEW (`schema_stmt`,
/// L1587-L1594). Each statement ends where the next one's CREATE or
/// GRANT, both reserved words, begins. IF NOT EXISTS takes no elements:
/// its actions refuse them.
pub(crate) fn create_schema_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateSchemaStmt>) -> R {
    let tag = NodeTag::CreateSchemaStmt;
    let elements = s.schema_elts();
    if s.if_not_exists() && !elements.is_empty() {
        return Err(invalid(
            Some(tag),
            "CREATE SCHEMA IF NOT EXISTS with elements, which its action refuses",
        ));
    }
    for e in elements.iter() {
        match e {
            Some(
                NodeRef::CreateStmt(_)
                | NodeRef::IndexStmt(_)
                | NodeRef::CreateSeqStmt(_)
                | NodeRef::CreateTrigStmt(_)
                | NodeRef::ViewStmt(_),
            ) => {}
            Some(NodeRef::GrantStmt(g)) if g.is_grant() => {}
            Some(other) => {
                return Err(invalid(
                    Some(other.tag()),
                    "a schema's element that is no CREATE TABLE, INDEX, SEQUENCE, TRIGGER \
                     or VIEW, or GRANT",
                ));
            }
            None => return Err(invalid(Some(tag), "a schema's element that is NULL")),
        }
    }
    p.kw("CREATE SCHEMA");
    if s.if_not_exists() {
        p.kw("IF NOT EXISTS");
    }
    match (s.schemaname(), s.authrole()) {
        (name, Some(role)) => {
            if let Some(name) = name {
                p.name(name, Class::ColId)?;
            }
            p.kw("AUTHORIZATION");
            p.node(NodeRef::RoleSpec(role), Role::RoleSpec);
        }
        (Some(name), None) => p.name(name, Class::ColId)?,
        (None, None) => {
            return Err(invalid(Some(tag), "CREATE SCHEMA without a name or a role"));
        }
    }
    p.list(elements, Sep::Nothing, Role::Stmt);
    Ok(())
}
