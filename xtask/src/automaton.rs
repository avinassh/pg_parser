//! What changed in gram.y's automaton between two grammars (TODO.md item
//! 34, decision D94): `cargo xtask automaton-diff`, and the part of
//! `bump-pin`'s and `add-major`'s report that says how the tables changed.
//!
//! `bump-pin` lists the vendored files, the actions and the error sites
//! that changed (decision D71), but the automaton decides what the parser
//! accepts. Bison describes each automaton in its report
//! (`--report=state,solved`): every state's kernel items, its shifts,
//! reductions and gotos, and the conflicts that precedence resolved. State
//! and rule numbers move whenever gram.y gains or loses a rule, so states
//! are matched in four stages, as Lrama's `diff` matches them
//! (`lib/lrama/automaton/diff/matcher.rb`), each stage taking only the
//! states that the stages before it left:
//!
//! ```text
//! initial   state 0 with state 0
//! kernel    the same kernel items, a rule named by its text, with the dot
//! path      the same access path: the symbols on the first path to the
//!           state that a breadth-first search from state 0 finds, taking
//!           each state's shifts and gotos in the order of their symbols
//! similar   kernels that share at least half of their items (Jaccard
//!           index 0.5 or more), the most similar pair first
//! ```
//!
//! For each pair it compares what the two states do with each terminal
//! that both grammars have: shift (to the old target's counterpart or
//! not), reduce by which rule (by its text), accept or reject, a state's
//! default reduction standing for the terminals it does not list. Then
//! its gotos (to the counterpart or not), its kernel and its resolved
//! conflicts. A terminal that only one grammar has, such as a new
//! keyword, is described once, by the states that act on it, next to the
//! terminal of both grammars whose states are most like its own; a new
//! unreserved keyword is shifted wherever any unreserved keyword is,
//! which is no news in a thousand states.
//!
//! Statements show the changes where the new automaton acts otherwise:
//! in its states that no old state matched, on each lookahead whose
//! action changed in a matched state, and in the states where a new
//! terminal acts and the terminal most like it does not.
//! [`Diff::states_file`] writes those (state, lookahead) pairs, and
//! `pg-difftest sentences --set actions --states FILE` derives a
//! statement for each.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::Path;

/// What a state does with a terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Shift, and go to this state.
    Shift(usize),
    /// Reduce by this rule (Bison's number).
    Reduce(usize),
    /// Reject: a `%nonassoc` entry, or nothing listed and no default.
    Error,
    /// Accept the input.
    Accept,
}

/// One state, as Bison's report lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// The kernel items, each `lhs: a . b`, sorted.
    pub kernel: Vec<String>,
    /// What the state does with each terminal it lists.
    pub actions: BTreeMap<String, Act>,
    /// What it does with every terminal it does not list: a reduction or
    /// accept (`$default`). Without one, such a terminal is an error.
    pub default: Option<Act>,
    /// Nonterminal to the state it goes to.
    pub gotos: BTreeMap<String, usize>,
    /// Each conflict that precedence resolved, as `token: rule resolved as
    /// ...`, the rule by its text.
    pub resolved: Vec<String>,
}

/// One grammar's automaton.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Automaton {
    /// Each rule's text, `lhs: rhs`, by Bison's number (`$accept` is 0).
    pub rules: Vec<String>,
    /// The terminals, in Bison's order.
    pub terminals: Vec<String>,
    /// The nonterminals, in Bison's order.
    pub nonterminals: Vec<String>,
    /// The states, by Bison's number, the tables' state number.
    pub states: Vec<State>,
}

/// Run Bison 3.8.2 on `gram_y` and read its report.
pub fn of_grammar(gram_y: &Path) -> Result<Automaton, String> {
    Automaton::from_report(&report(gram_y)?)
}

/// Bison 3.8.2's report on `gram_y`, in the C locale
/// (`--report=state,solved`).
pub fn report(gram_y: &Path) -> Result<String, String> {
    crate::bison::check_version()?;
    // Bison runs in a directory of its own.
    let gram_y = std::path::absolute(gram_y).map_err(|e| format!("{}: {e}", gram_y.display()))?;
    let work = crate::tmp::TempDir::new("automaton")?;
    let report = work.path().join("gram.output");
    let c = work.path().join("gram.c");
    let report_arg = format!("--report-file={}", report.display());
    let args: [&std::ffi::OsStr; 7] = [
        "-Wno-deprecated".as_ref(),
        "--no-lines".as_ref(),
        "--report=state,solved".as_ref(),
        report_arg.as_ref(),
        "-o".as_ref(),
        c.as_os_str(),
        gram_y.as_os_str(),
    ];
    crate::bison::run(work.path(), &args)?;
    std::fs::read_to_string(&report).map_err(|e| format!("reading {}: {e}", report.display()))
}

/// The report's sections, in their order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Before,
    Terminals,
    Nonterminals,
    States,
}

impl Automaton {
    /// Read Bison's report (`--report=state,solved`; `-v` lists no
    /// resolved conflicts). A line it does not know is an error, so that a
    /// change of format cannot pass for a smaller automaton.
    pub fn from_report(report: &str) -> Result<Automaton, String> {
        let mut a = Automaton {
            rules: crate::bison::report_rules(report)?,
            ..Automaton::default()
        };
        let mut section = Section::Before;
        // The left-hand side that a `|` item continues.
        let mut lhs = String::new();
        for line in report.lines() {
            match line {
                "Terminals, with rules where they appear" => {
                    section = Section::Terminals;
                    continue;
                }
                "Nonterminals, with rules where they appear" => {
                    section = Section::Nonterminals;
                    continue;
                }
                _ => {}
            }
            if let Some(n) = line.strip_prefix("State ") {
                let n: usize = n
                    .parse()
                    .map_err(|_| format!("report: unexpected line {line:?}"))?;
                if n != a.states.len() {
                    return Err(format!("report: state {n} out of order"));
                }
                a.states.push(State::default());
                section = Section::States;
                continue;
            }
            match section {
                Section::Before => {}
                Section::Terminals => a.terminals.extend(symbol_line(line)),
                Section::Nonterminals => a.nonterminals.extend(symbol_line(line)),
                Section::States => {
                    let rules = &a.rules;
                    let Some(state) = a.states.last_mut() else {
                        return Err("report: a state line before any state".into());
                    };
                    state_line(state, line, rules, &mut lhs)
                        .map_err(|e| format!("report: state {}: {e}", a.states.len() - 1))?;
                }
            }
        }
        if a.states.is_empty() || a.terminals.is_empty() || a.nonterminals.is_empty() {
            return Err(
                "report: no states, terminals or nonterminals; was it made with \
                        --report=state,solved?"
                    .into(),
            );
        }
        for s in &mut a.states {
            s.kernel.sort();
            s.resolved.sort();
        }
        Ok(a)
    }

    /// What `state` does with `terminal`, and whether it lists it.
    fn act(&self, state: usize, terminal: &str) -> (Act, bool) {
        let s = &self.states[state];
        match s.actions.get(terminal) {
            Some(&a) => (a, true),
            None => (s.default.unwrap_or(Act::Error), false),
        }
    }

    /// For each terminal, the states that list it, in order.
    fn states_by_terminal(&self) -> BTreeMap<&str, Vec<usize>> {
        let mut out: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (i, s) in self.states.iter().enumerate() {
            for t in s.actions.keys() {
                out.entry(t.as_str()).or_default().push(i);
            }
        }
        out
    }

    /// The precedence-resolved conflicts, in all.
    fn resolved(&self) -> usize {
        self.states.iter().map(|s| s.resolved.len()).sum()
    }
}

/// The name on a line of the terminal or nonterminal section: `    name`,
/// then `<type>`, then `(number)` and the rules that use it. Indented
/// deeper, it is a `on left:` or `on right:` line.
fn symbol_line(line: &str) -> Option<String> {
    let rest = line.strip_prefix("    ")?;
    if rest.starts_with(' ') {
        return None;
    }
    rest.split_whitespace().next().map(str::to_owned)
}

/// One line inside a state: an item (`  12 a: b . c` or `  13  | d .`),
/// an action, a goto or a resolved conflict.
fn state_line(
    state: &mut State,
    line: &str,
    rules: &[String],
    lhs: &mut String,
) -> Result<(), String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let bad = || format!("unexpected line {line:?}");
    if trimmed.starts_with(|c: char| c.is_ascii_digit()) {
        let (number, rest) = trimmed.split_once(' ').ok_or_else(bad)?;
        let number: usize = number.parse().map_err(|_| bad())?;
        let rest = rest.trim_start();
        let rhs = match rest.strip_prefix('|') {
            Some(rhs) => rhs,
            None => {
                let (l, rhs) = rest.split_once(':').ok_or_else(bad)?;
                l.clone_into(lhs);
                rhs
            }
        };
        let rhs: Vec<&str> = rhs.split_whitespace().collect();
        let item = format!("{lhs}: {}", rhs.join(" "));
        // The item is its rule with a dot: check that against the Grammar
        // section, which names the rule by its number.
        let rule = rules.get(number).ok_or_else(bad)?;
        let without: Vec<&str> = rhs.iter().copied().filter(|s| *s != ".").collect();
        if rhs.len() != without.len() + 1 || format!("{lhs}: {}", without.join(" ")) != *rule {
            return Err(format!("item {item:?} is not rule {number}, {rule:?}"));
        }
        state.kernel.push(item);
        return Ok(());
    }
    if let Some(rest) = trimmed.strip_prefix("Conflict between rule ") {
        // `Conflict between rule N and token T resolved as shift (A < B).`
        let (number, rest) = rest.split_once(" and token ").ok_or_else(bad)?;
        let (token, how) = rest.split_once(" resolved as ").ok_or_else(bad)?;
        let rule = number
            .parse::<usize>()
            .ok()
            .and_then(|n| rules.get(n))
            .ok_or_else(bad)?;
        let how = how.strip_suffix('.').ok_or_else(bad)?;
        state
            .resolved
            .push(format!("{token}: {rule} resolved as {how}"));
        return Ok(());
    }
    let (symbol, what) = trimmed.split_once(' ').ok_or_else(bad)?;
    let what = what.trim_start();
    let number = |prefix: &str| -> Option<usize> {
        what.strip_prefix(prefix)?
            .split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse()
            .ok()
    };
    let act = if let Some(to) = number("shift, and go to state ") {
        Act::Shift(to)
    } else if let Some(to) = number("go to state ") {
        state.gotos.insert(symbol.to_owned(), to);
        return Ok(());
    } else if let Some(rule) = number("reduce using rule ") {
        if rule >= rules.len() {
            return Err(bad());
        }
        Act::Reduce(rule)
    } else if what == "accept" {
        Act::Accept
    } else if what == "error (nonassociative)" {
        Act::Error
    } else {
        return Err(bad());
    };
    if symbol == "$default" {
        if matches!(act, Act::Shift(_) | Act::Error) || state.default.replace(act).is_some() {
            return Err(bad());
        }
    } else if state.actions.insert(symbol.to_owned(), act).is_some() {
        return Err(format!("{symbol} listed twice"));
    }
    Ok(())
}

/// How a pair of states was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Initial,
    Kernel,
    Path,
    Similar,
}

impl Stage {
    fn name(self) -> &'static str {
        match self {
            Stage::Initial => "initial",
            Stage::Kernel => "kernel",
            Stage::Path => "path",
            Stage::Similar => "similar",
        }
    }
}

/// The old states' counterparts in the new automaton.
#[derive(Clone, Debug)]
pub struct Matching {
    /// For each old state, its new counterpart and the stage that found it.
    pub to_new: Vec<Option<(usize, Stage)>>,
    /// For each new state, its old counterpart.
    pub to_old: Vec<Option<usize>>,
}

impl Matching {
    fn pair(&mut self, old: usize, new: usize, stage: Stage) {
        self.to_new[old] = Some((new, stage));
        self.to_old[new] = Some(old);
    }

    /// The new counterpart of old state `old`.
    fn new_of(&self, old: usize) -> Option<usize> {
        self.to_new[old].map(|(n, _)| n)
    }
}

/// Match the states of `old` with those of `new`, stage by stage.
pub fn match_states(old: &Automaton, new: &Automaton) -> Matching {
    let mut m = Matching {
        to_new: vec![None; old.states.len()],
        to_old: vec![None; new.states.len()],
    };
    if !old.states.is_empty() && !new.states.is_empty() {
        m.pair(0, 0, Stage::Initial);
    }

    // Kernel: LALR merges the states with one kernel, so each kernel is
    // one state's; a kernel that is not unique is left to the later
    // stages.
    let (old_count, new_count) = (kernel_counts(old), kernel_counts(new));
    let mut new_by_kernel: HashMap<&[String], usize> = HashMap::new();
    for (j, s) in new.states.iter().enumerate() {
        if m.to_old[j].is_none() && new_count[&s.kernel[..]] == 1 {
            new_by_kernel.insert(&s.kernel, j);
        }
    }
    for (i, s) in old.states.iter().enumerate() {
        if m.to_new[i].is_some() || old_count[&s.kernel[..]] != 1 {
            continue;
        }
        if let Some(&j) = new_by_kernel.get(&s.kernel[..]) {
            m.pair(i, j, Stage::Kernel);
        }
    }

    // Path: one id per symbol sequence, shared by both automata.
    let mut ids: HashMap<(u32, String), u32> = HashMap::new();
    let old_paths = access_paths(old, &mut ids);
    let new_paths = access_paths(new, &mut ids);
    let mut new_by_path: HashMap<u32, usize> = HashMap::new();
    for (j, p) in new_paths.iter().enumerate() {
        if let (None, Some(p)) = (m.to_old[j], p) {
            new_by_path.insert(*p, j);
        }
    }
    for (i, p) in old_paths.iter().enumerate() {
        if let (None, Some(p)) = (m.to_new[i], p) {
            if let Some(&j) = new_by_path.get(p) {
                if m.to_old[j].is_none() {
                    m.pair(i, j, Stage::Path);
                }
            }
        }
    }

    // Similar: every pair that shares a kernel item, by Jaccard index.
    let mut new_by_item: HashMap<&str, Vec<usize>> = HashMap::new();
    for (j, s) in new.states.iter().enumerate() {
        if m.to_old[j].is_none() {
            for item in &s.kernel {
                new_by_item.entry(item).or_default().push(j);
            }
        }
    }
    let mut candidates: Vec<(f64, usize, usize)> = Vec::new();
    for (i, s) in old.states.iter().enumerate() {
        if m.to_new[i].is_some() {
            continue;
        }
        let near: BTreeSet<usize> = s
            .kernel
            .iter()
            .filter_map(|item| new_by_item.get(item.as_str()))
            .flatten()
            .copied()
            .collect();
        for j in near {
            let theirs = &new.states[j].kernel;
            let shared = s
                .kernel
                .iter()
                .filter(|x| theirs.binary_search(x).is_ok())
                .count();
            let score = shared as f64 / (s.kernel.len() + theirs.len() - shared) as f64;
            if score >= 0.5 {
                candidates.push((score, i, j));
            }
        }
    }
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    for (_, i, j) in candidates {
        if m.to_new[i].is_none() && m.to_old[j].is_none() {
            m.pair(i, j, Stage::Similar);
        }
    }
    m
}

/// How many states have each kernel.
fn kernel_counts(a: &Automaton) -> HashMap<&[String], usize> {
    let mut n: HashMap<&[String], usize> = HashMap::new();
    for s in &a.states {
        *n.entry(&s.kernel).or_default() += 1;
    }
    n
}

/// Each state's access path, as an id that `ids` gives each symbol
/// sequence: a breadth-first search from state 0 that takes a state's
/// shifts and gotos in the order of their symbols. `None`: unreachable.
fn access_paths(a: &Automaton, ids: &mut HashMap<(u32, String), u32>) -> Vec<Option<u32>> {
    let mut paths = vec![None; a.states.len()];
    if a.states.is_empty() {
        return paths;
    }
    paths[0] = Some(0);
    let mut queue = std::collections::VecDeque::from([0usize]);
    while let Some(s) = queue.pop_front() {
        let Some(here) = paths[s] else { continue };
        let state = &a.states[s];
        let mut edges: Vec<(&str, usize)> = state
            .actions
            .iter()
            .filter_map(|(t, act)| match act {
                Act::Shift(to) => Some((t.as_str(), *to)),
                _ => None,
            })
            .chain(state.gotos.iter().map(|(n, to)| (n.as_str(), *to)))
            .collect();
        edges.sort();
        for (symbol, to) in edges {
            if to < paths.len() && paths[to].is_none() {
                let next = ids.len() as u32 + 1;
                let id = *ids.entry((here, symbol.to_owned())).or_insert(next);
                paths[to] = Some(id);
                queue.push_back(to);
            }
        }
    }
    paths
}

/// What changed in one pair of states.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StateDiff {
    pub old: usize,
    pub new: usize,
    /// The kernel items that only the old state has, then those only the
    /// new one has.
    pub kernel: (Vec<String>, Vec<String>),
    /// What the old state did, what the new one does, and the terminals
    /// of both grammars for which that changed; no terminals: those that
    /// both states leave to their default.
    pub actions: Vec<(String, String, Vec<String>)>,
    /// Nonterminal, the old target, the new target.
    pub gotos: Vec<(String, Option<usize>, Option<usize>)>,
    /// The resolved conflicts that only the old state has, then those only
    /// the new one has.
    pub resolved: (Vec<String>, Vec<String>),
}

impl StateDiff {
    fn is_empty(&self) -> bool {
        self.kernel.0.is_empty()
            && self.kernel.1.is_empty()
            && self.actions.is_empty()
            && self.gotos.is_empty()
            && self.resolved.0.is_empty()
            && self.resolved.1.is_empty()
    }
}

/// A terminal that only one of the grammars has.
#[derive(Clone, Debug, PartialEq)]
pub struct Lone {
    pub name: String,
    /// The states of its own automaton that list it.
    pub states: Vec<usize>,
    /// The terminal of both grammars whose states in that automaton are
    /// most like these (Jaccard index), and how many states it has.
    pub like: Option<(String, usize)>,
    /// Its states that are not the other terminal's.
    pub more: Vec<usize>,
    /// The other terminal's states that are not its own.
    pub fewer: Vec<usize>,
}

/// The comparison of two automata.
pub struct Diff<'a> {
    pub old: &'a Automaton,
    pub new: &'a Automaton,
    pub matching: Matching,
    /// The pairs of states that differ, in the new automaton's order.
    pub changed: Vec<StateDiff>,
    /// How many pairs are the same.
    pub same: usize,
    /// The new states that no old state matched.
    pub added: Vec<usize>,
    /// The old states that no new state matched.
    pub removed: Vec<usize>,
    /// Terminals only the new grammar has, then those only the old one has.
    pub terminals: (Vec<Lone>, Vec<Lone>),
}

/// Compare `old` with `new`.
pub fn compare<'a>(old: &'a Automaton, new: &'a Automaton) -> Diff<'a> {
    let matching = match_states(old, new);
    let old_terminals: BTreeSet<&str> = old.terminals.iter().map(String::as_str).collect();
    let new_terminals: BTreeSet<&str> = new.terminals.iter().map(String::as_str).collect();
    let common: Vec<&str> = old_terminals
        .intersection(&new_terminals)
        .copied()
        .collect();
    let mut changed = Vec::new();
    let mut same = 0;
    for (j, old_state) in matching.to_old.iter().enumerate() {
        let Some(i) = *old_state else { continue };
        let d = compare_pair(old, new, &matching, i, j, &common);
        if d.is_empty() {
            same += 1;
        } else {
            changed.push(d);
        }
    }
    let added = (0..new.states.len())
        .filter(|&j| matching.to_old[j].is_none())
        .collect();
    let removed = (0..old.states.len())
        .filter(|&i| matching.to_new[i].is_none())
        .collect();
    let terminals = (
        lone(new, &new_terminals, &old_terminals),
        lone(old, &old_terminals, &new_terminals),
    );
    Diff {
        old,
        new,
        matching,
        changed,
        same,
        added,
        removed,
        terminals,
    }
}

/// Compare old state `i` with new state `j`.
fn compare_pair(
    old: &Automaton,
    new: &Automaton,
    m: &Matching,
    i: usize,
    j: usize,
    common: &[&str],
) -> StateDiff {
    let (a, b) = (&old.states[i], &new.states[j]);
    let mut d = StateDiff {
        old: i,
        new: j,
        ..StateDiff::default()
    };
    d.kernel = set_difference(&a.kernel, &b.kernel);
    d.resolved = set_difference(&a.resolved, &b.resolved);

    let same = |x: Act, y: Act| match (x, y) {
        (Act::Shift(s), Act::Shift(t)) => m.new_of(s) == Some(t),
        (Act::Reduce(r), Act::Reduce(q)) => old.rules[r] == new.rules[q],
        (Act::Error, Act::Error) | (Act::Accept, Act::Accept) => true,
        _ => false,
    };
    let mut groups: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    let mut defaults = None;
    for &t in common {
        let ((x, listed_x), (y, listed_y)) = (old.act(i, t), new.act(j, t));
        if same(x, y) {
            continue;
        }
        let key = (describe(old, x), describe(new, y));
        if listed_x || listed_y {
            groups.entry(key).or_default().push(t.to_owned());
        } else {
            defaults = Some(key);
        }
    }
    d.actions = groups.into_iter().map(|((x, y), ts)| (x, y, ts)).collect();
    if let Some((x, y)) = defaults {
        d.actions.push((x, y, Vec::new()));
    }

    let nonterminals: BTreeSet<&String> = a.gotos.keys().chain(b.gotos.keys()).collect();
    for n in nonterminals {
        let (x, y) = (a.gotos.get(n).copied(), b.gotos.get(n).copied());
        if x.and_then(|s| m.new_of(s)) != y || (x.is_some() != y.is_some()) {
            d.gotos.push((n.clone(), x, y));
        }
    }
    d
}

/// `a`'s items that `b` lacks, then `b`'s that `a` lacks; both sorted.
fn set_difference(a: &[String], b: &[String]) -> (Vec<String>, Vec<String>) {
    let (sa, sb): (BTreeSet<&String>, BTreeSet<&String>) = (a.iter().collect(), b.iter().collect());
    (
        sa.difference(&sb).map(|s| (*s).clone()).collect(),
        sb.difference(&sa).map(|s| (*s).clone()).collect(),
    )
}

/// An action in words, its state and rule in `a`'s numbering and text.
fn describe(a: &Automaton, act: Act) -> String {
    match act {
        Act::Shift(s) => format!("shift to {s}"),
        Act::Reduce(r) => format!("reduce `{}`", a.rules[r]),
        Act::Error => "error".into(),
        Act::Accept => "accept".into(),
    }
}

/// The terminals of `a` (whose set is `own`) that `other` lacks.
fn lone(a: &Automaton, own: &BTreeSet<&str>, other: &BTreeSet<&str>) -> Vec<Lone> {
    let by_terminal = a.states_by_terminal();
    let mut out = Vec::new();
    for &t in own.difference(other) {
        let states = by_terminal.get(t).cloned().unwrap_or_default();
        let mine: BTreeSet<usize> = states.iter().copied().collect();
        let mut best: Option<(f64, &str, BTreeSet<usize>)> = None;
        for &u in own.intersection(other) {
            let Some(theirs) = by_terminal.get(u) else {
                continue;
            };
            let theirs: BTreeSet<usize> = theirs.iter().copied().collect();
            let shared = mine.intersection(&theirs).count();
            if shared == 0 {
                continue;
            }
            let score = shared as f64 / mine.union(&theirs).count() as f64;
            if best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, u, theirs));
            }
        }
        let (like, more, fewer) = match best {
            Some((_, u, theirs)) => (
                Some((u.to_owned(), theirs.len())),
                mine.difference(&theirs).copied().collect(),
                theirs.difference(&mine).copied().collect(),
            ),
            None => (None, states.clone(), Vec::new()),
        };
        out.push(Lone {
            name: t.to_owned(),
            states,
            like,
            more,
            fewer,
        });
    }
    out
}

impl Diff<'_> {
    /// The new automaton's states whose statements show the changes, in
    /// order, each with its lookaheads (`$default`: the default
    /// reduction), or `None` for all of them: an added state's; a matched
    /// one's, those whose action or resolved conflict changed, where the
    /// new state does not reject them; and a new terminal in the states
    /// where it acts and the terminal most like it does not. A pair that
    /// differs only in its kernel or its gotos shows the change in the
    /// states that it leads to.
    pub fn targets(&self) -> Vec<(usize, Option<Vec<String>>)> {
        // A state's lookaheads; `None`: all of them.
        let mut out: BTreeMap<usize, Option<BTreeSet<String>>> = BTreeMap::new();
        for d in &self.changed {
            let state = &self.new.states[d.new];
            // A terminal the new state lists is its own target; one it
            // leaves to its default reduction is that reduction's; one it
            // leaves to no default is rejected, which the errors set shows.
            let mut lookaheads: BTreeSet<String> = BTreeSet::new();
            let mut add = |t: &str| {
                if state.actions.contains_key(t) {
                    lookaheads.insert(t.to_owned());
                } else if state.default.is_some() {
                    lookaheads.insert("$default".into());
                }
            };
            for (_, _, terminals) in &d.actions {
                if terminals.is_empty() {
                    add("$default");
                }
                for t in terminals {
                    add(t);
                }
            }
            for r in d.resolved.0.iter().chain(&d.resolved.1) {
                if let Some((t, _)) = r.split_once(": ") {
                    add(t);
                }
            }
            if !lookaheads.is_empty() {
                out.insert(d.new, Some(lookaheads));
            }
        }
        for &s in &self.added {
            out.insert(s, None);
        }
        // A new terminal where the terminal most like it does not act.
        for l in &self.terminals.0 {
            for &s in &l.more {
                if let Some(lookaheads) = out.entry(s).or_insert_with(|| Some(BTreeSet::new())) {
                    lookaheads.insert(l.name.clone());
                }
            }
        }
        out.into_iter()
            .map(|(s, l)| (s, l.map(|l| l.into_iter().collect())))
            .collect()
    }

    /// A state of `a` in a line: its first kernel item, and how many more.
    fn kernel_line(a: &Automaton, state: usize) -> String {
        let kernel = &a.states[state].kernel;
        match kernel.len() {
            0 => String::new(),
            1 => kernel[0].clone(),
            n => format!("{} (and {} more)", kernel[0], n - 1),
        }
    }

    /// The counts, in a few lines.
    pub fn summary(&self) -> String {
        let (old, new) = (self.old, self.new);
        let mut by_stage: BTreeMap<Stage, usize> = BTreeMap::new();
        for (_, stage) in self.matching.to_new.iter().flatten() {
            *by_stage.entry(*stage).or_default() += 1;
        }
        let stages: Vec<String> = by_stage
            .iter()
            .map(|(s, n)| format!("{} {n}", s.name()))
            .collect();
        let (rules_removed, rules_added) = set_difference(&sorted(&old.rules), &sorted(&new.rules));
        let (nt_removed, nt_added) =
            set_difference(&sorted(&old.nonterminals), &sorted(&new.nonterminals));
        let mut out = String::new();
        let _ = writeln!(
            out,
            "  states: {} -> {}: {} the same, {} changed, {} added, {} removed (matched by {})",
            old.states.len(),
            new.states.len(),
            self.same,
            self.changed.len(),
            self.added.len(),
            self.removed.len(),
            stages.join(", ")
        );
        let _ = writeln!(
            out,
            "  rules: {} -> {}: {} added, {} removed",
            old.rules.len(),
            new.rules.len(),
            rules_added.len(),
            rules_removed.len()
        );
        let _ = writeln!(
            out,
            "  terminals: {} -> {}: {} added, {} removed",
            old.terminals.len(),
            new.terminals.len(),
            self.terminals.0.len(),
            self.terminals.1.len()
        );
        let _ = writeln!(
            out,
            "  nonterminals: {} -> {}: {} added, {} removed",
            old.nonterminals.len(),
            new.nonterminals.len(),
            nt_added.len(),
            nt_removed.len()
        );
        let _ = writeln!(
            out,
            "  conflicts resolved by precedence: {} -> {}",
            old.resolved(),
            new.resolved()
        );
        out
    }

    /// The rules that only one grammar has, each grammar's in its order.
    pub fn rules(&self) -> String {
        let (old, new) = (self.old, self.new);
        let mut out = String::new();
        let (removed, added) = set_difference(&sorted(&old.rules), &sorted(&new.rules));
        let in_order = |rules: &[String], keep: &[String]| -> Vec<String> {
            rules
                .iter()
                .filter(|r| keep.binary_search(r).is_ok())
                .cloned()
                .collect()
        };
        for (title, mark, list) in [
            ("rules added", '+', in_order(&new.rules, &added)),
            ("rules removed", '-', in_order(&old.rules, &removed)),
        ] {
            if !list.is_empty() {
                let _ = writeln!(out, "{title}:");
                for r in list {
                    let _ = writeln!(out, "  {mark} {r}");
                }
            }
        }
        out
    }

    /// The terminals and nonterminals that only one grammar has, each
    /// terminal with the states that list it.
    pub fn symbols(&self) -> String {
        let (old, new) = (self.old, self.new);
        let mut out = String::new();
        for (title, mark, lones) in [
            ("terminals added", '+', &self.terminals.0),
            ("terminals removed", '-', &self.terminals.1),
        ] {
            if lones.is_empty() {
                continue;
            }
            let a = if mark == '+' { new } else { old };
            let _ = writeln!(out, "{title}, by the states that list each:");
            for l in lones {
                let _ = write!(
                    out,
                    "  {mark} {}: {}",
                    l.name,
                    plural(l.states.len(), "state")
                );
                let (more, fewer) = match &l.like {
                    Some((u, theirs)) => {
                        let _ = write!(out, ", those of {u} ({theirs})");
                        if !l.fewer.is_empty() {
                            let _ = write!(out, " but {}", l.fewer.len());
                        }
                        if !l.more.is_empty() {
                            let _ = write!(out, ", and {} more", l.more.len());
                        }
                        (&l.more, &l.fewer)
                    }
                    None => (&l.states, &l.fewer),
                };
                let _ = writeln!(out);
                for (word, list) in [("but", fewer), ("more", more)] {
                    if list.len() > 5 {
                        let _ = writeln!(out, "      {word:<4}  {}", numbers(list));
                        continue;
                    }
                    for &s in list.iter() {
                        let _ =
                            writeln!(out, "      {word:<4} {s:>5}  {}", Self::kernel_line(a, s));
                    }
                }
            }
        }
        let (removed, added) =
            set_difference(&sorted(&old.nonterminals), &sorted(&new.nonterminals));
        for (title, mark, list) in [
            ("nonterminals added", '+', added),
            ("nonterminals removed", '-', removed),
        ] {
            if !list.is_empty() {
                // Wrapped at 80 columns, each line after the first
                // indented by 2.
                let mut line = format!("{title}:");
                for n in list {
                    if line.len() + n.len() + 2 > 80 {
                        let _ = writeln!(out, "{line}");
                        line = " ".into();
                    }
                    let _ = write!(line, " {mark}{n}");
                }
                let _ = writeln!(out, "{line}");
            }
        }
        out
    }

    /// Every changed, added and removed state, with what changed.
    pub fn states(&self) -> String {
        let mut out = String::new();
        let stage_of = |old: usize| self.matching.to_new[old].map_or("", |(_, s)| s.name());
        for d in &self.changed {
            let _ = writeln!(
                out,
                "\nstate {} -> {}, matched by {}",
                d.old,
                d.new,
                stage_of(d.old)
            );
            if !d.kernel.0.is_empty() || !d.kernel.1.is_empty() {
                let _ = writeln!(out, "  kernel");
                for item in &d.kernel.0 {
                    let _ = writeln!(out, "    - {item}");
                }
                for item in &d.kernel.1 {
                    let _ = writeln!(out, "    + {item}");
                }
            } else if let Some(first) = self.new.states[d.new].kernel.first() {
                let more = self.new.states[d.new].kernel.len() - 1;
                let _ = writeln!(
                    out,
                    "  kernel  {first}{}",
                    if more > 0 {
                        format!(" (and {more} more)")
                    } else {
                        String::new()
                    }
                );
            }
            for (x, y, ts) in &d.actions {
                let on = if ts.is_empty() {
                    "$default".to_owned()
                } else {
                    ts.join(" ")
                };
                let _ = writeln!(out, "  on {on}: {x} -> {y}");
            }
            for (n, x, y) in &d.gotos {
                let target = |s: Option<usize>| s.map_or("-".to_owned(), |s| s.to_string());
                let _ = writeln!(out, "  goto {n}: {} -> {}", target(*x), target(*y));
            }
            for r in &d.resolved.0 {
                let _ = writeln!(out, "  resolved - {r}");
            }
            for r in &d.resolved.1 {
                let _ = writeln!(out, "  resolved + {r}");
            }
        }
        for (title, a, list) in [
            ("added", self.new, &self.added),
            ("removed", self.old, &self.removed),
        ] {
            for &s in list.iter() {
                let state = &a.states[s];
                let _ = writeln!(out, "\nstate {s}, {title}");
                for item in &state.kernel {
                    let _ = writeln!(out, "    {item}");
                }
            }
        }
        out
    }

    /// The whole report: summary, rules, symbols and states.
    pub fn render(&self, from: &str, to: &str) -> String {
        format!(
            "gram.y's automaton, from {from} to {to}\n{}{}{}{}",
            self.summary(),
            self.rules(),
            self.symbols(),
            self.states()
        )
    }

    /// The file that `pg-difftest sentences --set actions --states FILE`
    /// reads: comments, one of them the new gram.y's SHA-256, then a line
    /// per state of [`Self::targets`], three columns apart by tabs: the
    /// state, its lookaheads (`*`: all of the state's), and its kernel,
    /// for the reader.
    pub fn states_file(&self, from: &str, to: &str, gram_y_sha256: &str) -> String {
        let mut out = format!(
            "# The (state, lookahead) actions of {to}'s automaton that differ from\n\
             # {from}'s (cargo xtask automaton-diff; decision D94), for\n\
             # `pg-difftest sentences --set actions --states FILE`: a state, its\n\
             # lookaheads (`*`: all) and its kernel, apart by tabs.\n\
             # gram.y sha256 {gram_y_sha256}\n"
        );
        for (s, lookaheads) in self.targets() {
            let lookaheads = lookaheads.map_or("*".to_owned(), |l| l.join(" "));
            let _ = writeln!(out, "{s}\t{lookaheads}\t{}", Self::kernel_line(self.new, s));
        }
        out
    }
}

/// `n` and a noun, plural unless `n` is 1.
fn plural(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

/// `xs`, sorted.
fn sorted(xs: &[String]) -> Vec<String> {
    let mut v = xs.to_vec();
    v.sort();
    v
}

/// Up to ten state numbers, then how many more.
fn numbers(states: &[usize]) -> String {
    let shown: Vec<String> = states.iter().take(10).map(usize::to_string).collect();
    let mut out = format!("{} ({})", states.len(), shown.join(" "));
    if states.len() > 10 {
        out.insert_str(
            out.len() - 1,
            &format!(" ... and {} more", states.len() - 10),
        );
    }
    out
}

/// The gram.y that an argument names: a major (`18` or `pg18`), whose
/// vendored gram.y it is, or a path. Also a name for the report.
fn grammar_of(root: &Path, arg: &str) -> (std::path::PathBuf, String) {
    let major = arg.strip_prefix("pg").unwrap_or(arg);
    if !major.is_empty() && major.chars().all(|c| c.is_ascii_digit()) {
        let feature = format!("pg{major}");
        let path = root.join(format!(
            "vendor/postgres/{feature}/src/backend/parser/gram.y"
        ));
        // Named as `bump-pin` names a snapshot, so that both write the
        // same report.
        let tag = crate::pin::load(root, &feature)
            .map(|p| {
                let commit = p.commit.get(..12).unwrap_or(&p.commit);
                format!("{feature} {} ({commit})", p.tag)
            })
            .unwrap_or(feature);
        (path, tag)
    } else {
        (std::path::PathBuf::from(arg), arg.to_owned())
    }
}

/// `cargo xtask automaton-diff <old> <new> [--states FILE]`: print how the
/// automaton of `<new>` differs from that of `<old>`, each a major (`18`)
/// or a path to a gram.y; with `--states`, write the new or changed
/// states of `<new>` for `pg-difftest sentences --set actions --states`.
pub fn run(root: &Path, args: &[String]) -> super::CmdResult {
    let usage = "usage: cargo xtask automaton-diff <old> <new> [--states FILE], each of <old> \
                 and <new> a major (18) or a path to a gram.y";
    let mut grammars = Vec::new();
    let mut states_file = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if arg == "--states" {
            states_file = Some(it.next().ok_or(usage)?);
        } else if arg.starts_with('-') {
            return Err(format!("unknown argument {arg:?}; {usage}"));
        } else {
            grammars.push(arg);
        }
    }
    let [old, new] = grammars.as_slice() else {
        return Err(usage.into());
    };
    let (old_path, old_name) = grammar_of(root, old);
    let (new_path, new_name) = grammar_of(root, new);
    let a = of_grammar(&old_path)?;
    let b = of_grammar(&new_path)?;
    let diff = compare(&a, &b);
    print!("{}", diff.render(&old_name, &new_name));
    if let Some(file) = states_file {
        let bytes =
            std::fs::read(&new_path).map_err(|e| format!("reading {}: {e}", new_path.display()))?;
        let text = diff.states_file(&old_name, &new_name, &crate::sha256::hex(&bytes));
        std::fs::write(file, text).map_err(|e| format!("writing {file}: {e}"))?;
        eprintln!(
            "automaton-diff: wrote {} states to {file}",
            diff.targets().len()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bison 3.8.2's reports on `tests/automaton/old.y` and `new.y`.
    const OLD: &str = include_str!("../tests/automaton/old.output");
    const NEW: &str = include_str!("../tests/automaton/new.output");

    /// Whether Bison 3.8.2 runs here. Without it, a test that needs it
    /// passes with a note, unless `TURSO_PG_PARSER_REQUIRE_BISON` is set,
    /// as in CI's check-fresh job.
    fn have_bison() -> bool {
        match crate::bison::check_version() {
            Ok(()) => true,
            Err(e) => {
                assert!(
                    std::env::var_os("TURSO_PG_PARSER_REQUIRE_BISON").is_none(),
                    "TURSO_PG_PARSER_REQUIRE_BISON is set, but {e}"
                );
                eprintln!("note: skipped without Bison 3.8.2: {e}");
                false
            }
        }
    }

    fn strings(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_report_is_read() {
        let a = Automaton::from_report(OLD).unwrap();
        assert_eq!(
            a.rules,
            [
                "$accept: s $end",
                "s: e",
                "s: A s",
                "s: D",
                "e: e '+' e",
                "e: B"
            ]
        );
        assert_eq!(a.terminals, ["$end", "'+'", "error", "A", "B", "D"]);
        assert_eq!(a.nonterminals, ["$accept", "s", "e"]);
        assert_eq!(a.states.len(), 10);
        let s0 = &a.states[0];
        assert_eq!(s0.kernel, ["$accept: . s $end"]);
        assert_eq!(
            s0.actions,
            BTreeMap::from([
                ("A".to_string(), Act::Shift(1)),
                ("B".to_string(), Act::Shift(2)),
                ("D".to_string(), Act::Shift(3)),
            ])
        );
        assert_eq!(s0.default, None);
        assert_eq!(
            s0.gotos,
            BTreeMap::from([("e".to_string(), 5), ("s".to_string(), 4)])
        );
        // Items are sorted, and a `|` item continues the left-hand side of
        // the item above it.
        assert_eq!(a.states[5].kernel, ["e: e . '+' e", "s: e ."]);
        assert_eq!(a.states[5].default, Some(Act::Reduce(1)));
        assert_eq!(a.states[7].default, Some(Act::Accept));
        assert_eq!(a.states[9].kernel, ["e: e '+' e .", "e: e . '+' e"]);
        assert_eq!(
            a.states[9].resolved,
            ["'+': e: e '+' e resolved as reduce (%left '+')"]
        );
        assert_eq!(a.resolved(), 1);
        // A terminal that a state does not list takes its default, if any.
        assert_eq!(a.act(9, "'+'"), (Act::Reduce(4), false));
        assert_eq!(a.act(4, "$end"), (Act::Shift(7), true));
        assert_eq!(a.act(4, "A"), (Act::Error, false));
    }

    #[test]
    fn a_line_the_reader_does_not_know_is_an_error() {
        let cases = [
            // An item that is not its rule with a dot.
            ("    2 s: A . s\n", "    2 s: A . B\n"),
            // An action that Bison does not write.
            (
                "    $end  shift, and go to state 7\n",
                "    $end  jump to state 7\n",
            ),
            // A terminal listed twice.
            (
                "    B  shift, and go to state 2\n\n    e  go to state 9",
                "    B  shift, and go to state 2\n    B  shift, and go to state 8\n\n    e  go to \
                 state 9",
            ),
            // A shift as the default.
            (
                "    $default  reduce using rule 2 (s)",
                "    $default  shift, and go to state 2",
            ),
            // A rule that the Grammar section does not have.
            (
                "    $default  reduce using rule 2 (s)",
                "    $default  reduce using rule 9 (s)",
            ),
            // States out of order.
            ("State 3\n", "State 4\n"),
        ];
        for (from, to) in cases {
            assert_eq!(OLD.matches(from).count(), 1, "{from:?}");
            let report = OLD.replacen(from, to, 1);
            assert!(Automaton::from_report(&report).is_err(), "{to:?}");
        }
        let no_states = &OLD[..OLD.find("State 0").unwrap()];
        assert!(Automaton::from_report(no_states).is_err());
    }

    /// `new.y` drops `s: D`, adds `s: A C` and `e: '(' e ')'`, which
    /// renumbers the rules after them, and makes `'+'` right-associative.
    #[test]
    fn two_grammars_compare() {
        let old = Automaton::from_report(OLD).unwrap();
        let new = Automaton::from_report(NEW).unwrap();
        let d = compare(&old, &new);
        assert_eq!(
            d.summary(),
            concat!(
                "  states: 10 -> 13: 7 the same, 2 changed, 4 added, 1 removed ",
                "(matched by initial 1, kernel 7, path 1)\n",
                "  rules: 6 -> 7: 2 added, 1 removed\n",
                "  terminals: 6 -> 8: 3 added, 1 removed\n",
                "  nonterminals: 3 -> 3: 0 added, 0 removed\n",
                "  conflicts resolved by precedence: 1 -> 1\n",
            )
        );
        assert_eq!(
            d.rules(),
            "rules added:\n  + s: A C\n  + e: '(' e ')'\nrules removed:\n  - s: D\n"
        );
        assert_eq!(
            d.symbols(),
            concat!(
                "terminals added, by the states that list each:\n",
                "  + '(': 4 states, those of B (4)\n",
                "  + ')': 1 state, those of '+' (3) but 2\n",
                "      but      5  e: e . '+' e (and 1 more)\n",
                "      but     12  e: e '+' e . (and 1 more)\n",
                "  + C: 1 state, those of A (2) but 1\n",
                "      but      0  $accept: . s $end\n",
                "terminals removed, by the states that list each:\n",
                "  - D: 2 states, those of A (2)\n",
            )
        );
        assert_eq!(
            d.states(),
            concat!(
                "\n",
                "state 1 -> 1, matched by path\n",
                "  kernel\n",
                "    + s: A . C\n",
                "\n",
                "state 9 -> 12, matched by kernel\n",
                "  kernel  e: e '+' e . (and 1 more)\n",
                "  on '+': reduce `e: e '+' e` -> shift to 10\n",
                "  resolved - '+': e: e '+' e resolved as reduce (%left '+')\n",
                "  resolved + '+': e: e '+' e resolved as shift (%right '+')\n",
                "\n",
                "state 3, added\n",
                "    e: '(' . e ')'\n",
                "\n",
                "state 6, added\n",
                "    s: A C .\n",
                "\n",
                "state 8, added\n",
                "    e: '(' e . ')'\n",
                "    e: e . '+' e\n",
                "\n",
                "state 11, added\n",
                "    e: '(' e ')' .\n",
                "\n",
                "state 3, removed\n",
                "    s: D .\n",
            )
        );
        // The pair that changed only its kernel shows no statement; the
        // states it leads to do.
        assert_eq!(
            d.targets(),
            [
                (3, None),
                (6, None),
                (8, None),
                (11, None),
                (12, Some(strings(&["'+'"])))
            ]
        );
        let file = d.states_file("old", "new", "abc");
        assert!(
            file.contains("\n# gram.y sha256 abc\n3\t*\te: '(' . e ')'\n"),
            "{file}"
        );
        assert!(
            file.ends_with("\n12\t'+'\te: e '+' e . (and 1 more)\n"),
            "{file}"
        );
    }

    /// A state with the given kernel, shifts and gotos; its kernel sorted,
    /// as [`Automaton::from_report`] leaves it.
    fn state(kernel: &[&str], shifts: &[(&str, usize)], gotos: &[(&str, usize)]) -> State {
        let mut kernel = strings(kernel);
        kernel.sort();
        State {
            kernel,
            actions: shifts
                .iter()
                .map(|&(t, to)| (t.to_owned(), Act::Shift(to)))
                .collect(),
            gotos: gotos.iter().map(|&(n, to)| (n.to_owned(), to)).collect(),
            ..State::default()
        }
    }

    #[test]
    fn states_match_stage_by_stage() {
        let automaton = |states| Automaton {
            terminals: strings(&["$end", "A", "B"]),
            nonterminals: strings(&["$accept", "s"]),
            states,
            ..Automaton::default()
        };
        let old = automaton(vec![
            state(&["$accept: . s $end"], &[("A", 1), ("B", 2)], &[("s", 3)]),
            state(&["s: A . x", "s: A . y"], &[], &[]),
            state(&["t: B . x", "t: B . y"], &[], &[]),
            state(&["$accept: s . $end"], &[], &[]),
            state(&["u: . v"], &[], &[]),
            state(&["u: . v", "u: . w"], &[], &[]),
            state(&["u: . v", "u: . w", "u: . q", "u: . r"], &[], &[]),
        ]);
        let new = automaton(vec![
            state(&["$accept: . s $end"], &[("A", 1), ("C", 2)], &[("s", 3)]),
            // Reached as old 1 is, with another kernel: the path matches.
            state(&["s: A . z"], &[], &[]),
            // Reached by a new path, with a kernel of its own.
            state(&["c: C . x"], &[], &[]),
            state(&["$accept: s . $end"], &[], &[]),
            // Unreached: 3 of the 4 items of old 6 and its own are both's,
            // more than 2 of 3 with old 5 and 1 of 3 with old 4.
            state(&["u: . v", "u: . w", "u: . q"], &[], &[]),
            // Unreached: 2 of the 3 items of old 2 and its own are both's.
            state(&["t: B . x", "t: B . y", "t: B . z"], &[], &[]),
        ]);
        let m = match_states(&old, &new);
        assert_eq!(
            m.to_new,
            [
                Some((0, Stage::Initial)),
                Some((1, Stage::Path)),
                Some((5, Stage::Similar)),
                Some((3, Stage::Kernel)),
                None,
                None,
                Some((4, Stage::Similar)),
            ]
        );
        assert_eq!(
            m.to_old,
            [Some(0), Some(1), None, Some(3), Some(6), Some(2)]
        );
    }

    #[test]
    fn the_reports_are_bisons() {
        if !have_bison() {
            return;
        }
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/automaton");
        for (grammar, expected) in [("old.y", OLD), ("new.y", NEW)] {
            assert_eq!(report(&dir.join(grammar)).unwrap(), expected, "{grammar}");
        }
    }

    /// LALR(1) gives each kernel one state, so every state of gram.y's
    /// automaton pairs with itself by its kernel, and nothing differs.
    #[test]
    fn gram_y_matches_itself() {
        if !have_bison() {
            return;
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let a = of_grammar(&root.join("vendor/postgres/pg18/src/backend/parser/gram.y")).unwrap();
        assert_eq!(a.states.len(), 6502);
        assert_eq!(a.resolved(), 1455);
        let d = compare(&a, &a);
        assert_eq!(
            (d.same, d.changed.len(), d.added.len(), d.removed.len()),
            (6502, 0, 0, 0)
        );
        assert!(m_all_by_kernel(&d.matching));
        assert!(d.targets().is_empty());
        assert!(d.rules().is_empty() && d.symbols().is_empty());
    }

    fn m_all_by_kernel(m: &Matching) -> bool {
        m.to_new
            .iter()
            .skip(1)
            .all(|p| matches!(p, Some((_, Stage::Kernel))))
    }
}
