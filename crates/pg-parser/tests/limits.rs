//! PostgreSQL's limit of 2^26 cells per list, from SQL (decision D?).
//!
//! list.c asks mcxt.c for a list's cells in one piece, and mcxt.c refuses
//! more than `MaxAllocSize`, so every list operation that can grow a list
//! stops near 2^26 cells with XX000 "invalid memory alloc request size
//! 1073741824", without a cursor (`pg_ast::ListPool` has the table). Each
//! test here is one such operation, reached from SQL, on both sides of its
//! limit: the longest statement that gets past the operation and the
//! shortest that fails in it, with what the oracle's `raw_parser` gave for
//! each at both pins, the C call that raised it included. Together they
//! reach the three allocators list.c uses, which report from the same
//! `elog` (mcxt.c L1180 at PostgreSQL 18's pin, L1224 at 19's):
//!
//! | Test | Operation | Allocator | Fails at |
//! |---|---|---|---|
//! | [`lappend_stops_at_2_26_cells`] | `lappend` in an action | `repalloc` | 2^26 + 1 cells |
//! | [`lcons_stops_at_2_26_cells_before_check_func_name`] | `lcons` in an action | `repalloc` | 2^26 + 1 cells |
//! | [`list_concat_stops_at_2_26_cells_before_the_offset_error`] | `list_concat` in `insertSelectOptions` | `MemoryContextAlloc` | 2^26 + 1 cells |
//! | [`list_copy_tail_copies_at_most_2_26_minus_3_cells`] | `list_copy_tail` in `makeColumnRef` | `palloc` | 2^26 - 2 cells |
//! | [`list_concat_onto_nil_copies_at_most_2_26_minus_3_cells`] | `list_concat(NIL, l)` in an action | `palloc` | 2^26 - 2 cells |
//! | [`copy_object_copies_lists_of_at_most_2_26_minus_3_cells`] | `copyObject` in `TableFuncTypeName` | `palloc` | 2^26 - 2 cells |
//!
//! Where the statement gets past the list, PostgreSQL either accepts it or
//! raises the action's next error; where the list fails, its error comes
//! first. The statements take 134 to 671 MB, and a parse takes this parser
//! up to 4.2 GiB and the oracle up to 6.3 GiB, so the tests are ignored.
//! Run them by hand, one at a time, in a release build (add
//! `--no-default-features --features pg19` for PostgreSQL 19):
//!
//! ```text
//! cargo test --release -p pg-parser --test limits -- --ignored --test-threads 1
//! ```
//!
//! With `--features oracle` (or `pg19,oracle`), each test also runs the
//! oracle on its statements and checks that PostgreSQL still gives the
//! outcomes written here, with the file and line of the call.

use pg_lexer::Site;
use pg_lexer::site::{gram_y, mcxt_c};
use pg_parser::{ParseOptions, parse};

/// What `raw_parser` gives for a statement.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Accept,
    /// The error, its 1-based character cursor (0 for none), and the call
    /// that raised it, as the port names it.
    Reject {
        sqlstate: String,
        message: String,
        cursor: i32,
        site: Site,
    },
}

/// list.c's error: every list an input can build asks for 2^30 bytes.
fn too_long() -> Outcome {
    Outcome::Reject {
        sqlstate: "XX000".to_owned(),
        message: "invalid memory alloc request size 1073741824".to_owned(),
        cursor: 0,
        site: mcxt_c::L1180,
    }
}

fn syntax_error(message: &str, cursor: i32, site: Site) -> Outcome {
    Outcome::Reject {
        sqlstate: "42601".to_owned(),
        message: message.to_owned(),
        cursor,
        site,
    }
}

/// `prefix`, then `unit` `n` times, then `suffix`.
fn repeat(prefix: &str, unit: &str, n: usize, suffix: &str) -> String {
    let mut sql = String::with_capacity(prefix.len() + unit.len() * n + suffix.len());
    sql.push_str(prefix);
    for _ in 0..n {
        sql.push_str(unit);
    }
    sql.push_str(suffix);
    sql
}

/// This parser gives `expected` for `sql`, and so does the oracle with
/// the `oracle` feature. Neither raises a notice.
#[track_caller]
fn check(sql: &str, expected: &Outcome) {
    let got = match parse(sql, &ParseOptions::default()) {
        Ok(out) => {
            assert!(out.notices.is_empty(), "{:?}", out.notices);
            Outcome::Accept
        }
        Err(failure) => {
            assert!(failure.notices.is_empty(), "{:?}", failure.notices);
            let e = failure.error;
            Outcome::Reject {
                sqlstate: e.sqlstate.as_str().to_owned(),
                cursor: e.cursor(sql),
                message: e.message,
                site: e.site,
            }
        }
    };
    assert_eq!(&got, expected, "{} bytes", sql.len());
    #[cfg(feature = "oracle")]
    oracle::check(sql, expected);
}

#[cfg(feature = "oracle")]
mod oracle {
    use pg_oracle::{Gucs, ParseVerdict, RawParseMode, parse};

    use super::Outcome;

    /// The oracle's `raw_parser` gives `expected` for `sql`, from the C
    /// call the expected site names.
    #[track_caller]
    pub fn check(sql: &str, expected: &Outcome) {
        match (parse(sql, RawParseMode::Default, Gucs::default()), expected) {
            (ParseVerdict::Accept { notices, .. }, Outcome::Accept) => {
                assert_eq!(notices, [], "{} bytes", sql.len());
            }
            (
                ParseVerdict::Reject { error, notices },
                Outcome::Reject {
                    sqlstate,
                    message,
                    cursor,
                    site,
                },
            ) => {
                assert_eq!(notices, [], "{} bytes", sql.len());
                let at = site.via(message);
                let want = (
                    sqlstate.as_str(),
                    message.as_str(),
                    *cursor,
                    at.file(),
                    i32::try_from(at.line()).unwrap_or(i32::MAX),
                );
                let got = (
                    error.sqlstate.as_str(),
                    error.message.as_str(),
                    error.cursor,
                    error.filename.as_str(),
                    error.lineno,
                );
                assert_eq!(got, want, "{} bytes", sql.len());
                assert_eq!((error.detail, error.hint), (None, None));
            }
            (verdict, _) => panic!("{} bytes: the oracle gives {verdict:?}", sql.len()),
        }
    }
}

const CELLS: usize = 1 << 26;

/// `opt_array_bounds: opt_array_bounds '[' ']'` appends to its list
/// (gram.y L14496-L14497). 2^26 `[]` make a list of 2^26 cells; one more asks
/// `repalloc` for 2^30 bytes (134 MB, 2.1 GiB for the oracle).
#[test]
#[ignore = "by hand: 134 MB statements, about 3 GiB each; see the module docs"]
fn lappend_stops_at_2_26_cells() {
    let sql = |n| repeat("SELECT 1::int", "[]", n, "");
    check(&sql(CELLS), &Outcome::Accept);
    check(&sql(CELLS + 1), &too_long());
}

/// `func_name: ColId indirection` puts the column name in front of the
/// indirection, `lcons(makeString($1), $2)`, and only then checks the
/// names (gram.y L17343-L17347; `check_func_name`, L18915-L18925). An indirection of
/// 2^26 - 1 `.*` gives `check_func_name`'s syntax error; one of 2^26 fails
/// in `lcons` first (134 MB, 2.1 GiB for the oracle).
#[test]
#[ignore = "by hand: 134 MB statements, about 3 GiB each; see the module docs"]
fn lcons_stops_at_2_26_cells_before_check_func_name() {
    let sql = |n| repeat("SELECT a", ".*", n, "()");
    check(
        &sql(CELLS - 1),
        &syntax_error(
            "syntax error at or near \"(\"",
            134_217_735,
            gram_y::L18922,
        ),
    );
    check(&sql(CELLS), &too_long());
}

/// `insertSelectOptions` appends the outer locking clauses to the inner
/// SELECT's, `list_concat(stmt->lockingClause, lockingClause)`, before it
/// checks OFFSET (gram.y L19048-L19056). The inner list has one clause, in
/// the block of its header (`new_list`), so growing it is
/// `MemoryContextAlloc`, not `repalloc`. With 2^26 - 1 outer clauses the
/// statement gets to "multiple OFFSET clauses not allowed"; with 2^26 the
/// list fails first (671 MB, 6.3 GiB for the oracle).
#[test]
#[ignore = "by hand: 671 MB statements, about 6 GiB each; see the module docs"]
fn list_concat_stops_at_2_26_cells_before_the_offset_error() {
    let sql = |n| repeat("(SELECT 1 FOR SHARE OFFSET 1) ", "FOR SHARE ", n, "OFFSET 1");
    check(
        &sql(CELLS - 1),
        &syntax_error(
            "multiple OFFSET clauses not allowed",
            671_088_661,
            gram_y::L19052,
        ),
    );
    check(&sql(CELLS), &too_long());
}

/// `makeColumnRef` copies the indirection after the field names,
/// `list_copy_tail(indirection, nfields)`, before `check_indirection`
/// (gram.y L18754-L18756). After `.b[1]`, 2^26 - 4 `.*` make a copy of
/// 2^26 - 3 cells, and `check_indirection` refuses the stars; 2^26 - 3
/// make a copy of 2^26 - 2 cells, which `new_list`'s `palloc` refuses
/// (134 MB, 2.6 GiB for the oracle).
#[test]
#[ignore = "by hand: 134 MB statements, about 3 GiB each; see the module docs"]
fn list_copy_tail_copies_at_most_2_26_minus_3_cells() {
    let sql = |n| repeat("SELECT a.b[1]", ".*", n, "");
    check(
        &sql(CELLS - 4),
        &syntax_error(
            "improper use of \"*\" at end of input",
            134_217_734,
            gram_y::L18942,
        ),
    );
    check(&sql(CELLS - 3), &too_long());
}

/// `TriggerEvents: TriggerEvents OR TriggerOneEvent` concatenates the two
/// events' column lists (gram.y L6079-L6097). INSERT has none, so
/// `list_concat(NIL, columns)` copies UPDATE's: 2^26 - 3 columns pass,
/// 2^26 - 2 are more than `new_list` makes (134 MB, 4.6 GiB for the
/// oracle).
#[test]
#[ignore = "by hand: 134 MB statements, about 5 GiB each; see the module docs"]
fn list_concat_onto_nil_copies_at_most_2_26_minus_3_cells() {
    let sql = |n: usize| {
        repeat(
            "CREATE TRIGGER t BEFORE INSERT OR UPDATE OF a",
            ",a",
            n - 1,
            " ON t FOR EACH ROW EXECUTE FUNCTION f()",
        )
    };
    check(&sql(CELLS - 3), &Outcome::Accept);
    check(&sql(CELLS - 2), &too_long());
}

/// `TableFuncTypeName` copies the only column's type, `copyObject`
/// (gram.y L19306-L19323), and `list_copy_deep` copies its array bounds
/// with `new_list`: 2^26 - 3 `[]` pass, 2^26 - 2 do not (134 MB, 4.3 GiB
/// for the oracle).
#[test]
#[ignore = "by hand: 134 MB statements, about 5 GiB each; see the module docs"]
fn copy_object_copies_lists_of_at_most_2_26_minus_3_cells() {
    let sql = |n| {
        repeat(
            "CREATE FUNCTION f() RETURNS TABLE (a int",
            "[]",
            n,
            ") AS $$x$$ LANGUAGE sql",
        )
    };
    check(&sql(CELLS - 3), &Outcome::Accept);
    check(&sql(CELLS - 2), &too_long());
}
