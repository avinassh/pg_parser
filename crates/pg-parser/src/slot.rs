//! The 8-byte value-stack slot (PostgreSQL's `YYSTYPE`).
//!
//! Every `%union` member in gram.y is a pointer, an int, a bool, a char or an
//! enum, so C's `YYSTYPE` is one machine word. Slot size was the
//! second-largest performance lever in the prototype (8 B: 23-25 ms on the
//! benchmark corpus; 136 B: 44.5 ms), so this must stay 8 bytes.
//!
//! The design sketched an untagged `union`; this skeleton uses a safe
//! `u64` newtype instead (decision D7 in `docs/decisions.md`), so the parser
//! has zero `unsafe`. Each `%type` maps to one constructor/accessor pair, and
//! Bison has already type-checked every `$n` against the declared types, so
//! accessors do not need a tag in release builds. Debug builds will carry a
//! [`SlotTag`] inside each `Slot` (a field under `cfg(debug_assertions)`)
//! and assert on every access, which catches porting mistakes for free
//! (TODO(M3)). Keeping the tag in the slot, rather than in a parallel stack,
//! means the driver and the `Reducer` interface stay as they are.

use pg_ast::{ListId, NodeId, StrId};

/// One value-stack entry.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Slot(u64);

/// What a slot holds; only tracked in debug builds.
///
/// TODO(M3): one variant per gram.y `%union` member that actions use
/// (`node`, `list`, `str`, `keyword`, `ival`, `boolean`, `chr`, the enums,
/// and the grammar-private structs in [`crate::runtime::gram_private`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotTag {
    /// Nothing written yet: what an empty rule without an action leaves.
    /// C reads `yyvsp[1 - yylen]` out of bounds there; we must not.
    Unset,
    Node,
    List,
    Str,
    Keyword,
    Int,
    Bool,
    Char,
    Enum,
    /// An index into one of the grammar-private side tables.
    Aux,
}

impl Slot {
    /// The "unset" value (also `Slot::default()`).
    pub const UNSET: Slot = Slot(0);

    /// `Node *` (NULL allowed).
    pub fn node(n: Option<NodeId>) -> Slot {
        Slot(n.map_or(0, |n| u64::from(n.to_raw())))
    }

    /// Read a `Node *`.
    pub fn as_node(self) -> Option<NodeId> {
        NodeId::from_raw(self.0 as u32)
    }

    /// `List *`.
    pub fn list(l: ListId) -> Slot {
        Slot(u64::from(l.to_raw()))
    }

    /// Read a `List *`.
    pub fn as_list(self) -> ListId {
        ListId::from_raw(self.0 as u32)
    }

    /// `char *` (NULL allowed).
    pub fn str(s: Option<StrId>) -> Slot {
        Slot(s.map_or(0, |s| u64::from(s.to_raw())))
    }

    /// Read a `char *`.
    pub fn as_str(self) -> Option<StrId> {
        StrId::from_raw(self.0 as u32)
    }

    /// `int` (`ival`).
    pub fn int(i: i32) -> Slot {
        Slot(u64::from(i as u32))
    }

    /// Read an `int`.
    pub fn as_int(self) -> i32 {
        self.0 as u32 as i32
    }

    /// `bool`.
    pub fn boolean(b: bool) -> Slot {
        Slot(u64::from(b))
    }

    /// Read a `bool`.
    pub fn as_bool(self) -> bool {
        self.0 != 0
    }

    /// Raw bits, for the enum, keyword and aux accessors the generated code
    /// defines on top (`Slot::join_type`, ...).
    pub fn bits(self) -> u64 {
        self.0
    }

    /// Inverse of [`Slot::bits`].
    pub fn from_bits(bits: u64) -> Slot {
        Slot(bits)
    }
}

impl std::fmt::Debug for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Slot({:#x})", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_is_one_word() {
        assert_eq!(std::mem::size_of::<Slot>(), 8);
    }

    #[test]
    fn scalars_round_trip() {
        for i in [0, 1, -1, i32::MIN, i32::MAX] {
            assert_eq!(Slot::int(i).as_int(), i);
        }
        assert!(Slot::boolean(true).as_bool());
        assert!(!Slot::boolean(false).as_bool());
        assert_eq!(Slot::node(None).as_node(), None);
        let n = NodeId::from_index(41);
        assert_eq!(Slot::node(Some(n)).as_node(), Some(n));
    }
}
