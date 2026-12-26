//! The derivations: the shortest terminal yield of every nonterminal, the
//! shortest path from state 0 to every state, the shortest completion of
//! any stack, and an exact replay of the tables to check the result.
//!
//! "Shortest" counts tokens, with a tie-breaker: each terminal has a cost
//! (see [`Yields::compute`]), and the generator makes a keyword cost a
//! little more than any other token, so that a name is `x` rather than
//! `current_role` and an expression `x` rather than `default`. A rule
//! whose action always raises ([`Automaton::raises`]) costs [`RAISES`]
//! more, so that a yield goes through one only where its nonterminal has
//! no other way: `oper_argtypes` is `( x , x )`, not `( x )`, which
//! raises "missing argument" and would end every statement that names an
//! operator with its argument types.
//!
//! ```text
//! yield(A)    min over rules A: X1..Xn of yield(X1) .. yield(Xn)
//!             (Knuth's generalisation of Dijkstra: a rule is ready once
//!             every nonterminal in it is final, so no choice is circular)
//! path(q)     Dijkstra from state 0: a shift or goto on X costs what
//!             yield(X) costs; the symbols on the way spell a viable prefix
//! complete(S) Dijkstra over stacks: pick a kernel item A: a . b of the top
//!             state, append yield(b), pop |a| states, goto on A; until
//!             `$accept: parse_toplevel . $end`
//! prefix_for  like path(q), but over (state, item, can t follow) so that
//!             a given lookahead t can follow what q reduces
//! lookaheads  what each state can decide on (a fixpoint): after a shift,
//!             any token that can follow; after a goto, the lookaheads of
//!             the reductions that lead to it
//! ```
//!
//! `complete` relies on a property of LR(0) automata: every item of the
//! state reached by a viable prefix is valid for that prefix, so any kernel
//! item of the top state can be finished, whatever path built the stack.
//!
//! What this plans is a sentence of the grammar. Whether the automaton
//! parses it the way it was planned is another matter: precedence
//! resolved 1,455 conflicts in gram.y, some of them (`%nonassoc`) by
//! rejecting sentences the rules derive. So every plan is replayed through
//! the tables ([`Machine`]) before it is used.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use pg_grammar_tables::{RuleId, StateId, SymbolKind};
use pg_parser::driver::YYMAXDEPTH;

use super::automaton::{Act, Automaton, Item};

/// What a rule whose action always raises costs on top of its symbols:
/// more than any yield of gram.y without one.
pub const RAISES: u32 = 1 << 16;

/// The cheapest terminal yield of each nonterminal.
pub struct Yields {
    ntokens: u16,
    /// The cost of each terminal.
    costs: Vec<u32>,
    /// By nonterminal index.
    cost: Vec<u32>,
    rule: Vec<RuleId>,
    /// The yield itself (terminals; `$end` left out).
    text: Vec<Vec<SymbolKind>>,
}

impl Yields {
    /// Knuth's algorithm (module docs), where a yield costs the sum of
    /// `costs[t]` over its terminals `t`, and [`RAISES`] for each rule in
    /// it whose action always raises; `$end` costs nothing whatever
    /// `costs` says. Ties go to the rule that became ready first, then to
    /// the lower rule number.
    pub fn compute(a: &Automaton, costs: &[u32]) -> Result<Yields, String> {
        if costs.len() != usize::from(a.ntokens()) || costs[1..].contains(&0) {
            return Err("every terminal but $end needs a positive cost".into());
        }
        let mut costs = costs.to_vec();
        costs[0] = 0;
        let ntokens = a.ntokens();
        let nnts = a.nnts();
        let nrules = usize::from(a.nrules());
        let mut occurs: Vec<Vec<RuleId>> = vec![Vec::new(); nnts];
        let mut pending = vec![0u32; nrules + 1];
        let mut partial = vec![0u32; nrules + 1];
        let mut heap = BinaryHeap::new();
        for rule in 1..=a.nrules() {
            let r = usize::from(rule);
            for &x in a.rhs(rule) {
                if a.is_terminal(x) {
                    partial[r] += costs[usize::from(x)];
                } else {
                    pending[r] += 1;
                    occurs[usize::from(x - ntokens)].push(rule);
                }
            }
            if a.raises(rule) {
                partial[r] = partial[r].saturating_add(RAISES);
            }
            if pending[r] == 0 {
                heap.push(Reverse((partial[r], rule)));
            }
        }
        let mut cost = vec![u32::MAX; nnts];
        let mut chosen = vec![0; nnts];
        let mut order = Vec::with_capacity(nnts);
        while let Some(Reverse((l, rule))) = heap.pop() {
            let nt = usize::from(a.lhs(rule) - ntokens);
            if cost[nt] != u32::MAX {
                continue;
            }
            cost[nt] = l;
            chosen[nt] = rule;
            order.push(nt);
            for &other in &occurs[nt] {
                let o = usize::from(other);
                partial[o] = partial[o].saturating_add(l);
                pending[o] -= 1;
                if pending[o] == 0 {
                    heap.push(Reverse((partial[o], other)));
                }
            }
        }
        if let Some(nt) = cost.iter().position(|&l| l == u32::MAX) {
            return Err(format!(
                "{} derives no sentence",
                a.name(nt as SymbolKind + ntokens)
            ));
        }
        // Each chosen rule's nonterminals were final before it, so one pass
        // in finalisation order builds every yield from finished parts.
        let mut text: Vec<Vec<SymbolKind>> = vec![Vec::new(); nnts];
        for &nt in &order {
            let mut out = Vec::new();
            for &x in a.rhs(chosen[nt]) {
                if a.is_terminal(x) {
                    if x != 0 {
                        out.push(x);
                    }
                } else {
                    out.extend_from_slice(&text[usize::from(x - ntokens)]);
                }
            }
            text[nt] = out;
        }
        Ok(Yields {
            ntokens,
            costs,
            cost,
            rule: chosen,
            text,
        })
    }

    /// The cost of the cheapest yield of `symbol`; 0 exactly when that
    /// yield is empty.
    pub fn cost(&self, symbol: SymbolKind) -> u32 {
        if symbol < self.ntokens {
            self.costs[usize::from(symbol)]
        } else {
            self.cost[usize::from(symbol - self.ntokens)]
        }
    }

    /// The cost of the cheapest yield of a string of symbols.
    pub fn cost_of(&self, symbols: &[SymbolKind]) -> u32 {
        symbols.iter().map(|&x| self.cost(x)).sum()
    }

    /// The rule that starts the shortest derivation of nonterminal `nt`.
    pub fn rule(&self, nt: SymbolKind) -> RuleId {
        self.rule[usize::from(nt - self.ntokens)]
    }

    /// Appends the shortest yield of `symbol` to `out`.
    pub fn push(&self, symbol: SymbolKind, out: &mut Vec<SymbolKind>) {
        if symbol < self.ntokens {
            if symbol != 0 {
                out.push(symbol);
            }
        } else {
            out.extend_from_slice(&self.text[usize::from(symbol - self.ntokens)]);
        }
    }

    /// Appends the shortest yield of a string of symbols to `out`.
    pub fn push_all(&self, symbols: &[SymbolKind], out: &mut Vec<SymbolKind>) {
        for &x in symbols {
            self.push(x, out);
        }
    }

    /// The symbols that `symbol` can derive with nothing beside them,
    /// `symbol` itself first.
    pub fn alone(&self, a: &Automaton, symbol: SymbolKind) -> Vec<SymbolKind> {
        let mut out = vec![symbol];
        let mut done = 0;
        while let Some(&nt) = out.get(done) {
            done += 1;
            if a.is_terminal(nt) {
                continue;
            }
            for &rule in a.rules_of(nt) {
                let rhs = a.rhs(rule);
                for (i, &x) in rhs.iter().enumerate() {
                    let empty = |(j, &o): (usize, &SymbolKind)| j == i || self.cost(o) == 0;
                    if !out.contains(&x) && rhs.iter().enumerate().all(empty) {
                        out.push(x);
                    }
                }
            }
        }
        out
    }
}

/// For a few terminals `t`, the cheapest yield of each nonterminal that
/// starts with `t`. The lookahead filter needs them: `WITH_LA` exists only
/// before `TIME` or `ORDINALITY`, so what follows it has to start with one
/// of those, whatever its shortest yield starts with.
pub struct StartYields {
    ntokens: u16,
    terminals: Vec<SymbolKind>,
    /// By `(nonterminal index) * terminals.len() + terminal index`: the
    /// cost, the rule, and the position in its right-hand side of the
    /// symbol that starts with the terminal (all symbols before it derive
    /// the empty string).
    best: Vec<Option<(u32, RuleId, u16)>>,
}

impl StartYields {
    /// Relaxes every rule until nothing improves. An entry changes only
    /// when it gets strictly shorter, so the chosen rules never form a
    /// cycle.
    pub fn compute(a: &Automaton, y: &Yields, terminals: &[SymbolKind]) -> StartYields {
        let ntokens = a.ntokens();
        let width = terminals.len();
        let mut best: Vec<Option<(u32, RuleId, u16)>> = vec![None; a.nnts() * width];
        for (ti, &t) in terminals.iter().enumerate() {
            loop {
                let mut changed = false;
                for rule in 2..=a.nrules() {
                    let rhs = a.rhs(rule);
                    let lhs = usize::from(a.lhs(rule) - ntokens);
                    let mut rest = y.cost_of(rhs);
                    for (i, &x) in rhs.iter().enumerate() {
                        rest -= y.cost(x);
                        let head = if x == t {
                            Some(y.cost(t))
                        } else if a.is_terminal(x) {
                            None
                        } else {
                            best[usize::from(x - ntokens) * width + ti].map(|b| b.0)
                        };
                        if let Some(head) = head {
                            let len = head + rest;
                            let slot = &mut best[lhs * width + ti];
                            if slot.is_none_or(|b| len < b.0) {
                                *slot = Some((len, rule, i as u16));
                                changed = true;
                            }
                        }
                        if y.cost(x) != 0 {
                            break;
                        }
                    }
                }
                if !changed {
                    break;
                }
            }
        }
        StartYields {
            ntokens,
            terminals: terminals.to_vec(),
            best,
        }
    }

    fn entry(&self, nt: SymbolKind, t: SymbolKind) -> Option<(u32, RuleId, u16)> {
        let ti = self.terminals.iter().position(|&x| x == t)?;
        let n = usize::from(nt.checked_sub(self.ntokens)?);
        self.best
            .get(n * self.terminals.len() + ti)
            .copied()
            .flatten()
    }

    /// The cost of the cheapest yield of `symbol` that starts with `t`.
    pub fn cost(&self, y: &Yields, symbol: SymbolKind, t: SymbolKind) -> Option<u32> {
        if symbol < self.ntokens {
            return (symbol == t).then(|| y.cost(t));
        }
        self.entry(symbol, t).map(|e| e.0)
    }

    /// Appends the cheapest yield of `symbol` that starts with `t`; false
    /// (and nothing appended) if there is none.
    pub fn push(
        &self,
        a: &Automaton,
        y: &Yields,
        symbol: SymbolKind,
        t: SymbolKind,
        out: &mut Vec<SymbolKind>,
    ) -> bool {
        if self.cost(y, symbol, t).is_none() {
            return false;
        }
        // Work list: a symbol that must start with `t`, or one written as its
        // shortest yield.
        let mut work = vec![(symbol, true)];
        while let Some((x, constrained)) = work.pop() {
            if !constrained {
                y.push(x, out);
            } else if a.is_terminal(x) {
                out.push(x);
            } else {
                let Some((_, rule, at)) = self.entry(x, t) else {
                    return false;
                };
                let rhs = a.rhs(rule);
                let at = usize::from(at);
                // Symbols before `at` derive the empty string; their yield is
                // empty.
                work.extend(rhs[at + 1..].iter().rev().map(|&s| (s, false)));
                work.push((rhs[at], true));
            }
        }
        true
    }
}

/// The cheapest path from state 0 to every state, over shifts and gotos.
pub struct Paths {
    dist: Vec<u32>,
    /// The state before and the symbol in between; `None` for state 0 and
    /// for states no path reaches.
    parent: Vec<Option<(StateId, SymbolKind)>>,
}

impl Paths {
    /// Dijkstra from state 0 (module docs): a transition costs the
    /// cheapest yield of its symbol. Shifts of `$end` are left out: they
    /// lead only to the accepting state.
    pub fn compute(a: &Automaton, y: &Yields) -> Paths {
        let n = usize::from(a.nstates());
        let mut dist = vec![u32::MAX; n];
        let mut parent = vec![None; n];
        let mut heap = BinaryHeap::new();
        dist[0] = 0;
        heap.push(Reverse((0u32, 0 as StateId)));
        while let Some(Reverse((d, state))) = heap.pop() {
            if d > dist[usize::from(state)] {
                continue;
            }
            let shifts = a.row(state).iter().filter_map(|&(t, act)| match act {
                Act::Shift(target) if t != 0 => Some((t, target)),
                _ => None,
            });
            let edges: Vec<(SymbolKind, StateId)> =
                shifts.chain(a.gotos(state).iter().copied()).collect();
            for (symbol, target) in edges {
                let nd = d.saturating_add(y.cost(symbol));
                if nd < dist[usize::from(target)] {
                    dist[usize::from(target)] = nd;
                    parent[usize::from(target)] = Some((state, symbol));
                    heap.push(Reverse((nd, target)));
                }
            }
        }
        Paths { dist, parent }
    }

    /// The cost of the cheapest yield that reaches `state`, if any does.
    pub fn dist(&self, state: StateId) -> Option<u32> {
        self.dist
            .get(usize::from(state))
            .copied()
            .filter(|&d| d != u32::MAX)
    }

    /// The states and symbols of the cheapest path to `state`: `states`
    /// starts with 0 and ends with `state`, and `symbols[i]` leads from
    /// `states[i]` to `states[i + 1]`.
    pub fn path(&self, state: StateId) -> Option<(Vec<StateId>, Vec<SymbolKind>)> {
        self.dist(state)?;
        let mut states = vec![state];
        let mut symbols = Vec::new();
        let mut at = state;
        while let Some((before, symbol)) = self.parent[usize::from(at)] {
            states.push(before);
            symbols.push(symbol);
            at = before;
        }
        states.reverse();
        symbols.reverse();
        Some((states, symbols))
    }
}

/// FIRST sets: the terminals each nonterminal's yields can start with.
pub struct First {
    ntokens: u16,
    /// By nonterminal index, a bit set over terminal kinds.
    sets: Vec<Vec<u64>>,
}

impl First {
    /// The usual fixpoint; a nonterminal is nullable when its cheapest
    /// yield costs nothing.
    pub fn compute(a: &Automaton, y: &Yields) -> First {
        let ntokens = a.ntokens();
        let words = usize::from(ntokens).div_ceil(64);
        let mut sets = vec![vec![0u64; words]; a.nnts()];
        loop {
            let mut changed = false;
            for rule in 2..=a.nrules() {
                let lhs = usize::from(a.lhs(rule) - ntokens);
                for &x in a.rhs(rule) {
                    if a.is_terminal(x) {
                        let (w, bit) = (usize::from(x / 64), 1u64 << (x % 64));
                        if sets[lhs][w] & bit == 0 {
                            sets[lhs][w] |= bit;
                            changed = true;
                        }
                        break;
                    }
                    let from = sets[usize::from(x - ntokens)].clone();
                    for (to, &bits) in sets[lhs].iter_mut().zip(&from) {
                        if bits & !*to != 0 {
                            *to |= bits;
                            changed = true;
                        }
                    }
                    if y.cost(x) != 0 {
                        break;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        First { ntokens, sets }
    }

    /// The terminals that `nt`'s yields can start with, as a set of
    /// [`Lookaheads::words`] words.
    pub fn set(&self, nt: SymbolKind) -> &[u64] {
        &self.sets[usize::from(nt - self.ntokens)]
    }

    /// Whether `t` can come first in what `symbols` derive, followed by
    /// something that `follow` says can start with `t`.
    pub fn starts(&self, y: &Yields, symbols: &[SymbolKind], t: SymbolKind, follow: bool) -> bool {
        for &x in symbols {
            if x < self.ntokens {
                return x == t;
            }
            let set = &self.sets[usize::from(x - self.ntokens)];
            if set[usize::from(t / 64)] & (1 << (t % 64)) != 0 {
                return true;
            }
            if y.cost(x) != 0 {
                return false;
            }
        }
        follow
    }
}

/// The cheapest viable prefix that leaves `state` on top of the stack in
/// a context where `t` can follow the completed item of `rule`.
///
/// `path` gives the cheapest way into a state, but gram.y's states are
/// shared between contexts, and a lookahead that makes a state reduce may
/// be possible in only some of them: after `call x`, no string constant
/// can follow `x`; after `select x`, one can (`select x 's'`). This is a
/// lookahead-sensitive path (Isradisaikul and Myers, "Finding
/// counterexamples from parsing conflicts", PLDI 2015), with the
/// lookahead set cut down to the one bit that matters, whether it holds
/// `t`:
///
/// ```text
/// vertex      (state, item, b)        b: t can follow the item's rule
/// transition  (s, A: a . X c, b)  ->  (goto(s, X), A: a X . c, b)   costs yield(X)
/// production  (s, A: a . B c, b)  ->  (s, B: . w, t in FIRST(c b))  costs nothing
/// start       (0, $accept: . parse_toplevel $end, false)
/// goal        (state, rule's completed item, true)
/// ```
///
/// The transitions on the way spell the prefix. `within` marks the states
/// that can reach `state`; the search stays among them.
pub fn prefix_for(
    a: &Automaton,
    y: &Yields,
    first: &First,
    (state, rule, t): (StateId, RuleId, SymbolKind),
    within: &[bool],
) -> Option<Vec<SymbolKind>> {
    const NONE: SymbolKind = SymbolKind::MAX;
    let key = |s: StateId, r: RuleId, dot: u16, b: bool| {
        (u64::from(s) << 40) | (u64::from(r) << 20) | (u64::from(dot) << 1) | u64::from(b)
    };
    let goal = key(state, rule, a.rhs(rule).len() as u16, true);
    let start = key(0, 1, 0, false);
    // Cost, and the vertex before with the symbol in between (NONE for a
    // production step).
    let mut best: HashMap<u64, (u32, u64, SymbolKind)> = HashMap::new();
    let mut heap = BinaryHeap::new();
    best.insert(start, (0, start, NONE));
    heap.push(Reverse((0u32, start)));
    while let Some(Reverse((cost, k))) = heap.pop() {
        if k == goal {
            let mut symbols = Vec::new();
            let mut at = goal;
            while at != start {
                let &(_, before, symbol) = best.get(&at)?;
                if symbol != NONE {
                    symbols.push(symbol);
                }
                at = before;
            }
            symbols.reverse();
            return Some(symbols);
        }
        if best.get(&k).is_some_and(|e| e.0 < cost) {
            continue;
        }
        let (s, r, dot, b) = (
            (k >> 40) as StateId,
            (k >> 20) as RuleId,
            ((k >> 1) & 0x7ffff) as u16,
            k & 1 == 1,
        );
        let rhs = a.rhs(r);
        let Some(&x) = rhs.get(usize::from(dot)) else {
            continue;
        };
        let mut relax = |next: u64, c: u32, symbol: SymbolKind| {
            if best.get(&next).is_none_or(|e| c < e.0) {
                best.insert(next, (c, k, symbol));
                heap.push(Reverse((c, next)));
            }
        };
        let target = if x == 0 {
            None
        } else if a.is_terminal(x) {
            match a.action_entry(s, x) {
                Some(Act::Shift(n)) => Some(n),
                _ => None,
            }
        } else {
            a.goto(s, x)
        };
        if let Some(n) = target.filter(|&n| within.get(usize::from(n)) == Some(&true)) {
            relax(key(n, r, dot + 1, b), cost.saturating_add(y.cost(x)), x);
        }
        if !a.is_terminal(x) {
            let follow = first.starts(y, &rhs[usize::from(dot) + 1..], t, b);
            for &next in a.rules_of(x) {
                relax(key(s, next, 0, follow), cost, NONE);
            }
        }
    }
    None
}

/// The cheapest way to finish `stack` (states, from state 0 up) into an
/// accepted sentence: the symbols to append, each to be written as its
/// shortest yield. `None` if the items offer no way, which for a stack the
/// automaton can build does not happen.
pub fn complete(a: &Automaton, y: &Yields, stack: &[StateId]) -> Option<Vec<SymbolKind>> {
    complete_from(a, y, stack, None)
}

/// Like [`complete`], but the first step finishes `first`, a kernel item
/// of the top state: another way to finish when the cheapest way is not
/// what the tables do.
pub fn complete_via(
    a: &Automaton,
    y: &Yields,
    stack: &[StateId],
    first: Item,
) -> Option<Vec<SymbolKind>> {
    complete_from(a, y, stack, Some(first))
}

/// A configuration of [`complete_from`]: `stack[..base_len]` with a state
/// pushed on it; `ACCEPT` once `$accept: parse_toplevel . $end` is done.
type Config = (usize, StateId);
const ACCEPT: Config = (usize::MAX, 0);

/// How [`complete_from`] reached a configuration: from which one, by
/// finishing which item (rule and dot).
type Came = (Config, u32, u16);

/// One step of a completion: finish `item` in configuration `config`.
/// Gives the configuration after it, or `None` if the stack is too short
/// or has no goto.
fn finish(a: &Automaton, stack: &[StateId], (base_len, _): Config, item: Item) -> Option<Config> {
    if item.rule == 1 {
        return Some(ACCEPT);
    }
    let dot = usize::from(item.dot);
    if dot == 0 || dot > base_len {
        return None;
    }
    let below = stack[base_len - dot];
    a.goto(below, a.lhs(item.rule))
        .map(|target| (base_len + 1 - dot, target))
}

fn complete_from(
    a: &Automaton,
    y: &Yields,
    stack: &[StateId],
    first: Option<Item>,
) -> Option<Vec<SymbolKind>> {
    let (&top, base) = stack.split_last()?;
    let mut out = Vec::new();
    let mut start = (base.len(), top);
    // A forced first step is taken before the search: the configuration it
    // leads to may be the one it started from (`E: E . '+' E` after `E`).
    if let Some(item) = first {
        if !a.kernel(top).contains(&item) {
            return None;
        }
        out.extend(
            a.rhs(item.rule)[usize::from(item.dot)..]
                .iter()
                .filter(|&&x| x != 0),
        );
        start = finish(a, stack, start, item)?;
        if start == ACCEPT {
            return Some(out);
        }
    }
    let mut best: HashMap<Config, (u32, Option<Came>)> = HashMap::new();
    let mut heap = BinaryHeap::new();
    best.insert(start, (0, None));
    heap.push(Reverse((0u32, start)));
    while let Some(Reverse((cost, config))) = heap.pop() {
        if config == ACCEPT {
            break;
        }
        if best.get(&config).is_some_and(|&(c, _)| c < cost) {
            continue;
        }
        for &item in a.kernel(config.1) {
            let Some(next) = finish(a, stack, config, item) else {
                continue;
            };
            let nc = cost.saturating_add(y.cost_of(&a.rhs(item.rule)[usize::from(item.dot)..]));
            if best.get(&next).is_none_or(|&(c, _)| nc < c) {
                best.insert(next, (nc, Some((config, u32::from(item.rule), item.dot))));
                heap.push(Reverse((nc, next)));
            }
        }
    }
    // Walk back from ACCEPT, then append the rests in the order they were
    // finished.
    let mut steps = Vec::new();
    let mut at = ACCEPT;
    while let Some(&(_, Some((prev, rule, dot)))) = best.get(&at) {
        steps.push((rule as RuleId, dot));
        at = prev;
    }
    if at != start {
        return None;
    }
    for &(rule, dot) in steps.iter().rev() {
        out.extend(a.rhs(rule)[usize::from(dot)..].iter().filter(|&&x| x != 0));
    }
    Some(out)
}

/// For each state, the lookaheads it can decide on, over every input:
/// an over-approximation, so a state that rejects none of its lookaheads
/// rejects no input.
///
/// The tables decide in a state right after they enter it, by a shift or
/// by a goto, and a reduction does not change the lookahead. So, for the
/// lookaheads `L(s, q)` with which the tables enter `s` from the state `q`
/// below it:
///
/// ```text
/// L(0, -)            the tokens an input can start with
/// L(s, q), a shift   every token that can follow s's accessing token
/// L(goto(q, A), q) ⊇ {t in L(p, r) : p reduces A: w on t}, for each q
///                    that reaches r by |w| - 1 transitions (q = p if w is
///                    empty)
/// ```
///
/// After `create`, for example, the tables reduce an `OptNoLog`, empty or
/// `unlogged`, only on `MATERIALIZED`, so the state after it, which has no
/// default reduction, is entered on nothing else, and shifts it.
///
/// Keeping the state below apart matters where states are shared between
/// contexts. The tables enter `select_fetch_first_value: '+' I_or_F_const
/// .` on any token after `fetch first + 1`, but after `offset + 1` only on
/// `ROW` or `ROWS`, the only tokens on which they reduce that `1` to an
/// `I_or_F_const`. So the state after `OFFSET select_fetch_first_value`
/// is entered on nothing else, and shifts both. The states further down
/// the stack are not kept apart, and could rule out more.
///
/// With `actions`, a reduction by a rule whose action always raises
/// ([`Automaton::raises`]) enters nothing, as `Parser::parse` ends there:
/// the state after `CreateAssertionStmt` decides on no lookahead.
pub struct Lookaheads {
    words: usize,
    /// For each state, the union over the states below it.
    bits: Vec<u64>,
}

impl Lookaheads {
    /// `start`: the tokens an input can start with (mode tokens
    /// included); `follows(prev, next)`: whether `next` can come right
    /// after `prev`; `actions`: whether the parse ends at an action that
    /// always raises (type docs).
    pub fn compute(
        a: &Automaton,
        start: &[SymbolKind],
        follows: impl Fn(SymbolKind, SymbolKind) -> bool,
        actions: bool,
    ) -> Lookaheads {
        /// Below state 0, at the start.
        const NONE: StateId = StateId::MAX;
        let n = usize::from(a.nstates());
        let ntokens = usize::from(a.ntokens());
        let words = ntokens.div_ceil(64);
        let set = |i: usize| i * words..(i + 1) * words;
        // Set `t < ntokens`: what can follow the token `t`, which every
        // state that shifts `t` enters on, and no reduction adds to. Then
        // the tokens an input starts with, the empty set (for the final
        // state), and one set for each goto, which reductions fill.
        let (first, empty) = (ntokens, ntokens + 1);
        let mut sets = vec![0u64; (ntokens + 2) * words];
        for prev in 0..a.ntokens() {
            for next in (0..a.ntokens()).filter(|&next| follows(prev, next)) {
                insert(&mut sets[set(usize::from(prev))], next);
            }
        }
        for &t in start {
            insert(&mut sets[set(first)], t);
        }
        // Every transition: the state it enters, the state below, and the
        // set of lookaheads it enters on.
        let mut entries: Vec<(StateId, StateId, usize)> = vec![(0, NONE, first)];
        // A state's gotos' transitions come together, in its gotos' order,
        // from this one.
        let mut first_goto = vec![0; n];
        let mut incoming: Vec<Vec<StateId>> = vec![Vec::new(); n];
        // Each state's row: the tokens it names, and its reductions.
        let mut masks = vec![0u64; n * words];
        let mut reduces: Vec<Vec<(SymbolKind, RuleId)>> = vec![Vec::new(); n];
        for q in 0..a.nstates() {
            let at = usize::from(q);
            for &(t, act) in a.row(q) {
                insert(&mut masks[set(at)], t);
                match act {
                    Act::Shift(s) => {
                        incoming[usize::from(s)].push(q);
                        let on = if s == a.final_state() {
                            empty
                        } else {
                            usize::from(t)
                        };
                        entries.push((s, q, on));
                    }
                    Act::Reduce(rule) => reduces[at].push((t, rule)),
                    Act::Error => {}
                }
            }
            first_goto[at] = entries.len();
            for &(_, s) in a.gotos(q) {
                incoming[usize::from(s)].push(q);
                entries.push((s, q, sets.len() / words));
                sets.resize(sets.len() + words, 0);
            }
        }
        for list in &mut incoming {
            list.sort_unstable();
            list.dedup();
        }
        let mut work: Vec<usize> = (0..entries.len()).rev().collect();
        let mut queued = vec![true; entries.len()];
        let mut back: HashMap<(StateId, usize), Vec<StateId>> = HashMap::new();
        // The rules that one transition's state reduces, and on which
        // tokens (a set each).
        let mut rules: Vec<RuleId> = Vec::new();
        let mut on: Vec<u64> = Vec::new();
        let rule_at = |rules: &mut Vec<RuleId>, on: &mut Vec<u64>, rule: RuleId| {
            rules.iter().position(|&r| r == rule).unwrap_or_else(|| {
                rules.push(rule);
                on.resize(on.len() + words, 0);
                rules.len() - 1
            })
        };
        while let Some(e) = work.pop() {
            queued[e] = false;
            let (p, r, from) = entries[e];
            if p == a.final_state() {
                continue;
            }
            rules.clear();
            on.clear();
            let lookaheads = &sets[set(from)];
            let at = usize::from(p);
            if a.consistent(p) {
                if a.defact(p) != 0 {
                    rules.push(a.defact(p));
                    on.extend_from_slice(lookaheads);
                }
            } else {
                for &(t, rule) in &reduces[at] {
                    if has(lookaheads, t) {
                        let i = rule_at(&mut rules, &mut on, rule);
                        insert(&mut on[set(i)], t);
                    }
                }
                // The rest of the lookaheads take the default reduction.
                let mask = &masks[set(at)];
                if a.defact(p) != 0 && lookaheads.iter().zip(mask).any(|(l, m)| l & !m != 0) {
                    let i = rule_at(&mut rules, &mut on, a.defact(p));
                    for ((word, l), m) in on[set(i)].iter_mut().zip(lookaheads).zip(mask) {
                        *word |= l & !m;
                    }
                }
            }
            for (i, &rule) in rules.iter().enumerate() {
                if actions && a.raises(rule) {
                    continue;
                }
                let lhs = a.lhs(rule);
                let below: &[StateId] = match a.rhs(rule).len() {
                    0 => std::slice::from_ref(&entries[e].0),
                    _ if r == NONE => &[],
                    len => back
                        .entry((r, len - 1))
                        .or_insert_with(|| walk_back(&incoming, r, len - 1)),
                };
                for &q in below {
                    let gotos = a.gotos(q);
                    let Ok(k) = gotos.binary_search_by_key(&lhs, |&(nt, _)| nt) else {
                        continue;
                    };
                    let target = first_goto[usize::from(q)] + k;
                    let mut grew = false;
                    let to = entries[target].2;
                    for (word, &more) in sets[set(to)].iter_mut().zip(&on[set(i)]) {
                        grew |= more & !*word != 0;
                        *word |= more;
                    }
                    if grew && !queued[target] {
                        queued[target] = true;
                        work.push(target);
                    }
                }
            }
        }
        let mut bits = vec![0; n * words];
        for &(s, _, from) in &entries {
            for (word, &more) in bits[set(usize::from(s))].iter_mut().zip(&sets[set(from)]) {
                *word |= more;
            }
        }
        Lookaheads { words, bits }
    }

    /// How many words a set of terminals takes.
    pub fn words(&self) -> usize {
        self.words
    }

    /// The lookaheads `state` can decide on, as a set of [`Self::words`]
    /// words.
    pub fn set(&self, state: StateId) -> &[u64] {
        let at = usize::from(state) * self.words;
        &self.bits[at..at + self.words]
    }

    /// Whether `state` can decide on `t`.
    pub fn contains(&self, state: StateId, t: SymbolKind) -> bool {
        let at = usize::from(state) * self.words;
        self.bits
            .get(at..at + self.words)
            .is_some_and(|set| has(set, t))
    }

    /// The lookaheads `state` can decide on, in kind order.
    pub fn of(&self, state: StateId) -> impl Iterator<Item = SymbolKind> + '_ {
        let at = usize::from(state) * self.words;
        bits_of(&self.bits[at..at + self.words])
    }
}

/// Adds `t` to a set of terminals.
pub(super) fn insert(set: &mut [u64], t: SymbolKind) {
    if let Some(word) = set.get_mut(usize::from(t) / 64) {
        *word |= 1 << (t % 64);
    }
}

/// Whether a set of terminals holds `t`.
fn has(set: &[u64], t: SymbolKind) -> bool {
    set.get(usize::from(t) / 64)
        .is_some_and(|w| w & (1 << (t % 64)) != 0)
}

/// The members of a set of terminals, in kind order.
fn bits_of(words: &[u64]) -> impl Iterator<Item = SymbolKind> + '_ {
    words.iter().enumerate().flat_map(|(i, &w)| {
        (0..64u16)
            .filter(move |b| w & (1 << b) != 0)
            .map(move |b| i as SymbolKind * 64 + b)
    })
}

/// The states `len` transitions before `p`: where a reduction by a rule
/// with `len` symbols in `p` goes to for its goto. Every transition into
/// a state is on the same symbol, so this follows the rule's symbols.
fn walk_back(incoming: &[Vec<StateId>], p: StateId, len: usize) -> Vec<StateId> {
    let mut states = vec![p];
    for _ in 0..len {
        let mut before: Vec<StateId> = states
            .iter()
            .flat_map(|&q| incoming[usize::from(q)].iter().copied())
            .collect();
        before.sort_unstable();
        before.dedup();
        states = before;
    }
    states
}

/// What [`Machine::feed`] did with a token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Shifted,
    Accepted,
    Rejected,
}

/// Where a reduction stood (decision D90), as `pg_parser::coverage`
/// counts it from the driver: an item of a state, a goto edge, or a
/// triple.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Context {
    /// A state and one of its items, as `(state, rule, dot)`.
    Item(StateId, RuleId, u16),
    /// A state and the nonterminal reduced on top of it.
    Goto(StateId, SymbolKind),
    /// A rule, a position in its right-hand side, from 0, and the rule
    /// that built the nonterminal there.
    Triple(RuleId, u16, RuleId),
}

/// Where a [`Machine`] stood ([`Machine::mark`]).
pub struct Mark {
    states: Vec<StateId>,
    children: Vec<RuleId>,
    contexts: usize,
    ends: usize,
    raised: bool,
    reductions: usize,
    decisions: usize,
    max_depth: usize,
    exhausted: bool,
}

/// The automaton run over a token string exactly as `pg_parser::driver`
/// runs it (and so as Bison's `yacc.c` does): the same decisions in the
/// same order, without values or locations.
///
/// The generator uses it to check plans and to see the real stack;
/// [`super::validate`] checks it against the driver on every sentence.
#[derive(Clone)]
pub struct Machine<'a> {
    a: &'a Automaton,
    states: Vec<StateId>,
    /// When tracing ([`Machine::tracing`]): the rule that built each entry
    /// of the stack, 0 for a token, beside `states`.
    children: Vec<RuleId>,
    /// When tracing: the [`Context`]s of every reduction, in order. A
    /// reduction by `A: X1 .. Xn` from the states `s0 .. sn` gives the
    /// items `(si, A, i)`, the goto edge `(s0, A)` and a triple for each
    /// nonterminal `Xi`. As `Parser::parse` counts them: none after a
    /// reduction by a rule whose action always raises
    /// ([`Automaton::raises`]), where the parse would have ended; the
    /// replay goes on as the tables do.
    pub contexts: Option<Vec<Context>>,
    /// When tracing: how many contexts there are after each reduction.
    ends: Vec<usize>,
    /// When tracing: a rule whose action always raises has been reduced.
    raised: bool,
    /// Every rule reduced, in order.
    pub reductions: Vec<RuleId>,
    /// Every decision: the state and the lookahead it consulted, `None` if
    /// the state decides without one.
    pub decisions: Vec<(StateId, Option<SymbolKind>)>,
    /// The deepest the state stack has been, state 0 included.
    pub max_depth: usize,
    /// Whether the stack reached `YYMAXDEPTH` ("memory exhausted").
    pub exhausted: bool,
}

impl<'a> Machine<'a> {
    pub fn new(a: &'a Automaton) -> Self {
        Machine {
            a,
            states: vec![0],
            children: Vec::new(),
            contexts: None,
            ends: Vec::new(),
            raised: false,
            reductions: Vec::new(),
            decisions: Vec::new(),
            max_depth: 1,
            exhausted: false,
        }
    }

    /// A replay that records the [`Context`]s of its reductions.
    pub fn tracing(a: &'a Automaton) -> Self {
        Machine {
            children: vec![0],
            contexts: Some(Vec::new()),
            ..Machine::new(a)
        }
    }

    /// When tracing: the contexts of the first `n` reductions.
    pub fn contexts_of(&self, n: usize) -> &[Context] {
        let contexts = self.contexts.as_deref().unwrap_or_default();
        let end = match n.checked_sub(1) {
            None => 0,
            Some(last) => self.ends.get(last).copied().unwrap_or(contexts.len()),
        };
        contexts.get(..end).unwrap_or_default()
    }

    /// The state stack, from state 0 up.
    pub fn stack(&self) -> &[StateId] {
        &self.states
    }

    /// Where the replay stands, to come back to with [`Machine::rewind`].
    pub fn mark(&self) -> Mark {
        Mark {
            states: self.states.clone(),
            children: self.children.clone(),
            contexts: self.contexts.as_ref().map_or(0, Vec::len),
            ends: self.ends.len(),
            raised: self.raised,
            reductions: self.reductions.len(),
            decisions: self.decisions.len(),
            max_depth: self.max_depth,
            exhausted: self.exhausted,
        }
    }

    /// Undoes what was fed since this replay made `mark`.
    pub fn rewind(&mut self, mark: &Mark) {
        self.states.clear();
        self.states.extend_from_slice(&mark.states);
        self.children.clear();
        self.children.extend_from_slice(&mark.children);
        if let Some(contexts) = &mut self.contexts {
            contexts.truncate(mark.contexts);
        }
        self.ends.truncate(mark.ends);
        self.raised = mark.raised;
        self.reductions.truncate(mark.reductions);
        self.decisions.truncate(mark.decisions);
        self.max_depth = mark.max_depth;
        self.exhausted = mark.exhausted;
    }

    /// Runs the automaton with `kind` as the lookahead until it shifts it,
    /// accepts or fails. Feeding `$end` (0) ends the sentence.
    pub fn feed(&mut self, kind: SymbolKind) -> Step {
        let a = self.a;
        loop {
            let Some(&state) = self.states.last() else {
                return Step::Rejected;
            };
            if state == a.final_state() {
                return Step::Accepted;
            }
            let rule = if a.consistent(state) {
                self.decisions.push((state, None));
                a.defact(state)
            } else {
                self.decisions.push((state, Some(kind)));
                match a.action_entry(state, kind) {
                    Some(Act::Shift(target)) => {
                        if self.push(target, 0) {
                            return Step::Rejected;
                        }
                        return if target == a.final_state() {
                            Step::Accepted
                        } else {
                            Step::Shifted
                        };
                    }
                    Some(Act::Error) => return Step::Rejected,
                    Some(Act::Reduce(rule)) => rule,
                    None => a.defact(state),
                }
            };
            if rule == 0 {
                return Step::Rejected;
            }
            let len = a.rhs(rule).len();
            if len >= self.states.len() {
                return Step::Rejected;
            }
            let base = self.states.len() - len;
            if let Some(contexts) = self.contexts.as_mut().filter(|_| !self.raised) {
                let below = &self.states[base - 1..];
                for (dot, &s) in (0u16..).zip(below) {
                    contexts.push(Context::Item(s, rule, dot));
                }
                contexts.push(Context::Goto(below[0], a.lhs(rule)));
                let children = self.children.get(base..).unwrap_or_default();
                for (position, &child) in (0u16..).zip(children) {
                    if child != 0 {
                        contexts.push(Context::Triple(rule, position, child));
                    }
                }
                self.raised = a.raises(rule);
            }
            if let Some(contexts) = &self.contexts {
                self.ends.push(contexts.len());
                self.children.truncate(base);
            }
            self.states.truncate(base);
            self.reductions.push(rule);
            let below = self.states[self.states.len() - 1];
            match a.goto(below, a.lhs(rule)) {
                Some(target) if self.push(target, rule) => return Step::Rejected,
                Some(_) => {}
                None => return Step::Rejected,
            }
        }
    }

    /// Pushes a state, entered on a token (`child` 0) or on the left-hand
    /// side of rule `child`; true if that exhausts the stack, which yacc.c
    /// checks before it looks at the state (driver.rs docs).
    fn push(&mut self, state: StateId, child: RuleId) -> bool {
        if self.contexts.is_some() {
            self.children.push(child);
        }
        self.states.push(state);
        self.max_depth = self.max_depth.max(self.states.len());
        self.exhausted = self.states.len() >= YYMAXDEPTH;
        self.exhausted
    }

    /// Feeds a whole sentence and end of input; true if it is accepted.
    pub fn run(&mut self, tokens: &[SymbolKind]) -> bool {
        for &t in tokens {
            if self.feed(t) != Step::Shifted {
                return false;
            }
        }
        self.feed(0) == Step::Accepted
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeSet;

    use super::super::automaton::tests::{shared, toy};
    use super::*;

    /// Every toy terminal costs 1, so costs are lengths.
    pub(crate) fn unit_costs(a: &Automaton) -> Vec<u32> {
        vec![1; usize::from(a.ntokens())]
    }

    #[test]
    fn toy_yields() {
        let a = toy();
        let y = Yields::compute(&a, &unit_costs(&a)).unwrap();
        // S: %empty beats S: E, and E: 'n' is the only finite start.
        assert_eq!((y.cost(7), y.rule(7)), (0, 2));
        assert_eq!((y.cost(8), y.rule(8)), (1, 6));
        assert_eq!(y.cost(6), 0);
        assert_eq!(y.cost(0), 0);
        assert!(Yields::compute(&a, &[1; 3]).is_err());
        let mut out = Vec::new();
        y.push_all(&[8, 4, 8], &mut out);
        assert_eq!(out, [3, 4, 3]);
    }

    #[test]
    fn toy_start_yields() {
        let a = toy();
        let y = Yields::compute(&a, &unit_costs(&a)).unwrap();
        let (n, plus) = (3, 4);
        let s = StartYields::compute(&a, &y, &[n, plus]);
        // S's shortest yield is empty; the shortest that starts with 'n' is
        // S: E, E: 'n'.
        assert_eq!(s.cost(&y, 7, n), Some(1));
        let mut out = Vec::new();
        assert!(s.push(&a, &y, 7, n, &mut out));
        assert_eq!(out, [n]);
        // Nothing starts with '+'.
        assert_eq!(s.cost(&y, 8, plus), None);
        assert!(!s.push(&a, &y, 8, plus, &mut out));
        assert_eq!(out, [n]);
    }

    /// gram.y needs the constrained yields after the filter's tokens.
    #[test]
    fn gram_y_start_yields() {
        let a = crate::sentences::fixture::gram_y();
        let y = Yields::compute(a, &unit_costs(a)).unwrap();
        let k = |name: &str| a.symbol(name).unwrap();
        let s = StartYields::compute(a, &y, &[k("TIME"), k("BETWEEN")]);
        // `WITH time AS (...)`: a CTE may be named with a col_name_keyword.
        let mut out = Vec::new();
        assert!(s.push(a, &y, k("cte_list"), k("TIME"), &mut out));
        assert_eq!(out[0], k("TIME"));
        assert_eq!(
            out.len() as u32,
            s.cost(&y, k("cte_list"), k("TIME")).unwrap()
        );
        // `NOT between`: so may a column.
        assert_eq!(s.cost(&y, k("a_expr"), k("BETWEEN")), Some(1));
        assert_eq!(y.cost(k("a_expr")), 1);
    }

    #[test]
    fn toy_first_and_contexts() {
        let a = toy();
        let y = Yields::compute(&a, &unit_costs(&a)).unwrap();
        let first = First::compute(&a, &y);
        let (end, n, plus, lt) = (0, 3, 4, 5);
        assert!(first.starts(&y, &[8], n, false));
        assert!(!first.starts(&y, &[8], plus, true));
        // S can be empty, so what follows it counts.
        assert!(first.starts(&y, &[7], end, true));
        assert!(!first.starts(&y, &[7], end, false));
        let within = vec![true; usize::from(a.nstates())];
        // '<' can follow E: 'n' (state 3) right after the first 'n'.
        assert_eq!(
            prefix_for(&a, &y, &first, (3, 6, lt), &within),
            Some(vec![n])
        );
        // No 'n' ever follows one.
        assert_eq!(prefix_for(&a, &y, &first, (3, 6, n), &within), None);
    }

    /// In gram.y's state after `call x`, a string constant makes the
    /// tables reduce `type_function_name: IDENT`, but no string can follow
    /// there; [`prefix_for`] finds a context where one can.
    #[test]
    fn gram_y_lookahead_contexts() {
        let a = crate::sentences::fixture::gram_y();
        let y = Yields::compute(a, &unit_costs(a)).unwrap();
        let k = |name: &str| a.symbol(name).unwrap();
        let mut m = Machine::new(a);
        assert_eq!(m.feed(k("CALL")), Step::Shifted);
        assert_eq!(m.feed(k("IDENT")), Step::Shifted);
        let before = m.decisions.len();
        assert_eq!(m.clone().feed(k("SCONST")), Step::Rejected);
        m.feed(k("SCONST"));
        let (state, _) = m.decisions[before];
        let Some(Act::Reduce(rule)) = a.action_entry(state, k("SCONST")) else {
            panic!("state {state} does not reduce on SCONST");
        };
        assert_eq!(a.signature(rule), "type_function_name: IDENT");
        let first = First::compute(a, &y);
        let within = vec![true; usize::from(a.nstates())];
        let prefix = prefix_for(a, &y, &first, (state, rule, k("SCONST")), &within).unwrap();
        let mut tokens = Vec::new();
        y.push_all(&prefix, &mut tokens);
        let mut m = Machine::new(a);
        assert!(tokens.iter().all(|&t| m.feed(t) == Step::Shifted));
        let before = m.decisions.len();
        assert_eq!(m.feed(k("SCONST")), Step::Shifted);
        assert_eq!(m.decisions[before], (state, Some(k("SCONST"))));
    }

    #[test]
    fn toy_paths() {
        let a = toy();
        let y = Yields::compute(&a, &unit_costs(&a)).unwrap();
        let p = Paths::compute(&a, &y);
        assert_eq!(p.dist(0), Some(0));
        // State 7 is `E '+' E .`: the path is E '+' E, that is "n + n".
        assert_eq!(p.path(7), Some((vec![0, 2, 5, 7], vec![8, 4, 8])));
        assert_eq!(p.dist(7), Some(3));
        assert_eq!(p.dist(1), Some(0));
        // The accepting state is only entered by shifting $end.
        assert_eq!(p.dist(4), None);
    }

    #[test]
    fn toy_completions() {
        let a = toy();
        let y = Yields::compute(&a, &unit_costs(&a)).unwrap();
        // After "n +" the cheapest end is another E, that is 'n'.
        assert_eq!(complete(&a, &y, &[0, 2, 5]), Some(vec![8]));
        // An empty stack's cheapest sentence is S, whose yield is empty.
        assert_eq!(complete(&a, &y, &[0]), Some(vec![7]));
        // After "n < n" nothing more is needed.
        assert_eq!(complete(&a, &y, &[0, 2, 6, 8]), Some(vec![]));
        // A stack of a state that cannot be finished from where it is.
        assert_eq!(complete(&a, &y, &[]), None);
        // After "n", the cheapest end is none at all; through E: E . '+' E
        // it is "+ n".
        assert_eq!(complete(&a, &y, &[0, 2]), Some(vec![]));
        let item = Item { rule: 4, dot: 1 };
        assert_eq!(complete_via(&a, &y, &[0, 2], item), Some(vec![4, 8]));
    }

    #[test]
    fn toy_machine() {
        let a = toy();
        let (n, plus, lt) = (3, 4, 5);
        let mut m = Machine::new(&a);
        assert!(m.run(&[n, plus, n, lt, n]));
        // '+' binds tighter: E '+' E (4) is reduced before E '<' E (5).
        assert_eq!(m.reductions, [6, 6, 4, 6, 5, 3]);
        // `%nonassoc '<'`: the explicit error entry of state 8.
        let mut m = Machine::new(&a);
        assert!(!m.run(&[n, lt, n, lt, n]));
        assert_eq!(m.decisions.last(), Some(&(8, Some(lt))));
        // The empty sentence reduces S: %empty without reading past $end.
        let mut m = Machine::new(&a);
        assert!(m.run(&[]));
        assert_eq!(m.reductions, [2]);
        assert_eq!(m.decisions, [(0, Some(0)), (1, Some(0))]);
    }

    /// The lookaheads of a toy grammar, whose inputs are any string of its
    /// terminals but `error` and `$undefined`.
    fn toy_lookaheads(a: &Automaton) -> Lookaheads {
        let real = |t: SymbolKind| t == 0 || t > 2;
        let start: Vec<SymbolKind> = (0..a.ntokens()).filter(|&t| real(t)).collect();
        Lookaheads::compute(a, &start, |_, next| real(next), false)
    }

    /// The states whose row rejects a token that `la` says they can
    /// decide on.
    fn can_reject(a: &Automaton, la: &Lookaheads) -> Vec<StateId> {
        (0..a.nstates())
            .filter(|&s| la.of(s).any(|t| a.rejects(s, t)))
            .collect()
    }

    /// The states that reject a token of some input of up to `len`
    /// tokens, each rejection checked against `la`.
    fn rejecting(a: &Automaton, la: &Lookaheads, len: u32) -> Vec<StateId> {
        let tokens: Vec<SymbolKind> = (3..a.ntokens()).collect();
        let mut states = BTreeSet::new();
        for n in 0..=len {
            for code in 0..tokens.len().pow(n) {
                let mut input: Vec<SymbolKind> = (0..n)
                    .map(|i| tokens[code / tokens.len().pow(i) % tokens.len()])
                    .collect();
                input.push(0);
                let mut m = Machine::new(a);
                for &t in &input {
                    match m.feed(t) {
                        Step::Shifted => {}
                        Step::Accepted => break,
                        Step::Rejected => {
                            let &(state, _) = m.decisions.last().unwrap();
                            assert!(la.contains(state, t), "{input:?}: {state} rejects {t}");
                            states.insert(state);
                            break;
                        }
                    }
                }
            }
        }
        states.into_iter().collect()
    }

    #[test]
    fn toy_lookaheads_are_every_token() {
        let a = toy();
        let la = toy_lookaheads(&a);
        // Any token can follow any other, and every reduction is the
        // default one: every state but the final one decides on all four.
        for s in 0..a.nstates() {
            let all: &[SymbolKind] = if s == a.final_state() {
                &[]
            } else {
                &[0, 3, 4, 5]
            };
            assert_eq!(la.of(s).collect::<Vec<_>>(), all, "state {s}");
        }
        assert_eq!(can_reject(&a, &la), [1, 5, 6, 8]);
        assert_eq!(rejecting(&a, &la, 4), [1, 5, 6, 8]);
    }

    /// State 11 is entered on any token from state 7, but from state 5
    /// only on 'u', and so reduces into state 6 only on 'u'. Were the
    /// states below it merged, state 6 would seem to reject 'v'.
    #[test]
    fn lookaheads_keep_the_state_below_apart() {
        let a = shared();
        let la = toy_lookaheads(&a);
        let u = 7;
        assert_eq!(la.of(9).count(), 7);
        assert_eq!(la.of(11).count(), 7);
        assert_eq!(la.of(6).collect::<Vec<_>>(), [u]);
        assert!(!la.contains(6, 8));
        assert!((0..a.ntokens()).any(|t| a.rejects(6, t)));
        // State 0 too: `S` is never empty.
        assert_eq!(can_reject(&a, &la), [0, 1, 2, 3, 5, 7, 8]);
        assert_eq!(rejecting(&a, &la, 4), [0, 1, 2, 3, 5, 7, 8]);
    }

    /// A tracing replay records the items, the goto edge and the triples
    /// of each reduction, as `pg_parser::coverage` counts them from the
    /// driver, and how many there are after each reduction. After a rule
    /// whose action always raises it records nothing, since
    /// `Parser::parse` stops there.
    #[test]
    fn toy_machine_traces_contexts() {
        use Context::{Goto, Item, Triple};
        let mut a = toy();
        let (n, plus) = (3, 4);
        let (s, e) = (7, 8);
        let all = [
            // E: 'n' from state 0, then from state 5 after `n +`.
            Item(0, 6, 0),
            Item(3, 6, 1),
            Goto(0, e),
            Item(5, 6, 0),
            Item(3, 6, 1),
            Goto(5, e),
            // E: E '+' E, whose two E's E: 'n' built.
            Item(0, 4, 0),
            Item(2, 4, 1),
            Item(5, 4, 2),
            Item(7, 4, 3),
            Goto(0, e),
            Triple(4, 0, 6),
            Triple(4, 2, 6),
            // S: E.
            Item(0, 3, 0),
            Item(2, 3, 1),
            Goto(0, s),
            Triple(3, 0, 4),
        ];
        let mut m = Machine::tracing(&a);
        assert!(m.run(&[n, plus, n]));
        assert_eq!(m.reductions, [6, 6, 4, 3]);
        assert_eq!(m.contexts.as_deref(), Some(&all[..]));
        assert!(m.contexts_of(0).is_empty());
        assert_eq!(m.contexts_of(1), &all[..3]);
        assert_eq!(m.contexts_of(3), &all[..13]);
        assert_eq!(m.contexts_of(4), &all[..]);
        assert_eq!(m.contexts_of(9), &all[..]);
        // Had E: E '+' E's action raised, the parse would have ended there;
        // the replay goes on.
        a.mark_raises(4);
        let mut m = Machine::tracing(&a);
        assert!(m.run(&[n, plus, n]));
        assert_eq!(m.reductions, [6, 6, 4, 3]);
        assert_eq!(m.contexts.as_deref(), Some(&all[..13]));
        assert_eq!(m.contexts_of(4), &all[..13]);
        // An untraced replay records none.
        let mut m = Machine::new(&a);
        assert!(m.run(&[n, plus, n]));
        assert_eq!(m.contexts, None);
        assert!(m.contexts_of(4).is_empty());
    }

    #[test]
    fn toy_machine_rewinds_to_a_mark() {
        let a = toy();
        let (n, lt) = (3, 5);
        let mut m = Machine::new(&a);
        for t in [n, lt, n] {
            assert_eq!(m.feed(t), Step::Shifted);
        }
        let before = m.clone();
        let mark = m.mark();
        // `n < n <`: a reduction, then `%nonassoc`'s error.
        assert_eq!(m.feed(lt), Step::Rejected);
        assert_eq!(m.reductions.len(), before.reductions.len() + 1);
        m.rewind(&mark);
        assert_eq!(m.stack(), before.stack());
        assert_eq!(m.reductions, before.reductions);
        assert_eq!(m.decisions, before.decisions);
        assert_eq!(
            (m.max_depth, m.exhausted),
            (before.max_depth, before.exhausted)
        );
        // It goes on as if nothing had been fed since the mark.
        assert_eq!(m.feed(0), Step::Accepted);
        assert_eq!(m.reductions, [6, 6, 5, 3]);
    }

    /// The replay runs out of stack where the driver and vanilla
    /// PostgreSQL do (`parentheses_exhaust_at_9994` in
    /// crates/pg-oracle/tests/depth.rs and pg-parser's tests/driver.rs).
    #[test]
    fn gram_y_machine_exhausts_where_postgres_does() {
        let a = crate::sentences::fixture::gram_y();
        let k = |name: &str| a.symbol(name).unwrap();
        let parens = |n: usize| {
            let mut tokens = vec![k("SELECT")];
            tokens.extend(std::iter::repeat_n(k("'('"), n));
            tokens.push(k("ICONST"));
            tokens.extend(std::iter::repeat_n(k("')'"), n));
            tokens
        };
        let mut m = Machine::new(a);
        assert!(m.run(&parens(9_993)));
        assert!(!m.exhausted);
        assert_eq!(m.max_depth, YYMAXDEPTH - 1);
        // The stack runs out in default reductions after the first ')'
        // (token 9,996) is shifted, before yacc.c reads another token, so
        // the error names that ')'. `feed` makes reductions that need no
        // lookahead when it is given the next token.
        let mut m = Machine::new(a);
        let tokens = parens(9_994);
        let stopped = tokens.iter().position(|&t| m.feed(t) != Step::Shifted);
        assert_eq!(stopped, Some(9_997));
        assert_eq!(
            m.decisions.last().map(|&(_, lookahead)| lookahead),
            Some(None)
        );
        assert!(m.exhausted);
        assert_eq!(m.max_depth, YYMAXDEPTH);
    }
}
