//! From targets to sentences: plan with the derivations, then keep a plan
//! only if the tables, replayed, do what it was for and the lookahead
//! filter leaves its tokens alone.
//!
//! ## Plans
//!
//! A plan is a string of symbols, written out as the shortest yield of
//! each. For a rule `A: w` reduced in state `q`:
//!
//! ```text
//! plan = path(q)                              -- symbols from state 0 to q
//!      + complete(stack after reducing A: w)  -- pop |w|, goto on A, finish
//! ```
//!
//! and for a (state, lookahead) action, `path(q) + t + complete(S)`, where
//! `S` is the stack the replay of `yield(path(q)) t` really has. When that
//! fails, [`Generator::for_action`] tries other ways to finish `S`, other
//! lookaheads (for a default reduction), and other ways into `q`: gram.y's
//! states are shared between contexts, and a lookahead may be possible in
//! only some of them ([`super::derive::prefix_for`]).
//!
//! ## When the plan fails
//!
//! The rules derive the plan, but the automaton may parse it otherwise:
//! precedence resolved gram.y's conflicts, so `DO ( select )` is a
//! `select_with_parens`, never the `RuleActionMulti` it was planned as.
//! And the filter may rewrite a token: `WITH_LA` needs `TIME` or
//! `ORDINALITY` after it, which no shortest yield provides. So a failed plan
//! is written out as a derivation, and one node of it is written another
//! way, cheapest first:
//!
//! ```text
//! a node right after an _LA token -> its shortest yield that starts with
//!                                    a token the filter needs there
//! any node A                      -> its shortest yield by another rule of A
//! ```
//!
//! For a rule that no accepted sentence reduces, a last resort keeps a
//! rejected one that reduces it before the error (`alter role x with
//! ordinality`: `opt_with: WITH_LA` is reduced, then `ORDINALITY` is a
//! syntax error; no role option starts with `TIME` or `ORDINALITY`, the
//! only tokens that make `WITH` a `WITH_LA`).
//!
//! ## Contexts
//!
//! `contexts` (decision D90) makes a sentence for each context of a rule
//! that [`Reach`] says `Parser::parse` can reach and that no sentence
//! before it reached: the triples first, then the items, then the gotos,
//! since a sentence for a triple reaches items and gotos on its way. A
//! plan goes through the context:
//!
//! ```text
//! item (s, r, i)      path(s), the rest of r, and a completion
//! goto (s, A)         the same, from s at the start of each rule of A that
//!                     can be reduced above s
//! triple (r, i, c)    the same, from each of the eight states nearest the
//!                     start that have r at i in their closure and reduce c
//!                     there, with c's right-hand side for r's symbol at i
//! ```
//!
//! Plans that fail are written another way as above, then with one symbol
//! written to start with another token, then, for an item, with the
//! lookahead chosen on which the state that completes the rule reduces it.
//!
//! The tables accept sentences that `Parser::parse` stops short of: an
//! action raises an error, and the parse ends there. In the tables,
//! `row ( ) overlaps row ( )` goes through the contexts of `a_expr: row
//! OVERLAPS row`, but its action takes rows of two. `pg_parser::coverage`
//! counts a reduction before its action runs, and `Parser::parse`, with a
//! reducer that counts reductions, says how many it made, the one that
//! raised included. Only their contexts count. When the target is not
//! among them, the sentence stays in the set, and a repaired one joins
//! it: the derivation of the sentence, with one node written by another
//! rule of its symbol, then parsed again:
//!
//! ```text
//! nodes    those over the token the error points at, those that end right
//!          before it (an error raised with it as the lookahead) or are
//!          empty there, and those inside the deepest node over it; the
//!          deepest first, eight of them
//! rules    every other rule of the symbol, the cheapest first, but one
//!          whose action always raises
//! then     the tables must still go through the target; if Parser::parse
//!          now reaches it, done; if its error moved right, go on from
//!          there; if it stayed, write inside what was written, at most
//!          twice more in a row
//! ```
//!
//! The search goes best first, by the rewrites in a row that left the
//! error in place, then by cost, and stops after 2,000 parses for a
//! target. `row ( ) overlaps row ( )` becomes `( $1 , $1 ) overlaps ( $1 ,
//! $1 )`; a `JSON_TABLE` path `$1` becomes `1.5`, then `'s'` inside it,
//! since a path must be a string constant; a partitioning strategy `x`
//! becomes an unreserved keyword, then `range`.

use std::cell::OnceCell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashSet};

use pg_ast::Ast;
use pg_grammar_tables::{Active, RuleId, StateId, SymbolKind};
use pg_lexer::{Filter, KeywordId, LexConfig, Lexer, PgResult, Sink, Token};
use pg_parser::actions::ActionReducer;
use pg_parser::context::Cx;
use pg_parser::driver::{self, Reducer, Stacks, YYMAXDEPTH};
use pg_parser::slot::Slot;

use super::automaton::{Act, Automaton};
use super::derive::{
    Context, First, Lookaheads, Machine, Paths, StartYields, Step, Yields, complete, complete_via,
    prefix_for,
};
use super::reach::Reach;
use super::render::{Mode, Renderer, Variant};

/// What a sentence was made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Target {
    /// Reduce this rule.
    Rule(RuleId),
    /// Make this state decide with this lookahead; `None` is the state's
    /// default reduction.
    Action(StateId, Option<SymbolKind>),
    /// Spell one token another way.
    Variant(Variant),
    /// Repeat a cycle of the automaton that starts in this state this many
    /// times, close to the depth at which the stack is exhausted.
    Depth(StateId, u32),
    /// Follow a path to this state, the cheapest or the cheapest with one
    /// node written another way, then give this token, which the tables
    /// reject after the reductions it causes (`$end`, 0: the input ends
    /// after the path).
    Error(StateId, SymbolKind),
    /// Make a reduction go through this context of its rule: an item of
    /// a state, a goto, or the rule that built a nonterminal at a position
    /// of the rule reduced (decision D90).
    Context(Context),
    /// Statement `statement` of the regression corpus, with the keyword
    /// `from` at byte `at` replaced by `to` (`super::mutate`).
    Mutation {
        statement: u32,
        at: u32,
        from: KeywordId,
        to: KeywordId,
    },
    /// Statement `statement` of the regression corpus, with its bytes
    /// `start..end`, a node of nonterminal `symbol`, replaced by the bytes
    /// `from.1..from.2` of statement `from.0`, a node of the same
    /// nonterminal (`super::splices`).
    Splice {
        statement: u32,
        start: u32,
        end: u32,
        symbol: SymbolKind,
        from: (u32, u32, u32),
    },
    /// Walk `index` of seed `seed`: a statement that the walk's bytes chose
    /// in gram.y's tables (`super::walks`, [`crate::walk`]).
    Walk { seed: u64, index: u32 },
    /// The statement on this line of `inputs/accepted.txt`.
    Accepted(u32),
    /// Put a text of the first rule, in parentheses, in the place of an
    /// operand of the second (`super::operands`).
    Operand(RuleId, RuleId),
    /// Repeat what this left-recursive rule has after its first symbol
    /// (`super::chains`).
    Chain(RuleId),
}

/// One generated statement.
#[derive(Clone, Debug)]
pub struct Sentence {
    pub target: Target,
    /// The grammar's tokens, a mode token first if there is one.
    pub tokens: Vec<SymbolKind>,
    pub mode: Mode,
    pub sql: String,
    /// What the tables do with `tokens`: accept, or reject.
    pub accept: bool,
    /// Another spelling for the token at this position (after the mode
    /// token).
    pub variant: Option<(usize, Variant)>,
}

/// Which targets to generate for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Set {
    /// Every rule, plus one sentence per spelling [`Variant`].
    Rules,
    /// Every (state, lookahead) action, every precedence-resolved
    /// conflict and every default reduction; then every rule the actions
    /// missed, and the variants.
    Actions,
    /// For each short cycle of the automaton that nests, the two sentences
    /// on either side of `YYMAXDEPTH`: the deepest the tables accept, and
    /// one more repetition, which exhausts the stack.
    Depth,
    /// Statements of the regression corpus with one keyword swapped for
    /// another. `super::mutate` makes them from the corpus; the
    /// [`Generator`] has none.
    Mutations,
    /// Statements of the regression corpus with the text of one node of
    /// their derivation replaced by a fragment of another statement for the
    /// same nonterminal. `super::splices` makes them from the corpus; the
    /// [`Generator`] has none.
    Splices,
    /// For each state and each token, the cheapest path to the state, then
    /// the token, where the tables reject the token after the reductions it
    /// causes; one sentence for each sequence of reductions and the state
    /// that rejects. A state that can reject, but that no such sentence
    /// makes reject, gets a path with one node written another way
    /// (`Generator::error_sentences`).
    Errors,
    /// For each context of a rule that some input can reach ([`Reach`],
    /// decision D90) and no earlier sentence of the set reaches: the
    /// cheapest path to a state that can reach it, the rest of the rule
    /// (with the child's right-hand side at a triple's position), then the
    /// cheapest completion; triples first, then items, then gotos.
    Contexts,
    /// Statements that seeded walks of the tables write, a token at a
    /// time among those the tables shift next. `super::walks` makes them;
    /// the [`Generator`] has none.
    Walks,
    /// Statements written by hand that PostgreSQL accepts, for the rules
    /// whose sentence in [`Set::Rules`] an action rejects. `super::source`
    /// reads them; the [`Generator`] has none.
    Accepted,
    /// The sentences of other sets again, with names that need quotes and
    /// operators of every shape. `super::spellings` makes them.
    Spellings,
    /// Each form of an expression, in parentheses, in place of `$1` in
    /// other sentences. `super::operands` makes them.
    Operands,
    /// A long chain of each left-recursive rule. `super::chains` makes
    /// them.
    Chains,
}

impl Set {
    /// The name `--set` takes.
    pub fn name(self) -> &'static str {
        match self {
            Set::Rules => "rules",
            Set::Actions => "actions",
            Set::Depth => "depth",
            Set::Mutations => "mutations",
            Set::Splices => "splices",
            Set::Errors => "errors",
            Set::Contexts => "contexts",
            Set::Walks => "walks",
            Set::Accepted => "accepted",
            Set::Spellings => "spellings",
            Set::Operands => "operands",
            Set::Chains => "chains",
        }
    }
}

/// Why a target has no sentence that the automaton accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Miss {
    /// No row reduces the rule (Bison's "useless in parser due to
    /// conflicts").
    NeverReduced,
    /// No plan made the automaton do it.
    NoPlan,
    /// Plans that did it need a token sequence the lookahead filter
    /// rewrites.
    Filter,
    /// Only a sentence the automaton rejects reduces the rule or makes the
    /// decision; that sentence is in the set.
    OnlyRejected,
    /// The automaton accepts a sentence that does it, but an action of
    /// PostgreSQL's raises an error before `Parser::parse` gets there, and
    /// no repair does (`Generator::repair`); the sentence is in the set.
    /// Only [`Set::Contexts`] asks `Parser::parse`.
    Raises,
    /// No text gives the state this lookahead: the state is entered by a
    /// token the filter chose by looking at the next one, and the
    /// lookahead contradicts that choice (after `NOT_LA`, only `BETWEEN`,
    /// `IN`, `LIKE`, `ILIKE` or `SIMILAR`; after `NOT`, none of them).
    Unlexable,
}

/// The result of a generation run.
#[derive(Default)]
pub struct Generated {
    pub sentences: Vec<Sentence>,
    /// Targets without an accepted sentence, and why.
    pub missed: Vec<(Target, Miss)>,
    /// Plans thrown away because of the filter.
    pub filtered: usize,
    /// Targets that needed a node written another way.
    pub perturbed: usize,
    /// Sentences of [`Set::Contexts`] that the automaton accepts and on
    /// which an action of PostgreSQL's raises an error before
    /// `Parser::parse` reaches the target.
    pub raised: usize,
    /// Of those, the ones beside which a repaired sentence went in, on
    /// which it reaches the target.
    pub repaired: usize,
    /// What [`Set::Errors`] tried and kept.
    pub errors: ErrorCounts,
}

/// What [`Set::Errors`] tried and kept (`Generator::error_sentences`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ErrorCounts {
    /// The (state, token) pairs tried.
    pub pairs: usize,
    /// Those whose token the tables reject.
    pub rejected: usize,
    /// Rejected pairs whose text the lookahead filter would read as other
    /// tokens.
    pub filtered: usize,
    /// States whose path the replay does not follow to its end.
    pub unfollowed: usize,
    /// The states whose row rejects a token that [`Lookaheads`] says they
    /// can decide on.
    pub can_reject: usize,
    /// The states whose row rejects some token, but none that they can
    /// decide on: no input makes them reject.
    pub cannot_reject: usize,
    /// The states that reject the last token of a sentence of the set.
    pub rejecting: usize,
    /// States that can reject, reached on a token they reject only after
    /// a node of their path was written another way.
    pub rewritten: usize,
    /// States that can reject, but that no sentence makes reject.
    pub missed: Vec<StateId>,
    /// Rejections by the replay that [`Lookaheads`] did not foresee: 0,
    /// or the analysis is wrong.
    pub unforeseen: usize,
}

/// How many rewritten plans to try for one failed plan.
const ALTERNATIVES: usize = 400;

/// How many of the states that can reach a triple to plan from, the
/// cheapest to reach first.
const WITNESSES: usize = 8;

/// How many lookaheads `Generator::item_plans` tries, the cheapest first.
const LOOKAHEADS: usize = 16;

/// How many sentences `Generator::repair` may give `Parser::parse` for one
/// target.
const REPAIR_PARSES: usize = 2_000;

/// How many of the nodes over an error `Generator::repair` writes another
/// way, the deepest first.
const REPAIR_NODES: usize = 8;

/// How many rewrites in a row may leave the error where it was.
const REPAIR_STALLS: u8 = 2;

/// One nonterminal of a written-out plan: the rule that wrote it, and the
/// tokens it wrote (`tokens[start..end]`).
pub(super) struct Node {
    symbol: SymbolKind,
    pub(super) rule: RuleId,
    pub(super) start: usize,
    pub(super) end: usize,
    depth: u32,
}

/// A plan written out, with its derivation.
pub(super) struct Expansion {
    tokens: Vec<SymbolKind>,
    pub(super) nodes: Vec<Node>,
}

impl Expansion {
    /// Where token `at` stands: the nearest node that has more than that
    /// token, by its index, and which symbol of its rule holds the token.
    /// For the first name of `drop table x . x`, that is the node of
    /// `any_name: ColId attrs`, and 0.
    pub(super) fn place(&self, a: &Automaton, at: usize) -> Option<(usize, u16)> {
        let holds = |n: &Node| n.start <= at && at < n.end && n.end - n.start > 1;
        let n = self.nodes.iter().rposition(holds)?;
        let mut children = self.children(n);
        let mut end = self.nodes[n].start;
        let symbol = a.rhs(self.nodes[n].rule).iter().position(|&x| {
            end = match a.is_terminal(x) {
                true => end + 1,
                false => children.next().map_or(end, |c| c.end),
            };
            at < end
        })?;
        Some((n, u16::try_from(symbol).ok()?))
    }

    /// Which symbols of node `n`'s rule have a token.
    pub(super) fn filled(&self, a: &Automaton, n: usize) -> Vec<bool> {
        let mut children = self.children(n);
        a.rhs(self.nodes[n].rule)
            .iter()
            .map(|&x| a.is_terminal(x) || children.next().is_some_and(|c| c.start < c.end))
            .collect()
    }

    /// The nodes of the nonterminals of node `n`'s rule, in its order.
    fn children(&self, n: usize) -> impl Iterator<Item = &Node> {
        let depth = self.nodes[n].depth;
        let below = self.nodes[n + 1..].iter();
        let below = below.take_while(move |c| c.depth > depth);
        below.filter(move |c| c.depth == depth + 1)
    }
}

/// One way to write a node of an expansion otherwise.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Rewrite {
    /// 0 for a filter repair, 1 for another rule: repairs go first.
    class: u8,
    /// The cost of the sentence it gives.
    cost: u64,
    depth: u32,
    node: usize,
    /// The terminal the node must start with, or the rule to write it by.
    with: u16,
}

/// How far `Parser::parse` gets with a sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Parsed {
    /// The reductions it makes: all of the tables' if it accepts, else
    /// those before its error, the one whose action raises it included.
    reductions: usize,
    /// The token its error points at, if it raises one with a position.
    at: Option<usize>,
}

/// The driver's reducer for `Parser::parse`, counting the reductions:
/// `pg_parser::coverage` counts the contexts of each before its action
/// runs.
struct Counting<'a> {
    actions: ActionReducer<'a>,
    reductions: usize,
}

impl Reducer for Counting<'_> {
    fn sink(&mut self) -> Sink<'_> {
        self.actions.sink()
    }

    fn fetched(&mut self, token: &Token) {
        self.actions.fetched(token);
    }

    fn shift(&mut self, token: &Token) -> Slot {
        self.actions.shift(token)
    }

    fn reduce(&mut self, rule: u16, values: &[Slot], locs: &[i32], loc: i32) -> PgResult<Slot> {
        self.reductions += 1;
        self.actions.reduce(rule, values, locs, loc)
    }
}

/// What a check said about a token string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Check {
    Good,
    /// The automaton does it, but the filter would rewrite a token.
    Filter,
    /// The automaton rejects it, or does not do what it was for.
    Fails,
}

pub struct Generator<'a> {
    a: &'a Automaton,
    y: Yields,
    starts: StartYields,
    paths: Paths,
    r: Renderer,
    /// Only the actions set needs these, and only for a few targets.
    first: OnceCell<First>,
    incoming: OnceCell<Vec<Vec<StateId>>>,
    /// The cheapest yields that start with each token that has a text:
    /// only the contexts set needs them, for a few targets.
    every_start: OnceCell<StartYields>,
}

/// A sentence, or why there is none and perhaps a rejected one instead.
type Outcome = Result<Sentence, (Miss, Option<Sentence>)>;

/// For each rule, its plans: cost, the state that reduces it, symbols.
type Candidates = BTreeMap<RuleId, Vec<(u32, StateId, Vec<SymbolKind>)>>;

impl ErrorCounts {
    /// How the set fails to keep its promise, if it does: a rejection that
    /// [`Lookaheads`] did not foresee, or a state that can reject but that
    /// no sentence makes reject.
    pub fn problem(&self) -> Option<String> {
        if self.unforeseen > 0 {
            Some(format!(
                "{} times, the tables reject a token in a state that the analysis of \
                 lookaheads says cannot decide on it: the analysis is wrong",
                self.unforeseen
            ))
        } else if !self.missed.is_empty() {
            Some(format!(
                "no sentence makes these states reject, though the analysis of \
                 lookaheads says that some input can: {:?}",
                self.missed
            ))
        } else {
            None
        }
    }
}

/// The tokens rejected after a prefix, grouped by the reductions they
/// cause and the state that rejects them (`Generator::rejected_after`).
type Classes = Vec<(Vec<RuleId>, StateId, Vec<SymbolKind>)>;

/// What `Generator::error_sentences` has tried and kept so far.
struct ErrorRun {
    counts: ErrorCounts,
    /// The tokens a sentence can end with: those with a text, and `$end`.
    candidates: Vec<SymbolKind>,
    /// How many kept sentences end with each token.
    used: Vec<u32>,
    /// The reductions and the rejecting state of each kept sentence.
    seen: HashSet<(Vec<RuleId>, StateId)>,
    /// The states that reject the last token of a kept sentence.
    rejecting: Vec<bool>,
    sentences: Vec<Sentence>,
}

/// A sentence that repeats a cycle, replayed (`Generator::around_the_limit`).
struct Pumped<'a> {
    tokens: Vec<SymbolKind>,
    m: Machine<'a>,
    accepted: bool,
}

impl<'a> Generator<'a> {
    pub fn new(a: &'a Automaton) -> Result<Self, String> {
        let r = Renderer::new(a)?;
        let y = Yields::compute(a, &r.costs())?;
        let paths = Paths::compute(a, &y);
        let starts = StartYields::compute(a, &y, &r.triggers());
        Ok(Generator {
            a,
            y,
            starts,
            paths,
            r,
            first: OnceCell::new(),
            incoming: OnceCell::new(),
            every_start: OnceCell::new(),
        })
    }

    pub fn automaton(&self) -> &Automaton {
        self.a
    }

    pub(super) fn renderer(&self) -> &Renderer {
        &self.r
    }

    pub(super) fn yields(&self) -> &Yields {
        &self.y
    }

    /// Generates the set, deterministically, in target order. Nothing for
    /// [`Set::Mutations`] and [`Set::Splices`], which `super::mutate` and
    /// `super::splices` make from the corpus, nor for [`Set::Walks`],
    /// which `super::walks` makes, nor for the sets that start from the
    /// sentences of these ([`Set::Accepted`] and those after it).
    pub fn generate(&self, set: Set) -> Generated {
        let mut out = Generated::default();
        if !matches!(
            set,
            Set::Rules | Set::Actions | Set::Depth | Set::Errors | Set::Contexts
        ) {
            return out;
        }
        if set == Set::Depth {
            out.sentences = self.depth_sentences();
            return out;
        }
        if set == Set::Errors {
            let states: Vec<StateId> = (0..self.a.nstates()).collect();
            (out.sentences, out.errors) = self.error_sentences(&states, &self.lookaheads(false));
            return out;
        }
        if set == Set::Contexts {
            self.context_sentences(&self.reach(true), &mut out);
            return out;
        }
        let mut covered = vec![false; usize::from(self.a.nrules()) + 1];
        if set == Set::Actions {
            for target in self.action_targets() {
                let outcome = self.for_action(target, &mut out);
                self.keep(target, outcome, &mut out, &mut covered);
            }
        }
        let candidates = self.rule_candidates();
        for rule in 2..=self.a.nrules() {
            if covered[usize::from(rule)] {
                continue;
            }
            let outcome = self.for_rule(rule, &candidates, &mut out);
            self.keep(Target::Rule(rule), outcome, &mut out, &mut covered);
        }
        let variants: Vec<Sentence> = Variant::ALL
            .iter()
            .filter_map(|&v| self.for_variant(v, &out.sentences))
            .collect();
        out.sentences.extend(variants);
        dedup(&mut out.sentences);
        out
    }

    /// Adds a target's sentence, or records why it has none.
    fn keep(&self, target: Target, outcome: Outcome, out: &mut Generated, covered: &mut [bool]) {
        let (sentence, miss) = match outcome {
            Ok(s) => (Some(s), None),
            Err((miss, rejected)) => (rejected, Some(miss)),
        };
        if let Some(s) = sentence {
            self.mark(&s, covered);
            out.sentences.push(s);
        }
        if let Some(miss) = miss {
            out.missed.push((target, miss));
        }
    }

    /// Marks the rules a sentence reduces.
    fn mark(&self, s: &Sentence, covered: &mut [bool]) {
        let mut m = Machine::new(self.a);
        m.run(&s.tokens);
        for &rule in &m.reductions {
            covered[usize::from(rule)] = true;
        }
    }

    /// Writes a plan out as the shortest yield of each symbol, recording
    /// the derivation. Iterative: a work list of symbols to enter and
    /// nodes to close.
    fn expand(&self, symbols: &[SymbolKind]) -> Expansion {
        enum Task {
            Enter(SymbolKind, u32),
            Exit(usize),
        }
        let mut tokens = Vec::new();
        let mut nodes: Vec<Node> = Vec::new();
        let mut work: Vec<Task> = symbols.iter().rev().map(|&s| Task::Enter(s, 0)).collect();
        while let Some(task) = work.pop() {
            match task {
                Task::Enter(s, _) if self.a.is_terminal(s) => {
                    if s != 0 {
                        tokens.push(s);
                    }
                }
                Task::Enter(s, depth) => {
                    let rule = self.y.rule(s);
                    nodes.push(Node {
                        symbol: s,
                        rule,
                        start: tokens.len(),
                        end: tokens.len(),
                        depth,
                    });
                    work.push(Task::Exit(nodes.len() - 1));
                    work.extend(
                        self.a
                            .rhs(rule)
                            .iter()
                            .rev()
                            .map(|&c| Task::Enter(c, depth + 1)),
                    );
                }
                Task::Exit(n) => nodes[n].end = tokens.len(),
            }
        }
        Expansion { tokens, nodes }
    }

    /// The ways to write one node otherwise (module docs), cheapest first,
    /// at most `limit`.
    fn rewrites(&self, e: &Expansion, limit: usize) -> Vec<Rewrite> {
        let mut out = Vec::new();
        let cost = |tokens: &[SymbolKind]| u64::from(self.y.cost_of(tokens));
        let total = cost(&e.tokens);
        // Filter repairs: after an _LA token that lacks its trigger, a node
        // that starts there (possibly an empty one) starts with a trigger.
        let (_, body) = self.r.mode(&e.tokens);
        let offset = e.tokens.len() - body.len();
        for (i, &x) in body.iter().enumerate() {
            let Some(triggers) = self.r.needs(x) else {
                continue;
            };
            if body.get(i + 1).is_some_and(|n| triggers.contains(n)) {
                continue;
            }
            let at = offset + i + 1;
            for (n, node) in e.nodes.iter().enumerate().filter(|(_, n)| n.start == at) {
                for &t in triggers {
                    if let Some(c) = self.starts.cost(&self.y, node.symbol, t) {
                        out.push(Rewrite {
                            class: 0,
                            cost: total - cost(&e.tokens[node.start..node.end]) + u64::from(c),
                            depth: node.depth,
                            node: n,
                            with: t,
                        });
                    }
                }
            }
        }
        for (n, node) in e.nodes.iter().enumerate() {
            for &rule in self.a.rules_of(node.symbol) {
                if rule != node.rule {
                    out.push(Rewrite {
                        class: 1,
                        cost: total - cost(&e.tokens[node.start..node.end])
                            + u64::from(self.y.cost_of(self.a.rhs(rule))),
                        depth: node.depth,
                        node: n,
                        with: rule,
                    });
                }
            }
        }
        out.sort_unstable();
        out.truncate(limit);
        out
    }

    /// The tokens of an expansion with one node rewritten.
    fn apply(&self, e: &Expansion, w: Rewrite) -> Option<Vec<SymbolKind>> {
        let node = e.nodes.get(w.node)?;
        let mut tokens = e.tokens[..node.start].to_vec();
        if w.class == 0 {
            if !self
                .starts
                .push(self.a, &self.y, node.symbol, w.with, &mut tokens)
            {
                return None;
            }
        } else {
            self.y.push_all(self.a.rhs(w.with), &mut tokens);
        }
        tokens.extend_from_slice(&e.tokens[node.end..]);
        Some(tokens)
    }

    /// The first of the plans, then of their rewrites (at most
    /// `alternatives` per plan), that `check` calls good. Every plan is
    /// tried as it is before any is rewritten, so the shortest working
    /// plan wins.
    fn realize(
        &self,
        plans: &[Vec<SymbolKind>],
        alternatives: usize,
        out: &mut Generated,
        check: &dyn Fn(&[SymbolKind]) -> Check,
    ) -> Result<Vec<SymbolKind>, Miss> {
        let mut miss = Miss::NoPlan;
        let mut note = |c: Check, out: &mut Generated| {
            if c == Check::Filter {
                out.filtered += 1;
                miss = Miss::Filter;
            }
        };
        let expansions: Vec<Expansion> = plans.iter().map(|p| self.expand(p)).collect();
        for e in &expansions {
            match check(&e.tokens) {
                Check::Good => return Ok(e.tokens.clone()),
                c => note(c, out),
            }
        }
        let mut tried = BTreeSet::new();
        for e in &expansions {
            for w in self.rewrites(e, alternatives) {
                let Some(tokens) = self.apply(e, w) else {
                    continue;
                };
                if !tried.insert(tokens.clone()) {
                    continue;
                }
                match check(&tokens) {
                    Check::Good => {
                        out.perturbed += 1;
                        return Ok(tokens);
                    }
                    c => note(c, out),
                }
            }
        }
        Err(miss)
    }

    /// For every rule, the plans that reduce it in some state, shortest
    /// first.
    fn rule_candidates(&self) -> Candidates {
        let mut out = Candidates::new();
        for state in 0..self.a.nstates() {
            let mut rules: BTreeSet<RuleId> = self
                .a
                .row(state)
                .iter()
                .filter_map(|e| match e.1 {
                    Act::Reduce(rule) => Some(rule),
                    _ => None,
                })
                .collect();
            if self.a.defact(state) != 0 {
                rules.insert(self.a.defact(state));
            }
            for rule in rules {
                if let Some(plan) = self.plan_reduction(state, rule) {
                    out.entry(rule)
                        .or_default()
                        .push((self.y.cost_of(&plan), state, plan));
                }
            }
        }
        for list in out.values_mut() {
            list.sort();
        }
        out
    }

    /// `path(state)` plus the completion of the planned stack after
    /// reducing `rule` in `state`.
    fn plan_reduction(&self, state: StateId, rule: RuleId) -> Option<Vec<SymbolKind>> {
        let (mut stack, mut symbols) = self.paths.path(state)?;
        let len = self.a.rhs(rule).len();
        if len >= stack.len() {
            return None;
        }
        stack.truncate(stack.len() - len);
        let target = self.a.goto(*stack.last()?, self.a.lhs(rule))?;
        stack.push(target);
        symbols.extend(complete(self.a, &self.y, &stack)?);
        Some(symbols)
    }

    fn check_rule(&self, rule: RuleId, tokens: &[SymbolKind]) -> Check {
        let mut m = Machine::new(self.a);
        if !m.run(tokens) || !m.reductions.contains(&rule) {
            Check::Fails
        } else if !self.r.filter_ok(tokens, None) {
            Check::Filter
        } else {
            Check::Good
        }
    }

    fn for_rule(&self, rule: RuleId, candidates: &Candidates, out: &mut Generated) -> Outcome {
        let list = candidates.get(&rule).ok_or((Miss::NeverReduced, None))?;
        let plans: Vec<Vec<SymbolKind>> = list.iter().map(|c| c.2.clone()).collect();
        match self.realize(&plans, ALTERNATIVES, out, &|t| self.check_rule(rule, t)) {
            Ok(tokens) => self
                .sentence(Target::Rule(rule), tokens, true, None)
                .ok_or((Miss::NoPlan, None)),
            Err(miss) => {
                let rejected = list
                    .iter()
                    .find_map(|&(_, state, _)| self.rejected_reduction(state, rule));
                let miss = if rejected.is_some() {
                    Miss::OnlyRejected
                } else {
                    miss
                };
                Err((miss, rejected))
            }
        }
    }

    /// The last resort for a rule: reach `state`, then try each lookahead
    /// in turn and keep the first sentence that reduces the rule, whatever
    /// happens after.
    fn rejected_reduction(&self, state: StateId, rule: RuleId) -> Option<Sentence> {
        let (_, symbols) = self.paths.path(state)?;
        let prefix = self.expand(&symbols).tokens;
        let mut m = Machine::new(self.a);
        for &x in &prefix {
            if m.feed(x) != Step::Shifted {
                return None;
            }
        }
        for t in 1..self.a.ntokens() {
            if self.r.text(t).is_none() {
                continue;
            }
            let mut tokens = prefix.clone();
            tokens.push(t);
            let mut probe = m.clone();
            let before = probe.reductions.len();
            probe.feed(t);
            if !probe.reductions[before..].contains(&rule) || !self.r.filter_ok(&tokens, None) {
                continue;
            }
            let accept = Machine::new(self.a).run(&tokens);
            return self.sentence(Target::Rule(rule), tokens, accept, None);
        }
        None
    }

    /// The (state, lookahead) targets, in state order: each explicit entry,
    /// each terminal an item could shift but the row does not, and the
    /// default reduction.
    pub fn action_targets(&self) -> Vec<Target> {
        let a = self.a;
        let mut out = Vec::new();
        for state in 0..a.nstates() {
            if !a.reached(state) || state == a.final_state() {
                continue;
            }
            if a.consistent(state) {
                out.push(Target::Action(state, None));
                continue;
            }
            let mut lookaheads: BTreeSet<SymbolKind> = a.row(state).iter().map(|e| e.0).collect();
            for item in a.closure(state) {
                if let Some(&t) = a.rhs(item.rule).get(usize::from(item.dot)) {
                    if a.is_terminal(t) {
                        lookaheads.insert(t);
                    }
                }
            }
            out.extend(
                lookaheads
                    .into_iter()
                    .map(|t| Target::Action(state, Some(t))),
            );
            if a.defact(state) != 0 {
                out.push(Target::Action(state, None));
            }
        }
        out
    }

    /// The action targets that a file of `cargo xtask automaton-diff
    /// --states` names (decision D94): `#` comments, one of them `# gram.y
    /// sha256 HEX`, the gram.y whose state numbers the file gives, which
    /// must be the build's and come before the states; then a line per
    /// state, three columns apart by tabs: the state, its lookaheads by
    /// Bison's names (`$default`: the default reduction; `*`, or nothing:
    /// every target of the state), and a comment. A lookahead the state
    /// has no target for is an error, since the file then describes other
    /// tables.
    pub fn targets_of_file(&self, text: &str, gram_y_sha256: &str) -> Result<Vec<Target>, String> {
        let a = self.a;
        let all = self.action_targets();
        let check = |hash: &Option<String>| match hash {
            Some(h) if h == gram_y_sha256 => Ok(()),
            Some(h) => Err(format!(
                "the file gives the states of a gram.y whose sha256 is {h}, and this build's \
                 tables come from {gram_y_sha256}"
            )),
            None => Err("the file has no `# gram.y sha256` line before its states".to_owned()),
        };
        let mut hash = None;
        let mut checked = false;
        let mut out = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let at = |why: String| format!("line {}: {why}", n + 1);
            if let Some(comment) = line.strip_prefix('#') {
                if let Some(h) = comment.trim().strip_prefix("gram.y sha256 ") {
                    hash = Some(h.trim().to_owned());
                }
                continue;
            }
            if line.trim().is_empty() {
                continue;
            }
            if !checked {
                check(&hash)?;
                checked = true;
            }
            let mut columns = line.split('\t');
            let state: StateId = columns
                .next()
                .and_then(|c| c.trim().parse().ok())
                .filter(|&s| s < a.nstates())
                .ok_or_else(|| at(format!("not a state of these tables: {line:?}")))?;
            let lookaheads = columns.next().unwrap_or("*").trim();
            let of_state = all
                .iter()
                .filter(|t| matches!(t, Target::Action(s, _) if *s == state));
            if lookaheads == "*" {
                out.extend(of_state);
                continue;
            }
            for name in lookaheads.split_whitespace() {
                let lookahead = match name {
                    "$default" => None,
                    // Bison's report says `$end` for the symbol that
                    // `yytname` calls "end of file".
                    "$end" => Some(0),
                    _ => Some(
                        a.symbol(name)
                            .filter(|&k| a.is_terminal(k))
                            .ok_or_else(|| at(format!("no terminal {name:?}")))?,
                    ),
                };
                let target = Target::Action(state, lookahead);
                if !of_state.clone().any(|t| *t == target) {
                    return Err(at(format!("state {state} has no action on {name}")));
                }
                out.push(target);
            }
        }
        check(&hash)?;
        Ok(out)
    }

    /// A sentence for each of `targets`, (state, lookahead) actions: the
    /// actions set made for some states only, without the rules that its
    /// actions miss and the variants.
    pub fn action_sentences(&self, targets: &[Target]) -> Generated {
        let mut out = Generated::default();
        let mut covered = vec![false; usize::from(self.a.nrules()) + 1];
        for &target in targets {
            let outcome = self.for_action(target, &mut out);
            self.keep(target, outcome, &mut out, &mut covered);
        }
        dedup(&mut out.sentences);
        out
    }

    /// Whether the replay of `tokens` makes `state` decide with
    /// `lookahead` (`None`: take its default reduction).
    fn decides(&self, m: &Machine<'_>, state: StateId, lookahead: Option<SymbolKind>) -> bool {
        m.decisions.iter().any(|&(s, la)| {
            s == state
                && match (lookahead, la) {
                    (Some(t), Some(l)) => t == l,
                    (Some(_), None) => false,
                    (None, None) => true,
                    (None, Some(l)) => self.a.action_entry(state, l).is_none(),
                }
        })
    }

    /// [`Self::check_action`] for a target, for the tests.
    #[cfg(test)]
    fn check_action_target(&self, target: Target, tokens: &[SymbolKind]) -> Check {
        match target {
            Target::Action(state, lookahead) => self.check_action(state, lookahead, tokens),
            _ => Check::Fails,
        }
    }

    /// Whether the replay of `tokens` does what an action target asks:
    /// decide in `state` with `lookahead`, then accept, or, for an error
    /// entry, reject right there.
    fn check_action(
        &self,
        state: StateId,
        lookahead: Option<SymbolKind>,
        tokens: &[SymbolKind],
    ) -> Check {
        let mut m = Machine::new(self.a);
        let accepted = m.run(tokens);
        let error = lookahead.and_then(|t| self.a.action_entry(state, t)) == Some(Act::Error);
        let done = if error {
            !accepted && m.decisions.last() == Some(&(state, lookahead))
        } else {
            accepted && self.decides(&m, state, lookahead)
        };
        if !done {
            Check::Fails
        } else if self.r.filter_ok(tokens, None) {
            Check::Good
        } else {
            Check::Filter
        }
    }

    /// A sentence for a (state, lookahead) target. Plans come in stages,
    /// and a stage runs only if the ones before it failed:
    ///
    /// ```text
    /// 0  path(state) t complete(S)        S: the replay's stack after t;
    ///                                     with rewritten nodes
    ///    path(state) complete(reduce)     for the default reduction
    /// 1  path(state) t complete_via(S, i) each kernel item i of S's top
    ///    path(state) u complete(S)        default: each u outside the row
    /// 2  prefix_for(...) t complete(S)    reductions on t: a context in
    ///                                     which t can follow
    /// ```
    ///
    /// If no stage gives a sentence the tables accept, a rejected one that
    /// makes the decision is the last resort (`rejected_action`).
    fn for_action(&self, target: Target, out: &mut Generated) -> Outcome {
        let Target::Action(state, lookahead) = target else {
            return Err((Miss::NoPlan, None));
        };
        if let (Some(t), Some(before)) = (lookahead, self.a.accessing(state)) {
            if self.a.is_terminal(before) && !self.r.can_follow(before, t) {
                return Err((Miss::Unlexable, None));
            }
        }
        let check = |tokens: &[SymbolKind]| self.check_action(state, lookahead, tokens);
        let mut miss = Miss::NoPlan;
        for stage in 0..3 {
            let (plans, alternatives) = match stage {
                0 => (self.action_plans(state, lookahead, false), ALTERNATIVES),
                1 => (self.action_plans(state, lookahead, true), 0),
                _ => (self.context_plans(state, lookahead), 0),
            };
            match self.realize(&plans, alternatives, out, &check) {
                Ok(tokens) => {
                    let accept = Machine::new(self.a).run(&tokens);
                    return self
                        .sentence(target, tokens, accept, None)
                        .ok_or((Miss::NoPlan, None));
                }
                Err(Miss::Filter) => miss = Miss::Filter,
                Err(_) => {}
            }
        }
        match self.rejected_action(state, lookahead) {
            Some(s) => Err((Miss::OnlyRejected, Some(s))),
            None => Err((miss, None)),
        }
    }

    /// Stages 0 and 1 of [`Self::for_action`] (`others` for stage 1).
    fn action_plans(
        &self,
        state: StateId,
        lookahead: Option<SymbolKind>,
        others: bool,
    ) -> Vec<Vec<SymbolKind>> {
        let mut plans = Vec::new();
        let Some((_, path)) = self.paths.path(state) else {
            return plans;
        };
        match (lookahead, others) {
            (Some(t), _) => self.lookahead_plans(&path, state, t, others, &mut plans),
            (None, false) => plans.extend(self.plan_reduction(state, self.a.defact(state))),
            (None, true) => {
                for u in 0..self.a.ntokens() {
                    if self.a.action_entry(state, u).is_none()
                        && (u == 0 || self.r.text(u).is_some())
                    {
                        self.lookahead_plans(&path, state, u, false, &mut plans);
                    }
                }
            }
        }
        plans
    }

    /// Stage 2 of [`Self::for_action`]: for a reduction on `t`, the
    /// cheapest context in which `t` can follow what is reduced.
    fn context_plans(&self, state: StateId, lookahead: Option<SymbolKind>) -> Vec<Vec<SymbolKind>> {
        let mut plans = Vec::new();
        let Some(t) = lookahead else {
            return plans;
        };
        let rule = match self.a.action_entry(state, t) {
            Some(Act::Reduce(rule)) => rule,
            None => self.a.defact(state),
            _ => 0,
        };
        if rule == 0 {
            return plans;
        }
        let first = self.first.get_or_init(|| First::compute(self.a, &self.y));
        let within = self.reaching(state);
        if let Some(prefix) = prefix_for(self.a, &self.y, first, (state, rule, t), &within) {
            self.lookahead_plans(&prefix, state, t, false, &mut plans);
            self.lookahead_plans(&prefix, state, t, true, &mut plans);
        }
        plans
    }

    /// The states from which some path of transitions leads to `state`,
    /// `state` included.
    fn reaching(&self, state: StateId) -> Vec<bool> {
        let incoming = self.incoming.get_or_init(|| {
            let mut incoming = vec![Vec::new(); usize::from(self.a.nstates())];
            for s in 0..self.a.nstates() {
                for &(_, act) in self.a.row(s) {
                    if let Act::Shift(n) = act {
                        incoming[usize::from(n)].push(s);
                    }
                }
                for &(_, n) in self.a.gotos(s) {
                    incoming[usize::from(n)].push(s);
                }
            }
            for list in &mut incoming {
                list.sort_unstable();
                list.dedup();
            }
            incoming
        });
        let mut within = vec![false; incoming.len()];
        within[usize::from(state)] = true;
        let mut work = vec![state];
        while let Some(s) = work.pop() {
            for &p in &incoming[usize::from(s)] {
                if !within[usize::from(p)] {
                    within[usize::from(p)] = true;
                    work.push(p);
                }
            }
        }
        within
    }

    /// Plans that feed `prefix`, then `t`, which `state` must decide on:
    /// if the replay shifts `t`, the cheapest completion after it (with
    /// `others`, each other way to finish the top of the stack instead);
    /// if it rejects `t`, `prefix t`, with the token the filter needs
    /// after an `_LA` token; if `t` is the end and it accepts, `prefix`.
    fn lookahead_plans(
        &self,
        prefix: &[SymbolKind],
        state: StateId,
        t: SymbolKind,
        others: bool,
        plans: &mut Vec<Vec<SymbolKind>>,
    ) {
        let mut m = Machine::new(self.a);
        for x in self.expand(prefix).tokens {
            if m.feed(x) != Step::Shifted {
                return;
            }
        }
        let before = m.decisions.len();
        let step = m.feed(t);
        if !m.decisions[before..].contains(&(state, Some(t))) {
            return;
        }
        let mut plan = prefix.to_vec();
        match step {
            Step::Accepted if !others => plans.push(plan),
            Step::Rejected if !others => {
                if t != 0 {
                    plan.push(t);
                    if let Some(&trigger) = self.r.needs(t).and_then(|ts| ts.first()) {
                        plan.push(trigger);
                    }
                }
                plans.push(plan);
            }
            Step::Shifted => {
                plan.push(t);
                let stack = m.stack();
                if !others {
                    if let Some(rest) = complete(self.a, &self.y, stack) {
                        plan.extend(rest);
                        plans.push(plan);
                    }
                    return;
                }
                let Some(&top) = stack.last() else {
                    return;
                };
                for &item in self.a.kernel(top) {
                    if let Some(rest) = complete_via(self.a, &self.y, stack, item) {
                        let mut p = plan.clone();
                        p.extend(rest);
                        plans.push(p);
                    }
                }
            }
            _ => {}
        }
    }

    /// The last resort for an action target: `path(state)`, then a
    /// lookahead that makes `state` decide as asked (and the token the
    /// filter needs after an `_LA` token), whatever happens after.
    fn rejected_action(&self, state: StateId, lookahead: Option<SymbolKind>) -> Option<Sentence> {
        let (_, path) = self.paths.path(state)?;
        let prefix = self.expand(&path).tokens;
        let candidates: Vec<SymbolKind> = match lookahead {
            Some(t) => vec![t],
            None => (1..self.a.ntokens())
                .filter(|&u| self.a.action_entry(state, u).is_none())
                .collect(),
        };
        for t in candidates {
            if t == 0 || self.r.text(t).is_none() {
                continue;
            }
            let mut tokens = prefix.clone();
            tokens.push(t);
            if let Some(&trigger) = self.r.needs(t).and_then(|ts| ts.first()) {
                tokens.push(trigger);
            }
            let mut m = Machine::new(self.a);
            let accepted = m.run(&tokens);
            if !accepted && self.decides(&m, state, lookahead) && self.r.filter_ok(&tokens, None) {
                return self.sentence(Target::Action(state, lookahead), tokens, false, None);
            }
        }
        None
    }

    /// The shortest accepted sentence that has `v`'s token at a place where
    /// the variant spelling survives the filter, rewritten with it.
    fn for_variant(&self, v: Variant, sentences: &[Sentence]) -> Option<Sentence> {
        let token = self.r.variant_token(self.a, v)?;
        let mut best: Option<(usize, usize, usize)> = None;
        for (n, s) in sentences.iter().enumerate() {
            if !s.accept || s.variant.is_some() {
                continue;
            }
            let (_, body) = self.r.mode(&s.tokens);
            let Some(at) = body
                .iter()
                .enumerate()
                .position(|(i, &x)| x == token && self.r.filter_ok(&s.tokens, Some((i, v))))
            else {
                continue;
            };
            if best.is_none_or(|(len, _, _)| s.tokens.len() < len) {
                best = Some((s.tokens.len(), n, at));
            }
        }
        let (_, n, at) = best?;
        let s = &sentences[n];
        self.sentence(Target::Variant(v), s.tokens.clone(), true, Some((at, v)))
    }

    /// The cycles of one or two transitions, each from the state with the
    /// cheapest path, and for each that nests, the two sentences around
    /// the depth limit (module docs of `sentences`, `Set::Depth`).
    fn depth_sentences(&self) -> Vec<Sentence> {
        let a = self.a;
        // The transitions (state, target) by their symbol, which is the
        // target's accessing symbol. `$end` and empty yields cannot repeat.
        let mut edges: BTreeMap<(StateId, StateId), SymbolKind> = BTreeMap::new();
        for s in (0..a.nstates()).filter(|&s| self.paths.dist(s).is_some()) {
            let shifts = a.row(s).iter().filter_map(|&(t, act)| match act {
                Act::Shift(n) => Some((t, n)),
                _ => None,
            });
            for (x, n) in shifts.chain(a.gotos(s).iter().copied()) {
                if x == 0 || self.y.cost(x) == 0 || (a.is_terminal(x) && self.r.text(x).is_none()) {
                    continue;
                }
                edges.insert((s, n), x);
            }
        }
        // One state per cycle, the one with the cheapest path.
        let mut cycles: BTreeMap<Vec<SymbolKind>, (u32, StateId)> = BTreeMap::new();
        for (&(s, n), &x) in &edges {
            let cycle = if s == n {
                vec![x]
            } else if let Some(&back) = edges.get(&(n, s)) {
                vec![x, back]
            } else {
                continue;
            };
            let Some(dist) = self.paths.dist(s) else {
                continue;
            };
            let slot = cycles.entry(cycle).or_insert((dist, s));
            if (dist, s) < *slot {
                *slot = (dist, s);
            }
        }
        let mut order: Vec<(u32, u32, StateId, Vec<SymbolKind>)> = cycles
            .into_iter()
            .map(|(cycle, (dist, s))| (self.y.cost_of(&cycle), dist, s, cycle))
            .collect();
        order.sort();
        let mut out = Vec::new();
        for (_, _, state, cycle) in order {
            if let Some((below, at)) = self.around_the_limit(state, &cycle) {
                out.push(below);
                out.push(at);
            }
        }
        out
    }

    /// `path(state) cycle^n complete(S)` for the `n` at which the stack is
    /// first exhausted, and for `n - 1`, if the replay accepts the latter
    /// and the depth grows with `n`.
    ///
    /// ```text
    /// n:          10    20        ...  n-1          n
    /// max depth:  d10   d20            < YYMAXDEPTH  >= YYMAXDEPTH
    ///             \_slope_/  n = 10 + (YYMAXDEPTH - d10) * 10 / slope, then
    ///                       step by one until n-1 fits and n does not
    /// ```
    ///
    /// Completing a stack 10,000 deep is the slow part (about 20 ms), so a
    /// repetition count is completed only once its prefix fits.
    fn around_the_limit(
        &self,
        state: StateId,
        cycle: &[SymbolKind],
    ) -> Option<(Sentence, Sentence)> {
        let (_, path) = self.paths.path(state)?;
        let pumped = |n: u32| -> Option<Pumped<'a>> {
            let mut symbols = path.clone();
            for _ in 0..n {
                symbols.extend_from_slice(cycle);
            }
            let mut tokens = self.expand(&symbols).tokens;
            let mut m = Machine::new(self.a);
            for &t in &tokens {
                if m.feed(t) != Step::Shifted {
                    // Exhausted (or rejected) before the completion.
                    return m.exhausted.then_some(Pumped {
                        tokens,
                        m,
                        accepted: false,
                    });
                }
            }
            let rest = complete(self.a, &self.y, m.stack())?;
            tokens.extend(self.expand(&rest).tokens);
            let mut m = Machine::new(self.a);
            let accepted = m.run(&tokens);
            Some(Pumped {
                tokens,
                m,
                accepted,
            })
        };
        let filtered = |p: &Pumped<'_>| self.r.filter_ok(&p.tokens, None);
        // A cycle through a token only the filter makes (`NOT_LA NOT_LA`)
        // has no text.
        let p10 = pumped(10)?;
        if !filtered(&p10) {
            return None;
        }
        let d10 = p10.m.max_depth;
        let slope = pumped(20)?.m.max_depth.checked_sub(d10)?;
        if slope < 10 {
            return None;
        }
        let missing = YYMAXDEPTH.saturating_sub(d10) * 10;
        let mut n = 10 + u32::try_from(missing.div_ceil(slope)).ok()?;
        let mut at = pumped(n)?;
        let mut tries = 0;
        let below = loop {
            tries += 1;
            if tries > 16 {
                return None;
            }
            if !at.m.exhausted {
                n += 1;
                at = pumped(n)?;
                continue;
            }
            let below = pumped(n.checked_sub(1)?)?;
            if !below.m.exhausted {
                break below;
            }
            n -= 1;
            at = below;
        };
        if !below.accepted || !filtered(&below) || !filtered(&at) {
            return None;
        }
        Some((
            self.sentence(Target::Depth(state, n - 1), below.tokens, true, None)?,
            self.sentence(Target::Depth(state, n), at.tokens, false, None)?,
        ))
    }

    /// [`Set::Errors`], from `states` (every state, for the set) and their
    /// lookaheads (`Generator::lookaheads`): for each state that is reached,
    /// but the final one, the cheapest path to it written out, then each
    /// token (`$end` included) that the tables reject after the reductions
    /// it causes, if the lookahead filter leaves the text's tokens alone.
    /// The token decides which reductions run, and so which state rejects
    /// it. `select x`, for instance, is the cheapest path to `c_expr:
    /// columnref .`, which the tables enter once a token after it has made
    /// them reduce `x` to a column reference. After it:
    ///
    /// ```text
    /// select x )    reduces x to a columnref, and on up to parse_toplevel;
    ///               `$accept: parse_toplevel . $end` rejects ')'
    /// select x :=   reduces x to a func_name;
    ///               `func_application: func_name . '(' ...` rejects ':='
    /// ```
    ///
    /// Two sentences that reduce the same rules in the same order and then
    /// fail in the same state run the same code, but for the token they
    /// fail on, so the set keeps one of them: `select x char` fails as
    /// `select x )` does. Of the tokens that would do after a path, it
    /// keeps the one it has used least so far (the lowest kind among
    /// those), so that every token is the one that fails in some sentence.
    ///
    /// [`Lookaheads`] says which states some input can make reject a
    /// token, and every rejection the replay makes must be one it foresaw.
    /// A state that can reject, but that no sentence makes reject, gets its
    /// path with one node written another way, cheapest first: `drop
    /// database x` writes `opt_with` as nothing, which the tables reduce
    /// only on the `(` that the state after it shifts, while after `drop
    /// database x with` they reduce `opt_with: WITH` on any token, and that
    /// state rejects `)`.
    fn error_sentences(&self, states: &[StateId], la: &Lookaheads) -> (Vec<Sentence>, ErrorCounts) {
        let a = self.a;
        let mut run = ErrorRun {
            counts: ErrorCounts::default(),
            candidates: (0..a.ntokens())
                .filter(|&t| t == 0 || self.r.text(t).is_some())
                .collect(),
            used: vec![0; usize::from(a.ntokens())],
            seen: HashSet::new(),
            rejecting: vec![false; usize::from(a.nstates())],
            sentences: Vec::new(),
        };
        let mut can_reject = Vec::new();
        for &state in states {
            if !a.reached(state) || state == a.final_state() {
                continue;
            }
            if la.of(state).any(|t| a.rejects(state, t)) {
                can_reject.push(state);
            } else if (0..a.ntokens()).any(|t| a.rejects(state, t)) {
                run.counts.cannot_reject += 1;
            }
            let Some((prefix, mut m)) = self.after_path(state) else {
                run.counts.unfollowed += 1;
                continue;
            };
            let classes = self.rejected_after(&prefix, &mut m, la, &mut run, true);
            self.keep_errors(state, &prefix, &m, classes, &mut run);
        }
        for &state in &can_reject {
            if run.rejecting[usize::from(state)] {
                continue;
            }
            let Some((_, path)) = self.paths.path(state) else {
                continue;
            };
            let e = self.expand(&path);
            for w in self.rewrites(&e, ALTERNATIVES) {
                let Some(prefix) = self.apply(&e, w) else {
                    continue;
                };
                let mut m = Machine::new(a);
                if !prefix.iter().all(|&x| m.feed(x) == Step::Shifted) {
                    continue;
                }
                let mut classes = self.rejected_after(&prefix, &mut m, la, &mut run, false);
                classes.retain(|c| c.1 == state);
                if !classes.is_empty() {
                    run.counts.rewritten += 1;
                    self.keep_errors(state, &prefix, &m, classes, &mut run);
                    break;
                }
            }
        }
        run.counts.can_reject = can_reject.len();
        run.counts.missed = can_reject
            .into_iter()
            .filter(|&s| !run.rejecting[usize::from(s)])
            .collect();
        run.counts.rejecting = run.rejecting.iter().filter(|&&r| r).count();
        (run.sentences, run.counts)
    }

    /// The tokens that the tables reject after `prefix`, which `m` has
    /// shifted, grouped by the reductions they cause and the state that
    /// rejects them, each group in kind order. `m` is left as it was.
    /// With `tally`, the pairs are counted in `run.counts`.
    fn rejected_after(
        &self,
        prefix: &[SymbolKind],
        m: &mut Machine<'a>,
        la: &Lookaheads,
        run: &mut ErrorRun,
        tally: bool,
    ) -> Classes {
        let mark = m.mark();
        let base = m.reductions.len();
        // Whether the filter leaves the text alone depends on `t` only from
        // the prefix's last token on.
        let (_, body) = self.r.mode(prefix);
        let head = body.windows(2).all(|w| self.r.stays(w[0], w[1]));
        let mut tail = Vec::with_capacity(3);
        let mut classes: Classes = Vec::new();
        let counts = &mut run.counts;
        for &t in &run.candidates {
            m.rewind(&mark);
            let step = m.feed(t);
            let rejected = step == Step::Rejected && !m.exhausted;
            if tally {
                counts.pairs += 1;
                counts.rejected += usize::from(rejected);
            }
            if !rejected {
                continue;
            }
            let Some(&(at, _)) = m.decisions.last() else {
                continue;
            };
            tail.clear();
            tail.extend(body.last());
            push_ending(&self.r, &mut tail, t);
            let stays = |(i, &x): (usize, &SymbolKind)| {
                self.r.stays(x, tail.get(i + 1).copied().unwrap_or(0))
            };
            if !head || !tail.iter().enumerate().all(stays) {
                if tally {
                    counts.filtered += 1;
                }
                continue;
            }
            if !la.contains(at, t) {
                counts.unforeseen += 1;
            }
            let reduced = &m.reductions[base..];
            match classes.iter_mut().find(|c| c.1 == at && c.0 == reduced) {
                Some(class) => class.2.push(t),
                None => classes.push((reduced.to_vec(), at, vec![t])),
            }
        }
        m.rewind(&mark);
        classes
    }

    /// Keeps one sentence for each class that no kept sentence covers:
    /// `prefix`, which `m` has shifted, then the class's token that the
    /// kept sentences end with least often.
    fn keep_errors(
        &self,
        state: StateId,
        prefix: &[SymbolKind],
        m: &Machine<'_>,
        classes: Classes,
        run: &mut ErrorRun,
    ) {
        for (reduced, at, members) in classes {
            let mut all = m.reductions.clone();
            all.extend(reduced);
            let key = (all, at);
            if run.seen.contains(&key) {
                continue;
            }
            let Some(&t) = members
                .iter()
                .min_by_key(|&&t| (run.used[usize::from(t)], t))
            else {
                continue;
            };
            let mut tokens = prefix.to_vec();
            push_ending(&self.r, &mut tokens, t);
            if let Some(s) = self.sentence(Target::Error(state, t), tokens, false, None) {
                run.seen.insert(key);
                run.used[usize::from(t)] += 1;
                run.rejecting[usize::from(at)] = true;
                run.sentences.push(s);
            }
        }
    }

    /// [`Set::Contexts`]: a sentence for each context that `reach` calls
    /// reachable and no sentence before it reaches, in target order:
    /// triples, then items, then gotos. A sentence reaches the contexts of
    /// the reductions that `Parser::parse` makes, as `pg_parser::coverage`
    /// counts them: up to the first whose action raises an error, which
    /// ends the parse, that one included. A sentence that stops short of
    /// its target stays, for the error, and a repaired one joins it.
    fn context_sentences(&self, reach: &Reach, out: &mut Generated) {
        let mut covered: HashSet<Context> = HashSet::new();
        let targets = reach.targets();
        let order = [2, 0, 1]
            .into_iter()
            .flat_map(|k| targets.iter().filter(move |&t| super::reach::kind(t) == k));
        for &target in order {
            if reach.reachable(&target) != Some(true) || covered.contains(&target) {
                continue;
            }
            let outcome = self.for_context(target, reach.how(&target), out);
            let (sentence, mut miss) = match outcome {
                Ok(s) => (Some(s), None),
                Err((miss, rejected)) => (rejected, Some(miss)),
            };
            if let Some(s) = sentence {
                // What `Parser::parse` reaches counts, as `coverage` counts
                // it: an action may raise an error first.
                let parsed = self.parsed(&s.tokens);
                let reached = self.reached(&s.tokens, parsed);
                let raised = s.accept && !reached.contains(&target);
                covered.extend(reached);
                if raised {
                    out.raised += 1;
                    let repaired = self.repair(target, &s.tokens, parsed).and_then(|tokens| {
                        self.sentence(Target::Context(target), tokens, true, None)
                    });
                    match repaired {
                        Some(r) => {
                            out.repaired += 1;
                            covered.extend(self.reached(&r.tokens, self.parsed(&r.tokens)));
                            out.sentences.push(r);
                        }
                        None => miss = Some(Miss::Raises),
                    }
                }
                out.sentences.push(s);
            }
            if let Some(miss) = miss {
                out.missed.push((Target::Context(target), miss));
            }
        }
    }

    /// The contexts that `Parser::parse` reaches in `tokens`: those of the
    /// reductions it makes ([`Parsed`]), as the tables' replay records
    /// them.
    fn reached(&self, tokens: &[SymbolKind], parsed: Parsed) -> Vec<Context> {
        let mut m = Machine::tracing(self.a);
        m.run(tokens);
        m.contexts_of(parsed.reductions).to_vec()
    }

    /// How far `Parser::parse` gets with `tokens`, written as the renderer
    /// writes them: `run` in pg-parser's lib.rs, with a reducer that
    /// counts.
    fn parsed(&self, tokens: &[SymbolKind]) -> Parsed {
        let Some(sql) = self.r.render(tokens, None) else {
            return Parsed {
                reductions: 0,
                at: None,
            };
        };
        let (mode, body) = self.r.mode(tokens);
        let mut cx = Cx::new(Ast::new(""));
        cx.reset(&sql);
        let lexer = Lexer::new(&sql, LexConfig::default());
        let mut filter = match mode.parse_mode().mode_token() {
            Some(code) => Filter::with_mode_token(lexer, code),
            None => Filter::new(lexer),
        };
        let mut counting = Counting {
            actions: ActionReducer { cx: &mut cx },
            reductions: 0,
        };
        let result =
            driver::parse::<Active, _, _>(&mut Stacks::default(), &mut filter, &mut counting);
        let reductions = counting.reductions;
        let Err(error) = result else {
            return Parsed {
                reductions,
                at: None,
            };
        };
        // The error's position is a byte of the text, in which the
        // renderer writes the tokens one space apart.
        let offset = tokens.len() - body.len();
        let at = error.position.and_then(|position| {
            let position = usize::try_from(position).ok()?;
            let mut start = 0;
            let mut at = None;
            for (i, &t) in body.iter().enumerate() {
                if start > position {
                    break;
                }
                at = Some(offset + i);
                start += self.r.text(t)?.len() + 1;
            }
            at
        });
        Parsed { reductions, at }
    }

    /// How the tables parse `tokens`, as a derivation, its nodes in
    /// preorder; `None` if they reject them.
    pub(super) fn derivation(&self, tokens: &[SymbolKind]) -> Option<Expansion> {
        /// An entry of the replay's stack: a token, by its index, or a
        /// node built so far.
        enum Entry {
            Token(usize),
            Node(usize),
        }
        // The nodes in the order they are reduced, each with its children.
        let mut built: Vec<(Node, Vec<usize>)> = Vec::new();
        let mut stack: Vec<Entry> = Vec::new();
        let mut m = Machine::new(self.a);
        for (i, t) in tokens.iter().copied().chain([0]).enumerate() {
            let done = m.reductions.len();
            let step = m.feed(t);
            for &rule in m.reductions.get(done..).unwrap_or_default() {
                let below = stack.len().checked_sub(self.a.rhs(rule).len())?;
                let children = stack.split_off(below);
                let span = |e: &Entry| match *e {
                    Entry::Token(k) => (k, k + 1),
                    Entry::Node(n) => (built[n].0.start, built[n].0.end),
                };
                // An empty rule's node starts and ends at the lookahead.
                let start = children.first().map_or(i, |e| span(e).0);
                let end = children.last().map_or(i, |e| span(e).1);
                let kids = children
                    .iter()
                    .filter_map(|e| match *e {
                        Entry::Node(n) => Some(n),
                        Entry::Token(_) => None,
                    })
                    .collect();
                let node = Node {
                    symbol: self.a.lhs(rule),
                    rule,
                    start,
                    end,
                    depth: 0,
                };
                built.push((node, kids));
                stack.push(Entry::Node(built.len() - 1));
            }
            match step {
                Step::Shifted => stack.push(Entry::Token(i)),
                Step::Accepted => break,
                Step::Rejected => return None,
            }
        }
        let mut nodes = Vec::with_capacity(built.len());
        let mut work: Vec<(usize, u32)> = stack
            .iter()
            .rev()
            .filter_map(|e| match *e {
                Entry::Node(n) => Some((n, 0)),
                Entry::Token(_) => None,
            })
            .collect();
        while let Some((n, depth)) = work.pop() {
            let (node, kids) = &built[n];
            nodes.push(Node {
                symbol: node.symbol,
                rule: node.rule,
                start: node.start,
                end: node.end,
                depth,
            });
            work.extend(kids.iter().rev().map(|&k| (k, depth + 1)));
        }
        Some(Expansion {
            tokens: tokens.to_vec(),
            nodes,
        })
    }

    /// The ways to write a node of `e` otherwise, to get past an error at
    /// token `at`, the deepest node first ([`REPAIR_NODES`] of them): the
    /// nodes over the token, those that end right before it (an error at
    /// the lookahead, as `parser_yyerror` raises it) or are empty there,
    /// and those inside the deepest node over it; with `focus`, only those
    /// inside that span of tokens. Each by every other rule of its symbol,
    /// the cheapest first, but one whose action always raises.
    fn repairs(
        &self,
        e: &Expansion,
        at: usize,
        focus: Option<(usize, usize)>,
    ) -> Vec<(usize, RuleId)> {
        // The deepest node over the token, and the end of its subtree in
        // the preorder.
        let deepest = (0..e.nodes.len())
            .filter(|&n| e.nodes[n].start <= at && at < e.nodes[n].end)
            .max_by_key(|&n| e.nodes[n].depth);
        let subtree = deepest.map(|d| {
            let below = |k: &usize| e.nodes[*k].depth <= e.nodes[d].depth;
            d + 1..(d + 1..e.nodes.len()).find(below).unwrap_or(e.nodes.len())
        });
        let inside = |n: usize| subtree.as_ref().is_some_and(|r| r.contains(&n));
        let mut over: Vec<usize> = (0..e.nodes.len())
            .filter(|&n| {
                let node = &e.nodes[n];
                let near = (node.start <= at && at <= node.end) || inside(n);
                near && focus.is_none_or(|(start, end)| start <= node.start && node.end <= end)
            })
            .collect();
        over.sort_by_key(|&n| Reverse(e.nodes[n].depth));
        over.truncate(REPAIR_NODES);
        let mut out = Vec::new();
        for n in over {
            let node = &e.nodes[n];
            let mut rules: Vec<RuleId> = self
                .a
                .rules_of(node.symbol)
                .iter()
                .copied()
                .filter(|&r| r != node.rule && !self.a.raises(r))
                .collect();
            rules.sort_by_key(|&r| (self.y.cost_of(self.a.rhs(r)), r));
            out.extend(rules.into_iter().map(|r| (n, r)));
        }
        out
    }

    /// A sentence on which `Parser::parse` reaches `target`, from `tokens`,
    /// on which the tables reach it but an action raises an error before
    /// the parse does (`parsed`; module docs).
    fn repair(
        &self,
        target: Context,
        tokens: &[SymbolKind],
        parsed: Parsed,
    ) -> Option<Vec<SymbolKind>> {
        let mut budget = REPAIR_PARSES;
        let mut tried: HashSet<Vec<SymbolKind>> = HashSet::new();
        // Sentences to go on from, the fewest rewrites that left the error
        // in place first, then the cheapest: the tokens, the token the
        // error points at, and the tokens that the last of those rewrites
        // wrote, to write again inside.
        let mut work = BinaryHeap::new();
        let mut seq = 0usize;
        work.push((Reverse((0u8, 0u32, seq)), tokens.to_vec(), parsed.at?, None));
        while let Some((Reverse((stalls, _, _)), tokens, at, focus)) = work.pop() {
            let Some(e) = self.derivation(&tokens) else {
                continue;
            };
            for (n, rule) in self.repairs(&e, at, focus) {
                let node = &e.nodes[n];
                let mut next = tokens[..node.start].to_vec();
                self.y.push_all(self.a.rhs(rule), &mut next);
                let wrote = (node.start, next.len());
                next.extend_from_slice(&tokens[node.end..]);
                if !tried.insert(next.clone()) || self.check_context(target, &next) != Check::Good {
                    continue;
                }
                budget = budget.checked_sub(1)?;
                let parsed = self.parsed(&next);
                if self.reached(&next, parsed).contains(&target) {
                    return Some(next);
                }
                let stalls = match parsed.at {
                    Some(to) if to > at => 0,
                    Some(to) if to == at && stalls < REPAIR_STALLS => stalls + 1,
                    _ => continue,
                };
                seq += 1;
                let cost = self.y.cost_of(&next);
                let focus = (stalls > 0).then_some(wrote);
                work.push((Reverse((stalls, cost, seq)), next, parsed.at?, focus));
            }
        }
        None
    }

    /// A sentence the tables accept whose reductions go through `target`,
    /// from the plans of `how` (what [`Reach`] says can reach it).
    fn for_context(&self, target: Context, how: &[u16], out: &mut Generated) -> Outcome {
        // What reduces the rule, from which state, at which position.
        let reductions: Vec<(StateId, RuleId, u16, Option<RuleId>)> = match target {
            Context::Item(state, rule, dot) => vec![(state, rule, dot, None)],
            Context::Goto(state, _) => how.iter().map(|&rule| (state, rule, 0, None)).collect(),
            Context::Triple(rule, dot, child) => {
                let mut states = how.to_vec();
                states.sort_by_key(|&s| (self.paths.dist(s), s));
                states.truncate(WITNESSES);
                states
                    .into_iter()
                    .map(|s| (s, rule, dot, Some(child)))
                    .collect()
            }
        };
        let check = |tokens: &[SymbolKind]| self.check_context(target, tokens);
        let mut plans: Vec<Vec<SymbolKind>> = reductions
            .iter()
            .filter_map(|&(s, rule, dot, child)| self.plan_from(s, rule, dot, child))
            .collect();
        plans.sort_by_cached_key(|p| (self.y.cost_of(p), p.clone()));
        plans.dedup();
        let mut found = self.realize(&plans, ALTERNATIVES, out, &check);
        if found.is_err() {
            found = self.restart(&plans, out, &check).ok_or(Miss::NoPlan);
        }
        if found.is_err() {
            // The completion may start with a token on which the state
            // that completes the rule does something else: choose the
            // token.
            let mut chosen: Vec<Vec<SymbolKind>> = reductions
                .iter()
                .filter(|r| r.3.is_none())
                .flat_map(|&(s, rule, dot, _)| self.item_plans(s, rule, dot))
                .collect();
            chosen.sort_by_cached_key(|p| (self.y.cost_of(p), p.clone()));
            chosen.dedup();
            found = self.realize(&chosen, ALTERNATIVES, out, &check);
            plans.extend(chosen);
        }
        let miss = match found {
            Ok(tokens) => {
                return self
                    .sentence(Target::Context(target), tokens, true, None)
                    .ok_or((Miss::NoPlan, None));
            }
            Err(miss) => miss,
        };
        match self.rejected_context(target, &plans) {
            Some(tokens) => {
                let accept = Machine::new(self.a).run(&tokens);
                let s = self.sentence(Target::Context(target), tokens, accept, None);
                match s {
                    Some(s) if s.accept => Ok(s),
                    s => Err((Miss::OnlyRejected, s)),
                }
            }
            None => Err((miss, None)),
        }
    }

    /// Plans in which the state that completes `rule`, from `state` at
    /// `dot`, reduces it on a token chosen for that: `path(state)`, the
    /// rest of the rule, then each token on which that state reduces the
    /// rule and the tables then go on with ([`LOOKAHEADS`] of them, the
    /// cheapest first), and the cheapest completion after it
    /// (`lookahead_plans`). After `select ( ( select
    /// )`, the cheapest completion closes the bracket, on which the
    /// state shifts, for `select_with_parens: '(' select_with_parens .
    /// ')'`; `select ( ( select ) + $1 )` reduces `c_expr:
    /// select_with_parens` there.
    fn item_plans(&self, state: StateId, rule: RuleId, dot: u16) -> Vec<Vec<SymbolKind>> {
        let mut plans = Vec::new();
        let Some((_, mut prefix)) = self.paths.path(state) else {
            return plans;
        };
        let rest = self.a.rhs(rule).get(usize::from(dot)..).unwrap_or_default();
        let mut at = state;
        for &x in rest {
            let next = if self.a.is_terminal(x) {
                match self.a.action_entry(at, x) {
                    Some(Act::Shift(next)) => Some(next),
                    _ => None,
                }
            } else {
                self.a.goto(at, x)
            };
            let Some(next) = next else {
                return plans;
            };
            at = next;
        }
        prefix.extend_from_slice(rest);
        let decides = |t: SymbolKind| match self.a.action_entry(at, t) {
            Some(Act::Reduce(r)) => r,
            Some(_) => 0,
            None => self.a.defact(at),
        };
        let mut tokens: Vec<SymbolKind> = (0..self.a.ntokens())
            .filter(|&t| (t == 0 || self.r.text(t).is_some()) && decides(t) == rule)
            .collect();
        tokens.sort_by_key(|&t| (self.y.cost(t), t));
        let mut m = Machine::new(self.a);
        if !self
            .expand(&prefix)
            .tokens
            .iter()
            .all(|&x| m.feed(x) == Step::Shifted)
        {
            return plans;
        }
        // Only a token the tables go on with can end in an accepted plan.
        for t in tokens {
            if plans.len() >= LOOKAHEADS {
                break;
            }
            if m.clone().feed(t) != Step::Rejected {
                self.lookahead_plans(&prefix, at, t, false, &mut plans);
            }
        }
        plans
    }

    /// The last way [`Set::Contexts`] makes a plan work: one plan symbol
    /// written to start with another token. Where the symbol starts, the
    /// tokens it can start with fall into groups by what the tables do
    /// before they shift one (which rules they reduce, or whether they
    /// reject it), and the cheapest yield of each group is tried. So
    /// `select $1 + $1 Op any ( select )`, whose `Op` binds less tightly
    /// than `+`, becomes `select $1 + $1 * any ( select )`, where the
    /// `subquery_Op` is the right operand's.
    fn restart(
        &self,
        plans: &[Vec<SymbolKind>],
        out: &mut Generated,
        check: &dyn Fn(&[SymbolKind]) -> Check,
    ) -> Option<Vec<SymbolKind>> {
        let starts = self.every_start.get_or_init(|| {
            let written: Vec<SymbolKind> = (1..self.a.ntokens())
                .filter(|&t| self.r.text(t).is_some())
                .collect();
            StartYields::compute(self.a, &self.y, &written)
        });
        let mut tried = BTreeSet::new();
        for plan in plans {
            let e = self.expand(plan);
            for node in e.nodes.iter().filter(|n| n.depth == 0) {
                let before = e.tokens.get(..node.start)?;
                let mut m = Machine::new(self.a);
                if !before.iter().all(|&x| m.feed(x) == Step::Shifted) {
                    continue;
                }
                let mut options: Vec<(u32, SymbolKind)> = (1..self.a.ntokens())
                    .filter_map(|t| Some((starts.cost(&self.y, node.symbol, t)?, t)))
                    .collect();
                options.sort_unstable();
                let mut groups = HashSet::new();
                for (_, t) in options {
                    let mut probe = m.clone();
                    let reduced = probe.reductions.len();
                    let shifted = probe.feed(t) == Step::Shifted;
                    let group = (probe.reductions.get(reduced..)?.to_vec(), shifted);
                    if !groups.insert(group) {
                        continue;
                    }
                    let mut tokens = before.to_vec();
                    if !starts.push(self.a, &self.y, node.symbol, t, &mut tokens) {
                        continue;
                    }
                    tokens.extend_from_slice(e.tokens.get(node.end..)?);
                    if !tried.insert(tokens.clone()) {
                        continue;
                    }
                    match check(&tokens) {
                        Check::Good => {
                            out.perturbed += 1;
                            return Some(tokens);
                        }
                        Check::Filter => out.filtered += 1,
                        Check::Fails => {}
                    }
                }
            }
        }
        None
    }

    /// For a target that no accepted sentence reaches: a plan cut after
    /// the first token that the filter would rewrite, then a token after
    /// which it does not, such that the tables reach the target before
    /// they reject the statement, as `pg_parser::coverage` counts it.
    /// `create role x with time`: `with` is a `WITH_LA` before `TIME`, and
    /// the tables reduce `opt_with: WITH_LA` and the `CreateRoleStmt`
    /// around it before `TIME` is an error.
    fn rejected_context(
        &self,
        target: Context,
        plans: &[Vec<SymbolKind>],
    ) -> Option<Vec<SymbolKind>> {
        for plan in plans {
            let tokens = self.expand(plan).tokens;
            let (_, body) = self.r.mode(&tokens);
            let offset = tokens.len() - body.len();
            let Some(cut) = (0..body.len())
                .find(|&i| !self.r.stays(body[i], body.get(i + 1).copied().unwrap_or(0)))
            else {
                continue;
            };
            let prefix = tokens.get(..offset + cut + 1)?;
            for t in 1..self.a.ntokens() {
                let mut tokens = prefix.to_vec();
                tokens.push(t);
                if !self.r.filter_ok(&tokens, None) {
                    continue;
                }
                let mut m = Machine::tracing(self.a);
                m.run(&tokens);
                if m.contexts.as_ref().is_some_and(|c| c.contains(&target)) {
                    return Some(tokens);
                }
            }
        }
        None
    }

    /// `path(state)`, then the rest of `rule` from `dot`, then the cheapest
    /// completion of the stack after reducing `rule`. The rule must be at
    /// `dot` in the state's closure, so that the path's last `dot` symbols
    /// are the rule's first. With `child`, its right-hand side stands for
    /// the symbol at `dot`.
    fn plan_from(
        &self,
        state: StateId,
        rule: RuleId,
        dot: u16,
        child: Option<RuleId>,
    ) -> Option<Vec<SymbolKind>> {
        let (mut stack, mut symbols) = self.paths.path(state)?;
        let dot = usize::from(dot);
        if dot >= stack.len() {
            return None;
        }
        stack.truncate(stack.len() - dot);
        let rest = self.a.rhs(rule).get(dot..)?;
        match child {
            Some(child) => {
                symbols.extend_from_slice(self.a.rhs(child));
                symbols.extend_from_slice(rest.get(1..)?);
            }
            None => symbols.extend_from_slice(rest),
        }
        let below = *stack.last()?;
        stack.push(self.a.goto(below, self.a.lhs(rule))?);
        symbols.extend(complete(self.a, &self.y, &stack)?);
        Some(symbols)
    }

    /// Whether the tables accept `tokens` through `target`, and the filter
    /// leaves them alone.
    fn check_context(&self, target: Context, tokens: &[SymbolKind]) -> Check {
        let mut m = Machine::tracing(self.a);
        if !m.run(tokens) || !m.contexts.as_ref().is_some_and(|c| c.contains(&target)) {
            Check::Fails
        } else if !self.r.filter_ok(tokens, None) {
            Check::Filter
        } else {
            Check::Good
        }
    }

    /// Which contexts of the rules the text the renderer writes can reach
    /// (decision D90): with `actions`, in `Parser::parse`, which stops at an
    /// action that always raises; without, in the tables.
    pub fn reach(&self, actions: bool) -> Reach {
        let first = self.first.get_or_init(|| First::compute(self.a, &self.y));
        Reach::compute(self.a, &self.y, first, &self.lookaheads(actions), actions)
    }

    /// What each state can decide on, for the text the renderer writes:
    /// an input starts with any token that has a text, `$end` or a mode
    /// token, and the filter decides what can follow what. With `actions`,
    /// as `Parser::parse` goes, which stops at an action that always
    /// raises.
    fn lookaheads(&self, actions: bool) -> Lookaheads {
        let a = self.a;
        let written = |t: SymbolKind| t == 0 || self.r.text(t).is_some();
        let start: Vec<SymbolKind> = (0..a.ntokens())
            .filter(|&t| written(t) || self.r.mode(&[t]).0 != Mode::Default)
            .collect();
        Lookaheads::compute(
            a,
            &start,
            |prev, next| written(next) && self.r.can_follow(prev, next),
            actions,
        )
    }

    /// The cheapest path to `state` written out, and the replay that has
    /// shifted all of it; `None` if the replay stops before its end.
    fn after_path(&self, state: StateId) -> Option<(Vec<SymbolKind>, Machine<'a>)> {
        let (_, path) = self.paths.path(state)?;
        let prefix = self.expand(&path).tokens;
        let mut m = Machine::new(self.a);
        prefix
            .iter()
            .all(|&x| m.feed(x) == Step::Shifted)
            .then_some((prefix, m))
    }

    fn sentence(
        &self,
        target: Target,
        tokens: Vec<SymbolKind>,
        accept: bool,
        variant: Option<(usize, Variant)>,
    ) -> Option<Sentence> {
        let (mode, _) = self.r.mode(&tokens);
        let sql = self.r.render(&tokens, variant)?;
        Some(Sentence {
            target,
            tokens,
            mode,
            sql,
            accept,
            variant,
        })
    }

    /// The rules the sentences reduce, by the tables.
    pub fn coverage(&self, sentences: &[Sentence]) -> Vec<bool> {
        let mut covered = vec![false; usize::from(self.a.nrules()) + 1];
        for s in sentences {
            self.mark(s, &mut covered);
        }
        covered
    }

    /// How many of `targets` the sentences hit, by the tables, and how
    /// many there are.
    pub fn actions_hit(&self, sentences: &[Sentence], targets: &[Target]) -> (usize, usize) {
        let mut decided: BTreeSet<(StateId, Option<SymbolKind>)> = BTreeSet::new();
        for s in sentences {
            let mut m = Machine::new(self.a);
            m.run(&s.tokens);
            for &(state, la) in &m.decisions {
                decided.insert((state, la));
                // A lookahead outside the row takes the default reduction.
                if la.is_some_and(|l| self.a.action_entry(state, l).is_none()) {
                    decided.insert((state, None));
                }
            }
        }
        let hit = targets
            .iter()
            .filter(|t| matches!(t, Target::Action(s, la) if decided.contains(&(*s, *la))))
            .count();
        (hit, targets.len())
    }
}

/// Appends `t` unless it is `$end`, then the token the filter needs
/// after `t` if `t` is an `_LA` token (`NOT_LA` is the text `not`, and
/// only `BETWEEN`, `IN`, ... after it make the filter return it).
fn push_ending(r: &Renderer, tokens: &mut Vec<SymbolKind>, t: SymbolKind) {
    if t != 0 {
        tokens.push(t);
        if let Some(&trigger) = r.needs(t).and_then(|ts| ts.first()) {
            tokens.push(trigger);
        }
    }
}

/// Keeps the first of sentences with the same text and mode.
pub(super) fn dedup(sentences: &mut Vec<Sentence>) {
    let mut seen = BTreeSet::new();
    sentences.retain(|s| seen.insert((s.mode, s.sql.clone())));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sentences::fixture::{gram_y, rules};
    use pg_grammar_tables::Grammar;

    #[test]
    fn every_rule_of_gram_y_is_reduced() {
        let a = gram_y();
        let g = Generator::new(a).unwrap();
        let out = rules();
        let covered = g.coverage(&out.sentences);
        let missing: Vec<String> = (2..=a.nrules())
            .filter(|&r| !covered[usize::from(r)])
            .map(|r| a.signature(r))
            .collect();
        assert!(missing.is_empty(), "{missing:#?}");
        // `opt_with: WITH_LA` is reduced only on the way to a syntax error.
        let missed: Vec<(String, Miss)> = out
            .missed
            .iter()
            .map(|&(t, miss)| match t {
                Target::Rule(rule) => (a.signature(rule), miss),
                other => (format!("{other:?}"), miss),
            })
            .collect();
        assert_eq!(
            missed,
            [("opt_with: WITH_LA".to_owned(), Miss::OnlyRejected)]
        );
        let rejected: Vec<&str> = out
            .sentences
            .iter()
            .filter(|s| !s.accept)
            .map(|s| s.sql.as_str())
            .collect();
        assert_eq!(rejected, ["alter role x with ordinality"]);
    }

    /// The file that `cargo xtask automaton-diff --states` writes
    /// (decision D94) names targets by state and by Bison's names, and
    /// must name this build's gram.y.
    #[test]
    fn a_states_file_names_action_targets() {
        let a = gram_y();
        let g = Generator::new(a).unwrap();
        let all = g.action_targets();
        let has = |t: Target| all.contains(&t);
        // A state with a default reduction and an entry of its own, and
        // one that shifts the end of the input.
        let (mixed, k) = all
            .iter()
            .find_map(|&t| match t {
                Target::Action(s, Some(k)) if k != 0 && has(Target::Action(s, None)) => {
                    Some((s, k))
                }
                _ => None,
            })
            .unwrap();
        let end = all
            .iter()
            .find_map(|&t| match t {
                Target::Action(s, Some(0)) => Some(s),
                _ => None,
            })
            .unwrap();
        let of = |state: StateId| -> Vec<Target> {
            all.iter()
                .copied()
                .filter(|t| matches!(t, Target::Action(s, _) if *s == state))
                .collect()
        };
        let header = format!("# a comment\n# gram.y sha256 {}\n", Active::GRAM_Y_SHA256);
        let text = format!(
            "{header}{mixed}\t$default {}\tthe kernel\n\n{end}\t$end\n{mixed}\t*\n",
            a.name(k)
        );
        let mut expected = vec![
            Target::Action(mixed, None),
            Target::Action(mixed, Some(k)),
            Target::Action(end, Some(0)),
        ];
        expected.extend(of(mixed));
        let targets = g.targets_of_file(&text, Active::GRAM_Y_SHA256).unwrap();
        assert_eq!(targets, expected);
        let out = g.action_sentences(&targets[..3]);
        assert_eq!(
            g.actions_hit(&out.sentences, &targets[..3]),
            (3, 3),
            "{:#?}",
            out.missed
        );

        let fails = |text: &str| g.targets_of_file(text, Active::GRAM_Y_SHA256).unwrap_err();
        assert!(fails(&format!("{mixed}\t*\n")).contains("no `# gram.y sha256` line"));
        assert!(fails("# no states\n").contains("no `# gram.y sha256` line"));
        // The hash comes first: another gram.y's states are not read.
        assert!(
            fails(&format!("# gram.y sha256 0123\n{}\t*\n", a.nstates()))
                .contains("whose sha256 is 0123")
        );
        let unknown = [
            format!("{}\t*", a.nstates()),
            format!("{mixed}\tNO_SUCH_TOKEN"),
            format!("{mixed}\tstmt"),
        ];
        for line in unknown {
            assert!(
                fails(&format!("{header}{line}\n")).starts_with("line 3: "),
                "{line}"
            );
        }
        // A terminal that the state rejects has no target.
        let rejected = (1..a.ntokens())
            .find(|&t| !has(Target::Action(end, Some(t))))
            .unwrap();
        let line = format!("{header}{end}\t{}\n", a.name(rejected));
        assert!(
            fails(&line).contains(&format!("state {end} has no action on")),
            "{line}"
        );
    }

    /// One action target for each way [`Generator::for_action`] can end.
    #[test]
    fn action_targets_end_as_they_must() {
        let a = gram_y();
        let g = Generator::new(a).unwrap();
        let k = |name: &str| a.symbol(name).unwrap();
        // The decisions made on `last` after `before`.
        let decisions = |before: &[&str], last: &str| {
            let mut m = Machine::new(a);
            for &t in before {
                assert_eq!(m.feed(k(t)), Step::Shifted, "{t}");
            }
            let n = m.decisions.len();
            m.feed(k(last));
            m.decisions[n..].to_vec()
        };
        let mut out = Generated::default();
        let mut accepted = |target: Target| match g.for_action(target, &mut out) {
            Ok(s) => {
                assert!(s.accept, "{target:?}: {}", s.sql);
                assert_eq!(g.check_action_target(target, &s.tokens), Check::Good);
                s.sql
            }
            Err((miss, _)) => panic!("{target:?}: {miss:?}"),
        };

        // After `call x` no string can follow `x`; stage 2 finds a context
        // where one can.
        let (state, _) = decisions(&["CALL", "IDENT"], "SCONST")[0];
        let sql = accepted(Target::Action(state, Some(k("SCONST"))));
        assert!(sql.ends_with("x 's'"), "{sql}");

        // `groups unbounded`: the default reduction (UNBOUNDED as a name)
        // needs a lookahead other than PRECEDING or FOLLOWING, which the
        // cheapest completion uses; stage 1 tries the others.
        let mut m = Machine::new(a);
        for t in [
            "SELECT",
            "WINDOW",
            "IDENT",
            "AS",
            "'('",
            "GROUPS",
            "UNBOUNDED",
        ] {
            assert_eq!(m.feed(k(t)), Step::Shifted, "{t}");
        }
        let state = *m.stack().last().unwrap();
        accepted(Target::Action(state, None));

        // After NOT_LA, the filter allows only BETWEEN, IN, LIKE, ILIKE
        // and SIMILAR.
        let (state, _) = decisions(&["SELECT", "NOT_LA"], "BETWEEN")[0];
        assert!(matches!(
            g.for_action(Target::Action(state, Some(k("IDENT"))), &mut out),
            Err((Miss::Unlexable, None))
        ));

        // WITH_LA after `alter role x` can only lead to a syntax error.
        let (state, _) = *decisions(&["ALTER", "ROLE", "IDENT"], "WITH_LA")
            .last()
            .unwrap();
        match g.for_action(Target::Action(state, Some(k("WITH_LA"))), &mut out) {
            Err((Miss::OnlyRejected, Some(s))) => {
                assert!(!s.accept);
                assert_eq!(s.sql, "alter role x with time");
            }
            Err((miss, _)) => panic!("{miss:?}"),
            Ok(s) => panic!("accepted: {}", s.sql),
        }
    }

    /// The cycle `'('` from the state after a leading `(`: as many
    /// parentheses around `select` as the stack holds, then one more. The
    /// oracle gives the same verdicts, the second with "memory exhausted"
    /// (`sentences --set depth --check`).
    #[test]
    fn depth_sentences_straddle_the_limit() {
        let a = gram_y();
        let g = Generator::new(a).unwrap();
        let k = |name: &str| a.symbol(name).unwrap();
        let mut m = Machine::new(a);
        assert_eq!(m.feed(k("'('")), Step::Shifted);
        let state = *m.stack().last().unwrap();
        let (below, at) = g.around_the_limit(state, &[k("'('")]).unwrap();
        assert_eq!(below.target, Target::Depth(state, 9_988));
        assert_eq!(at.target, Target::Depth(state, 9_989));
        assert!(below.accept && !at.accept);
        let wrapped = |n: usize| format!("{}select{}", "( ".repeat(n), " )".repeat(n));
        assert_eq!(below.sql, wrapped(9_989));
        assert_eq!(at.sql, wrapped(9_990));
    }

    #[test]
    fn error_counts_say_what_went_wrong() {
        let mut counts = ErrorCounts::default();
        assert_eq!(counts.problem(), None);
        counts.missed = vec![7, 9];
        assert!(counts.problem().is_some_and(|p| p.ends_with("can: [7, 9]")));
        counts.unforeseen = 1;
        assert!(
            counts
                .problem()
                .is_some_and(|p| p.contains("analysis is wrong"))
        );
    }

    /// The errors set on three states of gram.y, found by their items:
    /// two that no input makes reject ([`Lookaheads`]' docs), and one
    /// that only a path written another way does.
    #[test]
    fn gram_y_error_sentences() {
        let a = gram_y();
        let g = Generator::new(a).expect("a generator for gram.y");
        let state = |signature: &str, dot: u16| -> StateId {
            let found: Vec<StateId> = (0..a.nstates())
                .filter(|&s| {
                    a.kernel(s)
                        .iter()
                        .any(|i| i.dot == dot && a.signature(i.rule) == signature)
                })
                .collect();
            assert_eq!(found.len(), 1, "{signature}");
            found[0]
        };
        let k = |name: &str| a.symbol(name).unwrap();
        let la = g.lookaheads(false);
        let mv = state(
            "CreateMatViewStmt: CREATE OptNoLog MATERIALIZED VIEW create_mv_target AS \
             SelectStmt opt_with_data",
            2,
        );
        assert_eq!(la.of(mv).collect::<Vec<_>>(), [k("MATERIALIZED")]);
        let offset = state(
            "offset_clause: OFFSET select_fetch_first_value row_or_rows",
            2,
        );
        assert_eq!(la.of(offset).collect::<Vec<_>>(), [k("ROW"), k("ROWS")]);
        let (sentences, counts) = g.error_sentences(&[mv, offset], &la);
        assert_eq!((counts.can_reject, counts.cannot_reject), (0, 2));
        let rejects_in = |s: &Sentence| {
            let mut m = Machine::new(a);
            assert!(!m.run(&s.tokens), "{}", s.sql);
            m.decisions.last().map(|d| d.0)
        };
        assert!(
            sentences
                .iter()
                .all(|s| ![Some(mv), Some(offset)].contains(&rejects_in(s)))
        );
        // `drop database x` writes `opt_with` as nothing, which the tables
        // reduce only on the '(' that the state after it shifts.
        let dropdb = state(
            "DropdbStmt: DROP DATABASE name opt_with '(' drop_option_list ')'",
            4,
        );
        let (sentences, counts) = g.error_sentences(&[dropdb], &la);
        assert_eq!(
            (counts.can_reject, counts.rewritten, counts.unforeseen),
            (1, 1, 0)
        );
        assert_eq!(counts.problem(), None);
        let there: Vec<&str> = sentences
            .iter()
            .filter(|s| rejects_in(s) == Some(dropdb))
            .map(|s| s.sql.as_str())
            .collect();
        assert_eq!(there, ["drop database x with"]);
        assert!(
            sentences
                .iter()
                .all(|s| matches!(s.target, Target::Error(at, _) if at == dropdb))
        );
    }
}
