//! Coverage counters for the CI gate (docs/design.md, "Corpora, generators
//! and coverage counters"): every rule reduced, every action arm executed,
//! every ported `ereport` site hit with an oracle-matching message, every
//! keyword lexed in each category position.
//!
//! They count only with the `coverage` feature, which compiles in the
//! action dispatcher's call. `pg-difftest coverage` reads them after
//! parsing its inputs and fails when a rule is not reduced, or a keyword
//! pair not seen, that `crates/pg-difftest/baselines/<major>-coverage.txt`
//! does not list (decisions D50 and D66). Report rules by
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

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use pg_grammar_tables::Active;
use pg_grammar_tables::Grammar;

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
    use super::*;

    #[test]
    fn counts_rules() {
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
}
