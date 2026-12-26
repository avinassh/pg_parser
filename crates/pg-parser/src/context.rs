//! `Cx`: everything an action can touch.
//!
//! In C, actions reach their state through `yyscanner` (`pg_yyget_extra`):
//! the scanner, the `parsetree` result slot, and the error-position helpers.
//! Here it is one struct passed by `&mut`, because actions run strictly in
//! sequence; no `RefCell`, no globals.
//!
//! Besides the fields, `Cx` has the few services every action and runtime
//! helper needs: errors ([`Cx::error`], [`Cx::parser_yyerror`]), warnings
//! and notices ([`Cx::notice`]), strings that gram.y writes as C
//! literals or computes ([`Cx::const_str`], [`Cx::push_str`],
//! [`Cx::push_fmt`]; decision D33), and the list functions that can fail
//! ([`Cx::lappend`], [`Cx::lcons`], [`Cx::list_concat`],
//! [`Cx::list_copy_tail`], [`Cx::copy_object`]; decision D79). It also
//! keeps the arena within its budget of nodes and list cells (decision
//! D88).

use pg_ast::{ArenaRoom, Ast, ListId, ListPool, Loc, NodeId, StrId};
use pg_lexer::{Notice, PgError, PgResult, Severity, Sink, Site, SqlState, Token};

use crate::errors::{self, list_too_long, out_of_memory};
use crate::runtime::gram_private::{
    GroupClause, ImportQual, KeyAction, KeyActions, PrivTarget, SelectLimit,
};

/// How large a parse's arena may grow: the most nodes, and the most list
/// cells, it may hold once an action is done (decision D88).
///
/// Node ids and positions in the list pool are `u32`s ([`Ast::MAX_NODES`],
/// [`ListPool::MAX_CELLS`]), and input within `pg_lexer::MAX_INPUT_LEN`
/// can ask for more: `RETURNS TABLE (c t(a+a+…))` makes four nodes per
/// byte, because `TableFuncTypeName` copies the column's type (gram.y
/// L19315), and nested shared nodes in that type make far more. So the
/// reducer fails the parse with 53200 "out of memory" once fewer than
/// [`Budget::ROOM`] ids or cells are left after an action, and
/// [`Cx::copy_object`] checks before it copies. Outside a copy, one action
/// makes fewer than `ROOM`: a few nodes and lists, a list operation of at
/// most 2^27 cells, or at most three nodes and five cells for each element
/// of a list it walks (`makeRecursiveViewSelect`, gram.y L19673-L19719),
/// where a list holds at most 2^26 elements (`pg_ast::MAX_LIST_LEN`,
/// decision D79).
///
/// C has no such limit: it pallocs until memory runs out, so where it fails
/// depends on the machine's memory, as for the string heap's bound
/// (`pg_ast::StrHeapFull`, decision D33), and no oracle run reaches either
/// (UNVERIFIED).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Budget {
    /// The most nodes.
    pub(crate) nodes: usize,
    /// The most list cells, spare room and moved lists' cells included
    /// ([`ListPool::cell_count`]).
    pub(crate) cells: usize,
}

impl Budget {
    /// Ids and cells left free after every action: more than one action
    /// makes outside `copyObject`.
    pub(crate) const ROOM: usize = 1 << 29;

    /// Every parse's budget: all but [`Budget::ROOM`] of each.
    pub(crate) const PARSE: Budget = Budget {
        nodes: Ast::MAX_NODES - Budget::ROOM,
        cells: ListPool::MAX_CELLS - Budget::ROOM,
    };

    /// Whether `nodes` nodes and `cells` cells are within the budget.
    #[inline]
    fn fits(self, nodes: usize, cells: usize) -> bool {
        nodes <= self.nodes && cells <= self.cells
    }
}

/// The error for an arena past its [`Budget`]: 53200 "out of memory", as
/// for a full string heap ([`errors::out_of_memory`]).
#[cold]
#[inline(never)]
fn over_budget() -> Box<PgError> {
    Box::new(out_of_memory())
}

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
    /// Side vectors of the other private structs
    /// ([`crate::runtime::gram_private`]).
    pub priv_targets: Vec<PrivTarget>,
    pub import_quals: Vec<ImportQual>,
    pub group_clauses: Vec<GroupClause>,
    pub key_action_pairs: Vec<KeyActions>,
    /// Where [`Cx::push_fmt`] formats a computed string before it goes to
    /// the string heap; kept so that formatting does not allocate once
    /// warmed up.
    pub scratch: String,
    /// How large the arena may grow ([`Budget::PARSE`]; tests make it
    /// smaller).
    pub(crate) budget: Budget,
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
            priv_targets: Vec::new(),
            import_quals: Vec::new(),
            group_clauses: Vec::new(),
            key_action_pairs: Vec::new(),
            scratch: String::new(),
            budget: Budget::PARSE,
        }
    }

    /// Start a new parse of `source` in place, keeping every allocation:
    /// the same as `*self = Cx::new(Ast::new(source))`, but a context that
    /// is reused this way stops allocating once its buffers have grown
    /// (decision D19), and nothing of its several hundred bytes moves.
    pub fn reset(&mut self, source: &str) {
        // A new arena would grow each vector from a few entries. This room
        // holds 90% of the regression corpus's statements (per byte of
        // source at the 90th percentile: 0.28 nodes, 0.15 lists, 0.23 list
        // elements, 0.11 strings), for sources up to 4 KiB; longer ones
        // grow from there as before. A reused arena has it already.
        let n = source.len().min(4096);
        // The text holds the source's copy and then what the lexer and the
        // actions append: 43% of the corpus's statements append something,
        // and n / 4 + 16 bytes hold it for 99% of them (decision D85). The
        // room comes before `Ast::reset` copies the source, which would
        // otherwise allocate the copy's length exactly.
        let text = self.ast.strs_mut().buf_mut();
        let room = source.len() + n / 4 + 16;
        if text.capacity() == 0 {
            *text = Vec::with_capacity(room);
        } else {
            text.clear();
            text.reserve(room);
        }
        self.ast.reset(source);
        self.ast.reserve(ArenaRoom {
            nodes: n * 3 / 10 + 4,
            lists: n / 6 + 2,
            list_items: n / 4 + 4,
            strings: n / 8 + 2,
        });
        self.parsetree = ListId::NIL;
        self.notices.clear();
        self.last_token = None;
        self.select_limits.clear();
        self.key_actions.clear();
        self.priv_targets.clear();
        self.import_quals.clear();
        self.group_clauses.clear();
        self.key_action_pairs.clear();
        self.scratch.clear();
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
        site: Site,
        sqlstate: SqlState,
        message: impl Into<String>,
        detail: Option<&str>,
        hint: Option<&str>,
        location: Loc,
    ) -> PgError {
        errors::action_error(
            site,
            self.ast.source_bytes(),
            sqlstate,
            message,
            detail,
            hint,
            location,
        )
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
    #[allow(clippy::too_many_arguments)]
    pub fn notice(
        &mut self,
        site: Site,
        severity: Severity,
        sqlstate: SqlState,
        message: impl Into<String>,
        detail: Option<&str>,
        hint: Option<&str>,
        location: Loc,
    ) -> PgResult<()> {
        let notice = errors::action_notice(
            site,
            self.ast.source_bytes(),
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
    pub fn parser_yyerror(&self, site: Site, message: &str) -> PgError {
        errors::parser_yyerror(
            site,
            self.ast.source_bytes(),
            message,
            self.last_token.as_ref(),
        )
    }

    /// What C's `%s` prints for a `char *` in a message: the string, or
    /// `(null)` for NULL, as PostgreSQL's own `snprintf` substitutes it
    /// (snprintf.c L686-L691).
    pub fn percent_s(&self, s: Option<StrId>) -> &str {
        s.map_or("(null)", |s| self.ast.strs().get(s))
    }

    /// A C string literal that an action or helper stores in the tree:
    /// `n->name = "client_encoding"`, `makeString("pg_catalog")`,
    /// `pstrdup($1)` of a keyword's text. Interned: stored once per parse
    /// and shared by every use, as C shares a literal by pointer, so it
    /// cannot fail (`StrHeap::intern`, decision D33). `pstrdup` of a string
    /// the tree already holds needs no call at all: it is the same `StrId`.
    pub fn const_str(&mut self, s: &'static str) -> StrId {
        self.ast.strs_mut().intern(s)
    }

    /// A string an action or helper computes (`psprintf`): appended to the
    /// arena's string heap. Fails with [`crate::errors::out_of_memory`]
    /// where the heap's `u32` bound would be passed (`StrHeapFull`, decision
    /// D33), which only pathological input reaches.
    pub fn push_str(&mut self, s: &str) -> PgResult<StrId> {
        self.ast
            .strs_mut()
            .push(s)
            .map_err(|_| out_of_memory().into())
    }

    /// `psprintf(fmt, ...)`: format into [`Cx::scratch`], then
    /// [`Cx::push_str`] the result. The arguments must not borrow the
    /// context, so copy a string the heap holds into owned or `'static`
    /// text first, or build the text in `scratch` directly (as
    /// [`crate::runtime::do_negate_float`] does).
    ///
    /// ```ignore
    /// // $$ = psprintf("$%d", $1);
    /// let s = cx.push_fmt(format_args!("${}", rhs.int(1)))?;
    /// ```
    pub fn push_fmt(&mut self, args: std::fmt::Arguments<'_>) -> PgResult<StrId> {
        use std::fmt::Write;

        let mut scratch = std::mem::take(&mut self.scratch);
        scratch.clear();
        // Writing to a String cannot fail.
        let _ = scratch.write_fmt(args);
        let id = self.push_str(&scratch);
        self.scratch = scratch;
        id
    }

    /// `lappend(list, x)` (list.c L339-L351): [`pg_ast::ListPool::lappend`],
    /// with list.c's error where the list already has 2^26 cells
    /// ([`crate::errors::list_too_long`], decision D79).
    pub fn lappend(&mut self, list: ListId, item: Option<NodeId>) -> PgResult<ListId> {
        self.ast
            .lists_mut()
            .lappend(list, item)
            .map_err(list_too_long)
    }

    /// `lcons(x, list)` (list.c L495-L507): [`pg_ast::ListPool::lcons`],
    /// failing as [`Cx::lappend`] does.
    pub fn lcons(&mut self, item: Option<NodeId>, list: ListId) -> PgResult<ListId> {
        self.ast
            .lists_mut()
            .lcons(item, list)
            .map_err(list_too_long)
    }

    /// `list_concat(list1, list2)` (list.c L561-L583):
    /// [`pg_ast::ListPool::list_concat`], with list.c's error where the
    /// result would pass 2^26 cells, or a copy onto NIL 2^26 - 3.
    pub fn list_concat(&mut self, list1: ListId, list2: ListId) -> PgResult<ListId> {
        self.ast
            .lists_mut()
            .list_concat(list1, list2)
            .map_err(list_too_long)
    }

    /// `list_copy_tail(list, nskip)` (list.c L1613-L1630):
    /// [`pg_ast::ListPool::list_copy_tail`], with list.c's error where the
    /// copy would pass 2^26 - 3 cells.
    pub fn list_copy_tail(&mut self, list: ListId, nskip: i32) -> PgResult<ListId> {
        self.ast
            .lists_mut()
            .list_copy_tail(list, nskip)
            .map_err(list_too_long)
    }

    /// `copyObject(node)`: [`pg_ast::Ast::copy_subtree`], with list.c's
    /// error where a list in it is too long to copy (`list_copy_deep`
    /// stops at 2^26 - 3 cells). A copy can be as large as the tree so far,
    /// more than the room the reducer keeps, so it fails with 53200 "out of
    /// memory" if it would pass the parse's budget of nodes and list cells,
    /// before anything is copied (decision D88).
    pub fn copy_object(&mut self, node: NodeId) -> PgResult<NodeId> {
        let size = self.ast.copy_size(node);
        let nodes = self.ast.len().saturating_add(size.nodes);
        let cells = self
            .ast
            .lists()
            .cell_count()
            .saturating_add(size.list_items);
        if !self.budget.fits(nodes, cells) {
            return Err(over_budget());
        }
        self.ast.copy_subtree(node).map_err(list_too_long)
    }

    /// The reducer's check after every action: 53200 "out of memory" when
    /// the arena is past its [`Budget`], which leaves the next action
    /// [`Budget::ROOM`] ids and cells (decision D88).
    #[inline]
    pub(crate) fn check_budget(&self) -> PgResult<()> {
        if self
            .budget
            .fits(self.ast.len(), self.ast.lists().cell_count())
        {
            Ok(())
        } else {
            Err(over_budget())
        }
    }

    /// [`Cx::push_str`] of text built in [`Cx::scratch`] by `build`, which
    /// gets the context's strings to read: `psprintf("%s.%s", $1, $3)` is
    ///
    /// ```ignore
    /// let s = cx.push_built(|strs, out| {
    ///     out.push_str(strs.get(a));
    ///     out.push('.');
    ///     out.push_str(strs.get(b));
    /// })?;
    /// ```
    ///
    /// so the operands are copied once, into the scratch buffer, and the
    /// result once, into the heap.
    pub fn push_built(
        &mut self,
        build: impl FnOnce(&pg_ast::StrHeap, &mut String),
    ) -> PgResult<StrId> {
        let mut scratch = std::mem::take(&mut self.scratch);
        scratch.clear();
        build(self.ast.strs(), &mut scratch);
        let id = self.push_str(&scratch);
        self.scratch = scratch;
        id
    }

    /// `psprintf("%s...", prefix, ...)`: [`Cx::push_built`] of a string
    /// that starts with `prefix` (`(null)` for NULL, as [`Cx::percent_s`]
    /// prints it) and goes on with what `build` writes. When the heap can
    /// make it on `prefix`'s own bytes ([`pg_ast::StrHeap::extend`]), only
    /// the rest is written. `var_name` formats the whole name again at
    /// each dot (gram.y L1809), and a name of `k` parts then costs its
    /// length rather than about `k / 2` copies of it (decision D96).
    pub fn push_after(
        &mut self,
        prefix: Option<StrId>,
        build: impl FnOnce(&pg_ast::StrHeap, &mut String),
    ) -> PgResult<StrId> {
        let mut scratch = std::mem::take(&mut self.scratch);
        scratch.clear();
        build(self.ast.strs(), &mut scratch);
        let shared = prefix.and_then(|p| self.ast.strs_mut().extend(p, &scratch));
        let id = shared.unwrap_or_else(|| {
            scratch.insert_str(0, self.percent_s(prefix));
            self.ast.strs_mut().push(&scratch)
        });
        self.scratch = scratch;
        id.map_err(|_| out_of_memory().into())
    }
}

#[cfg(test)]
mod tests {
    use pg_lexer::TokenValue;

    use super::*;
    use crate::actions::support::percent_s;
    use crate::errors::{ERRCODE_OUT_OF_MEMORY, ERRCODE_SYNTAX_ERROR, ERRCODE_WARNING};
    use pg_ast::{ColumnRef, PgString};
    use pg_lexer::site::gram_y;

    #[test]
    fn copy_object_checks_the_budget_before_it_copies() {
        let mut cx = Cx::new(Ast::new(""));
        let a = cx.const_str("a");
        let a = cx.ast.alloc(PgString { sval: a }).node();
        let fields = cx.ast.lists_mut().list_make(&[Some(a), None]);
        let col = cx
            .ast
            .alloc(ColumnRef {
                fields,
                location: Loc(0),
            })
            .node();
        // The copy takes two nodes and two cells.
        let before = (cx.ast.len(), cx.ast.lists().cell_count());
        let (nodes, cells) = (before.0 + 2, before.1 + 2);
        for budget in [
            Budget {
                nodes: nodes - 1,
                cells,
            },
            Budget {
                nodes,
                cells: cells - 1,
            },
        ] {
            cx.budget = budget;
            let e = cx.copy_object(col).unwrap_err();
            assert_eq!(e.sqlstate, ERRCODE_OUT_OF_MEMORY);
            assert_eq!(e.message, "out of memory");
            assert_eq!(e.position, None);
            let now = (cx.ast.len(), cx.ast.lists().cell_count());
            assert_eq!(now, before, "nothing is copied");
        }
        cx.budget = Budget { nodes, cells };
        assert_ne!(cx.copy_object(col).unwrap(), col);
        assert_eq!((cx.ast.len(), cx.ast.lists().cell_count()), (nodes, cells));
        // A full budget is not a passed one.
        assert!(cx.check_budget().is_ok());
        cx.budget.cells -= 1;
        assert!(cx.check_budget().is_err());
    }

    #[test]
    fn errors_and_notices_use_the_arena_source() {
        let mut cx = Cx::new(Ast::new("SELECT é, x FROM t"));
        let e = cx.error(
            gram_y::L19041,
            ERRCODE_SYNTAX_ERROR,
            "m",
            None,
            None,
            Loc(11),
        );
        assert_eq!(e.cursor(cx.ast.source()), 11);
        assert_eq!(e.site, gram_y::L19041);
        cx.notice(
            gram_y::L3755,
            Severity::Notice,
            ERRCODE_WARNING,
            "first",
            None,
            None,
            Loc(0),
        )
        .unwrap();
        cx.notice(
            gram_y::L3762,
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
            .map(|n| (n.message.as_str(), n.position, n.detail.as_deref(), n.site))
            .collect();
        assert_eq!(
            got,
            [
                ("first", Some(0), None, gram_y::L3755),
                ("second", None, Some("d"), gram_y::L3762)
            ]
        );
        // A failing position appends nothing.
        assert!(
            cx.notice(
                gram_y::L3755,
                Severity::Warning,
                ERRCODE_WARNING,
                "x",
                None,
                None,
                Loc(8)
            )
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
        let e = cx.parser_yyerror(gram_y::L18942, "improper use of \"*\"");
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
        // A literal is stored once and shared, as C shares it by pointer.
        assert_eq!(cx.const_str("pg_catalog"), a);
    }

    /// gram.y L17611 `psprintf("$%d", $1)` and L1809 `psprintf("%s.%s",
    /// $1, $3)`.
    #[test]
    fn computed_strings_format_through_the_scratch_buffer() {
        let mut cx = Cx::new(Ast::new("SET a.b = 1"));
        let p = cx.push_fmt(format_args!("${}", 12)).unwrap();
        assert_eq!(cx.ast.strs().get(p), "$12");
        let a = cx.push_str("a").unwrap();
        let b = cx.push_str("b").unwrap();
        let ab = cx
            .push_built(|strs, out| {
                out.push_str(strs.get(a));
                out.push('.');
                out.push_str(strs.get(b));
            })
            .unwrap();
        assert_eq!(cx.ast.strs().get(ab), "a.b");
        assert_eq!(cx.ast.strs().get(p), "$12");
        assert!(cx.scratch.capacity() >= 3);
    }

    #[test]
    fn a_dotted_name_is_written_once() {
        let mut cx = Cx::new(Ast::new("SET a.b.c = 1"));
        let [a, b, c] = [4, 6, 8].map(|at| cx.ast.strs_mut().span(at, 1));
        let dot = |cx: &mut Cx, name, part| {
            cx.push_after(name, |strs, out| {
                out.push('.');
                out.push_str(percent_s(strs, Some(part)));
            })
            .unwrap()
        };
        // The first is a copy of "a", from the source; the next shares it.
        let ab = dot(&mut cx, Some(a), b);
        let abc = dot(&mut cx, Some(ab), c);
        let strs = cx.ast.strs();
        assert_eq!((strs.get(ab), strs.get(abc)), ("a.b", "a.b.c"));
        assert_eq!(strs.bytes(ab).as_ptr(), strs.bytes(abc).as_ptr());
        // "a.b" is not last any more: a copy, as `psprintf` makes.
        let abb = dot(&mut cx, Some(ab), b);
        let strs = cx.ast.strs();
        assert_eq!(strs.get(abb), "a.b.b");
        assert_ne!(strs.bytes(ab).as_ptr(), strs.bytes(abb).as_ptr());
        // `%s` of NULL.
        let null = dot(&mut cx, None, a);
        assert_eq!(cx.ast.strs().get(null), "(null).a");
    }
}
