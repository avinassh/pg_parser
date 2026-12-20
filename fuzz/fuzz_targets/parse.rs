//! Parser robustness: any input must parse or fail with a PgError, never
//! panic or overflow the stack (no recursion anywhere).
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let _ = data;
    // TODO(M3): pg_parser::parse on the sanitised input; also run the
    // pg-node-text writer on success.
});
