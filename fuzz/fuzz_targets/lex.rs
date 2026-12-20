//! Lexer robustness: any input (mapped to UTF-8, NUL removed) must produce a
//! token stream or one error, never a panic, and spans must be in bounds and
//! non-decreasing.
//!
//! Dictionary (TODO(M2), `fuzz/dict/sql.dict`): the 494 keywords plus `'`,
//! `"`, `$$`, `$a$`, `U&`, `E'`, `UESCAPE`, `/*`, `*/`, `--`, `\n`, `\\u`,
//! `\\U`, `\\x`, `0x`, `0o`, `0b`, `_`, `..`, `.`, `e+`, and every operator
//! character.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let _ = data;
    // TODO(M2): String::from_utf8_lossy, drop NULs, lex to EOF with
    // pg_lexer::Filter, assert span invariants.
});
