//! `core_yylex`: the INITIAL start condition and the main dispatch.
//!
//! flex semantics to reproduce (scan.l L151-L158): "The longest pattern which
//! matches an input string is always chosen. For equal-length patterns, the
//! first occurring in the rules list is chosen." scan.l is written so flex
//! never backs up; a rule action may "put back" input with `yyless(n)`, which
//! in this port is "set `pos`". Between tokens the scanner is always in
//! INITIAL, so the only state carried across calls is the cursor.
//!
//! In INITIAL the first byte decides which rules can match, so the dispatch
//! is a `match` on it, and each arm resolves the longest match among the
//! rules that byte can start (the arms say which, and why ties go where they
//! do).

use crate::classes::{is_ident_start, is_op_char, is_self};
use crate::config::LexConfig;
use crate::diag::{PgError, PgResult, input_too_long, literal_too_long, scanner_yyerror};
use crate::site::Site;
use crate::strings::Quote;
use crate::token::{Sink, StrSpan, Token, TokenValue};
use crate::{MAX_INPUT_LEN, MAX_LITERAL_LEN, TokenSource};
use pg_grammar_tables::TokenCode;
use pg_grammar_tables::active::tok;

/// The core scanner (`core_yylex`). Construct one per statement string.
pub struct Lexer<'src> {
    /// Input, truncated at the first NUL byte (decision D6).
    pub(crate) src: &'src str,
    /// Current byte offset (flex's `yy_c_buf_p`).
    pub(crate) pos: usize,
    pub(crate) cfg: LexConfig,
}

impl<'src> Lexer<'src> {
    /// `scanner_init`: start scanning `src` with `cfg`.
    ///
    /// PostgreSQL copies the input with `strlen`, so it never sees bytes after
    /// the first NUL; `src` is truncated there. Nothing is allocated (C's
    /// `scanner_init` pallocs a copy and a 1 KB literal buffer). An input
    /// longer than [`MAX_INPUT_LEN`] after truncation makes the first
    /// [`Lexer::next_token`] fail with [`input_too_long`] (decision D25).
    pub fn new(src: &'src str, cfg: LexConfig) -> Self {
        let len = find_nul(src.as_bytes()).unwrap_or(src.len());
        Lexer {
            // A NUL is a whole character, so the cut is a char boundary.
            src: src.get(..len).unwrap_or(src),
            pos: 0,
            cfg,
        }
    }

    /// The NUL-truncated input.
    pub fn source(&self) -> &'src str {
        self.src
    }

    /// `core_yylex`: the next token, or the error PostgreSQL raises at this
    /// point. After an error the lexer must not be called again.
    ///
    /// The INITIAL rules (scan.l L443-L1105), by first byte:
    ///
    /// 1. `{whitespace}` (spaces and `--` comments) and `{xcstart}` (`/*`
    ///    comments) produce no token (`comments`).
    /// 2. String starts (`strings`): `[bB]'` (xb), `[xX]'` (xh), `[nN]'`
    ///    (`yyless(1)`, the `NCHAR` keyword token), `'` (xq, or xe when
    ///    `standard_conforming_strings` is off), `[eE]'` (xe), `[uU]&'` (xus).
    /// 3. `$`: `{dolqdelim}` / `{dolqfailed}` (`dollar`), `{param}` /
    ///    `{param_junk}` (`params`), else `{other}`.
    /// 4. `"` (xd) and `[uU]&"` (xui), `{xufailed}` (`idents`).
    /// 5. Fixed operators `::` `..` `:=` `=>` `<=` `>=` `<>` `!=`, `{self}`,
    ///    `{operator}` (`operators`).
    /// 6. Digits, or `.` followed by a digit: the number rules (`numbers`).
    /// 7. `{identifier}` (`idents`): keyword lookup first, then
    ///    `downcase_truncate_identifier`.
    /// 8. `{other}` (`.`): the byte itself is the token code; this is how
    ///    `\` reaches the grammar (`SELECT\A` lexes `'\'`).
    /// 9. `<<EOF>>`: `SET_YYLLOC()` then code 0 at the input length.
    ///
    /// Every token's `start` is where `SET_YYLLOC()` puts it in the *first*
    /// rule of a multi-rule token (a string's opening quote, not its body).
    pub fn next_token(&mut self, sink: &mut Sink<'_>) -> PgResult<Token> {
        if self.src.len() > MAX_INPUT_LEN {
            return Err(Box::new(input_too_long(self.src.len())));
        }
        self.skip_whitespace_and_comments()?;
        let start = self.pos;
        let Some(&b) = self.src.as_bytes().get(start) else {
            return Ok(self.token(0, start, start, TokenValue::None));
        };
        let next = self.byte(start + 1);
        match b {
            b'\'' => {
                let quote = if self.cfg.standard_strings() {
                    Quote::Standard
                } else {
                    Quote::Extended {
                        from_plain_quote: true,
                    }
                };
                self.lex_quoted(start, start + 1, quote, sink)
            }
            b'"' => self.lex_quoted_identifier(start, start + 1, false, sink),
            b'$' => self.lex_dollar(start),
            b'b' | b'B' if next == b'\'' => self.lex_quoted(start, start + 2, Quote::Bit, sink),
            b'x' | b'X' if next == b'\'' => self.lex_quoted(start, start + 2, Quote::Hex, sink),
            b'e' | b'E' if next == b'\'' => self.lex_quoted(
                start,
                start + 2,
                Quote::Extended {
                    from_plain_quote: false,
                },
                sink,
            ),
            b'n' | b'N' if next == b'\'' => Ok(self.lex_xnstart(start)),
            // `[uU]&` beats `{identifier}`, which cannot include `&`.
            b'u' | b'U' if next == b'&' => match self.byte(start + 2) {
                b'\'' => self.lex_unicode_string(start, sink),
                b'"' => self.lex_quoted_identifier(start, start + 3, true, sink),
                _ => self.lex_xufailed(start, sink),
            },
            b'0'..=b'9' => self.lex_number(start),
            b'.' => match next {
                b'0'..=b'9' => self.lex_number(start),
                // {dot_dot} beats {self}; nothing else matches `..`.
                b'.' => Ok(self.simple(tok::DOT_DOT, start, 2)),
                _ => Ok(self.simple(TokenCode::from(b), start, 1)),
            },
            // `:` is in {self} but not in {op_chars}.
            b':' => match next {
                b':' => Ok(self.simple(tok::TYPECAST, start, 2)),
                b'=' => Ok(self.simple(tok::COLON_EQUALS, start, 2)),
                _ => Ok(self.simple(TokenCode::from(b), start, 1)),
            },
            _ if is_op_char(b) => self.lex_operator(start),
            // The rest of {self}: , ( ) [ ] ;
            _ if is_self(b) => Ok(self.simple(TokenCode::from(b), start, 1)),
            _ if is_ident_start(b) => self.lex_identifier(start, sink),
            // {other}: any other byte (never a newline, which is a space).
            _ => Ok(self.simple(TokenCode::from(b), start, 1)),
        }
    }

    /// Byte at offset `i`, or 0 past the end (the input has no NUL after
    /// truncation, so 0 is an unambiguous end marker, like flex's).
    #[inline]
    pub(crate) fn byte(&self, i: usize) -> u8 {
        self.src.as_bytes().get(i).copied().unwrap_or(0)
    }

    /// The input as bytes.
    #[inline]
    pub(crate) fn bytes(&self) -> &'src [u8] {
        self.src.as_bytes()
    }

    /// A token spanning `start..end` (byte offsets; the input is at most
    /// [`MAX_INPUT_LEN`] bytes, so they fit in `u32`); also moves the
    /// cursor to `end`, as the final match (after any `yyless`) ends there.
    #[inline]
    pub(crate) fn token(
        &mut self,
        code: TokenCode,
        start: usize,
        end: usize,
        value: TokenValue,
    ) -> Token {
        self.pos = end;
        Token {
            code,
            start: start as u32,
            end: end as u32,
            value,
        }
    }

    /// A valueless token of `len` bytes.
    #[inline]
    pub(crate) fn simple(&mut self, code: TokenCode, start: usize, len: usize) -> Token {
        self.token(code, start, start + len, TokenValue::None)
    }

    /// `yyerror(message)` (`scanner_yyerror`, scan.l L1222-L1243) at
    /// `site`, with `yylloc` at `location` and flex's current match ending
    /// at `match_end`.
    pub(crate) fn yyerror(
        &self,
        site: Site,
        message: &str,
        location: usize,
        match_end: usize,
    ) -> Box<PgError> {
        Box::new(scanner_yyerror(
            site,
            self.src.as_bytes(),
            message,
            location as u32,
            match_end as u32,
        ))
    }

    /// `{xnstart}` (scan.l L520-L544): `[nN]'` puts back the quote
    /// (`yyless(1)`) and returns the NCHAR keyword for the `n`; the string
    /// follows as its own token.
    fn lex_xnstart(&mut self, start: usize) -> Token {
        // "If NCHAR isn't a keyword, just return "n"": it always is.
        match crate::keywords::lookup_entry(b"nchar") {
            Some((id, keyword)) => {
                self.token(keyword.token, start, start + 1, TokenValue::Keyword(id))
            }
            None => self.token(
                tok::IDENT,
                start,
                start + 1,
                TokenValue::Str(StrSpan::Source {
                    start: start as u32,
                    len: 1,
                }),
            ),
        }
    }
}

impl TokenSource for Lexer<'_> {
    fn next_token(&mut self, sink: &mut Sink<'_>) -> PgResult<Token> {
        Lexer::next_token(self, sink)
    }
    fn source(&self) -> &str {
        self.src
    }
}

/// The position of the first NUL in `bytes`: `strlen`, which C's
/// `scanner_init` runs over the whole input before it lexes a token.
///
/// It tests 64 bytes at a time, with no early exit inside the 64, which the
/// compiler turns into vector compares. An input rejected at its first
/// token costs this search and the arena's copy of the source, as C's
/// costs `strlen` and `memcpy`. A loop over the bytes made such an input
/// take 11 times as long as `raw_parser` at 100 KB, and `str::find`, a
/// word at a time, twice as long (TODO.md item 24).
fn find_nul(bytes: &[u8]) -> Option<usize> {
    const CHUNK: usize = 64;
    let mut start = 0;
    for chunk in bytes.chunks_exact(CHUNK) {
        if chunk.iter().fold(false, |nul, &b| nul | (b == 0)) {
            break;
        }
        start += CHUNK;
    }
    // The chunk with the NUL, or the bytes after the last whole chunk.
    let rest = bytes.get(start..)?;
    rest.iter().position(|&b| b == 0).map(|i| start + i)
}

/// A literal's value as `addlit`/`addlitchar` build it (scan.l L1310-L1343):
/// a span of the source while the value is a verbatim copy of it, else
/// bytes appended to `sink.buf`. Values that PostgreSQL would copy
/// unchanged cost no allocation. Like `literalbuf`, it holds at most
/// [`MAX_LITERAL_LEN`] bytes: adding past that fails with
/// [`literal_too_long`], wherever the literal is.
pub(crate) struct Literal {
    /// Start of the value: in the source while `in_buf` is false, else in
    /// the side buffer.
    start: usize,
    len: usize,
    in_buf: bool,
}

impl Literal {
    /// `startlit()`; the value would start at source offset `at`.
    pub(crate) fn new(at: usize) -> Self {
        Literal {
            start: at,
            len: 0,
            in_buf: false,
        }
    }

    /// `addlit` of `src[from..to]`.
    #[inline]
    pub(crate) fn add_src(
        &mut self,
        src: &[u8],
        from: usize,
        to: usize,
        buf: &mut Vec<u8>,
    ) -> PgResult<()> {
        self.grow(to - from)?;
        if !self.in_buf {
            if self.len == 0 {
                self.start = from;
            }
            if self.start + self.len == from {
                self.len += to - from;
                return Ok(());
            }
            self.spill(src, buf);
        }
        debug_assert!(
            from <= to && to <= src.len(),
            "a literal's bytes lie in the source"
        );
        buf.extend_from_slice(src.get(from..to).unwrap_or_default());
        self.len += to - from;
        Ok(())
    }

    /// `addlitchar(b)`.
    #[inline]
    pub(crate) fn add_byte(&mut self, src: &[u8], b: u8, buf: &mut Vec<u8>) -> PgResult<()> {
        self.grow(1)?;
        self.spill(src, buf);
        buf.push(b);
        self.len += 1;
        Ok(())
    }

    /// Append the UTF-8 encoding of `c` (`addunicode`'s `addlit` of
    /// `pg_mblen` bytes).
    pub(crate) fn add_utf8(&mut self, src: &[u8], c: u32, buf: &mut Vec<u8>) -> PgResult<()> {
        // As many bytes as `push_utf8` writes, for any `c`.
        let n = match c {
            0..=0x7F => 1,
            0x80..=0x7FF => 2,
            0x800..=0xFFFF => 3,
            _ => 4,
        };
        self.grow(n)?;
        self.spill(src, buf);
        crate::encoding::push_utf8(c, buf);
        self.len += n;
        Ok(())
    }

    /// Room for `n` more bytes of value. `addlit` and `addlitchar` grow
    /// `literalbuf` to a power of two larger than the value (scan.l
    /// L1310-L1338), and a value of 2^29 bytes would need 2^30, which
    /// `repalloc` refuses: [`crate::diag::literal_too_long`].
    #[inline]
    fn grow(&self, n: usize) -> PgResult<()> {
        if n > MAX_LITERAL_LEN - self.len {
            return Err(Box::new(literal_too_long()));
        }
        Ok(())
    }

    /// Move the value into the side buffer, if it is not there yet.
    fn spill(&mut self, src: &[u8], buf: &mut Vec<u8>) {
        if !self.in_buf {
            let at = buf.len();
            debug_assert!(
                self.start + self.len <= src.len(),
                "a literal's bytes lie in the source"
            );
            buf.extend_from_slice(
                src.get(self.start..self.start + self.len)
                    .unwrap_or_default(),
            );
            self.start = at;
            self.in_buf = true;
        }
    }

    /// `literallen`.
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Keep only the first `len` bytes (`truncate_identifier`).
    pub(crate) fn truncate(&mut self, len: usize) {
        self.len = self.len.min(len);
    }

    /// The value's bytes.
    pub(crate) fn bytes<'a>(&self, src: &'a [u8], buf: &'a [u8]) -> &'a [u8] {
        let base = if self.in_buf { buf } else { src };
        debug_assert!(
            self.start + self.len <= base.len(),
            "a literal's bytes lie in its buffer"
        );
        base.get(self.start..self.start + self.len)
            .unwrap_or_default()
    }

    /// The value as a token value.
    pub(crate) fn span(&self) -> StrSpan {
        let (start, len) = (self.start as u32, self.len as u32);
        if self.in_buf {
            StrSpan::Buffer { start, len }
        } else {
            StrSpan::Source { start, len }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::errcodes::ERRCODE_INTERNAL_ERROR;
    use crate::site::mcxt_c;

    /// A value of `MAX_LITERAL_LEN` bytes fits, and adding one more byte
    /// fails, whichever way it is added. A span grows without reading the
    /// source, so the test needs no 512 MiB input; the oracle's own
    /// thresholds are in [`literal_too_long`]'s docs.
    #[test]
    fn a_literal_holds_at_most_max_literal_len_bytes() {
        let mut buf = Vec::new();
        let mut lit = Literal::new(0);
        lit.add_src(&[], 0, MAX_LITERAL_LEN - 3, &mut buf).unwrap();
        // U+1F600 takes 4 bytes, one more than is left.
        let err = lit.add_utf8(&[], 0x1F600, &mut buf).unwrap_err();
        assert_eq!(*err, literal_too_long());
        lit.add_src(&[], MAX_LITERAL_LEN - 3, MAX_LITERAL_LEN, &mut buf)
            .unwrap();
        assert_eq!(lit.len(), MAX_LITERAL_LEN);
        let errors = [
            lit.add_src(&[], MAX_LITERAL_LEN, MAX_LITERAL_LEN + 1, &mut buf),
            lit.add_byte(&[], b'x', &mut buf),
            lit.add_utf8(&[], u32::from('x'), &mut buf),
        ];
        for err in errors {
            let err = err.unwrap_err();
            assert_eq!(err.sqlstate, ERRCODE_INTERNAL_ERROR);
            assert_eq!(err.message, "invalid memory alloc request size 1073741824");
            assert_eq!(err.position, None);
            assert_eq!(err.site, mcxt_c::L1180);
        }
        assert_eq!(lit.len(), MAX_LITERAL_LEN);
        assert!(buf.is_empty());
    }

    /// The first NUL is found at every offset of a chunk of 64 and of the
    /// bytes after the last whole chunk, with a later NUL as well or not.
    #[test]
    fn find_nul_finds_the_first_nul_wherever_it_is() {
        for len in [0, 1, 63, 64, 65, 127, 128, 129, 200] {
            let mut bytes = vec![b'x'; len];
            assert_eq!(find_nul(&bytes), None, "len {len}");
            for at in 0..len {
                bytes[at] = 0;
                assert_eq!(find_nul(&bytes), Some(at), "len {len}, at {at}");
                if let Some(later) = bytes.get_mut(at + 64) {
                    *later = 0;
                    assert_eq!(find_nul(&bytes), Some(at), "len {len}, at {at}");
                    bytes[at + 64] = b'x';
                }
                bytes[at] = b'x';
            }
        }
        // Two NULs in one chunk, and a chunk of NULs alone.
        let mut bytes = vec![b'x'; 130];
        bytes[3] = 0;
        bytes[5] = 0;
        assert_eq!(find_nul(&bytes), Some(3));
        let mut bytes = vec![0; 64];
        bytes.push(b'x');
        assert_eq!(find_nul(&bytes), Some(0));
        let lexer = Lexer::new("SELECT 1\0; SELECT 2", LexConfig::default());
        assert_eq!(lexer.source(), "SELECT 1");
        assert_eq!(TokenSource::source(&lexer), "SELECT 1");
    }

    /// The longest input lexes, and one byte more fails before its first
    /// token, as `scanner_init`'s `palloc(slen + 2)` does (decision D25).
    #[test]
    #[ignore = "by hand: an input of 1 GiB, about 1 GiB; \
                cargo test --release -p pg-lexer --lib -- --ignored the_longest_input"]
    fn the_longest_input_lexes_and_one_byte_more_fails() {
        let text = " ".repeat(MAX_INPUT_LEN + 1);
        let (mut buf, mut notices) = (Vec::new(), Vec::new());
        let mut sink = Sink {
            buf: &mut buf,
            notices: &mut notices,
        };
        let longest = text.get(..MAX_INPUT_LEN).unwrap();
        let eof = Lexer::new(longest, LexConfig::default())
            .next_token(&mut sink)
            .unwrap();
        assert_eq!((eof.code, eof.start as usize), (0, MAX_INPUT_LEN));
        let err = Lexer::new(&text, LexConfig::default())
            .next_token(&mut sink)
            .unwrap_err();
        assert_eq!(*err, input_too_long(MAX_INPUT_LEN + 1));
    }

    /// A dollar-quoted body of `MAX_LITERAL_LEN` bytes lexes, or without its
    /// closing delimiter is unterminated; one byte more fails as the growth
    /// of `literalbuf` does, closed or not (decision D25).
    #[test]
    #[ignore = "by hand: an input of 512 MiB, about 2 GiB; \
                cargo test --release -p pg-lexer --lib -- --ignored dollar_quoted_body"]
    fn a_dollar_quoted_body_holds_at_most_max_literal_len_bytes() {
        let body = "a".repeat(MAX_LITERAL_LEN + 1);
        for len in [MAX_LITERAL_LEN, MAX_LITERAL_LEN + 1] {
            for closed in [true, false] {
                let text = format!("$${}{}", &body[..len], if closed { "$$" } else { "" });
                let (mut buf, mut notices) = (Vec::new(), Vec::new());
                let mut sink = Sink {
                    buf: &mut buf,
                    notices: &mut notices,
                };
                let got = Lexer::new(&text, LexConfig::default()).next_token(&mut sink);
                match (len == MAX_LITERAL_LEN, closed) {
                    (true, true) => {
                        let token = got.unwrap();
                        assert_eq!(token.code, tok::SCONST);
                        assert_eq!(token.end as usize, text.len());
                    }
                    (true, false) => {
                        let err = got.unwrap_err();
                        assert!(err.message.starts_with("unterminated dollar-quoted string"));
                    }
                    (false, _) => assert_eq!(*got.unwrap_err(), literal_too_long()),
                }
            }
        }
    }
}
