//! Foreign data: CREATE and ALTER FOREIGN DATA WRAPPER, CREATE and ALTER
//! SERVER, CREATE, ALTER and DROP USER MAPPING, and IMPORT FOREIGN
//! SCHEMA.

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{
    AlterFdwStmt, AlterForeignServerStmt, AlterUserMappingStmt, CreateFdwStmt,
    CreateForeignServerStmt, CreateUserMappingStmt, DropUserMappingStmt, ImportForeignSchemaStmt,
    ImportForeignSchemaType, NodeTag, RoleSpec,
};

use crate::machine::{Printer, R, Role, invalid};
use crate::out::{Class, Punct};
use crate::parts::{alter_generic_options, generic_options, plain_def_elem, relation_expr};

/// The `DefElem` names of `fdw_option` (gram.y L5461-L5466), each with
/// its keyword: `HANDLER` and `VALIDATOR`.
#[cfg(feature = "pg18")]
const FDW_OPTIONS: &[(&str, &str)] = &[("handler", "HANDLER"), ("validator", "VALIDATOR")];

/// PostgreSQL 19's `fdw_option` adds `CONNECTION` (gram.y L5541-L5548
/// at REL_19_0).
#[cfg(not(feature = "pg18"))]
const FDW_OPTIONS: &[(&str, &str)] = &[
    ("handler", "HANDLER"),
    ("validator", "VALIDATOR"),
    ("connection", "CONNECTION"),
];

/// `CREATE FOREIGN DATA WRAPPER name [fdw_options] [OPTIONS (...)]`
/// (gram.y L5450-L5459).
pub(crate) fn create_fdw_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateFdwStmt>) -> R {
    p.kw("CREATE FOREIGN DATA WRAPPER");
    p.req_name(s.fdwname(), NodeTag::CreateFdwStmt, Class::ColId)?;
    fdw_options(p, s.func_options())?;
    generic_options(p, s.options());
    Ok(())
}

/// `ALTER FOREIGN DATA WRAPPER name` with `fdw_options`, `OPTIONS
/// (...)` or both (gram.y L5485-L5503): the first form takes
/// `opt_fdw_options` (L5473-L5476) and `alter_generic_options`, whose
/// list has an element at least, and the second `fdw_options` alone.
pub(crate) fn alter_fdw_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterFdwStmt>) -> R {
    let tag = NodeTag::AlterFdwStmt;
    if s.func_options().is_empty() && s.options().is_empty() {
        return Err(invalid(
            Some(tag),
            "ALTER FOREIGN DATA WRAPPER that changes nothing",
        ));
    }
    p.kw("ALTER FOREIGN DATA WRAPPER");
    p.req_name(s.fdwname(), tag, Class::ColId)?;
    fdw_options(p, s.func_options())?;
    if !s.options().is_empty() {
        alter_generic_options(p, s.options());
    }
    Ok(())
}

/// Each `fdw_option` (gram.y L5461-L5466): `HANDLER handler_name`, whose
/// `DefElem` holds the name's list (`handler_name`, L5141-L5144), or
/// `NO HANDLER`, whose `DefElem` holds nothing; `VALIDATOR` the same.
fn fdw_options<'a>(p: &mut Printer<'a>, options: ListRef<'a>) -> R {
    let tag = NodeTag::DefElem;
    for option in options.iter() {
        let option =
            option.ok_or_else(|| invalid(Some(tag), "a wrapper's function option that is NULL"))?;
        let d = plain_def_elem(option, "a wrapper's function option that is not a DefElem")?;
        let word = FDW_OPTIONS
            .iter()
            .find(|(name, _)| d.defname() == Some(*name))
            .map(|&(_, word)| word)
            .ok_or_else(|| {
                invalid(
                    Some(tag),
                    "a wrapper's function option that fdw_option does not give",
                )
            })?;
        match d.arg() {
            None => {
                p.kw("NO");
                p.kw(word);
            }
            Some(NodeRef::List(l)) => {
                p.kw(word);
                p.dotted(l.items(), Class::ColId, tag)?;
            }
            Some(_) => {
                return Err(invalid(
                    Some(tag),
                    "a wrapper's function that is not a list of names",
                ));
            }
        }
    }
    Ok(())
}

/// `CREATE SERVER [IF NOT EXISTS] name [TYPE 'type'] [VERSION 'version']
/// FOREIGN DATA WRAPPER name [OPTIONS (...)]` (gram.y L5582-L5608, with
/// `opt_type`, L5610-L5613). `VERSION NULL` (`foreign_server_version`,
/// L5616-L5619) gives the tree that no version gives
/// (`opt_foreign_server_version`, L5621-L5624), and prints as nothing.
pub(crate) fn create_foreign_server_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, CreateForeignServerStmt>,
) -> R {
    let tag = NodeTag::CreateForeignServerStmt;
    p.kw("CREATE SERVER");
    if s.if_not_exists() {
        p.kw("IF NOT EXISTS");
    }
    p.req_name(s.servername(), tag, Class::ColId)?;
    if let Some(servertype) = s.servertype() {
        p.kw("TYPE");
        p.string(servertype);
    }
    if let Some(version) = s.version() {
        p.kw("VERSION");
        p.string(version);
    }
    p.kw("FOREIGN DATA WRAPPER");
    p.req_name(s.fdwname(), tag, Class::ColId)?;
    generic_options(p, s.options());
    Ok(())
}

/// `ALTER SERVER name` with a version, `OPTIONS (...)` or both (gram.y
/// L5633-L5660). The version is `VERSION 'version'` or `VERSION NULL`
/// (`foreign_server_version`, L5616-L5619), and since NULL is both the
/// latter and no version, `has_version` says which forms gave one.
pub(crate) fn alter_foreign_server_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, AlterForeignServerStmt>,
) -> R {
    let tag = NodeTag::AlterForeignServerStmt;
    if !s.has_version() {
        if s.version().is_some() {
            return Err(invalid(Some(tag), "a server's version without has_version"));
        }
        if s.options().is_empty() {
            return Err(invalid(Some(tag), "ALTER SERVER that changes nothing"));
        }
    }
    p.kw("ALTER SERVER");
    p.req_name(s.servername(), tag, Class::ColId)?;
    if s.has_version() {
        p.kw("VERSION");
        match s.version() {
            Some(version) => p.string(version),
            None => p.kw("NULL"),
        }
    }
    if !s.options().is_empty() {
        alter_generic_options(p, s.options());
    }
    Ok(())
}

/// `CREATE USER MAPPING [IF NOT EXISTS] FOR auth_ident SERVER name
/// [OPTIONS (...)]` (gram.y L5813-L5833).
pub(crate) fn create_user_mapping_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, CreateUserMappingStmt>,
) -> R {
    p.kw("CREATE USER MAPPING");
    if s.if_not_exists() {
        p.kw("IF NOT EXISTS");
    }
    for_user_server(p, s.user(), s.servername(), NodeTag::CreateUserMappingStmt)?;
    generic_options(p, s.options());
    Ok(())
}

/// `ALTER USER MAPPING FOR auth_ident SERVER name OPTIONS (...)` (gram.y
/// L5876-L5885).
pub(crate) fn alter_user_mapping_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, AlterUserMappingStmt>,
) -> R {
    let tag = NodeTag::AlterUserMappingStmt;
    if s.options().is_empty() {
        return Err(invalid(Some(tag), "ALTER USER MAPPING without OPTIONS"));
    }
    p.kw("ALTER USER MAPPING");
    for_user_server(p, s.user(), s.servername(), tag)?;
    alter_generic_options(p, s.options());
    Ok(())
}

/// `DROP USER MAPPING [IF EXISTS] FOR auth_ident SERVER name` (gram.y
/// L5849-L5867).
pub(crate) fn drop_user_mapping_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, DropUserMappingStmt>,
) -> R {
    p.kw("DROP USER MAPPING");
    if s.missing_ok() {
        p.kw("IF EXISTS");
    }
    for_user_server(p, s.user(), s.servername(), NodeTag::DropUserMappingStmt)
}

/// `FOR auth_ident SERVER name`. `auth_ident` (gram.y L5836-L5838) is a
/// `RoleSpec` or `USER`, which gives `CURRENT_USER`'s tree and prints as
/// it.
fn for_user_server<'a>(
    p: &mut Printer<'a>,
    user: Option<View<'a, RoleSpec>>,
    server: Option<&'a str>,
    tag: NodeTag,
) -> R {
    let user = user.ok_or_else(|| invalid(Some(tag), "a user mapping without its user"))?;
    p.kw("FOR");
    p.node(NodeRef::RoleSpec(user), Role::RoleSpec);
    p.kw("SERVER");
    p.req_name(server, tag, Class::ColId)
}

/// `IMPORT FOREIGN SCHEMA name [{LIMIT TO | EXCEPT} (relation_expr,
/// ...)] FROM SERVER name INTO name [OPTIONS (...)]` (gram.y
/// L5767-L5781, with `import_qualification_type`, L5783-L5786, and
/// `import_qualification`, L5788-L5804): a list of tables with `LIMIT
/// TO` and `EXCEPT`, and none without.
pub(crate) fn import_foreign_schema_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, ImportForeignSchemaStmt>,
) -> R {
    let tag = NodeTag::ImportForeignSchemaStmt;
    let tables = s.table_list();
    let qualification = match s.list_type() {
        ImportForeignSchemaType::FdwImportSchemaAll => None,
        ImportForeignSchemaType::FdwImportSchemaLimitTo => Some("LIMIT TO"),
        ImportForeignSchemaType::FdwImportSchemaExcept => Some("EXCEPT"),
    };
    if qualification.is_some() == tables.is_empty() {
        return Err(invalid(
            Some(tag),
            "a list of tables that import_qualification does not give",
        ));
    }
    p.kw("IMPORT FOREIGN SCHEMA");
    p.req_name(s.remote_schema(), tag, Class::ColId)?;
    if let Some(words) = qualification {
        p.kw(words);
        p.p(Punct::Open);
        for (i, table) in tables.iter().enumerate() {
            if i > 0 {
                p.p(Punct::Comma);
            }
            let Some(NodeRef::RangeVar(rel)) = table else {
                return Err(invalid(Some(tag), "a table to import that is no RangeVar"));
            };
            relation_expr(p, rel)?;
        }
        p.p(Punct::Close);
    }
    p.kw("FROM SERVER");
    p.req_name(s.server_name(), tag, Class::ColId)?;
    p.kw("INTO");
    p.req_name(s.local_schema(), tag, Class::ColId)?;
    generic_options(p, s.options());
    Ok(())
}
