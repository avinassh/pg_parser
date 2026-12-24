//! Privileges: GRANT and REVOKE on objects.

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{DropBehavior, GrantStmt, GrantTargetType, NodeTag, ObjectType};

use crate::machine::{Printer, R, Role, Sep, invalid};
use crate::out::{Class, Punct};
use crate::parts::{drop_behavior, numeric_only, role_list, role_spec, var_name};
use crate::{object, select};

/// `GRANT` or `REVOKE` on objects (`GrantStmt` and `RevokeStmt`, gram.y
/// L7640-L7690):
///
/// ```text
/// GRANT privileges ON privilege_target TO grantee [, ...]
///   [WITH GRANT OPTION] [GRANTED BY role]
/// REVOKE [GRANT OPTION FOR] privileges ON privilege_target
///   FROM grantee [, ...] [GRANTED BY role] [CASCADE]
/// ```
///
/// A tree of default privileges (`ACL_TARGET_DEFAULTS`) is only ever
/// ALTER DEFAULT PRIVILEGES's action.
pub(crate) fn grant_stmt<'a>(p: &mut Printer<'a>, s: View<'a, GrantStmt>) -> R {
    if s.targtype() == GrantTargetType::AclTargetDefaults {
        return Err(invalid(
            Some(NodeTag::GrantStmt),
            "default privileges outside ALTER DEFAULT PRIVILEGES",
        ));
    }
    grant(p, s)
}

/// GRANT or REVOKE on objects. `GRANT` leaves the drop behavior unset,
/// and `GROUP` before a grantee (`grantee`, L7994-L7997) leaves nothing
/// in the tree.
fn grant<'a>(p: &mut Printer<'a>, s: View<'a, GrantStmt>) -> R {
    let tag = NodeTag::GrantStmt;
    if s.is_grant() {
        if s.behavior() != DropBehavior::DropRestrict {
            return Err(invalid(Some(tag), "GRANT with CASCADE"));
        }
        p.kw("GRANT");
    } else {
        p.kw("REVOKE");
        if s.grant_option() {
            p.kw("GRANT OPTION FOR");
        }
    }
    privileges(p, s.privileges())?;
    p.kw("ON");
    target(p, s)?;
    p.kw(if s.is_grant() { "TO" } else { "FROM" });
    role_list(p, s.grantees(), tag)?;
    if s.is_grant() && s.grant_option() {
        p.kw("WITH GRANT OPTION");
    }
    if let Some(grantor) = s.grantor() {
        p.kw("GRANTED BY");
        role_spec(p, NodeRef::RoleSpec(grantor))?;
    }
    if !s.is_grant() {
        drop_behavior(p, s.behavior());
    }
    Ok(())
}

/// `privileges` (gram.y L7702-L7724): `ALL` or `ALL PRIVILEGES`, which
/// leave no list, `ALL (column, ...)`, one `AccessPriv` without a name,
/// or a list of privileges.
fn privileges<'a>(p: &mut Printer<'a>, list: ListRef<'a>) -> R {
    let tag = NodeTag::AccessPriv;
    if list.is_empty() {
        p.kw("ALL");
        return Ok(());
    }
    for (i, node) in list.iter().enumerate() {
        let Some(NodeRef::AccessPriv(a)) = node else {
            return Err(invalid(Some(tag), "a privilege that is not an AccessPriv"));
        };
        if i > 0 {
            p.p(Punct::Comma);
        }
        match a.priv_name() {
            Some(name) => privilege(p, name, a.cols())?,
            // `columnList` (L4421-L4424) is never empty.
            None if list.len() == 1 && !a.cols().is_empty() => {
                p.kw("ALL");
                p.name_list(a.cols(), Class::ColId);
            }
            None => {
                return Err(invalid(
                    Some(tag),
                    "ALL without its columns, or among other privileges",
                ));
            }
        }
    }
    Ok(())
}

/// The privileges that print as their keywords: `SELECT`, `REFERENCES`
/// and `CREATE`, which are reserved and have rules of their own
/// (`privilege`, L7730-L7769), and the others that
/// `string_to_privilege` knows (aclchk.c L2567-L2605 at the pin, not
/// vendored), which `privilege` reads as a `ColId`. Each is the
/// privilege's name in upper case, which the scanner folds back.
const PRIVILEGES: [(&str, &str); 15] = [
    ("select", "SELECT"),
    ("references", "REFERENCES"),
    ("create", "CREATE"),
    ("insert", "INSERT"),
    ("update", "UPDATE"),
    ("delete", "DELETE"),
    ("truncate", "TRUNCATE"),
    ("trigger", "TRIGGER"),
    ("execute", "EXECUTE"),
    ("usage", "USAGE"),
    ("temporary", "TEMPORARY"),
    ("temp", "TEMP"),
    ("connect", "CONNECT"),
    ("set", "SET"),
    ("maintain", "MAINTAIN"),
];

/// A privilege (`privilege`, L7730-L7769) and its columns
/// (`opt_column_list`, L4416-L4419): `ALTER SYSTEM`, which takes none,
/// or a privilege's keyword, or any other name, which only
/// `string_to_privilege` refuses, when the statement runs.
fn privilege<'a>(p: &mut Printer<'a>, name: &'a str, cols: ListRef<'a>) -> R {
    if name == "alter system" && cols.is_empty() {
        p.kw("ALTER SYSTEM");
        return Ok(());
    }
    match PRIVILEGES.iter().find(|(n, _)| *n == name) {
        Some(&(_, word)) => p.kw(word),
        None => p.name(name, Class::ColId)?,
    }
    if !cols.is_empty() {
        p.name_list(cols, Class::ColId);
    }
    Ok(())
}

/// How `privilege_target` names objects of each type.
#[derive(Clone, Copy)]
enum Objects {
    /// `qualified_name_list` (L17297-L17300).
    Relations,
    /// `name_list` (L17320-L17324).
    Names,
    /// `any_name_list` (L7099-L7102).
    AnyNames,
    /// `function_with_argtypes_list` (L8434-L8438).
    Functions,
    /// `NumericOnly_list` (L5088-L5090).
    Numbers,
    /// `parameter_name_list` (L7771-L7791): `ColId`s that `psprintf`
    /// joins with dots, as `var_name`'s are.
    Parameters,
}

/// `privilege_target` (gram.y L7797-L7986). A table's names print after
/// `TABLE`, which gives the same tree as names alone.
fn target<'a>(p: &mut Printer<'a>, s: View<'a, GrantStmt>) -> R {
    let tag = NodeTag::GrantStmt;
    let objects = s.objects();
    if objects.is_empty() {
        return Err(invalid(Some(tag), "GRANT or REVOKE on no object"));
    }
    if s.targtype() == GrantTargetType::AclTargetAllInSchema {
        p.kw(match s.objtype() {
            ObjectType::ObjectTable => "ALL TABLES IN SCHEMA",
            ObjectType::ObjectSequence => "ALL SEQUENCES IN SCHEMA",
            ObjectType::ObjectFunction => "ALL FUNCTIONS IN SCHEMA",
            ObjectType::ObjectProcedure => "ALL PROCEDURES IN SCHEMA",
            ObjectType::ObjectRoutine => "ALL ROUTINES IN SCHEMA",
            _ => {
                return Err(invalid(
                    Some(tag),
                    "all objects in a schema of a type that gram.y does not name",
                ));
            }
        });
        p.list(objects, Sep::Comma, Role::Name(Class::ColId));
        return Ok(());
    }
    let (word, kind) = match s.objtype() {
        ObjectType::ObjectTable => ("TABLE", Objects::Relations),
        ObjectType::ObjectSequence => ("SEQUENCE", Objects::Relations),
        ObjectType::ObjectFdw => ("FOREIGN DATA WRAPPER", Objects::Names),
        ObjectType::ObjectForeignServer => ("FOREIGN SERVER", Objects::Names),
        ObjectType::ObjectFunction => ("FUNCTION", Objects::Functions),
        ObjectType::ObjectProcedure => ("PROCEDURE", Objects::Functions),
        ObjectType::ObjectRoutine => ("ROUTINE", Objects::Functions),
        ObjectType::ObjectDatabase => ("DATABASE", Objects::Names),
        ObjectType::ObjectDomain => ("DOMAIN", Objects::AnyNames),
        ObjectType::ObjectLanguage => ("LANGUAGE", Objects::Names),
        ObjectType::ObjectLargeobject => ("LARGE OBJECT", Objects::Numbers),
        ObjectType::ObjectParameterAcl => ("PARAMETER", Objects::Parameters),
        ObjectType::ObjectSchema => ("SCHEMA", Objects::Names),
        ObjectType::ObjectTablespace => ("TABLESPACE", Objects::Names),
        ObjectType::ObjectType => ("TYPE", Objects::AnyNames),
        _ => {
            return Err(invalid(
                Some(tag),
                "privileges on a type of object that gram.y does not name",
            ));
        }
    };
    p.kw(word);
    if let Objects::Names = kind {
        p.list(objects, Sep::Comma, Role::Name(Class::ColId));
        return Ok(());
    }
    for (i, node) in objects.iter().enumerate() {
        let node = node.ok_or_else(|| invalid(Some(tag), "a NULL object"))?;
        if i > 0 {
            p.p(Punct::Comma);
        }
        match (kind, node) {
            (Objects::Relations, _) => select::plain_rel(p, node)?,
            (Objects::AnyNames, NodeRef::List(l)) => p.dotted(l.items(), Class::ColId, tag)?,
            (Objects::Functions, NodeRef::ObjectWithArgs(o)) => {
                object::function_with_argtypes(p, o)?;
            }
            (Objects::Numbers, _) => numeric_only(p, node)?,
            (Objects::Parameters, NodeRef::String(name)) => var_name(p, name.sval(), tag)?,
            _ => {
                return Err(invalid(
                    Some(tag),
                    "an object that is not what gram.y builds for its type",
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::PRIVILEGES;
    use crate::out::{Class, is_bare};

    /// Each keyword reads back as its name: the name in upper case, and
    /// a `ColId` but where gram.y has a rule for the keyword.
    #[test]
    fn keywords_read_back_as_their_names() {
        for (name, word) in PRIVILEGES {
            assert_eq!(name.to_ascii_uppercase(), word);
            let own_rule = ["select", "references", "create"].contains(&name);
            assert!(own_rule || is_bare(name, Class::ColId), "{name}");
        }
    }
}
