//! The LR driver: a port of Bison 3.8.2's `yyparse` (`data/skeletons/yacc.c`)
//! as PostgreSQL configures it (`%pure-parser`, `%locations`, no LAC,
//! default reductions on, PostgreSQL's own `YYLLOC_DEFAULT`).
//!
//! Milestone **M1**. Start from `spike/bisonrust2/rec/src/driver.rs`, which
//! already matches C's accept/reject on 51,874 statements and its
//! exhaustion threshold at depths 9,990-10,001; see `spike/README.md` for
//! what it lacks.
//!
//! ## The ordering details are the specification
//!
//! ```text
//! loop {
//!     push state                         // yysetstate (counts the initial state 0)
//!     if depth >= YYMAXDEPTH: error "memory exhausted"   // BEFORE the accept check
//!     if state == YYFINAL: accept
//!     if pact[state] != YYPACT_NINF:     // only then is a token fetched
//!         fetch the lookahead if none (lexer errors surface here, on demand)
//!         k = translate(code); i = pact[state] + k
//!         if 0 <= i <= YYLAST && check[i] == k:
//!             a = table[i]
//!             a > 0            -> shift: push token value + location, state = a, drop lookahead, continue
//!             a == TABLE_NINF  -> syntax error
//!             else             -> reduce by -a
//!     else / no entry: rule = defact[state]; 0 -> syntax error
//!     reduce: loc = first RHS location >= 0, else -1   (gram.y L72-L83, YYLLOC_DEFAULT)
//!             run the action NOW (errors propagate immediately)
//!             pop |rhs|, push value + loc, goto via pgoto/defgoto
//! }
//! ```
//!
//! Three details change observable behaviour (docs/design.md, "The LR
//! driver"): the overflow check precedes the accept check; the lexer is not
//! called in `pact == NINF` states (2,911 of 6,502 in PG 18), which decides
//! *when* lexer errors appear; and actions run eagerly, so an `ereport` in a
//! default reduction beats a later syntax error.

use pg_grammar_tables::Grammar;
use pg_lexer::{Notice, PgResult, Sink, Token, TokenSource};

use crate::slot::Slot;

/// Bison's `YYMAXDEPTH` (yacc.c default; gram.y does not override it).
/// Exceeding it is "memory exhausted", SQLSTATE 42601, not 54001: the raw
/// parser never calls `check_stack_depth()`.
pub const YYMAXDEPTH: usize = 10_000;

/// Bison's `YYINITDEPTH`. Not observable (Bison doubles the stacks
/// 200, 400, ..., 6,400, then 10,000); used as the initial `Vec` capacity.
pub const YYINITDEPTH: usize = 200;

/// The three parallel stacks (design: "Stacks stay small, parallel and
/// reused"). Cleared, not dropped, between parses.
#[derive(Default)]
pub struct Stacks {
    /// State stack (`yyss`); `u16` because PG 18 has 6,502 states.
    pub states: Vec<u16>,
    /// Value stack (`yyvs`), 8-byte slots.
    pub values: Vec<Slot>,
    /// Location stack (`yyls`): byte offsets, -1 for unknown.
    pub locs: Vec<i32>,
}

/// What the driver does on shift and reduce. Implemented by the real action
/// layer ([`crate::actions`]) and by [`Recognizer`].
///
/// The reducer owns the buffers that the lexer and the actions both write:
/// the string buffer and the notice list. It lends them to the lexer for one
/// `next_token` call at a time through [`Reducer::sink`] (decision D18).
pub trait Reducer {
    /// The lexer's output channels for one `next_token` call. The driver
    /// calls this immediately before every `next_token`, so the borrow ends
    /// before the next [`Reducer::shift`] or [`Reducer::reduce`].
    fn sink(&mut self) -> Sink<'_>;

    /// Every token the driver fetches, right after `next_token` returns it
    /// and before any reduction that runs with it as the lookahead. This is
    /// C's `*yylloc`, which `parser_yyerror` in an action reports: the last
    /// token fetched, shifted or not (gram.y L150, scan.l L1222-L1241).
    fn fetched(&mut self, token: &Token);

    /// Turn a shifted token into a stack value: `ival`, a `StrId` for the
    /// token's text, or the keyword. Called once per shifted token.
    fn shift(&mut self, token: &Token) -> Slot;

    /// Run rule `rule`'s action. `values` and `locs` are the right-hand side
    /// (`$1..$n`, `@1..@n`), `loc` the computed `@$`. Rules without an
    /// action must return `values[0]` (Bison's `$$ = $1`), or
    /// [`Slot::UNSET`] for an empty right-hand side.
    fn reduce(&mut self, rule: u16, values: &[Slot], locs: &[i32], loc: i32) -> PgResult<Slot>;
}

/// Recognizer mode: no actions, nothing built (milestone M1).
#[derive(Default)]
pub struct Recognizer {
    /// Rewritten token text from the lexer. Nothing reads it.
    pub buf: Vec<u8>,
    /// NOTICEs and WARNINGs the lexer raised, in order.
    pub notices: Vec<Notice>,
}

impl Reducer for Recognizer {
    fn sink(&mut self) -> Sink<'_> {
        Sink {
            buf: &mut self.buf,
            notices: &mut self.notices,
        }
    }

    fn fetched(&mut self, token: &Token) {}

    fn shift(&mut self, token: &Token) -> Slot {
        Slot::UNSET
    }

    fn reduce(&mut self, rule: u16, values: &[Slot], locs: &[i32], loc: i32) -> PgResult<Slot> {
        Ok(Slot::UNSET)
    }
}

/// Run the automaton of grammar `G` over `tokens` until accept or the first
/// error. Each fetch is
/// `let tok = tokens.next_token(&mut reducer.sink())?; reducer.fetched(&tok);`
/// so the sink's borrow ends at once (decision D18).
///
/// TODO(M1): port the loop in the module docs from
/// `spike/bisonrust2/rec/src/driver.rs`, generic over `G` so every access
/// inlines to a static table read. Keep safe indexing first; bounds checks
/// cost 3-10% in the prototype, so revisit only in M5 with measurements.
///
/// Errors (all SQLSTATE 42601, built by [`crate::errors`]):
/// * syntax error at the lookahead: [`crate::errors::syntax_error`];
/// * depth: [`crate::errors::memory_exhausted`];
/// * lexer and action errors pass through unchanged.
pub fn parse<G: Grammar, T: TokenSource + ?Sized, R: Reducer>(
    stacks: &mut Stacks,
    tokens: &mut T,
    reducer: &mut R,
) -> PgResult<()> {
    unimplemented!("M1: yyparse")
}
