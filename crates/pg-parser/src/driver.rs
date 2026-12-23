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
/// reductions goes on without a shift.
#[allow(
    clippy::indexing_slicing,
    reason = "in bounds on every input: each push checks the depth against the stacks' \
              length, and pg-grammar-tables/tests/safety.rs checks the tables' indices \
              and the pops (decision D88)"
)]
pub fn parse<G: Grammar, T: TokenSource + ?Sized, R: Reducer>(
    stacks: &mut Stacks,
    tokens: &mut T,
    reducer: &mut R,
) -> PgResult<()> {
    let input_len = tokens.source().len();
    if input_len > MAX_INPUT_LEN {
        return Err(input_too_long(input_len).into());
    }
    // The vectors, once a parse has needed them (the code outside may have
    // changed them: their fields are public), or else the first entries.
    let size = stacks.states.len();
    let mut spilled = size > FIRST_DEPTH;
    if spilled && (stacks.values.len() != size || stacks.locs.len() != size) {
        stacks.resize(size);
    }
    // `states[..depth]` is the state stack. The value and location stacks
    // run parallel to it: yacc.c puts a value and a location below state 0
    // (`yylsp[0] = yylloc`) at index 0, and the value a state was entered
    // with sits at that state's index. YYLLOC_DEFAULT reads only
    // `Rhs[1..=N]`, so index 0 is never read.
    let mut depth = 0usize;
    if spilled {
        stacks.values[0] = Slot::UNSET;
        stacks.locs[0] = -1;
    } else {
        stacks.first.values[0] = Slot::UNSET;
        stacks.first.locs[0] = -1;
    }

    // `yychar`: the lookahead's symbol kind, `None` for YYEMPTY.
    let mut lookahead: Option<SymbolKind> = None;
    // The most recently fetched token, shifted or not: C's `yylval` and
    // `yylloc`, which error messages use. State 0 needs a lookahead, so this
    // placeholder is replaced before anything reads it.
    let mut last = Token {
        code: 0,
        start: 0,
        end: 0,
        value: TokenValue::None,
    };
    let mut state: StateId = 0;
    loop {
        // Slices of the storage, so that the loop keeps their bounds in
        // registers. They live until the stacks have to grow.
        let Stacks {
            states,
            values,
            locs,
            first,
        } = &mut *stacks;
        let (states, values, locs) = if spilled {
            (&mut states[..], &mut values[..], &mut locs[..])
        } else {
            (
                &mut first.states[..],
                &mut first.values[..],
                &mut first.locs[..],
            )
        };
        'parse: loop {
            // Room for this push and the shift after it, unless the stacks
            // are as large as they get: then a push that fills them is
            // "memory exhausted" before anything else is written.
            if depth + 1 >= states.len() && states.len() < YYMAXDEPTH {
                break 'parse;
            }
            // yynewstate, yysetstate: the stacks are even again.
            states[depth] = state;
            depth += 1;
            if depth >= YYMAXDEPTH {
                return Err(errors::memory_exhausted(tokens.source().as_bytes(), &last).into());
            }
            if state == G::YYFINAL {
                return Ok(());
            }

            // yybackup: decide without a lookahead if the state allows it.
            let rule: RuleId = 'decide: {
                let pact = G::pact(state);
                if pact != G::YYPACT_NINF {
                    let kind = match lookahead {
                        Some(kind) => kind,
                        None => {
                            last = tokens.next_token(&mut reducer.sink())?;
                            reducer.fetched(&last);
                            let kind = G::translate(last.code);
                            lookahead = Some(kind);
                            kind
                        }
                    };
                    let i = pact + i32::from(kind);
                    if (0..=G::YYLAST).contains(&i) && G::check(i as usize) == i32::from(kind) {
                        let action = G::table(i as usize);
                        if action > 0 {
                            // Shift. `start` fits in an i32 (checked above).
                            values[depth] = reducer.shift(&last);
                            #[cfg(feature = "coverage")]
                            crate::coverage::shifted(depth);
                            locs[depth] = last.start as i32;
                            lookahead = None;
                            state = action as StateId;
                            continue 'parse;
                        }
                        if action == G::YYTABLE_NINF {
                            return Err(
                                errors::syntax_error(tokens.source().as_bytes(), &last).into()
                            );
                        }
                        break 'decide (-action) as RuleId;
                    }
                }
                // yydefault
                match G::defact(state) {
                    0 => return Err(errors::syntax_error(tokens.source().as_bytes(), &last).into()),
                    rule => rule,
                }
            };

            // yyreduce: the right-hand side is the top `len` entries, and
            // the value and location of `$$` take the place of `$1`'s.
            let base = depth - usize::from(G::r2(rule));
            #[cfg(feature = "coverage")]
            crate::coverage::reduced(rule, base, &states[base - 1..depth]);
            let rhs_locs = &locs[base..depth];
            // YYLLOC_DEFAULT (gram.y L72-L83): the first right-hand-side
            // location that is not -1; -1 for an empty right-hand side.
            let loc = match rhs_locs.first() {
                Some(&first) if first >= 0 => first,
                _ => rhs_locs.iter().copied().find(|&l| l >= 0).unwrap_or(-1),
            };
            let value = reducer.reduce(rule, &values[base..depth], rhs_locs, loc)?;
            values[base] = value;
            locs[base] = loc;
            depth = base;

            // Goto on the left-hand side from the state below the right-hand side.
            let nterm = G::r1(rule) - G::YYNTOKENS;
            let below = states[base - 1];
            let i = G::pgoto(nterm) + i32::from(below);
            state = if (0..=G::YYLAST).contains(&i) && G::check(i as usize) == i32::from(below) {
                G::table(i as usize) as StateId
            } else {
                G::defgoto(nterm)
            };
        }
        // yacc.c's yyexhaustedlab is checked above; below YYMAXDEPTH the
        // stacks double, up to it, and the push happens on the next pass.
        if spilled {
            let size = stacks.states.len();
            stacks.resize((2 * size).min(YYMAXDEPTH));
        } else {
            stacks.spill();
            spilled = true;
        }
    }
}
