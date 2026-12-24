//! Maintenance: VACUUM and ANALYZE.
//!
//! Where a statement takes its options both as words and in parentheses,
//! the words give the options that the same words in parentheses give,
//! so the options print in parentheses.

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{NodeTag, VacuumStmt};

use crate::machine::{Printer, R, invalid};
use crate::out::{Class, Punct};
use crate::parts::{relation_expr, utility_option_list};

/// `VACUUM` or `ANALYZE` (gram.y L11908-L11961):
///
/// ```text
/// VACUUM [(option, ...)] [table [(column, ...)], ...]
/// ANALYZE [(option, ...)] [table [(column, ...)], ...]
/// ```
///
/// VACUUM's words before the tables, `FULL`, `FREEZE`, `VERBOSE` and
/// `ANALYZE`, give their options in that order, and ANALYZE's `VERBOSE`
/// gives its one. PostgreSQL 19 keeps both (L12193-L12243 at REL_19_0).
pub(crate) fn vacuum_stmt<'a>(p: &mut Printer<'a>, s: View<'a, VacuumStmt>) -> R {
    let tag = NodeTag::VacuumStmt;
    p.kw(if s.is_vacuumcmd() {
        "VACUUM"
    } else {
        "ANALYZE"
    });
    if !s.options().is_empty() {
        utility_option_list(p, s.options(), tag)?;
    }
    for (i, node) in s.rels().iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        let Some(NodeRef::VacuumRelation(v)) = node else {
            return Err(invalid(
                Some(tag),
                "a table of VACUUM or ANALYZE that is not a VacuumRelation",
            ));
        };
        // `vacuum_relation` (L12021-L12026): `makeVacuumRelation` gives
        // the table no OID.
        if v.oid() != 0 {
            return Err(invalid(
                Some(NodeTag::VacuumRelation),
                "a table with an OID, which gram.y never gives",
            ));
        }
        let rel = v.relation().ok_or_else(|| {
            invalid(
                Some(NodeTag::VacuumRelation),
                "a VacuumRelation without a table",
            )
        })?;
        relation_expr(p, rel)?;
        columns(p, v.va_cols());
    }
    Ok(())
}

/// `opt_name_list` (gram.y L12016-L12019): the columns in parentheses,
/// or nothing for none.
fn columns<'a>(p: &mut Printer<'a>, cols: ListRef<'a>) {
    if !cols.is_empty() {
        p.name_list(cols, Class::ColId);
    }
}
