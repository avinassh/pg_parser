//! The automaton as data: gram.y's rules, read back from the generated
//! tables; each state's action row and gotos; and each state's LR(0) items,
//! which the tables do not hold and [`Automaton::build`] reconstructs.
//!
//! ## Why the items
//!
//! The tables say what the parser does, not why: `yypgoto`/`yydefgoto`
//! answer for every (state, nonterminal) pair, including pairs the
//! automaton never meets, and a state's row does not say which rules are
//! under way. The generator needs both: which gotos exist (to walk from
//! state 0 over shifts and gotos), and which items a state holds (to finish
//! a sentence from any stack). Bison's states are LR(0) item sets, and an
//! LR(0) state is determined by its kernel, so the kernels follow from the
//! transitions alone:
//!
//! ```text
//! kernel(0) = { $accept: . parse_toplevel $end }
//! for each reached state q, in BFS order:
//!     closure(q) = kernel(q) + { C: . w  |  C is predicted in q }
//!     for each symbol X after a dot in closure(q):
//!         target = shift on X in q's row (X a terminal; none if a
//!                  precedence resolution removed it), or goto(q, X)
//!         kernel(target) = { A: a X . b  |  A: a . X b in closure(q) }
//!                          (and it must equal what other paths gave)
//! ```
//!
//! [`Automaton::build`] then checks the reconstruction against the tables:
//! every shift has an item with its terminal after the dot, every reduction
//! (explicit or default) has its completed item, and every transition into
//! a state gives the same kernel. A state no transition reaches keeps an
//! empty kernel; gram.y has none (`tests::gram_y_facts`).
//!
//! ## Actions that always raise
//!
//! One thing comes from the actions rather than the tables: nine of
//! gram.y's actions raise an error on every path (`CREATE ASSERTION`,
//! `MATCH PARTIAL`, `LIMIT #,#`), so no parse goes on after a reduction by
//! their rule. [`Automaton::gram_y`] marks them, from `pg_parser`'s
//! registry of actions, and [`Automaton::raises`] says which they are.
//! The tables still reduce them, and only what is about the parser's
//! actions looks at the mark: the cheapest yields leave such a rule out
//! where its nonterminal has another (`super::derive::Yields`), and
//! `super::reach` stops after it (decision D90).

use std::collections::VecDeque;

use pg_grammar_tables::{Active, Grammar, RuleId, StateId, SymbolKind, TokenCode};

/// One entry of a state's action row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Act {
    Shift(StateId),
    Reduce(RuleId),
    /// `YYTABLE_NINF`: an explicit syntax error. In gram.y these come from
    /// `%nonassoc`: 181 (state, terminal) pairs in PG 18, which share 63
    /// slots of `yytable`.
    Error,
}

/// An LR(0) item: a rule and how much of its right-hand side is behind the
/// dot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Item {
    pub rule: RuleId,
    pub dot: u16,
}

/// The raw material of an [`Automaton`]: what the tables say, before the
/// items are reconstructed. [`Automaton::from_grammar`] fills it from the
/// generated tables; the tests fill it by hand for a toy grammar.
pub struct Spec<'a> {
    /// Bison's name for each symbol kind, terminals first.
    pub names: Vec<String>,
    /// `YYNTOKENS`.
    pub ntokens: u16,
    /// The external token code of each terminal kind, where there is one.
    pub code_of: Vec<Option<TokenCode>>,
    /// Left- and right-hand side of each rule, indexed by [`RuleId`]; rule 0
    /// is unused and rule 1 is `$accept: <start> $end`.
    pub rules: Vec<(SymbolKind, Vec<SymbolKind>)>,
    /// Each state's explicit actions, by terminal kind.
    pub rows: Vec<Vec<(SymbolKind, Act)>>,
    /// `yydefact`: each state's default reduction, 0 for none.
    pub defact: Vec<RuleId>,
    /// Whether the state decides without a lookahead (`yypact` is
    /// `YYPACT_NINF`).
    pub consistent: Vec<bool>,
    /// `YYFINAL`.
    pub final_state: StateId,
    /// `goto(state, nonterminal kind)`. Called only for pairs the items
    /// show exist.
    pub goto: &'a dyn Fn(StateId, SymbolKind) -> StateId,
}

/// The automaton of one grammar, with its items.
pub struct Automaton {
    ntokens: u16,
    nstates: u16,
    final_state: StateId,
    names: Vec<String>,
    code_of: Vec<Option<TokenCode>>,
    lhs: Vec<SymbolKind>,
    /// `rhs[rhs_start[r]..rhs_start[r + 1]]` is rule `r`'s right-hand side.
    rhs_start: Vec<usize>,
    rhs: Vec<SymbolKind>,
    /// The rules of each nonterminal, indexed by `kind - ntokens`.
    rules_of: Vec<Vec<RuleId>>,
    rows: Vec<Vec<(SymbolKind, Act)>>,
    defact: Vec<RuleId>,
    consistent: Vec<bool>,
    /// The gotos that exist, by state, sorted by nonterminal.
    gotos: Vec<Vec<(SymbolKind, StateId)>>,
    /// Each state's kernel items, sorted; empty if no transition reaches it.
    kernels: Vec<Vec<Item>>,
    /// For each nonterminal (by index), the nonterminals that can begin one
    /// of its derivations, itself included (the reflexive, transitive
    /// left-corner relation), as a bit set over nonterminal indices.
    left_corners: Vec<Vec<u64>>,
    /// By rule: the action raises on every path (module docs).
    raises: Vec<bool>,
}

impl Automaton {
    /// The automaton of the build's gram.y, with the rules whose action
    /// always raises marked (module docs).
    pub fn gram_y() -> Result<Automaton, String> {
        let mut a = Automaton::from_grammar::<Active>()?;
        for action in pg_parser::actions::registry::table() {
            if action.raises {
                let rule = action.rule;
                if rule > a.nrules() || a.signature(rule) != action.signature {
                    return Err(format!(
                        "the registry of actions names rule {rule} {:?}, which the tables \
                         do not have",
                        action.signature
                    ));
                }
                a.raises[usize::from(rule)] = true;
            }
        }
        Ok(a)
    }

    /// The automaton of grammar `G`, from its generated tables.
    pub fn from_grammar<G: Grammar>() -> Result<Automaton, String> {
        let ntokens = G::YYNTOKENS;
        let nsyms = ntokens + G::YYNNTS;
        let names: Vec<String> = (0..nsyms).map(|k| G::symbol_name(k).to_owned()).collect();

        let mut code_of = vec![None; usize::from(ntokens)];
        for code in 0..=G::YYMAXUTOK {
            let kind = G::translate(code);
            // 256 is `YYerror`, which no lexer returns (driver.rs docs).
            if kind != G::YYUNDEF_KIND && code != 256 {
                code_of[usize::from(kind)].get_or_insert(code);
            }
        }

        // Right-hand sides from the rule signatures ("lhs: a b c"), spelled
        // as in Bison's report: `$end` for end of input, `%empty` for an
        // empty right-hand side, `'='` for character tokens.
        let by_name: std::collections::HashMap<&str, SymbolKind> =
            (0..nsyms).map(|k| (G::symbol_name(k), k)).collect();
        let lookup = |name: &str| -> Result<SymbolKind, String> {
            match name {
                "$end" => Ok(G::YYEOF_KIND),
                _ => by_name
                    .get(name)
                    .copied()
                    .ok_or_else(|| format!("no symbol is named {name:?}")),
            }
        };
        let mut rules = vec![(0, Vec::new())];
        for rule in 1..=G::YYNRULES {
            let signature = G::rule_signature(rule);
            let (lhs, right) = signature
                .split_once(": ")
                .ok_or_else(|| format!("rule {rule}: bad signature {signature:?}"))?;
            let rhs: Vec<SymbolKind> = if right == "%empty" {
                Vec::new()
            } else {
                right.split(' ').map(lookup).collect::<Result<_, _>>()?
            };
            if lookup(lhs)? != G::r1(rule) || rhs.len() != usize::from(G::r2(rule)) {
                return Err(format!(
                    "rule {rule}: signature {signature:?} disagrees with yyr1/yyr2"
                ));
            }
            rules.push((G::r1(rule), rhs));
        }

        let nstates = G::YYNSTATES;
        let mut rows = Vec::with_capacity(usize::from(nstates));
        let mut consistent = Vec::with_capacity(usize::from(nstates));
        let mut defact = Vec::with_capacity(usize::from(nstates));
        for state in 0..nstates {
            let pact = G::pact(state);
            let mut row = Vec::new();
            if pact != G::YYPACT_NINF {
                for t in 0..ntokens {
                    let i = pact + i32::from(t);
                    if !(0..=G::YYLAST).contains(&i) || G::check(i as usize) != i32::from(t) {
                        continue;
                    }
                    let value = G::table(i as usize);
                    let act = if value > 0 {
                        Act::Shift(to_u16(value, "shift target")?)
                    } else if value == G::YYTABLE_NINF {
                        Act::Error
                    } else {
                        Act::Reduce(to_u16(-value, "rule")?)
                    };
                    row.push((t, act));
                }
            }
            rows.push(row);
            consistent.push(pact == G::YYPACT_NINF);
            defact.push(G::defact(state));
        }

        let goto = |state: StateId, nt: SymbolKind| -> StateId {
            let n = nt - ntokens;
            let i = G::pgoto(n) + i32::from(state);
            if (0..=G::YYLAST).contains(&i) && G::check(i as usize) == i32::from(state) {
                G::table(i as usize) as StateId
            } else {
                G::defgoto(n)
            }
        };
        Automaton::build(Spec {
            names,
            ntokens,
            code_of,
            rules,
            rows,
            defact,
            consistent,
            final_state: G::YYFINAL,
            goto: &goto,
        })
    }

    /// Reconstructs the items (module docs) and checks them against the
    /// tables.
    pub fn build(spec: Spec<'_>) -> Result<Automaton, String> {
        let ntokens = spec.ntokens;
        let nsyms = spec.names.len();
        let nnts = nsyms
            .checked_sub(usize::from(ntokens))
            .ok_or("fewer symbols than terminals")?;
        let nstates = spec.rows.len();
        if spec.defact.len() != nstates || spec.consistent.len() != nstates {
            return Err("rows, defact and consistent differ in length".into());
        }
        let nstates16 = to_u16(nstates as i32, "state count")?;

        let mut lhs = Vec::with_capacity(spec.rules.len());
        let mut rhs_start = Vec::with_capacity(spec.rules.len() + 1);
        let mut rhs = Vec::new();
        let mut rules_of = vec![Vec::new(); nnts];
        for (rule, (l, r)) in spec.rules.iter().enumerate() {
            lhs.push(*l);
            rhs_start.push(rhs.len());
            rhs.extend_from_slice(r);
            if rule >= 1 {
                let nt = usize::from(*l)
                    .checked_sub(usize::from(ntokens))
                    .filter(|&n| n < nnts)
                    .ok_or_else(|| format!("rule {rule}: left-hand side is not a nonterminal"))?;
                rules_of[nt].push(rule as RuleId);
            }
            if r.iter().any(|&s| usize::from(s) >= nsyms) {
                return Err(format!("rule {rule}: unknown symbol"));
            }
        }
        rhs_start.push(rhs.len());

        // Direct left corners, then their reflexive-transitive closure, one
        // work list per nonterminal.
        let words = nnts.div_ceil(64);
        let mut direct = vec![Vec::new(); nnts];
        for (l, r) in spec.rules.iter().skip(1) {
            if let Some(&first) = r.first() {
                if first >= ntokens {
                    direct[usize::from(*l - ntokens)].push(usize::from(first - ntokens));
                }
            }
        }
        let mut left_corners = vec![vec![0u64; words]; nnts];
        for (nt, set) in left_corners.iter_mut().enumerate() {
            let mut work = vec![nt];
            set[nt / 64] |= 1 << (nt % 64);
            while let Some(n) = work.pop() {
                for &m in &direct[n] {
                    if set[m / 64] & (1 << (m % 64)) == 0 {
                        set[m / 64] |= 1 << (m % 64);
                        work.push(m);
                    }
                }
            }
        }

        let mut automaton = Automaton {
            ntokens,
            nstates: nstates16,
            final_state: spec.final_state,
            names: spec.names,
            code_of: spec.code_of,
            lhs,
            rhs_start,
            rhs,
            rules_of,
            rows: spec.rows,
            defact: spec.defact,
            consistent: spec.consistent,
            gotos: vec![Vec::new(); nstates],
            kernels: vec![Vec::new(); nstates],
            left_corners,
            raises: Vec::new(),
        };
        automaton.raises = vec![false; usize::from(automaton.nrules()) + 1];
        automaton.reconstruct_items(spec.goto)?;
        automaton.check_items()?;
        Ok(automaton)
    }

    /// Kernels by BFS from state 0 over the transitions (module docs).
    fn reconstruct_items(
        &mut self,
        goto: &dyn Fn(StateId, SymbolKind) -> StateId,
    ) -> Result<(), String> {
        let nstates = usize::from(self.nstates);
        if self.rules_of.is_empty() || self.lhs.len() < 2 {
            return Err("no rules".into());
        }
        self.kernels[0] = vec![Item { rule: 1, dot: 0 }];
        let mut queue = VecDeque::from([0 as StateId]);
        while let Some(state) = queue.pop_front() {
            // Items with a symbol after the dot, keyed by that symbol.
            let mut next: Vec<(SymbolKind, Item)> = self
                .closure(state)
                .into_iter()
                .filter_map(|item| {
                    self.rhs(item.rule).get(usize::from(item.dot)).map(|&x| {
                        (
                            x,
                            Item {
                                rule: item.rule,
                                dot: item.dot + 1,
                            },
                        )
                    })
                })
                .collect();
            next.sort_unstable();
            let mut i = 0;
            while i < next.len() {
                let symbol = next[i].0;
                let mut j = i;
                while j < next.len() && next[j].0 == symbol {
                    j += 1;
                }
                let kernel: Vec<Item> = next[i..j].iter().map(|&(_, item)| item).collect();
                i = j;
                let target = if symbol < self.ntokens {
                    match self.action_entry(state, symbol) {
                        Some(Act::Shift(target)) => target,
                        // A precedence resolution removed this shift, or
                        // (for $end) Bison accepts through it.
                        _ if symbol != 0 => continue,
                        _ => match self.row(state).iter().find(|e| e.0 == 0) {
                            Some(&(_, Act::Shift(target))) => target,
                            _ => continue,
                        },
                    }
                } else {
                    let target = goto(state, symbol);
                    if usize::from(target) >= nstates {
                        return Err(format!("goto({state}, {symbol}) = {target} is not a state"));
                    }
                    self.gotos[usize::from(state)].push((symbol, target));
                    target
                };
                let slot = &mut self.kernels[usize::from(target)];
                if slot.is_empty() {
                    *slot = kernel;
                    queue.push_back(target);
                } else if *slot != kernel {
                    return Err(format!(
                        "state {target} is reached with two different kernels (from state {state} on {})",
                        self.name(symbol)
                    ));
                }
            }
        }
        Ok(())
    }

    /// Every action in the tables must have its item.
    fn check_items(&self) -> Result<(), String> {
        for state in 0..self.nstates {
            if self.kernels[usize::from(state)].is_empty() {
                continue;
            }
            let closure = self.closure(state);
            let has_complete = |rule: RuleId| {
                closure
                    .iter()
                    .any(|i| i.rule == rule && usize::from(i.dot) == self.rhs(rule).len())
            };
            for &(t, act) in self.row(state) {
                let ok = match act {
                    Act::Shift(_) => closure
                        .iter()
                        .any(|i| self.rhs(i.rule).get(usize::from(i.dot)) == Some(&t)),
                    Act::Reduce(rule) => has_complete(rule),
                    Act::Error => true,
                };
                if !ok {
                    return Err(format!(
                        "state {state}: the action on {} has no item",
                        self.name(t)
                    ));
                }
            }
            let default = self.defact(state);
            if default != 0 && !has_complete(default) {
                return Err(format!(
                    "state {state}: default reduction {default} has no completed item"
                ));
            }
        }
        Ok(())
    }

    /// `YYNTOKENS`: symbol kinds below this are terminals.
    pub fn ntokens(&self) -> u16 {
        self.ntokens
    }

    /// Number of states.
    pub fn nstates(&self) -> u16 {
        self.nstates
    }

    /// `YYFINAL`.
    pub fn final_state(&self) -> StateId {
        self.final_state
    }

    /// The highest rule number (`YYNRULES`).
    pub fn nrules(&self) -> RuleId {
        (self.lhs.len() - 1) as RuleId
    }

    /// Number of nonterminals.
    pub fn nnts(&self) -> usize {
        self.rules_of.len()
    }

    /// Whether `symbol` is a terminal.
    pub fn is_terminal(&self, symbol: SymbolKind) -> bool {
        symbol < self.ntokens
    }

    /// Bison's name for a symbol.
    pub fn name(&self, symbol: SymbolKind) -> &str {
        self.names
            .get(usize::from(symbol))
            .map_or("?", |s| s.as_str())
    }

    /// The symbol Bison names `name`.
    pub fn symbol(&self, name: &str) -> Option<SymbolKind> {
        self.names
            .iter()
            .position(|n| n == name)
            .map(|k| k as SymbolKind)
    }

    /// The external token code of a terminal.
    pub fn code_of(&self, terminal: SymbolKind) -> Option<TokenCode> {
        self.code_of.get(usize::from(terminal)).copied().flatten()
    }

    /// A rule's left-hand side.
    pub fn lhs(&self, rule: RuleId) -> SymbolKind {
        self.lhs[usize::from(rule)]
    }

    /// A rule's right-hand side.
    pub fn rhs(&self, rule: RuleId) -> &[SymbolKind] {
        let r = usize::from(rule);
        &self.rhs[self.rhs_start[r]..self.rhs_start[r + 1]]
    }

    /// The rules of nonterminal `nt`.
    pub fn rules_of(&self, nt: SymbolKind) -> &[RuleId] {
        &self.rules_of[usize::from(nt - self.ntokens)]
    }

    /// Whether `rule`'s action raises on every path (module docs); never
    /// for an automaton that [`Automaton::gram_y`] did not build.
    pub fn raises(&self, rule: RuleId) -> bool {
        self.raises.get(usize::from(rule)).copied().unwrap_or(false)
    }

    /// Marks `rule` as one whose action always raises, as a test's toy
    /// grammar needs.
    #[cfg(test)]
    pub(crate) fn mark_raises(&mut self, rule: RuleId) {
        self.raises[usize::from(rule)] = true;
    }

    /// `"lhs: a b c"`, as in the rule signatures.
    pub fn signature(&self, rule: RuleId) -> String {
        let mut s = format!("{}:", self.name(self.lhs(rule)));
        if self.rhs(rule).is_empty() {
            s.push_str(" %empty");
        }
        for &x in self.rhs(rule) {
            s.push(' ');
            s.push_str(if x == 0 { "$end" } else { self.name(x) });
        }
        s
    }

    /// The explicit actions of a state, sorted by terminal.
    pub fn row(&self, state: StateId) -> &[(SymbolKind, Act)] {
        &self.rows[usize::from(state)]
    }

    /// The explicit action of `state` on `terminal`, if its row has one.
    pub fn action_entry(&self, state: StateId, terminal: SymbolKind) -> Option<Act> {
        let row = self.row(state);
        row.binary_search_by_key(&terminal, |e| e.0)
            .ok()
            .map(|i| row[i].1)
    }

    /// `yydefact`.
    pub fn defact(&self, state: StateId) -> RuleId {
        self.defact[usize::from(state)]
    }

    /// Whether `state` decides without reading a lookahead.
    pub fn consistent(&self, state: StateId) -> bool {
        self.consistent[usize::from(state)]
    }

    /// Whether `state` rejects the lookahead `terminal`: an error entry,
    /// or no entry and no default reduction. A state that decides without
    /// a lookahead rejects none.
    pub fn rejects(&self, state: StateId, terminal: SymbolKind) -> bool {
        !self.consistent(state)
            && match self.action_entry(state, terminal) {
                Some(Act::Error) => true,
                Some(_) => false,
                None => self.defact(state) == 0,
            }
    }

    /// `goto(state, nt)`, if the automaton has that transition.
    pub fn goto(&self, state: StateId, nt: SymbolKind) -> Option<StateId> {
        let gotos = &self.gotos[usize::from(state)];
        gotos
            .binary_search_by_key(&nt, |e| e.0)
            .ok()
            .map(|i| gotos[i].1)
    }

    /// The gotos of a state, sorted by nonterminal.
    pub fn gotos(&self, state: StateId) -> &[(SymbolKind, StateId)] {
        &self.gotos[usize::from(state)]
    }

    /// A state's kernel items; empty if the state is unreachable.
    pub fn kernel(&self, state: StateId) -> &[Item] {
        &self.kernels[usize::from(state)]
    }

    /// The symbol every transition into `state` is on (the one before the
    /// dot in its kernel items); `None` for state 0.
    pub fn accessing(&self, state: StateId) -> Option<SymbolKind> {
        let item = self.kernel(state).first()?;
        let dot = usize::from(item.dot).checked_sub(1)?;
        self.rhs(item.rule).get(dot).copied()
    }

    /// Whether any transition reaches `state` (state 0 counts as reached).
    pub fn reached(&self, state: StateId) -> bool {
        !self.kernels[usize::from(state)].is_empty()
    }

    /// The nonterminals predicted in `state`: those that can begin what
    /// follows a dot in its kernel.
    pub fn predicted(&self, state: StateId) -> Vec<SymbolKind> {
        let words = self.nnts().div_ceil(64);
        let mut set = vec![0u64; words];
        for item in self.kernel(state) {
            if let Some(&x) = self.rhs(item.rule).get(usize::from(item.dot)) {
                if x >= self.ntokens {
                    for (w, bits) in set
                        .iter_mut()
                        .zip(&self.left_corners[usize::from(x - self.ntokens)])
                    {
                        *w |= bits;
                    }
                }
            }
        }
        let mut out = Vec::new();
        for (w, &bits) in set.iter().enumerate() {
            let mut b = bits;
            while b != 0 {
                let i = b.trailing_zeros() as usize;
                b &= b - 1;
                out.push((w * 64 + i) as SymbolKind + self.ntokens);
            }
        }
        out
    }

    /// The closure of a state: its kernel, then `C: . w` for every
    /// predicted `C`.
    pub fn closure(&self, state: StateId) -> Vec<Item> {
        let mut items = self.kernel(state).to_vec();
        for nt in self.predicted(state) {
            items.extend(self.rules_of(nt).iter().map(|&rule| Item { rule, dot: 0 }));
        }
        items
    }
}

fn to_u16(value: i32, what: &str) -> Result<u16, String> {
    u16::try_from(value).map_err(|_| format!("{what} {value} does not fit in a u16"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A toy grammar small enough to check by hand:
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
    /// state 7  E: E '+' E . | ...     reduce 4 without a lookahead ('+' is
    ///                                 left-associative and binds tighter than '<')
    /// state 8  E: E '<' E . | ...     '+' shift 5, '<' error (nonassoc);
    ///                                 default reduce 5
    /// ```
    pub(crate) fn toy() -> Automaton {
        let names = [
            "$end",
            "error",
            "$undefined",
            "'n'",
            "'+'",
            "'<'",
            "$accept",
            "S",
            "E",
        ];
        let goto = |state: StateId, nt: SymbolKind| match (state, nt) {
            (0, 7) => 1,
            (0, 8) => 2,
            (5, 8) => 7,
            (6, 8) => 8,
            // What yydefgoto would answer for a pair that does not exist.
            _ => 2,
        };
        use Act::*;
        Automaton::build(Spec {
            names: names.iter().map(|s| s.to_string()).collect(),
            ntokens: 6,
            code_of: vec![
                Some(0),
                None,
                None,
                Some(258),
                Some(u16::from(b'+')),
                Some(u16::from(b'<')),
            ],
            rules: vec![
                (0, vec![]),
                (6, vec![7, 0]),
                (7, vec![]),
                (7, vec![8]),
                (8, vec![8, 4, 8]),
                (8, vec![8, 5, 8]),
                (8, vec![3]),
            ],
            rows: vec![
                vec![(3, Shift(3))],
                vec![(0, Shift(4))],
                vec![(4, Shift(5)), (5, Shift(6))],
                vec![],
                vec![],
                vec![(3, Shift(3))],
                vec![(3, Shift(3))],
                vec![],
                vec![(4, Shift(5)), (5, Error)],
            ],
            defact: vec![2, 0, 3, 6, 0, 0, 0, 4, 5],
            consistent: vec![false, false, false, true, true, false, false, true, false],
            final_state: 4,
            goto: &goto,
        })
        .expect("the toy automaton is consistent")
    }

    /// A toy grammar with a state that two contexts share, as gram.y's
    /// `select_fetch_first_value: '+' I_or_F_const .` is shared by `OFFSET`
    /// and `FETCH FIRST`:
    ///
    /// ```text
    /// S: 'a' Q 'u' | 'a' 'm' E | 'b' Q W ;
    /// Q: 'm' K ;
    /// E: 'k' ;
    /// K: 'k' ;
    /// W: 'u' | 'v' ;
    /// ```
    ///
    /// Symbols: 0 `$end`, 1 `error`, 2 `$undefined`, 3 `'a'`, 4 `'b'`,
    /// 5 `'m'`, 6 `'k'`, 7 `'u'`, 8 `'v'`, 9 `$accept`, 10 `S`, 11 `Q`,
    /// 12 `E`, 13 `K`, 14 `W`. Rules: 1 `$accept: S $end`, 2 `S: 'a' Q
    /// 'u'`, 3 `S: 'a' 'm' E`, 4 `S: 'b' Q W`, 5 `E: 'k'`, 6 `K: 'k'`,
    /// 7 `Q: 'm' K`, 8 `W: 'u'`, 9 `W: 'v'`.
    ///
    /// ```text
    /// state 0   $accept: . S $end             'a' shift 2, 'b' shift 3; S goto 1
    /// state 1   $accept: S . $end             $end shift 4
    /// state 2   S: 'a' . Q 'u' | 'a' . 'm' E  'm' shift 5; Q goto 6
    /// state 3   S: 'b' . Q W                  'm' shift 7; Q goto 8
    /// state 4   $accept: S $end .             accept
    /// state 5   S: 'a' 'm' . E | Q: 'm' . K   'k' shift 9; E goto 10, K goto 11
    /// state 6   S: 'a' Q . 'u'                'u' shift 12
    /// state 7   Q: 'm' . K                    'k' shift 13; K goto 11
    /// state 8   S: 'b' Q . W                  'u' shift 14, 'v' shift 15; W goto 16
    /// state 9   E: 'k' . | K: 'k' .           'u' reduce 6; default reduce 5
    /// state 10  S: 'a' 'm' E .                reduce 3 without a lookahead
    /// state 11  Q: 'm' K .                    reduce 7 without a lookahead
    /// state 12  S: 'a' Q 'u' .               reduce 2 without a lookahead
    /// state 13  K: 'k' .                      reduce 6 without a lookahead
    /// state 14  W: 'u' .                      reduce 8 without a lookahead
    /// state 15  W: 'v' .                      reduce 9 without a lookahead
    /// state 16  S: 'b' Q W .                  reduce 4 without a lookahead
    /// ```
    ///
    /// After `a m k` the tables reduce `K` only on `'u'`, so state 11,
    /// which both contexts reach, leads to state 6 only on `'u'`, which
    /// state 6 shifts; after `b m k` they reduce it on any token.
    pub(crate) fn shared() -> Automaton {
        let names = [
            "$end",
            "error",
            "$undefined",
            "'a'",
            "'b'",
            "'m'",
            "'k'",
            "'u'",
            "'v'",
            "$accept",
            "S",
            "Q",
            "E",
            "K",
            "W",
        ];
        let goto = |state: StateId, nt: SymbolKind| match (state, nt) {
            (2, 11) => 6,
            (3, 11) => 8,
            (5, 12) => 10,
            (5 | 7, 13) => 11,
            (8, 14) => 16,
            _ => 1,
        };
        use Act::*;
        Automaton::build(Spec {
            names: names.iter().map(|s| s.to_string()).collect(),
            ntokens: 9,
            code_of: [0, 0, 0, b'a', b'b', b'm', b'k', b'u', b'v']
                .iter()
                .enumerate()
                .map(|(i, &c)| match i {
                    0 => Some(0),
                    1 | 2 => None,
                    _ => Some(u16::from(c)),
                })
                .collect(),
            rules: vec![
                (0, vec![]),
                (9, vec![10, 0]),
                (10, vec![3, 11, 7]),
                (10, vec![3, 5, 12]),
                (10, vec![4, 11, 14]),
                (12, vec![6]),
                (13, vec![6]),
                (11, vec![5, 13]),
                (14, vec![7]),
                (14, vec![8]),
            ],
            rows: vec![
                vec![(3, Shift(2)), (4, Shift(3))],
                vec![(0, Shift(4))],
                vec![(5, Shift(5))],
                vec![(5, Shift(7))],
                vec![],
                vec![(6, Shift(9))],
                vec![(7, Shift(12))],
                vec![(6, Shift(13))],
                vec![(7, Shift(14)), (8, Shift(15))],
                vec![(7, Reduce(6))],
                vec![],
                vec![],
                vec![],
                vec![],
                vec![],
                vec![],
                vec![],
            ],
            defact: vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 5, 3, 7, 2, 6, 8, 9, 4],
            consistent: (0..17).map(|s| s == 4 || s >= 10).collect(),
            final_state: 4,
            goto: &goto,
        })
        .expect("the shared toy automaton is consistent")
    }

    #[test]
    fn toy_items() {
        let a = toy();
        let item = |rule, dot| Item { rule, dot };
        assert_eq!(a.kernel(0), [item(1, 0)]);
        assert_eq!(a.kernel(2), [item(3, 1), item(4, 1), item(5, 1)]);
        assert_eq!(a.kernel(7), [item(4, 1), item(4, 3), item(5, 1)]);
        assert_eq!(a.kernel(4), [item(1, 2)]);
        assert_eq!(a.predicted(0), [7, 8]);
        assert_eq!(a.predicted(5), [8]);
        assert!(a.predicted(7).is_empty());
        // Only the gotos that exist, though yydefgoto answers for any pair.
        assert_eq!(a.gotos(0), [(7, 1), (8, 2)]);
        assert_eq!(a.goto(5, 7), None);
        assert_eq!(a.goto(6, 8), Some(8));
        assert!((0..a.nstates()).all(|s| a.reached(s)));
        assert_eq!(a.accessing(0), None);
        assert_eq!(a.accessing(5), Some(4));
        assert_eq!(a.accessing(7), Some(8));
        assert_eq!(a.signature(4), "E: E '+' E");
        assert_eq!(a.signature(2), "S: %empty");
        assert_eq!(a.signature(1), "$accept: S $end");
    }

    #[test]
    fn shared_items() {
        let a = shared();
        let item = |rule, dot| Item { rule, dot };
        assert_eq!(a.kernel(5), [item(3, 2), item(7, 1)]);
        assert_eq!(a.kernel(7), [item(7, 1)]);
        assert_eq!(a.kernel(9), [item(5, 1), item(6, 1)]);
        assert_eq!(a.kernel(11), [item(7, 2)]);
        assert_eq!(a.gotos(5), [(12, 10), (13, 11)]);
        assert_eq!(a.gotos(7), [(13, 11)]);
        assert!((0..a.nstates()).all(|s| a.reached(s)));
    }

    /// The tokens a state's row rejects: none in a state that decides
    /// without a lookahead, and in a state with a default reduction only
    /// those of its error entries.
    #[test]
    fn toy_rejects() {
        let a = toy();
        let rejected = |s| -> Vec<SymbolKind> { (0..6).filter(|&t| a.rejects(s, t)).collect() };
        assert!(rejected(0).is_empty() && rejected(2).is_empty());
        assert!(rejected(3).is_empty() && rejected(7).is_empty());
        assert_eq!(rejected(1), [1, 2, 3, 4, 5]);
        assert_eq!(rejected(5), [0, 1, 2, 4, 5]);
        // `%nonassoc '<'`: an explicit error entry beside a default
        // reduction.
        assert_eq!(rejected(8), [5]);
    }

    #[test]
    fn a_table_without_its_item_is_refused() {
        let goto = |_: StateId, _: SymbolKind| 1;
        let spec = Spec {
            names: ["$end", "a", "$accept", "S"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            ntokens: 2,
            code_of: vec![Some(0), Some(258)],
            rules: vec![(0, vec![]), (2, vec![3, 0]), (3, vec![1])],
            // State 0 shifts $end, but no item has $end after the dot there.
            rows: vec![vec![(0, Act::Shift(1)), (1, Act::Shift(2))], vec![], vec![]],
            defact: vec![0, 0, 2],
            consistent: vec![false, true, true],
            final_state: 3,
            goto: &goto,
        };
        assert!(Automaton::build(spec).is_err());
    }

    /// Facts about gram.y's automaton that the generator relies on.
    #[test]
    fn gram_y_facts() {
        use pg_grammar_tables::Active;
        use pg_grammar_tables::Grammar;
        let a = crate::sentences::fixture::gram_y();
        assert_eq!(a.nrules(), Active::YYNRULES);
        // Every state is reached by some transition in the tables.
        assert_eq!((0..a.nstates()).filter(|&s| !a.reached(s)).count(), 0);
        // The accepting state holds only `$accept: parse_toplevel $end .`.
        assert_eq!(a.kernel(a.final_state()), [Item { rule: 1, dot: 2 }]);
        // No action entry is 0 (the driver would read it as rule 0).
        assert!((0..a.nstates()).all(|s| a.row(s).iter().all(|e| e.1 != Act::Reduce(0))));
        // The 63 explicit error slots of yytable (pg-grammar-tables' crate
        // docs) serve 181 (state, terminal) pairs: Bison gives states with
        // equal rows one row.
        let slots = (0..=Active::YYLAST as usize)
            .filter(|&i| Active::table(i) == Active::YYTABLE_NINF)
            .count();
        assert_eq!(slots, 63);
        let errors: usize = (0..a.nstates())
            .map(|s| a.row(s).iter().filter(|e| e.1 == Act::Error).count())
            .sum();
        assert_eq!(errors, 181);
    }

    #[test]
    fn nine_actions_of_gram_y_always_raise() {
        let a = crate::sentences::fixture::gram_y();
        let raising: Vec<String> = (1..=a.nrules())
            .filter(|&r| a.raises(r))
            .map(|r| a.signature(r))
            .collect();
        assert_eq!(
            raising,
            [
                "AlterOptRoleElem: UNENCRYPTED PASSWORD Sconst",
                "set_rest_more: CATALOG_P Sconst",
                "key_match: MATCH PARTIAL",
                "create_extension_opt_item: FROM NonReservedWord_or_Sconst",
                "CreateAssertionStmt: CREATE ASSERTION any_name CHECK '(' a_expr ')' \
                 ConstraintAttributeSpec",
                "AlterEnumStmt: ALTER TYPE_P any_name DROP VALUE_P Sconst",
                "oper_argtypes: '(' Typename ')'",
                "limit_clause: LIMIT select_limit_value ',' select_offset_value",
                "a_expr: UNIQUE opt_unique_null_treatment select_with_parens",
            ]
        );
        assert!(!toy().raises(1));
    }
}
