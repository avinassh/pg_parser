//! Positional parameters `$1` (scan.l L402, L424 definitions; L994-L1008 rules).

use crate::diag::PgResult;
use crate::lexer::Lexer;
use crate::token::{Sink, Token};

impl Lexer<'_> {
    /// Lex `$` followed by a digit.
    ///
    /// TODO(M2):
    /// * `{param}` = `\${decdigit}+` (no `_` separators, unlike numbers):
    ///   PARAM with `pg_strtoint32_safe(text + 1)`; on overflow
    ///   `yyerror("parameter number too large")` (`$2147483648` reports
    ///   `at or near "$2147483648"`, cursor 1; verified).
    /// * `{param_junk}` = `\${decdigit}+{identifier}`: `yyerror("trailing junk
    ///   after parameter")`. It wins on length, so `$1abc`, `$1_000` and `$1_`
    ///   are all errors in vanilla PostgreSQL.
    ///   **libpg_query deletes this rule** (its patch 09) and lexes `$1abc` as
    ///   PARAM 1, IDENT "abc" and `$1_000` as PARAM 1, IDENT "_000". The probe
    ///   therefore cannot verify these cases; `tests/spec_lexer.rs` holds them
    ///   as source-derived expectations. Never "fix" this toward libpg_query.
    pub(crate) fn lex_param(&mut self, start: usize, sink: &mut Sink<'_>) -> PgResult<Token> {
        unimplemented!("M2: parameters")
    }
}
