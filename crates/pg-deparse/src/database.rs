//! Databases: CREATE, ALTER and DROP DATABASE, ALTER DATABASE's SET and
//! RESET, and its REFRESH COLLATION VERSION.

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{
    AlterDatabaseRefreshCollStmt, AlterDatabaseSetStmt, AlterDatabaseStmt, CreatedbStmt, DefElem,
    DropdbStmt, NodeTag,
};

use crate::machine::{Printer, R, invalid};
use crate::out::{Class, Punct};
use crate::parts::{if_exists, numeric_only, plain_def_elem, set_reset_clause};

/// `CREATE DATABASE name [option ...]` (gram.y L11384-L11393). `WITH`
/// before the options (`opt_with`, L1178-L1181) leaves nothing in the
/// tree.
pub(crate) fn createdb_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreatedbStmt>) -> R {
    p.kw("CREATE DATABASE");
    p.req_name(s.dbname(), NodeTag::CreatedbStmt, Class::ColId)?;
    createdb_opt_list(p, s.options())
}

/// `ALTER DATABASE name [option ...]` (`AlterDatabaseStmt`, gram.y
/// L11457-L11472), with or without `WITH`, and with no option at all.
/// `ALTER DATABASE name SET TABLESPACE name` (L11473-L11481) gives the
/// tree of the option `TABLESPACE 'name'`, and prints as it; dbcommands.c
/// takes either as the move to another tablespace.
pub(crate) fn alter_database_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterDatabaseStmt>) -> R {
    p.kw("ALTER DATABASE");
    p.req_name(s.dbname(), NodeTag::AlterDatabaseStmt, Class::ColId)?;
    createdb_opt_list(p, s.options())
}

/// `ALTER DATABASE name REFRESH COLLATION VERSION` (`AlterDatabaseStmt`,
/// gram.y L11482-L11488).
pub(crate) fn alter_database_refresh_coll_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, AlterDatabaseRefreshCollStmt>,
) -> R {
    p.kw("ALTER DATABASE");
    p.req_name(
        s.dbname(),
        NodeTag::AlterDatabaseRefreshCollStmt,
        Class::ColId,
    )?;
    p.kw("REFRESH COLLATION VERSION");
    Ok(())
}

/// `ALTER DATABASE name {SET ... | RESET ...}` (`AlterDatabaseSetStmt`,
/// gram.y L11491-L11500).
pub(crate) fn alter_database_set_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, AlterDatabaseSetStmt>,
) -> R {
    let tag = NodeTag::AlterDatabaseSetStmt;
    p.kw("ALTER DATABASE");
    p.req_name(s.dbname(), tag, Class::ColId)?;
    let set = s
        .setstmt()
        .ok_or_else(|| invalid(Some(tag), "ALTER DATABASE SET without a SET or RESET"))?;
    set_reset_clause(p, NodeRef::VariableSetStmt(set))
}

/// `DROP DATABASE [IF EXISTS] name [WITH (FORCE, ...)]` (gram.y
/// L11510-L11546). Each option is a `drop_option` (L11563-L11568), and
/// `WITH` before them (`opt_with`) leaves nothing in the tree.
pub(crate) fn dropdb_stmt<'a>(p: &mut Printer<'a>, s: View<'a, DropdbStmt>) -> R {
    p.kw("DROP DATABASE");
    if_exists(p, s.missing_ok());
    p.req_name(s.dbname(), NodeTag::DropdbStmt, Class::ColId)?;
    let options = s.options();
    if options.is_empty() {
        return Ok(());
    }
    p.kw("WITH");
    p.p(Punct::Open);
    for (i, option) in options.iter().enumerate() {
        let d = option_elem(option, "a DROP DATABASE option that is not a DefElem")?;
        if d.defname() != Some("force") || d.arg().is_some() {
            return Err(invalid(
                Some(NodeTag::DefElem),
                "an option that drop_option does not give",
            ));
        }
        if i > 0 {
            p.p(Punct::Comma);
        }
        p.kw("FORCE");
    }
    p.p(Punct::Close);
    Ok(())
}

/// `createdb_opt_list` (gram.y L11395-L11398), which CREATE and ALTER
/// DATABASE share: each option a `createdb_opt_item` (L11405-L11418),
/// `name [=] value`, in the order written.
///
/// The name is what `createdb_opt_name` (L11431-L11439) gives: an
/// `IDENT`, or one of six keywords in lower case, `CONNECTION LIMIT` as
/// `connection_limit`. An `IDENT` of the same text gives the same tree,
/// so those names print as their keywords. The value is a number
/// (`NumericOnly`, L5075-L5086), nothing for `DEFAULT`, or a `String`
/// (`opt_boolean_or_string`, L1828-L1838), which `TRUE`, `FALSE`, `ON`,
/// a word and a string all give, so it prints as a string.
fn createdb_opt_list<'a>(p: &mut Printer<'a>, options: ListRef<'a>) -> R {
    for option in options.iter() {
        let d = option_elem(option, "a database's option that is not a DefElem")?;
        match d.defname() {
            Some("connection_limit") => p.kw("CONNECTION LIMIT"),
            Some("encoding") => p.kw("ENCODING"),
            Some("location") => p.kw("LOCATION"),
            Some("owner") => p.kw("OWNER"),
            Some("tablespace") => p.kw("TABLESPACE"),
            Some("template") => p.kw("TEMPLATE"),
            name => p.req_name(name, NodeTag::DefElem, Class::Ident)?,
        }
        match d.arg() {
            None => p.kw("DEFAULT"),
            Some(NodeRef::String(value)) => p.string(value.sval()),
            Some(number) => numeric_only(p, number)?,
        }
    }
    Ok(())
}

/// An option of a database's statement: a `DefElem` without a namespace
/// or an action.
fn option_elem<'a>(
    option: Option<NodeRef<'a>>,
    what: &'static str,
) -> Result<View<'a, DefElem>, crate::DeparseError> {
    let option = option.ok_or_else(|| invalid(Some(NodeTag::DefElem), "an option that is NULL"))?;
    plain_def_elem(option, what)
}
