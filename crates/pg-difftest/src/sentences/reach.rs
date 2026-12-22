//! Which contexts of gram.y's rules some input can reach (decision D90).
//!
//! `pg_parser::coverage` counts three things from each reduction by a rule
//! `A: X1 .. Xn`, which pops the states `s1 .. sn` above `s0`:
//!
//! ```text
//! item    (si, A: X1 .. Xi . Xi+1 .. Xn)  for i in 1..=n: the kernel item of
//!                                         each popped state that the rule
//!                                         went through
//! goto    (s0, A)                         the goto edge the reduction takes
//! triple  (A: X1 .. Xn, i, B)             for each nonterminal Xi+1, the
//!                                         rule B that built it (positions
//!                                         count from 0)
//! ```
//!
//! Not all of them can happen. Precedence removed shifts from the LR(0)
//! automaton, and `%nonassoc` made some entries errors. No input puts a
//! `+` right of another `+` (`x + (x + x)` has a `c_expr` there), so the
//! state after `a_expr '+' a_expr` never shifts a second `+`, and its
//! kernel item `a_expr: a_expr . '+' a_expr` is part of no reduction.
//! [`Reach`] finds the ones that can, with a fixpoint over the tables:
//!
//! ```text
//! LA(s)        the lookaheads s can decide on (derive::Lookaheads)
//! STEP(s)      the tokens on which s shifts, or reduces an empty rule
//! START(r, k)  the tokens that can start Xk+1 .. Xn of rule r (every
//!              token, if those can all derive nothing)
//! RED(t, r)    the tokens on which t reduces r
//! GL(s, A)     the lookaheads on which A can be reduced with s below it:
//!              the least fixpoint of, for each rule r of A,
//!                GL(s, A) |= E & RED(t, r)  where (t, E) = walk(s, r, 0, LA(s))
//!
//! walk(s, r, k, E)          in s at position k of r, with a lookahead in E
//!   while k < n:
//!     E & STEP(s) & START(r, k) must not be empty
//!     Xk+1 a token:         s must shift it;   s, E = target, LA(target)
//!     Xk+1 a nonterminal:   s, E = goto(s, Xk+1), GL(s, Xk+1)
//!     k += 1
//!   gives (s, E): the state that completes r, and its lookaheads there
//! ```
//!
//! A target can happen only if:
//!
//! ```text
//! item (s, r, i)    walk(s, r, i, LA(s)) gives (t, E), and E & RED(t, r)
//!                   is not empty
//! goto (s, A)       GL(s, A) is not empty
//! triple (r, i, c)  some state s has the item r at i in its closure, and
//!                   c is reduced with s below on a token that lets r go on:
//!                   L & ACC(goto(s, Xi+1), r, i + 1) is not empty, where
//!                   L = E & RED(t, c) for (t, E) = walk(s, c, 0, LA(s)), and
//!                   ACC(g, r, k) = RED(g, r)                   if k = n
//!                                = STEP(g) & START(r, k)     if walk(g, r, k,
//!                                  every token) completes r and reduces it
//!                                = nothing                   otherwise
//! ```
//!
//! Each condition holds in every parse. In `s`, at position `k` of `r`,
//! the parser goes on with `r` only by shifting the token that starts the
//! rest of `r`, or by reducing an empty rule that starts it: another
//! reduction pops `s` (or, at position 0, the state `r` starts in), and an
//! error stops. A token is shifted by the item's own transition, and the
//! lookahead after it is one the target can decide on. A nonterminal is
//! reduced with `s` below on a lookahead of `GL(s, X)` (by induction on the
//! parse), and the lookahead stays the same across the goto. `r` is reduced
//! only on a token of `RED`. So the analysis over-approximates: what it
//! calls unreachable, no input reaches, as long as `Lookaheads`
//! over-approximates what each state can decide on. A reduction counts even
//! when the parse later fails, as `pg_parser::coverage` counts it.
//!
//! ## Actions that always raise
//!
//! The tables go on after any reduction; `Parser::parse` stops at the
//! first action that raises. Nine of gram.y's actions raise whatever
//! their input ([`Automaton::raises`]), and with `actions` the analysis
//! follows the parser past none of them: their reductions add nothing to
//! `GL`, and no triple has one as its child. A reduction by one is still
//! counted, before its action runs, so its own items, its goto and its
//! own triples stay. `CREATE ASSERTION` thus reaches the item
//! `CreateAssertionStmt: CREATE ASSERTION ... ConstraintAttributeSpec .`,
//! but no input makes `stmt: CreateAssertionStmt` follow it, and no
//! expression has a `UNIQUE ( select )` inside it. Other actions raise only
//! for some input (`OVERLAPS` takes rows of two), and the analysis assumes
//! that input can avoid them.
//!
//! What it calls reachable, `super::generate`'s `contexts` set reaches,
//! or names as missed; `pg-difftest coverage` fails if an input reaches
//! what it calls unreachable.

use std::collections::{BTreeMap, HashMap};

use pg_grammar_tables::{RuleId, StateId, SymbolKind};

use super::automaton::{Act, Automaton};
use super::derive::{Context, First, Lookaheads, Yields, insert};

/// The targets of decision D90, and which of them some input can reach.
pub struct Reach {
    /// The kernel items of every state, rule 1's left out (the driver
    /// accepts instead of reducing `$accept`); then every goto; then every
    /// triple. Each kind in state, rule, position and child order.
    targets: Vec<Context>,
    index: HashMap<Context, usize>,
    /// For each target, what can reach it, empty if nothing can: for an
    /// item, its state; for a goto, the rules of its nonterminal that can
    /// be reduced there; for a triple, the states with the rule at the
    /// position in their closure in which the child can be reduced so that
    /// the rule goes on.
    how: Vec<Vec<u16>>,
}

/// The kinds of target, in [`Reach::targets`] order, as [`kind`] numbers
/// them.
pub const KINDS: [&str; 3] = ["items", "gotos", "triples"];

/// The kind of a target: 0 for an item, 1 for a goto, 2 for a triple.
pub fn kind(target: &Context) -> usize {
    match target {
        Context::Item(..) => 0,
        Context::Goto(..) => 1,
        Context::Triple(..) => 2,
    }
}

impl Reach {
    /// The analysis (module docs). `la` must be the lookaheads of the
    /// inputs in question: the generator's, for text it can write. With
    /// `actions`, a reduction by a rule whose action always raises ends
    /// the parse, as in `Parser::parse`, and `la` must have been computed
    /// so too; without, the tables go on, as in the recognizer.
    pub fn compute(
        a: &Automaton,
        y: &Yields,
        first: &First,
        la: &Lookaheads,
        actions: bool,
    ) -> Reach {
        let t = Tables::new(a, y, first, la, actions);
        let gl = t.fixpoint();
        let mut targets = Vec::new();
        let mut how = Vec::new();
        for s in 0..a.nstates() {
            for item in a.kernel(s).iter().filter(|i| i.rule >= 2) {
                targets.push(Context::Item(s, item.rule, item.dot));
                let reached = t.completes(&gl, s, item.rule, usize::from(item.dot), la.set(s));
                how.push(if reached { vec![s] } else { Vec::new() });
            }
        }
        let mut triples: BTreeMap<(RuleId, u16, RuleId), Vec<StateId>> = BTreeMap::new();
        let mut accepts: HashMap<(StateId, RuleId, u16), Vec<u64>> = HashMap::new();
        for s in 0..a.nstates() {
            if a.gotos(s).is_empty() {
                continue;
            }
            let closure = a.closure(s);
            for &(x, g) in a.gotos(s) {
                let children: Vec<(RuleId, Vec<u64>)> = a
                    .rules_of(x)
                    .iter()
                    .filter_map(|&c| Some((c, t.reduced_on(&gl, s, c)?)))
                    .collect();
                targets.push(Context::Goto(s, x));
                how.push(children.iter().map(|c| c.0).collect());
                let items = closure
                    .iter()
                    .filter(|i| i.rule >= 2 && a.rhs(i.rule).get(usize::from(i.dot)) == Some(&x));
                for item in items {
                    let acc = accepts
                        .entry((g, item.rule, item.dot + 1))
                        .or_insert_with(|| t.accepts(&gl, g, item.rule, usize::from(item.dot) + 1));
                    for (c, on) in children.iter().filter(|c| t.goes_on(c.0)) {
                        if meets(on, acc) {
                            triples
                                .entry((item.rule, item.dot, *c))
                                .or_default()
                                .push(s);
                        }
                    }
                }
            }
        }
        for rule in 2..=a.nrules() {
            for (dot, &x) in (0u16..).zip(a.rhs(rule)) {
                if a.is_terminal(x) {
                    continue;
                }
                for &child in a.rules_of(x) {
                    targets.push(Context::Triple(rule, dot, child));
                    how.push(triples.remove(&(rule, dot, child)).unwrap_or_default());
                }
            }
        }
        let index = targets.iter().enumerate().map(|(i, &c)| (c, i)).collect();
        Reach {
            targets,
            index,
            how,
        }
    }

    /// Every target, items, then gotos, then triples.
    pub fn targets(&self) -> &[Context] {
        &self.targets
    }

    /// Whether some input can reach `target`; `None` if it is no target.
    pub fn reachable(&self, target: &Context) -> Option<bool> {
        self.index.get(target).map(|&i| !self.how[i].is_empty())
    }

    /// What can reach `target` (see the field): empty if nothing can, or
    /// if it is no target.
    pub fn how(&self, target: &Context) -> &[u16] {
        self.index.get(target).map_or(&[], |&i| &self.how[i])
    }

    /// For each kind, how many targets there are and how many some input
    /// can reach.
    #[cfg(test)]
    pub fn counts(&self) -> [(usize, usize); 3] {
        let mut out = [(0, 0); 3];
        for (target, how) in self.targets.iter().zip(&self.how) {
            let k = &mut out[kind(target)];
            k.0 += 1;
            k.1 += usize::from(!how.is_empty());
        }
        out
    }
}

/// Where a walk's lookaheads come from, so that a walk copies none.
#[derive(Clone, Copy)]
enum Entry {
    /// The set the walk was given.
    Given,
    /// `LA` of a state, after a shift into it.
    State(StateId),
    /// `GL` of a goto, by its index.
    Goto(usize),
}

/// What the analysis reads; every set of terminals is `words` words.
struct Tables<'a> {
    a: &'a Automaton,
    la: &'a Lookaheads,
    /// Whether a reduction by a rule whose action always raises ends the
    /// parse (module docs).
    actions: bool,
    words: usize,
    /// `STEP`, by state.
    step: Vec<u64>,
    /// `RED`, by state: each rule the state reduces, and on what.
    red: Vec<Vec<(RuleId, Vec<u64>)>>,
    /// `START(r, k)`, for `k < n`, is set `start_at[r] + k`.
    start: Vec<u64>,
    start_at: Vec<usize>,
    /// The index of each state's first goto (in [`Automaton::gotos`]
    /// order) among all gotos; one more entry for the total.
    goto_at: Vec<usize>,
    /// Every terminal.
    all: Vec<u64>,
}

/// What `state` does on `t`, as yacc.c decides it: a state that decides
/// without a lookahead takes its default reduction, and no entry means the
/// default reduction, or an error without one.
fn act(a: &Automaton, state: StateId, t: SymbolKind) -> Act {
    let default = || match a.defact(state) {
        0 => Act::Error,
        rule => Act::Reduce(rule),
    };
    if a.consistent(state) {
        return default();
    }
    a.action_entry(state, t).unwrap_or_else(default)
}

/// Whether two sets of terminals meet.
fn meets(x: &[u64], y: &[u64]) -> bool {
    x.iter().zip(y).any(|(a, b)| a & b != 0)
}

impl<'a> Tables<'a> {
    fn new(a: &'a Automaton, y: &Yields, first: &First, la: &'a Lookaheads, actions: bool) -> Self {
        let words = la.words();
        let n = usize::from(a.nstates());
        let mut all = vec![0u64; words];
        for t in 0..a.ntokens() {
            insert(&mut all, t);
        }
        let empty = |rule: RuleId| a.rhs(rule).is_empty();
        let mut step = vec![0u64; n * words];
        let mut red: Vec<Vec<(RuleId, Vec<u64>)>> = vec![Vec::new(); n];
        for s in 0..a.nstates() {
            let at = usize::from(s);
            let step = &mut step[at * words..(at + 1) * words];
            let reds = &mut red[at];
            let on = |reds: &mut Vec<(RuleId, Vec<u64>)>, rule: RuleId| -> usize {
                reds.iter().position(|r| r.0 == rule).unwrap_or_else(|| {
                    reds.push((rule, vec![0; words]));
                    reds.len() - 1
                })
            };
            // The tokens with an entry in the row; the rest take the
            // default reduction (all of them, where the state decides
            // without a lookahead).
            let mut named = vec![0u64; words];
            if !a.consistent(s) {
                for &(t, action) in a.row(s) {
                    insert(&mut named, t);
                    match action {
                        Act::Shift(_) => insert(step, t),
                        Act::Reduce(rule) => {
                            if empty(rule) {
                                insert(step, t);
                            }
                            let i = on(reds, rule);
                            insert(&mut reds[i].1, t);
                        }
                        Act::Error => {}
                    }
                }
            }
            let default = a.defact(s);
            if default != 0 {
                let i = on(reds, default);
                for ((r, &every), &n) in reds[i].1.iter_mut().zip(&all).zip(&named) {
                    *r |= every & !n;
                }
                if empty(default) {
                    for ((w, &every), &n) in step.iter_mut().zip(&all).zip(&named) {
                        *w |= every & !n;
                    }
                }
            }
        }
        let mut start = Vec::new();
        let mut start_at = vec![0; usize::from(a.nrules()) + 1];
        for rule in 1..=a.nrules() {
            start_at[usize::from(rule)] = start.len() / words;
            let rhs = a.rhs(rule);
            let base = start.len();
            start.resize(base + rhs.len() * words, 0);
            // From the end: START(r, k) = FIRST(Xk+1), and START(r, k + 1)
            // too if Xk+1 can derive nothing; START(r, n) is every token.
            let mut next = all.clone();
            for (k, &x) in rhs.iter().enumerate().rev() {
                let mut set = vec![0u64; words];
                if a.is_terminal(x) {
                    insert(&mut set, x);
                } else {
                    for (w, &f) in set.iter_mut().zip(first.set(x)) {
                        *w |= f;
                    }
                    // A nonterminal is nullable when its cheapest yield
                    // costs nothing, as `First` has it.
                    if y.cost(x) == 0 {
                        for (w, &later) in set.iter_mut().zip(&next) {
                            *w |= later;
                        }
                    }
                }
                start[base + k * words..base + (k + 1) * words].copy_from_slice(&set);
                next = set;
            }
        }
        let mut goto_at = Vec::with_capacity(n + 1);
        let mut total = 0;
        for s in 0..a.nstates() {
            goto_at.push(total);
            total += a.gotos(s).len();
        }
        goto_at.push(total);
        Tables {
            a,
            la,
            actions,
            words,
            step,
            red,
            start,
            start_at,
            goto_at,
            all,
        }
    }

    /// Whether the parse goes on after a reduction by `rule`.
    fn goes_on(&self, rule: RuleId) -> bool {
        !(self.actions && self.a.raises(rule))
    }

    fn step(&self, s: StateId) -> &[u64] {
        let at = usize::from(s) * self.words;
        &self.step[at..at + self.words]
    }

    fn start(&self, rule: RuleId, k: usize) -> &[u64] {
        let at = (self.start_at[usize::from(rule)] + k) * self.words;
        &self.start[at..at + self.words]
    }

    fn red(&self, s: StateId, rule: RuleId) -> Option<&[u64]> {
        self.red[usize::from(s)]
            .iter()
            .find(|r| r.0 == rule)
            .map(|r| r.1.as_slice())
    }

    /// The index of the goto `(s, nt)` among all gotos.
    fn goto_index(&self, s: StateId, nt: SymbolKind) -> Option<usize> {
        let k = self
            .a
            .gotos(s)
            .binary_search_by_key(&nt, |&(x, _)| x)
            .ok()?;
        Some(self.goto_at[usize::from(s)] + k)
    }

    fn resolve<'b>(&'b self, gl: &'b [u64], entry: Entry, given: &'b [u64]) -> &'b [u64] {
        match entry {
            Entry::Given => given,
            Entry::State(s) => self.la.set(s),
            Entry::Goto(g) => &gl[g * self.words..(g + 1) * self.words],
        }
    }

    /// `walk(s, rule, k, given)` (module docs).
    fn walk(
        &self,
        gl: &[u64],
        mut s: StateId,
        rule: RuleId,
        mut k: usize,
        given: &[u64],
    ) -> Option<(StateId, Entry)> {
        let a = self.a;
        let rhs = a.rhs(rule);
        let mut entry = Entry::Given;
        while let Some(&x) = rhs.get(k) {
            let on = self.resolve(gl, entry, given);
            let can = on
                .iter()
                .zip(self.step(s))
                .zip(self.start(rule, k))
                .any(|((o, st), sr)| o & st & sr != 0);
            if !can {
                return None;
            }
            if a.is_terminal(x) {
                let Act::Shift(target) = act(a, s, x) else {
                    return None;
                };
                s = target;
                entry = Entry::State(target);
            } else {
                entry = Entry::Goto(self.goto_index(s, x)?);
                s = a.goto(s, x)?;
            }
            k += 1;
        }
        Some((s, entry))
    }

    /// Whether the rest of `rule` from position `k` in `s`, with a
    /// lookahead in `given`, can be completed and reduced.
    fn completes(&self, gl: &[u64], s: StateId, rule: RuleId, k: usize, given: &[u64]) -> bool {
        let Some((t, entry)) = self.walk(gl, s, rule, k, given) else {
            return false;
        };
        self.red(t, rule)
            .is_some_and(|red| meets(self.resolve(gl, entry, given), red))
    }

    /// The lookaheads on which `rule` can be reduced with `s` below it,
    /// if there are any.
    fn reduced_on(&self, gl: &[u64], s: StateId, rule: RuleId) -> Option<Vec<u64>> {
        let given = self.la.set(s);
        let (t, entry) = self.walk(gl, s, rule, 0, given)?;
        let red = self.red(t, rule)?;
        let on: Vec<u64> = self
            .resolve(gl, entry, given)
            .iter()
            .zip(red)
            .map(|(e, r)| e & r)
            .collect();
        on.iter().any(|&w| w != 0).then_some(on)
    }

    /// `ACC(g, rule, k)` (module docs): the lookaheads with which the
    /// parser, just entered into `g` at position `k` of `rule`, can go on
    /// to reduce it.
    fn accepts(&self, gl: &[u64], g: StateId, rule: RuleId, k: usize) -> Vec<u64> {
        let mut out = vec![0u64; self.words];
        if k >= self.a.rhs(rule).len() {
            if let Some(red) = self.red(g, rule) {
                out.copy_from_slice(red);
            }
        } else if self.completes(gl, g, rule, k, &self.all) {
            for ((o, &st), &sr) in out.iter_mut().zip(self.step(g)).zip(self.start(rule, k)) {
                *o = st & sr;
            }
        }
        out
    }

    /// `GL` (module docs), by goto index: a work list of the walks, each
    /// run again when a goto its path reads gains a lookahead.
    fn fixpoint(&self) -> Vec<u64> {
        let a = self.a;
        let words = self.words;
        let ngotos = self.goto_at[usize::from(a.nstates())];
        let mut gl = vec![0u64; ngotos * words];
        // One walk for each closure item `A: . w` of each state: the
        // state, the rule, and the goto on A it adds to.
        let mut walks: Vec<(StateId, RuleId, usize)> = Vec::new();
        let mut users: Vec<Vec<u32>> = vec![Vec::new(); ngotos];
        let mut reads = Vec::new();
        for s in 0..a.nstates() {
            for (i, &(nt, _)) in a.gotos(s).iter().enumerate() {
                for &rule in a.rules_of(nt).iter().filter(|&&r| self.goes_on(r)) {
                    // The gotos the walk's path reads; none if the path
                    // breaks, and the walk never gives anything.
                    reads.clear();
                    let mut q = s;
                    let whole = a.rhs(rule).iter().all(|&x| {
                        if a.is_terminal(x) {
                            match act(a, q, x) {
                                Act::Shift(target) => {
                                    q = target;
                                    true
                                }
                                _ => false,
                            }
                        } else {
                            match (self.goto_index(q, x), a.goto(q, x)) {
                                (Some(g), Some(target)) => {
                                    reads.push(g);
                                    q = target;
                                    true
                                }
                                _ => false,
                            }
                        }
                    });
                    if whole {
                        let id = walks.len() as u32;
                        for &g in &reads {
                            users[g].push(id);
                        }
                        walks.push((s, rule, self.goto_at[usize::from(s)] + i));
                    }
                }
            }
        }
        let mut queued = vec![true; walks.len()];
        let mut work: Vec<u32> = (0..walks.len() as u32).rev().collect();
        let mut on = vec![0u64; words];
        while let Some(id) = work.pop() {
            queued[id as usize] = false;
            let (s, rule, g) = walks[id as usize];
            let given = self.la.set(s);
            let Some((t, entry)) = self.walk(&gl, s, rule, 0, given) else {
                continue;
            };
            let Some(red) = self.red(t, rule) else {
                continue;
            };
            for ((o, &e), &r) in on.iter_mut().zip(self.resolve(&gl, entry, given)).zip(red) {
                *o = e & r;
            }
            let mut grew = false;
            for (w, &more) in gl[g * words..(g + 1) * words].iter_mut().zip(&on) {
                grew |= more & !*w != 0;
                *w |= more;
            }
            if grew {
                for &user in &users[g] {
                    if !queued[user as usize] {
                        queued[user as usize] = true;
                        work.push(user);
                    }
                }
            }
        }
        gl
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::super::automaton::tests::{shared, toy};
    use super::super::derive::Machine;
    use super::super::derive::tests::unit_costs;
    use super::*;

    /// The analysis of a toy grammar whose inputs are any string of its
    /// terminals but `error` and `$undefined`, stopping at actions that
    /// always raise.
    fn reach(a: &Automaton) -> Reach {
        let y = Yields::compute(a, &unit_costs(a)).expect("yields");
        let first = First::compute(a, &y);
        let real = |t: SymbolKind| t == 0 || t > 2;
        let start: Vec<SymbolKind> = (0..a.ntokens()).filter(|&t| real(t)).collect();
        let la = Lookaheads::compute(a, &start, |_, next| real(next), true);
        Reach::compute(a, &y, &first, &la, true)
    }

    /// The contexts of every reduction of every input of up to `len`
    /// tokens, accepted or not, as `Parser::parse` counts them: none after
    /// an action that always raises.
    fn brute(a: &Automaton, len: u32) -> BTreeSet<Context> {
        let tokens: Vec<SymbolKind> = (3..a.ntokens()).collect();
        let mut seen = BTreeSet::new();
        for n in 0..=len {
            for code in 0..tokens.len().pow(n) {
                let input: Vec<SymbolKind> = (0..n)
                    .map(|i| tokens[code / tokens.len().pow(i) % tokens.len()])
                    .collect();
                let mut m = Machine::tracing(a);
                m.run(&input);
                seen.extend(m.contexts.into_iter().flatten().filter(|c| match c {
                    // The dot-0 items are no targets.
                    Context::Item(_, _, dot) => *dot > 0,
                    _ => true,
                }));
            }
        }
        seen
    }

    #[test]
    fn toy_reach_is_exact() {
        // %nonassoc '<', %left '+': rules 3 S: E, 4 E: E '+' E,
        // 5 E: E '<' E, 6 E: 'n' (automaton::tests::toy).
        let a = toy();
        let r = reach(&a);
        let unreachable: Vec<Context> = r
            .targets()
            .iter()
            .copied()
            .filter(|t| r.reachable(t) == Some(false))
            .collect();
        use Context::*;
        assert_eq!(
            unreachable,
            [
                // State 7 (after E '+' E) reduces without a lookahead.
                Item(7, 4, 1),
                Item(7, 5, 1),
                // State 8 (after E '<' E) rejects '<'.
                Item(8, 5, 1),
                // n < n + n is n < (n + n): no '<' left of a '+'.
                Triple(4, 0, 5),
                // '+' is left-associative and binds tighter than '<'.
                Triple(4, 2, 4),
                Triple(4, 2, 5),
                // '<' is not associative.
                Triple(5, 0, 5),
                Triple(5, 2, 5),
            ]
        );
        assert_eq!(r.counts(), [(12, 9), (4, 4), (15, 10)]);
        // Only `E: 'n'` builds an E right of a '+'; after '<', a '+' can.
        assert_eq!(r.how(&Goto(5, 8)), [6]);
        assert_eq!(r.how(&Goto(6, 8)), [4, 6]);
        assert_eq!(r.how(&Goto(0, 7)), [2, 3]);
        // n + n < n, from state 0 only: after '<' (state 6), the '+'
        // chain is followed by '<', which state 8 rejects.
        assert_eq!(r.how(&Triple(5, 0, 4)), [0]);
    }

    #[test]
    fn nothing_goes_on_after_an_action_that_always_raises() {
        // `E: E '<' E` raises: what follows a '<' comparison goes.
        let mut a = toy();
        a.mark_raises(5);
        let r = reach(&a);
        use Context::*;
        // Its own reduction still counts.
        assert_eq!(r.reachable(&Item(8, 5, 3)), Some(true));
        assert_eq!(r.how(&Goto(0, 7)), [2, 3]);
        assert_eq!(r.how(&Goto(0, 8)), [4, 5, 6]);
        // No S is built from it, and nothing that follows it is reduced:
        // the '+' after n < n.
        assert_eq!(r.reachable(&Triple(3, 0, 5)), Some(false));
        assert_eq!(r.reachable(&Triple(5, 0, 4)), Some(true));
        let unreachable = |r: &Reach| {
            r.targets()
                .iter()
                .filter(|t| r.reachable(t) == Some(false))
                .count()
        };
        assert_eq!(unreachable(&r), unreachable(&reach(&toy())) + 1);
    }

    /// Every input reaches only what the analysis allows, and short inputs
    /// already reach all of it.
    #[test]
    fn reach_agrees_with_every_short_input() {
        let mut raising = toy();
        raising.mark_raises(5);
        for (a, len) in [(toy(), 5), (shared(), 5), (raising, 5)] {
            let r = reach(&a);
            let seen = brute(&a, len);
            for c in &seen {
                assert_eq!(r.reachable(c), Some(true), "{c:?}");
            }
            let reachable: BTreeSet<Context> = r
                .targets()
                .iter()
                .copied()
                .filter(|t| r.reachable(t) == Some(true))
                .collect();
            assert_eq!(reachable, seen);
        }
    }
}
