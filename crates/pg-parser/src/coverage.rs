//! Coverage counters for the CI gate (docs/design.md, "Corpora, generators
//! and coverage counters"): every rule reduced, every action arm executed,
//! every ported `ereport` site hit with an oracle-matching message, every
//! keyword lexed in each category position.
//!
//! They count only with the `coverage` feature, which compiles in the
//! calls of the action dispatcher and the driver. `pg-difftest coverage`
//! reads them after parsing its inputs and fails when a rule is not
//! reduced, a keyword pair not seen or a context of a rule not reached
//! that `crates/pg-difftest/baselines/<major>-coverage.txt` does not list
//! (decisions D50, D66 and D90). Report rules by
//! `Grammar::rule_signature`, never by rule number: numbers change
//! between PostgreSQL versions.
//!
//! The error sites need no counter here: every error and notice names the
//! call of PostgreSQL's C that raises it ([`pg_lexer::site`]), and
//! `pg-difftest coverage` reads the sites from what each parse returns,
//! then compares each message, site included, with the oracle's.
//!
//! The third counter is for keywords in each category position: pairs
//! of a rule that reduces a keyword to its category with the rule that
//! then uses the category ([`keyword_pairs`]). gram.y lists each
//! category's keywords as rules of one token (`unreserved_keyword:
//! ABORT_P`, gram.y L17685-L18682), and every rule that uses a category
//! has it as its whole right side (`ColId: unreserved_keyword`, gram.y
//! L17632-L17667, and `def_arg`, `operator_def_arg` and
//! `function_with_argtypes`). After the goto on the category, the LR
//! automaton is in a state whose items are all complete, so the next
//! reduction of the parse uses the category:
//!
//! ```text
//! ... reduce unreserved_keyword: ABORT_P    (LAST = this rule)
//!     reduce ColId: unreserved_keyword      -> pair (ABORT_P's rule, ColId's)
//! ```
//!
//! So the counter only remembers, per thread, the rule reduced last.
//!
//! ## Rules in context
//!
//! A rule reduced says nothing of where. Three more counters say where,
//! from the driver's stacks at each reduction (TODO.md item 29, decision
//! D90). A reduction by `A: X1 .. Xn` pops the states that X1 .. Xn
//! entered, s1 .. sn, from above s0, the state below them, then goes to
//! the goto of s0 on `A`:
//!
//! ```text
//! s0 --X1--> s1 --X2--> ... --Xn--> sn          reduce A: X1 .. Xn
//!
//! items    (s0, A: . X1 .. Xn), (s1, A: X1 . X2 .. Xn), ..., (sn, A: X1 .. Xn .)
//! goto     (s0, A)
//! triples  (A: X1 .. Xn, i - 1, the rule that built Xi), for each nonterminal Xi
//! ```
//!
//! An item is a rule with a position in it, in a state ([`items`]); a
//! goto edge, a state and the nonterminal reduced on top of it
//! ([`gotos`]); a triple, a rule, a position in it (from 0) and the
//! rule that built the nonterminal at that position ([`triples`]). The
//! item with the dot first is in the closure of s0, not in its kernel;
//! `pg-difftest coverage` reports the kernel items, and the rule a goto
//! came from is in the triples. The driver tells [`shifted`] the depth of
//! each token it shifts and [`reduced`] each reduction, with its states,
//! before the rule's action runs: a reduction whose action raises an
//! error is counted, as a rule reduced is. For the triples, the counter
//! keeps a shadow of the stack per thread: at each depth, the rule that
//! built the entry, 0 for a token. An entry's shadow is written when the
//! entry is, so the shadow of every entry on the stack is its own.
//!
//! [`reset`] forgets every count, for a process that parses statements
//! that are not inputs before it counts.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use pg_grammar_tables::Grammar;
use pg_grammar_tables::{Active, RuleId, StateId, SymbolKind};

/// Reductions per rule, indexed by rule number (`1..=YYNRULES`).
static RULES: [AtomicU32; Active::YYNRULES as usize + 1] =
    [const { AtomicU32::new(0) }; Active::YYNRULES as usize + 1];

/// The keyword categories, as gram.y names the nonterminals: kwlist.h's
/// four, and the keywords that can be a column label without `AS`
/// (`bare_label_keyword`, gram.y L17662-L17667).
pub const CATEGORIES: [&str; 5] = [
    "unreserved_keyword",
    "col_name_keyword",
    "type_func_name_keyword",
    "reserved_keyword",
    "bare_label_keyword",
];

/// Reductions of `(keyword rule, rule that used its category)`.
static PAIRS: Mutex<BTreeMap<(u16, u16), u32>> = Mutex::new(BTreeMap::new());

thread_local! {
    /// The rule this thread reduced last. Parses on one thread run one
    /// after another, and a rule that uses a category is always reduced
    /// right after the keyword rule of its own parse, so a rule left here
    /// by a parse that failed is never paired.
    static LAST: Cell<u16> = const { Cell::new(0) };
}

/// What a rule is to the keyword pairs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    Other,
    /// `category: KEYWORD`, by index in [`CATEGORIES`].
    Keyword(usize),
    /// `lhs: category`.
    Uses(usize),
}

/// The role of each rule, by rule number.
fn roles() -> &'static [Role] {
    static ROLES: OnceLock<Vec<Role>> = OnceLock::new();
    ROLES.get_or_init(|| (0..=Active::YYNRULES).map(role).collect())
}

fn role(rule: u16) -> Role {
    if rule == 0 || Active::r2(rule) != 1 {
        return Role::Other;
    }
    let category = |name: &str| CATEGORIES.iter().position(|&c| c == name);
    let lhs = Active::symbol_name(Active::r1(rule));
    let rhs = Active::rule_signature(rule)
        .split_once(": ")
        .map_or("", |(_, rhs)| rhs);
    match (category(lhs), category(rhs)) {
        (Some(c), _) => Role::Keyword(c),
        (None, Some(c)) => Role::Uses(c),
        (None, None) => Role::Other,
    }
}

/// Count one reduction of `rule`; the action dispatcher calls this under
/// `cfg(feature = "coverage")`.
#[inline]
pub fn hit_rule(rule: u16) {
    if let Some(c) = RULES.get(usize::from(rule)) {
        c.fetch_add(1, Ordering::Relaxed);
    }
    let last = LAST.try_with(|last| last.replace(rule)).unwrap_or(0);
    let roles = roles();
    let role = |rule: u16| roles.get(usize::from(rule)).copied();
    if let (Some(Role::Keyword(a)), Some(Role::Uses(b))) = (role(last), role(rule)) {
        if a == b {
            let mut pairs = PAIRS.lock().unwrap_or_else(PoisonError::into_inner);
            *pairs.entry((last, rule)).or_insert(0) += 1;
        }
    }
}

/// Every pair the grammar allows, `(keyword rule, rule that uses its
/// category)`: each keyword of a category with each rule whose right side
/// is that category, ordered by the using rule, then by keyword rule.
pub fn keyword_pairs() -> Vec<(u16, u16)> {
    let roles = roles();
    let rules = || (0..=Active::YYNRULES).zip(roles.iter().copied());
    let mut pairs = Vec::new();
    for (user, role) in rules() {
        if let Role::Uses(c) = role {
            for (keyword, role) in rules() {
                if role == Role::Keyword(c) {
                    pairs.push((keyword, user));
                }
            }
        }
    }
    pairs
}

/// `((keyword rule, rule that used its category), reductions)` for every
/// pair reduced at least once since the process started, in rule order.
pub fn pairs_snapshot() -> Vec<((u16, u16), u32)> {
    let pairs = PAIRS.lock().unwrap_or_else(PoisonError::into_inner);
    pairs.iter().map(|(&pair, &n)| (pair, n)).collect()
}

/// The bitmaps of the contexts, sized from the grammar at first use.
struct Contexts {
    /// Where each rule's items start in a state's row: the item of rule
    /// `r` with `dot` symbols behind the dot is `offsets[r] + dot`.
    offsets: Vec<usize>,
    /// Items in a row: over every rule, its length plus one.
    row: usize,
    /// `YYNSTATES` rows of `row` bits: state `s`, item `i` is bit
    /// `s * row + i`.
    items: Box<[AtomicU64]>,
    /// `YYNSTATES` rows of `YYNNTS` bits, by nonterminal kind less
    /// `YYNTOKENS`.
    gotos: Box<[AtomicU64]>,
    /// `row` rows of `YYNRULES + 1` bits: a rule and a position in it,
    /// as an item, then the child rule.
    triples: Box<[AtomicU64]>,
}

fn contexts() -> &'static Contexts {
    static CONTEXTS: OnceLock<Contexts> = OnceLock::new();
    CONTEXTS.get_or_init(|| {
        let mut offsets = Vec::with_capacity(usize::from(Active::YYNRULES) + 1);
        let mut row = 0;
        for rule in 0..=Active::YYNRULES {
            offsets.push(row);
            // Rule 0 does not exist; it gets no items.
            if rule > 0 {
                row += usize::from(Active::r2(rule)) + 1;
            }
        }
        let bits = |n: usize| (0..n.div_ceil(64)).map(|_| AtomicU64::new(0)).collect();
        let states = usize::from(Active::YYNSTATES);
        let rules = usize::from(Active::YYNRULES) + 1;
        Contexts {
            items: bits(states * row),
            gotos: bits(states * usize::from(Active::YYNNTS)),
            triples: bits(row * rules),
            offsets,
            row,
        }
    })
}

impl Contexts {
    /// The index of an item in a row, if the rule has that position.
    fn item(&self, rule: RuleId, dot: usize) -> Option<usize> {
        let start = *self.offsets.get(usize::from(rule))?;
        let end = match self.offsets.get(usize::from(rule) + 1) {
            Some(&next) => next,
            None => self.row,
        };
        (rule > 0 && start + dot < end).then_some(start + dot)
    }
}

/// Set bit `i`. Most bits are set already, so look before writing.
fn set(bits: &[AtomicU64], i: usize) {
    if let Some(word) = bits.get(i / 64) {
        let bit = 1 << (i % 64);
        if word.load(Ordering::Relaxed) & bit == 0 {
            word.fetch_or(bit, Ordering::Relaxed);
        }
    }
}

/// The bits set, in order.
fn ones(bits: &[AtomicU64]) -> impl Iterator<Item = usize> + '_ {
    bits.iter().enumerate().flat_map(|(w, word)| {
        let word = word.load(Ordering::Relaxed);
        (0..64)
            .filter(move |b| word & (1 << b) != 0)
            .map(move |b| w * 64 + b)
    })
}

thread_local! {
    /// The rule that built the stack entry at each depth, 0 for a token;
    /// see the module docs.
    static SHADOW: RefCell<Vec<RuleId>> = const { RefCell::new(Vec::new()) };
}

/// Write `rule` as the shadow of the entry at `depth`.
fn shadow(depth: usize, rule: RuleId) {
    let _ = SHADOW.try_with(|shadow| {
        let mut shadow = shadow.borrow_mut();
        if shadow.len() <= depth {
            shadow.resize(depth + 1, 0);
        }
        if let Some(entry) = shadow.get_mut(depth) {
            *entry = rule;
        }
    });
}

/// The driver shifted a token into the entry at `depth`; it calls this
/// under `cfg(feature = "coverage")`.
#[inline]
pub fn shifted(depth: usize) {
    shadow(depth, 0);
}

/// The driver reduces `rule`, whose right-hand side is the entries from
/// `base` up, and `states` are s0 .. sn: the state below the right-hand
/// side, then the state each of its symbols entered. It calls this under
/// `cfg(feature = "coverage")`, before the rule's action runs.
pub fn reduced(rule: RuleId, base: usize, states: &[StateId]) {
    let c = contexts();
    for (dot, &state) in states.iter().enumerate() {
        if let Some(item) = c.item(rule, dot) {
            set(&c.items, usize::from(state) * c.row + item);
        }
    }
    let (Some(&s0), Some(nterm)) = (
        states.first(),
        Active::r1(rule).checked_sub(Active::YYNTOKENS),
    ) else {
        return;
    };
    set(
        &c.gotos,
        usize::from(s0) * usize::from(Active::YYNNTS) + usize::from(nterm),
    );
    let rules = usize::from(Active::YYNRULES) + 1;
    let _ = SHADOW.try_with(|shadow| {
        let shadow = shadow.borrow();
        let children = shadow.get(base..).unwrap_or_default();
        for (position, &child) in children
            .iter()
            .take(states.len().saturating_sub(1))
            .enumerate()
        {
            if let (true, Some(item)) = (child > 0, c.item(rule, position)) {
                set(&c.triples, item * rules + usize::from(child));
            }
        }
    });
    shadow(base, rule);
}

/// Every item reached since the process started, as `(state, rule,
/// dot)`, in that order.
pub fn items() -> Vec<(StateId, RuleId, u16)> {
    let c = contexts();
    let mut by_index = Vec::with_capacity(c.row);
    for rule in 1..=Active::YYNRULES {
        for dot in 0..=u16::from(Active::r2(rule)) {
            by_index.push((rule, dot));
        }
    }
    ones(&c.items)
        .filter_map(|i| {
            let state = StateId::try_from(i / c.row).ok()?;
            let &(rule, dot) = by_index.get(i % c.row)?;
            Some((state, rule, dot))
        })
        .collect()
}

/// Every goto edge taken since the process started, as `(state,
/// nonterminal kind)`, in that order.
pub fn gotos() -> Vec<(StateId, SymbolKind)> {
    let n = usize::from(Active::YYNNTS);
    ones(&contexts().gotos)
        .filter_map(|i| {
            let state = StateId::try_from(i / n).ok()?;
            let nterm = SymbolKind::try_from(i % n).ok()?;
            Some((state, nterm.checked_add(Active::YYNTOKENS)?))
        })
        .collect()
}

/// Every triple seen since the process started, as `(rule, position,
/// child rule)`, in that order.
pub fn triples() -> Vec<(RuleId, u16, RuleId)> {
    let c = contexts();
    let rules = usize::from(Active::YYNRULES) + 1;
    let mut by_index = Vec::with_capacity(c.row);
    for rule in 1..=Active::YYNRULES {
        for dot in 0..=u16::from(Active::r2(rule)) {
            by_index.push((rule, dot));
        }
    }
    ones(&c.triples)
        .filter_map(|i| {
            let &(rule, position) = by_index.get(i / rules)?;
            let child = RuleId::try_from(i % rules).ok()?;
            Some((rule, position, child))
        })
        .collect()
}

/// Forgets every count: the rules, the keyword pairs and the contexts.
/// `pg-difftest coverage` calls it once its inputs are made, since
/// making the contexts sentences parses statements too.
pub fn reset() {
    for c in &RULES {
        c.store(0, Ordering::Relaxed);
    }
    PAIRS.lock().unwrap_or_else(PoisonError::into_inner).clear();
    let c = contexts();
    for word in c.items.iter().chain(c.gotos.iter()).chain(c.triples.iter()) {
        word.store(0, Ordering::Relaxed);
    }
    let _ = LAST.try_with(|last| last.set(0));
}

/// `(rule, reductions)` for every rule reduced at least once since the
/// process started, in rule order.
pub fn snapshot() -> Vec<(u16, u32)> {
    RULES
        .iter()
        .enumerate()
        .filter_map(|(rule, c)| {
            let n = c.load(Ordering::Relaxed);
            (n > 0).then(|| (u16::try_from(rule).unwrap_or(u16::MAX), n))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::MutexGuard;

    use super::*;

    /// The tests that read or reset the counters, which every test in this
    /// binary shares, run one at a time.
    fn exclusive() -> MutexGuard<'static, ()> {
        static COUNTERS: Mutex<()> = Mutex::new(());
        COUNTERS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[test]
    fn counts_rules() {
        let _counters = exclusive();
        hit_rule(3);
        hit_rule(3);
        hit_rule(u16::MAX);
        let snap = snapshot();
        assert!(snap.iter().any(|&(r, n)| r == 3 && n >= 2));
    }

    fn rule(signature: &str) -> u16 {
        (0..=Active::YYNRULES)
            .find(|&r| Active::rule_signature(r) == signature)
            .unwrap_or_else(|| panic!("no rule {signature:?}"))
    }

    #[test]
    fn keywords_pair_with_the_rule_that_uses_their_category() {
        let _counters = exclusive();
        let abort = rule("unreserved_keyword: ABORT_P");
        let col_id = rule("ColId: unreserved_keyword");
        let col_label = rule("ColLabel: col_name_keyword");
        assert_eq!(role(abort), Role::Keyword(0));
        assert_eq!(role(col_id), Role::Uses(0));
        assert_eq!(role(rule("ColId: IDENT")), Role::Other);

        // On another thread, so that no other test's reductions come
        // between these (the previous rule is per thread). Where there are
        // no threads (wasm32-wasip1), on this one, which runs no other test
        // at the same time.
        let reductions = move || {
            hit_rule(abort);
            hit_rule(col_id);
            // A keyword of another category, or another rule in between,
            // pairs with nothing.
            hit_rule(abort);
            hit_rule(col_label);
            hit_rule(abort);
            hit_rule(3);
            hit_rule(col_id);
        };
        #[cfg(not(target_family = "wasm"))]
        std::thread::spawn(reductions).join().unwrap();
        #[cfg(target_family = "wasm")]
        reductions();
        let seen = pairs_snapshot();
        assert!(seen.contains(&((abort, col_id), 1)), "{seen:?}");
        assert!(!seen.iter().any(|&((_, user), _)| user == col_label));

        let all = keyword_pairs();
        assert!(all.contains(&(abort, col_id)));
        assert!(!all.contains(&(abort, col_label)));
        let users = |category: &str| {
            let mut users: Vec<&str> = all
                .iter()
                .filter(|&&(_, user)| Active::rule_signature(user).ends_with(category))
                .map(|&(_, user)| Active::rule_signature(user))
                .collect();
            users.dedup();
            users
        };
        assert_eq!(
            users(": reserved_keyword"),
            [
                "def_arg: reserved_keyword",
                "operator_def_arg: reserved_keyword",
                "ColLabel: reserved_keyword"
            ]
        );
        assert_eq!(
            users(": bare_label_keyword"),
            ["BareColLabel: bare_label_keyword"]
        );
    }

    /// `ColId: unreserved_keyword` reduced over `unreserved_keyword:
    /// ABORT_P`, as the driver reports the two reductions. The states are
    /// ones that no parse puts there, state 0 above a symbol and the final
    /// state below a right-hand side, so that a parse on another thread,
    /// in a build with the `coverage` feature, sets none of these items
    /// and gotos.
    /// Runs `body` with this thread's stack shadow empty, as on a thread of
    /// its own: a thread of its own where there are threads, and this thread,
    /// with the shadow cleared, where there are none (wasm32-wasip1).
    fn with_empty_shadow(body: impl FnOnce() + Send + 'static) {
        #[cfg(not(target_family = "wasm"))]
        std::thread::spawn(body).join().unwrap();
        #[cfg(target_family = "wasm")]
        {
            SHADOW.with(|shadow| shadow.borrow_mut().clear());
            body();
        }
    }

    #[test]
    fn contexts_come_from_the_stacks() {
        let _counters = exclusive();
        let abort = rule("unreserved_keyword: ABORT_P");
        let col_id = rule("ColId: unreserved_keyword");
        let (s0, s1) = (Active::YYFINAL, 0);
        with_empty_shadow(move || {
            // Depth 0 holds the start state; `ABORT` is shifted into depth
            // 1, reduced to its category there, and the category to ColId.
            shifted(1);
            reduced(abort, 1, &[s0, s1]);
            reduced(col_id, 1, &[s0, s1]);
        });
        let ours = [
            (s0, abort, 0),
            (s1, abort, 1),
            (s0, col_id, 0),
            (s1, col_id, 1),
        ];
        let gotos_ours = [(s0, Active::r1(abort)), (s0, Active::r1(col_id))];
        let items = items();
        assert!(ours.iter().all(|item| items.contains(item)), "{items:?}");
        let gotos = gotos();
        assert!(
            gotos_ours.iter().all(|goto| gotos.contains(goto)),
            "{gotos:?}"
        );
        // The category at position 0 of ColId's rule was built by ABORT's;
        // ABORT's rule has a token there, which no rule built.
        let triples = triples();
        assert!(triples.contains(&(col_id, 0, abort)), "{triples:?}");
        assert!(!triples.iter().any(|&(rule, ..)| rule == abort));

        reset();
        let items = super::items();
        assert!(!ours.iter().any(|item| items.contains(item)), "{items:?}");
        let gotos = super::gotos();
        assert!(
            !gotos_ours.iter().any(|goto| gotos.contains(goto)),
            "{gotos:?}"
        );
        // Without the feature, nothing else counts.
        if !cfg!(feature = "coverage") {
            assert_eq!(super::triples(), []);
            assert_eq!(snapshot(), []);
            assert_eq!(pairs_snapshot(), []);
            assert_eq!(items, []);
            assert_eq!(gotos, []);
        }
    }
}
