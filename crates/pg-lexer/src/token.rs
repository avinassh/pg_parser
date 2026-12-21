//! Tokens as the grammar sees them.

use crate::diag::Notice;
use crate::keywords::{self, Keyword, KeywordCategory, KeywordId};
use pg_grammar_tables::TokenCode;

/// One token: PostgreSQL's `(token code, core_YYSTYPE, yylloc)` triple plus
/// the hidden end position (crate docs, "Spans").
///
/// The layout was measured in M5 (`pg-difftest bench`, decision D59): the
/// prototype's 24-byte token, copied through `Result<Tok, Box<_>>` and an
/// `Option<Tok>` lookahead, made its filter cost about 40% on top of core
/// lexing. This one is as big, and so is a `PgResult<Token>`, but with the
/// fast path of [`crate::Filter::next_token`] inlined the filter costs
/// about 14% on top of the lexer (C's 5-7%), and over the regression
/// corpus the lexer takes 0.62-0.68 of `core_yylex`'s time and the filter
/// 0.66-0.71 of `base_yylex`'s. Packing the value into 8 bytes would let a
/// token come back in two registers; nothing measured asks for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    /// External token code (`gram.h`): 0 = end of input, 1..=255 = the byte
    /// itself for `{self}`/`{other}` tokens, else e.g. `tok::IDENT`.
    pub code: TokenCode,
    /// Byte offset of the token start (`yylloc`).
    pub start: u32,
    /// Byte offset one past the end of the "at or near" text (crate docs).
    pub end: u32,
    /// Semantic value (`core_YYSTYPE`).
    pub value: TokenValue,
}

impl Token {
    /// The keyword the token is, as kwlist.h lists it: `Some` exactly for a
    /// [`TokenValue::Keyword`] value, which for the filter's `_LA` tokens
    /// (`NOT_LA`) is the keyword they were rewritten from. A keyword id
    /// that is not in the table, which only a token built by hand can
    /// have, gives `None`.
    pub fn keyword(&self) -> Option<&'static Keyword> {
        match self.value {
            TokenValue::Keyword(id) => keywords::all().get(usize::from(id)),
            _ => None,
        }
    }

    /// The keyword's category (kwlist.h's third column), `None` for a token
    /// that is not a keyword. This is libpg_query's `keyword_kind` for the
    /// tokens of [`crate::scan()`]: its `NO_KEYWORD` is `None`, and its
    /// `UNRESERVED_KEYWORD` .. `RESERVED_KEYWORD` are the four categories.
    pub fn keyword_category(&self) -> Option<KeywordCategory> {
        self.keyword().map(|k| k.category)
    }
}

/// `core_YYSTYPE`: what the scanner attaches to a token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenValue {
    /// Tokens without a value (operators such as `TYPECAST`, single-byte tokens, EOF).
    None,
    /// `ICONST` value, or `PARAM` number.
    Int(i32),
    /// `IDENT`, `UIDENT`, `SCONST`, `USCONST`, `FCONST`, `BCONST`, `XCONST`, `Op`.
    /// For `FCONST` this is the original text (underscores kept); for `BCONST`
    /// and `XCONST` it starts with `b`/`x` as in PostgreSQL.
    Str(StrSpan),
    /// Keyword tokens, including filter rewrites such as `NOT_LA`: the
    /// keyword's canonical lower-case spelling, via [`crate::keywords::keyword`].
    Keyword(KeywordId),
}

/// Where a string value's bytes live.
///
/// Values are spans, never owned strings: verbatim text stays in the source,
/// and only text PostgreSQL would rewrite (downcased identifiers, decoded
/// escapes, joined continuation strings) is written to the caller's side
/// buffer. This is one of the reasons the prototype beat C's `pstrdup`-based
/// scanner (`docs/research/prototype_select_benchmark.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrSpan {
    /// `source[start..start + len]`.
    Source { start: u32, len: u32 },
    /// `sink.buf[start..start + len]`.
    Buffer { start: u32, len: u32 },
}

impl StrSpan {
    /// The bytes this span refers to.
    ///
    /// Always valid UTF-8 for a successfully lexed token (crate docs,
    /// "Encoding"), but returned as bytes so callers decide whether to check.
    /// A span that does not fit its source or buffer (one from another
    /// lexer run) gives the empty slice rather than a panic.
    pub fn bytes<'a>(&self, source: &'a str, buf: &'a [u8]) -> &'a [u8] {
        let (base, start, len) = match *self {
            StrSpan::Source { start, len } => (source.as_bytes(), start, len),
            StrSpan::Buffer { start, len } => (buf, start, len),
        };
        let start = start as usize;
        base.get(start..start.saturating_add(len as usize))
            .unwrap_or(&[])
    }
}

/// Output channels of the lexer, passed into every `next_token` call.
///
/// The parser builds a new `Sink` for each call from buffers it owns
/// (`Reducer::sink` in pg-parser, decision D18), because its actions write to
/// the same buffers between calls. Anything the lexer keeps across calls,
/// such as the filter's lookahead token, refers to the buffer by offset
/// ([`StrSpan::Buffer`]), which stays valid because the buffer only grows
/// during a parse.
pub struct Sink<'a> {
    /// Side buffer for rewritten string values; [`StrSpan::Buffer`] offsets
    /// index it. The parser passes the byte buffer of its AST string heap, so
    /// token values never need a copy. That buffer does not start empty: it
    /// begins with a copy of the source (decision D19). Only append to it,
    /// and give offsets from its start, not from where this call began.
    pub buf: &'a mut Vec<u8>,
    /// NOTICE and WARNING messages in **lex order**: a notice raised while the
    /// filter peeks at token k+1 is pushed before token k reaches the grammar,
    /// as in PostgreSQL.
    pub notices: &'a mut Vec<Notice>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_slice_their_storage() {
        let source = "select 'abc'";
        let buf = b"xyzw";
        assert_eq!(
            StrSpan::Source { start: 8, len: 3 }.bytes(source, buf),
            b"abc"
        );
        assert_eq!(
            StrSpan::Buffer { start: 1, len: 2 }.bytes(source, buf),
            b"yz"
        );
        assert_eq!(StrSpan::Buffer { start: 4, len: 0 }.bytes(source, buf), b"");
        // Out of range: empty, not a panic.
        assert_eq!(StrSpan::Buffer { start: 3, len: 2 }.bytes(source, buf), b"");
        assert_eq!(
            StrSpan::Source {
                start: u32::MAX,
                len: u32::MAX
            }
            .bytes(source, buf),
            b""
        );
    }
}
