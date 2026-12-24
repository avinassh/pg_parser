//! A whole input's tokens, for code that reads tokens rather than a tree:
//! [`scan`], which does what libpg_query's `pg_query_scan` does (milestone
//! M6, decision D61).

use crate::config::LexConfig;
use crate::diag::{Notice, PgError, PgResult};
use crate::lexer::Lexer;
use crate::token::{Sink, Token, TokenValue};

/// A whole input's tokens, as [`scan`] gives them.
///
/// The tokens are spans ([`Token`] is `Copy`): text stays in the source,
/// and only values the scanner rewrites (downcased identifiers, strings
/// with escapes or doubled quotes) live in a side buffer, so a scan
/// allocates one vector of tokens, that buffer when something is
/// rewritten, and nothing per token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scan<'src> {
    /// The input up to its first NUL (decision D6).
    source: &'src str,
    tokens: Vec<Token>,
    /// What [`crate::StrSpan::Buffer`] values index.
    buf: Vec<u8>,
    notices: Vec<Notice>,
}

/// Why [`scan`] stopped: the scanner's first error, and the notices
/// raised before it.
///
/// The tokens before the error are dropped, as libpg_query drops them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanFailure {
    pub error: PgError,
    /// NOTICEs and WARNINGs, in the order the scanner raised them.
    pub notices: Vec<Notice>,
}

/// Every token of `src` from PostgreSQL's core scanner (`core_yylex`),
/// with the settings `cfg`, to the end of the input, without the
/// end-of-input token: what libpg_query's `scan_tokens` lists.
///
/// turso reads tokens in ten places, through pg_query.rs's `scan` and
/// `scan_tokens` (`docs/research/turso_pg_query_use.md`): the digits of
/// each `$n`, where a string constant ends, the name after `CREATE TYPE`,
/// whether a word is a keyword that needs quotes, and so on. Both run
/// libpg_query's `scan_tokens` (`src/pg_query_scan.c` L31-L84 at
/// libpg_query 18.1.0, the version pg_query.rs 18.1.0 bundles), a loop
/// over the core scanner to the end of the input that lists every token
/// with its span and its keyword category. This is the same loop over
/// [`Lexer`].
///
/// ```
/// use pg_grammar_tables::active::tok;
/// use pg_lexer::{KeywordCategory, LexConfig, scan};
///
/// let sql = "SELECT 'it''s' /* c */ FROM t";
/// let out = scan(sql, LexConfig::default()).map_err(|f| f.error)?;
/// let codes: Vec<_> = out.tokens().iter().map(|t| t.code).collect();
/// assert_eq!(codes, [tok::SELECT, tok::SCONST, tok::FROM, tok::IDENT]);
///
/// let string = out.tokens()[1];
/// assert_eq!((string.start, string.end), (7, 14));
/// assert_eq!(out.text(&string), "'it''s'");
/// assert_eq!(out.str_value(&string), Some("it's"));
/// let select = out.tokens()[0];
/// assert_eq!(select.keyword_category(), Some(KeywordCategory::Reserved));
/// # Ok::<(), pg_lexer::PgError>(())
/// ```
///
/// The core scanner's tokens are not quite the grammar's: parser.c's
/// filter ([`crate::Filter`]) turns `NOT` before `LIKE` into `NOT_LA` and
/// the like, and merges `U&'...' UESCAPE '!'` into one `SCONST` with its
/// escapes decoded. Here `USCONST`, `UESCAPE` and the escape string are
/// three tokens, and the value of a `USCONST` or a `UIDENT` is still
/// escaped.
///
/// # Errors
///
/// The scan stops at the first error, which is the one PostgreSQL raises
/// when its parser reads that far, and returns it with the notices raised
/// before it. A parse can also stop earlier, at a syntax error the scanner
/// does not see, so an input that fails to parse may still scan.
///
/// # Porting turso's `scan` sites
///
/// | pg_query.rs | here |
/// |---|---|
/// | `pg_query::scan(sql)?.tokens`, `pg_query::scan_tokens(sql)?` | `pg_lexer::scan(sql, LexConfig::default())?`, then [`Scan::tokens`] |
/// | `token.token == Token::Sconst as i32`, `token.token() == Token::Sconst` | `token.code == tok::SCONST` (`pg_grammar_tables::active::tok`) |
/// | `Token::Ascii40` (a single byte) | `u16::from(b'(')` |
/// | `token.start`, `token.end` (`i32`) | [`Token::start`], [`Token::end`] (`u32`) |
/// | `&sql[token.start as usize..token.end as usize]` | [`Scan::text`] |
/// | `token.keyword_kind()`: `NoKeyword`, `UnreservedKeyword`, `ColNameKeyword`, `TypeFuncNameKeyword`, `ReservedKeyword` | [`Token::keyword_category`]: `None`, `Some(Unreserved)`, `Some(ColName)`, `Some(TypeFuncName)`, `Some(Reserved)` |
/// | `Token::SqlComment`, `Token::CComment`, filtered out | nothing: there are no comment tokens |
/// | `Err(Error::Scan(message))` | `Err(`[`ScanFailure`]`)`: the [`PgError`] and the notices before it |
///
/// libpg_query's settings are PostgreSQL's defaults, which are
/// [`LexConfig::default`]. Its token numbers are its own (it adds two
/// comment tokens to gram.y), so code compares token names, never numbers.
///
/// # Differences from libpg_query
///
/// For the tokens both produce, `start` and `end` agree: `start` is
/// `yylloc`, and `end` is where flex's match ends, which is [`Token::end`]
/// for a token of the core scanner (crate docs, "Spans"). libpg_query
/// computes it two ways (`pg_query_scan.c` L64-L69): `yylloc + yyleng`,
/// the end of the last match, for most tokens, and `yyextra.yyllocend`
/// for strings and identifiers, which its patch 03 sets at every place
/// scan.l returns one of them (scan.l L541, L609, L612, L624, L627, L764,
/// L809, L817, L836, L1094), to the end of that rule's match: the last
/// closing quote of a continued string. The keyword category is the
/// keyword's own, as kwlist.h gives it; libpg_query looks it up by token
/// number, which comes to the same for core tokens. What differs, all
/// seen with pg_query 18.1.0 (pg-parser's `tests/turso_scan.rs` shows
/// each):
///
/// * **Comments.** libpg_query's patch 04 makes the scanner return
///   `SQL_COMMENT` (`-- c`, without its newline) and `C_COMMENT` tokens,
///   which PostgreSQL treats as whitespace. Here there are none. Three of
///   turso's sites filter them out. Three others read the token after a
///   known one, and with a comment in between libpg_query gives them the
///   comment: `U&'x' /* c */ UESCAPE '!'` ends at `U&'x'`, and
///   `s /* c */ . t` at `s`.
/// * **`$1abc`.** libpg_query's patch 09 removes `{param_junk}`, so it
///   gives `PARAM` `$1` and `IDENT` `abc`; PostgreSQL, and this scan,
///   fail with "trailing junk after parameter at or near "$1abc"" (scan.l
///   L424, L1005-L1008).
/// * **NUL.** pg_query.rs passes the input as a C string and fails on a
///   NUL; PostgreSQL's scanner stops reading there, and so does this one
///   (decision D6).
/// * **Errors.** pg_query.rs keeps only the message. [`ScanFailure`] has
///   the whole [`PgError`], cursor included, and the notices raised
///   before it; libpg_query drops notices.
pub fn scan(src: &str, cfg: LexConfig) -> Result<Scan<'_>, ScanFailure> {
    let mut scanner = Lexer::new(src, cfg);
    let mut out = Scan {
        source: scanner.source(),
        tokens: Vec::new(),
        buf: Vec::new(),
        notices: Vec::new(),
    };
    match push_tokens(&mut scanner, &mut out) {
        Ok(()) => Ok(out),
        Err(error) => Err(ScanFailure {
            error: *error,
            notices: out.notices,
        }),
    }
}

/// Lexes to the end of the input, adding every token to `out`.
fn push_tokens(scanner: &mut Lexer<'_>, out: &mut Scan<'_>) -> PgResult<()> {
    loop {
        let mut sink = Sink {
            buf: &mut out.buf,
            notices: &mut out.notices,
        };
        let token = scanner.next_token(&mut sink)?;
        if token.code == 0 {
            return Ok(());
        }
        out.tokens.push(token);
    }
}

impl<'src> Scan<'src> {
    /// The tokens in input order, without the end-of-input token.
    pub fn tokens(&self) -> &[Token] {
        &self.tokens
    }

    /// The text the spans refer to: the input up to its first NUL.
    pub fn source(&self) -> &'src str {
        self.source
    }

    /// NOTICEs and WARNINGs, in the order the scanner raised them: with
    /// the default settings, only 42622 for an identifier longer than
    /// [`crate::NAMEDATALEN`]` - 1` bytes, which is truncated.
    pub fn notices(&self) -> &[Notice] {
        &self.notices
    }

    /// The side buffer that [`crate::StrSpan::Buffer`] values index, for
    /// [`crate::StrSpan::bytes`] and [`crate::dump::write_token`].
    pub fn buf(&self) -> &[u8] {
        &self.buf
    }

    /// `token`'s text, `source[start..end]`, as PostgreSQL's "at or near"
    /// shows it: from the opening quote to the last closing one for a
    /// string continued over lines, comments between its parts included.
    /// Empty for a token whose span is not in this source (one from
    /// another scan).
    pub fn text(&self, token: &Token) -> &'src str {
        let (start, end) = (token.start as usize, token.end as usize);
        self.source.get(start..end).unwrap_or_default()
    }

    /// `token`'s string value (`yylval->str`), for the tokens that have
    /// one ([`TokenValue::Str`]): an identifier downcased (and truncated),
    /// a string without its quotes, with doubled quotes undoubled and
    /// `E'...'` escapes decoded, a number as written. `None` for other
    /// tokens; a keyword's spelling is [`Token::keyword`]'s `name`.
    pub fn str_value(&self, token: &Token) -> Option<&str> {
        match token.value {
            TokenValue::Str(span) => std::str::from_utf8(span.bytes(self.source, &self.buf)).ok(),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keywords::KeywordCategory;
    use crate::{Filter, StrSpan};
    use pg_grammar_tables::TokenCode;
    use pg_grammar_tables::active::tok;

    fn codes(scan: &Scan<'_>) -> Vec<TokenCode> {
        scan.tokens().iter().map(|t| t.code).collect()
    }

    fn texts<'a>(scan: &Scan<'a>) -> Vec<&'a str> {
        scan.tokens().iter().map(|t| scan.text(t)).collect()
    }

    fn ok(src: &str) -> Scan<'_> {
        scan(src, LexConfig::default()).unwrap_or_else(|f| panic!("{src:?}: {:?}", f.error))
    }

    #[test]
    fn every_token_up_to_the_end_without_comments() {
        let out = ok("SELECT a, \"B\" FROM t -- c\n WHERE x = $1 /* d */");
        assert_eq!(
            codes(&out),
            [
                tok::SELECT,
                tok::IDENT,
                u16::from(b','),
                tok::IDENT,
                tok::FROM,
                tok::IDENT,
                tok::WHERE,
                tok::IDENT,
                u16::from(b'='),
                tok::PARAM
            ]
        );
        assert_eq!(
            texts(&out),
            [
                "SELECT", "a", ",", "\"B\"", "FROM", "t", "WHERE", "x", "=", "$1"
            ]
        );
        assert_eq!(out.tokens()[9].value, TokenValue::Int(1));
        assert!(out.notices().is_empty());
        assert!(ok("").tokens().is_empty());
        assert!(ok(" -- c\n /* d /* e */ */ ").tokens().is_empty());
    }

    #[test]
    fn keyword_categories_are_kwlist_h_s() {
        let out = ok("select abort int coalesce left x \"select\"");
        let categories: Vec<_> = out.tokens().iter().map(Token::keyword_category).collect();
        assert_eq!(
            categories,
            [
                Some(KeywordCategory::Reserved),
                Some(KeywordCategory::Unreserved),
                Some(KeywordCategory::ColName),
                Some(KeywordCategory::ColName),
                Some(KeywordCategory::TypeFuncName),
                None,
                // A quoted identifier is never a keyword.
                None,
            ]
        );
        assert_eq!(out.tokens()[1].keyword().map(|k| k.name), Some("abort"));
        assert_eq!(out.tokens()[1].code, tok::ABORT_P);
    }

    /// The core scanner's view: `UESCAPE` is a token of its own, and the
    /// value is still escaped (golden file `core_yylex_cases.txt`). The
    /// filter merges the three.
    #[test]
    fn uescape_stays_three_tokens() {
        let src = "U&'d!0061t' UESCAPE '!'";
        let out = ok(src);
        assert_eq!(codes(&out), [tok::USCONST, tok::UESCAPE, tok::SCONST]);
        let spans: Vec<_> = out.tokens().iter().map(|t| (t.start, t.end)).collect();
        assert_eq!(spans, [(0, 11), (12, 19), (20, 23)]);
        assert_eq!(out.str_value(&out.tokens()[0]), Some("d!0061t"));
        assert_eq!(out.str_value(&out.tokens()[2]), Some("!"));

        let mut filter = Filter::new(Lexer::new(src, LexConfig::default()));
        let (mut buf, mut notices) = (Vec::new(), Vec::new());
        let mut sink = Sink {
            buf: &mut buf,
            notices: &mut notices,
        };
        let merged = filter.next_token(&mut sink).unwrap();
        assert_eq!(
            (merged.code, merged.start, merged.end),
            (tok::SCONST, 0, 23)
        );
    }

    #[test]
    fn text_and_string_values() {
        let out = ok("Foo 'it''s' E'a\\nb' 1_000 $$x$$ 'a' \n 'b'");
        assert_eq!(
            texts(&out),
            ["Foo", "'it''s'", "E'a\\nb'", "1_000", "$$x$$", "'a' \n 'b'"]
        );
        let values: Vec<_> = out.tokens().iter().map(|t| out.str_value(t)).collect();
        assert_eq!(
            values,
            [
                Some("foo"),
                Some("it's"),
                Some("a\nb"),
                None,
                Some("x"),
                Some("ab")
            ]
        );
        assert_eq!(out.tokens()[3].value, TokenValue::Int(1000));
        // Rewritten values live in the side buffer, verbatim ones in the
        // source.
        let TokenValue::Str(StrSpan::Buffer { start, len }) = out.tokens()[0].value else {
            panic!("{:?}", out.tokens()[0])
        };
        assert_eq!(&out.buf()[start as usize..][..len as usize], b"foo");
        // A keyword's spelling is the keyword's.
        let kw = ok("SeLeCt");
        assert_eq!(kw.str_value(&kw.tokens()[0]), None);
        assert_eq!(kw.tokens()[0].keyword().map(|k| k.name), Some("select"));
    }

    #[test]
    fn spans_from_another_scan_read_as_empty() {
        let long = ok("SELECT abcdef");
        let short = ok("x");
        assert_eq!(short.text(&long.tokens()[1]), "");
        assert_eq!(short.str_value(&long.tokens()[1]), Some(""));
        let made_up = Token {
            code: tok::IDENT,
            start: u32::MAX,
            end: 0,
            value: TokenValue::Keyword(u16::MAX),
        };
        assert_eq!(long.text(&made_up), "");
        assert_eq!(made_up.keyword(), None);
        assert_eq!(made_up.keyword_category(), None);
    }

    #[test]
    fn the_first_error_ends_the_scan() {
        let failure = scan("SELECT 'abc", LexConfig::default()).unwrap_err();
        assert_eq!(failure.error.sqlstate.as_str(), "42601");
        assert_eq!(
            failure.error.message,
            "unterminated quoted string at or near \"'abc\""
        );
        assert_eq!(failure.error.cursor("SELECT 'abc"), 8);
        assert!(failure.notices.is_empty());

        // PostgreSQL's `{param_junk}`; libpg_query's patch 09 removes it.
        let failure = scan("SELECT $1abc", LexConfig::default()).unwrap_err();
        assert_eq!(
            failure.error.message,
            "trailing junk after parameter at or near \"$1abc\""
        );
    }

    #[test]
    fn notices_come_back_with_tokens_or_with_the_error() {
        let long = "b".repeat(64);
        let src = format!("{long} x");
        let out = ok(&src);
        assert_eq!(out.tokens().len(), 2);
        assert_eq!(out.notices().len(), 1);
        assert_eq!(out.notices()[0].sqlstate.as_str(), "42622");
        assert_eq!(out.str_value(&out.tokens()[0]), Some(&long[..63]));

        let src = format!("{long} '");
        let failure = scan(&src, LexConfig::default()).unwrap_err();
        assert_eq!(failure.notices.len(), 1);
        assert_eq!(
            failure.error.message,
            "unterminated quoted string at or near \"'\""
        );
    }

    #[test]
    fn the_input_ends_at_a_nul() {
        let out = ok("a\0b");
        assert_eq!(out.source(), "a");
        assert_eq!(texts(&out), ["a"]);
    }

    #[test]
    fn settings_reach_the_scanner() {
        let off = LexConfig {
            standard_conforming_strings: false,
            ..LexConfig::default()
        };
        let out = scan("'a\\nb'", off).unwrap();
        // PostgreSQL 19's scanner has no `standard_conforming_strings`; a
        // PG 19 build ignores the field (decision D70).
        if cfg!(feature = "pg18") {
            assert_eq!(out.str_value(&out.tokens()[0]), Some("a\nb"));
            assert_eq!(out.notices().len(), 1);
        } else {
            assert_eq!(out.str_value(&out.tokens()[0]), Some("a\\nb"));
            assert!(out.notices().is_empty());
        }
        let out = ok("'a\\nb'");
        assert_eq!(out.str_value(&out.tokens()[0]), Some("a\\nb"));
        let bq_off = LexConfig {
            backslash_quote: crate::BackslashQuote::Off,
            ..LexConfig::default()
        };
        assert!(scan("E'a\\'b'", bq_off).is_err());
        assert!(scan("E'a\\'b'", LexConfig::default()).is_ok());
    }

    /// [`scan`] is [`Lexer`] run to the end: the same tokens, minus EOF.
    #[test]
    fn scan_is_the_lexer_to_the_end() {
        let src =
            "SELECT U&\"x\" UESCAPE '!', n'x', b'1', x'f', 1.5e3, $2 FROM t WHERE a <= b::int";
        let mut lexer = Lexer::new(src, LexConfig::default());
        let (mut buf, mut notices) = (Vec::new(), Vec::new());
        let mut expected = Vec::new();
        loop {
            let mut sink = Sink {
                buf: &mut buf,
                notices: &mut notices,
            };
            let token = lexer.next_token(&mut sink).unwrap();
            if token.code == 0 {
                assert_eq!(token.start as usize, src.len());
                break;
            }
            expected.push(token);
        }
        let out = ok(src);
        assert_eq!(out.tokens(), expected);
        assert_eq!(out.buf(), buf);
        assert_eq!(out.source(), lexer.source());
    }
}
