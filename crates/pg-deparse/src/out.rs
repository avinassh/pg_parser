//! The text being written: tokens, the spaces between them, and the
//! quotes a name needs.
//!
//! The writer puts a space between two tokens where people write one,
//! as in `f(a, b) + 1`, and none where they write none, as in
//! `t.a[1]::text` and `-a`. Few of those spaces are needed: two words, two
//! operators, a word and a string, a prefix operator and a number that
//! starts with `-`, or a slice's colon and an operator that starts with
//! `=` would otherwise run together into another token (`e` and `'x'`
//! into `e'x'`, `-` and `-1` into a comment, `:` and `=@` into `:=`), and
//! there it always puts one. Everything else is a matter of taste, and
//! the printers say only what each token is.
//!
//! One clause is the writer's too, since it sees which token comes next:
//! `WITHOUT UNIQUE KEYS`, between an `IS JSON` and a `WITH` that is not
//! its own ([`Out::open_json`]).
//!
//! A name is written bare when the scanner and the grammar read it back
//! as the same name in its position ([`Class`]), and in double quotes
//! otherwise. A name with a `$` or a byte outside ASCII is quoted all the
//! same, as `quote_identifier` does. One more rule comes from the
//! lookahead filter
//! (`base_yylex`, parser.c L111-L324, ported in pg-lexer's `filter.rs`):
//! it turns `FORMAT`, `NOT`, `NULLS`, `WITH` and `WITHOUT` into other
//! tokens when the next token is one of a few keywords, so a name that
//! spells one of the two must not stand bare next to the other. The
//! writer sees both tokens, so it quotes the name: the second token if it
//! is a name, else the first, which it quotes after the fact. It quotes
//! the names that a window frame would take for its own syntax in the same
//! way ([`frame_pair`]).

use pg_lexer::keywords;
use pg_lexer::{KeywordCategory, NAMEDATALEN};

/// What a name may be without quotes, by the grammar's nonterminal for its
/// position (gram.y L17632-L17667). An identifier that is no keyword fits
/// all of them; a keyword fits those that list its category.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Class {
    /// `ColId`: unreserved and column-name keywords.
    ColId,
    /// `type_function_name`: unreserved and type-or-function-name
    /// keywords.
    TypeFunc,
    /// `ColLabel` and `attr_name`: every keyword.
    ColLabel,
    /// An unqualified function name: `type_function_name`, less the
    /// unreserved keywords that the grammar reads as the start of other
    /// syntax when `(` follows. `CUBE (` and `ROLLUP (` are grouping sets
    /// in GROUP BY (gram.y L865-L868), and `OPERATOR (` is `qual_Op`,
    /// whose `(` outranks the reduction to a name (the precedences of
    /// gram.y L884 and L893).
    FuncName,
    /// The existing window's name in a window specification:
    /// `opt_existing_window_name` (gram.y L16435-L16447) never takes
    /// `PARTITION`, `RANGE`, `ROWS` or `GROUPS`.
    WindowRef,
    /// `NonReservedWord` (gram.y L17646-L17650): every keyword but the
    /// reserved ones, as in a role's name.
    NonReserved,
    /// `IDENT`: no keyword, as an option's name in CREATE AGGREGATE's
    /// form before 8.2 (`old_aggr_elem`, gram.y L6560-L6564) and in CREATE
    /// and ALTER DATABASE (`createdb_opt_name`, L11431-L11439). The
    /// printers also use it to quote a keyword that the grammar reads as
    /// the start of other syntax in some of the places they print it: a
    /// type named `operator` before its modifiers (`type_name_view` in
    /// expr.rs) and a JSON_TABLE column named `nested` (`table_column` in
    /// json.rs).
    Ident,
}

impl Class {
    fn allows(self, word: &str, category: KeywordCategory) -> bool {
        use KeywordCategory::{ColName, TypeFuncName, Unreserved};
        match self {
            Class::ColId => matches!(category, Unreserved | ColName),
            Class::TypeFunc => matches!(category, Unreserved | TypeFuncName),
            Class::ColLabel => true,
            Class::FuncName => {
                matches!(category, Unreserved | TypeFuncName)
                    && !matches!(word, "cube" | "rollup" | "operator")
            }
            Class::WindowRef => {
                matches!(category, Unreserved | ColName)
                    && !matches!(word, "partition" | "range" | "rows" | "groups")
            }
            Class::NonReserved => matches!(category, Unreserved | ColName | TypeFuncName),
            Class::Ident => false,
        }
    }
}

/// Whether the printer writes `name` without quotes in a position of
/// `class`: it is a lower-case identifier (`quote_identifier`'s test,
/// ruleutils.c L13161-L13236 at the pin, not vendored, which also quotes
/// `$` and every byte outside ASCII), and no keyword that the position
/// refuses.
pub(crate) fn is_bare(name: &str, class: Class) -> bool {
    let bytes = name.as_bytes();
    let Some(&first) = bytes.first() else {
        return false;
    };
    if !(first.is_ascii_lowercase() || first == b'_') {
        return false;
    }
    if !bytes
        .iter()
        .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return false;
    }
    match keywords::lookup(bytes) {
        None => true,
        Some(id) => class.allows(name, keywords::keyword(id).category),
    }
}

/// The pairs of the lookahead filter: a token that `base_yylex` replaces
/// when one of the others follows it (parser.c L111-L324).
fn filter_pair(first: &str, second: &str) -> bool {
    let is = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    if is(first, "format") {
        is(second, "json")
    } else if is(first, "not") {
        ["between", "in", "like", "ilike", "similar"]
            .iter()
            .any(|w| is(second, w))
    } else if is(first, "nulls") {
        is(second, "first") || is(second, "last")
    } else if is(first, "with") {
        is(second, "time") || is(second, "ordinality")
    } else if is(first, "without") {
        is(second, "time")
    } else {
        false
    }
}

/// Whether a window frame would take the bare `name` for its own syntax,
/// where `text` is all that stands before it.
///
/// Right after the frame's keyword, `between` may start the frame's
/// `BETWEEN frame_bound AND frame_bound` (`frame_extent`, gram.y
/// L16493-L16549) or be a column's name, as the word after it decides, so
/// it is quoted there whatever follows. Right after the frame's BETWEEN,
/// Bison could still read that BETWEEN as a column's name. Where the next
/// word could also follow a column, precedence decides: one of BETWEEN's
/// own level (`between`, `ilike`, `like`, `similar`) is an error (gram.y
/// L832), and one of a lower level (`is`, `isnull`, `notnull`) makes
/// BETWEEN the column (L830). Every other name starts the offset.
///
/// After an expression's BETWEEN all of them are names. Only the frame's
/// has `ROWS`, `RANGE` or `GROUPS` before it, as a bare name is in lower
/// case.
///
/// Of the frame's other words, only `current` and `unbounded` can start
/// an offset both as a name and as the frame's own (`frame_bound`, gram.y
/// L16556-L16602). `current` is the frame's only before `ROW`, which
/// follows no name in an expression, and `unbounded` only when it is the
/// whole offset, which `frame_bound` (expr.rs) puts in parentheses then.
fn frame_pair(text: &str, name: &str) -> bool {
    let between = text.strip_suffix(" BETWEEN");
    let frame = between.unwrap_or(text);
    ["RANGE", "ROWS", "GROUPS"]
        .iter()
        .any(|k| frame.ends_with(k))
        && (name == "between"
            || between.is_some()
                && matches!(
                    name,
                    "ilike" | "is" | "isnull" | "like" | "notnull" | "similar"
                ))
}

/// What the last token was, for the space before the next one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Last {
    Start,
    /// A keyword, a name, a number, a string, a parameter, `*`.
    Word,
    /// A keyword that ends an `IS JSON` without its uniqueness clause
    /// ([`Out::open_json`]).
    OpenJson,
    /// `(` or `[`: nothing follows with a space.
    Open,
    /// `)` or `]`.
    Close,
    Comma,
    /// `.`, `::` or the `%` of `%TYPE`: they bind on both sides.
    Glue,
    /// The `:` of a slice. It binds on both sides too, but not to a `=`:
    /// `:=` is one token (scan.l L340).
    Colon,
    /// A binary operator.
    Op,
    /// A prefix operator.
    Prefix,
    Semi,
}

/// The last word, for the lookahead filter's pairs.
#[derive(Clone, Copy, Debug)]
struct LastWord {
    start: usize,
    end: usize,
    /// A bare name, which the writer may still quote; a keyword is the
    /// printer's and stays.
    name: bool,
}

/// The text, as it is written.
#[derive(Debug, Default)]
pub(crate) struct Out {
    buf: String,
    last: Option<Last>,
    word: Option<LastWord>,
}

/// An operator's characters (scan.l L367): two operators side by side
/// would be read as one.
fn is_op_char(c: char) -> bool {
    // `str::contains`, here and in `is_operator`, would leave a call that
    // can panic in the compiled code (rule 6, decision D88).
    "~!@#^&|`?+-*/%<>=".chars().any(|op| op == c)
}

/// Whether the scanner reads `op` back as one operator of that name
/// (`{operator}`, scan.l L886-L992): operator characters, shorter than
/// `NAMEDATALEN`, without `--` or `/*`, which start comments, and ending
/// in `+` or `-` only when a character that SQL's own operators do not
/// use is in it. `!=` reads as `<>` and `=>` as no operator at all
/// (scan.l L350-L354, L854-L880; gram.y L16655).
pub(crate) fn is_operator(op: &str) -> bool {
    let b = op.as_bytes();
    let unusual = |c: &u8| b"~!@#^&|`?%".contains(c);
    !b.is_empty()
        && b.len() < NAMEDATALEN
        && op.chars().all(is_op_char)
        && !b.windows(2).any(|w| w == b"--" || w == b"/*")
        && !(b.len() > 1 && matches!(b.last(), Some(b'+' | b'-')) && !b.iter().any(unusual))
        && op != "!="
        && op != "=>"
}

/// Whether `f` is the text of a Float that a parse makes: a number that
/// the scanner keeps as text, `{numeric}`, `{real}` or an integer too
/// large for an `int` (scan.l L386-L398, L1010-L1053,
/// `process_integer_literal` L1362-L1376), maybe after the minus of
/// `doNegateFloat` (gram.y L19177-L19188). Printed, any other text would
/// read back as another node, or as more than one token.
pub(crate) fn is_float_text(f: &str) -> bool {
    let b = f.strip_prefix('-').unwrap_or(f).as_bytes();
    let radix = match b {
        [b'0', b'x' | b'X', ..] => 16,
        [b'0', b'o' | b'O', ..] => 8,
        [b'0', b'b' | b'B', ..] => 2,
        _ => 10,
    };
    if radix != 10 {
        // `0[xX](_?{hexdigit})+` and the like.
        let digits = b.get(2..).unwrap_or_default();
        return digit_run(digits, radix, true) == digits.len() && exceeds_int(digits, radix);
    }
    let int = digit_run(b, 10, false);
    let mut end = int;
    let mut float = false;
    if b.get(end) == Some(&b'.') {
        let fraction = digit_run(b.get(end + 1..).unwrap_or_default(), 10, false);
        if int == 0 && fraction == 0 {
            return false;
        }
        end += 1 + fraction;
        float = true;
    } else if int == 0 {
        return false;
    }
    if matches!(b.get(end), Some(b'e' | b'E')) {
        end += 1;
        if matches!(b.get(end), Some(b'+' | b'-')) {
            end += 1;
        }
        let exponent = digit_run(b.get(end..).unwrap_or_default(), 10, false);
        if exponent == 0 {
            return false;
        }
        end += exponent;
        float = true;
    }
    end == b.len() && (float || exceeds_int(b, 10))
}

/// How many bytes at the start of `s` are digits of `radix` with single
/// underscores between them (`{decinteger}`, scan.l L386), and before
/// the first too when `lead` (`(_?{hexdigit})+`, L387-L389).
fn digit_run(s: &[u8], radix: u32, lead: bool) -> usize {
    let mut end = 0;
    loop {
        let mut next = end;
        if s.get(next) == Some(&b'_') && (end > 0 || lead) {
            next += 1;
        }
        match s.get(next) {
            Some(&c) if char::from(c).is_digit(radix) => end = next + 1,
            _ => return end,
        }
    }
}

/// Whether the digits, underscores aside, are more than an `int` holds:
/// `process_integer_literal` keeps those as a Float's text.
fn exceeds_int(digits: &[u8], radix: u32) -> bool {
    let max = u64::from(i32::MAX.unsigned_abs());
    let mut value: u64 = 0;
    for &c in digits {
        if let Some(d) = char::from(c).to_digit(radix) {
            value = value * u64::from(radix) + u64::from(d);
            if value > max {
                return true;
            }
        }
    }
    false
}

impl Out {
    /// No text yet, and room for `len` bytes of it.
    pub(crate) fn with_room(len: usize) -> Self {
        Out {
            buf: String::with_capacity(len),
            ..Out::default()
        }
    }

    pub(crate) fn into_string(self) -> String {
        self.buf
    }

    /// The space before a token of kind `next`, whose text starts with
    /// `first`.
    fn space(&mut self, next: Last, first: char) {
        let last = self.last.unwrap_or(Last::Start);
        let space = match (last, next) {
            (Last::Start, _) => false,
            (_, Last::Close | Last::Comma | Last::Glue | Last::Colon | Last::Semi) => false,
            (Last::Open | Last::Glue, _) => false,
            (Last::Colon, _) => first == '=',
            (Last::Prefix, _) => is_op_char(first),
            _ => true,
        };
        if space {
            self.buf.push(' ');
        }
        self.last = Some(next);
        self.word = None;
    }

    /// The last word's text, if the last token was a word.
    fn last_word(&self) -> Option<(&str, LastWord)> {
        let w = self.word?;
        Some((self.buf.get(w.start..w.end)?, w))
    }

    /// A keyword or several, as the printer spells them (upper case).
    pub(crate) fn kw(&mut self, kw: &str) {
        let first_word = kw.split(' ').next().unwrap_or(kw);
        // The word would start that `IS JSON`'s uniqueness clause.
        if self.last == Some(Last::OpenJson) && matches!(first_word, "WITH" | "WITHOUT") {
            self.buf.push_str(" WITHOUT UNIQUE KEYS");
        }
        let quote = match self.last_word() {
            Some((prev, w)) if w.name && filter_pair(prev, first_word) => Some(prev.to_owned()),
            _ => None,
        };
        if let Some(name) = quote {
            // The bare name before this keyword would make the filter turn
            // it into another token: quote it. It is plain lower case, so
            // the quotes are all it needs. It is written again, since
            // `String::insert` can panic (decision D88).
            for _ in name.chars() {
                self.buf.pop();
            }
            self.buf.push('"');
            self.buf.push_str(&name);
            self.buf.push('"');
        }
        self.space(Last::Word, kw.chars().next().unwrap_or(' '));
        self.buf.push_str(kw);
        let last_word = kw.bytes().rev().take_while(|&b| b != b' ').count();
        self.word = Some(LastWord {
            start: self.buf.len() - last_word,
            end: self.buf.len(),
            name: false,
        });
    }

    /// Says that the last word ends an `IS JSON` without its uniqueness
    /// clause. A `WITH` or `WITHOUT` after it would start that clause
    /// ([`WITH`](crate::prec::WITH)), and the `WITH CHECK OPTION` after a
    /// view's query is not one. So [`Out::kw`] writes `WITHOUT UNIQUE KEYS`
    /// before such a word, which builds the same tree as no clause (gram.y
    /// L17150-L17152).
    pub(crate) fn open_json(&mut self) {
        self.last = Some(Last::OpenJson);
    }

    /// A name: bare when it reads back as itself in a position of `class`,
    /// quoted otherwise (`quote_identifier`, ruleutils.c L13161-L13236 at
    /// the pin, not vendored).
    /// The caller has checked that it is not empty: `""` is no identifier
    /// (scan.l L799-L818).
    pub(crate) fn name(&mut self, name: &str, class: Class) {
        let bare = is_bare(name, class)
            && !self
                .last_word()
                .is_some_and(|(prev, _)| filter_pair(prev, name))
            && !frame_pair(&self.buf, name);
        self.space(Last::Word, if bare { 'a' } else { '"' });
        let start = self.buf.len();
        if bare {
            self.buf.push_str(name);
        } else {
            self.buf.push('"');
            for c in name.chars() {
                if c == '"' {
                    self.buf.push('"');
                }
                self.buf.push(c);
            }
            self.buf.push('"');
        }
        self.word = Some(LastWord {
            start,
            end: self.buf.len(),
            name: bare,
        });
    }

    /// A string constant, as `quote_literal` writes it
    /// (`quote_literal_internal`, quote.c L47-L71 at the pin, not
    /// vendored): `E'...'` with each backslash doubled when there is one,
    /// so that it reads the same under every `standard_conforming_strings`.
    pub(crate) fn string(&mut self, s: &str) {
        let escape = s.contains('\\');
        self.space(Last::Word, if escape { 'E' } else { '\'' });
        if escape {
            self.buf.push('E');
        }
        self.buf.push('\'');
        for c in s.chars() {
            if c == '\'' || c == '\\' {
                self.buf.push(c);
            }
            self.buf.push(c);
        }
        self.buf.push('\'');
    }

    /// A bit string constant: `bsval` is `b` or `x` and the digits
    /// (scan.l L487-L517, L607-L612), which never hold a quote.
    pub(crate) fn bits(&mut self, prefix: char, digits: &str) {
        self.space(Last::Word, prefix);
        self.buf.push(prefix);
        self.buf.push('\'');
        self.buf.push_str(digits);
        self.buf.push('\'');
    }

    /// A number as written, or a parameter (`$1`).
    pub(crate) fn number(&mut self, text: &str) {
        self.space(Last::Word, text.chars().next().unwrap_or('0'));
        self.buf.push_str(text);
    }

    /// An integer.
    pub(crate) fn int(&mut self, n: i64) {
        let text = n.to_string();
        self.number(&text);
    }

    /// A binary operator, or `=>` and `:=`.
    pub(crate) fn op(&mut self, op: &str) {
        self.space(Last::Op, op.chars().next().unwrap_or('+'));
        self.buf.push_str(op);
    }

    /// A prefix operator: it binds to what follows, unless that starts with
    /// an operator's character.
    pub(crate) fn prefix(&mut self, op: &str) {
        self.space(Last::Prefix, op.chars().next().unwrap_or('+'));
        self.buf.push_str(op);
    }

    /// Punctuation.
    pub(crate) fn punct(&mut self, p: Punct) {
        let (kind, text) = match p {
            Punct::Open => (Last::Open, "("),
            Punct::Call => (Last::Open, "("),
            Punct::Close => (Last::Close, ")"),
            Punct::LBracket => (Last::Open, "["),
            Punct::Bracket => (Last::Open, "["),
            Punct::RBracket => (Last::Close, "]"),
            Punct::Comma => (Last::Comma, ","),
            Punct::Dot => (Last::Glue, "."),
            Punct::Cast => (Last::Glue, "::"),
            Punct::Colon => (Last::Colon, ":"),
            Punct::Semi => (Last::Semi, ";"),
            Punct::Star => (Last::Word, "*"),
            Punct::Percent => (Last::Glue, "%"),
        };
        match p {
            // A call's or a subscript's bracket binds to what it follows.
            Punct::Call | Punct::LBracket => {
                self.last = Some(kind);
                self.word = None;
            }
            _ => self.space(kind, text.chars().next().unwrap_or(' ')),
        }
        self.buf.push_str(text);
    }
}

/// Punctuation tokens.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Punct {
    /// `(` after a space where one fits (`IN (`).
    Open,
    /// `(` bound to the word before it (`f(`, `numeric(`).
    Call,
    Close,
    /// `[` bound to what it follows: a subscript's, or `ARRAY[`.
    LBracket,
    /// `[` after a space where one fits: an inner array's (`[[1], [2]]`).
    Bracket,
    RBracket,
    Comma,
    Dot,
    /// `::`.
    Cast,
    /// The `:` of a slice.
    Colon,
    Semi,
    /// `*`: all columns, or `count(*)`.
    Star,
    /// The `%` of `%TYPE`.
    Percent,
}

#[cfg(test)]
mod tests {
    use pg_lexer::{Filter, LexConfig, Lexer, Sink};

    use super::*;

    #[test]
    fn names_are_bare_where_the_grammar_reads_them_back() {
        assert!(is_bare("a", Class::ColId));
        assert!(is_bare("_a1", Class::ColId));
        assert!(!is_bare("A", Class::ColId));
        assert!(!is_bare("1a", Class::ColId));
        assert!(!is_bare("a$b", Class::ColId));
        assert!(!is_bare("café", Class::ColId));
        assert!(!is_bare("", Class::ColLabel));
        // `abort` is unreserved, `between` a column name, `left` a type or
        // function name, `select` reserved.
        assert!(is_bare("abort", Class::ColId));
        assert!(is_bare("between", Class::ColId));
        assert!(!is_bare("between", Class::TypeFunc));
        assert!(!is_bare("left", Class::ColId));
        assert!(is_bare("left", Class::TypeFunc));
        assert!(!is_bare("select", Class::ColId));
        assert!(is_bare("select", Class::ColLabel));
        assert!(!is_bare("cube", Class::FuncName));
        assert!(is_bare("cube", Class::TypeFunc));
        assert!(!is_bare("rows", Class::WindowRef));
    }

    #[test]
    fn operators_are_what_the_scanner_reads_as_one() {
        for op in [
            "+", "-", "<>", "<=", "@", "||", "~~*", "@-", "?-", "%+", "<<=",
        ] {
            assert!(is_operator(op), "{op}");
        }
        // `=-` is `=` and `-`; `!=` reads as `<>`; `=>` is no operator.
        for op in ["", "=-", "+-", "!=", "=>", "@--x", "@/*", "a", "+ 1", ":="] {
            assert!(!is_operator(op), "{op:?}");
        }
        assert!(is_operator(&"@".repeat(63)));
        assert!(!is_operator(&"@".repeat(64)));
    }

    #[test]
    fn floats_are_numbers_that_the_scanner_keeps_as_text() {
        for f in [
            "1.5",
            "-1.5",
            ".5",
            "1.",
            "1e5",
            "1.5E-3",
            ".5e+1",
            "1_000.000_1",
            "2147483648",
            "-2147483648",
            "00000000002147483648",
            "0x80000000",
            "0X_8000_0000",
            "-0o20000000000",
            "0b10000000000000000000000000000000",
        ] {
            assert!(is_float_text(f), "{f}");
        }
        // An int is an Integer's; the rest are no one number token.
        for f in [
            "",
            "-",
            ".",
            "1",
            "-5",
            "2147483647",
            "0x7fffffff",
            "1e",
            "1e+",
            "1_",
            "1__0",
            "_1",
            "1.5.5",
            "0x",
            "0x_",
            "0xg",
            "1 OR 1=1",
            "--1.5",
            "+1.5",
            "1.5x",
        ] {
            assert!(!is_float_text(f), "{f:?}");
        }
    }

    #[test]
    fn tokens_keep_apart_only_where_they_would_run_together() {
        let mut out = Out::default();
        out.kw("SELECT");
        out.prefix("-");
        out.number("-1");
        out.punct(Punct::Comma);
        out.name("f", Class::FuncName);
        out.punct(Punct::Call);
        out.punct(Punct::Star);
        out.punct(Punct::Close);
        out.op("+");
        out.string("it's \\");
        out.punct(Punct::Cast);
        out.name("int4", Class::ColLabel);
        assert_eq!(out.into_string(), r"SELECT - -1, f(*) + E'it''s \\'::int4");
        // A slice's colon binds on both sides, but not to a `=`: the
        // scanner would read `:=` (scan.l L340).
        let mut out = Out::default();
        out.name("x", Class::ColId);
        out.punct(Punct::LBracket);
        out.number("1");
        out.punct(Punct::Colon);
        out.prefix("=@");
        out.number("2");
        out.punct(Punct::RBracket);
        out.punct(Punct::LBracket);
        out.punct(Punct::Colon);
        out.prefix("-");
        out.name("y", Class::ColId);
        out.punct(Punct::RBracket);
        assert_eq!(out.into_string(), "x[1: =@2][:-y]");
    }

    #[test]
    fn the_filters_pairs_are_pg_lexers() {
        // Its filter gives the first keyword of a pair another token.
        for first in keywords::all() {
            for second in keywords::all() {
                let sql = format!("{} {}", first.name, second.name);
                let mut filter = Filter::new(Lexer::new(&sql, LexConfig::default()));
                let token = filter
                    .next_token(&mut Sink {
                        buf: &mut Vec::new(),
                        notices: &mut Vec::new(),
                    })
                    .expect("keywords");
                assert_eq!(
                    filter_pair(first.name, second.name),
                    token.code != first.token,
                    "{sql}"
                );
            }
        }
    }

    #[test]
    fn names_next_to_the_filters_keywords_are_quoted() {
        // WITH time AS ...: the name after the keyword.
        let mut out = Out::default();
        out.kw("WITH");
        out.name("time", Class::ColId);
        assert_eq!(out.into_string(), r#"WITH "time""#);
        // nulls FIRST: the name before the keyword, after the fact.
        let mut out = Out::default();
        out.name("nulls", Class::ColId);
        out.kw("FIRST");
        assert_eq!(out.into_string(), r#""nulls" FIRST"#);
        // Not a pair.
        let mut out = Out::default();
        out.name("nulls", Class::ColId);
        out.kw("ASC");
        assert_eq!(out.into_string(), "nulls ASC");
    }

    #[test]
    fn a_with_right_after_an_open_is_json_gets_the_clause_first() {
        // `x IS JSON` and then the word, or a `)` and then the word.
        let write = |close: bool, word: &str| {
            let mut out = Out::default();
            out.name("x", Class::ColId);
            out.kw("IS");
            out.kw("JSON");
            out.open_json();
            if close {
                out.punct(Punct::Close);
            }
            out.kw(word);
            out.into_string()
        };
        // The parser would shift the WITH or WITHOUT as the start of the
        // uniqueness clause (gram.y L17147-L17153).
        assert_eq!(
            write(false, "WITH CHECK OPTION"),
            "x IS JSON WITHOUT UNIQUE KEYS WITH CHECK OPTION"
        );
        assert_eq!(
            write(false, "WITHOUT WRAPPER"),
            "x IS JSON WITHOUT UNIQUE KEYS WITHOUT WRAPPER"
        );
        // Any other word ends the predicate, and so does a token between.
        assert_eq!(write(false, "AND"), "x IS JSON AND");
        assert_eq!(
            write(true, "WITH CHECK OPTION"),
            "x IS JSON) WITH CHECK OPTION"
        );
    }
}
