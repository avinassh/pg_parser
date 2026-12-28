//! Roles: CREATE ROLE, USER and GROUP, ALTER ROLE and ALTER GROUP, ALTER
//! ROLE's SET and RESET, and DROP ROLE.

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{
    AlterRoleSetStmt, AlterRoleStmt, CreateRoleStmt, DropRoleStmt, NodeTag, RoleStmtType,
};

use crate::machine::{Printer, R, Role, invalid};
use crate::out::Class;
use crate::parts::{plain_def_elem, role_list, set_reset_clause};

/// `CREATE ROLE`, `CREATE USER` or `CREATE GROUP` (gram.y L1165-L1175,
/// L1322-L1332, L1474-L1484):
///
/// ```text
/// CREATE {ROLE | USER | GROUP} name [option ...]
/// ```
///
/// `WITH` before the options (`opt_with`, L1178-L1181) leaves nothing in
/// the tree. The name is a `RoleId` (L17461-L17500): a `RoleSpec`'s
/// name, which is never `public` or `none` (L17502-L17542).
pub(crate) fn create_role_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateRoleStmt>) -> R {
    let tag = NodeTag::CreateRoleStmt;
    let kind = match s.stmt_type() {
        RoleStmtType::RolestmtRole => "ROLE",
        RoleStmtType::RolestmtUser => "USER",
        RoleStmtType::RolestmtGroup => "GROUP",
    };
    let name = s
        .role()
        .ok_or_else(|| invalid(Some(tag), "CREATE ROLE without a name"))?;
    if name == "public" || name == "none" {
        return Err(invalid(
            Some(tag),
            "a role named public or none, which RoleId refuses",
        ));
    }
    p.kw("CREATE");
    p.kw(kind);
    p.name(name, Class::NonReserved)?;
    options(p, s.options(), Options::Create)
}

/// `ALTER ROLE` or `ALTER USER` (gram.y L1341-L1360), whose `action` is
/// +1, or `ALTER GROUP ... {ADD | DROP} USER` (L1493-L1504), whose one
/// option is the list of members:
///
/// ```text
/// ALTER ROLE role [option ...]
/// ALTER GROUP role DROP USER role [, ...]
/// ```
///
/// `ALTER GROUP ... ADD USER` gives the tree of ALTER ROLE's `USER`
/// option, and prints as that.
pub(crate) fn alter_role_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterRoleStmt>) -> R {
    let tag = NodeTag::AlterRoleStmt;
    let role = s
        .role()
        .ok_or_else(|| invalid(Some(tag), "ALTER ROLE without a role"))?;
    match s.action() {
        1 => {
            p.kw("ALTER ROLE");
            p.node(NodeRef::RoleSpec(role), Role::RoleSpec);
            options(p, s.options(), Options::Alter)
        }
        -1 => {
            let bad = || {
                invalid(
                    Some(tag),
                    "ALTER GROUP DROP USER without its one list of members",
                )
            };
            let mut items = s.options().iter();
            let (Some(Some(only)), None) = (items.next(), items.next()) else {
                return Err(bad());
            };
            let d = plain_def_elem(only, "a role's option that is not a DefElem")?;
            let (Some("rolemembers"), Some(NodeRef::List(members))) = (d.defname(), d.arg()) else {
                return Err(bad());
            };
            p.kw("ALTER GROUP");
            p.node(NodeRef::RoleSpec(role), Role::RoleSpec);
            p.kw("DROP USER");
            role_list(p, members.items(), tag)
        }
        _ => Err(invalid(
            Some(tag),
            "ALTER ROLE whose action is neither +1 nor -1",
        )),
    }
}

/// `ALTER ROLE {role | ALL} [IN DATABASE name] {SET ... | RESET ...}`
/// (gram.y L1367-L1404, with `opt_in_database`, L1362-L1365); ALTER
/// USER gives the same tree.
pub(crate) fn alter_role_set_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterRoleSetStmt>) -> R {
    let tag = NodeTag::AlterRoleSetStmt;
    p.kw("ALTER ROLE");
    match s.role() {
        Some(role) => p.node(NodeRef::RoleSpec(role), Role::RoleSpec),
        None => p.kw("ALL"),
    }
    if let Some(database) = s.database() {
        p.kw("IN DATABASE");
        p.name(database, Class::ColId)?;
    }
    let set = s
        .setstmt()
        .ok_or_else(|| invalid(Some(tag), "ALTER ROLE SET without a SET or RESET"))?;
    set_reset_clause(p, NodeRef::VariableSetStmt(set))
}

/// `DROP ROLE [IF EXISTS] role [, ...]` (gram.y L1416-L1465); DROP USER
/// and DROP GROUP give the same tree.
pub(crate) fn drop_role_stmt<'a>(p: &mut Printer<'a>, s: View<'a, DropRoleStmt>) -> R {
    p.kw("DROP ROLE");
    if s.missing_ok() {
        p.kw("IF EXISTS");
    }
    role_list(p, s.roles(), NodeTag::DropRoleStmt)
}

/// The list of options a statement takes: CREATE's (`CreateOptRoleElem`,
/// gram.y L1290-L1313) holds ALTER's (`AlterOptRoleElem`, L1198-L1288)
/// and four more.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Options {
    Create,
    Alter,
}

/// `OptRoleList` or `AlterOptRoleList` (gram.y L1188-L1196): each option
/// in the one spelling of its `DefElem`. `ENCRYPTED PASSWORD` gives the
/// tree of `PASSWORD`, `ROLE` and `USER` that of members (ALTER has only
/// `USER`), and `IN GROUP` that of `IN ROLE`.
fn options<'a>(p: &mut Printer<'a>, options: ListRef<'a>, list: Options) -> R {
    let tag = NodeTag::DefElem;
    let bad = || invalid(Some(tag), "a role's option that its list does not give");
    let create = list == Options::Create;
    for option in options.iter() {
        let option = option.ok_or_else(|| invalid(Some(tag), "a role's option that is NULL"))?;
        let d = plain_def_elem(option, "a role's option that is not a DefElem")?;
        let name = d.defname().ok_or_else(bad)?;
        match (name, d.arg()) {
            ("password", None) => p.kw("PASSWORD NULL"),
            ("password", Some(NodeRef::String(s))) => {
                p.kw("PASSWORD");
                p.string(s.sval());
            }
            ("validUntil", Some(NodeRef::String(s))) => {
                p.kw("VALID UNTIL");
                p.string(s.sval());
            }
            // `SignedIconst`, whose `- Iconst` reaches -2147483647 at most.
            ("connectionlimit", Some(NodeRef::Integer(i))) if i.ival() != i32::MIN => {
                p.kw("CONNECTION LIMIT");
                p.int(i64::from(i.ival()));
            }
            // `Iconst`, which is never negative.
            ("sysid", Some(NodeRef::Integer(i))) if create && i.ival() >= 0 => {
                p.kw("SYSID");
                p.int(i64::from(i.ival()));
            }
            ("rolemembers", Some(NodeRef::List(l))) => {
                p.kw(if create { "ROLE" } else { "USER" });
                role_list(p, l.items(), tag)?;
            }
            ("adminmembers", Some(NodeRef::List(l))) if create => {
                p.kw("ADMIN");
                role_list(p, l.items(), tag)?;
            }
            ("addroleto", Some(NodeRef::List(l))) if create => {
                p.kw("IN ROLE");
                role_list(p, l.items(), tag)?;
            }
            (_, Some(NodeRef::Boolean(b))) => p.kw(flag(name, b.boolval()).ok_or_else(bad)?),
            _ => return Err(bad()),
        }
    }
    Ok(())
}

/// The options with a `Boolean`: `INHERIT`, and the words of
/// `AlterOptRoleElem` that are no keywords, which reach gram.y as an
/// `IDENT` (L1243-L1287).
fn flag(name: &str, on: bool) -> Option<&'static str> {
    Some(match (name, on) {
        ("superuser", true) => "SUPERUSER",
        ("superuser", false) => "NOSUPERUSER",
        ("createrole", true) => "CREATEROLE",
        ("createrole", false) => "NOCREATEROLE",
        ("isreplication", true) => "REPLICATION",
        ("isreplication", false) => "NOREPLICATION",
        ("createdb", true) => "CREATEDB",
        ("createdb", false) => "NOCREATEDB",
        ("canlogin", true) => "LOGIN",
        ("canlogin", false) => "NOLOGIN",
        ("bypassrls", true) => "BYPASSRLS",
        ("bypassrls", false) => "NOBYPASSRLS",
        ("inherit", true) => "INHERIT",
        ("inherit", false) => "NOINHERIT",
        _ => return None,
    })
}
