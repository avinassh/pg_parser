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
//! cited from the pinned source that the oracle builds (decision D27).

use pg_ast::{DefElem, Id, Integer, ListId, Loc, NodeTag, PgString};
use pg_lexer::PgResult;

use super::nth;
use crate::context::Cx;
use crate::errors::{ERRCODE_INTERNAL_ERROR, ERRCODE_SYNTAX_ERROR};

/// `RELPERSISTENCE_PERMANENT` (pg_class.h L178 at the pin, not vendored):
/// the `relpersistence` of a regular table, which `makeRangeVar` sets.
pub const RELPERSISTENCE_PERMANENT: u8 = b'p';
/// `RELPERSISTENCE_UNLOGGED` (pg_class.h L179 at the pin, not vendored).
pub const RELPERSISTENCE_UNLOGGED: u8 = b'u';
/// `RELPERSISTENCE_TEMP` (pg_class.h L180 at the pin, not vendored).
pub const RELPERSISTENCE_TEMP: u8 = b't';

/// `INTERVAL_MASK` (utils/timestamp.h L73): `1 << b`, the bit of a datetime
/// field (`YEAR`, `MONTH`, ... from pg_ast) in an interval's typmod.
///
/// Departs from the C signature: a macro over constants, so it takes no
/// context.
pub fn interval_mask(b: i32) -> i32 {
    // gram.y passes datetime.h's field numbers (1 to 12); C's shift is
    // undefined outside 0..32, which reads as 0 here.
    u32::try_from(b)
        .ok()
        .and_then(|b| 1i32.checked_shl(b))
        .unwrap_or(0)
}

/// `defGetInt32` (define.c L148-L167 at the pin, not vendored): the
/// `Integer` argument of a DefElem, or 42601 "%s requires an integer
/// value" with the option's name and no cursor.
///
/// gram.y calls it only on `hash_partbound_elem`'s
/// `makeDefElem($1, (Node *) makeInteger($2), @1)`, whose argument is
/// always an `Integer`, so the error cannot happen from SQL.
pub fn def_get_int32(cx: &Cx, def: Option<Id<DefElem>>) -> PgResult<i32> {
    debug_assert!(def.is_some(), "defGetInt32(NULL)");
    let def = def.map(|d| *cx.ast.get(d)).unwrap_or_default();
    if let Some(i) = def.arg.and_then(|arg| cx.ast.try_get::<Integer>(arg)) {
        return Ok(i.ival);
    }
    // define.c L151-L155 (no argument) and L160-L164 (not an Integer).
    Err(cx
        .error(
            ERRCODE_SYNTAX_ERROR,
            format!("{} requires an integer value", cx.percent_s(def.defname)),
            None,
            None,
            Loc::UNKNOWN,
        )
        .into())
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
    let mut out = String::new();
    for i in 0..cx.ast.lists().len(names) {
        if i > 0 {
            out.push('.');
        }
        let name = nth(&cx.ast, names, i);
        if let Some(s) = name.and_then(|n| cx.ast.try_get::<PgString>(n)) {
            out.push_str(cx.ast.strs().get(s.sval));
        } else if name.is_some_and(|n| cx.ast.tag(n) == NodeTag::AStar) {
            out.push('*');
        } else {
            // namespace.c L3615-L3616: elog(ERROR), so XX000 and no cursor.
            let tag = name.map_or("NULL", |n| cx.ast.tag(n).meta().c_name);
            return Err(cx
                .error(
                    ERRCODE_INTERNAL_ERROR,
                    format!("unexpected node type in name list: {tag}"),
                    None,
                    None,
                    Loc::UNKNOWN,
                )
                .into());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use pg_ast::{AStar, Ast, DAY, HOUR, MINUTE, MONTH, SECOND, YEAR};

    use super::*;
    use crate::runtime::{make_def_elem, make_integer, make_string};

    fn cx() -> Cx {
        Cx::new(Ast::new("SELECT 1"))
    }

    /// utils/timestamp.h L73, over datetime.h L91-L102's field numbers; the
    /// `INTERVAL YEAR TO MONTH` typmod is `INTERVAL_MASK(YEAR) |
    /// INTERVAL_MASK(MONTH)`.
    #[test]
    fn interval_masks() {
        let got: Vec<i32> = [MONTH, YEAR, DAY, HOUR, MINUTE, SECOND]
            .into_iter()
            .map(interval_mask)
            .collect();
        assert_eq!(got, [2, 4, 8, 1024, 2048, 4096]);
        assert_eq!(interval_mask(YEAR) | interval_mask(MONTH), 6);
        assert_eq!(interval_mask(-1), 0);
        assert_eq!(interval_mask(32), 0);
    }

    /// define.c L148-L167: the Integer's value, else 42601 without a
    /// cursor, naming the option.
    #[test]
    fn def_get_int32_reads_integers_only() {
        let mut cx = cx();
        let name = cx.const_str("modulus");
        let arg = make_integer(&mut cx, 8).node();
        let def = make_def_elem(&mut cx, Some(name), Some(arg), Loc(3));
        assert_eq!(def_get_int32(&cx, Some(def)).unwrap(), 8);

        let s = cx.const_str("8");
        let arg = make_string(&mut cx, Some(s)).node();
        for arg in [Some(arg), None] {
            let def = make_def_elem(&mut cx, Some(name), arg, Loc(3));
            let e = def_get_int32(&cx, Some(def)).unwrap_err();
            assert_eq!(e.sqlstate, ERRCODE_SYNTAX_ERROR);
            assert_eq!(e.message, "modulus requires an integer value");
            assert_eq!(e.position, None);
        }
    }

    /// namespace.c L3596-L3621: dotted, unquoted, `*` for `A_Star`.
    #[test]
    fn name_lists_print_dotted() {
        let mut cx = cx();
        let mut items = Vec::new();
        for s in ["Sch", "my table"] {
            let s = cx.const_str(s);
            items.push(Some(make_string(&mut cx, Some(s)).node()));
        }
        items.push(Some(cx.ast.alloc(AStar {}).node()));
        let names = cx.ast.lists_mut().list_make(&items);
        assert_eq!(name_list_to_string(&cx, names).unwrap(), "Sch.my table.*");
        assert_eq!(name_list_to_string(&cx, ListId::NIL).unwrap(), "");

        let i = make_integer(&mut cx, 1).node();
        let names = cx.ast.lists_mut().list_make(&[items[0], Some(i)]);
        let e = name_list_to_string(&cx, names).unwrap_err();
        assert_eq!(e.sqlstate, ERRCODE_INTERNAL_ERROR);
        assert_eq!(e.message, "unexpected node type in name list: Integer");
    }

    /// snprintf.c L686-L691: `%s` of NULL prints `(null)`.
    #[test]
    fn percent_s_prints_null() {
        let mut cx = cx();
        let s = cx.const_str("x");
        assert_eq!(cx.percent_s(Some(s)), "x");
        assert_eq!(cx.percent_s(None), "(null)");
    }
}
