//! Operators: the fixed two-character tokens, `{self}` and `{operator}`.
//!
//! scan.l L841-L884 (fixed tokens), L886-L992 (`{operator}` action).

use crate::diag::PgResult;
use crate::lexer::Lexer;
use crate::token::{Sink, Token};

impl Lexer<'_> {
    /// Lex at an `op_chars` or `self` byte.
    ///
    /// TODO(M2):
    /// * Fixed tokens first: `::` TYPECAST, `..` DOT_DOT, `:=` COLON_EQUALS,
    ///   `=>` EQUALS_GREATER, `<=` LESS_EQUALS, `>=` GREATER_EQUALS, `<>` and
    ///   `!=` NOT_EQUALS. They only win when `{operator}` does not match
    ///   longer (flex longest match): `<=-` is an `{operator}` match of length
    ///   3 that the post-processing below cuts back to LESS_EQUALS + `'-'`.
    /// * `{operator}` = `{op_chars}+`, then the C post-processing on the slice:
    ///   1. Cut at the first `/*` or `--` inside it.
    ///   2. If length > 1 and it ends in `+` or `-`, strip **all** trailing
    ///      `+`/`-` unless the remaining prefix contains one of
    ///      ``~ ! @ # ^ & | ` ? %``.
    ///   3. If anything was cut (`yyless`): one remaining char in
    ///      `,()[].;:+-*/%^<>=` returns that char; two remaining chars `=>`,
    ///      `>=`, `<=`, `<>`, `!=` return the special token.
    ///   4. Length >= NAMEDATALEN: `yyerror("operator too long")`.
    ///   5. Otherwise `Op` with the operator text as value.
    /// * A lone `{self}` byte returns itself as the token code.
    ///
    /// Verified (golden files): `a=-b` gives `'='`, `'-'`; `<=-` gives
    /// LESS_EQUALS, `'-'`; `!=-` is Op "!=-" (the `!` blocks stripping); `%-`
    /// is Op "%-"; `+-` gives `'+'`, `'-'`; `*/` is Op "*/"; `-->` is a
    /// comment; `x *-- c` gives IDENT, `'*'`.
    pub(crate) fn lex_operator(&mut self, start: usize, sink: &mut Sink<'_>) -> PgResult<Token> {
        unimplemented!("M2: operators")
    }
}
