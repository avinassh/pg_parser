//! Strings of one parse.
//!
//! The heap owns two buffers. The text is a copy of the source, followed by
//! every string PostgreSQL rewrites (downcased identifiers, decoded escapes,
//! joined continuation strings) and the literals that actions add (such as
//! `"pg_catalog"`). The computed strings are the `psprintf` results that
//! actions add. A [`StrId`] names a span of one of them (decision D19). C
//! copies the input too (`scan.l`, `scanner_init`), so the tree does not
//! borrow the caller's string.
//!
//! While the parse runs, the text is bytes: the lexer appends to it through
//! its `Sink::buf`, and a lexer `StrSpan` offset (source or buffer) is a
//! position in it, because the source copy starts at offset 0. After a
//! successful parse, [`StrHeap::seal`] checks the text as UTF-8 once and
//! turns it into a `String`, so [`StrHeap::get`] is a plain slice from then
//! on. Without `unsafe`, a byte buffer could only be read as `&str` by
//! checking it on every read.
//!
//! The computed strings are a `String` from the start, since each is made
//! from `&str`s, so they are never checked, and reading one costs nothing
//! during the parse as well. `var_name: var_name '.' ColId` formats the
//! whole name again at every dot (`psprintf("%s.%s")`, gram.y L1809), and
//! checking each partial name as the next dot read it, and all of them
//! again at [`StrHeap::seal`], cost up to fourteen times what PostgreSQL's
//! parser spends on such a statement (TODO.md item 24, decision D96).
//! [`StrHeap::extend`] also makes each such name on the bytes of the one
//! before it, so that a name of `k` parts is written once, where C writes
//! it about `k / 2` times over.
//!
//! ## Strings that actions add
//!
//! Strings are never changed in place once made (gram.y only replaces a
//! `char *` field with another string, as `doNegateFloat` does, gram.y
//! L19178-L19188), so a [`StrId`] can be shared freely:
//!
//! | C | Here |
//! |---|---|
//! | `"pg_catalog"`, `"int4"`, `"="`, `"analyze"`: a string literal, as in `makeString("pg_catalog")` or `SystemTypeName("int4")` | [`StrHeap::intern`]: stored once per parse, then the same id; never fails |
//! | `pstrdup(kw)` of a keyword token's text (`ColLabel: unreserved_keyword`) | [`StrHeap::intern`] of the keyword's spelling, a `&'static str` |
//! | `pstrdup(s)` of a string the tree already holds | the same [`StrId`]: no copy |
//! | `psprintf("%s.%s", s, ..)` | [`StrHeap::extend`] of `s` when `s` is the computed string that ends the computed strings, else [`StrHeap::push`] of the formatted text |
//! | `doNegateFloat`'s `oldval + 1`, a pointer past a `-` | [`StrHeap::tail`]: the same bytes, after the `-` |
//! | `doNegateFloat`'s `psprintf("-%s", ..)` | [`StrHeap::widen`] when a `-` is just before the string's bytes, else [`StrHeap::push`] of the formatted text |
//! | `psprintf("%d", ..)`, `psprintf("$%d", ..)` | [`StrHeap::push`] of the formatted text: fails with [`StrHeapFull`] when the heap is full |
//!
//! ## Bound
//!
//! Offsets and ids are `u32` (decision D19), so the text and the number of
//! strings must stay within `u32::MAX` (4 GiB, 4 Gi strings). For a source
//! of `n` bytes the heap divides that room as follows:
//!
//! | Part | Bytes | Strings |
//! |---|---|---|
//! | the source copy | `n` | 0 |
//! | the lexer ([`StrHeap::buf_mut`]) and the parser ([`StrHeap::span`]) | at most `2n` | at most `n` |
//! | constants ([`StrHeap::intern`]) | at most 64 KiB | at most 64 Ki |
//! | computed strings ([`StrHeap::push`]) | the rest | the rest |
//!
//! The lexer's share is a contract on the lexer: a literal's value is never
//! longer than its token, and only a `U&` literal's value is written twice,
//! raw and then de-escaped (`str_udeescape`, parser.c L286-L305); the parser
//! makes at most one span per token, and a token is at least one byte. The
//! constants' share is about seven times what gram.y can use: its 333
//! distinct string literals and the 494 keywords take 9,097 bytes in all.
//!
//! [`StrHeap::push`] is the only part that can run out. It keeps the shares
//! of the lexer and of the constants free, so they never fail, and returns
//! [`StrHeapFull`] instead of passing the bound. The shares fit for any
//! source up to [`StrHeap::MAX_SOURCE_LEN`] (about 1.33 GiB). Input is at
//! most 1 GiB (`pg_lexer::MAX_INPUT_LEN`, decision D25), so computed strings
//! always have at least 1 GiB - 64 KiB, and about 4 GiB for small inputs.
//!
//! The offsets follow the table. The text holds the first three parts, so
//! it never reaches `3n + 64 KiB`, and a computed string's offset counts
//! from there ([`StrHeap::computed_base`]): an offset says which buffer
//! holds the string, with no flag to store.
//!
//! C has no such bound: it pallocs until memory runs out, and some input
//! makes it allocate far more than its own length. `var_name: var_name '.'
//! ColId` formats the whole name again at every dot (`psprintf("%s.%s")`,
//! gram.y L1809), so in C `SET a.a.….a = 1` with `k` parts makes about `k²`
//! bytes: 65,536 parts, a 131 KB statement, make 4 GiB. Here
//! [`StrHeap::extend`] makes that name in `2k` bytes. pg-parser reports
//! [`StrHeapFull`] as PostgreSQL reports a failed `palloc`: SQLSTATE 53200,
//! "out of memory". UNVERIFIED: whether PostgreSQL fails on such input, and
//! how, depends on the memory of the machine it runs on, so such inputs are
//! outside what the oracle can compare.

use std::collections::HashMap;
use std::fmt;
use std::hash::{BuildHasherDefault, Hasher};
use std::str::Utf8Error;

use crate::ids::StrId;

/// Bytes, and separately strings, kept for [`StrHeap::intern`] (module
/// docs, "Bound").
const INTERN_RESERVE: u32 = 1 << 16;

// The source copy, the lexer's `2n` and the constants fit in `u32` offsets
// for the longest source a heap takes.
const _: () =
    assert!(3 * (StrHeap::MAX_SOURCE_LEN as u64) + INTERN_RESERVE as u64 <= u32::MAX as u64);

/// Where one string's bytes are in the heap's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    start: u32,
    len: u32,
}

impl Span {
    fn range(self) -> std::ops::Range<usize> {
        self.start as usize..(self.start + self.len) as usize
    }
}

/// The heap's text, in one of two states. Two fields rather than an enum,
/// so that reopening a sealed text hands out the byte buffer directly.
#[derive(Clone, Debug, Default)]
struct Text {
    /// While parsing: bytes the lexer and [`StrHeap::intern`] append to.
    /// Empty, and without an allocation, while `sealed` holds the text.
    open: Vec<u8>,
    /// After [`StrHeap::seal`]: checked UTF-8.
    sealed: Option<String>,
}

impl Text {
    fn bytes(&self) -> &[u8] {
        match &self.sealed {
            Some(s) => s.as_bytes(),
            None => &self.open,
        }
    }

    fn into_bytes(self) -> Vec<u8> {
        match self.sealed {
            Some(s) => s.into_bytes(),
            None => self.open,
        }
    }

    fn push_str(&mut self, s: &str) {
        match &mut self.sealed {
            Some(t) => t.push_str(s),
            None => self.open.extend_from_slice(s.as_bytes()),
        }
    }

    /// The text at `range`, if it is inside the text and UTF-8.
    fn get(&self, range: std::ops::Range<usize>) -> Option<&str> {
        match &self.sealed {
            Some(s) => s.get(range),
            None => std::str::from_utf8(self.open.get(range)?).ok(),
        }
    }
}

/// FNV-1a, for the map of interned constants. Its keys are the program's
/// own string literals, never input, so it needs no protection against
/// chosen collisions, and it is several times faster than the standard
/// hasher on such short keys.
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
}

impl Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// The interned constants of one parse, by content.
type Interned = HashMap<&'static str, StrId, BuildHasherDefault<Fnv>>;

/// The allocations of a [`StrHeap`], kept between parses.
#[derive(Default, Debug)]
pub struct StrBuffers {
    text: Vec<u8>,
    computed: String,
    entries: Vec<Span>,
    interned: Interned,
}

/// [`StrHeap::push`], [`StrHeap::extend`], [`StrHeap::tail`] or
/// [`StrHeap::widen`] found no room for a string: the parse's strings would
/// pass the heap's `u32` bound (module docs, "Bound"). Nothing was added.
///
/// pg-parser is to turn it into PostgreSQL's error for a failed `palloc`,
/// SQLSTATE 53200 "out of memory".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StrHeapFull {
    /// The bytes that did not fit: the string's length, or for
    /// [`StrHeap::extend`], the length of what it appends. 0 from
    /// [`StrHeap::tail`] and [`StrHeap::widen`], which add no bytes: what
    /// did not fit is one more string.
    pub requested: usize,
}

impl fmt::Display for StrHeapFull {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "string heap is full: no room for a string of {} bytes",
            self.requested
        )
    }
}

impl std::error::Error for StrHeapFull {}

/// The string table of one [`crate::Ast`].
///
/// The lexer writes rewritten token text through [`StrHeap::buf_mut`] (its
/// `Sink::buf`), and the parser turns each token's span into a [`StrId`]
/// with [`StrHeap::span`] when it shifts the token, so no token text is
/// copied twice. Actions add constants with [`StrHeap::intern`] and
/// computed strings with [`StrHeap::push`] (module docs). `pg-ast`
/// deliberately does not depend on `pg-lexer`.
#[derive(Clone, Debug)]
pub struct StrHeap {
    text: Text,
    /// What [`StrHeap::push`] adds, at offsets from
    /// [`StrHeap::computed_base`] on (module docs, "Bound").
    computed: String,
    /// Length of the source copy at the start of `text`.
    source_len: u32,
    entries: Vec<Span>,
    interned: Interned,
    /// Bytes added by [`StrHeap::intern`], at most `INTERN_RESERVE`.
    interned_bytes: u32,
    /// Strings added by [`StrHeap::push`]; `computed` has their bytes.
    pushed_strings: u32,
    /// The bound on the text length and on the number of strings:
    /// `u32::MAX`, or less in unit tests.
    limit: u32,
}

impl StrHeap {
    /// The longest source a heap takes: the source copy, the lexer's share
    /// and the constants' share must fit in `u32` offsets together (module
    /// docs, "Bound"), so `(u32::MAX - 64 KiB) / 3`, about 1.33 GiB. It is
    /// above `pg_lexer::MAX_INPUT_LEN` (1 GiB - 3), the most `Parser::parse`
    /// accepts.
    pub const MAX_SOURCE_LEN: usize = ((u32::MAX - INTERN_RESERVE) / 3) as usize;

    /// A heap whose text starts with a copy of `source`.
    ///
    /// # Panics
    /// If `source` is longer than [`StrHeap::MAX_SOURCE_LEN`]. `Parser::parse`
    /// rejects input over 1 GiB before it builds a heap (decision D25).
    pub fn new(source: &str) -> Self {
        StrHeap::with_buffers(source, StrBuffers::default())
    }

    /// Like [`StrHeap::new`], reusing `buffers`' allocations.
    ///
    /// # Panics
    /// As [`StrHeap::new`].
    pub fn with_buffers(source: &str, buffers: StrBuffers) -> Self {
        let StrBuffers {
            mut text,
            mut computed,
            mut entries,
            mut interned,
        } = buffers;
        assert!(
            source.len() <= Self::MAX_SOURCE_LEN,
            "source longer than StrHeap::MAX_SOURCE_LEN"
        );
        let source_len = source.len() as u32;
        text.clear();
        text.extend_from_slice(source.as_bytes());
        computed.clear();
        entries.clear();
        interned.clear();
        StrHeap {
            text: Text {
                open: text,
                sealed: None,
            },
            computed,
            source_len,
            entries,
            interned,
            interned_bytes: 0,
            pushed_strings: 0,
            limit: u32::MAX,
        }
    }

    /// Empty the heap for parsing `source`, in place: the same as
    /// `*self = StrHeap::with_buffers(source, ..)` with this heap's own
    /// buffers, without moving the heap.
    ///
    /// # Panics
    /// As [`StrHeap::new`].
    pub fn reset(&mut self, source: &str) {
        assert!(
            source.len() <= Self::MAX_SOURCE_LEN,
            "source longer than StrHeap::MAX_SOURCE_LEN"
        );
        let text = self.buf_mut();
        text.clear();
        text.extend_from_slice(source.as_bytes());
        self.source_len = source.len() as u32;
        self.computed.clear();
        self.entries.clear();
        self.interned.clear();
        self.interned_bytes = 0;
        self.pushed_strings = 0;
        self.limit = u32::MAX;
    }

    /// Make room for `strings` more strings, as `Vec::reserve` does. (The
    /// text grows with what the lexer and the actions write.)
    pub fn reserve(&mut self, strings: usize) {
        crate::ast::reserve(&mut self.entries, strings);
    }

    /// Give the allocations back for reuse.
    pub fn into_buffers(self) -> StrBuffers {
        StrBuffers {
            text: self.text.into_bytes(),
            computed: self.computed,
            entries: self.entries,
            interned: self.interned,
        }
    }

    /// The source text the parse saw (after NUL truncation, decision D6).
    ///
    /// O(1) once sealed; before that it checks the bytes, so do not call it
    /// during the parse: [`StrHeap::source_bytes`] is for that.
    pub fn source(&self) -> &str {
        // The text starts with the source, which is UTF-8.
        self.text
            .get(0..self.source_len as usize)
            .unwrap_or_default()
    }

    /// The bytes of [`StrHeap::source`], in either state, without a UTF-8
    /// check: what an error or a notice reads during the parse. A statement
    /// can raise a notice per clause, and checking the source for each made
    /// the parse quadratic in its length (TODO.md item 24).
    pub fn source_bytes(&self) -> &[u8] {
        self.text
            .bytes()
            .get(..self.source_len as usize)
            .unwrap_or_default()
    }

    /// The buffer the lexer appends rewritten token text to. Its current
    /// length is where the next `StrSpan::Buffer` starts. Reopens a sealed
    /// heap without copying.
    ///
    /// Only the lexer writes here, and in total at most twice the source
    /// length (module docs, "Bound"); [`StrHeap::push`] keeps that much room
    /// free for it.
    pub fn buf_mut(&mut self) -> &mut Vec<u8> {
        if let Some(s) = self.text.sealed.take() {
            self.text.open = s.into_bytes();
        }
        &mut self.text.open
    }

    /// The string at `text[start..start + len]`: a lexer span, whether it
    /// points into the source copy or at bytes the lexer appended.
    ///
    /// The parser calls it at most once per token (module docs, "Bound"),
    /// and [`StrHeap::push`] keeps room for that many strings.
    ///
    /// # Panics
    /// If the heap already holds `u32::MAX` strings, which the bound rules
    /// out unless the lexer or the parser breaks that contract.
    pub fn span(&mut self, start: u32, len: u32) -> StrId {
        debug_assert!(
            (start as usize + len as usize) <= self.text.bytes().len(),
            "span past the end of the text"
        );
        debug_assert!(
            u64::from(start) + u64::from(len) <= u64::from(self.computed_base()),
            "the text passed the shares of the source, the lexer and the constants"
        );
        self.entries.push(Span { start, len });
        StrId::from_index(self.entries.len() - 1)
    }

    /// A string constant of the program (`makeString("pg_catalog")`,
    /// `SystemTypeName("int4")`, an operator name such as `"="`, a keyword's
    /// spelling): stored on first use, and the same [`StrId`] on every later
    /// call with the same text in this parse. Strings are never changed in
    /// place, so sharing the id is what C's sharing of the literal amounts
    /// to.
    ///
    /// It never fails: the heap keeps 64 KiB, and room for 64 Ki strings,
    /// for constants (module docs, "Bound"). Pass only the program's own
    /// literals and keyword spellings, never text derived from the input;
    /// use [`StrHeap::push`] for that.
    ///
    /// # Panics
    /// If one parse interns more than 64 KiB, or more than 64 Ki strings, of
    /// distinct constants. gram.y's actions cannot: all of its string
    /// literals and keywords together take 9,097 bytes (decision D33), and
    /// `cargo xtask gen-actions` counts what the parser can intern (4,074
    /// bytes at PostgreSQL 18's pin) and refuses to write actions that
    /// would pass the reserve.
    #[allow(
        clippy::panic,
        reason = "documented: gen-actions checks that the parser's constants fit the \
                  reserve (decision D88)"
    )]
    pub fn intern(&mut self, s: &'static str) -> StrId {
        if let Some(&id) = self.interned.get(s) {
            return id;
        }
        let bytes = u32::try_from(s.len())
            .ok()
            .and_then(|n| n.checked_add(self.interned_bytes));
        match bytes {
            Some(n) if n <= INTERN_RESERVE && self.interned.len() < INTERN_RESERVE as usize => {
                self.interned_bytes = n;
            }
            _ => panic!("interned constants exceed their 64 KiB reserve"),
        }
        let start = self.text.bytes().len();
        self.text.push_str(s);
        debug_assert!(self.text.bytes().len() <= self.computed_base() as usize);
        self.entries.push(Span {
            start: start as u32,
            len: s.len() as u32,
        });
        let id = StrId::from_index(self.entries.len() - 1);
        self.interned.insert(s, id);
        id
    }

    /// Append a string an action computed (`psprintf`, such as
    /// `var_name`'s `"%s.%s"` and `doNegateFloat`'s `"-%s"`) and return its
    /// id.
    ///
    /// It goes to the computed strings, which are never checked as UTF-8:
    /// [`StrHeap::get`] reads it as a slice in either state (module docs).
    ///
    /// Returns [`StrHeapFull`], adding nothing, if the string does not fit
    /// in what the bound leaves for computed strings (module docs, "Bound"):
    /// at least 1 GiB - 64 KiB in all for any input `Parser::parse` accepts.
    /// It never takes the room kept for the lexer, the parser's spans or
    /// [`StrHeap::intern`].
    ///
    /// `pstrdup` of a string the tree already holds needs no call: reuse its
    /// [`StrId`].
    pub fn push(&mut self, s: &str) -> Result<StrId, StrHeapFull> {
        let start = self.take_room(s.len())?;
        self.computed.push_str(s);
        Ok(self.add(Span {
            start,
            len: s.len() as u32,
        }))
    }

    /// `prefix` followed by `rest`, as [`StrHeap::push`] would make it,
    /// but on `prefix`'s own bytes: when `prefix` is the computed string
    /// that ends the computed strings, only `rest` is appended, and the new
    /// string's span starts where `prefix`'s does. Strings never change in
    /// place, so `prefix` still reads as itself. `None`, adding nothing,
    /// when `prefix` is anywhere else; the caller pushes a copy then.
    ///
    /// `var_name: var_name '.' ColId` formats the whole name again at each
    /// dot (`psprintf("%s.%s")`, gram.y L1809), so C copies a name of `k`
    /// parts about `k / 2` times over. Through this, each part is written
    /// once (decision D96).
    pub fn extend(&mut self, prefix: StrId, rest: &str) -> Option<Result<StrId, StrHeapFull>> {
        let span = *self.entries.get(prefix.index())?;
        let start = span.start.checked_sub(self.computed_base())?;
        if start as usize + span.len as usize != self.computed.len() {
            return None;
        }
        Some(self.take_room(rest.len()).map(|_| {
            self.computed.push_str(rest);
            self.add(Span {
                start: span.start,
                len: span.len + rest.len() as u32,
            })
        }))
    }

    /// The bytes of `id` after its first `skip`, as a string of its own, on
    /// the same bytes: C's `oldval + 1`, a pointer into the same string,
    /// with which `doNegateFloat` strips a `-` (gram.y L19185). `None`,
    /// adding nothing, when `id` is not a string of this heap, or `skip`
    /// passes its end or falls inside a character.
    pub fn tail(&mut self, id: StrId, skip: usize) -> Option<Result<StrId, StrHeapFull>> {
        let span = *self.entries.get(id.index())?;
        let rest = self.span_bytes(span)?.get(skip..)?;
        if rest.first().is_some_and(|&b| is_continuation(b)) {
            return None;
        }
        let skip = skip as u32;
        Some(self.take_room(0).map(|_| {
            self.add(Span {
                start: span.start + skip,
                len: span.len - skip,
            })
        }))
    }

    /// `before` followed by `id`, as a string on the same bytes, when the
    /// bytes just before `id`'s, in the buffer that holds them, are
    /// `before`. `doNegateFloat` puts a `-` before a float's text with
    /// `psprintf("-%s")` (gram.y L19187), and that `-` is often there:
    /// the source's own in `SELECT -1.5`, or the one that [`StrHeap::tail`]
    /// left out when a chain of negations stripped it. `None`, adding
    /// nothing, otherwise; the caller pushes a copy then.
    pub fn widen(&mut self, id: StrId, before: &str) -> Option<Result<StrId, StrHeapFull>> {
        let span = *self.entries.get(id.index())?;
        let (buffer, start) = match span.start.checked_sub(self.computed_base()) {
            Some(start) => (self.computed.as_bytes(), start),
            None => (self.text.bytes(), span.start),
        };
        let extra = u32::try_from(before.len()).ok()?;
        let at = start.checked_sub(extra)?;
        if buffer.get(at as usize..start as usize)? != before.as_bytes() {
            return None;
        }
        let len = span.len.checked_add(extra)?;
        Some(self.take_room(0).map(|_| {
            self.add(Span {
                start: span.start - extra,
                len,
            })
        }))
    }

    /// Counts one more string of `len` more computed bytes, if both fit in
    /// what the bound leaves for them (module docs, "Bound"), and returns
    /// the offset where those bytes start.
    fn take_room(&mut self, len: usize) -> Result<u32, StrHeapFull> {
        let full = StrHeapFull { requested: len };
        let bytes = u64::try_from(len).map_err(|_| full)?;
        let (n, reserve) = (u64::from(self.source_len), u64::from(INTERN_RESERVE));
        // The shares of the source copy (`n`), the lexer (`2n` bytes, `n`
        // spans) and the constants are kept whole, whatever they have used
        // so far; only the computed strings are counted besides. The bytes'
        // sum is where the new bytes end.
        let start = u64::from(self.computed_base()) + self.computed.len() as u64;
        let strings = n + reserve + u64::from(self.pushed_strings) + 1;
        if start + bytes > u64::from(self.limit) || strings > u64::from(self.limit) {
            return Err(full);
        }
        self.pushed_strings += 1;
        Ok(start as u32)
    }

    /// Make `span` a string.
    fn add(&mut self, span: Span) -> StrId {
        self.entries.push(span);
        StrId::from_index(self.entries.len() - 1)
    }

    /// Where the computed strings' offsets start: past the room of the
    /// source copy, the lexer and the constants, `3n + 64 KiB` (module
    /// docs, "Bound"). Below it, an offset is in the text; at or above it,
    /// at `offset - computed_base()` in the computed strings.
    pub fn computed_base(&self) -> u32 {
        // No overflow: `MAX_SOURCE_LEN` is chosen so that this fits.
        3 * self.source_len + INTERN_RESERVE
    }

    /// The bytes of `span`, in whichever buffer holds them.
    fn span_bytes(&self, span: Span) -> Option<&[u8]> {
        match span.start.checked_sub(self.computed_base()) {
            Some(start) => self.computed.as_bytes().get(Span { start, ..span }.range()),
            None => self.text.bytes().get(span.range()),
        }
    }

    /// The text of `id`.
    ///
    /// A slice once the heap is sealed, and for a computed string at any
    /// time. Before that (actions reading strings during the parse), it
    /// checks the bytes of any other string on every call; prefer
    /// [`StrHeap::bytes`] there. Spans always cover valid UTF-8 (the lexer
    /// checks decoded literals), so the empty-string fallback is unreachable
    /// unless the lexer has a bug, or `id` is from another heap; debug
    /// builds assert instead.
    pub fn get(&self, id: StrId) -> &str {
        let s = self.try_get(id);
        debug_assert!(
            s.is_some(),
            "string {id:?} is not in this heap, or not UTF-8"
        );
        s.unwrap_or_default()
    }

    /// The text of `id`, or `None` if this heap has no string `id` (an id
    /// from another heap) or its bytes are not UTF-8; [`StrHeap::get`]
    /// otherwise. The view reads strings through this, so that it never
    /// panics.
    pub(crate) fn try_get(&self, id: StrId) -> Option<&str> {
        let span = *self.entries.get(id.index())?;
        match span.start.checked_sub(self.computed_base()) {
            Some(start) => self.computed.get(Span { start, ..span }.range()),
            None => self.text.get(span.range()),
        }
    }

    /// The bytes of `id`, in either state, without a UTF-8 check. Empty
    /// for an id from another heap, after a debug assertion.
    pub fn bytes(&self, id: StrId) -> &[u8] {
        let b = self.try_bytes(id);
        debug_assert!(b.is_some(), "string {id:?} is not in this heap");
        b.unwrap_or_default()
    }

    /// The bytes of `id`, or `None` if this heap has no string `id`;
    /// [`StrHeap::bytes`] otherwise. The comparisons of [`crate::walk`]
    /// read strings through this.
    pub(crate) fn try_bytes(&self, id: StrId) -> Option<&[u8]> {
        self.span_bytes(*self.entries.get(id.index())?)
    }

    /// Check the text as UTF-8, once, after a successful parse: the source
    /// copy, what the lexer wrote and the constants, at most `3n + 64 KiB`
    /// bytes. The computed strings need no check. Reads are O(1)
    /// afterwards; [`StrHeap::intern`], [`StrHeap::push`] and
    /// [`StrHeap::span`] keep working. On error the heap stays open and
    /// unchanged.
    pub fn seal(&mut self) -> Result<(), Utf8Error> {
        if self.text.sealed.is_none() {
            match String::from_utf8(std::mem::take(&mut self.text.open)) {
                Ok(s) => self.text.sealed = Some(s),
                Err(e) => {
                    let err = e.utf8_error();
                    self.text.open = e.into_bytes();
                    return Err(err);
                }
            }
        }
        Ok(())
    }

    /// Number of strings made.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// No strings made yet.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Lower the bound, so tests can reach it without 4 GiB of text.
    #[cfg(test)]
    fn set_limit(&mut self, limit: u32) {
        self.limit = limit;
    }
}

/// A UTF-8 continuation byte, `10xxxxxx`, which never starts a character.
fn is_continuation(b: u8) -> bool {
    b & 0xc0 == 0x80
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_index_the_source_copy_and_appended_bytes_alike() {
        let mut h = StrHeap::new("SELECT Foo");
        let verbatim = h.span(0, 6);
        let start = h.buf_mut().len() as u32;
        h.buf_mut().extend_from_slice(b"foo");
        let rewritten = h.span(start, 3);
        let lit = h.intern("pg_catalog");
        let computed = h.push("a.b").unwrap();
        assert_eq!(h.get(verbatim), "SELECT");
        assert_eq!(h.get(rewritten), "foo");
        assert_eq!(h.bytes(lit), b"pg_catalog");
        assert_eq!(h.bytes(computed), b"a.b");
        assert_eq!(h.source(), "SELECT Foo");
        assert_eq!(h.source_bytes(), b"SELECT Foo");
        h.seal().unwrap();
        assert_eq!(h.get(rewritten), "foo");
        assert_eq!(h.get(lit), "pg_catalog");
        assert_eq!(h.get(computed), "a.b");
        assert_eq!(h.source(), "SELECT Foo");
        assert_eq!(h.source_bytes(), b"SELECT Foo");
        // Still usable after sealing (turso edits trees, finding A1).
        let more = h.push("ü").unwrap();
        assert_eq!(h.get(more), "ü");
        assert_eq!(h.intern("pg_catalog"), lit);
        let int4 = h.intern("int4");
        assert_eq!(h.get(int4), "int4");
        let start = h.buf_mut().len() as u32;
        h.buf_mut().extend_from_slice("é".as_bytes());
        let reopened = h.span(start, 2);
        assert_eq!(h.get(reopened), "é");
        assert_eq!(h.len(), 7);
    }

    #[test]
    fn constants_are_stored_once_per_parse() {
        let mut h = StrHeap::new("SELECT 1::int");
        let catalog = h.intern("pg_catalog");
        let int4 = h.intern("int4");
        let text_len = h.buf_mut().len();
        for _ in 0..1000 {
            assert_eq!(h.intern("pg_catalog"), catalog);
            assert_eq!(h.intern("int4"), int4);
        }
        assert_eq!(h.len(), 2);
        assert_eq!(h.buf_mut().len(), text_len);
        // By content, not by address.
        let owned = String::from("int4");
        let leaked: &'static str = Box::leak(owned.into_boxed_str());
        assert_eq!(h.intern(leaked), int4);
        // `pstrdup` of a constant is the constant; `push` copies.
        let copy = h.push("int4").unwrap();
        assert_ne!(copy, int4);
        assert_eq!(h.get(copy), h.get(int4));
        // A new parse starts a new table.
        let mut h = StrHeap::with_buffers("SELECT 2", h.into_buffers());
        assert!(h.is_empty());
        let int4_again = h.intern("int4");
        assert_eq!(h.get(int4_again), "int4");
        assert_eq!(h.len(), 1);
    }

    #[test]
    fn reset_starts_a_new_parse_in_place() {
        let mut h = StrHeap::new("SELECT Foo");
        h.intern("pg_catalog");
        h.push("a.b").unwrap();
        h.buf_mut().extend_from_slice(b"foo");
        h.seal().unwrap();
        h.set_limit(1 << 20);
        h.reset("SELECT 2");
        assert!(h.is_empty());
        assert_eq!(h.source(), "SELECT 2");
        assert_eq!(h.buf_mut(), b"SELECT 2");
        assert_eq!(
            (h.interned_bytes, h.computed.len(), h.pushed_strings),
            (0, 0, 0)
        );
        assert_eq!(h.limit, u32::MAX);
        // The same ids as in a new heap.
        let fresh = StrHeap::new("SELECT 2").intern("int4");
        assert_eq!(h.intern("int4"), fresh);
        assert_eq!(h.get(fresh), "int4");
    }

    /// What `push` may use: the limit, less the source copy, the lexer's
    /// `2n` and the constants' reserve.
    fn room(h: &StrHeap) -> u32 {
        h.limit - 3 * h.source_len - INTERN_RESERVE
    }

    #[test]
    fn push_fails_cleanly_when_full_and_keeps_the_reserves() {
        let mut h = StrHeap::new("SELECT 'x'");
        h.set_limit(3 * 10 + INTERN_RESERVE + 8);
        assert_eq!(room(&h), 8);
        let a = h.push("12345").unwrap();
        let before = (h.len(), h.buf_mut().len());
        let err = h.push("6789").unwrap_err();
        assert_eq!(err, StrHeapFull { requested: 4 });
        assert_eq!(
            err.to_string(),
            "string heap is full: no room for a string of 4 bytes"
        );
        assert_eq!((h.len(), h.buf_mut().len()), before);
        // Exactly full is fine.
        let b = h.push("678").unwrap();
        assert!(h.push("9").is_err());
        assert!(h.push("").is_ok());
        assert_eq!((h.get(a), h.get(b)), ("12345", "678"));
        // The lexer's share is untouched: it may still add `2n` bytes and
        // `n` spans.
        let start = h.buf_mut().len() as u32;
        h.buf_mut().extend_from_slice(&[b'x'; 20]);
        for i in 0..10 {
            h.span(start + i, 1);
        }
        // So is the constants' share, all 64 KiB of it.
        let c = h.intern("pg_catalog");
        assert_eq!(h.get(c), "pg_catalog");
        for i in 0..63 {
            h.intern(Box::leak(format!("{i:0>1024}").into_boxed_str()));
        }
        h.intern(Box::leak("k".repeat(1024 - 10).into_boxed_str()));
        // Every share is used up: the text reaches the computed strings'
        // offsets, and they reach the bound.
        assert_eq!(h.buf_mut().len(), h.computed_base() as usize);
        assert_eq!(
            h.computed_base() as usize + h.computed.len(),
            h.limit as usize
        );
        assert_eq!(h.len(), 3 + 10 + 65);
        assert!(h.push("").is_ok());
        assert!(h.push("z").is_err());
    }

    #[test]
    fn push_counts_strings_as_well_as_bytes() {
        let mut h = StrHeap::new("x");
        // Strings: the parser's one span per byte, the constants' reserve,
        // and three strings of our own.
        h.set_limit(1 + INTERN_RESERVE + 3);
        for _ in 0..3 {
            h.push("").unwrap();
        }
        assert_eq!(h.push(""), Err(StrHeapFull { requested: 0 }));
        assert_eq!(h.len(), 3);
    }

    #[test]
    #[should_panic(expected = "interned constants exceed their 64 KiB reserve")]
    fn interning_more_than_the_reserve_is_a_program_bug() {
        let mut h = StrHeap::new("");
        for i in 0..=64 {
            // Distinct 1 KiB constants, 65 KiB in all.
            h.intern(Box::leak(format!("{i:0>1024}").into_boxed_str()));
        }
    }

    #[test]
    fn computed_strings_are_read_without_the_text() {
        let mut h = StrHeap::new("SET a.b");
        let base = h.computed_base();
        assert_eq!(base, 3 * 7 + INTERN_RESERVE);
        let a = h.span(4, 1);
        let ab = h.push("a.é").unwrap();
        // Bytes the text cannot hold: a computed string still reads as a
        // slice, since it was never in the text.
        h.buf_mut().push(0xff);
        assert_eq!(h.get(ab), "a.é");
        assert_eq!(h.bytes(ab), "a.é".as_bytes());
        assert_eq!(h.get(a), "a");
        // Its span counts from the base, past every byte the text can hold.
        let abb = h.push("a.é.b").unwrap();
        assert_eq!(
            h.entries.get(abb.index()),
            Some(&Span {
                start: base + 4,
                len: 6
            })
        );
        assert!(h.seal().is_err());
        h.buf_mut().pop();
        h.seal().unwrap();
        assert_eq!((h.get(a), h.get(ab), h.get(abb)), ("a", "a.é", "a.é.b"));
        // An empty source: the base is the constants' share alone.
        let mut h = StrHeap::new("");
        let x = h.push("x").unwrap();
        let c = h.intern("pg_catalog");
        assert_eq!(h.computed_base(), INTERN_RESERVE);
        assert_eq!((h.get(x), h.get(c)), ("x", "pg_catalog"));
    }

    #[test]
    fn extend_shares_the_bytes_of_the_last_computed_string() {
        let mut h = StrHeap::new("SET a.b.c.d");
        let a = h.span(4, 1);
        // A string of the text is not shared.
        assert_eq!(h.extend(a, ".b"), None);
        let ab = h.push("a.b").unwrap();
        let abc = h.extend(ab, ".c").unwrap().unwrap();
        let abcd = h.extend(abc, ".d").unwrap().unwrap();
        assert_eq!(
            (h.get(ab), h.get(abc), h.get(abcd)),
            ("a.b", "a.b.c", "a.b.c.d")
        );
        assert_eq!(h.computed, "a.b.c.d");
        assert_eq!(h.pushed_strings, 3);
        // Only the string that ends the computed strings is shared: "a.b"
        // is followed by ".c" now, so extending it again needs a copy.
        assert_eq!(h.extend(ab, ".x"), None);
        let other = h.push("é").unwrap();
        assert_eq!(h.extend(abcd, ".e"), None);
        let other2 = h.extend(other, "é").unwrap().unwrap();
        assert_eq!((h.get(other), h.get(other2)), ("é", "éé"));
        h.seal().unwrap();
        assert_eq!(h.get(abcd), "a.b.c.d");
        // The bound: what it appends must fit, and the string counts.
        let mut h = StrHeap::new("x");
        h.set_limit(3 + INTERN_RESERVE + 4);
        let s = h.push("ab").unwrap();
        assert_eq!(h.extend(s, "cde"), Some(Err(StrHeapFull { requested: 3 })));
        let t = h.extend(s, "cd").unwrap().unwrap();
        assert_eq!(h.get(t), "abcd");
        // Exactly full: an empty rest still fits, one more byte does not.
        let u = h.extend(t, "").unwrap().unwrap();
        assert_eq!(h.get(u), "abcd");
        assert_eq!(h.extend(u, "e"), Some(Err(StrHeapFull { requested: 1 })));
    }

    #[test]
    fn tail_and_widen_share_the_bytes_around_a_string() {
        let mut h = StrHeap::new("SELECT - -1.5, é1");
        let one_five = h.span(10, 3);
        // The source's own '-' before "1.5", then without it again.
        let minus = h.widen(one_five, "-").unwrap().unwrap();
        assert_eq!(
            (h.get(minus), h.bytes(minus).as_ptr()),
            ("-1.5", h.bytes(one_five).as_ptr().wrapping_sub(1))
        );
        let plain = h.tail(minus, 1).unwrap().unwrap();
        assert_eq!(
            (h.get(plain), h.bytes(plain).as_ptr()),
            ("1.5", h.bytes(one_five).as_ptr())
        );
        // A space before: no '-' to share.
        assert_eq!(h.widen(minus, "-"), None);
        assert_eq!(h.widen(minus, " -"), None);
        let spaced = h.widen(minus, "- ").unwrap().unwrap();
        assert_eq!(h.get(spaced), "- -1.5");
        // Not inside a character, and not past either end.
        let e1 = h.span(15, 3);
        assert_eq!(h.get(e1), "é1");
        assert_eq!(h.tail(e1, 1), None);
        let (one, empty) = (h.tail(e1, 2).unwrap(), h.tail(e1, 3).unwrap());
        assert_eq!((h.get(one.unwrap()), h.get(empty.unwrap())), ("1", ""));
        assert_eq!(h.tail(e1, 4), None);
        let first = h.span(0, 6);
        assert_eq!(h.widen(first, "-"), None);
        // In the computed strings: a chain of negations shares one copy.
        let copy = h.push("-2.5").unwrap();
        let after = h.push("x").unwrap();
        let two_five = h.tail(copy, 1).unwrap().unwrap();
        let again = h.widen(two_five, "-").unwrap().unwrap();
        assert_eq!(
            (h.get(two_five), h.get(again), h.get(after)),
            ("2.5", "-2.5", "x")
        );
        assert_eq!(h.bytes(again).as_ptr(), h.bytes(copy).as_ptr());
        assert_eq!(h.computed, "-2.5x");
        // The first computed string has nothing before it in its buffer,
        // whatever the text ends with.
        assert_eq!(h.widen(copy, "1"), None);
        assert_eq!(h.tail(StrId::from_index(999), 0), None);
        h.seal().unwrap();
        assert_eq!(h.get(again), "-2.5");
        // Each counts a string against the bound: with no room for bytes,
        // "-1" leaves room for 2n = 4 strings.
        let mut h = StrHeap::new("-1");
        h.set_limit(h.computed_base());
        let mut one = h.span(1, 1);
        for _ in 0..2 {
            let minus = h.widen(one, "-").unwrap().unwrap();
            assert_eq!(h.get(minus), "-1");
            one = h.tail(minus, 1).unwrap().unwrap();
        }
        assert_eq!(h.widen(one, "-"), Some(Err(StrHeapFull { requested: 0 })));
        assert_eq!(h.tail(one, 0), Some(Err(StrHeapFull { requested: 0 })));
        assert_eq!((h.get(one), h.len(), h.computed.len()), ("1", 5, 0));
    }

    #[test]
    fn seal_rejects_invalid_bytes_and_keeps_them() {
        let mut h = StrHeap::new("x");
        h.buf_mut().push(0xff);
        assert!(h.seal().is_err());
        assert_eq!(h.buf_mut().as_slice(), b"x\xff");
    }

    #[test]
    fn buffers_are_reused() {
        let mut h = StrHeap::new("SELECT 1");
        for i in 0..100 {
            h.push("some text").unwrap();
            h.intern(["a", "b", "c"][i % 3]);
        }
        h.seal().unwrap();
        let b = h.into_buffers();
        let caps = (
            b.text.capacity(),
            b.computed.capacity(),
            b.entries.capacity(),
            b.interned.capacity(),
        );
        let mut h = StrHeap::with_buffers("SELECT 2", b);
        assert_eq!(h.source(), "SELECT 2");
        assert!(h.is_empty());
        for i in 0..100 {
            h.push("some text").unwrap();
            h.intern(["a", "b", "c"][i % 3]);
        }
        let b = h.into_buffers();
        assert_eq!(
            (
                b.text.capacity(),
                b.computed.capacity(),
                b.entries.capacity(),
                b.interned.capacity()
            ),
            caps
        );
    }
}
