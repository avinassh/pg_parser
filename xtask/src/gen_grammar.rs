//! `gen-grammar --pg 18` (milestone **M0**): PostgreSQL's LALR(1) tables,
//! token codes, symbol names, rule signatures and action texts, from GNU
//! Bison 3.8.2 run on the unmodified, vendored gram.y.
//!
//! 1. Check that `bison --version` is exactly 3.8.2, and that gram.y still
//!    matches its recorded SHA-256.
//! 2. From the repository root, with relative paths and `--no-lines`
//!    (decision D17), run Bison with `xtask/skeleton/rust.m4`, which dumps
//!    what Bison computed to a temporary file (decision D23).
//! 3. Run Bison again with its stock `yacc.c` skeleton and `-v`, and check
//!    the dump against that C parser and its report: every constant and
//!    table element (index 0 included; rule numbers are C's, decision D16),
//!    every symbol name, the rule of every `case` label, and every rule
//!    signature. `tables_equal_bison_c_output` in pg-grammar-tables repeats
//!    the table comparison against the compiled tables.
//! 4. Refuse a grammar with an `error` production: the driver has no error
//!    recovery (`no_error_productions` in pg-grammar-tables is the runtime
//!    twin).
//! 5. Write [`OUTPUTS`] into the output directory, which is a parameter so
//!    that `check-fresh` can generate into a temporary one. The format of
//!    each file is in `crates/pg-grammar-tables/generated/<pg>/README.md`.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::bison::{self, CParser, Dump, Symbol};
use crate::pin::Pin;
use crate::tmp::TempDir;

/// The files `gen-grammar` writes. `README.md` beside them is hand-written.
pub const OUTPUTS: &[&str] = &["tables.rs", "tokens.rs", "symbols.rs", "actions.manifest"];

/// `crates/pg-grammar-tables/generated/<feature>`.
pub fn output_dir(root: &Path, feature: &str) -> PathBuf {
    root.join("crates/pg-grammar-tables/generated")
        .join(feature)
}

pub fn run(root: &Path, feature: &str) -> super::CmdResult {
    let pin = super::pin::load(root, feature)?;
    let out = output_dir(root, feature);
    let grammar = generate(root, &pin, &out)?;
    let c = &grammar.consts;
    println!(
        "gen-grammar: wrote {} for {} {}: YYFINAL {} YYLAST {} YYNTOKENS {} YYNNTS {} \
         YYNRULES {} YYNSTATES {} YYMAXUTOK {} YYPACT_NINF {} YYTABLE_NINF {}; {} actions",
        out.strip_prefix(root).unwrap_or(&out).display(),
        pin.feature,
        pin.tag,
        c.yyfinal,
        c.yylast,
        c.yyntokens,
        c.yynnts,
        c.yynrules,
        c.yynstates,
        c.yymaxutok,
        c.pact_ninf,
        c.table_ninf,
        grammar.actions.len()
    );
    Ok(())
}

/// Run Bison, check its output, and write [`OUTPUTS`] into `out`.
pub fn generate(root: &Path, pin: &Pin, out: &Path) -> Result<Grammar, String> {
    bison::check_version()?;
    let gram_y_rel = "src/backend/parser/gram.y";
    let gram_y = format!("vendor/postgres/{}/{gram_y_rel}", pin.feature);
    let gram_y_sha256 = crate::vendored::sum_of(root, &pin.feature, gram_y_rel)?;
    let actual = std::fs::read(root.join(&gram_y)).map_err(|e| format!("reading {gram_y}: {e}"))?;
    if crate::sha256::hex(&actual) != gram_y_sha256 {
        return Err(format!(
            "{gram_y} differs from vendor/postgres/{}/SHA256SUMS; never edit vendored files \
             (run `cargo xtask vendor --pg {}`)",
            pin.feature,
            pin.feature.trim_start_matches("pg")
        ));
    }

    let work = TempDir::new("gen-grammar")?;
    let dump_path = work.path().join("grammar.dump");
    let c_path = work.path().join("gram.c");
    let gram_y_arg: &OsStr = gram_y.as_ref();
    let common: [&OsStr; 2] = ["-Wno-deprecated".as_ref(), "--no-lines".as_ref()];
    let ours: [&OsStr; 4] = [
        "-S".as_ref(),
        "xtask/skeleton/rust.m4".as_ref(),
        "-o".as_ref(),
        dump_path.as_os_str(),
    ];
    bison::run(root, &[&common[..], &ours[..], &[gram_y_arg]].concat())?;
    let stock: [&OsStr; 3] = ["-v".as_ref(), "-o".as_ref(), c_path.as_os_str()];
    bison::run(root, &[&common[..], &stock[..], &[gram_y_arg]].concat())?;

    let read =
        |p: &Path| std::fs::read_to_string(p).map_err(|e| format!("reading {}: {e}", p.display()));
    let dump = Dump::parse(&read(&dump_path)?)?;
    let grammar = Grammar::from_dump(&dump)?;
    let c = CParser::parse(&read(&c_path)?)?;
    let report = bison::report_rules(&read(&work.path().join("gram.output"))?)?;
    grammar.check_against_bison(&c, &report)?;

    let source = Source {
        feature: &pin.feature,
        tag: &pin.tag,
        commit: &pin.commit,
        gram_y: &gram_y,
        gram_y_sha256: &gram_y_sha256,
        bison: &dump.version,
    };
    std::fs::create_dir_all(out).map_err(|e| format!("creating {}: {e}", out.display()))?;
    for (name, text) in [
        ("tables.rs", grammar.render_tables(&source)?),
        ("tokens.rs", grammar.render_tokens(&source)),
        ("symbols.rs", grammar.render_symbols(&source)),
        ("actions.manifest", grammar.render_manifest(&source)),
    ] {
        let path = out.join(name);
        std::fs::write(&path, text).map_err(|e| format!("writing {}: {e}", path.display()))?;
    }
    Ok(grammar)
}

/// Where the tables came from, for the files' headers.
struct Source<'a> {
    feature: &'a str,
    tag: &'a str,
    commit: &'a str,
    gram_y: &'a str,
    gram_y_sha256: &'a str,
    bison: &'a str,
}

impl Source<'_> {
    fn major(&self) -> &str {
        self.feature.trim_start_matches("pg")
    }

    /// The comment header of a generated file, with `prefix` starting each
    /// line (`//` or `#`).
    fn header(&self, prefix: &str) -> String {
        format!(
            "{prefix} @generated by `cargo xtask gen-grammar --pg {major}`. Do not edit.\n\
             {prefix}\n\
             {prefix} Source: {gram_y} of PostgreSQL {tag}\n\
             {prefix} ({commit}), run through GNU Bison {bison}\n\
             {prefix} with xtask/skeleton/rust.m4.\n",
            major = self.major(),
            gram_y = self.gram_y,
            tag = self.tag,
            commit = self.commit,
            bison = self.bison,
        )
    }
}

/// The values of Bison's `YY*` macros.
pub struct Consts {
    pub yyfinal: i64,
    pub yylast: i64,
    pub yyntokens: i64,
    pub yynnts: i64,
    pub yynrules: i64,
    pub yynstates: i64,
    pub yymaxutok: i64,
    pub pact_ninf: i64,
    pub table_ninf: i64,
}

/// The tables `generated/<pg>/tables.rs` holds, in file order:
/// `(dump name, Rust name, doc comment)`.
const TABLES: &[(&str, &str, &str)] = &[
    (
        "translate",
        "YYTRANSLATE",
        "`yytranslate`: external token code to symbol kind.",
    ),
    (
        "pact",
        "YYPACT",
        "`yypact`: where each state's row starts in `YYTABLE`, or `YYPACT_NINF`.",
    ),
    (
        "defact",
        "YYDEFACT",
        "`yydefact`: default reduction of each state; 0 means error.",
    ),
    (
        "pgoto",
        "YYPGOTO",
        "`yypgoto`: where each nonterminal's goto row starts in `YYTABLE`.",
    ),
    (
        "defgoto",
        "YYDEFGOTO",
        "`yydefgoto`: default goto of each nonterminal.",
    ),
    (
        "table",
        "YYTABLE",
        "`yytable`: shift (> 0), reduce (< 0) or `YYTABLE_NINF` (error).",
    ),
    (
        "check",
        "YYCHECK",
        "`yycheck`: the symbol or state each `YYTABLE` entry belongs to.",
    ),
    (
        "r1",
        "YYR1",
        "`yyr1`: left-hand-side symbol kind of each rule.",
    ),
    ("r2", "YYR2", "`yyr2`: right-hand-side length of each rule."),
    ("rline", "YYRLINE", "`yyrline`: gram.y line of each rule."),
];

/// What `gen-grammar` knows about one grammar, checked for consistency.
pub struct Grammar {
    pub consts: Consts,
    tables: Vec<(&'static str, Vec<i64>)>,
    symbols: Vec<Symbol>,
    /// Indexed by rule number; `signatures[0]` is `""`.
    signatures: Vec<String>,
    pub actions: Vec<(u32, String)>,
}

impl Grammar {
    fn from_dump(dump: &Dump) -> Result<Grammar, String> {
        if dump.version != bison::REQUIRED_VERSION {
            return Err(format!("the dump comes from Bison {}", dump.version));
        }
        let k = |name| dump.constant(name);
        let consts = Consts {
            yyfinal: k("YYFINAL")?,
            yylast: k("YYLAST")?,
            yyntokens: k("YYNTOKENS")?,
            yynnts: k("YYNNTS")?,
            yynrules: k("YYNRULES")?,
            yynstates: k("YYNSTATES")?,
            yymaxutok: k("YYMAXUTOK")?,
            pact_ninf: k("YYPACT_NINF")?,
            table_ninf: k("YYTABLE_NINF")?,
        };
        let c = &consts;
        // The Grammar trait's types (pg-grammar-tables/src/grammar.rs).
        for (name, value) in [
            ("YYFINAL", c.yyfinal),
            ("YYNTOKENS", c.yyntokens),
            ("YYNNTS", c.yynnts),
            ("YYNRULES", c.yynrules),
            ("YYNSTATES", c.yynstates),
            ("YYMAXUTOK", c.yymaxutok),
        ] {
            if !(0..=i64::from(u16::MAX)).contains(&value) {
                return Err(format!(
                    "{name} = {value} does not fit the Grammar trait's u16"
                ));
            }
        }

        let mut tables = Vec::new();
        for &(name, _, _) in TABLES {
            let expected = match name {
                "translate" => c.yymaxutok + 1,
                "pact" | "defact" => c.yynstates,
                "pgoto" | "defgoto" => c.yynnts,
                "table" | "check" => c.yylast + 1,
                _ => c.yynrules + 1,
            };
            let values = dump.table(name)?;
            if values.len() as i64 != expected {
                return Err(format!(
                    "table {name} has {} entries, expected {expected}",
                    values.len()
                ));
            }
            tables.push((name, values.to_vec()));
        }

        let symbols = dump.symbols.clone();
        if symbols.len() as i64 != c.yyntokens + c.yynnts {
            return Err(format!(
                "{} symbols, expected YYNTOKENS + YYNNTS",
                symbols.len()
            ));
        }
        for (i, s) in symbols.iter().enumerate() {
            let token = (i as i64) < c.yyntokens;
            if s.kind as usize != i || s.is_token != token || s.code.is_some() != token {
                return Err(format!("symbol {i} is out of order: {s:?}"));
            }
        }

        // Signatures from yyr1 and Bison's rhs/prhs tables: "lhs: rhs1 rhs2"
        // or "lhs: %empty", spelled as in the report, where symbol 0 is
        // `$end` (its yytname is "end of file").
        let r1 = dump.table("r1")?;
        let r2 = dump.table("r2")?;
        let rhs = dump.table("rhs")?;
        let prhs = dump.table("prhs")?;
        if prhs.len() != r1.len() {
            return Err("tables prhs and r1 differ in length".into());
        }
        let name = |kind: i64| -> Result<&str, String> {
            match kind {
                0 => Ok("$end"),
                _ => usize::try_from(kind)
                    .ok()
                    .and_then(|k| symbols.get(k))
                    .map(|s| s.tag.as_str())
                    .ok_or_else(|| format!("a rule names symbol {kind}")),
            }
        };
        let mut signatures = vec![String::new()];
        for rule in 1..r1.len() {
            let mut sig = format!("{}:", name(r1[rule])?);
            let start = usize::try_from(prhs[rule]).map_err(|_| "negative prhs entry")?;
            let body: Vec<i64> = rhs
                .get(start..)
                .unwrap_or(&[])
                .iter()
                .copied()
                .take_while(|&s| s >= 0)
                .collect();
            if body.len() as i64 != r2[rule] {
                return Err(format!(
                    "rule {rule}: rhs has {} symbols, yyr2 says {}",
                    body.len(),
                    r2[rule]
                ));
            }
            if body.is_empty() {
                sig.push_str(" %empty");
            }
            for &s in &body {
                if s == 1 {
                    return Err(format!(
                        "rule {rule} ({sig} ...) uses the error token, but the driver has \
                         no error recovery (docs/research/bison_tables_and_driver.md)"
                    ));
                }
                write!(sig, " {}", name(s)?).unwrap();
            }
            signatures.push(sig);
        }

        let mut last = 0;
        for (rule, text) in &dump.actions {
            if *rule <= last || i64::from(*rule) > c.yynrules {
                return Err(format!("action for rule {rule} is out of order or range"));
            }
            last = *rule;
            if text.lines().any(|l| l.starts_with("=== ")) {
                return Err(format!("action {rule} has a line starting with `=== `"));
            }
        }

        Ok(Grammar {
            consts,
            tables,
            symbols,
            signatures,
            actions: dump.actions.clone(),
        })
    }

    fn table(&self, name: &str) -> &[i64] {
        self.tables
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_slice())
            .unwrap_or(&[])
    }

    /// Compare with Bison's stock C parser and report for the same gram.y.
    fn check_against_bison(&self, c: &CParser, report: &[String]) -> Result<(), String> {
        let k = &self.consts;
        for (name, ours) in [
            ("YYFINAL", k.yyfinal),
            ("YYLAST", k.yylast),
            ("YYNTOKENS", k.yyntokens),
            ("YYNNTS", k.yynnts),
            ("YYNRULES", k.yynrules),
            ("YYNSTATES", k.yynstates),
            ("YYMAXUTOK", k.yymaxutok),
            ("YYPACT_NINF", k.pact_ninf),
            ("YYTABLE_NINF", k.table_ninf),
        ] {
            if c.defines.get(name) != Some(&ours) {
                return Err(format!(
                    "{name}: ours {ours}, yacc.c {:?}",
                    c.defines.get(name)
                ));
            }
        }
        for &(name, _, _) in TABLES {
            let theirs = c.arrays.get(name).map(Vec::as_slice).unwrap_or(&[]);
            let ours = self.table(name);
            if ours != theirs {
                let at = ours.iter().zip(theirs).position(|(a, b)| a != b);
                return Err(format!(
                    "table {name} differs from yacc.c's yy{name} (lengths {} and {}, first \
                     difference at {at:?})",
                    ours.len(),
                    theirs.len()
                ));
            }
        }
        let tags: Vec<&str> = self.symbols.iter().map(|s| s.tag.as_str()).collect();
        if tags != c.yytname {
            return Err("symbol names differ from yacc.c's yytname".into());
        }
        let ours: Vec<(u32, &str)> = self
            .actions
            .iter()
            .map(|(rule, _)| (*rule, self.signatures[*rule as usize].as_str()))
            .collect();
        let theirs: Vec<(u32, &str)> = c
            .case_comments
            .iter()
            .map(|(rule, comment)| (*rule, comment.as_str()))
            .collect();
        if ours != theirs {
            let at = ours.iter().zip(&theirs).position(|(a, b)| a != b);
            return Err(format!(
                "the actions' rules differ from yacc.c's case labels ({} and {} actions, \
                 first difference at {at:?})",
                ours.len(),
                theirs.len()
            ));
        }
        if report.len() + 1 != self.signatures.len() {
            return Err(format!(
                "the report lists {} rules, the tables {}",
                report.len(),
                self.signatures.len() - 1
            ));
        }
        for (k, theirs) in report.iter().enumerate() {
            // Report rule k is rule k + 1 in the C tables (decision D16).
            if self.signatures[k + 1] != *theirs {
                return Err(format!(
                    "rule {}: signature {:?}, report {theirs:?}",
                    k + 1,
                    self.signatures[k + 1]
                ));
            }
        }
        Ok(())
    }

    fn render_tables(&self, src: &Source) -> Result<String, String> {
        let k = &self.consts;
        let mut s = src.header("//");
        s.push_str(
            "//\n\
             // Each array is indexed exactly like the yy* array of the same name in\n\
             // Bison's yacc.c output for this gram.y (decision D16), and has the\n\
             // narrowest integer type that holds its values. src/pg18.rs implements\n\
             // the Grammar trait over them.\n\n",
        );
        let short_commit = &src.commit[..12.min(src.commit.len())];
        writeln!(
            s,
            "/// `\"<feature> <tag> <commit>\"` of the gram.y these tables came from.\n\
             pub const SOURCE: &str = \"{} {} {short_commit}\";\n\
             /// The Bison version that generated them.\n\
             pub const BISON_VERSION: &str = \"{}\";\n\
             /// SHA-256 of that gram.y, as `vendor/postgres/{}/SHA256SUMS` records it.\n\
             pub const GRAM_Y_SHA256: &str = \"{}\";\n",
            src.feature, src.tag, src.bison, src.feature, src.gram_y_sha256
        )
        .unwrap();
        for (name, ty, value) in [
            ("YYFINAL", "u16", k.yyfinal),
            ("YYLAST", "i32", k.yylast),
            ("YYNTOKENS", "u16", k.yyntokens),
            ("YYNNTS", "u16", k.yynnts),
            ("YYNRULES", "u16", k.yynrules),
            ("YYNSTATES", "u16", k.yynstates),
            ("YYMAXUTOK", "u16", k.yymaxutok),
            ("YYPACT_NINF", "i32", k.pact_ninf),
            ("YYTABLE_NINF", "i32", k.table_ninf),
        ] {
            writeln!(s, "pub const {name}: {ty} = {value};").unwrap();
        }
        for &(name, rust_name, doc) in TABLES {
            let values = self.table(name);
            let ty = narrowest_type(values)
                .ok_or_else(|| format!("table {name} does not fit in i32"))?;
            write!(
                s,
                "\n/// {doc}\npub static {rust_name}: [{ty}; {}] = [",
                values.len()
            )
            .unwrap();
            for (i, v) in values.iter().enumerate() {
                if i % 10 == 0 {
                    s.push_str("\n   ");
                }
                write!(s, " {v:>6},").unwrap();
            }
            s.push_str("\n];\n");
        }
        Ok(s)
    }

    fn render_tokens(&self, src: &Source) -> String {
        let mut s = src.header("//");
        s.push_str(
            "//\n\
             // External token codes, numbered as in the gram.h that Bison writes for\n\
             // this gram.y: 0 is end of input, 1 to 255 are single characters (such\n\
             // as '=', 61) and have no constant here, 256 and 257 are Bison's YYerror\n\
             // and YYUNDEF, and gram.y's named tokens follow from 258.\n\n\
             #![allow(non_upper_case_globals)] // `YYerror`, and gram.y's `Op`\n\n",
        );
        for sym in self.symbols.iter().filter(|s| s.is_token) {
            if let (Some(id), Some(code)) = (&sym.id, sym.code) {
                writeln!(s, "pub const {id}: u16 = {code};").unwrap();
            }
        }
        s
    }

    fn render_symbols(&self, src: &Source) -> String {
        let mut s = src.header("//");
        write!(
            s,
            "\n/// `yytname`: Bison's name for each symbol kind; terminals come first.\n\
             pub static YYTNAME: [&str; {}] = [\n",
            self.symbols.len()
        )
        .unwrap();
        for sym in &self.symbols {
            writeln!(s, "    {:?},", sym.tag).unwrap();
        }
        write!(
            s,
            "];\n\n\
             /// The signature of each rule, `\"lhs: rhs1 rhs2\"`, spelled as in the\n\
             /// Grammar section of Bison's report (`$end`, `%empty`, `'='`) and\n\
             /// indexed by rule number (decision D16). Rule 0 is unused.\n\
             pub static RULE_SIGNATURES: [&str; {}] = [\n",
            self.signatures.len()
        )
        .unwrap();
        for sig in &self.signatures {
            writeln!(s, "    {sig:?},").unwrap();
        }
        s.push_str("];\n");
        s
    }

    fn render_manifest(&self, src: &Source) -> String {
        let rline = self.table("rline");
        let mut s = src.header("#");
        writeln!(
            s,
            "#\n\
             # One record per rule with an action; the format is described in\n\
             # crates/pg-grammar-tables/generated/{}/README.md.",
            src.feature
        )
        .unwrap();
        for (rule, text) in &self.actions {
            let r = *rule as usize;
            writeln!(
                s,
                "=== {rule} {}\nyyrline {}\nsha256 {}\n{text}",
                self.signatures[r],
                rline[r],
                crate::sha256::hex(text.as_bytes())
            )
            .unwrap();
        }
        s
    }
}

/// The narrowest Rust integer type for `values`, trying unsigned before
/// signed at each width as the spike's skeleton did. (Bison's C skeleton
/// prefers signed types, so the C and Rust types can differ; the values
/// cannot.)
fn narrowest_type(values: &[i64]) -> Option<&'static str> {
    let min = values.iter().copied().min().unwrap_or(0);
    let max = values.iter().copied().max().unwrap_or(0);
    let fits = |lo: i64, hi: i64| lo <= min && max <= hi;
    if fits(0, u8::MAX.into()) {
        Some("u8")
    } else if fits(i8::MIN.into(), i8::MAX.into()) {
        Some("i8")
    } else if fits(0, u16::MAX.into()) {
        Some("u16")
    } else if fits(i16::MIN.into(), i16::MAX.into()) {
        Some("i16")
    } else if fits(i32::MIN.into(), i32::MAX.into()) {
        Some("i32")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::narrowest_type;

    #[test]
    fn narrowest_types() {
        assert_eq!(narrowest_type(&[0, 21]), Some("u8"));
        assert_eq!(narrowest_type(&[-1, 100]), Some("i8"));
        assert_eq!(narrowest_type(&[0, 3435]), Some("u16"));
        assert_eq!(narrowest_type(&[-3012, 6501]), Some("i16"));
        assert_eq!(narrowest_type(&[-5941, 123_318]), Some("i32"));
        assert_eq!(narrowest_type(&[0, 1 << 40]), None);
    }
}
