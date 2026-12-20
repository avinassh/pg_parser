//! Running GNU Bison, and reading what it writes: our skeleton's dump, the
//! stock `yacc.c` parser and the `--report` text.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

/// The only Bison version the generators accept (decisions D1 and D15):
/// table layout and stack-exhaustion behaviour belong to the generated
/// parser, not to gram.y alone.
pub const REQUIRED_VERSION: &str = "3.8.2";

/// `bison`, run in the C locale. Bison spells an empty right-hand side `ε`
/// in its report and in the rule comments of its C output when the locale's
/// character set can show it, and `%empty` otherwise. `gen-grammar` compares
/// both with the signatures it writes, so it must not depend on the caller's
/// locale (GitHub's runners use C.UTF-8). The C locale also keeps Bison's
/// messages untranslated.
fn bison() -> Command {
    let mut command = Command::new("bison");
    command.env("LC_ALL", "C");
    command
}

/// Fail unless `bison --version` reports exactly [`REQUIRED_VERSION`].
pub fn check_version() -> Result<(), String> {
    let out = bison()
        .arg("--version")
        .output()
        .map_err(|e| format!("running bison: {e}; install GNU Bison {REQUIRED_VERSION}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let first = text.lines().next().unwrap_or("");
    if first == format!("bison (GNU Bison) {REQUIRED_VERSION}") {
        Ok(())
    } else {
        Err(format!(
            "need GNU Bison {REQUIRED_VERSION} exactly, `bison --version` says {first:?}"
        ))
    }
}

/// Run bison in `cwd` with `args`; on failure, return its stderr.
pub fn run(cwd: &Path, args: &[&OsStr]) -> Result<(), String> {
    let out = bison()
        .args(args)
        .current_dir(cwd)
        .output()
        .map_err(|e| format!("running bison: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "bison {:?} failed ({}):\n{}",
            args,
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

/// One grammar symbol, as `xtask/skeleton/rust.m4` dumps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    /// Bison's internal symbol number (terminals first).
    pub kind: u32,
    pub is_token: bool,
    /// External token code (`gram.h` numbering); tokens only.
    pub code: Option<u32>,
    /// The token's name in `gram.h`, for tokens that have one (not `'='`).
    pub id: Option<String>,
    /// Bison's name for the symbol, as in `yytname`: `IDENT`, `'='`,
    /// `"end of file"`, `a_expr`.
    pub tag: String,
}

/// The skeleton's dump (format in `xtask/skeleton/rust.m4`).
#[derive(Debug, Default)]
pub struct Dump {
    pub version: String,
    pub consts: BTreeMap<String, i64>,
    pub tables: BTreeMap<String, Vec<i64>>,
    pub symbols: Vec<Symbol>,
    /// `(rule, action text)` in rule order.
    pub actions: Vec<(u32, String)>,
}

impl Dump {
    pub fn parse(text: &str) -> Result<Dump, String> {
        let mut dump = Dump::default();
        let mut lines = text.split('\n').enumerate().peekable();
        while let Some((n, line)) = lines.next() {
            let at = |msg: &str| format!("grammar dump line {}: {msg}: {line:?}", n + 1);
            if line.trim().is_empty() {
                continue;
            }
            let Some(directive) = line.strip_prefix("=== ") else {
                return Err(at("expected a directive"));
            };
            let (word, rest) = directive.split_once(' ').unwrap_or((directive, ""));
            match word {
                "bison" => dump.version = rest.to_owned(),
                "const" => {
                    let (name, value) = rest.split_once(' ').ok_or_else(|| at("bad const"))?;
                    let value = value.parse().map_err(|_| at("bad const value"))?;
                    dump.consts.insert(name.to_owned(), value);
                }
                "table" => {
                    let mut values = Vec::new();
                    while let Some((_, body)) = lines.next_if(|(_, l)| !l.starts_with("=== ")) {
                        values.extend(parse_ints(body).map_err(|e| at(&e))?);
                    }
                    dump.tables.insert(rest.to_owned(), values);
                }
                "symbol" => {
                    // <kind> <is_token> <code or -> <id or -> <tag; may contain spaces>
                    let fields: Vec<&str> = rest.splitn(5, ' ').collect();
                    let [kind, is_token, code, id, tag] = fields[..] else {
                        return Err(at("bad symbol"));
                    };
                    let opt = |s: &str| (s != "-").then(|| s.to_owned());
                    dump.symbols.push(Symbol {
                        kind: kind.parse().map_err(|_| at("bad kind"))?,
                        is_token: is_token == "1",
                        code: opt(code)
                            .map(|c| c.parse())
                            .transpose()
                            .map_err(|_| at("bad code"))?,
                        id: opt(id),
                        tag: tag.to_owned(),
                    });
                }
                "action" => {
                    let rule = rest.parse().map_err(|_| at("bad rule number"))?;
                    let mut body = Vec::new();
                    loop {
                        let Some((m, l)) = lines.next() else {
                            return Err(at("action without `=== end`"));
                        };
                        if l == "=== end" {
                            break;
                        }
                        if l.starts_with("=== ") {
                            return Err(format!(
                                "grammar dump line {}: action {rule} has a line starting with \
                                 `=== `, which actions.manifest cannot represent",
                                m + 1
                            ));
                        }
                        body.push(l);
                    }
                    dump.actions.push((rule, body.join("\n")));
                }
                _ => return Err(at("unknown directive")),
            }
        }
        Ok(dump)
    }

    pub fn constant(&self, name: &str) -> Result<i64, String> {
        self.consts
            .get(name)
            .copied()
            .ok_or_else(|| format!("grammar dump has no constant {name}"))
    }

    pub fn table(&self, name: &str) -> Result<&[i64], String> {
        self.tables
            .get(name)
            .map(Vec::as_slice)
            .ok_or_else(|| format!("grammar dump has no table {name}"))
    }
}

/// The integers in Bison's comma-separated table text.
fn parse_ints(text: &str) -> Result<Vec<i64>, String> {
    text.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().map_err(|_| format!("not an integer: {s:?}")))
        .collect()
}

/// Bison's stock `yacc.c` output for the same grammar, used to check ours.
pub struct CParser {
    /// `static const T yyNAME[] = { ... };` integer arrays, by `NAME`
    /// (`pact`, `table`, ...).
    pub arrays: BTreeMap<String, Vec<i64>>,
    /// `yytname`, unescaped.
    pub yytname: Vec<String>,
    /// `#define YYNAME value` integer macros, by `YYNAME`.
    pub defines: BTreeMap<String, i64>,
    /// The comment of each `case N:` in the action switch,
    /// `case 2: /* parse_toplevel: stmtmulti  */`, trimmed.
    pub case_comments: Vec<(u32, String)>,
}

impl CParser {
    pub fn parse(gram_c: &str) -> Result<CParser, String> {
        let mut arrays = BTreeMap::new();
        let mut yytname = Vec::new();
        let mut defines = BTreeMap::new();
        let mut case_comments = Vec::new();
        let mut lines = gram_c.lines();
        while let Some(line) = lines.next() {
            if let Some(decl) = line.strip_prefix("static const ") {
                let Some(head) = decl.strip_suffix("[] =") else {
                    continue;
                };
                let Some(name) = head.rsplit(' ').next() else {
                    continue;
                };
                let body: Vec<&str> = lines
                    .by_ref()
                    .take_while(|l| !l.starts_with("};"))
                    .collect();
                let body = body.join("\n");
                let body = body.trim().trim_start_matches('{');
                if name == "yytname" {
                    yytname = parse_c_strings(body)?;
                } else if let Some(short) = name.strip_prefix("yy") {
                    if let Ok(values) = parse_ints(body) {
                        arrays.insert(short.to_owned(), values);
                    }
                }
            } else if let Some(def) = line.strip_prefix("#define YY") {
                let mut parts = def.split_whitespace();
                if let (Some(name), Some(value)) = (parts.next(), parts.next()) {
                    let value = value.trim_start_matches('(').trim_end_matches(')');
                    if let Ok(value) = value.parse() {
                        defines.insert(format!("YY{name}"), value);
                    }
                }
            } else if let Some(case) = line.strip_prefix("  case ") {
                // Only the action switch has numeric labels with this comment
                // shape; gram.y's own C code is indented with tabs.
                let Some((label, comment)) = case.split_once(": /* ") else {
                    continue;
                };
                let (Ok(rule), Some(comment)) = (label.parse(), comment.strip_suffix("*/")) else {
                    continue;
                };
                case_comments.push((rule, comment.trim().to_owned()));
            }
        }
        Ok(CParser {
            arrays,
            yytname,
            defines,
            case_comments,
        })
    }
}

/// The C string literals in an initializer list, unescaped; other tokens
/// (`YY_NULLPTR`, commas) are skipped.
fn parse_c_strings(body: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c != '"' {
            continue;
        }
        let mut s = String::new();
        loop {
            match chars.next() {
                None => return Err("unterminated string in yytname".into()),
                Some('"') => break,
                Some('\\') => match chars.next() {
                    Some(e @ ('"' | '\\' | '\'')) => s.push(e),
                    other => return Err(format!("unexpected escape \\{other:?} in yytname")),
                },
                Some(c) => s.push(c),
            }
        }
        out.push(s);
    }
    Ok(out)
}

/// The rules in the "Grammar" section of Bison's report (`-v`), as
/// `"lhs: rhs"` strings indexed by the report's rule numbers (from 0).
pub fn report_rules(report: &str) -> Result<Vec<String>, String> {
    let mut lines = report.lines().skip_while(|l| *l != "Grammar").skip(1);
    let mut rules = Vec::new();
    let mut lhs = String::new();
    for line in lines.by_ref() {
        if line.starts_with("Terminals") {
            return Ok(rules);
        }
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (number, rest) = line
            .split_once(' ')
            .ok_or_else(|| format!("report: unexpected grammar line {line:?}"))?;
        let number: usize = number
            .parse()
            .map_err(|_| format!("report: unexpected grammar line {line:?}"))?;
        if number != rules.len() {
            return Err(format!("report: rule {number} out of order"));
        }
        let rest = rest.trim_start();
        let rhs = match rest.strip_prefix("| ") {
            Some(rhs) => rhs,
            None => {
                let (l, rhs) = rest
                    .split_once(": ")
                    .ok_or_else(|| format!("report: unexpected grammar line {line:?}"))?;
                lhs = l.to_owned();
                rhs
            }
        };
        rules.push(format!("{lhs}: {rhs}"));
    }
    Err("report: no \"Terminals\" section after \"Grammar\"".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dump_round_trip_of_each_directive() {
        let text = "=== bison 3.8.2\n=== const YYLAST 7\n=== table pact\n     1,    -2,\n     3\n\
                    === symbol 0 1 0 YYEOF \"end of file\"\n=== symbol 5 1 43 - '+'\n\
                    === symbol 6 0 - - $accept\n\n=== action 4\n   { «$$:ival» = 0; }\n\n=== end\n\n";
        let d = Dump::parse(text).unwrap();
        assert_eq!(d.version, "3.8.2");
        assert_eq!(d.constant("YYLAST").unwrap(), 7);
        assert_eq!(d.table("pact").unwrap(), [1, -2, 3]);
        assert_eq!(d.symbols[0].tag, "\"end of file\"");
        assert_eq!(d.symbols[0].code, Some(0));
        assert_eq!(d.symbols[1].id, None);
        assert_eq!(d.symbols[2].code, None);
        // The text keeps its padding, and its own trailing newline.
        assert_eq!(d.actions, [(4, "   { «$$:ival» = 0; }\n".to_owned())]);
    }

    #[test]
    fn dump_rejects_an_action_that_looks_like_a_directive() {
        let text = "=== action 2\n{\n=== x\n}\n=== end\n";
        assert!(Dump::parse(text).is_err());
    }

    #[test]
    fn c_output_arrays_names_defines_and_cases() {
        let c = "#define YYFINAL  5\n#define YYPACT_NINF (-4)\n\
                 static const yytype_int8 yypact[] =\n{\n      -4,     1,\n     2\n};\n\
                 static const char *const yytname[] =\n{\n  \"\\\"end of file\\\"\", \"'+'\", YY_NULLPTR\n};\n\
                 \x20 case 4: /* e: e '+' e  */\n\t\tcase 2: /* not an action */\n";
        let p = CParser::parse(c).unwrap();
        assert_eq!(p.arrays["pact"], [-4, 1, 2]);
        assert_eq!(p.yytname, ["\"end of file\"", "'+'"]);
        assert_eq!(p.defines["YYFINAL"], 5);
        assert_eq!(p.defines["YYPACT_NINF"], -4);
        assert_eq!(p.case_comments, [(4, "e: e '+' e".to_owned())]);
    }

    #[test]
    fn report_grammar_section() {
        let report = "Terminals unused in grammar\n\n    X\n\n\nGrammar\n\n    0 $accept: top $end\n\n\
                      \x20   1 top: e\n    2    | %empty\n\n\nTerminals, with rules where they appear\n";
        assert_eq!(
            report_rules(report).unwrap(),
            ["$accept: top $end", "top: e", "top: %empty"]
        );
    }
}
