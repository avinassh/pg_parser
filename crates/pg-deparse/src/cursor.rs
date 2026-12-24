//! Cursors and prepared statements: DECLARE, FETCH and MOVE, CLOSE,
//! PREPARE and DEALLOCATE. EXECUTE prints with table.rs's `execute`,
//! which CREATE TABLE AS EXECUTE takes too.

#[cfg(not(feature = "pg18"))]
use pg_ast::FetchDirectionKeywords;
use pg_ast::view::{NodeRef, View};
use pg_ast::{
    CURSOR_OPT_ASENSITIVE, CURSOR_OPT_BINARY, CURSOR_OPT_FAST_PLAN, CURSOR_OPT_HOLD,
    CURSOR_OPT_INSENSITIVE, CURSOR_OPT_NO_SCROLL, CURSOR_OPT_SCROLL, ClosePortalStmt,
    DeallocateStmt, DeclareCursorStmt, FETCH_ALL, FetchDirection, FetchStmt, NodeTag, PrepareStmt,
};

use crate::machine::{Printer, R, Role, Sel, invalid};
use crate::out::Class;
use crate::parts::type_list;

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

/// `FETCH` and `MOVE` (`FetchStmt`, gram.y L7463-L7477): a direction, then
/// `FROM` and the cursor. Each tree has a form with `FROM` (`from_in` and
/// `opt_from_in`, L7625-L7631), and `IN` builds the same.
pub(crate) fn fetch_stmt<'a>(p: &mut Printer<'a>, s: View<'a, FetchStmt>) -> R {
    p.kw(if s.ismove() { "MOVE" } else { "FETCH" });
    direction(p, s)?;
    p.kw("FROM");
    p.req_name(s.portalname(), NodeTag::FetchStmt, Class::ColId)
}

/// The direction and the count of `fetch_args` (gram.y L7479-L7623).
/// PostgreSQL 18 keeps those two alone, and the forms that name no
/// direction, or another word for one, build the trees of those that
/// name it: a bare name, `NEXT`, and `FORWARD` without a count build
/// `FORWARD 1`'s, a bare count `FORWARD n`'s, `PRIOR` `BACKWARD 1`'s,
/// `FIRST` `ABSOLUTE 1`'s, `LAST` `ABSOLUTE -1`'s and a bare `ALL`
/// `FORWARD ALL`'s. So the direction prints, then the count, or `ALL`
/// for `FETCH_ALL`, which only `FORWARD` and `BACKWARD` take.
#[cfg(feature = "pg18")]
fn direction<'a>(p: &mut Printer<'a>, s: View<'a, FetchStmt>) -> R {
    let (word, all) = match s.direction() {
        FetchDirection::FetchForward => ("FORWARD", true),
        FetchDirection::FetchBackward => ("BACKWARD", true),
        FetchDirection::FetchAbsolute => ("ABSOLUTE", false),
        FetchDirection::FetchRelative => ("RELATIVE", false),
    };
    p.kw(word);
    if all && s.how_many() == FETCH_ALL {
        p.kw("ALL");
        return Ok(());
    }
    count(p, s.how_many())
}

/// The direction and the count of `fetch_args` (gram.y L7581-L7757 at
/// REL_19_0). PostgreSQL 19 also keeps the keyword that was written
/// (`direction_keyword`), so that keyword prints, then the count where
/// its forms take one, once the direction, and the count where they fix
/// it, are those that its forms set. A bare name and a bare count have
/// no keyword, and a bare name's count is 1, so both print as a count.
#[cfg(not(feature = "pg18"))]
fn direction<'a>(p: &mut Printer<'a>, s: View<'a, FetchStmt>) -> R {
    use FetchDirection::{
        FetchAbsolute as Absolute, FetchBackward as Backward, FetchForward as Forward,
        FetchRelative as Relative,
    };
    use FetchDirectionKeywords as K;
    // The keyword's words, the direction that its forms set, and the
    // count where they fix it.
    let (word, direction, fixed) = match s.direction_keyword() {
        K::FetchKeywordNone => ("", Forward, None),
        K::FetchKeywordNext => ("NEXT", Forward, Some(1)),
        K::FetchKeywordPrior => ("PRIOR", Backward, Some(1)),
        K::FetchKeywordFirst => ("FIRST", Absolute, Some(1)),
        K::FetchKeywordLast => ("LAST", Absolute, Some(-1)),
        K::FetchKeywordAbsolute => ("ABSOLUTE", Absolute, None),
        K::FetchKeywordRelative => ("RELATIVE", Relative, None),
        K::FetchKeywordAll => ("ALL", Forward, Some(FETCH_ALL)),
        K::FetchKeywordForward => ("FORWARD", Forward, None),
        K::FetchKeywordForwardAll => ("FORWARD ALL", Forward, Some(FETCH_ALL)),
        K::FetchKeywordBackward => ("BACKWARD", Backward, None),
        K::FetchKeywordBackwardAll => ("BACKWARD ALL", Backward, Some(FETCH_ALL)),
    };
    if s.direction() != direction || fixed.is_some_and(|n| n != s.how_many()) {
        return Err(invalid(
            Some(NodeTag::FetchStmt),
            "a direction or a count that its keyword does not set",
        ));
    }
    if !word.is_empty() {
        p.kw(word);
    }
    match fixed {
        Some(_) => Ok(()),
        None => count(p, s.how_many()),
    }
}

/// A count or a position, `SignedIconst` (gram.y L17455-L17458), whose
/// `- Iconst` reaches -2147483647 at most.
fn count(p: &mut Printer<'_>, n: i64) -> R {
    let max = i64::from(i32::MAX);
    if !(-max..=max).contains(&n) {
        return Err(invalid(
            Some(NodeTag::FetchStmt),
            "a count that is no SignedIconst",
        ));
    }
    p.int(n);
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

/// `PREPARE name [(types)] AS PreparableStmt` (`PrepareStmt`, gram.y
/// L12107-L12116, with `prep_type_clause`, L12118-L12120, and
/// `PreparableStmt`, L12122-L12128). `type_list` holds a type at least,
/// so no types print as no clause.
pub(crate) fn prepare_stmt<'a>(p: &mut Printer<'a>, s: View<'a, PrepareStmt>) -> R {
    let tag = NodeTag::PrepareStmt;
    let query = match s.query() {
        Some(
            q @ (NodeRef::SelectStmt(_)
            | NodeRef::InsertStmt(_)
            | NodeRef::UpdateStmt(_)
            | NodeRef::DeleteStmt(_)
            | NodeRef::MergeStmt(_)),
        ) => q,
        _ => {
            return Err(invalid(
                Some(tag),
                "a prepared statement that is no SELECT, INSERT, UPDATE, DELETE or MERGE",
            ));
        }
    };
    p.kw("PREPARE");
    p.req_name(s.name(), tag, Class::ColId)?;
    if !s.argtypes().is_empty() {
        type_list(p, s.argtypes(), tag)?;
    }
    p.kw("AS");
    p.node(query, Role::Stmt);
    Ok(())
}

/// `DEALLOCATE [PREPARE] name` and `DEALLOCATE [PREPARE] ALL`
/// (`DeallocateStmt`, gram.y L12194-L12230): ALL sets `isall` and no
/// name, and PREPARE changes nothing.
pub(crate) fn deallocate_stmt<'a>(p: &mut Printer<'a>, s: View<'a, DeallocateStmt>) -> R {
    p.kw("DEALLOCATE");
    match (s.name(), s.isall()) {
        (Some(name), false) => p.name(name, Class::ColId),
        (None, true) => {
            p.kw("ALL");
            Ok(())
        }
        _ => Err(invalid(
            Some(NodeTag::DeallocateStmt),
            "a DEALLOCATE whose name and ALL disagree",
        )),
    }
}
