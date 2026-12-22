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
}
