//! The few backend functions, macros and constants outside makefuncs.c and
//! gram.y that gram.y's actions and epilogue reach:
//!
//! * `defGetInt32` (`commands/define.c`), called by `PartitionBoundSpec`'s
//!   action;
//! * `NameListToString` (`catalog/namespace.c`), called by the epilogue's
//!   `makeRangeVarFromAnyName` and `makeRangeVarFromQualifiedName` for their
//!   error text;
//! * `INTERVAL_MASK` (`utils/timestamp.h`), used by 27 interval actions;
//! * the `RELPERSISTENCE_*` characters (`catalog/pg_class.h`), which
//!   `makeRangeVar` and the `OptTemp` actions store.
//!
//! define.c, namespace.c and pg_class.h are not vendored. Their lines are
//! cited from the pinned source that the oracle builds, which copies
//! `defGetInt32` and `NameListToString` verbatim (decision D27).
//!
//! TODO(M3): the bodies.

use pg_ast::{DefElem, Id, ListId};
use pg_lexer::PgResult;

use crate::context::Cx;

/// `RELPERSISTENCE_PERMANENT` (pg_class.h L178 at the pin, not vendored):
/// the `relpersistence` of a regular table, which `makeRangeVar` sets.
pub const RELPERSISTENCE_PERMANENT: u8 = b'p';
/// `RELPERSISTENCE_UNLOGGED` (pg_class.h L179 at the pin, not vendored).
pub const RELPERSISTENCE_UNLOGGED: u8 = b'u';
/// `RELPERSISTENCE_TEMP` (pg_class.h L180 at the pin, not vendored).
pub const RELPERSISTENCE_TEMP: u8 = b't';

/// `INTERVAL_MASK` (timestamp.h L73): `1 << b`, the bit of a datetime
/// field (`YEAR`, `MONTH`, ... from pg_ast) in an interval's typmod.
///
/// Departs from the C signature: a macro over constants, so it takes no
/// context.
pub fn interval_mask(b: i32) -> i32 {
    unimplemented!("M3: INTERVAL_MASK")
}

/// `defGetInt32` (define.c L148-L167 at the pin, not vendored): the
/// `Integer` argument of a DefElem, or 42601 "%s requires an integer
/// value" with the option's name and no cursor.
///
/// gram.y calls it only on `hash_partbound_elem`'s
/// `makeDefElem($1, (Node *) makeInteger($2), @1)`, whose argument is
/// always an `Integer`, so the error cannot happen from SQL.
pub fn def_get_int32(cx: &Cx, def: Option<Id<DefElem>>) -> PgResult<i32> {
    unimplemented!("M3: defGetInt32")
}

/// `NameListToString` (namespace.c L3596-L3621 at the pin, not vendored):
/// the names joined with `.`, unquoted, with `*` for an `A_Star`.
///
/// Departs from the C signature: it returns a Rust `String`, since its only
/// callers put the text in an error message. A list element that is neither
/// a `String` nor an `A_Star` raises C's internal error "unexpected node
/// type in name list: %d" (XX000), which gram.y cannot reach; the port
/// prints pg-ast's tag name for the number, since pg-ast does not number
/// tags as C does (decision D28).
pub fn name_list_to_string(cx: &Cx, names: ListId) -> PgResult<String> {
    unimplemented!("M3: NameListToString")
}
