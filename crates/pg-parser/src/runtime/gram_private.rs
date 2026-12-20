//! gram.y's private structs (L94-L137): values some nonterminals produce
//! that are not nodes and never reach the final tree.
//!
//! In C they are palloc'd and passed by pointer through `YYSTYPE`. Here
//! every one of them lives in a side vector of [`Cx`], one vector per
//! struct type, and a slot or a field holds a [`PrivId`]: the index plus
//! one, so that 0 is C's NULL. Pointer semantics stay exact, which matters
//! where an action changes a struct it was given:
//!
//! ```text
//! select_limit: limit_clause offset_clause      $$ = $1;
//!                                               ($$)->limitOffset = $2;
//! ```
//!
//! changes the `SelectLimit` that `$1` points to, here as in C. The
//! translator treats all six structs alike ([`priv_new`] for `palloc`,
//! [`priv_get`] and [`priv_mut`] for `->`), and a helper that C passes a
//! struct pointer takes the struct by value ([`priv_value`]), as
//! `insert_select_options` does.
//!
//! Fields keep C's types, except that an enum is stored as its C value
//! (`i32`, as C stores it), since gram.y assigns them from enumerators of
//! several enums. The vectors belong to one parse: [`Buffers`] moves them
//! out of a finished [`Cx`] and into the next one, cleared, so that a
//! reused `Parser` stops allocating.

use std::marker::PhantomData;
use std::num::NonZeroU32;

use pg_ast::{ListId, Loc, NodeId};
use pg_lexer::PgResult;

use crate::context::Cx;
use crate::errors::ERRCODE_INTERNAL_ERROR;

/// `PrivTarget` (`privilege_target`): GRANT/REVOKE target.
#[derive(Clone, Copy, Debug, Default)]
pub struct PrivTarget {
    /// `GrantTargetType` (C enum value).
    pub targtype: i32,
    /// `ObjectType` (C enum value).
    pub objtype: i32,
    pub objs: ListId,
}

/// `ImportQual` (`import_qualification`).
#[derive(Clone, Copy, Debug, Default)]
pub struct ImportQual {
    /// `ImportForeignSchemaType` (C enum value).
    pub r#type: i32,
    pub table_names: ListId,
}

/// `SelectLimit` (`select_limit`, `limit_clause`).
#[derive(Clone, Copy, Debug, Default)]
pub struct SelectLimit {
    pub limit_offset: Option<NodeId>,
    pub limit_count: Option<NodeId>,
    /// `LimitOption` (C enum value); `LIMIT_OPTION_WITH_TIES` for WITH TIES.
    pub limit_option: i32,
    /// Location of OFFSET, if present.
    pub offset_loc: Loc,
    /// Location of LIMIT/FETCH, if present.
    pub count_loc: Loc,
    /// Location of WITH TIES, if present.
    pub option_loc: Loc,
}

/// `GroupClause` (`group_clause`).
#[derive(Clone, Copy, Debug, Default)]
pub struct GroupClause {
    pub distinct: bool,
    pub list: ListId,
}

/// `KeyAction` (`key_action`): `action` is the `FKCONSTR_ACTION_*` char.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyAction {
    pub action: u8,
    pub cols: ListId,
}

/// `KeyActions` (`key_actions`): the ON UPDATE and ON DELETE actions.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyActions {
    pub update_action: Option<PrivId<KeyAction>>,
    pub delete_action: Option<PrivId<KeyAction>>,
}

/// A pointer to a private struct of type `T`: its index in `T`'s side
/// vector, plus one. `Option<PrivId<T>>` is C's `T *`, `None` its NULL.
pub struct PrivId<T> {
    raw: NonZeroU32,
    kind: PhantomData<fn() -> T>,
}

impl<T> PrivId<T> {
    /// The raw value a slot stores (never 0).
    pub fn to_raw(self) -> u32 {
        self.raw.get()
    }

    /// The inverse of [`PrivId::to_raw`]; 0 is NULL.
    pub fn from_raw(raw: u32) -> Option<Self> {
        NonZeroU32::new(raw).map(|raw| PrivId {
            raw,
            kind: PhantomData,
        })
    }

    fn index(self) -> usize {
        self.raw.get() as usize - 1
    }
}

impl<T> Clone for PrivId<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for PrivId<T> {}

impl<T> PartialEq for PrivId<T> {
    fn eq(&self, other: &Self) -> bool {
        self.raw == other.raw
    }
}

impl<T> Eq for PrivId<T> {}

impl<T> std::fmt::Debug for PrivId<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PrivId({})", self.raw)
    }
}

/// A private struct type and its side vector in [`Cx`].
pub trait Private: Copy + Default + 'static {
    fn store(cx: &Cx) -> &Vec<Self>;
    fn store_mut(cx: &mut Cx) -> &mut Vec<Self>;
}

macro_rules! private {
    ($t:ty, $field:ident) => {
        impl Private for $t {
            fn store(cx: &Cx) -> &Vec<Self> {
                &cx.$field
            }
            fn store_mut(cx: &mut Cx) -> &mut Vec<Self> {
                &mut cx.$field
            }
        }
    };
}

private!(PrivTarget, priv_targets);
private!(ImportQual, import_quals);
private!(SelectLimit, select_limits);
private!(GroupClause, group_clauses);
private!(KeyAction, key_actions);
private!(KeyActions, key_action_pairs);

/// `palloc(sizeof(T))`: a new zeroed struct. `None` only if a parse made
/// more than `u32::MAX - 1` of them, which input of at most 1 GiB cannot.
pub fn priv_new<T: Private>(cx: &mut Cx) -> Option<PrivId<T>> {
    let v = T::store_mut(cx);
    v.push(T::default());
    u32::try_from(v.len()).ok().and_then(PrivId::from_raw)
}

/// The struct `h` points to: C's `h->field` reads.
pub fn priv_get<T: Private>(cx: &Cx, h: Option<PrivId<T>>) -> PgResult<&T> {
    match h.and_then(|h| T::store(cx).get(h.index())) {
        Some(v) => Ok(v),
        None => Err(null_private()),
    }
}

/// The struct `h` points to, to change: C's `h->field = ...`.
pub fn priv_mut<T: Private>(cx: &mut Cx, h: Option<PrivId<T>>) -> PgResult<&mut T> {
    match h.and_then(|h| T::store_mut(cx).get_mut(h.index())) {
        Some(v) => Ok(v),
        None => Err(null_private()),
    }
}

/// The struct `h` points to, by value, for a helper that takes a C pointer
/// to it (`insert_select_options`); NULL is `None`.
pub fn priv_value<T: Private>(cx: &Cx, h: Option<PrivId<T>>) -> PgResult<Option<T>> {
    match h {
        None => Ok(None),
        Some(h) => match T::store(cx).get(h.index()) {
            Some(v) => Ok(Some(*v)),
            None => Err(null_private()),
        },
    }
}

/// C dereferences a NULL (or foreign) private pointer: a crash in C, which
/// only an action bug can cause. Debug builds assert.
fn null_private() -> Box<pg_lexer::PgError> {
    debug_assert!(false, "dereference of a NULL gram.y private struct");
    Box::new(pg_lexer::diag::error_at(
        ERRCODE_INTERNAL_ERROR,
        "dereference of a NULL gram.y private struct",
        None,
    ))
}

/// The side vectors of one parse, and [`Cx::scratch`], kept between
/// parses by `Parser` so that a warmed-up parser does not allocate them
/// again (decision D19).
#[derive(Default)]
pub struct Buffers {
    priv_targets: Vec<PrivTarget>,
    import_quals: Vec<ImportQual>,
    select_limits: Vec<SelectLimit>,
    group_clauses: Vec<GroupClause>,
    key_actions: Vec<KeyAction>,
    key_action_pairs: Vec<KeyActions>,
    scratch: String,
}

impl Buffers {
    /// Move the (cleared) vectors into `cx`.
    pub fn install(mut self, cx: &mut Cx) {
        self.priv_targets.clear();
        self.import_quals.clear();
        self.select_limits.clear();
        self.group_clauses.clear();
        self.key_actions.clear();
        self.key_action_pairs.clear();
        self.scratch.clear();
        cx.priv_targets = self.priv_targets;
        cx.import_quals = self.import_quals;
        cx.select_limits = self.select_limits;
        cx.group_clauses = self.group_clauses;
        cx.key_actions = self.key_actions;
        cx.key_action_pairs = self.key_action_pairs;
        cx.scratch = self.scratch;
    }

    /// Take the vectors out of a finished `cx`.
    pub fn take(cx: &mut Cx) -> Buffers {
        Buffers {
            priv_targets: std::mem::take(&mut cx.priv_targets),
            import_quals: std::mem::take(&mut cx.import_quals),
            select_limits: std::mem::take(&mut cx.select_limits),
            group_clauses: std::mem::take(&mut cx.group_clauses),
            key_actions: std::mem::take(&mut cx.key_actions),
            key_action_pairs: std::mem::take(&mut cx.key_action_pairs),
            scratch: std::mem::take(&mut cx.scratch),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pg_ast::Ast;

    #[test]
    fn private_structs_behave_like_pointers() {
        let mut cx = Cx::new(Ast::new(""));
        let a = priv_new::<SelectLimit>(&mut cx);
        let b = priv_new::<SelectLimit>(&mut cx);
        assert_ne!(a, b);
        priv_mut(&mut cx, a).unwrap().limit_option = 2;
        // `$$ = $1; ($$)->field = ...` changes what `$1` points to.
        let alias = a;
        priv_mut(&mut cx, alias).unwrap().offset_loc = Loc(7);
        let v = priv_value(&cx, a).unwrap().unwrap();
        assert_eq!((v.limit_option, v.offset_loc), (2, Loc(7)));
        assert_eq!(priv_get(&cx, b).unwrap().limit_option, 0);
        assert!(priv_value::<SelectLimit>(&cx, None).unwrap().is_none());
        let raw = a.map(PrivId::to_raw).unwrap();
        assert_eq!(PrivId::<SelectLimit>::from_raw(raw), a);
        assert_eq!(PrivId::<SelectLimit>::from_raw(0), None);
    }

    #[test]
    fn buffers_move_between_parses() {
        let mut cx = Cx::new(Ast::new(""));
        let k = priv_new::<KeyAction>(&mut cx);
        let pair = priv_new::<KeyActions>(&mut cx);
        priv_mut(&mut cx, pair).unwrap().update_action = k;
        let buffers = Buffers::take(&mut cx);
        let mut next = Cx::new(Ast::new(""));
        buffers.install(&mut next);
        assert!(next.key_actions.is_empty() && next.key_action_pairs.is_empty());
        assert!(next.key_actions.capacity() > 0);
    }
}
