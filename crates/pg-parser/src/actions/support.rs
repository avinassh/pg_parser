//! What actions use besides the runtime helpers: C's list macros and
//! casts, string comparisons, the gram.y-private structs, and constants
//! from headers outside the vendored set.
//!
//! The generated actions (`actions/generated/`) and the hand-written ports
//! (`actions/hand/`) import everything they name with one
//! `use crate::actions::support::*;`.
//!
//! As in [`crate::runtime`], where C trusts the grammar (a cast without a
//! check, a list element it knows is there, a pointer it knows is not
//! NULL), these functions check anyway. A failed check is a crash or
//! undefined behaviour in C, which only an action bug can cause: debug
//! builds assert, and release builds return an internal error (XX000)
//! rather than panic.

pub use pg_ast::*;
pub use pg_lexer::keywords::KeywordId;
pub use pg_lexer::site::gram_y;
pub use pg_lexer::{PgError, PgResult, Severity, Site};

pub use crate::actions::Rhs;
pub use crate::context::Cx;
pub use crate::errors::*;
pub use crate::runtime::gram_private::{
    GroupClause, ImportQual, KeyAction, KeyActions, PrivId, PrivTarget, SelectLimit, priv_get,
    priv_mut, priv_new, priv_value,
};
pub use crate::runtime::*;
pub use crate::slot::Slot;

/// An action bug: what C would crash on or misread. Debug builds assert.
#[cold]
pub fn bug(what: &'static str) -> Box<PgError> {
    debug_assert!(false, "gram.y action bug: {what}");
    Box::new(pg_lexer::diag::error_at(
        Site::PORT,
        ERRCODE_INTERNAL_ERROR,
        what,
        None,
    ))
}

/// `*p` and `p->field`: C dereferences `p`, which must not be NULL.
#[inline]
pub fn nn<T>(p: Option<T>) -> PgResult<T> {
    match p {
        Some(v) => Ok(v),
        None => Err(bug("NULL pointer dereference")),
    }
}

/// `(T *) p` or `castNode(T, p)` where the result is dereferenced: `p` is a
/// `T`.
#[inline]
pub fn cast<T: NodeKind>(cx: &Cx, p: Option<NodeId>) -> PgResult<Id<T>> {
    nn(cast_opt(cx, p)?)
}

/// `(T *) p` or `castNode(T, p)`: NULL stays NULL. A node of another type
/// reads as NULL, as the runtime helpers read it.
#[inline]
pub fn cast_opt<T: NodeKind>(cx: &Cx, p: Option<NodeId>) -> PgResult<Option<Id<T>>> {
    match p {
        None => Ok(None),
        Some(n) => match cx.ast.cast::<T>(n) {
            Some(id) => Ok(Some(id)),
            None => {
                debug_assert!(
                    false,
                    "a {:?} where gram.y expects another type",
                    cx.ast.tag(n)
                );
                Ok(None)
            }
        },
    }
}

/// `IsA(p, T)`: C reads `p`'s tag, so `p` must not be NULL.
#[inline]
pub fn is_a<T: NodeKind>(cx: &Cx, p: Option<NodeId>) -> PgResult<bool> {
    Ok(cx.ast.tag(nn(p)?) == T::TAG)
}

/// `(List *) p`: the list a `Node *` or a list element holds; NULL is NIL.
pub fn as_list(cx: &Cx, p: Option<NodeId>) -> PgResult<ListId> {
    match cx.ast.node_list(p) {
        Some(l) => Ok(l),
        None => Err(bug("a node that is not a List used as one")),
    }
}

/// A C enum value converted back to its enum, as an `int` assignment does.
#[inline]
pub fn enum_value<E>(v: Option<E>) -> PgResult<E> {
    match v {
        Some(e) => Ok(e),
        None => Err(bug("an int that is not a value of its enum")),
    }
}

/// `ListCell *` inside `foreach`: a list and a position in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    list: ListId,
    index: usize,
}

impl Cell {
    pub fn new(list: ListId, index: usize) -> Cell {
        Cell { list, index }
    }
}

/// `lfirst(cell)`.
#[inline]
pub fn lfirst(cx: &Cx, cell: Cell) -> PgResult<Option<NodeId>> {
    list_nth(cx, cell.list, cell.index)
}

/// `list_length(l)`; 0 for NIL.
#[inline]
pub fn list_length(cx: &Cx, l: ListId) -> i32 {
    i32::try_from(cx.ast.lists().len(l)).unwrap_or(i32::MAX)
}

/// `list_nth(l, n)`: C asserts that `n` is in range, and reads through
/// NULL for NIL.
#[inline]
pub fn list_nth(cx: &Cx, l: ListId, n: usize) -> PgResult<Option<NodeId>> {
    match cx.ast.lists().items(l).get(n) {
        Some(&item) => Ok(item),
        None => Err(bug("a list element that is not there")),
    }
}

/// `linitial(l)`.
#[inline]
pub fn linitial(cx: &Cx, l: ListId) -> PgResult<Option<NodeId>> {
    list_nth(cx, l, 0)
}

/// `lsecond(l)`.
#[inline]
pub fn lsecond(cx: &Cx, l: ListId) -> PgResult<Option<NodeId>> {
    list_nth(cx, l, 1)
}

/// `lthird(l)`.
#[inline]
pub fn lthird(cx: &Cx, l: ListId) -> PgResult<Option<NodeId>> {
    list_nth(cx, l, 2)
}

/// `llast(l)`.
#[inline]
pub fn llast(cx: &Cx, l: ListId) -> PgResult<Option<NodeId>> {
    match cx.ast.lists().items(l).last() {
        Some(&item) => Ok(item),
        None => Err(bug("llast of NIL")),
    }
}

/// `pstrdup(kw)` of a keyword token's text (`ColLabel: reserved_keyword`):
/// the keyword's spelling, interned. A keyword id the lexer made is always
/// in the table; another reads as the empty string, after a debug assert.
pub fn keyword_str(cx: &mut Cx, k: KeywordId) -> StrId {
    let name = match pg_lexer::keywords::all().get(usize::from(k)) {
        Some(kw) => kw.name,
        None => {
            debug_assert!(false, "keyword id {k} out of range");
            ""
        }
    };
    cx.const_str(name)
}

/// [`Cx::percent_s`] where only the string heap is at hand (inside
/// [`Cx::push_built`]): the string, or `(null)` for NULL.
pub fn percent_s(strs: &StrHeap, s: Option<StrId>) -> &str {
    s.map_or("(null)", |s| strs.get(s))
}

/// A string operand of `strcmp`: a C literal, or a `char *` of the tree.
#[derive(Clone, Copy, Debug)]
pub enum CStr<'a> {
    Lit(&'a str),
    Heap(Option<StrId>),
}

impl CStr<'_> {
    fn bytes<'c>(&'c self, cx: &'c Cx) -> PgResult<&'c [u8]> {
        match *self {
            CStr::Lit(s) => Ok(s.as_bytes()),
            CStr::Heap(s) => Ok(cx.ast.strs().bytes(nn(s)?)),
        }
    }
}

/// `strcmp(a, b)`: the sign of the first difference of the bytes, as
/// `unsigned char`; only the sign is meaningful, as in C.
pub fn strcmp(cx: &Cx, a: CStr<'_>, b: CStr<'_>) -> PgResult<i32> {
    let (a, b) = (a.bytes(cx)?, b.bytes(cx)?);
    Ok(match a.cmp(b) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    })
}

/// `pg_strcasecmp(a, b)` (src/port/pgstrcasecmp.c): ASCII letters compare
/// without case; bytes with the high bit set compare as they are, which is
/// what `isupper` gives for them in the C locale. UNVERIFIED for other
/// locales; gram.y compares only with ASCII literals and tests the result
/// against 0, so only equality matters.
pub fn pg_strcasecmp(cx: &Cx, a: CStr<'_>, b: CStr<'_>) -> PgResult<i32> {
    let (a, b) = (a.bytes(cx)?, b.bytes(cx)?);
    let la = a.iter().map(u8::to_ascii_lowercase);
    let lb = b.iter().map(u8::to_ascii_lowercase);
    Ok(match la.cmp(lb) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    })
}

/// `s[i]` of a `char *`; the terminating NUL reads as 0, as in C.
pub fn str_byte(cx: &Cx, s: Option<StrId>, i: i32) -> PgResult<u8> {
    let bytes = cx.ast.strs().bytes(nn(s)?);
    match usize::try_from(i) {
        Ok(i) if i == bytes.len() => Ok(0),
        Ok(i) => bytes
            .get(i)
            .copied()
            .ok_or_else(|| bug("a string index out of range")),
        Err(_) => Err(bug("a string index out of range")),
    }
}

// Constants gram.y uses from headers outside the vendored set, with their
// values at the pin (REL_18_7, in the oracle's source tree).

/// `REPLICA_IDENTITY_DEFAULT` (src/include/catalog/pg_class.h L183).
pub const REPLICA_IDENTITY_DEFAULT: u8 = b'd';
/// `REPLICA_IDENTITY_NOTHING` (pg_class.h L186).
pub const REPLICA_IDENTITY_NOTHING: u8 = b'n';
/// `REPLICA_IDENTITY_FULL` (pg_class.h L188).
pub const REPLICA_IDENTITY_FULL: u8 = b'f';
/// `REPLICA_IDENTITY_INDEX` (pg_class.h L193).
pub const REPLICA_IDENTITY_INDEX: u8 = b'i';
/// `ATTRIBUTE_IDENTITY_ALWAYS` (src/include/catalog/pg_attribute.h L226).
pub const ATTRIBUTE_IDENTITY_ALWAYS: u8 = b'a';
/// `ATTRIBUTE_IDENTITY_BY_DEFAULT` (pg_attribute.h L227).
pub const ATTRIBUTE_IDENTITY_BY_DEFAULT: u8 = b'd';
/// `ATTRIBUTE_GENERATED_STORED` (pg_attribute.h L229).
pub const ATTRIBUTE_GENERATED_STORED: u8 = b's';
/// `ATTRIBUTE_GENERATED_VIRTUAL` (pg_attribute.h L230).
pub const ATTRIBUTE_GENERATED_VIRTUAL: u8 = b'v';
/// `AMTYPE_INDEX` (src/include/catalog/pg_am.h L61).
pub const AMTYPE_INDEX: u8 = b'i';
/// `AMTYPE_TABLE` (pg_am.h L62).
pub const AMTYPE_TABLE: u8 = b't';
/// `TRIGGER_FIRES_ON_ORIGIN` (src/include/commands/trigger.h L151).
pub const TRIGGER_FIRES_ON_ORIGIN: u8 = b'O';
/// `TRIGGER_FIRES_ALWAYS` (trigger.h L152).
pub const TRIGGER_FIRES_ALWAYS: u8 = b'A';
/// `TRIGGER_FIRES_ON_REPLICA` (trigger.h L153).
pub const TRIGGER_FIRES_ON_REPLICA: u8 = b'R';
/// `TRIGGER_DISABLED` (trigger.h L154).
pub const TRIGGER_DISABLED: u8 = b'D';
/// `TRIGGER_TYPE_BEFORE` (src/include/catalog/pg_trigger.h L95).
pub const TRIGGER_TYPE_BEFORE: i32 = 1 << 1;
/// `TRIGGER_TYPE_INSERT` (pg_trigger.h L96).
pub const TRIGGER_TYPE_INSERT: i32 = 1 << 2;
/// `TRIGGER_TYPE_DELETE` (pg_trigger.h L97).
pub const TRIGGER_TYPE_DELETE: i32 = 1 << 3;
/// `TRIGGER_TYPE_UPDATE` (pg_trigger.h L98).
pub const TRIGGER_TYPE_UPDATE: i32 = 1 << 4;
/// `TRIGGER_TYPE_TRUNCATE` (pg_trigger.h L99).
pub const TRIGGER_TYPE_TRUNCATE: i32 = 1 << 5;
/// `TRIGGER_TYPE_INSTEAD` (pg_trigger.h L100).
pub const TRIGGER_TYPE_INSTEAD: i32 = 1 << 6;
/// `TRIGGER_TYPE_AFTER` (pg_trigger.h L107).
pub const TRIGGER_TYPE_AFTER: i32 = 0;
/// `XML_STANDALONE_YES` (src/include/utils/xml.h L27, enum
/// `XmlStandaloneType`).
pub const XML_STANDALONE_YES: i32 = 0;
/// `XML_STANDALONE_NO` (xml.h L28).
pub const XML_STANDALONE_NO: i32 = 1;
/// `XML_STANDALONE_NO_VALUE` (xml.h L29).
pub const XML_STANDALONE_NO_VALUE: i32 = 2;
/// `XML_STANDALONE_OMITTED` (xml.h L30).
pub const XML_STANDALONE_OMITTED: i32 = 3;
/// `TEXTOID` (src/include/catalog/pg_type_d.h L150, generated from
/// pg_type.dat).
pub const TEXTOID: u32 = 25;
/// `DEFAULT_INDEX_TYPE` (src/include/catalog/index.h L21).
pub const DEFAULT_INDEX_TYPE: &str = "btree";

// Mixed-case names, kept as gram.y spells them.
/// `InvalidOid` (src/include/postgres_ext.h L37).
#[allow(non_upper_case_globals)]
pub const InvalidOid: u32 = 0;
/// `InvalidRelFileNumber` (src/include/common/relpath.h L26; a
/// `RelFileNumber` is an `Oid`).
#[allow(non_upper_case_globals)]
pub const InvalidRelFileNumber: u32 = InvalidOid;
/// `InvalidSubTransactionId` (src/include/c.h L644; a `SubTransactionId`
/// is a `uint32`).
#[allow(non_upper_case_globals)]
pub const InvalidSubTransactionId: u32 = 0;
/// `NoLock` (src/include/storage/lockdefs.h L34).
#[allow(non_upper_case_globals)]
pub const NoLock: i32 = 0;
/// `AccessShareLock` (lockdefs.h L36).
#[allow(non_upper_case_globals)]
pub const AccessShareLock: i32 = 1;
/// `RowShareLock` (lockdefs.h L37).
#[allow(non_upper_case_globals)]
pub const RowShareLock: i32 = 2;
/// `RowExclusiveLock` (lockdefs.h L38).
#[allow(non_upper_case_globals)]
pub const RowExclusiveLock: i32 = 3;
/// `ShareUpdateExclusiveLock` (lockdefs.h L39).
#[allow(non_upper_case_globals)]
pub const ShareUpdateExclusiveLock: i32 = 4;
/// `ShareLock` (lockdefs.h L41).
#[allow(non_upper_case_globals)]
pub const ShareLock: i32 = 5;
/// `ShareRowExclusiveLock` (lockdefs.h L42).
#[allow(non_upper_case_globals)]
pub const ShareRowExclusiveLock: i32 = 6;
/// `ExclusiveLock` (lockdefs.h L44).
#[allow(non_upper_case_globals)]
pub const ExclusiveLock: i32 = 7;
/// `AccessExclusiveLock` (lockdefs.h L45).
#[allow(non_upper_case_globals)]
pub const AccessExclusiveLock: i32 = 8;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_macros_read_elements() {
        let mut cx = Cx::new(Ast::new(""));
        let a = cx.ast.alloc(Integer { ival: 1 }).node();
        let l = cx.ast.lists_mut().list_make(&[Some(a), None]);
        assert_eq!(linitial(&cx, l).unwrap(), Some(a));
        assert_eq!(lsecond(&cx, l).unwrap(), None);
        assert_eq!(llast(&cx, l).unwrap(), None);
        assert_eq!(list_length(&cx, l), 2);
        assert_eq!(lfirst(&cx, Cell::new(l, 0)).unwrap(), Some(a));
        assert_eq!(as_list(&cx, None).unwrap(), ListId::NIL);
        let node = cx.ast.list_node(l);
        assert_eq!(as_list(&cx, node).unwrap(), l);
        assert!(is_a::<Integer>(&cx, Some(a)).unwrap());
        assert_eq!(
            cast_opt::<Integer>(&cx, Some(a)).unwrap().map(Id::node),
            Some(a)
        );
    }

    #[test]
    fn string_comparisons_follow_c() {
        let mut cx = Cx::new(Ast::new("Abc"));
        let s = Some(cx.ast.strs_mut().span(0, 3));
        assert_eq!(strcmp(&cx, CStr::Heap(s), CStr::Lit("Abc")).unwrap(), 0);
        assert_eq!(strcmp(&cx, CStr::Heap(s), CStr::Lit("abc")).unwrap(), -1);
        assert_eq!(
            pg_strcasecmp(&cx, CStr::Heap(s), CStr::Lit("aBC")).unwrap(),
            0
        );
        assert_eq!(
            pg_strcasecmp(&cx, CStr::Lit("ab"), CStr::Lit("abc")).unwrap(),
            -1
        );
        assert_eq!(str_byte(&cx, s, 1).unwrap(), b'b');
        assert_eq!(str_byte(&cx, s, 3).unwrap(), 0);
        assert_eq!(percent_s(cx.ast.strs(), None), "(null)");
        assert_eq!(percent_s(cx.ast.strs(), s), "Abc");
    }
}
