//! gram.y's semantic actions.
//!
//! PG 18 has 3,434 rule alternatives: 1,155 without an action (Bison's
//! default `$$ = $1`) and 2,279 with one (about 11.2k lines of C).
//! `cargo xtask gen-actions` translates the C of each action into Rust
//! (`generated/`, `xtask/src/gen_actions.rs`); an action it cannot
//! translate is ported by hand into `hand/`. The epilogue's helpers and the
//! constructors of makefuncs.c are in [`crate::runtime`]. See
//! `docs/design.md`, "Actions and the flat AST".
//!
//! ## Keyed by signature and hash, never by rule number
//!
//! Every action carries its rule signature (`"CallStmt: CALL
//! func_application"`, spelled like Bison's `--report` output) and the hash
//! of its C text from `pg-grammar-tables/generated/<major>/actions.manifest`.
//! A hand port names both in its doc comment:
//!
//! ```text
//! /// Rule `select_limit: limit_clause offset_clause`, sha256 `5f3a…`.
//! ```
//!
//! The generator dispatches the rule with that signature and hash to the
//! port, and refuses to run when gram.y changed the action under it;
//! `tests/action_hashes.rs` checks the same from the test suite.
//!
//! ## Dispatch
//!
//! One generated `match rule { ... }` over the action rules, calling one
//! out-of-line function per action, grouped by nonterminal, with a
//! fallthrough that returns Bison's default (decision D24). An action that
//! is neither translated nor ported fails with an error that names its
//! rule ([`unported`]); `generated/<major>/UNPORTED.txt` lists them.

#[cfg(feature = "pg18")]
#[rustfmt::skip]
#[path = "generated/pg18/mod.rs"]
pub mod generated;
#[cfg(all(feature = "pg19", not(feature = "pg18")))]
#[rustfmt::skip]
#[path = "generated/pg19/mod.rs"]
pub mod generated;
pub mod hand;
pub mod support;

use pg_ast::Loc;
use pg_grammar_tables::Grammar;
use pg_lexer::{PgError, PgResult, Sink, Token, TokenValue};

use crate::context::Cx;
use crate::driver::Reducer;
use crate::slot::Slot;

/// `$1..$n` and `@1..@n` of the rule being reduced, 1-based like gram.y.
/// The accessors of each `%union` member (`rhs.node(1)`, `rhs.list(2)`)
/// are generated (`generated::slots`).
#[derive(Clone, Copy)]
pub struct Rhs<'a> {
    pub values: &'a [Slot],
    pub locs: &'a [i32],
}

impl Rhs<'_> {
    /// `$k`, for the generated accessors. gen-actions writes `$k` only
    /// within its rule's length, and the driver passes exactly the rule's
    /// symbols, so `k` is in range; out of range, a generator's bug, it
    /// fails a debug assertion and reads as unset.
    #[inline]
    pub fn slot(&self, k: usize) -> Slot {
        let slot = self.values.get(k.wrapping_sub(1)).copied();
        debug_assert!(
            slot.is_some(),
            "${k} of a rule of {} symbols",
            self.values.len()
        );
        slot.unwrap_or(Slot::UNSET)
    }

    /// `@k`, in range as `$k` is for [`Rhs::slot`]; out of range, -1.
    #[inline]
    pub fn loc(&self, k: usize) -> Loc {
        let loc = self.locs.get(k.wrapping_sub(1)).copied();
        debug_assert!(
            loc.is_some(),
            "@{k} of a rule of {} symbols",
            self.locs.len()
        );
        Loc(loc.unwrap_or(-1))
    }

    /// Bison's value of `$$` before the action runs (yacc.c's
    /// `yyval = yyvsp[1-yylen]`): `$1`, or an unset slot for an empty
    /// rule, where C reads past the top of the stack.
    #[inline]
    pub fn default_yyval(&self) -> Slot {
        self.values.first().copied().unwrap_or(Slot::UNSET)
    }
}

/// Run the action of `rule` over `rhs` and return `$$`. `@$` is not
/// passed: no gram.y action reads it.
#[inline]
pub fn dispatch(rule: u16, cx: &mut Cx, rhs: Rhs<'_>) -> PgResult<Slot> {
    #[cfg(feature = "coverage")]
    crate::coverage::hit_rule(rule);
    generated::dispatch::dispatch(rule, cx, rhs)
}

/// The error of an action that is neither translated nor ported by hand:
/// an internal error (XX000) naming the rule.
#[cold]
pub fn unported(rule: u16) -> Box<PgError> {
    let signature = pg_grammar_tables::Active::rule_signature(rule);
    let line = pg_grammar_tables::Active::rule_line(rule);
    Box::new(pg_lexer::diag::error_at(
        pg_lexer::Site::PORT,
        crate::errors::ERRCODE_INTERNAL_ERROR,
        format!("the action of rule {rule} ({signature}, gram.y L{line}) is not ported"),
        None,
    ))
}

/// The driver's [`Reducer`] that runs the actions on a [`Cx`] it borrows
/// (`Parser` keeps its `Cx` from one parse to the next).
pub struct ActionReducer<'a> {
    pub cx: &'a mut Cx,
}

impl Reducer for ActionReducer<'_> {
    fn sink(&mut self) -> Sink<'_> {
        self.cx.sink()
    }

    fn fetched(&mut self, token: &Token) {
        self.cx.last_token = Some(*token);
    }

    /// The lexer's value: `ival` for `ICONST` and `PARAM`, `str` for the
    /// tokens with text, `keyword` for keywords (gram.y's `%token <...>`
    /// declarations, L689-L700).
    fn shift(&mut self, token: &Token) -> Slot {
        match token.value {
            TokenValue::None => Slot::UNSET,
            TokenValue::Int(i) => Slot::ival(i),
            TokenValue::Keyword(k) => Slot::keyword(k),
            TokenValue::Str(span) => {
                // Source spans and buffer spans are both offsets into the
                // string heap's text, which starts with the source copy.
                let (start, len) = match span {
                    pg_lexer::StrSpan::Source { start, len }
                    | pg_lexer::StrSpan::Buffer { start, len } => (start, len),
                };
                Slot::str(Some(self.cx.ast.strs_mut().span(start, len)))
            }
        }
    }

    fn reduce(&mut self, rule: u16, values: &[Slot], locs: &[i32], loc: i32) -> PgResult<Slot> {
        let _ = loc;
        let slot = dispatch(rule, self.cx, Rhs { values, locs })?;
        // Room for the next action's nodes and cells (decision D88).
        self.cx.check_budget()?;
        Ok(slot)
    }
}

/// Where each rule's action comes from.
pub mod registry {
    use pg_grammar_tables::{Active, Grammar};

    /// How a rule's action is implemented.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ActionSource {
        /// No action in gram.y: `$$ = $1` (or unset for an empty rule).
        Default,
        /// Translated by `xtask gen-actions`.
        Generated,
        /// Hand-written in `actions::hand`.
        Hand,
        /// Neither: running it fails ([`super::unported`]).
        Unported,
    }

    /// One row of the registry.
    #[derive(Clone, Copy, Debug)]
    pub struct ActionInfo {
        /// The rule number (decision D16).
        pub rule: u16,
        /// Bison `--report` spelling: `"lhs: rhs1 rhs2"`, `%empty` for empty.
        pub signature: &'static str,
        /// SHA-256 (hex) of the C action text, from `actions.manifest`;
        /// empty for [`ActionSource::Default`].
        pub c_hash: &'static str,
        /// Line of the action in the pinned gram.y.
        pub gram_line: u32,
        pub source: ActionSource,
        /// The action raises an error on every path: its C reaches
        /// `ereport(ERROR)` or `parser_yyerror` whatever its input, as the
        /// translator reads it, so no parse goes on after a reduction by
        /// the rule (`CREATE ASSERTION`, `MATCH PARTIAL`). `false` for a
        /// hand port and for a rule without an action.
        pub raises: bool,
    }

    /// Every rule with an action, in rule order.
    pub fn table() -> &'static [ActionInfo] {
        super::generated::registry::ACTIONS
    }

    /// The row of `rule`, with or without an action.
    pub fn info(rule: u16) -> ActionInfo {
        let actions = table();
        match actions
            .binary_search_by_key(&rule, |a| a.rule)
            .ok()
            .and_then(|i| actions.get(i))
        {
            Some(&a) => a,
            None => ActionInfo {
                rule,
                signature: Active::rule_signature(rule),
                c_hash: "",
                gram_line: Active::rule_line(rule),
                source: ActionSource::Default,
                raises: false,
            },
        }
    }
}
