//! # pg-parser
//!
//! PostgreSQL's `raw_parser` in safe Rust: GNU Bison's LALR(1) tables for the
//! unmodified `gram.y` ([`pg_grammar_tables`]), driven by a port of Bison's
//! `yyparse` loop ([`driver`]), fed by an exact port of the scanner and
//! lookahead filter ([`pg_lexer`]), building the flat AST of [`pg_ast`] with
//! ported `gram.y` actions ([`actions`]).
//!
//! ```
//! use pg_parser::{ParseOptions, parse};
//!
//! let out = parse("SELECT 1; SELECT 2", &ParseOptions::default()).map_err(|f| f.error)?;
//! // Two RawStmt nodes, at bytes 0 and 10; the last runs to the end (0).
//! assert_eq!(out.statements().len(), 2);
//! assert_eq!(out.stmt_spans(), [(0, 8), (10, 0)]);
//! let last = out.statements().next_back().and_then(|s| s.text());
//! assert_eq!(last, Some("SELECT 2"));
//! # Ok::<(), pg_parser::PgError>(())
//! ```
//!
//! ## Exactness contract
//!
//! For every input, [`parse`] must agree with vanilla PostgreSQL at the pin of
//! the build's major in `/pins.tsv` (feature `pg18`, the default, or `pg19`;
//! decision D68) on the four levels of `docs/design.md` ("The oracle"):
//!
//! | Level | On | Compared |
//! |---|---|---|
//! | L0 | every input | accept / reject |
//! | L1 | reject | SQLSTATE, message, cursor, then detail and hint |
//! | L2 | accept | `nodeToStringWithLocations` text, byte-equal (via `pg-node-text`) |
//! | L3 | accept | `stmt_location` / `stmt_len` of every RawStmt |
//!
//! plus NOTICEs and WARNINGs in order. `pg-difftest` enforces this against
//! `pg-oracle`; `tests/` holds the cases verified so far.
//!
//! ## Milestones (see `AGENT.md` for the task list)
//!
//! * **M1** recognizer: [`driver`] + generated tables accept/reject exactly
//!   like PostgreSQL, using tokens replayed from the C lexer
//!   ([`Parser::recognize`]). Done: the driver agrees with Bison's own C
//!   parser, and `pg-difftest recognizer-check` with PostgreSQL's
//!   recognizer on the corpus.
//! * **M2** the Rust lexer replaces the replayed tokens (done).
//! * **M3** actions and the tree, class by class (L2/L3) (done).
//! * **M4** errors and notices (L1): `pg-difftest check` fails on an L1
//!   difference and finds none, and `pg-difftest coverage` hits every
//!   error site of gram.y, scan.l and parser.c that SQL can reach. Two
//!   allocation limits that only inputs of more than 100 MB reach fail as
//!   PostgreSQL's do: 2^26 cells per list, and texts too long for elog.c
//!   to build (decisions D79 and D80); `tests/limits.rs` checks both
//!   against the oracle, by hand, and the input's length too (decision
//!   D25) (done).
//! * **M5** performance: no slower than `raw_parser` (done).
//! * **M6** turso integration: the view and what turso reads besides the
//!   tree are done, and turso's port is written behind its `pg_parser`
//!   feature (decisions D76-D78). The license is MIT (D86). Left:
//!   turso's review of the port.
//! * **M7** PostgreSQL 19 behind the `pg19` feature, and `cargo xtask
//!   bump-pin` (done; decisions D68-D75).
//!
//! ## Status
//!
//! | Part | Milestone | State |
//! |---|---|---|
//! | Value-stack slot ([`slot`]) | M1, M3 | done, unit-tested; debug builds check the `%union` member of every slot an action reads (D7) |
//! | LR driver ([`driver`]), [`Parser::recognize`], [`RawParseMode::mode_token`] | M1 | done; `tests/driver.rs`, and `tests/driver_vs_yacc.rs` against Bison's C parser |
//! | Errors ([`errors`]): `syntax_error`, `memory_exhausted` | M1 | done |
//! | Errors ([`errors`]): `action_error`, `action_notice`, `parser_yyerror`, `out_of_memory` | M3, M4 | done, unit-tested; every error and notice names the call of PostgreSQL's C that raises it ([`pg_lexer::site`]), and `tests/action_hashes.rs` checks that every gram.y site is named where it is ported |
//! | Runtime helpers ([`runtime`]: makefuncs, gram.y's epilogue, `exprLocation`, backend helpers) and the services of [`context::Cx`] | M3 | done; unit tests on hand-built trees, and `tests/runtime_oracle.rs` (feature `oracle`) checks every error reachable from SQL against PostgreSQL. `runtime::gram_private`'s slot packing is the actions' |
//! | Actions ([`actions`]), [`Parser::parse`] and [`parse`] | M3 | done: `cargo xtask gen-actions` translates 2,273 of the 2,279 actions, and `actions/hand/` ports 6 (`tests/action_hashes.rs` ties each to its C). `tests/parse_oracle.rs` (feature `oracle`) finds no difference from PostgreSQL at L0-L3 or in the notices on 52,050 inputs: the golden inputs, the regression scripts and chosen statements. `pg-difftest check` finds none either, class by class, on the regression corpus and the statements derived from the automaton |
//! | Coverage counters ([`coverage`]) | M3, M4 | done: reductions per rule, each keyword reduced to its category with the rule that then uses the category ([`coverage::keyword_pairs`]), and the contexts of each reduction, the items of the states it pops, its goto edge and the rule that built each nonterminal of its right-hand side (D90); `pg-difftest coverage` fails when a rule, an error site, a keyword pair or a context it covered before is not (the sites need no counter: each error and notice names its own) |
//! | Allocation limits: the list functions fail past 2^26 cells ([`errors::list_too_long`]; actions call them through [`context::Cx`], `cx.lappend(..)?`), and a text of an action too long for elog.c to build gives elog.c's error ([`errors::action_error`]) (decisions D79 and D80); a parse stops with 53200 "out of memory" while 2^29 node ids and list cells are still free, after each action and before a copy, so that neither runs out (`Cx::check_budget`, `Cx::copy_object`; decision D88) | M4 | done, unit-tested; `tests/limits.rs` holds each limit's statements on both sides with the oracle's outcomes, run by hand (134 MB to 1 GiB each) |
//! | [`ParseOutput::stmt_spans`], [`ParseOutput::max_depth`] | M3 | done, unit-tested on hand-built trees |
//! | [`ParseOutput::statements`] ([`Statements`]) and each statement's text (`View<RawStmt>::text` in [`pg_ast::view`]): the statements as views, for turso | M6 | done; unit-tested, and `tests/turso_scan.rs` and `tests/turso_compat.rs` read turso's statement lists through it |
//! | Speed against `raw_parser` | M5 | done: in one process, over the regression corpus, a reused [`Parser`] takes 0.85-0.93 of `raw_parser`'s time and [`parse`] (a new parser per statement) about 1.01-1.05 (`pg-difftest bench` on a shared machine; 1.07-1.21 before decision D85), and about 3% and 2% more since decision D88's checks; a [`Parser`] keeps its stacks and its [`context::Cx`] from one statement to the next, and a new one starts with the first 64 entries of its stacks inside it and room for its text: about 7 allocations per statement, 3 fewer than before |
//!
//! ## Invariants
//!
//! * No recursion anywhere: the parser stack is an array of 64 entries,
//!   then a heap `Vec` capped at [`driver::YYMAXDEPTH`], and every tree
//!   walk is iterative.
//! * Inputs longer than [`pg_lexer::MAX_INPUT_LEN`] fail before lexing, as in
//!   PostgreSQL (decision D25).
//! * Per-token and per-reduction code returns [`PgResult`], whose error is
//!   boxed; the public entry points return a plain [`PgError`] (decision
//!   D26).
//! * No `unsafe` (workspace lint `unsafe_code = "forbid"`).
//! * No panic on any input: clippy's lints for panics are denied outside
//!   tests, and `cargo xtask panics` lists every call in the compiled
//!   code that can panic, each with the reason no input reaches it
//!   (decision D88).
//! * Generated code (`pg-grammar-tables/generated`, `actions/generated`) is
//!   never edited by hand.

// Rule 6: no panic on any input. Outside tests the constructs that can
// panic are refused, and each one that stays says why it cannot (decision
// D88); `cargo xtask panics` checks the compiled code as well.
#![cfg_attr(
    not(test),
    deny(
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_used
    )
)]

pub mod actions;
pub mod context;
pub mod coverage;
pub mod driver;
pub mod errors;
pub mod runtime;
pub mod slot;

use std::fmt;
use std::iter::FusedIterator;

use pg_ast::view::NodeRef;
use pg_ast::{Ast, ListId, ListRef, NodeId, RawStmt, View};
use pg_grammar_tables::TokenCode;

use crate::context::Cx;

pub use pg_lexer::{
    BackslashQuote, LexConfig, Notice, PgError, PgResult, Severity, SqlState, TokenSource,
};

// Every input `parse` accepts fits the string heap's `u32` offsets, with the
// room the lexer and the interned constants need kept free
// (`pg_ast::StrHeap`, "Bound").
const _: () = assert!(pg_lexer::MAX_INPUT_LEN <= pg_ast::StrHeap::MAX_SOURCE_LEN);

/// `RawParseMode` (parser.h): what kind of text is being parsed.
///
/// Every mode but `Default` makes the filter inject a mode token before the
/// first real token, which selects a different `parse_toplevel` alternative.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RawParseMode {
    /// A semicolon-separated list of SQL statements.
    #[default]
    Default,
    /// A type name (`MODE_TYPE_NAME`), as used by `typeStringToTypeName`.
    TypeName,
    /// A PL/pgSQL expression (`MODE_PLPGSQL_EXPR`).
    PlpgsqlExpr,
    /// PL/pgSQL assignment targets (`MODE_PLPGSQL_ASSIGN1..3`).
    PlpgsqlAssign1,
    PlpgsqlAssign2,
    PlpgsqlAssign3,
}

impl RawParseMode {
    /// The token `raw_parser` injects (parser.c L53-L68), or `None` for
    /// [`RawParseMode::Default`].
    pub fn mode_token(self) -> Option<TokenCode> {
        use pg_grammar_tables::active::tok;
        match self {
            RawParseMode::Default => None,
            RawParseMode::TypeName => Some(tok::MODE_TYPE_NAME),
            RawParseMode::PlpgsqlExpr => Some(tok::MODE_PLPGSQL_EXPR),
            RawParseMode::PlpgsqlAssign1 => Some(tok::MODE_PLPGSQL_ASSIGN1),
            RawParseMode::PlpgsqlAssign2 => Some(tok::MODE_PLPGSQL_ASSIGN2),
            RawParseMode::PlpgsqlAssign3 => Some(tok::MODE_PLPGSQL_ASSIGN3),
        }
    }
}

/// Options for one parse.
#[derive(Clone, Copy, Debug, Default)]
pub struct ParseOptions {
    pub mode: RawParseMode,
    /// The scanner GUCs (`standard_conforming_strings`, ...).
    pub lex: LexConfig,
}

/// A successful parse. It owns everything, including a copy of the source
/// text (decision D19), so it can outlive the input string.
pub struct ParseOutput {
    /// All nodes, lists and strings of the parse, and the source text.
    pub ast: Ast,
    /// The result list (C's `List *` returned by `raw_parser`): `RawStmt`
    /// nodes in `Default` mode, one `RawStmt` in the PL/pgSQL modes and one
    /// `TypeName` in `TypeName` mode (gram.y L914-L952); read the
    /// `RawStmt`s with [`ParseOutput::statements`]. `NIL` for empty input
    /// (`""` and `";"` both give `[]`). No element is NULL: `stmtmulti`
    /// adds a `RawStmt` only for a statement that is there (gram.y
    /// L961-L979).
    pub stmts: ListId,
    /// NOTICEs and WARNINGs, in the order PostgreSQL emits them.
    pub notices: Vec<Notice>,
}

impl ParseOutput {
    /// The statements, in order: the `RawStmt`s of [`ParseOutput::stmts`],
    /// through the view, as pg_query.rs's `ParseResult::protobuf.stmts`
    /// gives them to turso (decision D61).
    ///
    /// In [`RawParseMode::Default`] and the PL/pgSQL modes every element of
    /// `raw_parser`'s list is a `RawStmt`, and none is NULL: `stmtmulti`
    /// adds one only for a statement that is there, and drops empty ones
    /// (gram.y L914-L952, L961-L979). So `statements().len()` is the
    /// number of statements, `next()` the first, `nth(i)` the `i`-th, and
    /// [`View::text`](pg_ast::View) each one's text, without parsing it
    /// again (decision D20):
    ///
    /// ```
    /// use pg_parser::{ParseOptions, parse};
    ///
    /// let out = parse("SELECT 1; /* c */ SELECT 2 ;", &ParseOptions::default())
    ///     .map_err(|f| f.error)?;
    /// let texts: Vec<_> = out.statements().filter_map(|s| s.text()).collect();
    /// assert_eq!(texts, ["SELECT 1", "SELECT 2 "]);
    /// assert_eq!(out.statements().len(), 2);
    /// # Ok::<(), pg_parser::PgError>(())
    /// ```
    ///
    /// [`RawParseMode::TypeName`] gives a `TypeName`, not a `RawStmt`, so
    /// there it yields nothing; read [`ParseOutput::stmts`] instead. An
    /// element that is not a `RawStmt` (a hand-built output) is skipped,
    /// and the length counts only the others.
    pub fn statements(&self) -> Statements<'_> {
        Statements::new(&self.ast, self.stmts)
    }

    /// `(stmt_location, stmt_len)` of every `RawStmt` in [`ParseOutput::stmts`]
    /// (level L3). `stmt_len == 0` means "to the end of the string", as in
    /// PostgreSQL. turso can split multi-statement input with these spans
    /// from this one parse, instead of parsing every piece again (decision
    /// D20). The location is -1 only for an empty PL/pgSQL expression
    /// ([`RawParseMode::PlpgsqlExpr`]), whose `makeRawStmt` gets the
    /// location of an empty rule (gram.y L924-L928).
    pub fn stmt_spans(&self) -> Vec<(i32, i32)> {
        self.statements()
            .map(|s| (s.stmt_location(), s.stmt_len()))
            .collect()
    }

    /// The depth of the deepest tree in [`ParseOutput::stmts`], counting
    /// nodes and non-NIL lists on the way down ([`pg_ast::walk::depth`]),
    /// computed without recursion; 0 when there is no statement. The time
    /// grows with the number of nodes, however many paths lead to a node that
    /// gram.y shares (`SET (a, b) = (…)`, see [`pg_ast::walk`]).
    ///
    /// Tree depth grows with the input length (decision D21), and
    /// PostgreSQL's raw parser does not limit it. A caller whose own passes
    /// recurse, as turso's translator does today, checks this first and
    /// rejects deep trees itself, for example with 54001 "stack depth limit
    /// exceeded". That check is outside the exactness contract.
    pub fn max_depth(&self) -> usize {
        self.ast
            .lists()
            .items(self.stmts)
            .iter()
            .flatten()
            .map(|&id| pg_ast::walk::depth(&self.ast, id))
            .max()
            .unwrap_or(0)
    }
}

/// A failed parse: the error, plus any notices emitted before it (PostgreSQL
/// sends those to the client before the ERROR).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseFailure {
    pub error: PgError,
    pub notices: Vec<Notice>,
}

/// A reusable parser. It keeps its stacks and its action context between
/// statements, and the arena of every output handed back with
/// [`Parser::recycle`], so a batch of small statements stops allocating
/// once the buffers have grown (decision D19). The median statement is
/// under 100 bytes, so fixed cost per parse matters: the prototype measured
/// arena reuse at about a quarter of parse time.
pub struct Parser {
    stacks: driver::Stacks,
    /// The context of the parse in progress, reset in place by the next
    /// parse: its arena, gram.y's private structs, the notices. A
    /// successful parse hands the arena to its output, and
    /// [`Parser::recycle`] puts it back.
    cx: Cx,
}

impl Default for Parser {
    fn default() -> Self {
        Parser {
            stacks: driver::Stacks::default(),
            cx: Cx::new(Ast::new("")),
        }
    }
}

impl Parser {
    /// A parser with empty stacks and no buffers yet.
    pub fn new() -> Self {
        Parser::default()
    }

    /// `raw_parser(str, mode)` (parser.c L42-L69): lex, parse and run
    /// gram.y's actions, returning the statement list.
    ///
    /// The text ends at the first NUL, as the C string `raw_parser` gets
    /// does (decision D6), and text longer than
    /// [`pg_lexer::MAX_INPUT_LEN`] fails before anything is copied
    /// (decision D25). The tree's arena reuses the buffers of the last
    /// output handed to [`Parser::recycle`], and on failure keeps its own
    /// for the next parse.
    pub fn parse(&mut self, sql: &str, opts: &ParseOptions) -> Result<ParseOutput, ParseFailure> {
        match run(&mut self.stacks, &mut self.cx, sql, opts) {
            Ok(()) => Ok(ParseOutput {
                // An empty arena takes its place until `recycle` brings one
                // back.
                ast: std::mem::replace(&mut self.cx.ast, Ast::new("")),
                stmts: self.cx.parsetree,
                notices: std::mem::take(&mut self.cx.notices),
            }),
            Err(error) => Err(ParseFailure {
                error,
                notices: std::mem::take(&mut self.cx.notices),
            }),
        }
    }

    /// Give an output's allocations back for the next [`Parser::parse`]:
    /// its arena, and its notice list.
    pub fn recycle(&mut self, out: ParseOutput) {
        self.cx.ast = out.ast;
        self.cx.notices = out.notices;
    }

    /// Recognizer mode (milestone M1): run the automaton over `tokens` with
    /// no actions, and report only accept or the first error.
    ///
    /// `tokens` is any [`TokenSource`]: the real [`pg_lexer::Filter`], or the
    /// replay of C-lexer tokens `pg-difftest recognizer-check` gets from
    /// `pg-oracle`, which isolates driver bugs from lexer bugs.
    ///
    /// Caveat: without actions, errors raised *by actions* (e.g. "multiple
    /// ORDER BY clauses not allowed") cannot occur, so compare recognizer
    /// verdicts with the oracle's yacc-noact build (`pg-oracle`, recognizer
    /// mode), not with real PostgreSQL.
    pub fn recognize(&mut self, tokens: &mut dyn TokenSource) -> Result<(), PgError> {
        driver::parse::<pg_grammar_tables::Active, _, _>(
            &mut self.stacks,
            tokens,
            &mut driver::Recognizer::default(),
        )
        .map_err(|e| *e)
    }
}

/// The statements of a [`ParseOutput`], in order: what
/// [`ParseOutput::statements`] returns.
///
/// It knows its length: it counts the `RawStmt`s of the list when it is
/// made, a pass over a slice of ids, and one less after each statement it
/// gives.
#[derive(Clone)]
pub struct Statements<'a> {
    ast: &'a Ast,
    ids: std::slice::Iter<'a, Option<NodeId>>,
    /// How many of `ids` are `RawStmt`s.
    len: usize,
}

impl<'a> Statements<'a> {
    fn new(ast: &'a Ast, stmts: ListId) -> Self {
        let ids = ListRef::new(ast, stmts).ids();
        let len = ids
            .iter()
            .filter(|&&id| raw_stmt(ast, id).is_some())
            .count();
        Statements {
            ast,
            ids: ids.iter(),
            len,
        }
    }
}

/// The element `id` as a `RawStmt`, if it is one.
fn raw_stmt(ast: &Ast, id: Option<NodeId>) -> Option<View<'_, RawStmt>> {
    match ast.view(id?)? {
        NodeRef::RawStmt(raw) => Some(raw),
        _ => None,
    }
}

impl fmt::Debug for Statements<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.ids.as_slice()).finish()
    }
}

impl<'a> Iterator for Statements<'a> {
    type Item = View<'a, RawStmt>;

    fn next(&mut self) -> Option<Self::Item> {
        let ast = self.ast;
        let raw = self.ids.by_ref().find_map(|&id| raw_stmt(ast, id))?;
        self.len = self.len.saturating_sub(1);
        Some(raw)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }
}

impl DoubleEndedIterator for Statements<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        let ast = self.ast;
        let raw = self.ids.by_ref().rev().find_map(|&id| raw_stmt(ast, id))?;
        self.len = self.len.saturating_sub(1);
        Some(raw)
    }
}

impl ExactSizeIterator for Statements<'_> {}
impl FusedIterator for Statements<'_> {}

/// Everything of [`Parser::parse`] but building its result: the tree, or
/// the notices before the error, are in `cx`. Inlined into both callers,
/// so that each keeps the code `Parser::parse` had alone.
#[inline(always)]
fn run(
    stacks: &mut driver::Stacks,
    cx: &mut Cx,
    sql: &str,
    opts: &ParseOptions,
) -> Result<(), PgError> {
    // The lexer cuts the text at its first NUL (decision D6), and the cut
    // text is what the arena copies: one search for the NUL, not two.
    let lexer = pg_lexer::Lexer::new(sql, opts.lex);
    let sql = lexer.source();
    if sql.len() > pg_lexer::MAX_INPUT_LEN {
        // Nothing is copied (decision D25), and no notice comes before
        // the error; the list may hold a recycled output's.
        cx.notices.clear();
        return Err(pg_lexer::diag::input_too_long(sql.len()));
    }
    // Everything of the last parse is cleared, in place; `Cx::reset`
    // leaves `parsetree = NIL`, which is all of `parser_init` (gram.y
    // L19724-L19728).
    cx.reset(sql);
    let mut tokens = match opts.mode.mode_token() {
        Some(code) => pg_lexer::Filter::with_mode_token(lexer, code),
        None => pg_lexer::Filter::new(lexer),
    };
    driver::parse::<pg_grammar_tables::Active, _, _>(
        stacks,
        &mut tokens,
        &mut actions::ActionReducer { cx: &mut *cx },
    )
    .map_err(|e| *e)?;
    // The lexer checks every string it makes (pg-lexer, crate docs,
    // "Encoding"), so a failure here is a bug, not bad input.
    cx.ast.seal().map_err(|_| {
        pg_lexer::diag::error_at(
            pg_lexer::Site::PORT,
            errors::ERRCODE_INTERNAL_ERROR,
            "the parse produced text that is not UTF-8",
            None,
        )
    })
}

/// Parse with a fresh [`Parser`]. In loops, reuse one `Parser` and hand each
/// output back with [`Parser::recycle`].
pub fn parse(sql: &str, opts: &ParseOptions) -> Result<ParseOutput, ParseFailure> {
    // `Parser::new().parse(sql, opts)`, but the stacks and the context are
    // locals, and the arena moves out whole, with no empty one built to
    // take its place (decision D85).
    let mut stacks = driver::Stacks::default();
    let mut cx = Cx::new(Ast::new(""));
    match run(&mut stacks, &mut cx, sql, opts) {
        Ok(()) => Ok(ParseOutput {
            ast: cx.ast,
            stmts: cx.parsetree,
            notices: cx.notices,
        }),
        Err(error) => Err(ParseFailure {
            error,
            notices: cx.notices,
        }),
    }
}

/// Runs `f` with a 256 KiB native stack (decision D21), on a thread of that
/// size, joined, so that a panic in `f` fails the test. Where there are no
/// threads (wasm32-wasip1), `f` runs on the test's own thread, whose stack
/// `.cargo/config.toml` sets to the same 256 KiB at link time: the same bound.
#[cfg(test)]
#[cfg(not(target_family = "wasm"))]
pub(crate) fn on_small_stack<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(f)
        .expect("spawn")
        .join()
        .expect("a deep tree overflowed the stack");
}

#[cfg(test)]
#[cfg(target_family = "wasm")]
pub(crate) fn on_small_stack<F: FnOnce() + Send + 'static>(f: F) {
    f();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::Budget;
    use pg_ast::{AExpr, AExprKind, Integer, Loc, SelectStmt};

    /// A parse that passes its budget of nodes or list cells fails with
    /// 53200 "out of memory" (decision D88), and a reused parser keeps its
    /// budget from one parse to the next.
    #[test]
    fn a_parse_past_its_budget_runs_out_of_memory() {
        let opts = ParseOptions::default();
        let sum = format!("SELECT {}", ["1"; 20].join("+"));
        let mut parser = Parser::new();
        let out = parser.parse(&sum, &opts).unwrap();
        let (nodes, cells) = (out.ast.len(), out.ast.lists().cell_count());
        assert!(cells > 0);
        parser.recycle(out);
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
            parser.cx.budget = budget;
            let Err(ParseFailure { error: e, .. }) = parser.parse(&sum, &opts) else {
                panic!("{budget:?} holds the parse");
            };
            assert_eq!(e.sqlstate, errors::ERRCODE_OUT_OF_MEMORY);
            assert_eq!(e.message, "out of memory");
            assert_eq!(e.position, None);
            assert!(parser.parse("SELECT 1", &opts).is_ok());
        }
        parser.cx.budget = Budget { nodes, cells };
        assert!(parser.parse(&sum, &opts).is_ok());
    }

    /// `SELECT 1; SELECT 1 + 1` as `raw_parser` returns it, by hand.
    fn two_statements() -> ParseOutput {
        let mut ast = Ast::new("SELECT 1; SELECT 1 + 1");
        let one = ast.alloc(Integer { ival: 1 }).node();
        let first = ast.alloc(SelectStmt::default()).node();
        let sum = ast.alloc(AExpr {
            kind: AExprKind::AexprOp,
            lexpr: Some(one),
            rexpr: Some(one),
            location: Loc(19),
            ..AExpr::default()
        });
        let list = ast.lists_mut().list_make(&[Some(sum.node())]);
        let second = ast.alloc(SelectStmt {
            values_lists: list,
            ..SelectStmt::default()
        });
        let raw = [
            ast.alloc(RawStmt {
                stmt: Some(first),
                stmt_location: Loc(0),
                stmt_len: Loc(8),
            }),
            ast.alloc(RawStmt {
                stmt: Some(second.node()),
                stmt_location: Loc(9),
                stmt_len: Loc(0),
            }),
        ];
        let stmts = ast
            .lists_mut()
            .list_make(&[Some(raw[0].node()), Some(raw[1].node())]);
        ParseOutput {
            ast,
            stmts,
            notices: Vec::new(),
        }
    }

    #[test]
    fn spans_and_depth_of_hand_built_statements() {
        let out = two_statements();
        assert_eq!(out.stmt_spans(), [(0, 8), (9, 0)]);
        // RawStmt, SelectStmt, valuesLists, A_Expr, Integer.
        assert_eq!(out.max_depth(), 5);
        let empty = ParseOutput {
            ast: Ast::new(""),
            stmts: ListId::NIL,
            notices: Vec::new(),
        };
        assert_eq!(empty.stmt_spans(), []);
        assert_eq!(empty.max_depth(), 0);
    }

    #[test]
    fn statements_are_the_raw_stmts_in_order() {
        let out = two_statements();
        let mut it = out.statements();
        assert_eq!(it.len(), 2);
        let first = it.next().unwrap();
        assert_eq!(it.len(), 1);
        assert_eq!((first.stmt_location(), first.stmt_len()), (0, 8));
        assert_eq!(first.text(), Some("SELECT 1"));
        let last = it.next_back().unwrap();
        assert_eq!(last.text(), Some(" SELECT 1 + 1"));
        assert!(matches!(last.stmt(), Some(NodeRef::SelectStmt(_))));
        assert_eq!(it.len(), 0);
        assert!(it.next().is_none());
        assert!(it.next_back().is_none());
        assert_eq!(out.statements().rev().count(), 2);
        assert_eq!(
            out.statements().map(|s| s.id().node()).collect::<Vec<_>>(),
            out.ast
                .lists()
                .items(out.stmts)
                .iter()
                .flatten()
                .copied()
                .collect::<Vec<_>>()
        );
    }

    /// A NULL element, a node that is not a `RawStmt` (as in
    /// `RawParseMode::TypeName`) and a list the tree does not have are
    /// skipped, and do not count.
    #[test]
    fn statements_skip_what_is_not_a_raw_stmt() {
        let mut out = two_statements();
        let raw: Vec<_> = out.ast.lists().items(out.stmts).to_vec();
        let other = out.ast.alloc(Integer { ival: 7 }).node();
        out.stmts = out
            .ast
            .lists_mut()
            .new_list(&[None, raw[0], Some(other), None, raw[1], None])
            .unwrap();
        let mut it = out.statements();
        assert_eq!(it.len(), 2);
        assert_eq!(it.next_back().map(|s| s.stmt_location()), Some(9));
        assert_eq!(it.len(), 1);
        assert_eq!(it.next().map(|s| s.stmt_location()), Some(0));
        assert_eq!(it.len(), 0);
        assert!(it.next().is_none());
        assert_eq!(out.stmt_spans(), [(0, 8), (9, 0)]);

        out.stmts = out.ast.lists_mut().list_make(&[Some(other)]);
        assert_eq!(out.statements().len(), 0);
        let foreign = ParseOutput {
            ast: Ast::new(""),
            ..two_statements()
        };
        assert_eq!(foreign.statements().len(), 0);
        assert!(foreign.statements().next().is_none());
        assert_eq!(foreign.stmt_spans(), []);
    }

    #[test]
    fn max_depth_does_not_recurse() {
        on_small_stack(|| {
            let mut ast = Ast::new("");
            let mut top = ast.alloc(Integer { ival: 1 }).node();
            for _ in 1..100_000 {
                top = ast
                    .alloc(AExpr {
                        lexpr: Some(top),
                        ..AExpr::default()
                    })
                    .node();
            }
            let raw = ast.alloc(RawStmt {
                stmt: Some(top),
                ..RawStmt::default()
            });
            let stmts = ast.lists_mut().list_make(&[Some(raw.node())]);
            let out = ParseOutput {
                ast,
                stmts,
                notices: Vec::new(),
            };
            assert_eq!(out.max_depth(), 100_001);
        });
    }
}
