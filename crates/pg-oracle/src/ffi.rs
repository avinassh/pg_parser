//! Raw bindings to `csrc/oracle.h`, which is the source of truth: every
//! struct here is `#[repr(C)]` with the same fields in the same order.
//!
//! This is the only module in the workspace, besides `alloc-count`, that may
//! use `unsafe`. Its safe wrappers ([`init`], [`parse`],
//! [`parse_error_bytes`], [`lex`], [`recognize`], [`bench`](fn@bench),
//! [`bench_memory`], [`time_parse`], [`memory_parse`], [`pin`],
//! [`max_stack_depth`]) copy
//! everything the C side returns into owned Rust values and free the C
//! memory before returning, so no raw pointer escapes this module.
//!
//! Every function here must run on the oracle thread (`crate::with_oracle`):
//! the C side aborts the process when called from any other thread.

use std::ffi::{CStr, CString, c_char, c_int};
use std::ptr;

use crate::{Gucs, Message, MessageBytes, Token, TokenValue};

#[repr(C)]
struct PgoGucs {
    standard_conforming_strings: c_int,
    backslash_quote: c_int,
    escape_string_warning: c_int,
}

#[repr(C)]
struct PgoMessage {
    severity: *const c_char,
    sqlstate: [c_char; 6],
    message: *mut c_char,
    detail: *mut c_char,
    hint: *mut c_char,
    cursor: c_int,
    filename: *mut c_char,
    lineno: c_int,
}

#[repr(C)]
struct PgoParseResult {
    accepted: c_int,
    error: PgoMessage,
    notices: *mut PgoMessage,
    n_notices: usize,
    node_text: *mut c_char,
    node_text_failed: c_int,
    node_text_error: PgoMessage,
    stmt_spans: *mut i32,
    n_stmts: usize,
}

#[repr(C)]
struct PgoToken {
    code: c_int,
    start: c_int,
    end: c_int,
    value_kind: c_int,
    ival: c_int,
    str_: *mut c_char,
}

#[repr(C)]
struct PgoLexResult {
    tokens: *mut PgoToken,
    n_tokens: usize,
    failed: c_int,
    error: PgoMessage,
    notices: *mut PgoMessage,
    n_notices: usize,
}

#[repr(C)]
struct PgoBenchResult {
    elapsed_ns: i64,
    checksum: u64,
    failed: c_int,
    failed_at: usize,
    error: PgoMessage,
}

#[repr(C)]
struct PgoTimeResult {
    elapsed_ns: i64,
    accepted: c_int,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PgoStmtMemory {
    palloc_calls: u64,
    palloc_bytes: u64,
    blocks: u64,
    block_bytes: u64,
}

#[repr(C)]
struct PgoMemoryResult {
    memory: PgoStmtMemory,
    accepted: c_int,
}

const PGO_VALUE_NONE: c_int = 0;
const PGO_VALUE_INT: c_int = 1;
const PGO_VALUE_STR: c_int = 2;
const PGO_VALUE_KEYWORD: c_int = 3;

pub(crate) const PGO_BENCH_RAW_PARSER: c_int = 0;
pub(crate) const PGO_BENCH_RAW_PARSER_NEW_CONTEXT: c_int = 1;
pub(crate) const PGO_BENCH_CORE_YYLEX: c_int = 2;
pub(crate) const PGO_BENCH_BASE_YYLEX: c_int = 3;
pub(crate) const PGO_BENCH_RECOGNIZE: c_int = 4;

unsafe extern "C" {
    fn pgo_init();
    fn pgo_parse(sql: *const c_char, mode: c_int, gucs: *const PgoGucs, out: *mut PgoParseResult);
    fn pgo_free_parse(res: *mut PgoParseResult);
    fn pgo_lex(sql: *const c_char, filtered: c_int, gucs: *const PgoGucs, out: *mut PgoLexResult);
    fn pgo_free_lex(res: *mut PgoLexResult);
    fn pgo_recognize(sql: *const c_char, gucs: *const PgoGucs, error: *mut PgoMessage) -> c_int;
    fn pgo_free_message(msg: *mut PgoMessage);
    fn pgo_bench(
        target: c_int,
        texts: *const c_char,
        len: usize,
        n: usize,
        gucs: *const PgoGucs,
        out: *mut PgoBenchResult,
    );
    fn pgo_bench_memory(
        texts: *const c_char,
        len: usize,
        n: usize,
        gucs: *const PgoGucs,
        stmt_out: *mut PgoStmtMemory,
        out: *mut PgoBenchResult,
    );
    fn pgo_time_parse(
        sql: *const c_char,
        mode: c_int,
        gucs: *const PgoGucs,
        out: *mut PgoTimeResult,
    );
    fn pgo_memory_parse(
        sql: *const c_char,
        mode: c_int,
        gucs: *const PgoGucs,
        out: *mut PgoMemoryResult,
    );
    fn pgo_pin() -> *const c_char;
    fn pgo_max_stack_depth() -> c_int;
}

/// What PostgreSQL itself reads: the text up to the first NUL (decision D6).
fn c_sql(sql: &str) -> CString {
    let end = sql
        .as_bytes()
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(sql.len());
    CString::new(&sql.as_bytes()[..end]).expect("no NUL before end")
}

fn c_gucs(gucs: Gucs) -> PgoGucs {
    PgoGucs {
        standard_conforming_strings: gucs.standard_conforming_strings.into(),
        backslash_quote: gucs.backslash_quote as c_int,
        escape_string_warning: gucs.escape_string_warning.into(),
    }
}

/// Copies a NUL-terminated C string; NULL gives `None`.
///
/// # Safety
/// `p` is NULL or points to a NUL-terminated string that stays valid for
/// the duration of the call.
unsafe fn opt_bytes(p: *const c_char) -> Option<Vec<u8>> {
    if p.is_null() {
        None
    } else {
        // SAFETY: non-NULL, and the caller guarantees termination.
        Some(unsafe { CStr::from_ptr(p) }.to_bytes().to_vec())
    }
}

/// Error texts are UTF-8 because the database encoding is UTF-8, except
/// that an "at or near" text can end inside a character and quote a lone
/// lead byte (`tests/messages.rs`). `String::from_utf8_lossy` replaces such
/// bytes with U+FFFD, as `pg_lexer::PgError` does.
fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// # Safety
/// `m` was filled by the C side and not yet freed.
unsafe fn message_bytes(m: &PgoMessage) -> MessageBytes {
    // SAFETY (all three reads): the C side wrote NUL-terminated strings or
    // NULL into these fields (oracle.c, pgo_copy_message), and they live
    // until the caller frees the result.
    MessageBytes {
        message: unsafe { opt_bytes(m.message) }.unwrap_or_default(),
        detail: unsafe { opt_bytes(m.detail) },
        hint: unsafe { opt_bytes(m.hint) },
    }
}

/// # Safety
/// `m` was filled by the C side and not yet freed.
unsafe fn message(m: &PgoMessage) -> Message {
    // SAFETY: the C side NUL-terminates `sqlstate` inside `*m`
    // (oracle.c, pgo_copy_message).
    let sqlstate = unsafe { opt_bytes(m.sqlstate.as_ptr()) }.unwrap_or_default();
    // SAFETY: the caller's guarantee.
    let texts = unsafe { message_bytes(m) };
    // SAFETY: a string constant from pgo_severity, or NULL in a message the
    // C side never filled.
    let severity = unsafe { opt_bytes(m.severity) }.unwrap_or_default();
    // SAFETY: the caller's guarantee; NULL when elog.c had none.
    let filename = unsafe { opt_bytes(m.filename) }.unwrap_or_default();
    Message {
        severity: severity_name(&severity),
        sqlstate: text(sqlstate),
        message: text(texts.message),
        detail: texts.detail.map(text),
        hint: texts.hint.map(text),
        cursor: m.cursor,
        filename: text(filename),
        lineno: m.lineno,
    }
}

/// The C side's severity name as a `'static` string.
fn severity_name(name: &[u8]) -> &'static str {
    match name {
        b"DEBUG" => "DEBUG",
        b"LOG" => "LOG",
        b"INFO" => "INFO",
        b"NOTICE" => "NOTICE",
        b"WARNING" => "WARNING",
        b"ERROR" => "ERROR",
        b"FATAL" => "FATAL",
        b"PANIC" => "PANIC",
        _ => "???",
    }
}

/// # Safety
/// `p` points to `n` messages filled by the C side, or `n` is 0.
unsafe fn messages(p: *const PgoMessage, n: usize) -> Vec<Message> {
    if n == 0 {
        return Vec::new();
    }
    // SAFETY: the C side allocated `n` initialized messages at `p`.
    let slice = unsafe { std::slice::from_raw_parts(p, n) };
    // SAFETY: each element was filled by the C side.
    slice.iter().map(|m| unsafe { message(m) }).collect()
}

pub(crate) fn init() {
    // SAFETY: takes no arguments; the C side records the calling thread,
    // which is the oracle thread (crate::with_oracle), and ignores later
    // calls from it.
    unsafe { pgo_init() }
}

/// [`parse`]'s result; `error` is `None` when PostgreSQL accepted.
pub(crate) struct Parsed {
    pub error: Option<Message>,
    pub notices: Vec<Message>,
    pub node_text: Result<String, Message>,
    pub stmts: Vec<(i32, i32)>,
}

/// Runs `pgo_parse` and gives its result to `read`, then frees it: the
/// result's pointers are valid until `read` returns.
fn with_parse<R>(sql: &str, mode: i32, gucs: Gucs, read: impl FnOnce(&PgoParseResult) -> R) -> R {
    let sql = c_sql(sql);
    let gucs = c_gucs(gucs);
    let mut res = std::mem::MaybeUninit::<PgoParseResult>::zeroed();
    // SAFETY: `sql` and `gucs` outlive the call; pgo_parse initializes every
    // field of `*res` (it starts with a memset), whatever happens inside.
    unsafe { pgo_parse(sql.as_ptr(), mode, &gucs, res.as_mut_ptr()) };
    // SAFETY: initialized by pgo_parse.
    let mut res = unsafe { res.assume_init() };
    let value = read(&res);
    // SAFETY: `res` came from pgo_parse and is freed once.
    unsafe { pgo_free_parse(&mut res) };
    value
}

/// The texts of `raw_parser`'s error, as PostgreSQL's bytes.
pub(crate) fn parse_error_bytes(sql: &str, mode: i32, gucs: Gucs) -> Option<MessageBytes> {
    with_parse(sql, mode, gucs, |res| {
        // SAFETY: filled by pgo_parse, and freed only after this returns.
        (res.accepted == 0).then(|| unsafe { message_bytes(&res.error) })
    })
}

pub(crate) fn parse(sql: &str, mode: i32, gucs: Gucs) -> Parsed {
    // SAFETY: filled by pgo_parse, and freed only after this returns.
    with_parse(sql, mode, gucs, |res| unsafe { parsed(res) })
}

/// # Safety
/// `res` was filled by pgo_parse and not yet freed.
unsafe fn parsed(res: &PgoParseResult) -> Parsed {
    let accepted = res.accepted != 0;
    // SAFETY: the caller's guarantee covers every pointer below.
    unsafe {
        Parsed {
            error: (!accepted).then(|| message(&res.error)),
            notices: messages(res.notices, res.n_notices),
            node_text: if res.node_text_failed != 0 {
                Err(message(&res.node_text_error))
            } else {
                Ok(text(opt_bytes(res.node_text).unwrap_or_default()))
            },
            stmts: if res.n_stmts == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(res.stmt_spans, 2 * res.n_stmts)
                    .chunks_exact(2)
                    .map(|span| (span[0], span[1]))
                    .collect()
            },
        }
    }
}

/// [`lex`]'s result.
pub(crate) struct Lexed {
    pub tokens: Vec<Token>,
    pub error: Option<Message>,
    pub notices: Vec<Message>,
}

pub(crate) fn lex(sql: &str, filtered: bool, gucs: Gucs) -> Lexed {
    let sql = c_sql(sql);
    let gucs = c_gucs(gucs);
    let mut res = std::mem::MaybeUninit::<PgoLexResult>::zeroed();
    // SAFETY: as in `with_parse`; pgo_lex initializes `*res` first.
    unsafe { pgo_lex(sql.as_ptr(), filtered.into(), &gucs, res.as_mut_ptr()) };
    // SAFETY: initialized by pgo_lex.
    let mut res = unsafe { res.assume_init() };
    let raw = if res.n_tokens == 0 {
        &[][..]
    } else {
        // SAFETY: pgo_lex allocated `n_tokens` initialized tokens.
        unsafe { std::slice::from_raw_parts(res.tokens, res.n_tokens) }
    };
    let tokens = raw
        .iter()
        .map(|t| Token {
            code: u16::try_from(t.code).expect("token codes fit u16"),
            start: t.start,
            end: t.end,
            value: match t.value_kind {
                PGO_VALUE_NONE => TokenValue::None,
                PGO_VALUE_INT => TokenValue::Int(t.ival),
                // SAFETY: the C side strdup'd these; freed by pgo_free_lex.
                PGO_VALUE_STR => TokenValue::Str(unsafe { opt_bytes(t.str_) }.unwrap_or_default()),
                PGO_VALUE_KEYWORD => TokenValue::Keyword(text(
                    // SAFETY: as above.
                    unsafe { opt_bytes(t.str_) }.unwrap_or_default(),
                )),
                other => panic!("pg-oracle: unknown token value kind {other}"),
            },
        })
        .collect();
    // SAFETY: filled by pgo_lex, freed below.
    let error = (res.failed != 0).then(|| unsafe { message(&res.error) });
    // SAFETY: as above.
    let notices = unsafe { messages(res.notices, res.n_notices) };
    // SAFETY: `res` came from pgo_lex and is freed once.
    unsafe { pgo_free_lex(&mut res) };
    Lexed {
        tokens,
        error,
        notices,
    }
}

pub(crate) fn recognize(sql: &str, gucs: Gucs) -> Result<(), Box<Message>> {
    let sql = c_sql(sql);
    let gucs = c_gucs(gucs);
    let mut error = PgoMessage {
        severity: ptr::null(),
        sqlstate: [0; 6],
        message: ptr::null_mut(),
        detail: ptr::null_mut(),
        hint: ptr::null_mut(),
        cursor: 0,
        filename: ptr::null_mut(),
        lineno: 0,
    };
    // SAFETY: `sql` and `gucs` outlive the call; pgo_recognize fills
    // `error` when it returns 0 and leaves its pointers NULL otherwise.
    let accepted = unsafe { pgo_recognize(sql.as_ptr(), &gucs, &mut error) } != 0;
    // SAFETY: filled by pgo_recognize.
    let result = if accepted {
        Ok(())
    } else {
        Err(Box::new(unsafe { message(&error) }))
    };
    // SAFETY: frees what pgo_recognize allocated (free(NULL) is a no-op).
    unsafe { pgo_free_message(&mut error) };
    result
}

/// `pgo_bench` over a batch: `texts` holds `gucs.len()` statements, each
/// ending in a NUL (`crate::BenchBatch` builds it so). Returns the loop's
/// time in nanoseconds and its checksum, or the index of the statement
/// that raised an ERROR, with the ERROR.
pub(crate) fn bench(
    target: c_int,
    texts: &[u8],
    gucs: &[Gucs],
) -> Result<(i64, u64), Box<(usize, Message)>> {
    assert_eq!(
        texts.iter().filter(|&&b| b == 0).count(),
        gucs.len(),
        "one NUL-terminated text per statement"
    );
    let gucs: Vec<PgoGucs> = gucs.iter().map(|&g| c_gucs(g)).collect();
    let mut res = std::mem::MaybeUninit::<PgoBenchResult>::zeroed();
    // SAFETY: `texts` holds `gucs.len()` NUL-terminated strings in `len`
    // bytes (checked above), `gucs` has an element per statement, and both
    // outlive the call; pgo_bench initializes every field of `*res` first.
    unsafe {
        pgo_bench(
            target,
            texts.as_ptr().cast(),
            texts.len(),
            gucs.len(),
            gucs.as_ptr(),
            res.as_mut_ptr(),
        )
    };
    // SAFETY: initialized by pgo_bench.
    let mut res = unsafe { res.assume_init() };
    let result = if res.failed != 0 {
        // SAFETY: filled by pgo_bench when it sets `failed`.
        Err(Box::new((res.failed_at, unsafe { message(&res.error) })))
    } else {
        Ok((res.elapsed_ns, res.checksum))
    };
    // SAFETY: frees what pgo_bench allocated for the error (free(NULL) is a
    // no-op when there was none).
    unsafe { pgo_free_message(&mut res.error) };
    result
}

/// `pgo_bench_memory` over a batch, as [`bench`] takes it: per statement,
/// the calls of the context's alloc method and their bytes, and the
/// blocks malloc'd for the statement and their bytes; or the index of the
/// statement that raised an ERROR, with the ERROR.
pub(crate) fn bench_memory(
    texts: &[u8],
    gucs: &[Gucs],
) -> Result<Vec<crate::StmtMemory>, Box<(usize, Message)>> {
    assert_eq!(
        texts.iter().filter(|&&b| b == 0).count(),
        gucs.len(),
        "one NUL-terminated text per statement"
    );
    let gucs: Vec<PgoGucs> = gucs.iter().map(|&g| c_gucs(g)).collect();
    let mut stmts = vec![PgoStmtMemory::default(); gucs.len()];
    let mut res = std::mem::MaybeUninit::<PgoBenchResult>::zeroed();
    // SAFETY: as for pgo_bench in `bench`, and `stmts` has an element per
    // statement for pgo_bench_memory to fill.
    unsafe {
        pgo_bench_memory(
            texts.as_ptr().cast(),
            texts.len(),
            gucs.len(),
            gucs.as_ptr(),
            stmts.as_mut_ptr(),
            res.as_mut_ptr(),
        )
    };
    // SAFETY: initialized by pgo_bench_memory.
    let mut res = unsafe { res.assume_init() };
    let result = if res.failed != 0 {
        // SAFETY: filled by pgo_bench_memory when it sets `failed`.
        Err(Box::new((res.failed_at, unsafe { message(&res.error) })))
    } else {
        Ok(stmts
            .iter()
            .map(|m| crate::StmtMemory {
                palloc_calls: m.palloc_calls,
                palloc_bytes: m.palloc_bytes,
                blocks: m.blocks,
                block_bytes: m.block_bytes,
            })
            .collect())
    };
    // SAFETY: frees what pgo_bench_memory allocated for the error
    // (free(NULL) is a no-op when there was none).
    unsafe { pgo_free_message(&mut res.error) };
    result
}

/// `pgo_time_parse`: the nanoseconds of one `raw_parser` call, timed in
/// C, and whether it returned. The text is copied before the clock starts.
pub(crate) fn time_parse(sql: &str, mode: i32, gucs: Gucs) -> (i64, bool) {
    let sql = c_sql(sql);
    let gucs = c_gucs(gucs);
    let mut res = std::mem::MaybeUninit::<PgoTimeResult>::zeroed();
    // SAFETY: `sql` and `gucs` outlive the call; pgo_time_parse initializes
    // both fields of `*res` (it starts with a memset) and keeps no pointer.
    unsafe { pgo_time_parse(sql.as_ptr(), mode, &gucs, res.as_mut_ptr()) };
    // SAFETY: initialized by pgo_time_parse.
    let res = unsafe { res.assume_init() };
    (res.elapsed_ns, res.accepted != 0)
}

/// `pgo_memory_parse`: what one `raw_parser` call asked of its memory
/// context, up to its return or its ERROR, and whether it returned.
pub(crate) fn memory_parse(sql: &str, mode: i32, gucs: Gucs) -> (crate::StmtMemory, bool) {
    let sql = c_sql(sql);
    let gucs = c_gucs(gucs);
    let mut res = std::mem::MaybeUninit::<PgoMemoryResult>::zeroed();
    // SAFETY: `sql` and `gucs` outlive the call; pgo_memory_parse
    // initializes every field of `*res` (it starts with a memset) and keeps
    // no pointer.
    unsafe { pgo_memory_parse(sql.as_ptr(), mode, &gucs, res.as_mut_ptr()) };
    // SAFETY: initialized by pgo_memory_parse.
    let res = unsafe { res.assume_init() };
    let m = res.memory;
    let memory = crate::StmtMemory {
        palloc_calls: m.palloc_calls,
        palloc_bytes: m.palloc_bytes,
        blocks: m.blocks,
        block_bytes: m.block_bytes,
    };
    (memory, res.accepted != 0)
}

pub(crate) fn pin() -> &'static str {
    // SAFETY: pgo_pin returns a pointer to a string literal.
    let pin = unsafe { CStr::from_ptr(pgo_pin()) };
    pin.to_str().expect("the pin is ASCII")
}

pub(crate) fn max_stack_depth() -> i32 {
    // SAFETY: reads an int the C side set in pgo_init.
    unsafe { pgo_max_stack_depth() }
}
