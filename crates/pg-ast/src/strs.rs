//! Strings of one parse.
//!
//! The heap owns one text buffer: a copy of the source, followed by every
//! string PostgreSQL rewrites (downcased identifiers, decoded escapes, joined
//! continuation strings) or an action computes (`psprintf`, `pstrdup`,
//! literals such as `"pg_catalog"`). A [`StrId`] names a span of that buffer
//! (decision D19). C copies the input too (`scan.l`, `scanner_init`), so the
//! tree does not borrow the caller's string.
//!
//! While the parse runs, the buffer is bytes: the lexer appends to it through
//! its `Sink::buf`, and a lexer `StrSpan` offset (source or buffer) is a
//! position in it, because the source copy starts at offset 0. After a
//! successful parse, [`StrHeap::seal`] checks the whole buffer as UTF-8 once
//! and turns it into a `String`, so [`StrHeap::get`] is a plain slice from
//! then on. Without `unsafe`, a byte buffer could only be read as `&str` by
//! checking it on every read.

use std::str::Utf8Error;

use crate::ids::StrId;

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

#[derive(Debug)]
enum Text {
    /// While parsing: bytes the lexer and the actions append to.
    Open(Vec<u8>),
    /// After [`StrHeap::seal`]: checked UTF-8.
    Sealed(String),
}

impl Default for Text {
    fn default() -> Self {
        Text::Open(Vec::new())
    }
}

impl Text {
    fn bytes(&self) -> &[u8] {
        match self {
            Text::Open(v) => v,
            Text::Sealed(s) => s.as_bytes(),
        }
    }

    fn into_bytes(self) -> Vec<u8> {
        match self {
            Text::Open(v) => v,
            Text::Sealed(s) => s.into_bytes(),
        }
    }
}

/// The allocations of a [`StrHeap`], kept between parses.
#[derive(Default, Debug)]
pub struct StrBuffers {
    text: Vec<u8>,
    entries: Vec<Span>,
}

/// The string table of one [`crate::Ast`].
///
/// The lexer writes rewritten token text through [`StrHeap::buf_mut`] (its
/// `Sink::buf`), and the parser turns each token's span into a [`StrId`]
/// with [`StrHeap::span`] when it shifts the token, so no token text is
/// copied twice. `pg-ast` deliberately does not depend on `pg-lexer`.
#[derive(Debug)]
pub struct StrHeap {
    text: Text,
    /// Length of the source copy at the start of `text`.
    source_len: u32,
    entries: Vec<Span>,
}

/// Offsets are `u32` (decision D19). Inputs are at most 1 GiB (decision
/// D25), and lexer rewrites never make a token's text longer, so the source
/// copy plus token strings stay below 2 GiB.
///
/// TODO(M3): strings that actions add (`SystemTypeName`'s "pg_catalog" and
/// "int4" for a five-byte `::int`) can outgrow the input. Keep such
/// constants out of the heap, or make overflow an error rather than a panic
/// (AGENT.md rule 6), before actions write here.
fn to_u32(n: usize) -> u32 {
    u32::try_from(n).expect("string heap exceeds u32 offsets")
}

impl StrHeap {
    /// A heap whose text starts with a copy of `source`.
    pub fn new(source: &str) -> Self {
        StrHeap::with_buffers(source, StrBuffers::default())
    }

    /// Like [`StrHeap::new`], reusing `buffers`' allocations.
    pub fn with_buffers(source: &str, buffers: StrBuffers) -> Self {
        let StrBuffers {
            mut text,
            mut entries,
        } = buffers;
        text.clear();
        text.extend_from_slice(source.as_bytes());
        entries.clear();
        StrHeap {
            text: Text::Open(text),
            source_len: to_u32(source.len()),
            entries,
        }
    }

    /// Give the allocations back for reuse.
    pub fn into_buffers(self) -> StrBuffers {
        StrBuffers {
            text: self.text.into_bytes(),
            entries: self.entries,
        }
    }

    /// The source text the parse saw (after NUL truncation, decision D6).
    ///
    /// O(1) once sealed; before that it checks the bytes, so do not call it
    /// per token.
    pub fn source(&self) -> &str {
        let n = self.source_len as usize;
        match &self.text {
            Text::Sealed(s) => &s[..n],
            Text::Open(v) => std::str::from_utf8(&v[..n]).unwrap_or_default(),
        }
    }

    /// The buffer the lexer appends rewritten token text to. Its current
    /// length is where the next `StrSpan::Buffer` starts. Reopens a sealed
    /// heap without copying.
    pub fn buf_mut(&mut self) -> &mut Vec<u8> {
        if let Text::Sealed(_) = self.text {
            self.text = Text::Open(std::mem::take(&mut self.text).into_bytes());
        }
        let Text::Open(v) = &mut self.text else {
            unreachable!("reopened above")
        };
        v
    }

    /// The string at `text[start..start + len]`: a lexer span, whether it
    /// points into the source copy or at bytes the lexer appended.
    pub fn span(&mut self, start: u32, len: u32) -> StrId {
        debug_assert!(
            (start as usize + len as usize) <= self.text.bytes().len(),
            "span past the end of the text"
        );
        self.entries.push(Span { start, len });
        StrId::from_index(self.entries.len() - 1)
    }

    /// Append `s` and return its id (`pstrdup`, `psprintf`, and literals such
    /// as `makeString("pg_catalog")`).
    pub fn push(&mut self, s: &str) -> StrId {
        let start = to_u32(self.text.bytes().len());
        match &mut self.text {
            Text::Open(v) => v.extend_from_slice(s.as_bytes()),
            Text::Sealed(t) => t.push_str(s),
        }
        self.span(start, to_u32(s.len()))
    }

    /// The text of `id`.
    ///
    /// A slice once the heap is sealed. Before that (actions reading strings
    /// during the parse), it checks the string's bytes on every call; prefer
    /// [`StrHeap::bytes`] there. Spans always cover valid UTF-8 (the lexer
    /// checks decoded literals), so the empty-string fallback is unreachable
    /// unless the lexer has a bug; debug builds assert instead.
    pub fn get(&self, id: StrId) -> &str {
        let range = self.entries[id.index()].range();
        let s = match &self.text {
            Text::Sealed(s) => s.get(range),
            Text::Open(v) => std::str::from_utf8(&v[range]).ok(),
        };
        debug_assert!(s.is_some(), "string {id:?} is not valid UTF-8");
        s.unwrap_or_default()
    }

    /// The bytes of `id`, in either state, without a UTF-8 check.
    pub fn bytes(&self, id: StrId) -> &[u8] {
        &self.text.bytes()[self.entries[id.index()].range()]
    }

    /// Check the whole text as UTF-8, once, after a successful parse. Reads
    /// are O(1) afterwards; [`StrHeap::push`] and [`StrHeap::span`] keep
    /// working. On error the heap stays open and unchanged.
    pub fn seal(&mut self) -> Result<(), Utf8Error> {
        if let Text::Open(v) = &mut self.text {
            match String::from_utf8(std::mem::take(v)) {
                Ok(s) => self.text = Text::Sealed(s),
                Err(e) => {
                    let err = e.utf8_error();
                    *v = e.into_bytes();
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
        let lit = h.push("pg_catalog");
        assert_eq!(h.get(verbatim), "SELECT");
        assert_eq!(h.get(rewritten), "foo");
        assert_eq!(h.bytes(lit), b"pg_catalog");
        assert_eq!(h.source(), "SELECT Foo");
        h.seal().unwrap();
        assert_eq!(h.get(rewritten), "foo");
        assert_eq!(h.get(lit), "pg_catalog");
        assert_eq!(h.source(), "SELECT Foo");
        // Still usable after sealing (turso edits trees, finding A1).
        let more = h.push("ü");
        assert_eq!(h.get(more), "ü");
        let start = h.buf_mut().len() as u32;
        h.buf_mut().extend_from_slice("é".as_bytes());
        let reopened = h.span(start, 2);
        assert_eq!(h.get(reopened), "é");
        assert_eq!(h.len(), 5);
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
        for _ in 0..100 {
            h.push("some text");
        }
        h.seal().unwrap();
        let b = h.into_buffers();
        let caps = (b.text.capacity(), b.entries.capacity());
        let mut h = StrHeap::with_buffers("SELECT 2", b);
        assert_eq!(h.source(), "SELECT 2");
        assert!(h.is_empty());
        for _ in 0..100 {
            h.push("some text");
        }
        let b = h.into_buffers();
        assert_eq!((b.text.capacity(), b.entries.capacity()), caps);
    }
}
