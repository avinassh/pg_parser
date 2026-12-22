//! The 8-byte value-stack slot (PostgreSQL's `YYSTYPE`).
//!
//! Every `%union` member in gram.y is a pointer, an int, a bool, a char or an
//! enum, so C's `YYSTYPE` is one machine word. Slot size was the
//! second-largest performance lever in the prototype (8 B: 23-25 ms on the
//! benchmark corpus; 136 B: 44.5 ms), so this must stay 8 bytes.
//!
//! The design sketched an untagged `union`; this is a safe `u64` instead
//! (decision D7), so the parser has zero `unsafe`. Each `%union` member has
//! a constructor and an accessor, generated from gram.y with the actions
//! (`actions::generated::slots`): `Slot::node(v)`, `slot.as_node()`,
//! `rhs.node(k)`. Pointers are stored as their arena ids (0 for NULL),
//! scalars and enums as their C value, and gram.y's private structs as a
//! [`crate::runtime::gram_private::PrivId`].
//!
//! Bison has already type-checked every `$n` against the declared types, so
//! release builds carry no tag. Debug builds carry a [`SlotTag`] next to the
//! bits and check it on every read, which catches porting mistakes: a slot
//! written as one member and read as another. A slot nothing has written
//! ([`Slot::UNSET`], what an empty rule without an action leaves, where C
//! reads past the stack) reads as zero bits as any member.

pub use crate::actions::generated::slots::SlotTag;

/// One value-stack entry.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Slot {
    bits: u64,
    #[cfg(debug_assertions)]
    tag: SlotTag,
}

impl Slot {
    /// The "unset" value (also `Slot::default()`).
    pub const UNSET: Slot = Slot {
        bits: 0,
        #[cfg(debug_assertions)]
        tag: SlotTag::Unset,
    };

    /// A slot holding `bits` for member `tag`; the generated constructors
    /// call this.
    #[inline(always)]
    pub fn new(tag: SlotTag, bits: u64) -> Slot {
        #[cfg(not(debug_assertions))]
        let _ = tag;
        Slot {
            bits,
            #[cfg(debug_assertions)]
            tag,
        }
    }

    /// The bits of a slot read as member `tag`; the generated accessors
    /// call this. Debug builds assert that the slot holds `tag`, or nothing.
    #[inline(always)]
    pub fn get(self, tag: SlotTag) -> u64 {
        #[cfg(debug_assertions)]
        debug_assert!(
            self.tag == tag || self.tag == SlotTag::Unset,
            "slot written as {:?} read as {tag:?}",
            self.tag
        );
        #[cfg(not(debug_assertions))]
        let _ = tag;
        self.bits
    }
}

impl std::fmt::Debug for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        #[cfg(debug_assertions)]
        return write!(f, "Slot({:?}, {:#x})", self.tag, self.bits);
        #[cfg(not(debug_assertions))]
        return write!(f, "Slot({:#x})", self.bits);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pg_ast::{ListId, NodeId};

    #[test]
    fn slot_is_one_word() {
        // The bits are a u64 on every target, so a release slot is 8 bytes
        // whatever the word size. A debug build adds the tag, which takes one
        // alignment unit of that u64: 8 bytes on 64-bit targets, 4 on i686,
        // where a u64 is aligned to 4 (16 and 12 bytes in all).
        #[cfg(not(debug_assertions))]
        assert_eq!(std::mem::size_of::<Slot>(), std::mem::size_of::<u64>());
        #[cfg(debug_assertions)]
        assert_eq!(
            std::mem::size_of::<Slot>(),
            std::mem::size_of::<u64>() + std::mem::align_of::<u64>()
        );
    }

    #[test]
    fn members_round_trip() {
        for i in [0, 1, -1, i32::MIN, i32::MAX] {
            assert_eq!(Slot::ival(i).as_ival(), i);
        }
        assert!(Slot::boolean(true).as_boolean());
        assert!(!Slot::boolean(false).as_boolean());
        assert_eq!(Slot::node(None).as_node(), None);
        let n = NodeId::from_index(41);
        assert_eq!(Slot::node(Some(n)).as_node(), Some(n));
        assert_eq!(Slot::list(ListId::NIL).as_list(), ListId::NIL);
        assert_eq!(Slot::chr(b'x').as_chr(), b'x');
        assert_eq!(Slot::keyword(7).as_keyword(), 7);
        assert_eq!(
            Slot::jtype(pg_ast::JoinType::JoinRight).as_jtype(),
            pg_ast::JoinType::JoinRight
        );
        // An unset slot reads as zero as anything.
        assert_eq!(Slot::UNSET.as_node(), None);
        assert_eq!(Slot::UNSET.as_ival(), 0);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "slot written as Node read as List")]
    fn debug_builds_check_the_tag() {
        let _ = Slot::node(None).as_list();
    }
}
