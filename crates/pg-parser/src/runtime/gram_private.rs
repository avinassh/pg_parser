//! gram.y's private structs (L94-L137): values some nonterminals produce
//! that are not nodes and never reach the final tree.
//!
//! In C they are palloc'd and passed by pointer through `YYSTYPE`. Here most
//! of them fit in the 8-byte [`crate::slot::Slot`] itself, packed by the
//! generated slot accessors: `GroupClause` (bool + list), `KeyAction` (byte +
//! list), `ImportQual` (enum + list) and `PrivTarget` (two small enums +
//! list). Two do not fit. `SelectLimit` lives in `Cx::select_limits`, and a
//! slot holds its index (`SlotTag::Aux`). `KeyActions` holds two `KeyAction`
//! values, which go into `Cx::key_actions`; the slot holds the two indices
//! (0 for none). Nothing aliases these values in gram.y, so copying them by
//! value is exact.
//!
//! TODO(M3): write the packing accessors and test that each round-trips.

use pg_ast::{ListId, Loc, NodeId};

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

/// `KeyActions` (`key_actions`): indices into the `KeyAction` side vector.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyActions {
    pub update_action: Option<u32>,
    pub delete_action: Option<u32>,
}
