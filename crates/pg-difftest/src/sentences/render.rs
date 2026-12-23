//! Tokens to SQL text, and the lookahead filter that text has to get past.
//!
//! Each token is written canonically and the tokens are joined by single
//! spaces. Keywords are their kwlist.h spelling (`ABORT_P` is `abort`);
//! literals and operators are:
//!
//! | Token | Text | Token | Text |
//! |---|---|---|---|
//! | `IDENT` | `x` | `TYPECAST` | `::` |
//! | `ICONST` | `1` | `DOT_DOT` | `..` |
//! | `FCONST` | `1.5` | `COLON_EQUALS` | `:=` |
//! | `SCONST` | `'s'` | `EQUALS_GREATER` | `=>` |
//! | `BCONST` | `b'1'` | `LESS_EQUALS` | `<=` |
//! | `XCONST` | `x'1F'` | `GREATER_EQUALS` | `>=` |
//! | `PARAM` | `$1` | `NOT_EQUALS` | `<>` |
//! | `Op` | `\|\|` | | |
//!
//! scan.l returns `Op` for any operator that is neither one of its
//! one-character tokens nor one of the two-character operators it names
//! (scan.l L886-L992), so `||` stands for every `Op`.
//!
//! [`Variant`]s give other spellings of the same tokens, so the filter's
//! conversions run too: `U&"x"` and `U&"x" UESCAPE '!'` are `UIDENT`s that
//! the filter turns into `IDENT`, `U&'s'` a `USCONST` it turns into
//! `SCONST`, and `!=` is the other `NOT_EQUALS`.
//!
//! ## The filter (parser.c `base_yylex`)
//!
//! Five tokens exist only by looking one token ahead: `NOT` before
//! `BETWEEN`, `IN`, `LIKE`, `ILIKE` or `SIMILAR` is `NOT_LA`, `NULLS` before
//! `FIRST` or `LAST` is `NULLS_LA`, `WITH` before `TIME` or `ORDINALITY` is
//! `WITH_LA`, `WITHOUT` before `TIME` is `WITHOUT_LA`, and `FORMAT` before
//! `JSON` is `FORMAT_LA`. The rewrite is unconditional, so a sentence that
//! needs plain `WITH` before `TIME` (`WITH time AS (...)`) cannot be
//! written at all. [`Renderer::filter_ok`] models the rewrite on token
//! codes, so the generator can pass over such sentences; the oracle's
//! lexer has the last word (`super::validate`).
//!
//! The `MODE_*` tokens are not text: `raw_parser` injects them for its
//! parse mode (parser.c L52-L71), so a sentence that starts with one is
//! written without it and parsed in that mode.

use pg_grammar_tables::SymbolKind;

use super::automaton::Automaton;

/// kwlist.h at the pin of the build's major:
/// `PG_KEYWORD("abort", ABORT_P, UNRESERVED_KEYWORD, BARE_LABEL)`.
#[cfg(feature = "pg18")]
const KWLIST_H: &str = include_str!("../../../../vendor/postgres/pg18/src/include/parser/kwlist.h");
#[cfg(all(feature = "pg19", not(feature = "pg18")))]
const KWLIST_H: &str = include_str!("../../../../vendor/postgres/pg19/src/include/parser/kwlist.h");

/// `raw_parser`'s parse mode, as `pg_oracle::RawParseMode` and
/// `pg_parser::RawParseMode` name it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    #[default]
    Default,
    TypeName,
    PlpgsqlExpr,
    PlpgsqlAssign1,
    PlpgsqlAssign2,
    PlpgsqlAssign3,
}

impl Mode {
    pub const ALL: [Mode; 6] = [
        Mode::Default,
        Mode::TypeName,
        Mode::PlpgsqlExpr,
        Mode::PlpgsqlAssign1,
        Mode::PlpgsqlAssign2,
        Mode::PlpgsqlAssign3,
    ];

    /// The name in the sentence records: `default`, `type_name`, ...
    pub fn name(self) -> &'static str {
        match self {
            Mode::Default => "default",
            Mode::TypeName => "type_name",
            Mode::PlpgsqlExpr => "plpgsql_expr",
            Mode::PlpgsqlAssign1 => "plpgsql_assign1",
            Mode::PlpgsqlAssign2 => "plpgsql_assign2",
            Mode::PlpgsqlAssign3 => "plpgsql_assign3",
        }
    }

    /// The mode as `Parser::parse` takes it.
    pub fn parse_mode(self) -> pg_parser::RawParseMode {
        use pg_parser::RawParseMode;
        match self {
            Mode::Default => RawParseMode::Default,
            Mode::TypeName => RawParseMode::TypeName,
            Mode::PlpgsqlExpr => RawParseMode::PlpgsqlExpr,
            Mode::PlpgsqlAssign1 => RawParseMode::PlpgsqlAssign1,
            Mode::PlpgsqlAssign2 => RawParseMode::PlpgsqlAssign2,
            Mode::PlpgsqlAssign3 => RawParseMode::PlpgsqlAssign3,
        }
    }

    /// The gram.y token `raw_parser` injects for the mode.
    fn token_name(self) -> Option<&'static str> {
        match self {
            Mode::Default => None,
            Mode::TypeName => Some("MODE_TYPE_NAME"),
            Mode::PlpgsqlExpr => Some("MODE_PLPGSQL_EXPR"),
            Mode::PlpgsqlAssign1 => Some("MODE_PLPGSQL_ASSIGN1"),
            Mode::PlpgsqlAssign2 => Some("MODE_PLPGSQL_ASSIGN2"),
            Mode::PlpgsqlAssign3 => Some("MODE_PLPGSQL_ASSIGN3"),
        }
    }
}

/// Another spelling for one token kind, to exercise other lexer paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Variant {
    /// `IDENT` as `U&"x"`: a `UIDENT`, which the filter decodes.
    Uident,
    /// `IDENT` as `U&"x" UESCAPE '!'`: three scanner tokens, one `IDENT`.
    UidentUescape,
    /// `SCONST` as `U&'s'`: a `USCONST`.
    Usconst,
    /// `SCONST` as `U&'s' UESCAPE '!'`.
    UsconstUescape,
    /// `IDENT` as the quoted identifier `"x"`.
    QuotedIdent,
    /// `NOT_EQUALS` as `!=`.
    BangEquals,
}

impl Variant {
    pub const ALL: [Variant; 6] = [
        Variant::Uident,
        Variant::UidentUescape,
        Variant::Usconst,
        Variant::UsconstUescape,
        Variant::QuotedIdent,
        Variant::BangEquals,
    ];

    /// The token the variant spells.
    fn token_name(self) -> &'static str {
        match self {
            Variant::Uident | Variant::UidentUescape | Variant::QuotedIdent => "IDENT",
            Variant::Usconst | Variant::UsconstUescape => "SCONST",
            Variant::BangEquals => "NOT_EQUALS",
        }
    }

    fn text(self) -> &'static str {
        match self {
            Variant::Uident => "U&\"x\"",
            Variant::UidentUescape => "U&\"x\" UESCAPE '!'",
            Variant::Usconst => "U&'s'",
            Variant::UsconstUescape => "U&'s' UESCAPE '!'",
            Variant::QuotedIdent => "\"x\"",
            Variant::BangEquals => "!=",
        }
    }

    /// Whether the scanner hands the filter a `UIDENT` or `USCONST`, which
    /// makes it look ahead for `UESCAPE`.
    fn unicode(self) -> bool {
        matches!(
            self,
            Variant::Uident | Variant::UidentUescape | Variant::Usconst | Variant::UsconstUescape
        )
    }
}

/// The filter's rewrites, by gram.y token name: the token, what it is
/// rewritten to, and the tokens that trigger the rewrite (parser.c
/// L194-L251).
const LOOKAHEAD: [(&str, &str, &[&str]); 5] = [
    ("FORMAT", "FORMAT_LA", &["JSON"]),
    (
        "NOT",
        "NOT_LA",
        &["BETWEEN", "IN_P", "LIKE", "ILIKE", "SIMILAR"],
    ),
    ("NULLS_P", "NULLS_LA", &["FIRST_P", "LAST_P"]),
    ("WITH", "WITH_LA", &["TIME", "ORDINALITY"]),
    ("WITHOUT", "WITHOUT_LA", &["TIME"]),
];

/// Writes token strings as SQL text.
pub struct Renderer {
    /// Canonical text by terminal kind; `None` for tokens that have none
    /// (the mode tokens, `$end`, `error`, `UMINUS`, ...).
    text: Vec<Option<String>>,
    /// Whether the text is a kwlist.h keyword.
    keyword: Vec<bool>,
    /// The scanner's token for each terminal kind: the `_LA` tokens map to
    /// the keyword the scanner returns, everything else to itself.
    core: Vec<SymbolKind>,
    /// `(token, rewritten, triggers)` of [`LOOKAHEAD`], as kinds.
    lookahead: Vec<(SymbolKind, SymbolKind, Vec<SymbolKind>)>,
    modes: Vec<(SymbolKind, Mode)>,
    uescape: Option<SymbolKind>,
}

impl Renderer {
    pub fn new(a: &Automaton) -> Result<Renderer, String> {
        let ntokens = usize::from(a.ntokens());
        let kind = |name: &str| {
            a.symbol(name)
                .filter(|&k| a.is_terminal(k))
                .ok_or_else(|| format!("gram.y has no token {name}"))
        };
        let mut text: Vec<Option<String>> = vec![None; ntokens];
        let mut keyword = vec![false; ntokens];
        for (word, token) in keywords()? {
            let k = usize::from(kind(token)?);
            text[k] = Some(word.to_owned());
            keyword[k] = true;
        }
        let fixed = [
            ("IDENT", "x"),
            ("ICONST", "1"),
            ("FCONST", "1.5"),
            ("SCONST", "'s'"),
            ("BCONST", "b'1'"),
            ("XCONST", "x'1F'"),
            ("PARAM", "$1"),
            ("Op", "||"),
            ("TYPECAST", "::"),
            ("DOT_DOT", ".."),
            ("COLON_EQUALS", ":="),
            ("EQUALS_GREATER", "=>"),
            ("LESS_EQUALS", "<="),
            ("GREATER_EQUALS", ">="),
            ("NOT_EQUALS", "<>"),
        ];
        for (token, t) in fixed {
            text[usize::from(kind(token)?)] = Some(t.to_owned());
        }
        // Character tokens: Bison names them `'('`.
        for (k, slot) in text.iter_mut().enumerate() {
            let name = a.name(k as SymbolKind);
            if name.len() == 3 && name.starts_with('\'') && name.ends_with('\'') {
                *slot = Some(name[1..2].to_owned());
            }
        }
        let mut core: Vec<SymbolKind> = (0..ntokens as SymbolKind).collect();
        let mut lookahead = Vec::new();
        for (token, rewritten, triggers) in LOOKAHEAD {
            let (token, rewritten) = (kind(token)?, kind(rewritten)?);
            core[usize::from(rewritten)] = token;
            text[usize::from(rewritten)] = text[usize::from(token)].clone();
            keyword[usize::from(rewritten)] = true;
            let triggers = triggers.iter().map(|t| kind(t)).collect::<Result<_, _>>()?;
            lookahead.push((token, rewritten, triggers));
        }
        let mut modes = Vec::new();
        for mode in Mode::ALL {
            if let Some(name) = mode.token_name() {
                modes.push((kind(name)?, mode));
            }
        }
        Ok(Renderer {
            text,
            keyword,
            core,
            lookahead,
            modes,
            uescape: a.symbol("UESCAPE"),
        })
    }

    /// What each terminal costs in a sentence: 1000 for a token, plus 1
    /// for a keyword and 2 for a mode token. The count of tokens comes
    /// first; among sentences of one length, the one with fewer keywords
    /// is cheaper, which keeps `x` where `current_role` or `default` would
    /// do (and actions reject fewer sentences), and the default mode wins
    /// over the others.
    pub fn costs(&self) -> Vec<u32> {
        let mut costs: Vec<u32> = self.keyword.iter().map(|&k| 1000 + u32::from(k)).collect();
        for &(token, _) in &self.modes {
            costs[usize::from(token)] = 1002;
        }
        costs
    }

    /// The canonical text of a terminal, if it has one.
    pub fn text(&self, terminal: SymbolKind) -> Option<&str> {
        self.text.get(usize::from(terminal))?.as_deref()
    }

    /// Splits off a leading mode token.
    pub fn mode<'t>(&self, tokens: &'t [SymbolKind]) -> (Mode, &'t [SymbolKind]) {
        if let Some((&first, rest)) = tokens.split_first() {
            if let Some(&(_, mode)) = self.modes.iter().find(|m| m.0 == first) {
                return (mode, rest);
            }
        }
        (Mode::Default, tokens)
    }

    /// The token `raw_parser` injects before the text in `mode`, if any.
    pub fn mode_token(&self, mode: Mode) -> Option<SymbolKind> {
        self.modes.iter().find(|m| m.1 == mode).map(|m| m.0)
    }

    /// What the filter turns token `cur` into when the scanner's next token
    /// is `next` (both as the scanner returns them).
    fn filtered(&self, cur: SymbolKind, next: SymbolKind) -> SymbolKind {
        for (token, rewritten, triggers) in &self.lookahead {
            if *token == cur {
                return if triggers.contains(&next) {
                    *rewritten
                } else {
                    cur
                };
            }
        }
        cur
    }

    /// Whether the filter gives back exactly `tokens` (after any mode
    /// token) when the scanner returns their canonical spellings, and
    /// the variant `variant` at position `at`, if given.
    pub fn filter_ok(&self, tokens: &[SymbolKind], variant: Option<(usize, Variant)>) -> bool {
        let (_, tokens) = self.mode(tokens);
        for (i, &cur) in tokens.iter().enumerate() {
            let next = tokens.get(i + 1).copied().unwrap_or(0);
            if !self.stays(cur, next) {
                return false;
            }
            let next = self.core.get(usize::from(next)).copied().unwrap_or(0);
            // A UIDENT or USCONST followed by the keyword UESCAPE makes the
            // filter read a third token, which has to be a string (parser.c
            // L253-L309).
            if let Some((at, v)) = variant {
                if at == i && v.unicode() && Some(next) == self.uescape {
                    return false;
                }
            }
        }
        true
    }

    /// [`Self::filter_ok`] at one position: whether `cur` has a text and
    /// the filter gives it back when the token after it is `next` (`$end`,
    /// 0, at the end of the text).
    pub fn stays(&self, cur: SymbolKind, next: SymbolKind) -> bool {
        match (
            self.core.get(usize::from(cur)),
            self.core.get(usize::from(next)),
        ) {
            (Some(&core), Some(&next)) => {
                self.text(cur).is_some() && self.filtered(core, next) == cur
            }
            _ => false,
        }
    }

    /// The SQL text of `tokens` (after any mode token), with `variant`'s
    /// spelling at position `at` (counted after the mode token).
    pub fn render(
        &self,
        tokens: &[SymbolKind],
        variant: Option<(usize, Variant)>,
    ) -> Option<String> {
        let (_, tokens) = self.mode(tokens);
        let mut out = String::new();
        for (i, &t) in tokens.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            match variant {
                Some((at, v)) if at == i => out.push_str(v.text()),
                _ => out.push_str(self.text(t)?),
            }
        }
        Some(out)
    }

    /// Whether the filter can give the parser `next` right after `prev`:
    /// never `NOT_LA` and then anything but its triggers, nor a plain `NOT`
    /// before one of them.
    pub fn can_follow(&self, prev: SymbolKind, next: SymbolKind) -> bool {
        match (
            self.core.get(usize::from(prev)),
            self.core.get(usize::from(next)),
        ) {
            (Some(&p), Some(&n)) => self.filtered(p, n) == prev,
            _ => false,
        }
    }

    /// Every token that makes the filter rewrite the token before it.
    pub fn triggers(&self) -> Vec<SymbolKind> {
        let mut out: Vec<SymbolKind> = self
            .lookahead
            .iter()
            .flat_map(|(_, _, t)| t.iter().copied())
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// For a token only the filter produces (`NOT_LA`, ...), the tokens one
    /// of which must follow it.
    pub fn needs(&self, token: SymbolKind) -> Option<&[SymbolKind]> {
        self.lookahead
            .iter()
            .find(|(_, rewritten, _)| *rewritten == token)
            .map(|(_, _, t)| t.as_slice())
    }

    /// The token kind a variant spells.
    pub fn variant_token(&self, a: &Automaton, v: Variant) -> Option<SymbolKind> {
        a.symbol(v.token_name())
    }
}

/// `(keyword, token name)` for every `PG_KEYWORD` line of kwlist.h.
fn keywords() -> Result<Vec<(&'static str, &'static str)>, String> {
    let mut out = Vec::new();
    for line in KWLIST_H.lines() {
        let Some(args) = line.strip_prefix("PG_KEYWORD(") else {
            continue;
        };
        let mut fields = args.split(',').map(str::trim);
        let word = fields
            .next()
            .and_then(|w| w.strip_prefix('"'))
            .and_then(|w| w.strip_suffix('"'));
        match (word, fields.next()) {
            (Some(word), Some(token)) => out.push((word, token)),
            _ => return Err(format!("kwlist.h: cannot read {line:?}")),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (&'static Automaton, Renderer) {
        let a = crate::sentences::fixture::gram_y();
        let r = Renderer::new(a).unwrap();
        (a, r)
    }

    fn kinds(a: &Automaton, names: &[&str]) -> Vec<SymbolKind> {
        names.iter().map(|n| a.symbol(n).unwrap()).collect()
    }

    #[test]
    fn kwlist_has_every_keyword() {
        let words = keywords().unwrap();
        // kwlist.h at the pin, as pg-lexer's generated table has it (494
        // in PostgreSQL 18, 499 in 19).
        assert_eq!(words.len(), pg_lexer::keywords::all().len());
        assert_eq!(words[0], ("abort", "ABORT_P"));
    }

    #[test]
    fn every_token_of_a_rule_has_text() {
        let (a, r) = setup();
        let modes: Vec<SymbolKind> = r.modes.iter().map(|m| m.0).collect();
        for rule in 2..=a.nrules() {
            for &x in a.rhs(rule) {
                if a.is_terminal(x) && !modes.contains(&x) {
                    assert!(r.text(x).is_some(), "{} has no text", a.name(x));
                }
            }
        }
    }

    #[test]
    fn renders_canonically() {
        let (a, r) = setup();
        let t = kinds(
            a,
            &[
                "SELECT", "IDENT", "TYPECAST", "ABORT_P", "'('", "NOT_LA", "BETWEEN",
            ],
        );
        assert_eq!(
            r.render(&t, None).unwrap(),
            "select x :: abort ( not between"
        );
        assert_eq!(
            r.render(&t, Some((1, Variant::UidentUescape))).unwrap(),
            "select U&\"x\" UESCAPE '!' :: abort ( not between"
        );
        let m = kinds(a, &["MODE_TYPE_NAME", "INT_P"]);
        assert_eq!(r.mode(&m).0, Mode::TypeName);
        assert_eq!(r.render(&m, None).unwrap(), "int");
    }

    #[test]
    fn models_the_lookahead_filter() {
        let (a, r) = setup();
        let ok = |names: &[&str]| r.filter_ok(&kinds(a, names), None);
        assert!(ok(&["NOT_LA", "BETWEEN"]));
        assert!(!ok(&["NOT", "BETWEEN"]));
        assert!(ok(&["NOT", "NOT_LA", "IN_P"]));
        assert!(!ok(&["NOT_LA", "NOT"]));
        assert!(!ok(&["WITH", "TIME"]));
        assert!(ok(&["WITH_LA", "ORDINALITY"]));
        assert!(ok(&["WITHOUT", "ORDINALITY"]));
        assert!(!ok(&["NULLS_LA"]));
        assert!(ok(&["FORMAT_LA", "JSON"]));
        let k = |name: &str| a.symbol(name).unwrap();
        assert!(r.can_follow(k("NOT_LA"), k("IN_P")));
        assert!(!r.can_follow(k("NOT_LA"), k("IDENT")));
        assert!(!r.can_follow(k("NOT_LA"), 0));
        assert!(!r.can_follow(k("WITH"), k("TIME")));
        assert!(r.can_follow(k("WITH"), k("IDENT")));
        assert!(r.can_follow(k("IDENT"), k("TIME")));
        // One position of the check: a token, and the one after it.
        assert!(r.stays(k("NOT_LA"), k("BETWEEN")));
        assert!(!r.stays(k("NOT"), k("BETWEEN")));
        assert!(r.stays(k("NOT"), 0));
        assert!(!r.stays(k("NULLS_LA"), 0));
        assert!(!r.stays(k("MODE_TYPE_NAME"), k("INT_P")));
        // A mode token is injected, not lexed: it has no text of its own.
        assert!(ok(&["MODE_TYPE_NAME", "INT_P"]));
        assert!(!ok(&["INT_P", "MODE_TYPE_NAME"]));
        // A UIDENT before the keyword UESCAPE takes the next string with it.
        let t = kinds(a, &["IDENT", "UESCAPE"]);
        assert!(r.filter_ok(&t, None));
        assert!(!r.filter_ok(&t, Some((0, Variant::Uident))));
        assert!(r.filter_ok(&t, Some((0, Variant::QuotedIdent))));
    }
}
