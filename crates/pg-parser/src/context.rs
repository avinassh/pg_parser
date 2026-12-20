//! `Cx`: everything an action can touch.
//!
//! In C, actions reach their state through `yyscanner` (`pg_yyget_extra`):
//! the scanner, the `parsetree` result slot, and the error-position helpers.
//! Here it is one struct passed by `&mut`, because actions run strictly in
//! sequence; no `RefCell`, no globals.
//!
//! Besides the fields, `Cx` has the few services every action and runtime
//! helper needs: errors ([`Cx::error`], [`Cx::parser_yyerror`]), warnings
//! and notices ([`Cx::notice`]), and strings that gram.y writes as C
//! literals or computes ([`Cx::const_str`], [`Cx::push_str`]).

use pg_ast::{Ast, ListId, Loc, StrId};
use pg_lexer::{Notice, PgError, PgResult, Severity, Sink, SqlState, Token};

use crate::errors::{self, out_of_memory};
use crate::runtime::gram_private::{KeyAction, SelectLimit};

/// Action context for one parse.
pub struct Cx {
    /// The tree being built. It holds its own copy of the source
    /// (`ast.source()`), which error text and `stmt_len` use.
    pub ast: Ast,
    /// `pg_yyget_extra(yyscanner)->parsetree`: six `parse_toplevel`
    /// alternatives stash their result here instead of in `$$`.
    pub parsetree: ListId,
    /// NOTICEs and WARNINGs, in emission order. The lexer writes here too,
    /// through the `Sink` that [`Cx::sink`] builds for each token (decision
    /// D18), so lexer and action notices interleave correctly.
    pub notices: Vec<Notice>,
    /// The last token the driver fetched, whether or not it has been
    /// shifted yet: C's `*yylloc` and the end of flex's current match, which
    /// `parser_yyerror` reports ("at or near", gram.y L150, scan.l
    /// L1222-L1241). Set by `Reducer::fetched` (decision D18).
    pub last_token: Option<Token>,
    /// Side vector for gram.y's `SelectLimit`, which does not fit in an
    /// 8-byte slot; a slot holds its index
    /// ([`crate::runtime::gram_private`]).
    pub select_limits: Vec<SelectLimit>,
    /// Side vector for the two `KeyAction`s of a `KeyActions`, whose slot
    /// holds their indices.
    pub key_actions: Vec<KeyAction>,
}

impl Cx {
    /// A context around an arena (fresh, or with recycled buffers).
    pub fn new(ast: Ast) -> Self {
        Cx {
            ast,
            parsetree: ListId::NIL,
            notices: Vec::new(),
            last_token: None,
            select_limits: Vec::new(),
            key_actions: Vec::new(),
        }
    }

    /// The lexer's output channels for one `next_token` call: the arena's
    /// string buffer and the notice list (decision D18).
    pub fn sink(&mut self) -> Sink<'_> {
        Sink {
            buf: self.ast.strs_mut().buf_mut(),
            notices: &mut self.notices,
        }
    }

    /// `ereport(ERROR, (errcode(sqlstate), errmsg(message),
    /// errdetail(detail), errhint(hint), parser_errposition(location)))`:
    /// [`crate::errors::action_error`] over this parse's source text.
    ///
    /// Pass `None` for an absent `errdetail` or `errhint`, and
    /// [`Loc::UNKNOWN`] for an absent `parser_errposition`. An `ereport`
    /// without `errcode` uses [`crate::errors::ERRCODE_INTERNAL_ERROR`],
    /// elog.c's default for ERROR. Returns the error; the caller returns it
    /// (`return Err(cx.error(..).into())`, decision D26).
    pub fn error(
        &self,
        sqlstate: SqlState,
        message: impl Into<String>,
        detail: Option<&str>,
        hint: Option<&str>,
        location: Loc,
    ) -> PgError {
        errors::action_error(self.ast.source(), sqlstate, message, detail, hint, location)
    }

    /// `ereport(WARNING, ...)` or `ereport(NOTICE, ...)`: append the message
    /// to [`Cx::notices`], after everything the lexer and earlier actions
    /// emitted (decision D13).
    ///
    /// An `ereport` without `errcode` uses elog.c's default for its level:
    /// [`crate::errors::ERRCODE_WARNING`] for WARNING (gram.y's four "GLOBAL
    /// is deprecated in temporary table creation" sites),
    /// [`crate::errors::ERRCODE_SUCCESSFUL_COMPLETION`] for NOTICE. Fails
    /// only when `parser_errposition` itself raises an error, which then
    /// ends the parse in place of the message
    /// ([`crate::errors::action_notice`]).
    pub fn notice(
        &mut self,
        severity: Severity,
        sqlstate: SqlState,
        message: impl Into<String>,
        detail: Option<&str>,
        hint: Option<&str>,
        location: Loc,
    ) -> PgResult<()> {
        let notice = errors::action_notice(
            self.ast.source(),
            severity,
            sqlstate,
            message,
            detail,
            hint,
            location,
        )?;
        self.notices.push(notice);
        Ok(())
    }

    /// `parser_yyerror(message)`: a 42601 error "at or near" the last token
    /// the driver fetched ([`Cx::last_token`]); see
    /// [`crate::errors::parser_yyerror`].
    pub fn parser_yyerror(&self, message: &str) -> PgError {
        errors::parser_yyerror(self.ast.source(), message, self.last_token.as_ref())
    }

    /// What C's `%s` prints for a `char *` in a message: the string, or
    /// `(null)` for NULL, as PostgreSQL's own `snprintf` substitutes it
    /// (snprintf.c L686-L691 at the pin, not vendored).
    pub fn percent_s(&self, s: Option<StrId>) -> &str {
        s.map_or("(null)", |s| self.ast.strs().get(s))
    }

    /// A C string literal that an action or helper stores in the tree:
    /// `n->name = "client_encoding"`, `makeString("pg_catalog")`,
    /// `pstrdup($1)` of a keyword's text. Strings are immutable here, so
    /// `pstrdup` needs no copy, and a literal needs none per use.
    ///
    /// TODO(M3): store each literal once per parse through the string heap's
    /// API for constants (the pg-ast follow-up), so that this cannot fail.
    /// Until then each call appends a copy, and `StrHeap::push` panics past
    /// 4 GiB of strings.
    pub fn const_str(&mut self, s: &'static str) -> StrId {
        self.ast.strs_mut().push(s)
    }

    /// A string an action or helper computes (`psprintf`, `pstrdup` of
    /// built text): appended to the arena's string heap. Fails with
    /// [`crate::errors::out_of_memory`] instead of panicking when the heap's
    /// `u32` offsets would overflow (AGENT.md rule 6; decision D25 bounds
    /// the input, not what actions add).
    pub fn push_str(&mut self, s: &str) -> PgResult<StrId> {
        let strs = self.ast.strs_mut();
        let end = strs.buf_mut().len().checked_add(s.len());
        if end.is_none_or(|end| u32::try_from(end).is_err()) {
            return Err(out_of_memory().into());
        }
        Ok(strs.push(s))
    }
}

#[cfg(test)]
mod tests {
    use pg_lexer::TokenValue;

    use super::*;
    use crate::errors::{ERRCODE_SYNTAX_ERROR, ERRCODE_WARNING};

    #[test]
    fn errors_and_notices_use_the_arena_source() {
        let mut cx = Cx::new(Ast::new("SELECT é, x FROM t"));
        let e = cx.error(ERRCODE_SYNTAX_ERROR, "m", None, None, Loc(11));
        assert_eq!(e.cursor(cx.ast.source()), 11);
        cx.notice(
            Severity::Notice,
            ERRCODE_WARNING,
            "first",
            None,
            None,
            Loc(0),
        )
        .unwrap();
        cx.notice(
            Severity::Warning,
            ERRCODE_WARNING,
            "second",
            Some("d"),
            None,
            Loc::UNKNOWN,
        )
        .unwrap();
        let got: Vec<_> = cx
            .notices
            .iter()
            .map(|n| (n.message.as_str(), n.position, n.detail.as_deref()))
            .collect();
        assert_eq!(got, [("first", Some(0), None), ("second", None, Some("d"))]);
        // A failing position appends nothing.
        assert!(
            cx.notice(Severity::Warning, ERRCODE_WARNING, "x", None, None, Loc(8))
                .is_err()
        );
        assert_eq!(cx.notices.len(), 2);
    }

    #[test]
    fn parser_yyerror_uses_the_last_fetched_token() {
        let mut cx = Cx::new(Ast::new("SELECT a.*.b FROM t"));
        cx.last_token = Some(Token {
            code: 0,
            start: 13,
            end: 17,
            value: TokenValue::None,
        });
        let e = cx.parser_yyerror("improper use of \"*\"");
        assert_eq!(e.message, "improper use of \"*\" at or near \"FROM\"");
        assert_eq!(e.cursor(cx.ast.source()), 14);
    }

    #[test]
    fn strings_go_to_the_arena() {
        let mut cx = Cx::new(Ast::new("SELECT 1"));
        let a = cx.const_str("pg_catalog");
        let b = cx.push_str("-1.5").unwrap();
        assert_eq!(cx.ast.strs().get(a), "pg_catalog");
        assert_eq!(cx.ast.strs().get(b), "-1.5");
        assert_eq!(cx.ast.source(), "SELECT 1");
    }
}
