//! Statements written by walks of gram.y's tables (TODO.md item 6).
//!
//! A *walk* starts in state 0 and takes one token at a time, each one of
//! the tokens that the tables shift next on the stack the walk has built.
//! [`Walker`] computes that set exactly, for every token at once: it runs
//! the reductions that `Machine::feed` would run, on groups of tokens
//! that reduce alike, and keeps the tokens that end in a shift. So the
//! tables never reject a token that the walk takes. When the walk stops,
//! the cheapest completion of its stack ends the statement (decision
//! D41's `derive::complete`); in a few walks, the completion first gives
//! back some of the last tokens ("The end of a walk" below).
//!
//! Bytes make the choices, as wasm-smith turns bytes into a WebAssembly
//! module that is always valid:
//!
//! ```text
//! byte 0      the parse mode: below 224 the default one, else one of the
//!             five others ((byte - 224) % 5)
//! bytes 1..9  the swarm seed, a little-endian u64; its top two bits leave
//!             out none, a quarter, half or three quarters of the tokens
//! each step   one byte that picks a token among those that the tables
//!             shift next, less those that the swarm leaves out (all of
//!             them, if it leaves out every one); two bytes when there
//!             are more than 256, and none when only one token can come
//!             next. Then, for a token with several spellings, one byte:
//!             below 128 the canonical one, else one of the others
//! the end     where the bytes run out (missing header bytes read as 0)
//! ```
//!
//! For example, from state 0 in the default mode, the bytes might pick
//! `select`, then `x` spelled `"Mixed Case"`, then `from`; the cheapest
//! completion then adds `x`: `select "Mixed Case" from x`.
//!
//! The properties that wasm-smith states for its modules hold for the
//! walks:
//!
//! - every input gives a statement that the tables accept, in its parse
//!   mode, and that the lexer and the filter give back token for token
//!   (an action can still reject it: the oracle says which);
//! - the same bytes give the same statement;
//! - more bytes extend the walk: the tokens that a prefix of the bytes
//!   chooses start the tokens that the whole chooses;
//! - a changed spelling byte changes one token's text, and a changed
//!   choice byte the walk from that token on.
//!
//! *Swarm testing* (Groce et al., "Swarm Testing", ISSTA 2012) leaves out
//! a random part of the features in each run, so that runs differ from
//! each other more than random choices among all features make them.
//! Here the features are the tokens, and the seed picks them.
//!
//! ## Spellings
//!
//! Each token is written as `sentences` writes it (the `render` module),
//! with spaces between tokens, except that the bytes pick other spellings
//! for identifiers, constants, operators and `<>` ([`Walker::spellings`]):
//! a quoted or Unicode identifier, the names that gram.y's actions
//! compare with (`superuser`, `permissive`, `utf8`, ...), integers in
//! hex, octal, binary or with underscores, an integer too large for
//! `int4` (an `FCONST`), escape, dollar-quoted and Unicode strings, and
//! so on. Each spelling lexes to its token alone. A Unicode literal
//! without its own `UESCAPE` is never followed by the keyword `UESCAPE`,
//! which the filter would join to it (parser.c L253-L309).
//!
//! ## The end of a walk
//!
//! A walk stops when the bytes run out, at [`MAX_TOKENS`] tokens, or
//! within [`MARGIN`] states of `YYMAXDEPTH`. The cheapest completion of
//! its stack, each symbol written as its cheapest yield, may still be one
//! that the tables or the filter reject, as `sentences` finds (the
//! `generate` module's repairs): after `x not`, the filter turns `not`
//! into `NOT_LA` before `like`. So the walker replays each completion,
//! and checks the filter on the whole statement; where it fails, it
//! tries the cheapest completion through each kernel item of the top
//! state (`derive::complete_via`), then gives back the last token and
//! tries again, up to [`BACKUPS`] times, and then ends the mode's
//! cheapest statement instead.
//!
//! Two things walk: `sentences --set walks`, a seeded set that `check`
//! and `sentences --check` read (the `sentences::walks` module), and the
//! `walk` fuzz target, whose input bytes are the walk's.
//!
//! The target compares each walk with PostgreSQL, and that comparison
//! passes a statement other than the walk's, or a run of statements that
//! PostgreSQL rejects, as long as both parsers read them alike. So the
//! target also checks each walk with [`Walker::check`], and its run with
//! [`too_few_accepted`] (decision D98).

use pg_grammar_tables::{RuleId, StateId, SymbolKind};
use pg_parser::RawParseMode;
use pg_parser::driver::YYMAXDEPTH;

use crate::rng::Rng;
use crate::sentences::automaton::{Act, Automaton};
use crate::sentences::{
    Machine, Mode, Renderer, Step, Yields, complete, complete_via, filtered_kinds,
};

/// The bytes before the first choice: the parse mode and the swarm seed.
pub const HEADER: usize = 9;

/// The most tokens a walk chooses.
pub const MAX_TOKENS: usize = 4096;

/// How close a walk may take the stack to `YYMAXDEPTH`: the completion
/// needs room above the walk's stack.
pub const MARGIN: usize = 64;

/// How many chosen tokens a walk gives back, one at a time, before it
/// gives up on them all.
pub const BACKUPS: usize = 16;

/// The `walk` target fails when `raw_parser` has accepted fewer than one
/// walk in this many ([`too_few_accepted`]).
pub const ACCEPTED_ONE_IN: u64 = 8;

/// How many walks the target compares before it checks the share that
/// `raw_parser` accepted.
pub const ACCEPTED_AFTER: u64 = 1024;

/// Whether `raw_parser` accepted too few of a run's `walks`: fewer than
/// one in [`ACCEPTED_ONE_IN`], once there are [`ACCEPTED_AFTER`]
/// (decision D98). The tables accept every walk, so only gram.y's
/// actions reject one, and a run in which PostgreSQL rejects most walks
/// tests little but its errors: a target that sent every walk in another
/// parse mode would be one, and it would still pass, since both parsers
/// reject alike. The share falls as walks grow longer, to about a third
/// where they reach [`MAX_TOKENS`]: PostgreSQL 18 accepts 73% of the
/// walks of 64 random bytes, 51% of 1,024 and 33% of 16,384 (19: 71%,
/// 50% and 34%), and 89% of the target's corpus, whose walks are short.
/// Sent in the type-name mode, the walks of 64 random bytes went through
/// 30 times in 1,024. One in eight lies between, a factor of 2.5 or more
/// from each.
pub fn too_few_accepted(walks: u64, accepted: u64) -> bool {
    walks >= ACCEPTED_AFTER && accepted.saturating_mul(ACCEPTED_ONE_IN) < walks
}

/// A byte of the header below this picks the default parse mode.
const DEFAULT_MODE_BELOW: u8 = 224;

/// A spelling byte below this picks the canonical spelling.
const CANONICAL_BELOW: u8 = 128;

/// Other spellings of tokens, after the canonical one
/// (`render::Renderer::new`). Each lexes to the token alone under the
/// default settings.
const SPELLINGS: [(&str, &[&str]); 9] = [
    (
        "IDENT",
        &[
            "y",
            "\"x\"",
            "\"Mixed Case\"",
            // The examples of the PostgreSQL documentation (4.1.1): both
            // spell `data`.
            "U&\"d\\0061t\\+000061\"",
            "U&\"d!0061t!+000061\" UESCAPE '!'",
        ],
    ),
    (
        "ICONST",
        &["0", "2147483647", "0x1F", "0o17", "0b101", "1_000"],
    ),
    (
        "FCONST",
        &[
            ".5",
            "1e10",
            "1.5e-3",
            "2147483648",
            "0x80000000",
            "1_000.5",
        ],
    ),
    (
        "SCONST",
        &[
            "''",
            "'it''s'",
            "E'a\\tb'",
            "$$s$$",
            "$q$s$q$",
            "U&'d\\0061t\\+000061'",
            "U&'d!0061t!+000061' UESCAPE '!'",
        ],
    ),
    ("BCONST", &["B'0101'", "b''"]),
    ("XCONST", &["X'ab'", "x''"]),
    ("PARAM", &["$2", "$10"]),
    (
        "Op",
        &[
            "@>", "<@", "~", "!~~", "#", "->>", "@@", "&&", "<->", "~*", "?|", "!", "@",
        ],
    ),
    ("NOT_EQUALS", &["!="]),
];

/// The strings that gram.y's actions compare a name with (`strcmp` and
/// `pg_strcasecmp`), as identifiers: such a name takes a branch of the
/// action that another does not. The test `the_names_are_gram_ys` checks
/// the list against the vendored gram.y.
const NAMES: [&str; 32] = [
    "__pg__is_not_null",
    "as",
    "bpchar",
    "bypassrls",
    "createdb",
    "createrole",
    "default",
    "hash",
    "list",
    "login",
    "modulus",
    "nobypassrls",
    "nocreatedb",
    "nocreaterole",
    "noinherit",
    "nologin",
    "none",
    "noreplication",
    "nosuperuser",
    "owned_by",
    "path",
    "permissive",
    "public",
    "range",
    "remainder",
    "replication",
    "restart",
    "restrictive",
    "superuser",
    "utf16",
    "utf32",
    "utf8",
];

/// One way to write a token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spelling {
    pub text: String,
    /// A Unicode literal without its own `UESCAPE` clause: the filter
    /// reads the token after it, and joins a `UESCAPE` there to it.
    pub unicode: bool,
}

/// A statement that a walk wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Walk {
    pub mode: RawParseMode,
    /// The grammar's tokens, the mode token first if there is one, as
    /// `sentences` keeps them.
    pub tokens: Vec<SymbolKind>,
    /// The tokens, spelled, with a space between two.
    pub sql: String,
    /// How many tokens the bytes chose and the statement kept; the
    /// completion wrote the rest, after the mode token.
    pub chosen: usize,
    /// How many tokens the bytes chose that the completion gave back.
    pub dropped: usize,
    /// Whether the cheapest completion ended it, rather than one through
    /// a kernel item of the top state.
    pub cheapest: bool,
    /// The quarters of the tokens that the swarm left out, 0 to 3.
    pub swarm: u8,
}

/// Writes statements by walks of gram.y's tables.
pub struct Walker {
    a: Automaton,
    r: Renderer,
    y: Yields,
    /// By token: its spellings, the canonical one first; none for a token
    /// without a text.
    spellings: Vec<Vec<Spelling>>,
    /// The tokens with a spelling, `$end` aside, in order.
    tokens: Vec<SymbolKind>,
    uescape: Option<SymbolKind>,
}

impl Walker {
    /// Builds the tables of the build's major, the cheapest yields and the
    /// spellings.
    pub fn new() -> Result<Walker, String> {
        let a = Automaton::gram_y()?;
        let r = Renderer::new(&a)?;
        let y = Yields::compute(&a, &r.costs())?;
        let spellings = spellings(&a, &r)?;
        let tokens = (1..a.ntokens())
            .filter(|&t| !spellings[usize::from(t)].is_empty())
            .collect();
        let uescape = a.symbol("UESCAPE");
        Ok(Walker {
            a,
            r,
            y,
            spellings,
            tokens,
            uescape,
        })
    }

    /// The tables.
    pub(crate) fn automaton(&self) -> &Automaton {
        &self.a
    }

    /// A token's spellings, the canonical one first; empty for a token
    /// that has no text.
    pub fn spellings(&self, token: SymbolKind) -> &[Spelling] {
        self.spellings
            .get(usize::from(token))
            .map_or(&[], Vec::as_slice)
    }

    /// The statement that `bytes` choose (module docs). An error is a bug
    /// of the walker: a token it computed that the tables do not shift, or
    /// no completion at all.
    pub fn walk(&self, bytes: &[u8]) -> Result<Walk, String> {
        let a = &self.a;
        let mode = mode_of(bytes.first().copied().unwrap_or(0));
        let mut seed = [0u8; 8];
        for (slot, &b) in seed.iter_mut().zip(bytes.iter().skip(1)) {
            *slot = b;
        }
        let swarm = Swarm::new(u64::from_le_bytes(seed));
        let mut choices = Choices {
            bytes: bytes.get(HEADER..).unwrap_or_default(),
        };
        let mode_token = self.r.mode_token(mode);
        let mut m = self.start(mode_token)?;
        // Each token chosen, with the index of its spelling.
        let mut walked: Vec<(SymbolKind, usize)> = Vec::new();
        let mut shiftable = Vec::new();
        let mut kept = Vec::new();
        while walked.len() < MAX_TOKENS && m.stack().len() + MARGIN < YYMAXDEPTH {
            shiftable.clear();
            self.shiftable(m.stack(), &mut shiftable);
            if let Some(&(prev, spelling)) = walked.last() {
                let unicode = self.spelling(prev, spelling).unicode;
                shiftable.retain(|&t| {
                    self.r.can_follow(prev, t) && !(unicode && Some(t) == self.uescape)
                });
            }
            kept.clear();
            kept.extend(shiftable.iter().copied().filter(|&t| !swarm.leaves_out(t)));
            let from = if kept.is_empty() { &shiftable } else { &kept };
            // A token that the tables, not the swarm, leave alone costs no
            // byte, so a short input still makes a choice at each byte.
            let choice = match (shiftable.len(), from.len()) {
                (_, 0) => None,
                (1, _) if !choices.bytes.is_empty() => Some(0),
                (_, n) => choices.below(n),
            };
            let Some(t) = choice.and_then(|i| from.get(i).copied()) else {
                break;
            };
            let spelling = match self.spellings(t).len() {
                0 | 1 => 0,
                n => choices.byte().map_or(0, |b| spelling_of(b, n)),
            };
            let top = m.stack().last().copied().unwrap_or_default();
            match m.feed(t) {
                Step::Shifted => walked.push((t, spelling)),
                step => {
                    return Err(format!(
                        "the walker took {} in state {top}, where the tables give {step:?}",
                        a.name(t)
                    ));
                }
            }
        }
        let chosen = walked.len();
        let mut backups = 0;
        loop {
            if let Some((tail, cheapest)) = self.finish(&mut m, mode_token, &walked) {
                let mut walk = self.written(mode, mode_token, &walked, &tail, chosen, cheapest);
                walk.swarm = swarm.quarters as u8;
                return Ok(walk);
            }
            if walked.is_empty() {
                return Err(format!(
                    "no completion of the {} mode's first state",
                    mode.name()
                ));
            }
            if backups < BACKUPS {
                walked.pop();
                backups += 1;
            } else {
                walked.clear();
            }
            m = self.start(mode_token)?;
            for &(t, _) in &walked {
                if m.feed(t) != Step::Shifted {
                    return Err(format!("the tables no longer shift {}", a.name(t)));
                }
            }
        }
    }

    /// Checks what [`Walker::walk`] promises of `walk` (module docs): the
    /// tables accept its tokens; the first is the token that `raw_parser`
    /// injects for its parse mode, if that mode has one; and `pg_lexer`'s
    /// lexer and filter, under the default settings, read the others back
    /// from its text. An error is a bug of the walker that no comparison
    /// with PostgreSQL shows: both parsers read the text in that mode as
    /// the same statement, but not as the walk's.
    pub fn check(&self, walk: &Walk) -> Result<(), String> {
        let a = &self.a;
        if !Machine::new(a).run(&walk.tokens) {
            return Err("the tables reject the walk's tokens".to_owned());
        }
        let (mode, written) = self.r.mode(&walk.tokens);
        if mode.parse_mode() != walk.mode {
            return Err(format!(
                "the walk's tokens are the {} mode's, and its mode is {:?}",
                mode.name(),
                walk.mode
            ));
        }
        let Some(read) = filtered_kinds(&walk.sql) else {
            return Err("pg_lexer cannot lex the walk's text".to_owned());
        };
        if read == written {
            return Ok(());
        }
        let at = read.iter().zip(written).take_while(|(r, w)| r == w).count();
        let name = |t: Option<&SymbolKind>| t.map_or("the end", |&t| a.name(t));
        Err(format!(
            "at token {} of its text, the walk has {} and pg_lexer reads {}",
            at + 1,
            name(written.get(at)),
            name(read.get(at))
        ))
    }

    /// A machine in state 0 that has shifted the mode token, if any.
    fn start(&self, mode_token: Option<SymbolKind>) -> Result<Machine<'_>, String> {
        let mut m = Machine::new(&self.a);
        if let Some(t) = mode_token {
            if m.feed(t) != Step::Shifted {
                return Err(format!("the tables do not shift {}", self.a.name(t)));
            }
        }
        Ok(m)
    }

    fn spelling(&self, token: SymbolKind, index: usize) -> &Spelling {
        &self.spellings[usize::from(token)][index]
    }

    /// The tokens that `Machine::feed` shifts from a machine whose stack is
    /// `stack`, of those with a spelling, in order: for each token, `feed`
    /// reduces until the top state shifts it, rejects it or accepts. A
    /// state with a default reduction and no lookahead (`consistent`)
    /// reduces every token alike; another splits them by its row, and
    /// each group of tokens that reduce by the same rule goes on as one,
    /// on its own copy of the stack's top:
    ///
    /// ```text
    /// stack[..base] + pushed     the stack of a group
    /// a reduction by A: w        pops |w| states, from pushed first, then
    ///                            pushes goto(top, A)
    /// ```
    ///
    /// A shift into the accepting state accepts instead, and a push that
    /// makes the stack `YYMAXDEPTH` deep rejects, as in `feed`.
    fn shiftable(&self, stack: &[StateId], out: &mut Vec<SymbolKind>) {
        let a = &self.a;
        let mut work = vec![Branch {
            base: stack.len(),
            pushed: Vec::new(),
            group: self.tokens.clone(),
        }];
        while let Some(mut b) = work.pop() {
            loop {
                let top = b.top(stack);
                if top == a.final_state() {
                    break;
                }
                if a.consistent(top) {
                    if b.reduce(a, stack, a.defact(top)) {
                        continue;
                    }
                    break;
                }
                let row = a.row(top);
                let mut at = 0;
                let mut groups: Vec<(RuleId, Vec<SymbolKind>)> = Vec::new();
                for &t in &b.group {
                    while row.get(at).is_some_and(|e| e.0 < t) {
                        at += 1;
                    }
                    let rule = match row.get(at).filter(|e| e.0 == t).map(|e| e.1) {
                        Some(Act::Shift(target)) => {
                            if b.depth() + 1 < YYMAXDEPTH && target != a.final_state() {
                                out.push(t);
                            }
                            continue;
                        }
                        Some(Act::Error) => continue,
                        Some(Act::Reduce(rule)) => rule,
                        None => a.defact(top),
                    };
                    match groups.iter_mut().find(|g| g.0 == rule) {
                        Some(g) => g.1.push(t),
                        None => groups.push((rule, vec![t])),
                    }
                }
                for (rule, group) in groups {
                    let mut next = Branch {
                        base: b.base,
                        pushed: b.pushed.clone(),
                        group,
                    };
                    if next.reduce(a, stack, rule) {
                        work.push(next);
                    }
                }
                break;
            }
        }
        out.sort_unstable();
    }

    /// A completion of the walk that the tables and the filter accept: the
    /// tokens, and whether it is the cheapest one rather than one through
    /// a kernel item of the top state. `m` is left as it was.
    fn finish(
        &self,
        m: &mut Machine<'_>,
        mode_token: Option<SymbolKind>,
        walked: &[(SymbolKind, usize)],
    ) -> Option<(Vec<SymbolKind>, bool)> {
        let a = &self.a;
        let stack = m.stack().to_vec();
        let top = *stack.last()?;
        let firsts = std::iter::once(None).chain(a.kernel(top).iter().copied().map(Some));
        for first in firsts {
            let symbols = match first {
                None => complete(a, &self.y, &stack),
                Some(item) => complete_via(a, &self.y, &stack, item),
            };
            let Some(symbols) = symbols else {
                continue;
            };
            let mut tail = Vec::new();
            self.y.push_all(&symbols, &mut tail);
            if self.accepts(m, mode_token, walked, &tail) {
                return Some((tail, first.is_none()));
            }
        }
        None
    }

    /// Whether the walk, then `tail` in canonical spellings, is a statement
    /// that the filter gives back token for token and the tables accept.
    fn accepts(
        &self,
        m: &mut Machine<'_>,
        mode_token: Option<SymbolKind>,
        walked: &[(SymbolKind, usize)],
        tail: &[SymbolKind],
    ) -> bool {
        let all: Vec<SymbolKind> = mode_token
            .into_iter()
            .chain(walked.iter().map(|&(t, _)| t))
            .chain(tail.iter().copied())
            .collect();
        if !self.r.filter_ok(&all, None) {
            return false;
        }
        if let (Some(&(t, s)), Some(&next)) = (walked.last(), tail.first()) {
            if self.spelling(t, s).unicode && Some(next) == self.uescape {
                return false;
            }
        }
        let mark = m.mark();
        let accepted =
            tail.iter().all(|&t| m.feed(t) == Step::Shifted) && m.feed(0) == Step::Accepted;
        m.rewind(&mark);
        accepted
    }

    fn written(
        &self,
        mode: Mode,
        mode_token: Option<SymbolKind>,
        walked: &[(SymbolKind, usize)],
        tail: &[SymbolKind],
        chosen: usize,
        cheapest: bool,
    ) -> Walk {
        let mut sql = String::new();
        let texts = walked
            .iter()
            .map(|&(t, s)| self.spelling(t, s))
            .chain(tail.iter().map(|&t| self.spelling(t, 0)));
        for spelling in texts {
            if !sql.is_empty() {
                sql.push(' ');
            }
            sql.push_str(&spelling.text);
        }
        Walk {
            mode: mode.parse_mode(),
            tokens: mode_token
                .into_iter()
                .chain(walked.iter().map(|&(t, _)| t))
                .chain(tail.iter().copied())
                .collect(),
            sql,
            chosen: walked.len(),
            dropped: chosen - walked.len(),
            cheapest,
            swarm: 0,
        }
    }
}

/// The parse mode that the first byte picks.
fn mode_of(byte: u8) -> Mode {
    match byte.checked_sub(DEFAULT_MODE_BELOW) {
        None => Mode::Default,
        Some(k) => Mode::ALL[1 + usize::from(k) % (Mode::ALL.len() - 1)],
    }
}

/// The spelling, of `n`, that a byte picks: the canonical one for half of
/// the bytes.
fn spelling_of(byte: u8, n: usize) -> usize {
    match byte.checked_sub(CANONICAL_BELOW) {
        None => 0,
        Some(k) => 1 + usize::from(k) % (n - 1),
    }
}

/// The tokens that a seed leaves out: none, or a quarter, half or three
/// quarters of them, as its top two bits say, each by a hash of the seed
/// and the token.
struct Swarm {
    seed: u64,
    quarters: u64,
}

impl Swarm {
    fn new(seed: u64) -> Swarm {
        Swarm {
            seed,
            quarters: seed >> 62,
        }
    }

    fn leaves_out(&self, token: SymbolKind) -> bool {
        self.quarters > 0 && Rng::new(self.seed ^ u64::from(token)).next_u64() % 4 < self.quarters
    }
}

/// The bytes after the header, read as choices.
struct Choices<'b> {
    bytes: &'b [u8],
}

impl Choices<'_> {
    fn byte(&mut self) -> Option<u8> {
        let (&b, rest) = self.bytes.split_first()?;
        self.bytes = rest;
        Some(b)
    }

    /// A number below `n`, which is not 0: from one byte when `n` is 256
    /// or less, else from two (little-endian).
    fn below(&mut self, n: usize) -> Option<usize> {
        let width = if n <= 256 { 1 } else { 2 };
        let (head, rest) = self.bytes.split_at_checked(width)?;
        self.bytes = rest;
        let v = head
            .iter()
            .rev()
            .fold(0usize, |v, &b| v << 8 | usize::from(b));
        Some(v % n)
    }
}

/// A group of tokens that `Machine::feed` has so far treated alike, and
/// the stack it has given them: `stack[..base]`, then `pushed`.
struct Branch {
    base: usize,
    pushed: Vec<StateId>,
    group: Vec<SymbolKind>,
}

impl Branch {
    fn top(&self, stack: &[StateId]) -> StateId {
        match self.pushed.last() {
            Some(&s) => s,
            None => stack[self.base - 1],
        }
    }

    fn depth(&self) -> usize {
        self.base + self.pushed.len()
    }

    /// Reduces by `rule` as `Machine::feed` does; false where `feed`
    /// rejects: no rule (`yydefact` 0), a stack too short, no goto, or a
    /// stack `YYMAXDEPTH` deep.
    fn reduce(&mut self, a: &Automaton, stack: &[StateId], rule: RuleId) -> bool {
        if rule == 0 {
            return false;
        }
        let len = a.rhs(rule).len();
        let depth = self.depth();
        if len >= depth {
            return false;
        }
        let keep = depth - len;
        if keep <= self.base {
            self.base = keep;
            self.pushed.clear();
        } else {
            self.pushed.truncate(keep - self.base);
        }
        match a.goto(self.top(stack), a.lhs(rule)) {
            Some(target) => {
                self.pushed.push(target);
                self.depth() < YYMAXDEPTH
            }
            None => false,
        }
    }
}

/// Every token's spellings: the renderer's text, then [`SPELLINGS`], and
/// for `IDENT` the [`NAMES`] too, quoted where the name is a keyword.
fn spellings(a: &Automaton, r: &Renderer) -> Result<Vec<Vec<Spelling>>, String> {
    let spelling = |text: &str| Spelling {
        text: text.to_owned(),
        unicode: text.starts_with("U&") && !text.contains("UESCAPE"),
    };
    let mut out: Vec<Vec<Spelling>> = (0..a.ntokens())
        .map(|t| r.text(t).map(spelling).into_iter().collect())
        .collect();
    let token = |name: &str| {
        a.symbol(name)
            .filter(|&t| a.is_terminal(t))
            .ok_or_else(|| format!("gram.y has no token {name}"))
    };
    for (name, texts) in SPELLINGS {
        let list = &mut out[usize::from(token(name)?)];
        if list.is_empty() {
            return Err(format!("{name} has no canonical text"));
        }
        list.extend(texts.iter().map(|text| spelling(text)));
    }
    let ident = &mut out[usize::from(token("IDENT")?)];
    for name in NAMES {
        let text = match pg_lexer::keywords::lookup(name.as_bytes()) {
            Some(_) => format!("\"{name}\""),
            None => name.to_owned(),
        };
        ident.push(spelling(&text));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::paths;

    fn walker() -> &'static Walker {
        static WALKER: std::sync::OnceLock<Walker> = std::sync::OnceLock::new();
        WALKER.get_or_init(|| Walker::new().unwrap())
    }

    /// The bytes of walk `i` of a test: a random length up to 300, the
    /// mode byte as given.
    fn bytes(i: u64, mode: u8) -> Vec<u8> {
        let mut rng = Rng::new(i);
        let len = rng.below(300);
        let mut bytes: Vec<u8> = (0..len).map(|_| rng.next_u64() as u8).collect();
        if let Some(first) = bytes.first_mut() {
            *first = mode;
        }
        bytes
    }

    /// Every token with a spelling on which `Machine::feed` shifts, fed
    /// one at a time.
    fn shifted(w: &Walker, m: &mut Machine<'_>) -> Vec<SymbolKind> {
        let mark = m.mark();
        let mut out = Vec::new();
        for &t in &w.tokens {
            if m.feed(t) == Step::Shifted {
                out.push(t);
            }
            m.rewind(&mark);
        }
        out
    }

    /// The bytes that make a walk with no token left out choose `steps`,
    /// each a token's name and the index of its spelling, in `mode`.
    fn bytes_for(w: &Walker, mode: Mode, steps: &[(&str, usize)]) -> Vec<u8> {
        let a = w.automaton();
        let mode_byte = match Mode::ALL.iter().position(|&m| m == mode).unwrap() {
            0 => 0,
            k => DEFAULT_MODE_BELOW + (k - 1) as u8,
        };
        let mut bytes = vec![mode_byte, 0, 0, 0, 0, 0, 0, 0, 0];
        let mut m = w.start(w.r.mode_token(mode)).unwrap();
        let mut prev: Option<(SymbolKind, usize)> = None;
        for &(name, spelling) in steps {
            let t = a.symbol(name).unwrap();
            let mut from = Vec::new();
            w.shiftable(m.stack(), &mut from);
            if let Some((p, s)) = prev {
                let unicode = w.spelling(p, s).unicode;
                from.retain(|&u| w.r.can_follow(p, u) && !(unicode && Some(u) == w.uescape));
            }
            let i = from.iter().position(|&u| u == t).unwrap();
            match from.len() {
                1 => {}
                n if n <= 256 => bytes.push(i as u8),
                _ => bytes.extend_from_slice(&(i as u16).to_le_bytes()),
            }
            if w.spellings(t).len() > 1 {
                bytes.push(match spelling {
                    0 => 0,
                    k => CANONICAL_BELOW + (k - 1) as u8,
                });
            }
            assert_eq!(m.feed(t), Step::Shifted);
            prev = Some((t, spelling));
        }
        bytes
    }

    #[test]
    fn the_shiftable_tokens_are_those_that_feed_shifts() {
        // Random walks in every mode: at each step, the computed set must
        // be what feeding each token alone shifts.
        let w = walker();
        let mut steps = 0;
        for i in 0..60u64 {
            let mode = Mode::ALL[(i % 6) as usize];
            let mut m = w.start(w.r.mode_token(mode)).unwrap();
            let mut rng = Rng::new(i);
            for _ in 0..rng.below(200) {
                let mut computed = Vec::new();
                w.shiftable(m.stack(), &mut computed);
                assert_eq!(
                    computed,
                    shifted(w, &mut m),
                    "walk {i}, stack {:?}",
                    m.stack()
                );
                steps += 1;
                if computed.is_empty() {
                    break;
                }
                assert_eq!(m.feed(computed[rng.below(computed.len())]), Step::Shifted);
            }
        }
        assert!(steps > 1000, "{steps}");
    }

    #[test]
    fn every_walk_is_a_statement_of_its_tokens() {
        let w = walker();
        let mut chosen = 0;
        for i in 0..300u64 {
            let mode_byte = if i % 3 == 0 {
                224 + (i % 5) as u8
            } else {
                (i % 224) as u8
            };
            let bytes = bytes(i, mode_byte);
            let walk = w.walk(&bytes).unwrap();
            // The tables accept the tokens, the first is the walk's mode
            // token, if any, and pg_lexer's filter gives back the others.
            assert_eq!(w.check(&walk), Ok(()), "{walk:?}");
            assert!(w.r.filter_ok(&walk.tokens, None), "{walk:?}");
            assert_eq!(w.walk(&bytes).unwrap(), walk);
            chosen += walk.chosen;
        }
        assert!(chosen > 10_000, "{chosen}");
    }

    #[test]
    fn the_check_finds_a_walk_that_is_not_its_statement() {
        let w = walker();
        let a = w.automaton();
        // The header alone walks to the default mode's cheapest statement,
        // the empty one.
        let empty = w.walk(&[0]).unwrap();
        assert_eq!((empty.tokens.as_slice(), empty.sql.as_str()), (&[][..], ""));
        assert_eq!(w.check(&empty), Ok(()));
        let with = |tokens: &[&str], sql: &str| Walk {
            tokens: tokens.iter().map(|t| a.symbol(t).unwrap()).collect(),
            sql: sql.to_owned(),
            ..empty.clone()
        };
        assert_eq!(w.check(&with(&["SELECT", "ICONST"], "select 1")), Ok(()));
        // Tokens that the tables reject.
        assert_eq!(
            w.check(&with(&["FROM"], "from")),
            Err("the tables reject the walk's tokens".to_owned())
        );
        // A text that pg_lexer cannot lex.
        assert_eq!(
            w.check(&with(&["SELECT"], "select '")),
            Err("pg_lexer cannot lex the walk's text".to_owned())
        );
        // A text of other tokens: another, one more, one fewer.
        let at = |n: usize, walk: &str, read: &str| {
            Err(format!(
                "at token {n} of its text, the walk has {walk} and pg_lexer reads {read}"
            ))
        };
        let select_1 = ["SELECT", "ICONST"];
        assert_eq!(
            w.check(&with(&select_1, "select x")),
            at(2, "ICONST", "IDENT")
        );
        assert_eq!(
            w.check(&with(&select_1, "select 1 ;")),
            at(3, "the end", "';'")
        );
        assert_eq!(
            w.check(&with(&select_1, "select")),
            at(2, "ICONST", "the end")
        );
        // A mode's token comes from its mode, not from the text, and is
        // the walk's mode's.
        let type_name = Walk {
            mode: RawParseMode::TypeName,
            ..with(&["MODE_TYPE_NAME", "INT_P"], "int")
        };
        assert_eq!(w.check(&type_name), Ok(()));
        assert_eq!(
            w.check(&Walk {
                mode: RawParseMode::Default,
                ..type_name.clone()
            }),
            Err("the walk's tokens are the type_name mode's, and its mode is Default".to_owned())
        );
        assert_eq!(
            w.check(&with(&["INT_P"], "int")),
            Err("the tables reject the walk's tokens".to_owned())
        );
        // A statement sent in a mode whose token it lacks, as OSS-Fuzz's
        // harness sends every input as a type name (TODO.md item 28).
        assert_eq!(
            w.check(&Walk {
                mode: RawParseMode::TypeName,
                ..with(&select_1, "select 1")
            }),
            Err("the walk's tokens are the default mode's, and its mode is TypeName".to_owned())
        );
        assert_eq!(
            w.check(&Walk {
                sql: "int x".to_owned(),
                ..type_name
            }),
            at(2, "the end", "IDENT")
        );
    }

    #[test]
    fn too_few_accepted_is_under_one_in_eight_from_a_thousand_walks() {
        let floor = ACCEPTED_AFTER / ACCEPTED_ONE_IN;
        // Too few walks to count.
        assert!(!too_few_accepted(ACCEPTED_AFTER - 1, 0));
        assert!(too_few_accepted(ACCEPTED_AFTER, 0));
        assert!(too_few_accepted(ACCEPTED_AFTER, floor - 1));
        assert!(!too_few_accepted(ACCEPTED_AFTER, floor));
        assert!(!too_few_accepted(ACCEPTED_AFTER, ACCEPTED_AFTER));
        // No overflow at the end of the range.
        assert!(!too_few_accepted(u64::MAX, u64::MAX));
        assert!(too_few_accepted(u64::MAX, u64::MAX / ACCEPTED_ONE_IN));
    }

    #[test]
    fn more_bytes_extend_the_walk() {
        let w = walker();
        for i in 0..100u64 {
            let bytes = bytes(i, 0);
            let whole = w.walk(&bytes).unwrap();
            for cut in [
                HEADER,
                HEADER + 1,
                bytes.len() / 2,
                bytes.len().saturating_sub(1),
            ] {
                let part = w.walk(&bytes[..cut.min(bytes.len())]).unwrap();
                if part.dropped > 0 || whole.dropped > 0 {
                    continue;
                }
                assert!(part.chosen <= whole.chosen);
                assert_eq!(part.tokens[..part.chosen], whole.tokens[..part.chosen]);
            }
        }
    }

    #[test]
    fn the_bytes_choose_the_tokens_and_spellings() {
        // The module docs' example.
        let w = walker();
        let steps = [("SELECT", 0), ("IDENT", 3), ("FROM", 0)];
        let bytes = bytes_for(w, Mode::Default, &steps);
        let walk = w.walk(&bytes).unwrap();
        assert_eq!(walk.sql, "select \"Mixed Case\" from x");
        assert_eq!((walk.chosen, walk.dropped, walk.cheapest), (3, 0, true));
        assert_eq!(walk.mode, RawParseMode::Default);
        // No choices: the mode's cheapest statement, the empty one.
        assert_eq!(w.walk(&[]).unwrap().sql, "");
        // Another mode, and a Unicode identifier, which a UESCAPE may not
        // follow.
        let steps = [("IDENT", 4)];
        let walk = w.walk(&bytes_for(w, Mode::TypeName, &steps)).unwrap();
        assert_eq!(walk.mode, RawParseMode::TypeName);
        assert_eq!(walk.sql, "U&\"d\\0061t\\+000061\"");
    }

    #[test]
    fn the_header_picks_the_mode_and_the_swarm() {
        assert_eq!(mode_of(0), Mode::Default);
        assert_eq!(mode_of(223), Mode::Default);
        assert_eq!(mode_of(224), Mode::TypeName);
        assert_eq!(mode_of(228), Mode::PlpgsqlAssign3);
        assert_eq!(mode_of(229), Mode::TypeName);
        assert_eq!(spelling_of(127, 5), 0);
        assert_eq!(
            (
                spelling_of(128, 5),
                spelling_of(131, 5),
                spelling_of(132, 5)
            ),
            (1, 4, 1)
        );
        // Each quarter leaves out about its share of 1,000 tokens.
        for quarters in 0..4u64 {
            let swarm = Swarm::new(quarters << 62 | 12345);
            let out = (0..1000).filter(|&t| swarm.leaves_out(t)).count();
            let share = 250 * quarters as usize;
            assert!(out.abs_diff(share) < 60, "{quarters}: {out}");
        }
    }

    #[test]
    fn every_spelling_lexes_to_its_token() {
        let w = walker();
        for t in 1..w.automaton().ntokens() {
            for s in w.spellings(t) {
                let kinds = filtered_kinds(&s.text);
                // The filter turns NOT into NOT_LA, and so on, only before
                // another token, so the `_LA` tokens lex alone to theirs.
                let alone = kinds.as_deref().and_then(|k| match k {
                    [one] => Some(*one),
                    _ => None,
                });
                let name = w.automaton().name(t);
                if name.ends_with("_LA") {
                    continue;
                }
                assert_eq!(alone, Some(t), "{name} spelled {:?}", s.text);
            }
        }
    }

    #[test]
    fn the_names_are_gram_ys() {
        let root = paths::workspace_root().unwrap();
        let path = root.join(paths::of_major(
            "vendor/postgres/{pg}/src/backend/parser/gram.y",
        ));
        let gram_y = std::fs::read_to_string(path).unwrap();
        let mut names = BTreeSet::new();
        for call in ["strcmp(", "pg_strcasecmp("] {
            for (at, _) in gram_y.match_indices(call) {
                let rest = &gram_y[at + call.len()..];
                let args = &rest[..rest.find(')').unwrap()];
                if let Some(q) = args.find('"') {
                    let literal = &args[q + 1..];
                    names.insert(literal[..literal.find('"').unwrap()].to_owned());
                }
            }
        }
        let ours: BTreeSet<String> = NAMES.iter().map(|&n| n.to_owned()).collect();
        assert_eq!(names, ours);
    }
}
