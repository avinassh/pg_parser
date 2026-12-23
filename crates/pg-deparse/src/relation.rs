//! Relations other than tables: CREATE and ALTER SEQUENCE.

use pg_ast::view::{NodeRef, View};
use pg_ast::{AlterSeqStmt, CreateSeqStmt, NodeTag};

use crate::machine::{Printer, R, Role, Sep, invalid};
use crate::parts::if_exists;
use crate::select::{self, TEMP, UNLOGGED};
use crate::table::created;

/// `CREATE OptTemp SEQUENCE [IF NOT EXISTS] qualified_name
/// [SeqOptList]` (`CreateSeqStmt`, gram.y L4946-L4969; `OptSeqOptList`,
/// L4993-L4995). The owner and `for_identity` are left unset: analysis
/// sets them, for the sequence of a serial or identity column.
pub(crate) fn create_seq_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateSeqStmt>) -> R {
    let tag = NodeTag::CreateSeqStmt;
    if s.owner_id() != 0 || s.for_identity() {
        return Err(invalid(
            Some(tag),
            "a sequence with an owner or for an identity column, which analysis makes",
        ));
    }
    let rel = s
        .sequence()
        .ok_or_else(|| invalid(Some(tag), "CREATE SEQUENCE without a sequence"))?;
    p.kw("CREATE");
    created(p, rel, &[TEMP, UNLOGGED])?;
    p.kw("SEQUENCE");
    if s.if_not_exists() {
        p.kw("IF NOT EXISTS");
    }
    select::qualified_name(p, rel)?;
    p.list(s.options(), Sep::Nothing, Role::SeqOption);
    Ok(())
}

/// `ALTER SEQUENCE [IF EXISTS] qualified_name SeqOptList`
/// (`AlterSeqStmt`, gram.y L4971-L4991), with one option at least
/// (`SeqOptList`, L5001-L5003). As in CREATE SEQUENCE, only analysis
/// sets `for_identity`.
pub(crate) fn alter_seq_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterSeqStmt>) -> R {
    let tag = NodeTag::AlterSeqStmt;
    if s.for_identity() {
        return Err(invalid(
            Some(tag),
            "a sequence for an identity column, which analysis makes",
        ));
    }
    if s.options().is_empty() {
        return Err(invalid(Some(tag), "ALTER SEQUENCE without an option"));
    }
    let rel = s
        .sequence()
        .ok_or_else(|| invalid(Some(tag), "ALTER SEQUENCE without a sequence"))?;
    p.kw("ALTER SEQUENCE");
    if_exists(p, s.missing_ok());
    select::plain_rel(p, NodeRef::RangeVar(rel))?;
    p.list(s.options(), Sep::Nothing, Role::SeqOption);
    Ok(())
}
