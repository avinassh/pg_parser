//! The safety check of the validator of Jourdan, Pottier and Leroy
//! ("Validating LR(1) Parsers", ESOP 2012), on the tables of the major the
//! build targets, and a check that the driver always ends (TODO.md item
//! 32).
//!
//! `pg_parser::driver::parse` reads the tables and its stacks through
//! bounds-checked indexing, with no `unsafe` (rule 7 of AGENT.md). A table
//! that sent it out of bounds would make it panic, against rule 6:
//! `depth - r2` below zero, `states[base - 1]` with `base` 0,
//! `r1 - YYNTOKENS` below zero, an index past a table, or a state or a rule
//! that `as` truncates. The fuzz targets try some inputs. These tests check
//! properties of the automaton that cover every input, any sequence of
//! token codes:
//!
//! 1. `every_value_the_driver_reads_is_in_range`: every index that the
//!    driver can compute is inside its table, and every value that it reads
//!    where it expects a state or a rule is one.
//! 2. `every_transition_agrees_with_the_items`: Bison's states are LR(0)
//!    item sets, which the tables do not hold. Rebuilt from the rules over
//!    the tables' own transitions, as `pg-difftest sentences` rebuilds them,
//!    every shift and every goto into a state gives it the same items,
//!    every shift has an item that expects its token, and every reduction
//!    has its completed item.
//! 3. `every_reduction_pops_its_rule_and_finds_its_goto`: JPL's safety
//!    conditions. A reduction by `A: X1 ... Xk` in state `s` pops `k`
//!    entries and takes the goto on `A` from the state below them. On every
//!    path of transitions into `s`, the last `k` are on `X1 ... Xk`. So the
//!    stack holds more than `k` entries, and the action reads the values
//!    that its rule says. The state that the path leaves from has a goto on
//!    `A` that its items predict, not only the answer of `yydefgoto`, which
//!    the tables give for any pair. JPL's validator checks this state by
//!    state, from annotations that Menhir writes for each state: the
//!    symbols and the states that can be below it on the stack. Bison
//!    writes none, so this test walks back from each reduction over the
//!    transitions into each state instead.
//! 4. `no_cycle_of_derivations` and
//!    `no_cycle_of_gotos_on_nullable_nonterminals`: the driver ends
//!    (below).
//! 5. `yacc_c_lookups_stay_in_bounds_without_their_checks`: three bounds
//!    checks of yacc.c's never fail on these tables, which the record of
//!    PostgreSQL's C coverage cites (TODO.md item 12).
//!
//! The tables are Bison's (decision D23), so all of this holds if Bison is
//! right. The tests check the automaton that Bison made, not Bison, for
//! every major that the repository adds. Checks 2 to 4 read the tables
//! through `Spec`, which the tests in `toy` fill with a small automaton
//! that they break in each of the ways the checks look for.
//!
//! ## Why the driver ends
//!
//! Before the first shift and between two shifts, the driver only reduces,
//! on one lookahead. By check 3,
//! each reduction replaces its rule's right-hand side on top of the stack
//! with its left-hand side. Suppose that a sequence of reductions on one
//! lookahead went on forever. Either the stack's height stays bounded, or
//! it does not.
//!
//! - **Bounded:** a configuration comes back. Take one at the lowest height
//!   `m` of the loop. The entries below index `m - 1` stay, and the symbol
//!   at `m - 1` goes `X = A0, A1, ..., Aj = X` with `j >= 1`, each step by
//!   a rule `A(i+1): Ai w`. Its `w` is what reductions pushed above `m - 1`
//!   without a shift, so `w` derives the empty string. Then `X` derives `X`
//!   in one step or more: a cycle that `no_cycle_of_derivations` rules
//!   out.
//! - **Unbounded:** the height then grows without limit (if a height came
//!   back infinitely often, a configuration would too). So infinitely many
//!   entries are pushed and never popped, each by a goto from the entry
//!   below it, on a nonterminal that derives the empty string, since no
//!   token was shifted. By check 3 each goto is one that the items predict.
//!   There are finitely many states, so these gotos would form a cycle,
//!   which `no_cycle_of_gotos_on_nullable_nonterminals` rules out.
//!
//! So each lookahead ends in a shift, an error or the accept, and since
//! each shift consumes a token, the driver ends on every input. Its depth
//! limit, `YYMAXDEPTH`, plays no part in the argument.

use std::collections::{HashMap, VecDeque};
use std::sync::OnceLock;

use pg_grammar_tables::active::FEATURE;
use pg_grammar_tables::{Active as G, Grammar, RuleId, StateId, SymbolKind};

/// What the driver does in a state, by the lookahead's kind. Shift targets
/// and rules keep the tables' raw values, which
/// `every_value_the_driver_reads_is_in_range` checks before anything
/// converts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// The state is `YYFINAL`: the driver accepts before it reads a token.
    Accept,
    Shift(i32),
    Reduce(i32),
    /// `YYTABLE_NINF`, or no entry and no default reduction.
    Error,
}

/// The driver's decision in `state` with a lookahead of `kind`, read from
/// the tables in the order that `pg_parser::driver::parse` reads them (its
/// `'decide` block). A state whose `pact` is `YYPACT_NINF` reads no
/// lookahead, and decides the same for every `kind`.
fn act(state: StateId, kind: SymbolKind) -> Act {
    if state == G::YYFINAL {
        return Act::Accept;
    }
    let pact = G::pact(state);
    if pact != G::YYPACT_NINF {
        let i = pact + i32::from(kind);
        if (0..=G::YYLAST).contains(&i) && G::check(i as usize) == i32::from(kind) {
            let value = G::table(i as usize);
            return if value > 0 {
                Act::Shift(value)
            } else if value == G::YYTABLE_NINF {
                Act::Error
            } else {
                Act::Reduce(-value)
            };
        }
    }
    match G::defact(state) {
        0 => Act::Error,
        rule => Act::Reduce(i32::from(rule)),
    }
}

/// `goto(state, nt)` as the driver computes it, raw: the entry of
/// `yytable`, or else `yydefgoto`.
fn goto_raw(state: StateId, nt: SymbolKind) -> i32 {
    let n = nt - G::YYNTOKENS;
    let i = G::pgoto(n) + i32::from(state);
    if (0..=G::YYLAST).contains(&i) && G::check(i as usize) == i32::from(state) {
        G::table(i as usize)
    } else {
        i32::from(G::defgoto(n))
    }
}

#[test]
fn every_value_the_driver_reads_is_in_range() {
    // Each accessor indexes an array. `table` and `check` take 0..=YYLAST
    // (the driver checks the range first), `pact` and `defact` any state,
    // `r1` and `r2` any rule, `pgoto` and `defgoto` any nonterminal.
    for i in 0..=G::YYLAST as usize {
        G::table(i);
        G::check(i);
    }
    // A lookahead is `translate` of any code the lexer returns.
    for code in 0..=u16::MAX {
        let kind = G::translate(code);
        assert!(
            kind < G::YYNTOKENS,
            "{FEATURE}: token code {code} translates to {kind}, which is not a terminal"
        );
    }
    // `r1(rule) - YYNTOKENS` indexes `pgoto` and `defgoto`. No reduction is
    // by rule 1, `$accept: parse_toplevel $end` (below), and no other rule
    // is `$accept`'s, so the driver never takes a goto on it.
    let nonterminals = G::YYNTOKENS..G::YYNTOKENS + G::YYNNTS;
    let mut reduced = Vec::new();
    for rule in 1..=G::YYNRULES {
        let lhs = G::r1(rule);
        assert!(
            nonterminals.contains(&lhs),
            "{FEATURE}: rule {rule} ({}) has left-hand side {lhs}, which is not a nonterminal",
            G::rule_signature(rule)
        );
        assert_eq!(
            lhs == G::YYNTOKENS,
            rule == 1,
            "{FEATURE}: rule {rule} ({}): only rule 1 is `$accept`'s",
            G::rule_signature(rule)
        );
        if rule >= 2 {
            reduced.push(lhs);
        }
        G::r2(rule);
    }
    reduced.sort_unstable();
    reduced.dedup();
    // The driver converts shift targets, rules and goto targets with `as`.
    // None is state 0, which only starts a parse, and no reduction is by
    // rule 1: the driver accepts in YYFINAL instead. Every (state,
    // nonterminal) pair is checked, not only those that check 3 shows the
    // driver can reach.
    let states = 1..i32::from(G::YYNSTATES);
    let rules = 2..=i32::from(G::YYNRULES);
    for state in 0..G::YYNSTATES {
        for kind in 0..G::YYNTOKENS {
            match act(state, kind) {
                Act::Shift(to) => assert!(
                    states.contains(&to),
                    "{FEATURE}: state {state} shifts {} to {to}, which is not a state",
                    G::symbol_name(kind)
                ),
                Act::Reduce(rule) => assert!(
                    rules.contains(&rule),
                    "{FEATURE}: state {state} reduces by {rule} on {}, which is not a rule",
                    G::symbol_name(kind)
                ),
                Act::Accept | Act::Error => {}
            }
        }
        for &nt in &reduced {
            let to = goto_raw(state, nt);
            assert!(
                states.contains(&to),
                "{FEATURE}: the goto from state {state} on {} is {to}, which is not a state",
                G::symbol_name(nt)
            );
        }
    }
}

/// What checks 2 to 4 read: the rules, and the driver's decisions, unpacked.
struct Spec<'a> {
    /// Each symbol's name, terminals first.
    names: Vec<String>,
    /// `YYNTOKENS`: symbol kinds below this are terminals.
    ntokens: SymbolKind,
    /// `YYNSTATES`.
    nstates: u16,
    /// `YYFINAL`.
    final_state: StateId,
    /// Each rule's left-hand side and right-hand side. Rule 0 is unused,
    /// and rule 1 is `$accept: <start> $end`.
    rules: Vec<(SymbolKind, Vec<SymbolKind>)>,
    /// What the driver does in a state on a lookahead.
    act: &'a dyn Fn(StateId, SymbolKind) -> Act,
    /// The driver's goto from a state on a nonterminal, raw.
    goto: &'a dyn Fn(StateId, SymbolKind) -> i32,
}

/// An LR(0) item: a rule, and how many symbols of its right-hand side are
/// before the dot.
type Item = (RuleId, u16);

/// An automaton, with its item sets rebuilt from the rules over its
/// transitions, and what disagreed with them.
struct Automaton {
    names: Vec<String>,
    ntokens: SymbolKind,
    final_state: StateId,
    lhs: Vec<SymbolKind>,
    rhs: Vec<Vec<SymbolKind>>,
    /// The rules of each nonterminal, by `kind - ntokens`.
    rules_of: Vec<Vec<RuleId>>,
    /// The nonterminals that each nonterminal predicts, itself included:
    /// those that can begin it (the closure of `C: . D w` adds `D`'s rules),
    /// by `kind - ntokens`.
    predicts: Vec<Vec<SymbolKind>>,
    /// Each state's kernel, sorted; empty for a state no transition reaches.
    kernels: Vec<Vec<Item>>,
    /// The gotos that each state's items predict, sorted by nonterminal,
    /// with the tables' targets.
    gotos: Vec<Vec<(SymbolKind, StateId)>>,
    /// The states with a transition into each state.
    preds: Vec<Vec<StateId>>,
    /// The rules each state reduces by, on some lookahead.
    reductions: Vec<Vec<RuleId>>,
    /// What disagreed with the items while they were rebuilt.
    problems: Vec<String>,
}

impl Automaton {
    /// Rebuilds the items by BFS from state 0, over the shifts that the
    /// driver makes and the gotos that the items predict, and checks each
    /// state's actions against them.
    fn build(spec: Spec<'_>) -> Automaton {
        let ntokens = spec.ntokens;
        let nnts = spec.names.len() - usize::from(ntokens);
        let nstates = usize::from(spec.nstates);
        let mut rules_of = vec![Vec::new(); nnts];
        for (rule, (lhs, _)) in spec.rules.iter().enumerate().skip(1) {
            rules_of[usize::from(lhs - ntokens)].push(rule as RuleId);
        }

        // Reflexive, transitive left corners, one work list per nonterminal.
        let mut predicts = Vec::with_capacity(nnts);
        for start in 0..nnts {
            let mut seen = vec![false; nnts];
            seen[start] = true;
            let mut work = vec![start];
            let mut out = Vec::new();
            while let Some(n) = work.pop() {
                out.push(n as SymbolKind + ntokens);
                for &rule in &rules_of[n] {
                    if let Some(&first) = spec.rules[usize::from(rule)].1.first() {
                        if first >= ntokens && !seen[usize::from(first - ntokens)] {
                            seen[usize::from(first - ntokens)] = true;
                            work.push(usize::from(first - ntokens));
                        }
                    }
                }
            }
            out.sort_unstable();
            predicts.push(out);
        }

        let (lhs, rhs) = spec.rules.into_iter().unzip();
        let mut a = Automaton {
            names: spec.names,
            ntokens,
            final_state: spec.final_state,
            lhs,
            rhs,
            rules_of,
            predicts,
            kernels: vec![Vec::new(); nstates],
            gotos: vec![Vec::new(); nstates],
            preds: vec![Vec::new(); nstates],
            reductions: vec![Vec::new(); nstates],
            problems: Vec::new(),
        };
        let nrules = (a.lhs.len() - 1) as RuleId;

        a.kernels[0] = vec![(1, 0)];
        let mut queue = VecDeque::from([0 as StateId]);
        while let Some(state) = queue.pop_front() {
            let s = usize::from(state);
            let closure = a.closure(state);
            // The items after each transition, keyed by its symbol.
            let mut next: Vec<(SymbolKind, Item)> = closure
                .iter()
                .filter_map(|&(rule, dot)| {
                    a.rhs[usize::from(rule)]
                        .get(usize::from(dot))
                        .map(|&x| (x, (rule, dot + 1)))
                })
                .collect();
            next.sort_unstable();
            next.dedup();
            let mut i = 0;
            while i < next.len() {
                let symbol = next[i].0;
                let j = i + next[i..].iter().take_while(|e| e.0 == symbol).count();
                let kernel: Vec<Item> = next[i..j].iter().map(|e| e.1).collect();
                i = j;
                let raw = if symbol < ntokens {
                    match (spec.act)(state, symbol) {
                        Act::Shift(to) => to,
                        // A precedence declaration chose a reduction, or
                        // an error (`%nonassoc`), over this shift.
                        _ => continue,
                    }
                } else {
                    (spec.goto)(state, symbol)
                };
                let Some(target) = StateId::try_from(raw)
                    .ok()
                    .filter(|&t| usize::from(t) < nstates)
                else {
                    let problem = format!(
                        "state {state}: the transition on {} goes to {raw}, which is not a state",
                        a.name(symbol)
                    );
                    a.problems.push(problem);
                    continue;
                };
                if symbol >= ntokens {
                    a.gotos[s].push((symbol, target));
                }
                let t = usize::from(target);
                a.preds[t].push(state);
                if a.kernels[t].is_empty() {
                    a.kernels[t] = kernel;
                    queue.push_back(target);
                } else if a.kernels[t] != kernel {
                    let problem = format!(
                        "state {target} is reached with two different item sets, one of them \
                         from state {state} on {}",
                        a.name(symbol)
                    );
                    a.problems.push(problem);
                }
            }

            // Every action of the state has its item.
            let mut reductions = Vec::new();
            for kind in 0..ntokens {
                match (spec.act)(state, kind) {
                    Act::Shift(_) if next.binary_search_by_key(&kind, |e| e.0).is_err() => {
                        let problem = format!(
                            "state {state} shifts {}, which no item of it expects",
                            a.name(kind)
                        );
                        a.problems.push(problem);
                    }
                    Act::Reduce(raw) => match RuleId::try_from(raw) {
                        Ok(rule) if (2..=nrules).contains(&rule) => {
                            let len = a.rhs[usize::from(rule)].len() as u16;
                            if !closure.contains(&(rule, len)) {
                                let problem = format!(
                                    "state {state} reduces by {} on {}, but has no item that \
                                     completes it",
                                    a.signature(rule),
                                    a.name(kind)
                                );
                                a.problems.push(problem);
                            }
                            reductions.push(rule);
                        }
                        _ => {
                            let problem = format!(
                                "state {state} reduces by {raw} on {}, which is not a rule",
                                a.name(kind)
                            );
                            a.problems.push(problem);
                        }
                    },
                    _ => {}
                }
            }
            reductions.sort_unstable();
            reductions.dedup();
            a.reductions[s] = reductions;
        }
        for preds in &mut a.preds {
            preds.sort_unstable();
            preds.dedup();
        }
        a
    }

    fn name(&self, kind: SymbolKind) -> &str {
        match kind {
            0 => "$end",
            _ => self
                .names
                .get(usize::from(kind))
                .map_or("?", |s| s.as_str()),
        }
    }

    /// `"lhs: a b c"`, as Bison's report spells a rule.
    fn signature(&self, rule: RuleId) -> String {
        let mut s = format!("{}:", self.name(self.lhs[usize::from(rule)]));
        if self.rhs[usize::from(rule)].is_empty() {
            s.push_str(" %empty");
        }
        for &x in &self.rhs[usize::from(rule)] {
            s.push(' ');
            s.push_str(self.name(x));
        }
        s
    }

    /// The nonterminals that a state's kernel predicts.
    fn predicted(&self, state: StateId) -> Vec<SymbolKind> {
        let mut out = Vec::new();
        for &(rule, dot) in &self.kernels[usize::from(state)] {
            if let Some(&x) = self.rhs[usize::from(rule)].get(usize::from(dot)) {
                if x >= self.ntokens {
                    out.extend_from_slice(&self.predicts[usize::from(x - self.ntokens)]);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The closure of a state: its kernel, then `C: . w` for every rule of
    /// every nonterminal `C` that it predicts.
    fn closure(&self, state: StateId) -> Vec<Item> {
        let mut items = self.kernels[usize::from(state)].clone();
        for nt in self.predicted(state) {
            let rules = &self.rules_of[usize::from(nt - self.ntokens)];
            items.extend(rules.iter().map(|&rule| (rule, 0)));
        }
        items
    }

    /// The symbol that every transition into `state` is on: the one before
    /// the dot of its kernel items. `None` for state 0.
    fn accessing(&self, state: StateId) -> Option<SymbolKind> {
        let &(rule, dot) = self.kernels[usize::from(state)].first()?;
        let before = usize::from(dot).checked_sub(1)?;
        Some(self.rhs[usize::from(rule)][before])
    }

    /// Which nonterminals derive the empty string, by `kind - ntokens`.
    fn nullable(&self) -> Vec<bool> {
        let mut nullable = vec![false; self.rules_of.len()];
        let mut changed = true;
        while changed {
            changed = false;
            for (lhs, rhs) in self.lhs.iter().zip(&self.rhs).skip(1) {
                let n = usize::from(lhs - self.ntokens);
                if !nullable[n]
                    && rhs
                        .iter()
                        .all(|&x| x >= self.ntokens && nullable[usize::from(x - self.ntokens)])
                {
                    nullable[n] = true;
                    changed = true;
                }
            }
        }
        nullable
    }
}

/// Check 2: what disagreed with the items.
fn transition_problems(a: &Automaton) -> Vec<String> {
    let mut problems = a.problems.clone();
    // Bison drops the states that no transition reaches, so every state is
    // checked.
    for (state, kernel) in a.kernels.iter().enumerate() {
        if kernel.is_empty() {
            problems.push(format!("no transition reaches state {state}"));
        }
        // Every kernel item has the same symbol before the dot, the one
        // that the transitions into the state are on.
        let before = |&(rule, dot): &Item| {
            usize::from(dot)
                .checked_sub(1)
                .map(|i| a.rhs[usize::from(rule)][i])
        };
        if kernel.windows(2).any(|w| before(&w[0]) != before(&w[1])) {
            problems.push(format!(
                "state {state}: its items have different symbols before the dot"
            ));
        }
    }
    // State 0 starts every parse, and nothing goes back to it.
    if !a.preds[0].is_empty() {
        problems.push(format!(
            "state 0 is reached from states {:?}",
            &a.preds[0][..a.preds[0].len().min(10)]
        ));
    }
    // The driver accepts in the final state. Its only item is
    // `$accept: <start> $end .`.
    let final_kernel = &a.kernels[usize::from(a.final_state)];
    if final_kernel.as_slice() != [(1, 2)] {
        problems.push(format!(
            "the final state {} holds {final_kernel:?}, not `{} .`",
            a.final_state,
            a.signature(1)
        ));
    }
    problems
}

/// Check 3: the reductions that could pop what their rule did not push, or
/// find no goto; and how many (state, rule) reductions and (reduction,
/// uncovered state) pairs it checked.
fn reduction_problems(a: &Automaton) -> (Vec<String>, usize, usize) {
    let nstates = a.kernels.len();
    let accessing: Vec<Option<SymbolKind>> =
        (0..nstates).map(|s| a.accessing(s as StateId)).collect();
    let mut problems = Vec::new();
    // `seen[q] == round`: q is in the frontier being built.
    let mut seen = vec![0u32; nstates];
    let mut round = 0u32;
    let mut frontier = Vec::new();
    let mut next = Vec::new();
    let (mut reductions, mut pairs) = (0usize, 0usize);
    for state in 0..nstates as StateId {
        for &rule in &a.reductions[usize::from(state)] {
            reductions += 1;
            let rhs = &a.rhs[usize::from(rule)];
            frontier.clear();
            frontier.push(state);
            // Walk back one transition per symbol of the right-hand side,
            // last symbol first: `depth` entries are popped so far.
            for (depth, &symbol) in rhs.iter().rev().enumerate() {
                round += 1;
                next.clear();
                for &p in &frontier {
                    if accessing[usize::from(p)] != Some(symbol) {
                        problems.push(if p == 0 {
                            format!(
                                "state {state} reduces by {}: some path reaches it with a stack \
                                 of {}, too short to pop {} and keep the state below",
                                a.signature(rule),
                                depth + 1,
                                rhs.len()
                            )
                        } else {
                            format!(
                                "state {state} reduces by {}, but {depth} entries down, state \
                                 {p} was entered on {}, not {}",
                                a.signature(rule),
                                accessing[usize::from(p)].map_or("?", |x| a.name(x)),
                                a.name(symbol)
                            )
                        });
                        continue;
                    }
                    for &q in &a.preds[usize::from(p)] {
                        if seen[usize::from(q)] != round {
                            seen[usize::from(q)] = round;
                            next.push(q);
                        }
                    }
                }
                std::mem::swap(&mut frontier, &mut next);
            }
            // The goto on the left-hand side from each state below.
            let lhs = a.lhs[usize::from(rule)];
            for &below in &frontier {
                pairs += 1;
                if a.gotos[usize::from(below)]
                    .binary_search_by_key(&lhs, |g| g.0)
                    .is_err()
                {
                    problems.push(format!(
                        "state {state} reduces by {}, and can uncover state {below}, whose items \
                         predict no goto on {}",
                        a.signature(rule),
                        a.name(lhs)
                    ));
                }
            }
        }
    }
    (problems, reductions, pairs)
}

/// A cycle of the graph `edges` (node to successors), if it has one, as
/// the nodes along it: each has an edge to the next, and the last to the
/// first.
fn find_cycle(edges: &[Vec<usize>]) -> Option<Vec<usize>> {
    let n = edges.len();
    let mut indegree = vec![0usize; n];
    let mut preds = vec![Vec::new(); n];
    for (from, succ) in edges.iter().enumerate() {
        for &to in succ {
            indegree[to] += 1;
            preds[to].push(from);
        }
    }
    // Kahn's algorithm removes every node that no cycle leads to.
    let mut work: Vec<usize> = (0..n).filter(|&v| indegree[v] == 0).collect();
    let mut removed = vec![false; n];
    while let Some(v) = work.pop() {
        removed[v] = true;
        for &to in &edges[v] {
            indegree[to] -= 1;
            if indegree[to] == 0 {
                work.push(to);
            }
        }
    }
    // A node that is left has a predecessor that is left (a successor need
    // not be: the node can come after a cycle). Walk back until a node
    // repeats; the walk, reversed from there, is a cycle.
    let mut v = (0..n).find(|&v| !removed[v])?;
    let mut path = Vec::new();
    let mut at = vec![usize::MAX; n];
    while at[v] == usize::MAX {
        at[v] = path.len();
        path.push(v);
        v = *preds[v].iter().find(|&&p| !removed[p])?;
    }
    let mut cycle = path.split_off(at[v]);
    cycle.reverse();
    Some(cycle)
}

/// Check 4, first half: nonterminals that derive themselves, as the names
/// along a cycle. `X` derives `Y` alone when a rule `X: u Y v` has `u` and
/// `v` that derive the empty string.
fn derivation_cycle(a: &Automaton) -> Option<Vec<String>> {
    let nullable = a.nullable();
    let vanishes = |x: SymbolKind| x >= a.ntokens && nullable[usize::from(x - a.ntokens)];
    let mut edges = vec![Vec::new(); a.rules_of.len()];
    for (lhs, rhs) in a.lhs.iter().zip(&a.rhs).skip(1) {
        for (i, &y) in rhs.iter().enumerate() {
            let others_vanish = rhs.iter().enumerate().all(|(j, &x)| j == i || vanishes(x));
            if y >= a.ntokens && others_vanish {
                edges[usize::from(lhs - a.ntokens)].push(usize::from(y - a.ntokens));
            }
        }
    }
    let cycle = find_cycle(&edges)?;
    Some(
        cycle
            .iter()
            .map(|&n| a.name(n as SymbolKind + a.ntokens).to_owned())
            .collect(),
    )
}

/// Check 4, second half: gotos on nonterminals that derive the empty
/// string that go around in a cycle, as the states along it.
fn nullable_goto_cycle(a: &Automaton) -> Option<Vec<usize>> {
    let nullable = a.nullable();
    let mut edges = vec![Vec::new(); a.kernels.len()];
    for (state, gotos) in a.gotos.iter().enumerate() {
        for &(nt, to) in gotos {
            if nullable[usize::from(nt - a.ntokens)] {
                edges[state].push(usize::from(to));
            }
        }
    }
    find_cycle(&edges)
}

/// The automaton of the build's major.
fn gram_y() -> &'static Automaton {
    static AUTOMATON: OnceLock<Automaton> = OnceLock::new();
    AUTOMATON.get_or_init(|| {
        let nsyms = G::YYNTOKENS + G::YYNNTS;
        let names: Vec<String> = (0..nsyms).map(|k| G::symbol_name(k).to_owned()).collect();
        // Right-hand sides from the signatures, spelled as in Bison's
        // report: `$end` for end of input, `%empty` for none.
        let by_name: HashMap<&str, SymbolKind> =
            (0..nsyms).map(|k| (G::symbol_name(k), k)).collect();
        assert_eq!(
            by_name.len(),
            usize::from(nsyms),
            "{FEATURE}: two symbols share a name"
        );
        let mut rules = vec![(0, Vec::new())];
        for rule in 1..=G::YYNRULES {
            let signature = G::rule_signature(rule);
            let (_, right) = signature
                .split_once(": ")
                .unwrap_or_else(|| panic!("{FEATURE}: rule {rule}: signature {signature:?}"));
            let rhs: Vec<SymbolKind> = match right {
                "%empty" => Vec::new(),
                _ => right
                    .split(' ')
                    .map(|n| match n {
                        "$end" => G::YYEOF_KIND,
                        _ => *by_name
                            .get(n)
                            .unwrap_or_else(|| panic!("{FEATURE}: rule {rule}: no symbol {n}")),
                    })
                    .collect(),
            };
            assert_eq!(
                rhs.len(),
                usize::from(G::r2(rule)),
                "{FEATURE}: rule {rule}: {signature}"
            );
            rules.push((G::r1(rule), rhs));
        }
        Automaton::build(Spec {
            names,
            ntokens: G::YYNTOKENS,
            nstates: G::YYNSTATES,
            final_state: G::YYFINAL,
            rules,
            act: &act,
            goto: &goto_raw,
        })
    })
}

/// Up to the first 20 problems, one per line.
fn report(problems: &[String]) -> String {
    let mut out = format!("{FEATURE}: {} problems\n", problems.len());
    for p in problems.iter().take(20) {
        out.push_str(p);
        out.push('\n');
    }
    out
}

#[test]
fn every_transition_agrees_with_the_items() {
    let problems = transition_problems(gram_y());
    assert!(problems.is_empty(), "{}", report(&problems));
}

#[test]
fn every_reduction_pops_its_rule_and_finds_its_goto() {
    let (problems, reductions, pairs) = reduction_problems(gram_y());
    assert!(problems.is_empty(), "{}", report(&problems));
    println!(
        "{FEATURE}: {reductions} (state, rule) reductions, {pairs} (reduction, uncovered state) \
         pairs"
    );
}

#[test]
fn no_cycle_of_derivations() {
    let a = gram_y();
    if let Some(cycle) = derivation_cycle(a) {
        panic!(
            "{FEATURE}: each of these nonterminals derives the next, and the last the first: {}",
            cycle.join(", ")
        );
    }
    let nullable = a.nullable();
    println!(
        "{FEATURE}: {} of {} nonterminals derive the empty string",
        nullable.iter().filter(|&&n| n).count(),
        nullable.len()
    );
}

#[test]
fn no_cycle_of_gotos_on_nullable_nonterminals() {
    let a = gram_y();
    if let Some(cycle) = nullable_goto_cycle(a) {
        let states: Vec<String> = cycle
            .iter()
            .map(|&s| {
                let on = a.accessing(s as StateId).map_or("?", |x| a.name(x));
                format!("{s} (entered on {on})")
            })
            .collect();
        panic!(
            "{FEATURE}: gotos on nonterminals that derive the empty string go around states {}",
            states.join(", ")
        );
    }
}

/// Three checks of yacc.c's that these tables never fail, which the record
/// of the C coverage gives as the reason that no input takes them (TODO.md
/// item 12, decision D99; gram.c's lines at PostgreSQL 18's pin). The
/// driver keeps the same checks, so nothing here keeps it in bounds:
///
/// - yybackup skips `yycheck` when `yypact[state] + token` is below 0
///   (L30845). That needs a `yypact` below 0 other than `YYPACT_NINF`,
///   since `$end` is token 0.
/// - A goto reads `yytable` only if `yypgoto[nt] + state` is at most
///   `YYLAST` (L53557). Every goto that the driver takes is one that the
///   state's items predict (check 3).
/// - `yyerrlab` tests whether it has a lookahead (L53571). Only a state
///   that reads none, whose `yypact` is `YYPACT_NINF`, could err without
///   one, and each such state has a default reduction.
#[test]
fn yacc_c_lookups_stay_in_bounds_without_their_checks() {
    let a = gram_y();
    for state in 0..G::YYNSTATES {
        let pact = G::pact(state);
        if pact == G::YYPACT_NINF {
            assert_ne!(
                G::defact(state),
                0,
                "{FEATURE}: state {state} reads no lookahead and has no default reduction"
            );
        } else {
            assert!(
                pact >= 0,
                "{FEATURE}: state {state}: yypact is {pact}, so yybackup's index is below 0 on \
                 $end"
            );
        }
        for nt in a.predicted(state) {
            let i = G::pgoto(nt - G::YYNTOKENS) + i32::from(state);
            assert!(
                i <= G::YYLAST,
                "{FEATURE}: state {state}'s goto on {} indexes {i}, past YYLAST",
                a.name(nt)
            );
        }
    }
}

/// The checks, on a toy automaton that each test breaks in one way.
mod toy {
    use super::*;

    /// A toy grammar small enough to check by hand (the same as
    /// `pg-difftest`'s `sentences::automaton` tests use):
    ///
    /// ```text
    /// %nonassoc '<'
    /// %left '+'
    /// S: %empty | E ;
    /// E: E '+' E | E '<' E | 'n' ;
    /// ```
    ///
    /// Symbols: 0 `$end`, 1 `error`, 2 `$undefined`, 3 `'n'`, 4 `'+'`,
    /// 5 `'<'`, 6 `$accept`, 7 `S`, 8 `E`. Rules: 1 `$accept: S $end`,
    /// 2 `S: %empty`, 3 `S: E`, 4 `E: E '+' E`, 5 `E: E '<' E`, 6 `E: 'n'`.
    ///
    /// ```text
    /// state 0  $accept: . S $end      'n' shift 3; default reduce 2; S goto 1, E goto 2
    /// state 1  $accept: S . $end      $end shift 4
    /// state 2  S: E . | E: E . '+' E | E: E . '<' E
    ///                                 '+' shift 5, '<' shift 6; default reduce 3
    /// state 3  E: 'n' .               reduce 6 without a lookahead
    /// state 4  $accept: S $end .      accept
    /// state 5  E: E '+' . E           'n' shift 3; E goto 7
    /// state 6  E: E '<' . E           'n' shift 3; E goto 8
    /// state 7  E: E '+' E . | ...     reduce 4 without a lookahead
    /// state 8  E: E '<' E . | ...     '+' shift 5, '<' error (nonassoc);
    ///                                 default reduce 5
    /// ```
    fn act(state: StateId, kind: SymbolKind) -> Act {
        use Act::*;
        match (state, kind) {
            (4, _) => Accept,
            (0, 3) | (5, 3) | (6, 3) => Shift(3),
            (0, _) => Reduce(2),
            (1, 0) => Shift(4),
            (2, 4) | (8, 4) => Shift(5),
            (2, 5) => Shift(6),
            (2, _) => Reduce(3),
            (3, _) => Reduce(6),
            (7, _) => Reduce(4),
            (8, 5) => Error,
            (8, _) => Reduce(5),
            _ => Error,
        }
    }

    fn goto(state: StateId, nt: SymbolKind) -> i32 {
        match (state, nt) {
            (0, 7) => 1,
            (0, 8) => 2,
            (5, 8) => 7,
            (6, 8) => 8,
            // What yydefgoto would answer for a pair that does not exist.
            _ => 2,
        }
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    fn build(
        act: &dyn Fn(StateId, SymbolKind) -> Act,
        goto: &dyn Fn(StateId, SymbolKind) -> i32,
    ) -> Automaton {
        Automaton::build(Spec {
            names: names(&[
                "$end",
                "error",
                "$undefined",
                "'n'",
                "'+'",
                "'<'",
                "$accept",
                "S",
                "E",
            ]),
            ntokens: 6,
            nstates: 9,
            final_state: 4,
            rules: vec![
                (0, vec![]),
                (6, vec![7, 0]),
                (7, vec![]),
                (7, vec![8]),
                (8, vec![8, 4, 8]),
                (8, vec![8, 5, 8]),
                (8, vec![3]),
            ],
            act,
            goto,
        })
    }

    /// The problems of checks 2 and 3, joined.
    fn problems(a: &Automaton) -> String {
        let mut all = transition_problems(a);
        all.extend(reduction_problems(a).0);
        all.join("\n")
    }

    #[test]
    fn the_toy_passes() {
        let a = build(&act, &goto);
        assert_eq!(problems(&a), "");
        assert_eq!(a.kernels[7], [(4, 1), (4, 3), (5, 1)]);
        // Only the gotos that exist, though `goto` answers for any pair.
        assert_eq!(a.gotos[0], [(7, 1), (8, 2)]);
        assert!(a.gotos[1].is_empty());
        assert_eq!(a.reductions[0], [2]);
        assert_eq!(a.reductions[8], [5]);
        let (_, reductions, pairs) = reduction_problems(&a);
        // States 0, 2, 3, 7 and 8 reduce by one rule each. `E: 'n'`
        // uncovers states 0, 5 and 6, `E: E '+' E` states 0 and 6 (in
        // `n < n + n`), and the others one state each.
        assert_eq!((reductions, pairs), (5, 8));
        assert_eq!(derivation_cycle(&a), None);
        assert_eq!(nullable_goto_cycle(&a), None);
    }

    #[test]
    fn a_reduction_without_its_item_is_found() {
        // State 3 (`E: 'n' .`) reduces by `E: E '+' E`, which would pop
        // three entries where `E: 'n'` pushed one.
        let act = |s, k| if s == 3 { Act::Reduce(4) } else { act(s, k) };
        let found = problems(&build(&act, &goto));
        assert!(
            found.contains(
                "state 3 reduces by E: E '+' E on $end, but has no item that completes it"
            ),
            "{found}"
        );
        assert!(
            found.contains(
                "state 3 reduces by E: E '+' E, but 0 entries down, state 3 was entered on \
                 'n', not E"
            ),
            "{found}"
        );
    }

    #[test]
    fn a_pop_below_the_bottom_is_found() {
        // State 0 reduces by `S: E` on `'+'`: with only state 0 on the
        // stack, the driver would pop the entry below it.
        let act = |s, k| {
            if (s, k) == (0, 4) {
                Act::Reduce(3)
            } else {
                act(s, k)
            }
        };
        let found = problems(&build(&act, &goto));
        assert!(
            found.contains(
                "state 0 reduces by S: E: some path reaches it with a stack of 1, too short to \
                 pop 1 and keep the state below"
            ),
            "{found}"
        );
    }

    #[test]
    fn a_goto_to_the_wrong_state_is_found() {
        // `E: E '+' . E` goes to `E: E '<' E .` on E.
        let goto = |s, nt| if (s, nt) == (5, 8) { 8 } else { goto(s, nt) };
        let found = problems(&build(&act, &goto));
        assert!(
            found.contains("state 8 is reached with two different item sets"),
            "{found}"
        );
    }

    #[test]
    fn a_shift_without_an_item_is_found() {
        let act = |s, k| {
            if (s, k) == (1, 4) {
                Act::Shift(5)
            } else {
                act(s, k)
            }
        };
        let found = problems(&build(&act, &goto));
        assert!(
            found.contains("state 1 shifts '+', which no item of it expects"),
            "{found}"
        );
    }

    #[test]
    fn a_goto_that_the_items_do_not_predict_is_found() {
        // State 8 (`E: E '<' E .`) reduces by `S: E` on `$end`. The state
        // under its E, 6 (`E: E '<' . E`), has no goto on S.
        let act = |s, k| {
            if (s, k) == (8, 0) {
                Act::Reduce(3)
            } else {
                act(s, k)
            }
        };
        let found = problems(&build(&act, &goto));
        assert!(
            found.contains(
                "state 8 reduces by S: E, and can uncover state 6, whose items predict no goto on S"
            ),
            "{found}"
        );
    }

    #[test]
    fn find_cycle_finds_a_cycle_with_nodes_after_it() {
        // 1 -> 2 -> 1, and 2 -> 0. Every node is left after Kahn's
        // algorithm, and 0, where the search starts, has no successor.
        let edges = [vec![], vec![2], vec![1, 0]];
        let cycle = find_cycle(&edges).expect("1 and 2 form a cycle");
        assert!(cycle == [1, 2] || cycle == [2, 1], "{cycle:?}");
        // 3 -> 0 -> 1 -> 2 -> 0: the order of the cycle is the edges'.
        let edges = [vec![1], vec![2], vec![0], vec![0]];
        let cycle = find_cycle(&edges).expect("0, 1 and 2 form a cycle");
        let start = cycle.iter().position(|&v| v == 0).unwrap();
        let mut rotated = cycle[start..].to_vec();
        rotated.extend_from_slice(&cycle[..start]);
        assert_eq!(rotated, [0, 1, 2]);
        assert_eq!(find_cycle(&[vec![1], vec![2], vec![]]), None);
    }

    /// `S: A S 'b' | 'x'; A: %empty`, where states 0 and 2 reduce `A` on
    /// every lookahead, as if a precedence declaration had chosen the
    /// reduction over the shift of `'x'`. On `x`, the driver would push
    /// state 2 until the stack ran out.
    #[test]
    fn a_loop_of_empty_reductions_is_found() {
        let act = |s: StateId, k: SymbolKind| match (s, k) {
            (0, _) | (2, _) => Act::Reduce(4),
            (1, 0) => Act::Shift(3),
            (3, _) => Act::Accept,
            (4, 4) => Act::Shift(5),
            (5, _) => Act::Reduce(2),
            _ => Act::Error,
        };
        let goto = |s: StateId, nt: SymbolKind| match (s, nt) {
            (0, 6) => 1,
            (2, 6) => 4,
            (_, 7) => 2,
            _ => 1,
        };
        let a = Automaton::build(Spec {
            names: names(&[
                "$end",
                "error",
                "$undefined",
                "'x'",
                "'b'",
                "$accept",
                "S",
                "A",
            ]),
            ntokens: 5,
            nstates: 6,
            final_state: 3,
            rules: vec![
                (0, vec![]),
                (5, vec![6, 0]),
                (6, vec![7, 6, 4]),
                (6, vec![3]),
                (7, vec![]),
            ],
            act: &act,
            goto: &goto,
        });
        assert_eq!(problems(&a), "");
        assert_eq!(derivation_cycle(&a), None);
        assert_eq!(nullable_goto_cycle(&a), Some(vec![2]));
    }

    /// `S: A; A: B | 'x'; B: A`, where state 2 (`S: A .` and `B: A .`)
    /// reduces `B: A`. On `x`, the driver would go round states 2 and 3
    /// with the stack's height unchanged.
    #[test]
    fn a_cycle_of_derivations_is_found() {
        let act = |s: StateId, k: SymbolKind| match (s, k) {
            (0, 3) => Act::Shift(4),
            (1, 0) => Act::Shift(5),
            (2, _) => Act::Reduce(5),
            (3, _) => Act::Reduce(3),
            (4, _) => Act::Reduce(4),
            (5, _) => Act::Accept,
            _ => Act::Error,
        };
        let goto = |s: StateId, nt: SymbolKind| match (s, nt) {
            (0, 5) => 1,
            (0, 6) => 2,
            (0, 7) => 3,
            _ => 1,
        };
        let a = Automaton::build(Spec {
            names: names(&[
                "$end",
                "error",
                "$undefined",
                "'x'",
                "$accept",
                "S",
                "A",
                "B",
            ]),
            ntokens: 4,
            nstates: 6,
            final_state: 5,
            rules: vec![
                (0, vec![]),
                (4, vec![5, 0]),
                (5, vec![6]),
                (6, vec![7]),
                (6, vec![3]),
                (7, vec![6]),
            ],
            act: &act,
            goto: &goto,
        });
        assert_eq!(problems(&a), "");
        let cycle = derivation_cycle(&a).expect("A derives B and B derives A");
        assert!(cycle == ["A", "B"] || cycle == ["B", "A"], "{cycle:?}");
        assert_eq!(nullable_goto_cycle(&a), None);
    }
}
