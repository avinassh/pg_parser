//! `core_yylex`: the INITIAL start condition and the main dispatch.
//!
//! flex semantics to reproduce (scan.l L151-L158): "The longest pattern which
//! matches an input string is always chosen. For equal-length patterns, the
//! first occurring in the rules list is chosen." scan.l is written so flex
//! never backs up; a rule action may "put back" input with `yyless(n)`, which
//! in this port is "set `pos`". Between tokens the scanner is always in
//! INITIAL, so the only state carried across calls is the cursor.

use crate::TokenSource;
use crate::config::LexConfig;
use crate::diag::PgResult;
use crate::token::{Sink, Token};

/// The core scanner (`core_yylex`). Construct one per statement string.
pub struct Lexer<'src> {
    /// Input, truncated at the first NUL byte (decision D6).
    pub(crate) src: &'src str,
    /// Current byte offset (flex's `yy_c_buf_p`).
    pub(crate) pos: usize,
    pub(crate) cfg: LexConfig,
}

impl<'src> Lexer<'src> {
    /// `scanner_init`: start scanning `src` with `cfg`.
    ///
    /// PostgreSQL copies the input with `strlen`, so it never sees bytes after
    /// the first NUL. Do the same: truncate `src` at the first `\0`.
    /// Allocate nothing here; the prototype's zero-allocation `new` is part of
    /// why it beat C's `scanner_init` (which pallocs a copy and a 1 KB buffer).
    pub fn new(src: &'src str, cfg: LexConfig) -> Self {
        // TODO(M2): truncate at NUL (memchr), store fields, pos = 0. After
        // truncation, an input longer than `crate::MAX_INPUT_LEN` makes the
        // first `next_token` return `diag::input_too_long` (decision D25).
        unimplemented!("M2: Lexer::new")
    }

    /// The NUL-truncated input.
    pub fn source(&self) -> &'src str {
        self.src
    }

    /// `core_yylex`: the next token, or the error PostgreSQL raises at this
    /// point. After an error the lexer must not be called again.
    ///
    /// TODO(M2): implement the INITIAL rules in this order (scan.l L443-L1105;
    /// the order matters only for equal-length matches, see each module):
    ///
    /// 1. `{whitespace}` = spaces and `--` comments (`comments`); `/*` comments
    ///    via `{xcstart}` (`comments`). `{xcstart}` is `\/\*{op_chars}*` so
    ///    that `/*` beats `{operator}` on length; the action does `yyless(2)`.
    /// 2. String starts (`strings`): `[bB]'` (xb), `[xX]'` (xh), `[nN]'`
    ///    (`yyless(1)`, returns the `NCHAR` keyword token, value "nchar"; IDENT
    ///    "n" if NCHAR were not a keyword), `'` (xq, or xe when
    ///    `standard_conforming_strings` is off), `[eE]'` (xe), `[uU]&'` (xus).
    /// 3. `$`: `{dolqdelim}` / `{dolqfailed}` (`dollar`), `{param}` /
    ///    `{param_junk}` (`params`), else `{other}`.
    /// 4. `"` (xd) and `[uU]&"` (xui), `{xufailed}` (`idents`).
    /// 5. Fixed operators `::` `..` `:=` `=>` `<=` `>=` `<>` `!=`, `{self}`,
    ///    `{operator}` (`operators`). Note `..` (DOT_DOT) vs numbers: `1..10`
    ///    is ICONST DOT_DOT ICONST via `{numericfail}` (`numbers`).
    /// 6. Digits, or `.` followed by a digit: the number DFA (`numbers`).
    /// 7. `{identifier}` (`idents`): keyword lookup first, then
    ///    `downcase_truncate_identifier`.
    /// 8. `{other}` (`.`): return the byte itself as the token code; this is
    ///    how `\` reaches the grammar (`SELECT\A` lexes `'\'`).
    /// 9. `<<EOF>>`: `SET_YYLLOC()` then code 0; the location is the input
    ///    length (`EOF@n..n`).
    ///
    /// Every token sets `start` the way `SET_YYLLOC()` does in the *first*
    /// rule of a multi-rule token (a string's opening quote, not its body).
    pub fn next_token(&mut self, sink: &mut Sink<'_>) -> PgResult<Token> {
        unimplemented!("M2: core_yylex")
    }

    /// Byte at `pos + i`, or 0 past the end (sentinel-free peeking; the input
    /// has no NUL after truncation, so 0 is an unambiguous end marker).
    pub(crate) fn peek(&self, i: usize) -> u8 {
        // TODO(M2): self.src.as_bytes().get(self.pos + i).copied().unwrap_or(0)
        unimplemented!("M2: Lexer::peek")
    }
}

impl TokenSource for Lexer<'_> {
    fn next_token(&mut self, sink: &mut Sink<'_>) -> PgResult<Token> {
        Lexer::next_token(self, sink)
    }
    fn source(&self) -> &str {
        self.src
    }
}
