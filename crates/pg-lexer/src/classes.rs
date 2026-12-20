//! Character classes from scan.l's definitions section.
//!
//! flex runs in `8bit` mode, so these are **byte** classes. Every byte >= 0x80
//! is an identifier byte: U+00A0 (non-breaking space) is part of an
//! identifier, not whitespace.
//!
//! TODO(M2): implement as a 256-entry `static CLASS: [u8; 256]` of bit flags
//! (built by a `const fn`) and make INITIAL dispatch a `match` on the class of
//! the first byte (oxc and rustc_lexer use the same shape; see
//! docs/research/lexer_and_filter.md, Q4). Keep each predicate a one-liner
//! over the table so the hot loops inline.

/// `space [ \t\n\r\f\v]` (scan.l L190-L216). `\v` counts since PostgreSQL 17.
/// `scanner_isspace` in scansup.c must agree.
pub(crate) fn is_space(b: u8) -> bool {
    unimplemented!("M2: classes")
}

/// `newline [\n\r]`.
pub(crate) fn is_newline(b: u8) -> bool {
    unimplemented!("M2: classes")
}

/// `ident_start [A-Za-z\200-\377_]` (scan.l L332-L335).
pub(crate) fn is_ident_start(b: u8) -> bool {
    unimplemented!("M2: classes")
}

/// `ident_cont [A-Za-z\200-\377_0-9\$]`.
pub(crate) fn is_ident_cont(b: u8) -> bool {
    unimplemented!("M2: classes")
}

/// `dolq_start [A-Za-z\200-\377_]`.
pub(crate) fn is_dolq_start(b: u8) -> bool {
    unimplemented!("M2: classes")
}

/// `dolq_cont [A-Za-z\200-\377_0-9]`: unlike `ident_cont`, no `$`.
pub(crate) fn is_dolq_cont(b: u8) -> bool {
    unimplemented!("M2: classes")
}

/// `self [,()\[\].;\:\+\-\*\/\%\^\<\>\=]` (scan.l L366-L368): returned as the
/// byte itself when it stands alone.
pub(crate) fn is_self(b: u8) -> bool {
    unimplemented!("M2: classes")
}

/// ``op_chars [\~\!\@\#\^\&\|\`\?\+\-\*\/\%\<\>\=]``.
pub(crate) fn is_op_char(b: u8) -> bool {
    unimplemented!("M2: classes")
}
