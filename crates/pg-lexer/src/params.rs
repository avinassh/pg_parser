//! Positional parameters `$1` (scan.l L402, L424 definitions; L994-L1008 rules).

use crate::classes::{is_ident_cont, is_ident_start};
use crate::diag::PgResult;
use crate::lexer::Lexer;
use crate::numbers::integer_value;
use crate::site::scan_l;
use crate::token::{Token, TokenValue};
use pg_grammar_tables::active::tok;

impl Lexer<'_> {
    /// Lex `$` followed by a digit.
    ///
    /// * `{param}` = `\${decdigit}+` (no `_` separators, unlike numbers):
    ///   PARAM with `pg_strtoint32_safe(text + 1)`; on overflow
    ///   `yyerror("parameter number too large")` (`$2147483648` reports
    ///   `at or near "$2147483648"`, cursor 1; verified).
    /// * `{param_junk}` = `\${decdigit}+{identifier}`: `yyerror("trailing junk
    ///   after parameter")`. Digits are not `{ident_start}`, so the
    ///   identifier can only start after the last digit; it wins on length,
    ///   so `$1abc`, `$1_000` and `$1_` are all errors in vanilla PostgreSQL.
    ///   **libpg_query deletes this rule** (its patch 09) and lexes `$1abc` as
    ///   PARAM 1, IDENT "abc" and `$1_000` as PARAM 1, IDENT "_000". The
    ///   vanilla results are in `tests/golden/pg18/base_yylex_core_cases.txt`,
    ///   from `pg-oracle`. Never "fix" this toward libpg_query.
    pub(crate) fn lex_param(&mut self, start: usize) -> PgResult<Token> {
        let mut digits_end = start + 1;
        while self.byte(digits_end).is_ascii_digit() {
            digits_end += 1;
        }
        if is_ident_start(self.byte(digits_end)) {
            let mut end = digits_end + 1;
            while is_ident_cont(self.byte(end)) {
                end += 1;
            }
            return Err(self.yyerror(scan_l::L1007, "trailing junk after parameter", start, end));
        }
        let digits = self.bytes().get(start + 1..digits_end).unwrap_or_default();
        match integer_value(digits) {
            Some(val) => Ok(self.token(tok::PARAM, start, digits_end, TokenValue::Int(val))),
            None => Err(self.yyerror(
                scan_l::L1001,
                "parameter number too large",
                start,
                digits_end,
            )),
        }
    }
}
