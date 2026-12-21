//! The error sites of the parser's C, for `sites.rs`: every call of
//! `ereport`, `elog`, `yyerror`, `parser_yyerror` and `scanner_yyerror`
//! in gram.y, scan.l and parser.c, and in the helper functions of other
//! files whose errors the port reproduces ([`SOURCES`]; decision D65).
//!
//! The files are read with a small C tokenizer that skips comments,
//! string and character literals and preprocessor lines, and counts
//! braces. A call is one of those names followed by `(` inside braces,
//! which leaves out `#define yyerror(msg) ...`, prototypes and
//! `scanner_yyerror`'s own definition. A Bison or flex pattern can hold an
//! unmatched quote (`quote '`), so a literal never runs past its line.
//!
//! A site is named by its file's base name and the line of the called
//! name, which is what elog.c records in `ErrorData` (`filename`,
//! `lineno`) for a call whose arguments span lines, as GCC expands
//! `__LINE__` there. [`render`] writes a constant per site, `L<line>` in
//! a module per file, whose value is the site's index in `SITES`: a
//! `pg_lexer::Site` is two bytes.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;

use crate::pin::Pin;

/// A vendored file the site table reads.
pub struct Source {
    /// Relative to `vendor/postgres/<feature>/`.
    pub rel: &'static str,
    /// The base name, as elog.c reports `__FILE__`.
    pub name: &'static str,
    /// The functions whose sites count, or `None` for every site.
    pub functions: Option<&'static [&'static str]>,
}

/// gram.y, scan.l and parser.c whole, and the functions of other files
/// whose errors the port raises: `truncate_identifier`, whose NOTICE the
/// lexer raises for a long identifier; `report_invalid_encoding_int`,
/// which raises 22021 for every invalid byte sequence, from a literal or
/// from an error position inside a character; mcxt.c's two allocation
/// failures, for input over 1 GB (decision D25), a full string heap
/// (D33) and a list of 2^26 cells; `pvsnprintf` and `enlargeStringInfo`,
/// whose errors replace a message, detail or hint too long for elog.c to
/// build (decision D80); and `defGetInt32` and `NameListToString`, which
/// actions call and whose errors SQL cannot reach.
pub const SOURCES: &[Source] = &[
    Source {
        rel: "src/backend/parser/gram.y",
        name: "gram.y",
        functions: None,
    },
    Source {
        rel: "src/backend/parser/scan.l",
        name: "scan.l",
        functions: None,
    },
    Source {
        rel: "src/backend/parser/parser.c",
        name: "parser.c",
        functions: None,
    },
    Source {
        rel: "src/backend/parser/scansup.c",
        name: "scansup.c",
        functions: Some(&["truncate_identifier"]),
    },
    Source {
        rel: "src/backend/utils/mb/mbutils.c",
        name: "mbutils.c",
        functions: Some(&["report_invalid_encoding_int"]),
    },
    Source {
        rel: "src/backend/utils/mmgr/mcxt.c",
        name: "mcxt.c",
        functions: Some(&["MemoryContextAllocationFailure", "MemoryContextSizeFailure"]),
    },
    Source {
        rel: "src/common/psprintf.c",
        name: "psprintf.c",
        functions: Some(&["pvsnprintf"]),
    },
    Source {
        rel: "src/common/stringinfo.c",
        name: "stringinfo.c",
        functions: Some(&["enlargeStringInfo"]),
    },
    Source {
        rel: "src/backend/commands/define.c",
        name: "define.c",
        functions: Some(&["defGetInt32"]),
    },
    Source {
        rel: "src/backend/catalog/namespace.c",
        name: "namespace.c",
        functions: Some(&["NameListToString"]),
    },
];

/// How a site reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ereport,
    Elog,
    /// `yyerror`, `parser_yyerror` or `scanner_yyerror`: an ERROR through
    /// `scanner_yyerror`'s two `ereport`s.
    Yyerror,
}

/// One call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub file: &'static str,
    /// The line of the called name.
    pub line: u32,
    pub kind: Kind,
    /// `ERROR`, `WARNING`, `NOTICE`, ...; `ERROR` for [`Kind::Yyerror`].
    pub level: String,
    /// The C function, gram.y rule or flex pattern the call is in.
    pub context: String,
    /// The format string of `errmsg` (or of `elog`, or the message of a
    /// yyerror-style call), adjacent literals joined and escapes read;
    /// `None` when the argument is not a literal (`base_yyerror`'s `msg`).
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Ident(String),
    Str(String),
    Char,
    Punct(char),
    /// `%%` alone on a line: the next section of a Bison or flex file.
    Section,
}

#[derive(Clone, Debug)]
struct Token {
    tok: Tok,
    line: u32,
}

/// The tokens of `text`, without comments, preprocessor lines and the
/// `%{` and `%}` lines of Bison and flex.
fn tokenize(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut in_comment = false;
    let mut continued_directive = false;
    for (n, line) in text.lines().enumerate() {
        let line_no = u32::try_from(n + 1).unwrap_or(u32::MAX);
        let trimmed = line.trim();
        if continued_directive {
            continued_directive = line.ends_with('\\');
            continue;
        }
        if !in_comment {
            if trimmed.starts_with('#') {
                continued_directive = line.ends_with('\\');
                continue;
            }
            if trimmed == "%{" || trimmed == "%}" {
                continue;
            }
            if trimmed == "%%" {
                out.push(Token {
                    tok: Tok::Section,
                    line: line_no,
                });
                continue;
            }
        }
        let b = line.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if in_comment {
                if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    in_comment = false;
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            let c = b[i];
            match c {
                b'/' if b.get(i + 1) == Some(&b'*') => {
                    in_comment = true;
                    i += 2;
                }
                b'/' if b.get(i + 1) == Some(&b'/') => break,
                b'"' | b'\'' => {
                    let start = i + 1;
                    let mut j = start;
                    let mut closed = false;
                    while j < b.len() {
                        if b[j] == b'\\' {
                            j += 2;
                        } else if b[j] == c {
                            closed = true;
                            break;
                        } else {
                            j += 1;
                        }
                    }
                    if !closed {
                        break;
                    }
                    let tok = if c == b'"' {
                        Tok::Str(line[start..j].to_owned())
                    } else {
                        Tok::Char
                    };
                    out.push(Token { tok, line: line_no });
                    i = j + 1;
                }
                c if c.is_ascii_alphabetic() || c == b'_' => {
                    let start = i;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                        i += 1;
                    }
                    out.push(Token {
                        tok: Tok::Ident(line[start..i].to_owned()),
                        line: line_no,
                    });
                }
                c if c.is_ascii_digit() => {
                    while i < b.len()
                        && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.')
                    {
                        i += 1;
                    }
                }
                c if c.is_ascii_whitespace() => i += 1,
                c => {
                    out.push(Token {
                        tok: Tok::Punct(char::from(c)),
                        line: line_no,
                    });
                    i += 1;
                }
            }
        }
    }
    out
}

/// The kind of a call to `name`, if it reports an error.
fn kind_of(name: &str) -> Option<Kind> {
    match name {
        "ereport" => Some(Kind::Ereport),
        "elog" => Some(Kind::Elog),
        "yyerror" | "parser_yyerror" | "scanner_yyerror" => Some(Kind::Yyerror),
        _ => None,
    }
}

/// The adjacent string literals from `toks[i]` on, joined.
fn literals(toks: &[Token], mut i: usize) -> Option<String> {
    let mut s = String::new();
    let mut any = false;
    while let Some(Tok::Str(part)) = toks.get(i).map(|t| &t.tok) {
        s.push_str(part);
        any = true;
        i += 1;
    }
    any.then_some(s)
}

/// The index of the `)` that closes the `(` at `open`.
fn closing(toks: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (k, t) in toks.iter().enumerate().skip(open) {
        match t.tok {
            Tok::Punct('(') => depth += 1,
            Tok::Punct(')') => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// The level and message of the call whose `(` is at `open`.
fn level_and_message(
    kind: Kind,
    toks: &[Token],
    open: usize,
) -> Result<(String, Option<String>), String> {
    let close = closing(toks, open).ok_or("a call without its `)`")?;
    let args = &toks[open + 1..close];
    let first_ident = || match args.first().map(|t| &t.tok) {
        Some(Tok::Ident(level)) => Ok(level.clone()),
        _ => Err("a call whose first argument is not a name".to_owned()),
    };
    match kind {
        Kind::Ereport => {
            let level = first_ident()?;
            let at = args
                .windows(2)
                .position(|w| {
                    matches!(&w[0].tok, Tok::Ident(f)
                        if f == "errmsg" || f == "errmsg_internal" || f == "errmsg_plural")
                        && w[1].tok == Tok::Punct('(')
                })
                .ok_or("an ereport without errmsg")?;
            let message = literals(args, at + 2).ok_or("errmsg without a literal")?;
            Ok((level, Some(unescape(&message)?)))
        }
        Kind::Elog => {
            let level = first_ident()?;
            let comma = args
                .iter()
                .position(|t| t.tok == Tok::Punct(','))
                .ok_or("an elog with one argument")?;
            let message = literals(args, comma + 1).ok_or("elog without a literal")?;
            Ok((level, Some(unescape(&message)?)))
        }
        Kind::Yyerror => {
            let message = match literals(args, 0) {
                Some(message) => Some(unescape(&message)?),
                None => {
                    first_ident()?;
                    None
                }
            };
            Ok(("ERROR".to_owned(), message))
        }
    }
}

/// A C string literal's text, its escapes read.
fn unescape(literal: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut chars = literal.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match chars.next() {
            Some('"') => '"',
            Some('\'') => '\'',
            Some('\\') => '\\',
            Some('n') => '\n',
            Some('t') => '\t',
            other => return Err(format!("an escape this reader does not know: \\{other:?}")),
        });
    }
    Ok(out)
}

/// Every call of [`kind_of`]'s names in one file, in line order.
pub fn sites_of(source: &Source, text: &str) -> Result<Vec<Site>, String> {
    let lines: Vec<&str> = text.lines().collect();
    let bison_or_flex = source.name.ends_with(".y") || source.name.ends_with(".l");
    let flex = source.name.ends_with(".l");
    let toks = tokenize(text);
    let mut sites = Vec::new();
    let mut depth = 0usize;
    let mut section = 0;
    let mut context = String::new();
    // The last name followed by `(` at depth 0: a function being defined.
    let mut function = String::new();
    // The last gram.y rule name.
    let mut rule = String::new();
    // The start conditions of a flex scope, `<xc>{` ... `}`, whose rules
    // sit one level deeper.
    let mut scope = String::new();
    for (i, t) in toks.iter().enumerate() {
        let next = toks.get(i + 1).map(|t| &t.tok);
        match &t.tok {
            Tok::Section => section += 1,
            Tok::Punct('{') => {
                let line = lines
                    .get(t.line as usize - 1)
                    .copied()
                    .unwrap_or_default()
                    .trim();
                let base = usize::from(!scope.is_empty());
                if flex
                    && section == 1
                    && depth == 0
                    && line.starts_with('<')
                    && line.ends_with('{')
                    && !line.contains(char::is_whitespace)
                {
                    line.trim_end_matches('{').clone_into(&mut scope);
                } else if depth == base {
                    let after_paren = i > 0 && toks[i - 1].tok == Tok::Punct(')');
                    context = if bison_or_flex && section == 1 {
                        if flex {
                            // The flex pattern that starts the line.
                            let pattern = line.split_whitespace().next().unwrap_or_default();
                            format!("{scope}{pattern}")
                        } else {
                            rule.clone()
                        }
                    } else if after_paren {
                        function.clone()
                    } else {
                        String::new()
                    };
                }
                depth += 1;
            }
            Tok::Punct('}') => {
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| format!("{} L{}: unbalanced `}}`", source.name, t.line))?;
                if depth == 0 {
                    scope.clear();
                }
            }
            Tok::Ident(name) if depth == 0 => {
                if next == Some(&Tok::Punct('(')) {
                    function = name.clone();
                } else if bison_or_flex && !flex && section == 1 && next == Some(&Tok::Punct(':')) {
                    rule = name.clone();
                }
            }
            Tok::Ident(name) => {
                let Some(kind) = kind_of(name) else { continue };
                if next != Some(&Tok::Punct('(')) {
                    continue;
                }
                let (level, message) = level_and_message(kind, &toks, i + 1)
                    .map_err(|e| format!("{} L{}: {e}", source.name, t.line))?;
                if source
                    .functions
                    .is_some_and(|only| !only.contains(&context.as_str()))
                {
                    continue;
                }
                sites.push(Site {
                    file: source.name,
                    line: t.line,
                    kind,
                    level,
                    context: context.clone(),
                    message,
                });
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err(format!("{}: unbalanced braces", source.name));
    }
    if let Some(only) = source.functions {
        for f in only {
            if !sites.iter().any(|s| s.context == *f) {
                return Err(format!("{}: no site in {f}", source.name));
            }
        }
    }
    Ok(sites)
}

/// `gram.y` → `gram_y`: the module of a file's constants.
pub fn module_of(file: &str) -> String {
    file.replace('.', "_")
}

/// `text` as a Markdown code span, fenced with more backticks than it
/// holds in a row.
fn code_span(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest + 1);
    if longest > 0 {
        format!("{fence} {text} {fence}")
    } else {
        format!("{fence}{text}{fence}")
    }
}

impl Site {
    fn call(&self) -> String {
        match self.kind {
            Kind::Ereport => format!("ereport({})", self.level),
            Kind::Elog => format!("elog({})", self.level),
            Kind::Yyerror => "yyerror".to_owned(),
        }
    }
}

/// The name of each site's constant, in the order of `sites` (decision
/// D74). Code names a site by its constant, so a name must not change from
/// one major to the next while the call stays: every major names a site
/// by its line in the oldest major of `pins.tsv` (`oldest` is that
/// major's sites, or `None` when `sites` are its own). A site is the same
/// call in both when its file, kind, level, context and message are, and
/// it is that call's n-th in both. A call that the oldest major does not
/// have is named by its own line and its major, `L19897_PG19`.
pub fn names(sites: &[Site], oldest: Option<&[Site]>, feature: &str) -> Vec<String> {
    let Some(oldest) = oldest else {
        return sites.iter().map(|x| format!("L{}", x.line)).collect();
    };
    let mut lines: HashMap<String, VecDeque<u32>> = HashMap::new();
    for x in oldest {
        lines.entry(key(x)).or_default().push_back(x.line);
    }
    let suffix = feature.to_ascii_uppercase();
    sites
        .iter()
        .map(
            |x| match lines.get_mut(&key(x)).and_then(VecDeque::pop_front) {
                Some(line) => format!("L{line}"),
                None => format!("L{}_{suffix}", x.line),
            },
        )
        .collect()
}

/// What makes two sites, in two majors or two releases, the same call
/// when it is also the n-th such call in both: file, kind, level, context
/// and message ([`names`]).
pub fn key(x: &Site) -> String {
    format!(
        "{}\0{:?}\0{}\0{}\0{:?}",
        x.file, x.kind, x.level, x.context, x.message
    )
}

/// The text of `sites.rs`: a module of constants per file of [`SOURCES`],
/// then `SITES`.
pub fn render(pin: &Pin, sites: &[Site], names: &[String]) -> Result<String, String> {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "// @generated by `cargo xtask gen-errors --pg {}` from PostgreSQL {} ({}).\n\
         // Do not edit; change xtask/src/gen_errors/sites.rs and run it again.\n\
         //\n\
         // Every call of ereport, elog, yyerror, parser_yyerror or scanner_yyerror\n\
         // in gram.y, scan.l and parser.c, and in the functions of other files\n\
         // whose errors the port raises. A site is the file's base name and the\n\
         // line of the called name, as elog.c records them in ErrorData.",
        pin.feature.trim_start_matches("pg"),
        pin.tag,
        pin.commit
    );
    if names.len() != sites.len() {
        return Err(format!("{} names for {} sites", names.len(), sites.len()));
    }
    if sites
        .iter()
        .zip(names)
        .any(|(x, name)| *name != format!("L{}", x.line))
    {
        s.push_str(
            "//\n\
             // A constant is named by the line of the same call in the oldest major\n\
             // of pins.tsv, so that code names a site once for every major; a call\n\
             // that major does not have is named by its own line and its major.\n",
        );
    }
    s.push_str("\nuse super::{Kind, Site, SiteInfo};\n");
    // A site is its index in SITES, which must list the files in the
    // order of SOURCES, each by line, and leave u16::MAX for Site::PORT.
    let order = |x: &Site| SOURCES.iter().position(|source| source.name == x.file);
    if sites.len() >= usize::from(u16::MAX) {
        return Err(format!("{} sites do not fit in a u16", sites.len()));
    }
    for pair in sites.windows(2) {
        if (order(&pair[0]), pair[0].line) >= (order(&pair[1]), pair[1].line) {
            return Err(format!(
                "{} L{}: two sites on one line, or out of order",
                pair[1].file, pair[1].line
            ));
        }
    }
    for source in SOURCES {
        let mine = sites
            .iter()
            .enumerate()
            .filter(|(_, x)| x.file == source.name);
        let only = match source.functions {
            None => String::new(),
            Some(functions) => {
                let names: Vec<String> = functions.iter().map(|f| format!("`{f}`")).collect();
                format!(", in {}", names.join(" and "))
            }
        };
        let count = match sites.iter().filter(|x| x.file == source.name).count() {
            1 => "1 site".to_owned(),
            n => format!("{n} sites"),
        };
        let _ = writeln!(
            s,
            "\n/// The {count} of `{}`{only}.\npub mod {} {{\n    use super::Site;",
            source.rel,
            module_of(source.name)
        );
        for (index, site) in mine {
            let name = &names[index];
            let line = if *name == format!("L{}", site.line) {
                String::new()
            } else {
                format!(", line {}", site.line)
            };
            let _ = writeln!(
                s,
                "\n    /// `{}` in {}{line}.\n    pub const {name}: Site = Site::at({index});",
                site.call(),
                code_span(&site.context),
            );
        }
        s.push_str("}\n");
    }
    let _ = writeln!(
        s,
        "\n/// Every site, by file in the order of the modules above, then by line;\n\
         /// a site's constant is its index here.\n\
         pub static SITES: [SiteInfo; {}] = [",
        sites.len()
    );
    for site in sites {
        let _ = writeln!(
            s,
            "    SiteInfo {{\n        file: {:?},\n        line: {},\n        kind: Kind::{:?},\n        \
             level: {:?},\n        context: {:?},\n        message: {:?},\n    }},",
            site.file, site.line, site.kind, site.level, site.context, site.message
        );
    }
    s.push_str("];\n");
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRAM: &str = r#"%{
#define parser_yyerror(msg)  scanner_yyerror(msg, yyscanner)
static void base_yyerror(YYLTYPE *yylloc, core_yyscan_t yyscanner,
						 const char *msg);
%}
%union { int ival; }
%%
stmt: ALTER x
			{
				/* ereport(ERROR, "in a comment") */
				if ($2 < 0)
					ereport(ERROR,
							(errcode(ERRCODE_SYNTAX_ERROR),
							 errmsg("a %s "
									"b", "'}'"),
							 parser_errposition(@2)));
			}
		| '(' y ')'			{ parser_yyerror("improper use of \"*\""); }
		;
%%
static void
base_yyerror(YYLTYPE *yylloc, core_yyscan_t yyscanner, const char *msg)
{
	parser_yyerror(msg);
}
static int
f(int a)
{
	if (a)
		elog(ERROR, "unrecognized %d", a);
	ereport(WARNING, (errmsg_internal("w")));
	return 0;
}
"#;

    fn source(name: &'static str) -> Source {
        Source {
            rel: "",
            name,
            functions: None,
        }
    }

    /// A newer major names a call by its line in the oldest, matching
    /// file, kind, level, context and message, the n-th with the n-th; a
    /// call the oldest does not have keeps its own line, with its major.
    #[test]
    fn newer_majors_name_sites_by_the_oldest_majors_lines() {
        let site = |line: u32, context: &str, message: &str| Site {
            file: "gram.y",
            line,
            kind: Kind::Ereport,
            level: "ERROR".to_owned(),
            context: context.to_owned(),
            message: Some(message.to_owned()),
        };
        let old = [site(10, "a", "x"), site(20, "a", "x"), site(30, "b", "y")];
        assert_eq!(sites_names(&old, None), ["L10", "L20", "L30"]);
        let new = [
            site(12, "a", "x"),
            site(15, "c", "z"),
            site(22, "a", "x"),
            site(25, "a", "x"),
            site(31, "b", "y2"),
        ];
        assert_eq!(
            sites_names(&new, Some(&old)),
            ["L10", "L15_PG19", "L20", "L25_PG19", "L31_PG19"]
        );
    }

    fn sites_names(sites: &[Site], oldest: Option<&[Site]>) -> Vec<String> {
        names(sites, oldest, "pg19")
    }

    #[test]
    fn calls_in_actions_and_functions_are_sites() {
        let sites = sites_of(&source("gram.y"), GRAM).unwrap();
        let got: Vec<(u32, Kind, &str, &str, Option<&str>)> = sites
            .iter()
            .map(|s| {
                (
                    s.line,
                    s.kind,
                    s.level.as_str(),
                    s.context.as_str(),
                    s.message.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (12, Kind::Ereport, "ERROR", "stmt", Some("a %s b")),
                (
                    18,
                    Kind::Yyerror,
                    "ERROR",
                    "stmt",
                    Some(r#"improper use of "*""#)
                ),
                (24, Kind::Yyerror, "ERROR", "base_yyerror", None),
                (30, Kind::Elog, "ERROR", "f", Some("unrecognized %d")),
                (31, Kind::Ereport, "WARNING", "f", Some("w")),
            ]
        );
    }

    #[test]
    fn flex_actions_take_their_pattern_and_scope_and_quotes_end_with_the_line() {
        let scan = r#"%{
#define yyerror(msg)  scanner_yyerror(msg, yyscanner)
%}
quote			'
dquote			\"
%%
<xb><<EOF>>		{ yyerror("unterminated bit string literal"); }
{dquote}	{
					if (x)
						yyerror("zero-length delimited identifier");
				}
<xc>{
{xcstart}		{ x++; }
<<EOF>>			{ yyerror("unterminated /* comment"); }
} /* <xc> */
%%
void
scanner_yyerror(const char *message, core_yyscan_t yyscanner)
{
	ereport(ERROR, (errmsg("%s at end of input", _(message))));
}
"#;
        let sites = sites_of(&source("scan.l"), scan).unwrap();
        let got: Vec<(u32, &str, Option<&str>)> = sites
            .iter()
            .map(|s| (s.line, s.context.as_str(), s.message.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                (7, "<xb><<EOF>>", Some("unterminated bit string literal")),
                (10, "{dquote}", Some("zero-length delimited identifier")),
                (14, "<xc><<EOF>>", Some("unterminated /* comment")),
                (20, "scanner_yyerror", Some("%s at end of input")),
            ]
        );
    }

    #[test]
    fn a_helper_counts_only_its_named_functions() {
        let c = "static void\nf(void)\n{\n\tereport(ERROR, (errmsg(\"f\")));\n}\n\
                 static void\ng(void)\n{\n\tereport(ERROR, (errmsg(\"g\")));\n}\n";
        let only = Source {
            rel: "",
            name: "x.c",
            functions: Some(&["g"]),
        };
        let sites = sites_of(&only, c).unwrap();
        assert_eq!(sites.len(), 1);
        assert_eq!((sites[0].line, sites[0].message.as_deref()), (9, Some("g")));
        let missing = Source {
            rel: "",
            name: "x.c",
            functions: Some(&["h"]),
        };
        assert!(sites_of(&missing, c).unwrap_err().contains("no site in h"));
    }
}
