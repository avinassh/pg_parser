//! Three of PostgreSQL's allocation limits, from SQL: the length of the
//! input, 2^26 cells per list, and the length of a text elog.c can
//! build. Each test reaches one operation on both sides of its limit,
//! the statements that get past it and those that fail in it, with what
//! the oracle's `raw_parser` gave for each at both pins, the C call that
//! raised it included.
//!
//! ## The input's length (decision D25)
//!
//! `scanner_init` copies the input into a buffer of its length plus two
//! bytes (scan.l L1272), so an input of 2^30 - 2 bytes or more asks
//! mcxt.c for more than `MaxAllocSize` and fails with XX000 before its
//! first token. [`the_longest_input_parses_and_one_byte_more_fails`]
//! parses `pg_lexer::MAX_INPUT_LEN` bytes, 2^30 - 3, and one more.
//!
//! ## 2^26 cells per list (decision D79)
//!
//! list.c asks mcxt.c for a list's cells in one piece, and mcxt.c refuses
//! more than `MaxAllocSize`, so every list operation that can grow a list
//! stops near 2^26 cells with XX000 "invalid memory alloc request size
//! 1073741824", without a cursor (`pg_ast::ListPool` has the table). The
//! tests reach the three allocators list.c uses, which report from the
//! same `elog` (mcxt.c L1180, and mcxt.c L1224 at REL_19_0):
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
//! first.
//!
//! ## Texts of 2^30 - 3 bytes (decision D80)
//!
//! `errmsg` formats its text into a `StringInfo`, which stops short of
//! `MaxAllocSize` (`pg_lexer::diag::evaluate_message`): a text of
//! 2^30 - 2 bytes makes `enlargeStringInfo` fail, one of 2^30 - 1 or more
//! `pvsnprintf`, and either error takes the place of the report, a
//! NOTICE's too. Only a text that quotes the input gets that long, from a
//! statement within about 100 bytes of the longest input
//! (`pg_lexer::MAX_INPUT_LEN`):
//!
//! | Test | Text | Its length |
//! |---|---|---|
//! | [`an_at_or_near_text_stops_at_2_30_minus_3_bytes`] | `scanner_yyerror`'s, for an unterminated comment | the comment's + 37 |
//! | [`a_notice_stops_at_2_30_minus_3_bytes_and_its_error_ends_the_parse`] | `truncate_identifier`'s NOTICE | the identifier's + 100 |
//! | [`a_qualified_name_too_long_to_name_fails_in_its_place`] | `makeRangeVarFromQualifiedName`'s error | the name's + 49 |
//!
//! ## Running them
//!
//! The statements take 134 MB to 1 GiB, and a test takes this parser 2
//! to 7.3 GiB and the oracle 2.1 to 7.3 GiB, so the tests are ignored and
//! run by hand (decision D81), in a release build (add
//! `--no-default-features --features pg19` for PostgreSQL 19):
//!
//! ```text
//! cargo test --release -p pg-parser --test limits -- --ignored --test-threads 1
//! ```
//!
//! Each test holds [`ONE_AT_A_TIME`] while it runs, so that they run one
//! at a time even on several test threads, as `--include-ignored` runs
//! them: the four largest at once would take this parser 20 GiB.
//!
//! With `--features oracle` (or `pg19,oracle`), each test also runs the
//! oracle on its statements and checks that PostgreSQL still gives the
//! outcomes written here, with the file and line of the call.

use std::ops::Range;
use std::sync::{Mutex, MutexGuard, PoisonError};

use pg_lexer::site::{gram_y, mcxt_c, psprintf_c, scan_l, scansup_c, stringinfo_c};
use pg_lexer::{MAX_INPUT_LEN, MAX_MESSAGE_LEN, Site};
use pg_parser::{ParseOptions, parse};

/// A message's text: `before`, then the statement's bytes in `quoted`,
/// then `after`. A text that quotes most of a 1 GiB statement is
/// compared in place instead of built.
#[derive(Debug)]
struct Text {
    before: String,
    quoted: Range<usize>,
    after: String,
}

impl Text {
    fn plain(text: &str) -> Text {
        Text {
            before: text.to_owned(),
            quoted: 0..0,
            after: String::new(),
        }
    }

    /// `got` is this text, for `sql`.
    fn is(&self, sql: &str, got: &str) -> bool {
        let quoted = &sql.as_bytes()[self.quoted.clone()];
        got.len() == self.before.len() + quoted.len() + self.after.len()
            && got.starts_with(&self.before)
            && got.ends_with(&self.after)
            && &got.as_bytes()[self.before.len()..got.len() - self.after.len()] == quoted
    }
}

/// An error or a notice, as `raw_parser` gives it.
#[derive(Debug)]
struct Message {
    /// `"ERROR"` or `"NOTICE"`.
    level: &'static str,
    sqlstate: &'static str,
    text: Text,
    detail: Option<&'static str>,
    /// The 1-based character cursor, 0 for none.
    cursor: i32,
    /// The call that raised it, as the port names it.
    site: Site,
}

/// What `raw_parser` gives for a statement: its error, if it rejects it,
/// and the notices before that.
#[derive(Debug)]
struct Outcome {
    error: Option<Message>,
    notices: Vec<Message>,
}

const ACCEPT: Outcome = Outcome {
    error: None,
    notices: Vec::new(),
};

fn reject(error: Message) -> Outcome {
    Outcome {
        error: Some(error),
        notices: Vec::new(),
    }
}

fn error(sqlstate: &'static str, text: Text, cursor: i32, site: Site) -> Message {
    Message {
        level: "ERROR",
        sqlstate,
        text,
        detail: None,
        cursor,
        site,
    }
}

/// list.c's error: every list an input can build asks for 2^30 bytes.
fn too_long() -> Outcome {
    reject(error(
        "XX000",
        Text::plain("invalid memory alloc request size 1073741824"),
        0,
        mcxt_c::L1180,
    ))
}

fn syntax_error(message: &str, cursor: i32, site: Site) -> Outcome {
    reject(error("42601", Text::plain(message), cursor, site))
}

/// `enlargeStringInfo`'s error for a text of 2^30 - 2 bytes.
fn string_buffer_too_long() -> Outcome {
    reject(Message {
        detail: Some("Cannot enlarge string buffer containing 0 bytes by 1073741823 more bytes."),
        ..error(
            "54000",
            Text::plain("string buffer exceeds maximum allowed length (1073741823 bytes)"),
            0,
            stringinfo_c::L360,
        )
    })
}

/// `pvsnprintf`'s error for a text of 2^30 - 1 bytes or more.
fn out_of_memory() -> Outcome {
    reject(error(
        "54000",
        Text::plain("out of memory"),
        0,
        psprintf_c::L138,
    ))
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

/// The start and the length of a text too long to print.
fn short(text: &str) -> String {
    let end = (0..=text.len().min(80))
        .rev()
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(0);
    format!("{:?}... ({} bytes)", &text[..end], text.len())
}

/// A message as one side gave it, for [`same`].
struct Got<'a> {
    level: &'a str,
    sqlstate: &'a str,
    text: &'a str,
    detail: Option<&'a str>,
    hint: Option<&'a str>,
    cursor: i32,
}

/// `got` is `want`, apart from where it was raised.
#[track_caller]
fn same(sql: &str, got: &Got<'_>, want: &Message) {
    assert!(
        (got.level, got.sqlstate, got.detail, got.hint, got.cursor)
            == (want.level, want.sqlstate, want.detail, None, want.cursor)
            && want.text.is(sql, got.text),
        "{} bytes: {} {} {} detail {:?} hint {:?} cursor {}, expected {want:?}",
        sql.len(),
        got.level,
        got.sqlstate,
        short(got.text),
        got.detail.map(short),
        got.hint.map(short),
        got.cursor,
    );
}

/// This parser gives `expected` for `sql`, and so does the oracle with
/// the `oracle` feature.
#[track_caller]
fn check(sql: &str, expected: &Outcome) {
    let (error, notices) = match parse(sql, &ParseOptions::default()) {
        Ok(out) => (None, out.notices),
        Err(failure) => (Some(failure.error), failure.notices),
    };
    match (&error, &expected.error) {
        (None, None) => {}
        (Some(e), Some(want)) => {
            let got = Got {
                level: "ERROR",
                sqlstate: e.sqlstate.as_str(),
                text: &e.message,
                detail: e.detail.as_deref(),
                hint: e.hint.as_deref(),
                cursor: e.cursor(sql),
            };
            same(sql, &got, want);
            assert_eq!(e.site, want.site, "{} bytes", sql.len());
        }
        (got, want) => panic!(
            "{} bytes: {:?}, expected {want:?}",
            sql.len(),
            got.as_ref().map(|e| short(&e.message))
        ),
    }
    assert_eq!(notices.len(), expected.notices.len(), "{} bytes", sql.len());
    for (n, want) in notices.iter().zip(&expected.notices) {
        let got = Got {
            level: n.severity_name(),
            sqlstate: n.sqlstate.as_str(),
            text: &n.message,
            detail: n.detail.as_deref(),
            hint: n.hint.as_deref(),
            cursor: n.cursor(sql),
        };
        same(sql, &got, want);
        assert_eq!(n.site, want.site, "{} bytes", sql.len());
    }
    drop((error, notices));
    #[cfg(feature = "oracle")]
    oracle::check(sql, expected);
}

#[cfg(feature = "oracle")]
mod oracle {
    use pg_oracle::{Gucs, Message, ParseVerdict, RawParseMode, parse};

    use super::{Got, Outcome, same, short};

    /// The oracle's `raw_parser` gives `expected` for `sql`, from the C
    /// calls the expected sites name.
    #[track_caller]
    pub fn check(sql: &str, expected: &Outcome) {
        let (error, notices) = match parse(sql, RawParseMode::Default, Gucs::default()) {
            ParseVerdict::Accept { notices, .. } => (None, notices),
            ParseVerdict::Reject { error, notices } => (Some(error), notices),
        };
        match (&error, &expected.error) {
            (None, None) => {}
            (Some(e), Some(want)) => same_as(sql, e, want),
            (got, want) => panic!(
                "{} bytes: the oracle gives {:?}, expected {want:?}",
                sql.len(),
                got.as_ref().map(|e| short(&e.message))
            ),
        }
        assert_eq!(notices.len(), expected.notices.len(), "{} bytes", sql.len());
        for (n, want) in notices.iter().zip(&expected.notices) {
            same_as(sql, n, want);
        }
    }

    #[track_caller]
    fn same_as(sql: &str, got: &Message, want: &super::Message) {
        let view = Got {
            level: got.severity,
            sqlstate: got.sqlstate.as_str(),
            text: &got.message,
            detail: got.detail.as_deref(),
            hint: got.hint.as_deref(),
            cursor: got.cursor,
        };
        same(sql, &view, want);
        let at = want.site.via(&got.message);
        let line = i32::try_from(at.line()).unwrap_or(i32::MAX);
        assert_eq!(
            (got.filename.as_str(), got.lineno),
            (at.file(), line),
            "{} bytes",
            sql.len()
        );
    }
}

/// Held by each test while it runs (see the module docs).
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Wait for the other tests, and keep them waiting until the guard is
/// dropped. A test that failed poisons the lock, which the next one
/// ignores: it shares nothing with it.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner)
}

const CELLS: usize = 1 << 26;

/// `opt_array_bounds: opt_array_bounds '[' ']'` appends to its list
/// (gram.y L14496-L14497). 2^26 `[]` make a list of 2^26 cells; one more asks
/// `repalloc` for 2^30 bytes (134 MB, 2.1 GiB for the oracle).
#[test]
#[ignore = "by hand: 134 MB statements, about 3 GiB each; see the module docs"]
fn lappend_stops_at_2_26_cells() {
    let _one = one_at_a_time();
    let sql = |n| repeat("SELECT 1::int", "[]", n, "");
    check(&sql(CELLS), &ACCEPT);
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
    let _one = one_at_a_time();
    let sql = |n| repeat("SELECT a", ".*", n, "()");
    check(
        &sql(CELLS - 1),
        &syntax_error("syntax error at or near \"(\"", 134_217_735, gram_y::L18922),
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
    let _one = one_at_a_time();
    let sql = |n| {
        repeat(
            "(SELECT 1 FOR SHARE OFFSET 1) ",
            "FOR SHARE ",
            n,
            "OFFSET 1",
        )
    };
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
    let _one = one_at_a_time();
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
    let _one = one_at_a_time();
    let sql = |n: usize| {
        repeat(
            "CREATE TRIGGER t BEFORE INSERT OR UPDATE OF a",
            ",a",
            n - 1,
            " ON t FOR EACH ROW EXECUTE FUNCTION f()",
        )
    };
    check(&sql(CELLS - 3), &ACCEPT);
    check(&sql(CELLS - 2), &too_long());
}

/// `TableFuncTypeName` copies the only column's type, `copyObject`
/// (gram.y L19306-L19323), and `list_copy_deep` copies its array bounds
/// with `new_list`: 2^26 - 3 `[]` pass, 2^26 - 2 do not (134 MB, 4.3 GiB
/// for the oracle, and 7.3 GiB for this parser, whose `copy_subtree` puts
/// a step for each element on its work list).
#[test]
#[ignore = "by hand: 134 MB statements, about 7 GiB each; see the module docs"]
fn copy_object_copies_lists_of_at_most_2_26_minus_3_cells() {
    let _one = one_at_a_time();
    let sql = |n| {
        repeat(
            "CREATE FUNCTION f() RETURNS TABLE (a int",
            "[]",
            n,
            ") AS $$x$$ LANGUAGE sql",
        )
    };
    check(&sql(CELLS - 3), &ACCEPT);
    check(&sql(CELLS - 2), &too_long());
}

/// `<xc><<EOF>>` reports an unterminated comment (scan.l L483) "at or
/// near" all of it, to the end of the input (`scanner_yyerror`,
/// L1236-L1240): a message 37 bytes longer than the comment. A comment of
/// 2^30 - 40 bytes gives that message, of 2^30 - 3 bytes, with its
/// cursor; one byte more makes it too long for `enlargeStringInfo`, and
/// two `pvsnprintf` (1 GiB, 4.2 to 6.3 GiB for the oracle).
#[test]
#[ignore = "by hand: 1 GiB statements, about 7 GiB each; see the module docs"]
fn an_at_or_near_text_stops_at_2_30_minus_3_bytes() {
    let _one = one_at_a_time();
    let sql = |message: usize| repeat("/*", "a", message - 37 - 2, "");
    let longest = sql(MAX_MESSAGE_LEN);
    let message = Text {
        before: "unterminated /* comment at or near \"".to_owned(),
        quoted: 0..longest.len(),
        after: "\"".to_owned(),
    };
    check(&longest, &reject(error("42601", message, 1, scan_l::L483)));
    drop(longest);
    check(&sql(MAX_MESSAGE_LEN + 1), &string_buffer_too_long());
    check(&sql(MAX_MESSAGE_LEN + 2), &out_of_memory());
}

/// An unquoted identifier is not a literal, so it can be as long as the
/// input. `truncate_identifier` quotes all of it in its NOTICE, then the
/// 63 bytes it keeps (scansup.c L99-L102): a message 100 bytes longer
/// than the identifier. An identifier of 2^30 - 103 bytes gives that
/// NOTICE, of 2^30 - 3 bytes, and the statement parses; one byte more
/// makes the NOTICE too long for `enlargeStringInfo`, and two
/// `pvsnprintf`, whose error then ends the parse, with no NOTICE (1 GiB,
/// 5.2 to 7.3 GiB for the oracle).
#[test]
#[ignore = "by hand: 1 GiB statements, about 8 GiB each; see the module docs"]
fn a_notice_stops_at_2_30_minus_3_bytes_and_its_error_ends_the_parse() {
    let _one = one_at_a_time();
    let sql = |message: usize| repeat("SELECT ", "a", message - 100, "");
    let longest = sql(MAX_MESSAGE_LEN);
    let notice = Message {
        level: "NOTICE",
        sqlstate: "42622",
        text: Text {
            before: "identifier \"".to_owned(),
            quoted: "SELECT ".len()..longest.len(),
            after: format!("\" will be truncated to \"{}\"", "a".repeat(63)),
        },
        detail: None,
        cursor: 0,
        site: scansup_c::L99,
    };
    let parses = Outcome {
        error: None,
        notices: vec![notice],
    };
    check(&longest, &parses);
    drop(longest);
    check(&sql(MAX_MESSAGE_LEN + 1), &string_buffer_too_long());
    check(&sql(MAX_MESSAGE_LEN + 2), &out_of_memory());
}

/// `makeRangeVarFromQualifiedName` names every part of a name it refuses,
/// "improper qualified name (too many dotted names): %s" (gram.y
/// L19393-L19397), joined by `NameListToString`: for `TABLE a.b.c...`, a
/// message 43 bytes longer than the statement. With 2^24 parts of up to
/// 63 bytes, the longest an identifier keeps, the message is 1 GiB: at
/// 2^30 - 2 bytes it is too long for `enlargeStringInfo`, at 2^30 - 1 for
/// `pvsnprintf` (1 GiB, 7 GiB for the oracle). The statement whose
/// message is 2^30 - 3 bytes is left out, UNVERIFIED: the oracle would
/// need about 10 GiB for it (an estimate). scan.l's and scansup.c's texts
/// show that length built, by the same code of elog.c.
#[test]
#[ignore = "by hand: 1 GiB statements, about 8 GiB each; see the module docs"]
fn a_qualified_name_too_long_to_name_fails_in_its_place() {
    let _one = one_at_a_time();
    let parts = (1 << 24) - 1;
    let sql = |message: usize| {
        let first = message - 43 - "TABLE ".len() - 64 * parts;
        repeat(
            &format!("TABLE {}", "a".repeat(first)),
            &format!(".{}", "a".repeat(63)),
            parts,
            "",
        )
    };
    check(&sql(MAX_MESSAGE_LEN + 1), &string_buffer_too_long());
    check(&sql(MAX_MESSAGE_LEN + 2), &out_of_memory());
}

/// The longest input, 2^30 - 3 bytes, parses, and one byte more fails
/// before its first token, with the size that `scanner_init` asks for,
/// 2^30 (1 GiB statements).
#[test]
#[ignore = "by hand: 1 GiB statements, about 2 GiB each; see the module docs"]
fn the_longest_input_parses_and_one_byte_more_fails() {
    let _one = one_at_a_time();
    let sql = |len: usize| repeat("SELECT 1", " ", len - "SELECT 1".len(), "");
    check(&sql(MAX_INPUT_LEN), &ACCEPT);
    check(&sql(MAX_INPUT_LEN + 1), &too_long());
}
