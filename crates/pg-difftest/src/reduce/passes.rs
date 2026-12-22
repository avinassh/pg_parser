//! The passes of `reduce`, over any test of what a text has to keep.
//!
//! Each pass makes candidates from the current text and keeps the first
//! that is shorter and still passes the test; a pass goes on from there,
//! so it keeps many. [`Reduction::run`] repeats them until a round of all
//! of them keeps none, so the result is 1-minimal with respect to each
//! pass: no single candidate of any pass keeps the difference.
//!
//! | Pass | Candidates |
//! |---|---|
//! | settings | the scanner settings back to PostgreSQL's defaults, all at once, then one at a time (once, first) |
//! | tree | hierarchical delta debugging over the derivation ([`super::tree`]): top down, level by level, for each node, its children's runs cut (the longest first), then the node replaced by the shortest text of its nonterminal, then by each nearest descendant of the same nonterminal (hoisting) |
//! | tokens | runs of the core scanner's tokens cut |
//! | spelling | each identifier, constant, parameter and operator spelled as the shortest of its kind does (`x`, `1`, `'s'`, ...) |
//! | white space | the tokens joined by single spaces, none next to brackets, dots, commas, semicolons and `::`; then each gap so |
//! | characters | runs of characters cut, the longest first, as `cargo fuzz tmin` cuts bytes, but not a run of white space alone |
//!
//! Last, once, the keywords are written in capitals, if the text still
//! keeps the difference so: the shortest texts are written in kwlist.h's
//! small letters, and a golden case reads better in one case.
//!
//! Runs are cut as delta debugging cuts them: for `k` pieces, every run of
//! each length from `k` down to 1 when `k` is at most 12, else of `k`,
//! `k / 2`, `k / 4`, ... 1, from every start, left to right. A run of two
//! is what drops one element of a list with its comma: in
//! `target_list: target_list ',' target_el`, the run `',' target_el` drops
//! the last element, and `target_list ','` every one before it. Except in
//! the character pass, a space takes the place of a cut, or goes around
//! what is put in, where the text on its two sides would run together.
//!
//! The test runs on every candidate, so a pass that cuts wrongly costs
//! time, never a wrong result. Texts that failed are remembered (by hash),
//! and are not tested again.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use pg_grammar_tables::{Active, Grammar, SymbolKind, TokenCode};
use pg_lexer::LexConfig;

use super::tree::{self, Live, Span, Tree};
use crate::sentences::automaton::Automaton;
use crate::sentences::{Mode, Renderer, Yields};

/// Whether a text, under scanner settings, still shows what a reduction
/// keeps.
pub trait Keeps {
    fn keeps(&mut self, sql: &str, config: LexConfig) -> bool;
}

impl<F: FnMut(&str, LexConfig) -> bool> Keeps for F {
    fn keeps(&mut self, sql: &str, config: LexConfig) -> bool {
        self(sql, config)
    }
}

/// The texts that the passes put in place of others.
pub struct Spellings {
    ntokens: SymbolKind,
    /// By nonterminal: the text of its shortest yield, `None` where the
    /// renderer cannot write it. The yields are decision D41's, with
    /// each terminal costing the bytes of its text and a space, not one
    /// token: `x` (an `a_expr`) is shorter than `$1`, and `1` shorter
    /// than `1.5`.
    shortest: Vec<Option<String>>,
    /// By terminal: the shortest text of a token that has a value
    /// (`IDENT`, `ICONST`, ...), `None` for the others.
    value: Vec<Option<String>>,
}

impl Spellings {
    /// gram.y's, for the build's major.
    pub fn gram_y() -> Result<Spellings, String> {
        let a = Automaton::gram_y()?;
        let r = Renderer::new(&a)?;
        let ntokens = a.ntokens();
        // A terminal without a text (the mode tokens, `error`) is never in
        // a shortest yield that can do without it.
        let bytes = (0..ntokens)
            .map(|t| r.text(t).map_or(1 << 12, |text| text.len() as u32 + 1))
            .collect::<Vec<u32>>();
        let y = Yields::compute(&a, &bytes)?;
        let nnts = SymbolKind::try_from(a.nnts()).map_err(|e| e.to_string())?;
        let shortest = (ntokens..ntokens + nnts)
            .map(|nt| {
                let mut tokens = Vec::new();
                y.push(nt, &mut tokens);
                r.render(&tokens, None)
            })
            .collect();
        let mut value = vec![None; usize::from(ntokens)];
        let kinds = [
            ("IDENT", "IDENT"),
            ("UIDENT", "IDENT"),
            ("ICONST", "ICONST"),
            ("FCONST", "FCONST"),
            ("SCONST", "SCONST"),
            ("USCONST", "SCONST"),
            ("BCONST", "BCONST"),
            ("XCONST", "XCONST"),
            ("PARAM", "PARAM"),
            ("Op", "Op"),
        ];
        for (token, like) in kinds {
            let kind = |name: &str| {
                a.symbol(name)
                    .ok_or_else(|| format!("gram.y has no {name}"))
            };
            value[usize::from(kind(token)?)] = r.text(kind(like)?).map(str::to_owned);
        }
        Ok(Spellings {
            ntokens,
            shortest,
            value,
        })
    }

    /// The shortest text of nonterminal `nt`.
    pub fn shortest(&self, nt: SymbolKind) -> Option<&str> {
        let i = usize::from(nt.checked_sub(self.ntokens)?);
        self.shortest.get(i)?.as_deref()
    }

    /// The shortest text of a token of the core scanner's `code`, if it
    /// has a value.
    pub fn value(&self, code: TokenCode) -> Option<&str> {
        self.value
            .get(usize::from(Active::translate(code)))?
            .as_deref()
    }
}

/// A text being reduced, with what it keeps.
pub struct Reduction<'s, K> {
    keeps: K,
    spellings: &'s Spellings,
    mode: Mode,
    pub sql: String,
    pub config: LexConfig,
    /// How many candidates were tested.
    pub tests: usize,
    /// The hashes of the candidates that failed.
    failed: HashSet<u64>,
}

impl<'s, K: Keeps> Reduction<'s, K> {
    /// A reduction of `sql`, in `mode` and under `config`, which `keeps`
    /// must pass.
    pub fn new(
        keeps: K,
        spellings: &'s Spellings,
        sql: String,
        config: LexConfig,
        mode: Mode,
    ) -> Self {
        Reduction {
            keeps,
            spellings,
            mode,
            sql,
            config,
            tests: 0,
            failed: HashSet::new(),
        }
    }

    /// The test, to judge the result with.
    pub fn into_keeps(self) -> K {
        self.keeps
    }

    /// Run every pass until a round of them changes nothing; `round` hears
    /// of each round, with the text's length after it.
    pub fn run(&mut self, mut round: impl FnMut(usize, &Self)) {
        self.settings();
        for n in 1.. {
            let before = self.sql.len();
            self.tree();
            self.tokens();
            self.spelling();
            self.white_space();
            self.characters();
            round(n, self);
            if self.sql.len() >= before {
                break;
            }
        }
        self.capitals();
    }

    /// Test `sql` under `config`; keep both if it passes.
    fn test(&mut self, sql: String, config: LexConfig) -> bool {
        let mut hasher = DefaultHasher::new();
        (
            sql.as_str(),
            config.standard_conforming_strings,
            config.backslash_quote as u8,
            config.escape_string_warning,
        )
            .hash(&mut hasher);
        let key = hasher.finish();
        if self.failed.contains(&key) {
            return false;
        }
        self.tests += 1;
        if self.keeps.keeps(&sql, config) {
            self.sql = sql;
            self.config = config;
            true
        } else {
            self.failed.insert(key);
            false
        }
    }

    /// Test a candidate text, if it is shorter.
    fn shorter(&mut self, sql: String) -> bool {
        sql.len() < self.sql.len() && self.test(sql, self.config)
    }

    /// Put `with` in place of the bytes `cut` (spaced, [`spliced`]); if
    /// that keeps the difference, update `live`.
    fn splice(&mut self, live: &mut Live, cut: Span, with: &str) -> bool {
        let old = self.sql.len();
        let candidate = spliced(&self.sql, cut, with);
        let len = candidate.len() + cut.len() - old;
        if !self.shorter(candidate) {
            return false;
        }
        live.replaced(cut, len);
        true
    }

    /// The scanner settings back to PostgreSQL's defaults: all of them,
    /// else each.
    fn settings(&mut self) -> bool {
        let default = LexConfig::default();
        if self.config == default {
            return false;
        }
        if self.test(self.sql.clone(), default) {
            return true;
        }
        let mut any = false;
        for setting in 0..3 {
            let mut config = self.config;
            match setting {
                0 => config.standard_conforming_strings = default.standard_conforming_strings,
                1 => config.backslash_quote = default.backslash_quote,
                _ => config.escape_string_warning = default.escape_string_warning,
            }
            if config != self.config {
                any |= self.test(self.sql.clone(), config);
            }
        }
        any
    }

    /// Hierarchical delta debugging over the derivation.
    fn tree(&mut self) -> bool {
        let tree = Tree::of(&self.sql, self.config, self.mode);
        let nnodes = tree.nodes.len();
        let mut live = Live::new(tree.items.clone());
        let mut children: Vec<Vec<usize>> = tree.nodes.iter().map(|n| n.children.clone()).collect();
        let mut top = tree.top.clone();
        let mut any = self.cut_runs(&mut live, &mut top);
        let usable = |live: &Live, n: usize| live.alive[n] && !live.spans[n].is_empty();
        for n in tree.levels() {
            if !usable(&live, n) {
                continue;
            }
            any |= self.cut_runs(&mut live, &mut children[n]);
            if !usable(&live, n) {
                continue;
            }
            let symbol = tree.nodes[n].symbol;
            if let Some(shortest) = self.spellings.shortest(symbol) {
                let span = live.spans[n];
                if shortest.len() < span.len() && self.splice(&mut live, span, shortest) {
                    any = true;
                    continue;
                }
            }
            // Hoisting: the nearest descendants of the same nonterminal,
            // the shortest first.
            let mut nearest = Vec::new();
            let mut work: Vec<usize> = children[n]
                .iter()
                .copied()
                .filter(|&c| c < nnodes)
                .collect();
            while let Some(c) = work.pop() {
                if !live.alive[c] {
                    continue;
                }
                if tree.nodes[c].symbol == symbol {
                    if !live.spans[c].is_empty() {
                        nearest.push(c);
                    }
                    continue;
                }
                work.extend(children[c].iter().copied().filter(|&k| k < nnodes));
            }
            nearest.sort_by_key(|&c| (live.spans[c].len(), live.spans[c].start));
            for d in nearest {
                if self.hoist(&mut live, n, d) {
                    any = true;
                    break;
                }
            }
        }
        any
    }

    /// Put node `d`'s text in place of its ancestor `n`'s.
    fn hoist(&mut self, live: &mut Live, n: usize, d: usize) -> bool {
        let (outer, inner) = (live.spans[n], live.spans[d]);
        let after = Span {
            start: inner.end,
            end: outer.end,
        };
        let before = Span {
            start: outer.start,
            end: inner.start,
        };
        // The cut after the descendant first, so that the one before it
        // keeps its offsets.
        let mut sql = self.sql.clone();
        let mut lens = [0; 2];
        for (cut, len) in [after, before].into_iter().zip(&mut lens) {
            if !cut.is_empty() {
                let old = sql.len();
                sql = spliced(&sql, cut, "");
                *len = sql.len() + cut.len() - old;
            }
        }
        if !self.shorter(sql) {
            return false;
        }
        for (cut, len) in [after, before].into_iter().zip(lens) {
            if !cut.is_empty() {
                live.replaced(cut, len);
            }
        }
        true
    }

    /// Cut runs of `pieces`, items of `live`, left to right (module docs).
    fn cut_runs(&mut self, live: &mut Live, pieces: &mut Vec<usize>) -> bool {
        pieces.retain(|&i| live.alive[i] && !live.spans[i].is_empty());
        let mut any = false;
        for len in lengths(pieces.len()) {
            let mut i = 0;
            while i + len <= pieces.len() {
                let cut = Span {
                    start: live.spans[pieces[i]].start,
                    end: live.spans[pieces[i + len - 1]].end,
                };
                if self.splice(live, cut, "") {
                    any = true;
                    pieces.retain(|&i| live.alive[i] && !live.spans[i].is_empty());
                } else {
                    i += 1;
                }
            }
        }
        any
    }

    /// Runs of the core scanner's tokens, and the text it cannot read.
    fn tokens(&mut self) -> bool {
        let tokens = tree::tokens(&self.sql, self.config);
        let mut spans: Vec<Span> = tokens.list.iter().map(|t| t.span).collect();
        spans.extend(tokens.unread);
        let mut pieces: Vec<usize> = (0..spans.len()).collect();
        self.cut_runs(&mut Live::new(spans), &mut pieces)
    }

    /// Each token that has a value, spelled as the shortest of its kind.
    fn spelling(&mut self) -> bool {
        let tokens = tree::tokens(&self.sql, self.config);
        let mut live = Live::new(tokens.list.iter().map(|t| t.span).collect());
        let mut any = false;
        for (i, token) in tokens.list.iter().enumerate() {
            let span = live.spans[i];
            if let Some(text) = self.spellings.value(token.code) {
                if live.alive[i] && text.len() < span.len() {
                    any |= self.splice(&mut live, span, text);
                }
            }
        }
        any
    }

    /// The tokens joined as [`separator`] joins them, all at once, then
    /// with single spaces, then gap by gap from the right.
    fn white_space(&mut self) -> bool {
        let tokens = tree::tokens(&self.sql, self.config);
        let mut pieces: Vec<(Span, Option<TokenCode>)> =
            tokens.list.iter().map(|t| (t.span, Some(t.code))).collect();
        pieces.extend(tokens.unread.map(|span| (span, None)));
        let join = |sql: &str, spaced: bool| {
            let mut out = String::new();
            for (i, &(span, code)) in pieces.iter().enumerate() {
                if let Some(&(_, before)) = i.checked_sub(1).and_then(|i| pieces.get(i)) {
                    out.push_str(if spaced { " " } else { separator(before, code) });
                }
                out.push_str(&sql[span.start..span.end]);
            }
            out
        };
        let canonical = join(&self.sql, false);
        if self.shorter(canonical) {
            return true;
        }
        let spaced = join(&self.sql, true);
        if self.shorter(spaced) {
            return true;
        }
        let mut any = false;
        for i in (0..=pieces.len()).rev() {
            let before = i.checked_sub(1).and_then(|i| pieces.get(i));
            let after = pieces.get(i);
            let gap = Span {
                start: before.map_or(0, |b| b.0.end),
                end: after.map_or(self.sql.len(), |a| a.0.start),
            };
            let want = match (before, after) {
                (Some(&(_, b)), Some(&(_, a))) => separator(b, a),
                _ => "",
            };
            if want.len() < gap.len() {
                let candidate = format!("{}{want}{}", &self.sql[..gap.start], &self.sql[gap.end..]);
                any |= self.shorter(candidate);
            }
        }
        any
    }

    /// Runs of characters, the longest first.
    fn characters(&mut self) -> bool {
        let mut any = false;
        let mut len = self.sql.len() / 2;
        while len > 0 {
            let mut i = 0;
            while i < self.sql.len() {
                let mut end = i + len;
                if end > self.sql.len() {
                    break;
                }
                while !self.sql.is_char_boundary(end) {
                    end += 1;
                }
                let blank = self.sql[i..end].chars().all(char::is_whitespace);
                let candidate = format!("{}{}", &self.sql[..i], &self.sql[end..]);
                if !blank && self.shorter(candidate) {
                    any = true;
                } else {
                    i += 1;
                    while i < self.sql.len() && !self.sql.is_char_boundary(i) {
                        i += 1;
                    }
                }
            }
            len /= 2;
        }
        any
    }
}

impl<K: Keeps> Reduction<'_, K> {
    /// The keywords in capitals (module docs).
    fn capitals(&mut self) -> bool {
        let tokens = tree::tokens(&self.sql, self.config);
        let mut sql = self.sql.clone();
        for token in tokens.list.iter().filter(|t| t.keyword) {
            let span = token.span;
            sql.replace_range(
                span.start..span.end,
                &self.sql[span.start..span.end].to_ascii_uppercase(),
            );
        }
        sql != self.sql && self.test(sql, self.config)
    }
}

/// The lengths of the runs to cut from `k` pieces (module docs).
fn lengths(k: usize) -> Vec<usize> {
    if k <= 12 {
        return (1..=k).rev().collect();
    }
    let mut out = Vec::new();
    let mut len = k;
    while len > 0 {
        out.push(len);
        len /= 2;
    }
    out
}

/// What goes between two tokens in the canonical text: nothing after an
/// opening bracket or a dot or `::`, nor before a closing bracket, a
/// comma, a semicolon, a dot, `::`, or `(` after an identifier (a call);
/// else one space. `None` is the text that the scanner cannot read.
fn separator(before: Option<TokenCode>, after: Option<TokenCode>) -> &'static str {
    use pg_grammar_tables::active::tok;
    let code = |c: u8| Some(TokenCode::from(c));
    let tight_after = [code(b'('), code(b'['), code(b'.'), Some(tok::TYPECAST)];
    let tight_before = [
        code(b')'),
        code(b']'),
        code(b','),
        code(b';'),
        code(b'.'),
        Some(tok::TYPECAST),
    ];
    let call = before == Some(tok::IDENT) && after == code(b'(');
    if before.is_some()
        && after.is_some()
        && (tight_after.contains(&before) || tight_before.contains(&after) || call)
    {
        ""
    } else {
        " "
    }
}

/// `sql` with `with` in place of the bytes `cut`, and a space on a side
/// where the text would otherwise run together into another token.
pub fn spliced(sql: &str, cut: Span, with: &str) -> String {
    let (head, tail) = (&sql[..cut.start], &sql[cut.end..]);
    let mut out = String::with_capacity(head.len() + with.len() + tail.len() + 2);
    out.push_str(head);
    let left = head.chars().next_back();
    let right = tail.chars().next();
    if with.is_empty() {
        if joins(left, right) {
            out.push(' ');
        }
    } else {
        if joins(left, with.chars().next()) {
            out.push(' ');
        }
        out.push_str(with);
        if joins(with.chars().next_back(), right) {
            out.push(' ');
        }
    }
    out.push_str(tail);
    out
}

/// Whether two characters side by side could belong to one token: both
/// of a word (letters, digits, `_`, `$`, any non-ASCII), both of an
/// operator, a quote after a word or a quote (`E'x'`, `'a''b'`), or
/// digits and dots (`1.5`).
fn joins(left: Option<char>, right: Option<char>) -> bool {
    let (Some(l), Some(r)) = (left, right) else {
        return false;
    };
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$' || !c.is_ascii();
    let op = |c: char| "+-*/<>=~!@#%^&|`?:".contains(c);
    let quote = |c: char| c == '\'' || c == '"';
    let number = |c: char| c.is_ascii_digit() || c == '.';
    (word(l) && word(r))
        || (op(l) && op(r))
        || (quote(r) && (word(l) || quote(l)))
        || (number(l) && number(r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pg_lexer::BackslashQuote;

    fn spellings() -> &'static Spellings {
        use std::sync::OnceLock;
        static S: OnceLock<Spellings> = OnceLock::new();
        S.get_or_init(|| Spellings::gram_y().expect("gram.y"))
    }

    /// Reduce `sql` in the default mode with `keeps`.
    fn reduce(sql: &str, keeps: impl FnMut(&str, LexConfig) -> bool) -> String {
        reduce_in(sql, Mode::Default, LexConfig::default(), keeps).0
    }

    fn reduce_in(
        sql: &str,
        mode: Mode,
        config: LexConfig,
        keeps: impl FnMut(&str, LexConfig) -> bool,
    ) -> (String, LexConfig) {
        let mut r = Reduction::new(keeps, spellings(), sql.to_owned(), config, mode);
        r.run(|_, _| {});
        (r.sql, r.config)
    }

    /// `Parser::parse`'s tree, as node text, if it accepts.
    fn tree_text(sql: &str, mode: Mode, config: LexConfig) -> Option<String> {
        let options = pg_parser::ParseOptions {
            mode: mode.parse_mode(),
            lex: config,
        };
        let out = pg_parser::Parser::new().parse(sql, &options).ok()?;
        Some(pg_node_text::list_to_string(&out.ast, out.stmts))
    }

    /// `Parser::parse`'s error message, if it rejects.
    fn error(sql: &str, config: LexConfig) -> Option<String> {
        let options = pg_parser::ParseOptions {
            mode: pg_parser::RawParseMode::Default,
            lex: config,
        };
        pg_parser::Parser::new()
            .parse(sql, &options)
            .err()
            .map(|f| f.error.message.to_string())
    }

    #[test]
    fn a_tree_keeps_only_what_the_test_needs() {
        let sql = "SELECT a, b + 1 AS c, CASE WHEN x > 1 THEN 'big' ELSE 'small' END \
                   FROM t WHERE d IN (1, 2, 3) ORDER BY 1; SELECT 2";
        let keeps = |sql: &str, config| {
            tree_text(sql, Mode::Default, config).is_some_and(|t| t.contains("{CASEEXPR"))
        };
        assert!(keeps(sql, LexConfig::default()));
        let reduced = reduce(sql, keeps);
        assert_eq!(reduced, "SELECT CASE WHEN 1 THEN 1 END");
    }

    #[test]
    fn hoisting_takes_out_nested_brackets() {
        let sql = "SELECT ((((((1 + 2) * 3)))))";
        let keeps = |sql: &str, config| {
            tree_text(sql, Mode::Default, config).is_some_and(|t| t.contains(":name (\"*\")"))
        };
        assert!(keeps(sql, LexConfig::default()));
        assert_eq!(reduce(sql, keeps), "SELECT 1 * 3");
    }

    #[test]
    fn an_error_keeps_its_token() {
        let sql = "SELECT a, b FROM t WHERE c = 1 GROUP BY FROM x";
        let keeps = |sql: &str, config| {
            error(sql, config).as_deref() == Some("syntax error at or near \"FROM\"")
        };
        assert!(keeps(sql, LexConfig::default()));
        assert_eq!(reduce(sql, keeps), "FROM");
    }

    #[test]
    fn characters_go_from_inside_a_token() {
        let sql = "SELECT 1, 'abc\\x' || 'it''s";
        let keeps = |sql: &str, config| {
            error(sql, config).as_deref()
                == Some("unterminated quoted string at or near \"'it''s\"")
                || error(sql, config).is_some_and(|e| e.starts_with("unterminated quoted string"))
        };
        assert!(keeps(sql, LexConfig::default()));
        assert_eq!(reduce(sql, keeps), "'");
    }

    #[test]
    fn settings_go_back_to_the_defaults() {
        let off = LexConfig {
            backslash_quote: BackslashQuote::Off,
            ..LexConfig::default()
        };
        // Any statement with a constant keeps it, whatever the settings.
        let keeps = |sql: &str, config| {
            tree_text(sql, Mode::Default, config).is_some_and(|t| t.contains("{A_CONST"))
        };
        let (sql, config) = reduce_in("SELECT 42, 'x'", Mode::Default, off, keeps);
        assert_eq!((sql.as_str(), config), ("SELECT 1", LexConfig::default()));
        // A test that needs the setting keeps it.
        let keeps = |sql: &str, config: LexConfig| {
            config.backslash_quote == BackslashQuote::Off
                && tree_text(sql, Mode::Default, config).is_some()
        };
        let (_, config) = reduce_in("SELECT 1", Mode::Default, off, keeps);
        assert_eq!(config, off);
    }

    #[test]
    fn other_modes_reduce_in_their_mode() {
        let keeps = |sql: &str, config| {
            tree_text(sql, Mode::TypeName, config).is_some_and(|t| t.contains(":arrayBounds (3)"))
        };
        assert!(keeps("pg_catalog.numeric(10, 2)[3]", LexConfig::default()));
        let (sql, _) = reduce_in(
            "pg_catalog.numeric(10, 2)[3]",
            Mode::TypeName,
            LexConfig::default(),
            keeps,
        );
        assert_eq!(sql, "x[3]");
    }

    #[test]
    fn splices_keep_tokens_apart() {
        let s = |start, end| Span { start, end };
        assert_eq!(spliced("a+b", s(1, 2), ""), "a b");
        assert_eq!(spliced("f(x)", s(2, 3), ""), "f()");
        assert_eq!(spliced("1 + 2", s(1, 4), ""), "1 2");
        assert_eq!(spliced("E'x' 'y'", s(4, 8), ""), "E'x'");
        assert_eq!(spliced("x=y", s(2, 3), "1"), "x=1");
        assert_eq!(spliced("1<=>2", s(2, 3), ""), "1< >2");
        assert_eq!(spliced("SELECT(x)", s(6, 9), "1"), "SELECT 1");
    }

    #[test]
    fn runs_from_long_to_short() {
        assert_eq!(lengths(3), [3, 2, 1]);
        assert_eq!(lengths(0), [0usize; 0]);
        assert_eq!(lengths(40), [40, 20, 10, 5, 2, 1]);
    }

    #[test]
    fn the_separator_is_canonical() {
        use pg_grammar_tables::active::tok;
        let c = |b: u8| Some(TokenCode::from(b));
        assert_eq!(separator(Some(tok::IDENT), c(b'(')), "");
        assert_eq!(separator(Some(tok::IN_P), c(b'(')), " ");
        assert_eq!(separator(c(b'('), Some(tok::ICONST)), "");
        assert_eq!(separator(Some(tok::ICONST), c(b',')), "");
        assert_eq!(separator(c(b','), Some(tok::ICONST)), " ");
        assert_eq!(separator(Some(tok::IDENT), Some(tok::TYPECAST)), "");
        assert_eq!(separator(Some(tok::ICONST), None), " ");
    }
}
