//! Cursors: DECLARE and CLOSE.

use pg_ast::view::{NodeRef, View};
use pg_ast::{
    CURSOR_OPT_ASENSITIVE, CURSOR_OPT_BINARY, CURSOR_OPT_FAST_PLAN, CURSOR_OPT_HOLD,
    CURSOR_OPT_INSENSITIVE, CURSOR_OPT_NO_SCROLL, CURSOR_OPT_SCROLL, ClosePortalStmt,
    DeclareCursorStmt, NodeTag,
};

use crate::machine::{Printer, R, Role, Sel, invalid};
use crate::out::Class;

/// The options of `cursor_options` (gram.y L12765-L12771), in the order
/// in which they print. Any of them, in any order and as often as they
/// are written, sets its bit.
const OPTIONS: [(i32, &str); 5] = [
    (CURSOR_OPT_BINARY, "BINARY"),
    (CURSOR_OPT_ASENSITIVE, "ASENSITIVE"),
    (CURSOR_OPT_INSENSITIVE, "INSENSITIVE"),
    (CURSOR_OPT_NO_SCROLL, "NO SCROLL"),
    (CURSOR_OPT_SCROLL, "SCROLL"),
];

/// `DECLARE name cursor_options CURSOR opt_hold FOR SelectStmt`
/// (`DeclareCursorStmt`, gram.y L12750-L12760). Beside the options'
/// bits, the action sets `CURSOR_OPT_FAST_PLAN`, and WITH HOLD sets
/// `CURSOR_OPT_HOLD` (`opt_hold`, L12773-L12776); WITHOUT HOLD sets
/// nothing, so it prints as nothing.
pub(crate) fn declare_cursor_stmt<'a>(p: &mut Printer<'a>, s: View<'a, DeclareCursorStmt>) -> R {
    let tag = NodeTag::DeclareCursorStmt;
    let options = s.options();
    let gram = OPTIONS
        .iter()
        .fold(CURSOR_OPT_HOLD | CURSOR_OPT_FAST_PLAN, |all, (bit, _)| {
            all | bit
        });
    if options & CURSOR_OPT_FAST_PLAN == 0 || options & !gram != 0 {
        return Err(invalid(
            Some(tag),
            "cursor options that gram.y does not set",
        ));
    }
    let query = match s.query() {
        Some(q @ NodeRef::SelectStmt(_)) => q,
        _ => return Err(invalid(Some(tag), "a cursor whose query is not a SELECT")),
    };
    p.kw("DECLARE");
    p.req_name(s.portalname(), tag, Class::ColId)?;
    for (bit, word) in OPTIONS {
        if options & bit != 0 {
            p.kw(word);
        }
    }
    p.kw("CURSOR");
    if options & CURSOR_OPT_HOLD != 0 {
        p.kw("WITH HOLD");
    }
    p.kw("FOR");
    p.node(query, Role::Select(Sel::Plain));
    Ok(())
}

/// `CLOSE name`, and `CLOSE ALL`, whose name is NULL (`ClosePortalStmt`,
/// gram.y L3343-L3358).
pub(crate) fn close_portal_stmt<'a>(p: &mut Printer<'a>, s: View<'a, ClosePortalStmt>) -> R {
    p.kw("CLOSE");
    match s.portalname() {
        Some(name) => p.name(name, Class::ColId),
        None => {
            p.kw("ALL");
            Ok(())
        }
    }
}
