//! Subscriptions: CREATE, ALTER and DROP SUBSCRIPTION.

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{
    AlterSubscriptionStmt, AlterSubscriptionType as Kind, CreateSubscriptionStmt,
    DropSubscriptionStmt, NodeTag,
};

use crate::DeparseError;
use crate::machine::{Printer, R, Role, Sep, invalid};
use crate::out::Class;
use crate::parts::{
    built, definition, drop_behavior, if_exists, opt_definition, plain_def_elem, raw,
};

/// `CREATE SUBSCRIPTION` (gram.y L10823-L10834):
///
/// ```text
/// CREATE SUBSCRIPTION name CONNECTION 'conninfo'
///   PUBLICATION publication [, ...] [WITH (option [= value], ...)]
/// ```
///
/// PostgreSQL 19 also takes `SERVER name` in place of the connection
/// (L11034-L11055 at REL_19_0).
pub(crate) fn create_subscription_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, CreateSubscriptionStmt>,
) -> R {
    let tag = NodeTag::CreateSubscriptionStmt;
    p.kw("CREATE SUBSCRIPTION");
    p.req_name(s.subname(), tag, Class::ColId)?;
    #[cfg(feature = "pg18")]
    let server: Option<&str> = None;
    #[cfg(not(feature = "pg18"))]
    let server = s.servername();
    match (s.conninfo(), server) {
        (Some(conninfo), None) => {
            p.kw("CONNECTION");
            p.string(conninfo);
        }
        (None, Some(server)) => {
            p.kw("SERVER");
            p.name(server, Class::ColId)?;
        }
        (None, None) => {
            return Err(invalid(Some(tag), "a subscription without its connection"));
        }
        (Some(_), Some(_)) => {
            return Err(invalid(
                Some(tag),
                "a subscription with both a connection and a server",
            ));
        }
    }
    p.kw("PUBLICATION");
    publications(p, s.publication(), tag)?;
    opt_definition(p, s.options());
    Ok(())
}

/// REFRESH PUBLICATION's kind, which PostgreSQL 19 renames.
#[cfg(feature = "pg18")]
const REFRESH_PUBLICATION: Kind = Kind::AlterSubscriptionRefresh;
#[cfg(not(feature = "pg18"))]
const REFRESH_PUBLICATION: Kind = Kind::AlterSubscriptionRefreshPublication;

/// `ALTER SUBSCRIPTION` (gram.y L10842-L10938), whose `kind` names the
/// form:
///
/// ```text
/// ALTER SUBSCRIPTION name SET (option [= value], ...)
/// ALTER SUBSCRIPTION name CONNECTION 'conninfo'
/// ALTER SUBSCRIPTION name REFRESH PUBLICATION [WITH (...)]
/// ALTER SUBSCRIPTION name {ADD | DROP | SET} PUBLICATION publication
///   [, ...] [WITH (...)]
/// ALTER SUBSCRIPTION name {ENABLE | DISABLE}
/// ALTER SUBSCRIPTION name SKIP (option [= value], ...)
/// ```
///
/// PostgreSQL 19 adds `SERVER name` and `REFRESH SEQUENCES`
/// (L11063-L11178 at REL_19_0). Each form fills in only its own fields,
/// and the kind says which form a tree is: SET of options and SKIP
/// take the same `definition`.
pub(crate) fn alter_subscription_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, AlterSubscriptionStmt>,
) -> R {
    let tag = NodeTag::AlterSubscriptionStmt;
    let node: AlterSubscriptionStmt = raw(p.ast, s.id().node(), tag)?;
    let base = AlterSubscriptionStmt {
        kind: node.kind,
        subname: node.subname,
        ..Default::default()
    };
    let gram = match node.kind {
        Kind::AlterSubscriptionConnection => AlterSubscriptionStmt {
            conninfo: node.conninfo,
            ..base
        },
        #[cfg(not(feature = "pg18"))]
        Kind::AlterSubscriptionServer => AlterSubscriptionStmt {
            servername: node.servername,
            ..base
        },
        #[cfg(not(feature = "pg18"))]
        Kind::AlterSubscriptionRefreshSequences => base,
        Kind::AlterSubscriptionAddPublication
        | Kind::AlterSubscriptionDropPublication
        | Kind::AlterSubscriptionSetPublication => AlterSubscriptionStmt {
            publication: node.publication,
            options: node.options,
            ..base
        },
        Kind::AlterSubscriptionOptions
        | REFRESH_PUBLICATION
        | Kind::AlterSubscriptionEnabled
        | Kind::AlterSubscriptionSkip => AlterSubscriptionStmt {
            options: node.options,
            ..base
        },
    };
    built(
        &node,
        &gram,
        tag,
        "a field that the form of ALTER SUBSCRIPTION leaves unset",
    )?;
    p.kw("ALTER SUBSCRIPTION");
    p.req_name(s.subname(), tag, Class::ColId)?;
    let options = s.options();
    match s.kind() {
        Kind::AlterSubscriptionOptions => {
            p.kw("SET");
            definition(p, options, tag)
        }
        Kind::AlterSubscriptionConnection => {
            let conninfo = s
                .conninfo()
                .ok_or_else(|| invalid(Some(tag), "CONNECTION without its connection"))?;
            p.kw("CONNECTION");
            p.string(conninfo);
            Ok(())
        }
        #[cfg(not(feature = "pg18"))]
        Kind::AlterSubscriptionServer => {
            p.kw("SERVER");
            p.req_name(s.servername(), tag, Class::ColId)
        }
        REFRESH_PUBLICATION => {
            p.kw("REFRESH PUBLICATION");
            opt_definition(p, options);
            Ok(())
        }
        #[cfg(not(feature = "pg18"))]
        Kind::AlterSubscriptionRefreshSequences => {
            p.kw("REFRESH SEQUENCES");
            Ok(())
        }
        Kind::AlterSubscriptionAddPublication => change(p, "ADD PUBLICATION", s, tag),
        Kind::AlterSubscriptionDropPublication => change(p, "DROP PUBLICATION", s, tag),
        Kind::AlterSubscriptionSetPublication => change(p, "SET PUBLICATION", s, tag),
        Kind::AlterSubscriptionEnabled => {
            p.kw(if enabled(options)? {
                "ENABLE"
            } else {
                "DISABLE"
            });
            Ok(())
        }
        Kind::AlterSubscriptionSkip => {
            p.kw("SKIP");
            definition(p, options, tag)
        }
    }
}

/// `{ADD | DROP | SET} PUBLICATION publication [, ...] [WITH (...)]`
/// (gram.y L10873-L10905).
fn change<'a>(
    p: &mut Printer<'a>,
    what: &'static str,
    s: View<'a, AlterSubscriptionStmt>,
    tag: NodeTag,
) -> R {
    p.kw(what);
    publications(p, s.publication(), tag)?;
    opt_definition(p, s.options());
    Ok(())
}

/// The publications' `name_list` (gram.y L17320-L17324): one name at
/// least, without parentheses.
fn publications<'a>(p: &mut Printer<'a>, names: ListRef<'a>, tag: NodeTag) -> R {
    if names.is_empty() {
        return Err(invalid(Some(tag), "a subscription's publications missing"));
    }
    p.list(names, Sep::Comma, Role::Name(Class::ColId));
    Ok(())
}

/// The option that ENABLE and DISABLE give (gram.y L10906-L10927):
/// `enabled` alone, with a `Boolean`, which no `def_arg` gives, so that
/// SET of options cannot give it.
fn enabled(options: ListRef<'_>) -> Result<bool, DeparseError> {
    let what = "ENABLE or DISABLE without the one option that it gives";
    let mut items = options.iter();
    let (Some(Some(option)), None) = (items.next(), items.next()) else {
        return Err(invalid(Some(NodeTag::AlterSubscriptionStmt), what));
    };
    let d = plain_def_elem(option, what)?;
    match (d.defname(), d.arg()) {
        (Some("enabled"), Some(NodeRef::Boolean(b))) => Ok(b.boolval()),
        _ => Err(invalid(Some(NodeTag::DefElem), what)),
    }
}

/// `DROP SUBSCRIPTION [IF EXISTS] name [CASCADE]` (gram.y L10946-L10964).
pub(crate) fn drop_subscription_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, DropSubscriptionStmt>,
) -> R {
    p.kw("DROP SUBSCRIPTION");
    if_exists(p, s.missing_ok());
    p.req_name(s.subname(), NodeTag::DropSubscriptionStmt, Class::ColId)?;
    drop_behavior(p, s.behavior());
    Ok(())
}
