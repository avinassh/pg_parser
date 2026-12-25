//! The LR driver: a port of Bison 3.8.2's `yyparse` (`data/skeletons/yacc.c`)
//! as PostgreSQL configures it (`%pure-parser`, `%locations`, no LAC,
//! default reductions on, PostgreSQL's own `YYLLOC_DEFAULT`).
//!
//! Ported from `spike/bisonrust2/rec/src/driver.rs`, which matched C's
//! accept/reject on 51,874 statements. `tests/driver_vs_yacc.rs` compares
//! this port with Bison's own C parser for gram.y on the same token streams:
//! verdict, the token an error is reported at, how many tokens were fetched,
//! and every reduction with its location.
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
//!
//! ## Where this departs from yacc.c
//!
//! Only on paths PostgreSQL's lexer cannot reach. yacc.c treats token code
//! 256 (`YYerror`) as "the scanner already reported an error" and, with no
//! `error` productions in gram.y, aborts without a message, which makes
//! `raw_parser` return an empty list. Here 256 translates like any other
//! code, to a symbol no state accepts, so it ends in a syntax error. Codes
//! above `YYMAXUTOK` become `YYUNDEF`, as in yacc.c.
//!
//! ## Proofs
//!
//! `verification/` proves in Lean that [`parse`] is `yyparse`, and for
//! PostgreSQL 18 that [`recognize`] gives its answer on every input, ends, does
//! not panic, and accepts only what gram.y's rules derive (decision D102). So the
//! code keeps to shapes that Aeneas can translate
//! (`verification/README.md` has the table), and a change here needs
//! `verification/scripts/translate.sh` and a proof that still holds.

use pg_grammar_tables::{Grammar, RuleId, StateId, SymbolKind};
use pg_lexer::diag::input_too_long;
use pg_lexer::{MAX_INPUT_LEN, Notice, PgResult, Sink, Token, TokenSource, TokenValue};

use crate::errors;
use crate::slot::Slot;

/// Bison's `YYMAXDEPTH` (yacc.c default; gram.y does not override it).
/// Exceeding it is "memory exhausted", SQLSTATE 42601, not 54001: the raw
/// parser never calls `check_stack_depth()`.
pub const YYMAXDEPTH: usize = 10_000;

/// Bison's `YYINITDEPTH`. Not observable: Bison doubles the stacks 200,
/// 400, ..., 6,400, then 10,000, and stops at `YYMAXDEPTH`.
pub const YYINITDEPTH: usize = 200;

/// The stacks' first size here: smaller than [`YYINITDEPTH`], and just as
/// unobservable, since the stacks double from it (64, 128, ..., 8,192) and
/// stop at [`YYMAXDEPTH`] as well, so "memory exhausted" comes at the same
/// depth. One statement of the regression corpus needs more.
const FIRST_DEPTH: usize = 64;

/// The storage of the three parallel stacks (design: "Stacks stay small,
/// parallel and reused"), kept between parses.
///
/// Like yacc.c's arrays, and unlike a `Vec` used as a stack, each stack's
/// storage has the stack's size, not its depth: [`parse`] keeps the depth
/// in a local and writes in place, so the hot loop neither reads nor
/// writes a length (pushes and pops through `Vec` cost about 1,000
/// instructions per statement over the regression corpus).
///
/// The first 64 entries of each stack are arrays inside `Stacks`, as
/// yacc.c's first `YYINITDEPTH` are arrays in `yyparse`'s frame (`yyssa`,
/// `yyvsa`, `yylsa`), so a new [`crate::Parser`] allocates nothing for its
/// stacks (decision D85). A parse that needs more room moves to the three
/// vectors, 128 entries each, and doubles them from there as yacc.c does
/// (`YYSTACK_RELOCATE`, at most `YYMAXDEPTH`); later parses start in the
/// vectors, at the size they reached. The vectors are empty until then.
/// When a parse ends, the first entries of the storage it used, up to the
/// depth it reached, hold its stacks; the rest is left from earlier
/// parses.
pub struct Stacks {
    /// State stack (`yyss`) beyond the first 64 entries; `u16` because
    /// PG 18 has 6,502 states.
    pub states: Vec<u16>,
    /// Value stack (`yyvs`), 8-byte slots.
    pub values: Vec<Slot>,
    /// Location stack (`yyls`): byte offsets, -1 for unknown.
    pub locs: Vec<i32>,
    first: FirstStacks,
}

/// The first [`FIRST_DEPTH`] entries of the three stacks.
struct FirstStacks {
    states: [u16; FIRST_DEPTH],
    values: [Slot; FIRST_DEPTH],
    locs: [i32; FIRST_DEPTH],
}

impl Default for Stacks {
    fn default() -> Self {
        Stacks {
            states: Vec::new(),
            values: Vec::new(),
            locs: Vec::new(),
            first: FirstStacks {
                states: [0; FIRST_DEPTH],
                values: [Slot::UNSET; FIRST_DEPTH],
                locs: [-1; FIRST_DEPTH],
            },
        }
    }
}

impl Stacks {
    /// Give all three vectors `size` entries (`YYSTACK_RELOCATE`, without
    /// the copy: `resize` keeps what is there).
    #[cold]
    fn resize(&mut self, size: usize) {
        self.states.resize(size, 0);
        self.values.resize(size, Slot::UNSET);
        self.locs.resize(size, -1);
    }

    /// Move a parse that has filled the first entries to the vectors, with
    /// twice the room: `YYSTACK_RELOCATE` from yacc.c's local arrays.
    #[cold]
    fn spill(&mut self) {
        self.states.clear();
        self.states.extend_from_slice(&self.first.states);
        self.values.clear();
        self.values.extend_from_slice(&self.first.values);
        self.locs.clear();
        self.locs.extend_from_slice(&self.first.locs);
        self.resize(2 * FIRST_DEPTH);
    }

    /// Whether a parse starts in the vectors, because an earlier one needed
    /// them, rather than in the first entries. The vectors then have one
    /// size: the code outside may have changed them, as their fields are
    /// public.
    #[inline(always)]
    fn start(&mut self) -> bool {
        let size = self.states.len();
        let spilled = size > FIRST_DEPTH;
        if spilled && (self.values.len() != size || self.locs.len() != size) {
            self.resize(size);
        }
        spilled
    }

    /// The storage that the parse uses, as three slices of one length, so
    /// that the loop keeps their bounds in registers.
    #[inline(always)]
    fn slices(&mut self, spilled: bool) -> (&mut [u16], &mut [Slot], &mut [i32]) {
        if spilled {
            (&mut self.states, &mut self.values, &mut self.locs)
        } else {
            (
                &mut self.first.states,
                &mut self.first.values,
                &mut self.first.locs,
            )
        }
    }

    /// Make room for a parse that has filled its storage: double it, up to
    /// [`YYMAXDEPTH`].
    #[cold]
    fn grow(&mut self, spilled: bool) {
        if spilled {
            let size = self.states.len();
            self.resize((2 * size).min(YYMAXDEPTH));
        } else {
            self.spill();
        }
    }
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

    fn fetched(&mut self, _token: &Token) {}

    fn shift(&mut self, _token: &Token) -> Slot {
        Slot::UNSET
    }

    fn reduce(&mut self, _rule: u16, _values: &[Slot], _locs: &[i32], _loc: i32) -> PgResult<Slot> {
        Ok(Slot::UNSET)
    }
}

/// What the tables say to do in a state.
enum Action {
    /// Shift the lookahead and go to this state.
    Shift(StateId),
    /// Reduce by this rule.
    Reduce(RuleId),
    /// `goto yyerrlab`: a syntax error at the lookahead.
    Error,
}

/// yydefault: what to do in `state` on a lookahead without an entry of its
/// own, or without looking.
#[inline(always)]
fn default_action<G: Grammar>(state: StateId) -> Action {
    match G::defact(state) {
        0 => Action::Error,
        rule => Action::Reduce(rule),
    }
}

/// yybackup once there is a lookahead: what to do in `state`, whose row
/// starts at `pact`, on a token of this kind.
#[inline(always)]
fn table_action<G: Grammar>(state: StateId, pact: i32, kind: SymbolKind) -> Action {
    let i = pact + i32::from(kind);
    if 0 <= i && i <= G::YYLAST && G::check(i as usize) == i32::from(kind) {
        let action = G::table(i as usize);
        if action > 0 {
            return Action::Shift(action as StateId);
        }
        if action == G::YYTABLE_NINF {
            return Action::Error;
        }
        return Action::Reduce((-action) as RuleId);
    }
    default_action::<G>(state)
}

/// The kind of the lookahead, which is fetched if there is none
/// (`yychar == YYEMPTY`). `last` is the token fetched last.
#[inline(always)]
fn fetch<G: Grammar, T: TokenSource + ?Sized, R: Reducer>(
    tokens: &mut T,
    reducer: &mut R,
    lookahead: &mut Option<SymbolKind>,
    last: &mut Token,
) -> PgResult<SymbolKind> {
    if let Some(kind) = *lookahead {
        return Ok(kind);
    }
    *last = tokens.next_token(&mut reducer.sink())?;
    reducer.fetched(last);
    let kind = G::translate(last.code);
    *lookahead = Some(kind);
    Ok(kind)
}

/// yybackup: decide without a lookahead if the state allows it.
#[inline(always)]
fn decide<G: Grammar, T: TokenSource + ?Sized, R: Reducer>(
    state: StateId,
    tokens: &mut T,
    reducer: &mut R,
    lookahead: &mut Option<SymbolKind>,
    last: &mut Token,
) -> PgResult<Action> {
    let pact = G::pact(state);
    if pact == G::YYPACT_NINF {
        return Ok(default_action::<G>(state));
    }
    let kind = fetch::<G, T, R>(tokens, reducer, lookahead, last)?;
    Ok(table_action::<G>(state, pact, kind))
}

/// YYLLOC_DEFAULT (gram.y L72-L83): the first right-hand-side location that
/// is not -1; -1 for an empty right-hand side.
#[allow(clippy::indexing_slicing, reason = "`i` is below the length")]
#[inline(always)]
fn default_location(rhs: &[i32]) -> i32 {
    let mut i = 0;
    while i < rhs.len() {
        if rhs[i] >= 0 {
            return rhs[i];
        }
        i += 1;
    }
    -1
}

/// Goto on the left-hand side of `rule` from the state below its right-hand
/// side.
#[inline(always)]
fn goto<G: Grammar>(rule: RuleId, below: StateId) -> StateId {
    let nterm = G::r1(rule) - G::YYNTOKENS;
    let i = G::pgoto(nterm) + i32::from(below);
    if 0 <= i && i <= G::YYLAST && G::check(i as usize) == i32::from(below) {
        G::table(i as usize) as StateId
    } else {
        G::defgoto(nterm)
    }
}

/// Whether stacks of `size` entries, `depth` of them in use, have to grow.
/// There is room for the next push and the shift after it, unless they are
/// as large as they get: then a push that fills them is "memory exhausted"
/// before anything else is written.
#[inline(always)]
fn full(depth: usize, size: usize) -> bool {
    depth + 1 >= size && size < YYMAXDEPTH
}

/// yacc.c's registers, which outlive the stacks' storage.
struct Registers {
    /// How many states are on the stack, without `state`.
    depth: usize,
    /// `yystate`: the state to push next.
    state: StateId,
    /// `yychar`: the lookahead's symbol kind, `None` for YYEMPTY.
    lookahead: Option<SymbolKind>,
}

/// Why [`run`] stops, when it is not for an error.
enum Stop {
    /// YYACCEPT.
    Accepted,
    /// The stacks have to grow before the next push.
    Full(Registers),
}

/// Run the automaton on stacks of a fixed size, from where `registers` says.
///
/// `states[..depth]` is the state stack. The value and location stacks run
/// parallel to it: yacc.c puts a value and a location below state 0
/// (`yylsp[0] = yylloc`) at index 0, and the value a state was entered with
/// sits at that state's index. YYLLOC_DEFAULT reads only `Rhs[1..=N]`, so
/// index 0 is never read, and never written here.
#[allow(
    clippy::indexing_slicing,
    reason = "in bounds on every input: each push checks the depth against the stacks' \
              length, and pg-grammar-tables/tests/safety.rs checks the tables' indices \
              and the pops (decision D88)"
)]
#[inline(always)]
fn run<G: Grammar, T: TokenSource + ?Sized, R: Reducer>(
    states: &mut [u16],
    values: &mut [Slot],
    locs: &mut [i32],
    tokens: &mut T,
    reducer: &mut R,
    registers: Registers,
    last: &mut Token,
) -> PgResult<Stop> {
    let Registers {
        mut depth,
        mut state,
        mut lookahead,
    } = registers;
    loop {
        if full(depth, states.len()) {
            return Ok(Stop::Full(Registers {
                depth,
                state,
                lookahead,
            }));
        }
        // yynewstate, yysetstate: the stacks are even again.
        states[depth] = state;
        depth += 1;
        if depth >= YYMAXDEPTH {
            return Err(errors::memory_exhausted(tokens.source().as_bytes(), last).into());
        }
        if state == G::YYFINAL {
            return Ok(Stop::Accepted);
        }
        match decide::<G, T, R>(state, tokens, reducer, &mut lookahead, last)? {
            Action::Shift(next) => {
                values[depth] = reducer.shift(last);
                #[cfg(feature = "coverage")]
                crate::coverage::shifted(depth);
                // `start` fits in an i32 ([`parse`] checks the length).
                locs[depth] = last.start as i32;
                lookahead = None;
                state = next;
            }
            Action::Reduce(rule) => {
                // yyreduce: the right-hand side is the top `r2` entries, and
                // the value and location of `$$` take the place of `$1`'s.
                let base = depth - usize::from(G::r2(rule));
                #[cfg(feature = "coverage")]
                crate::coverage::reduced(rule, base, &states[base - 1..depth]);
                let loc = default_location(&locs[base..depth]);
                let value = reducer.reduce(rule, &values[base..depth], &locs[base..depth], loc)?;
                values[base] = value;
                locs[base] = loc;
                depth = base;
                state = goto::<G>(rule, states[base - 1]);
            }
            Action::Error => {
                return Err(errors::syntax_error(tokens.source().as_bytes(), last).into());
            }
        }
    }
}

/// Run the automaton of grammar `G` over `tokens` until accept or the first
/// error. Each fetch is
/// `let tok = tokens.next_token(&mut reducer.sink())?; reducer.fetched(&tok);`
/// so the sink's borrow ends at once (decision D18).
///
/// Errors (all SQLSTATE 42601, built by [`crate::errors`], except the input
/// limit):
/// * syntax error at the lookahead: [`crate::errors::syntax_error`];
/// * depth: [`crate::errors::memory_exhausted`];
/// * lexer and action errors pass through unchanged;
/// * a source longer than [`MAX_INPUT_LEN`] bytes fails before the first
///   fetch, as PostgreSQL's scanner does (decision D25). Every token offset
///   is then small enough for an `i32` location.
///
/// Indexing stays bounds-checked. The prototype measured unchecked reads at
/// 3-10% faster, but they need `unsafe`, and M5 did not need them: over
/// the regression corpus this loop, with `pg_lexer::Filter` and the
/// [`Recognizer`], takes about 0.8 of the time of the oracle's action-free
/// automaton (`pg-difftest bench`). The indices that come from the
/// tables stay in bounds on every input. The tables are Bison's (decision
/// D23), and `pg-grammar-tables/tests/safety.rs` checks those of the
/// build's major (TODO.md item 32): every lookup stays inside its table
/// and reads a state or a rule where the driver expects one, a reduction
/// never pops more than the states its right-hand side pushed, the state
/// below them has a goto on the rule's left-hand side, and no run of
/// reductions goes on without a shift. For PostgreSQL 18, decision D102
/// proves this of the tables and the loop together.
pub fn parse<G: Grammar, T: TokenSource + ?Sized, R: Reducer>(
    stacks: &mut Stacks,
    tokens: &mut T,
    reducer: &mut R,
) -> PgResult<()> {
    let input_len = tokens.source().len();
    if input_len > MAX_INPUT_LEN {
        return Err(input_too_long(input_len).into());
    }
    let mut spilled = stacks.start();
    let mut registers = Registers {
        depth: 0,
        state: 0,
        lookahead: None,
    };
    // The most recently fetched token, shifted or not: C's `yylval` and
    // `yylloc`, which error messages use. State 0 needs a lookahead, so this
    // placeholder is replaced before anything reads it.
    let mut last = Token {
        code: 0,
        start: 0,
        end: 0,
        value: TokenValue::None,
    };
    loop {
        let (states, values, locs) = stacks.slices(spilled);
        match run::<G, T, R>(states, values, locs, tokens, reducer, registers, &mut last)? {
            Stop::Accepted => return Ok(()),
            Stop::Full(now) => registers = now,
        }
        stacks.grow(spilled);
        spilled = true;
    }
}

/// [`parse`] over the tables of the build's major with no actions: accept,
/// or the first error ([`crate::Parser::recognize`]).
pub fn recognize<T: TokenSource + ?Sized>(stacks: &mut Stacks, tokens: &mut T) -> PgResult<()> {
    parse::<pg_grammar_tables::Active, T, Recognizer>(stacks, tokens, &mut Recognizer::default())
}
