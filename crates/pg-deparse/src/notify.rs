//! Notifications: LISTEN, NOTIFY and UNLISTEN.

use pg_ast::view::View;
use pg_ast::{ListenStmt, NodeTag, NotifyStmt, UnlistenStmt};

use crate::machine::{Printer, R};
use crate::out::{Class, Punct};

/// `NOTIFY channel [, payload]` (`NotifyStmt`, gram.y L11045-L11058).
pub(crate) fn notify_stmt<'a>(p: &mut Printer<'a>, s: View<'a, NotifyStmt>) -> R {
    p.kw("NOTIFY");
    p.req_name(s.conditionname(), NodeTag::NotifyStmt, Class::ColId)?;
    if let Some(payload) = s.payload() {
        p.p(Punct::Comma);
        p.string(payload);
    }
    Ok(())
}

/// `LISTEN channel` (`ListenStmt`, gram.y L11060-L11067).
pub(crate) fn listen_stmt<'a>(p: &mut Printer<'a>, s: View<'a, ListenStmt>) -> R {
    p.kw("LISTEN");
    p.req_name(s.conditionname(), NodeTag::ListenStmt, Class::ColId)
}

/// `UNLISTEN channel`, or `UNLISTEN *`, which leaves the channel NULL
/// (`UnlistenStmt`, gram.y L11069-L11084).
pub(crate) fn unlisten_stmt<'a>(p: &mut Printer<'a>, s: View<'a, UnlistenStmt>) -> R {
    p.kw("UNLISTEN");
    match s.conditionname() {
        Some(channel) => p.name(channel, Class::ColId),
        None => {
            p.p(Punct::Star);
            Ok(())
        }
    }
}
