//! `lexcheck`: compare `pg-lexer` token streams with the oracle's
//! `core_yylex` and `base_yylex`, token by token (code, value, start, end),
//! then the first error (SQLSTATE, message, detail, hint, cursor) and the
//! NOTICEs and WARNINGs in order. Comparing both levels localises a bug to
//! the scanner or the filter.
//!
//! ```text
//! cargo run --release -p pg-difftest --features oracle -- lexcheck \
//!     [--golden] [--regress] [--exhaustive] [--fragments] [--max-len N]
//!     [--show N] [FILE...]
//! ```
//!
//! Input sets (all four when none is named and no file is given):
//!
//! * `--golden`: every input of the golden files in
//!   `crates/pg-lexer/tests/golden/`.
//! * `--regress`: every script in PostgreSQL's `src/test/regress/sql/` at the
//!   pin, from the oracle's source tree in the cache
//!   (`$TURSO_PG_PARSER_CACHE`, by default `~/.cache/turso-pg-parser`), each
//!   as one input and line by line.
//! * `--exhaustive`: every string of up to `--max-len` (default 4) symbols
//!   over [`ALPHABET`], which covers operator trimming, comment starts, the
//!   number rules, dollar tags, string continuation and the U& forms.
//! * `--fragments`: every sequence of one to three of [`FRAGMENTS`] joined
//!   by a space, and every pair joined by nothing and by a newline: the
//!   filter's lookahead, `UESCAPE`, and longer escapes than the exhaustive
//!   set can spell.
//! * `FILE...`: each file as one input and line by line (lossily decoded as
//!   UTF-8, the same text for both sides).
//!
//! Every input runs at both levels under PostgreSQL's default settings. The
//! settings are read only after a quote (scan.l L1265-L1267 copies them;
//! L549 and L564 read `standard_conforming_strings` in `{xqstart}` and
//! `{xusstart}`, L709-L710 `backslash_quote` in `{xeescape}`, L1428-L1453
//! `escape_string_warning` in the escape warnings). So inputs containing
//! `'` also run under each other setting in [`CONFIGS`]; the rest would
//! give the same result there.
//!
//! The summary counts inputs, runs (input, level, settings), tokens compared
//! and differences; `--show` caps how many differences are printed (20).
//! Exit status 1 if there is any difference. New golden cases come from the
//! oracle through the `golden` command, not from here.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use pg_lexer::dump::{read_golden, token_name, write_error, write_quoted, write_token};
use pg_lexer::encoding::char_count;
use pg_lexer::{BackslashQuote, Filter, LexConfig, Lexer, Notice, Severity, Sink, TokenSource};
use pg_oracle::{Gucs, LexLevel, LexRun, Message, TokenValue};

/// The symbols of the exhaustive enumeration: the operator characters, the
/// other `{self}` characters, the three quotes, digits and letters that
/// start radix prefixes, exponents and string prefixes, `_`, `&`, the
/// spaces that matter for continuations, a backslash and one two-byte
/// character.
pub const ALPHABET: [&str; 43] = [
    "~", "!", "@", "#", "^", "&", "|", "`", "?", "+", "-", "*", "/", "%", "<", ">", "=", ",", ".",
    ";", ":", "(", ")", "[", "]", "'", "\"", "$", "0", "1", "9", "a", "e", "x", "b", "o", "_", "E",
    "U", " ", "\n", "\\", "\u{e9}",
];

/// Whole tokens and token starts for `--fragments`: the keywords the filter
/// looks at and behind, U& literals and what may follow `UESCAPE`, escapes,
/// dollar quotes, parameters, numbers, identifiers (one of 70 bytes),
/// operators and comments.
pub const FRAGMENTS: [&str; 77] = [
    "not",
    "NOT",
    "like",
    "ilike",
    "between",
    "in",
    "similar",
    "nulls",
    "first",
    "last",
    "with",
    "without",
    "time",
    "ordinality",
    "format",
    "json",
    "uescape",
    "UESCAPE",
    "select",
    r"U&'a\0061'",
    r"u&'\d83d\de00'",
    r"U&'\D83D'",
    r#"U&"x\0041""#,
    "U&'!0041'",
    r"U&'\'",
    r"U&'\+01F600'",
    "U&''",
    r#"U&"""#,
    LONG_UIDENT,
    r"U&'''\zz'",
    "'!'",
    "'ab'",
    "''",
    "'+'",
    r"'\'",
    "'\u{e9}'",
    r"E'\u0061'",
    r"E'\uD83D\uDE00'",
    r"E'\uD83D'",
    r"E'\uDE00'",
    r"E'\xff'",
    r"E'\377'",
    r"e'\''",
    r"'\''",
    r"'a\nb'",
    "'it''s'",
    "b'01'",
    "x'1F'",
    "n'x'",
    "'abc",
    "'a'\n'b'",
    "$$a$$",
    "$q$a$q$",
    "$q$a",
    "$1",
    "$1a",
    "$2147483648",
    "1",
    "1.5e3",
    "0x1F",
    "0b",
    "1_000",
    "2147483648",
    ".5",
    "1..2",
    "1e",
    "a",
    r#""A""#,
    r#""""#,
    LONG_IDENT,
    "+-",
    "!=-",
    "/*c*/",
    "--c\n",
    "\u{e9}",
    "::",
    ";",
];

const LONG_IDENT: &str = "abcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghij";
const LONG_UIDENT: &str =
    r#"U&"abcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghij\0061bcdefghij""#;

/// One combination of settings: its name in reports, and the same settings
/// for each side.
pub struct Config {
    pub name: &'static str,
    pub ours: LexConfig,
    pub oracle: Gucs,
}

const fn config(name: &'static str, scs: bool, bq: BackslashQuote, esw: bool) -> Config {
    Config {
        name,
        ours: LexConfig {
            standard_conforming_strings: scs,
            backslash_quote: bq,
            escape_string_warning: esw,
        },
        oracle: Gucs {
            standard_conforming_strings: scs,
            backslash_quote: match bq {
                BackslashQuote::Off => pg_oracle::BackslashQuote::Off,
                BackslashQuote::On => pg_oracle::BackslashQuote::On,
                BackslashQuote::SafeEncoding => pg_oracle::BackslashQuote::SafeEncoding,
            },
            escape_string_warning: esw,
        },
    }
}

/// The default first; the others run only on inputs with a quote.
pub const CONFIGS: [Config; 7] = [
    config("default", true, BackslashQuote::SafeEncoding, true),
    config("scs=off", false, BackslashQuote::SafeEncoding, true),
    config("backslash_quote=off", true, BackslashQuote::Off, true),
    config(
        "escape_string_warning=off",
        true,
        BackslashQuote::SafeEncoding,
        false,
    ),
    config(
        "scs=off,backslash_quote=off",
        false,
        BackslashQuote::Off,
        true,
    ),
    config(
        "scs=off,backslash_quote=on",
        false,
        BackslashQuote::On,
        true,
    ),
    config(
        "scs=off,escape_string_warning=off",
        false,
        BackslashQuote::SafeEncoding,
        false,
    ),
];

pub fn run(args: &[String]) -> super::CmdResult {
    let mut sets = Vec::new();
    let mut files = Vec::new();
    let mut max_len = 4;
    let mut show = 20;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--golden" | "--regress" | "--exhaustive" | "--fragments" => sets.push(arg.as_str()),
            "--max-len" | "--show" => {
                let value = args
                    .next()
                    .and_then(|v| v.parse::<usize>().ok())
                    .ok_or_else(|| format!("lexcheck: {arg} needs a number"))?;
                if arg == "--max-len" {
                    max_len = value;
                } else {
                    show = value;
                }
            }
            flag if flag.starts_with('-') => {
                return Err(format!("lexcheck: unknown flag {flag:?}"));
            }
            file => files.push(PathBuf::from(file)),
        }
    }
    if !cfg!(feature = "oracle") {
        return Err("lexcheck needs the oracle: \
             cargo run --release -p pg-difftest --features oracle -- lexcheck"
            .into());
    }
    if sets.is_empty() && files.is_empty() {
        sets = vec!["--golden", "--regress", "--exhaustive", "--fragments"];
    }

    let mut checker = Checker {
        show,
        ..Checker::default()
    };
    let started = Instant::now();
    for set in sets {
        let before = checker.totals();
        let set_start = Instant::now();
        let label = match set {
            "--golden" => {
                for input in golden_inputs()? {
                    checker.check(&input);
                }
                "golden inputs".to_owned()
            }
            "--regress" => {
                let dir = regress_dir()?;
                let mut scripts = std::fs::read_dir(&dir)
                    .map_err(|e| format!("lexcheck: {}: {e}", dir.display()))?
                    .filter_map(|entry| entry.ok().map(|e| e.path()))
                    .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
                    .collect::<Vec<_>>();
                scripts.sort();
                for script in &scripts {
                    checker.check_file(script)?;
                }
                format!("{} regression scripts, whole and by line", scripts.len())
            }
            "--fragments" => {
                fragments(|input| checker.check(input));
                format!("sequences of up to 3 of {} fragments", FRAGMENTS.len())
            }
            _ => {
                enumerate(max_len, |input| checker.check(input));
                format!(
                    "every string of up to {max_len} of {} symbols",
                    ALPHABET.len()
                )
            }
        };
        checker.report(&label, before, set_start);
    }
    if !files.is_empty() {
        let before = checker.totals();
        let set_start = Instant::now();
        for file in &files {
            checker.check_file(file)?;
        }
        checker.report(
            &format!("{} file(s), whole and by line", files.len()),
            before,
            set_start,
        );
    }
    let (inputs, runs, tokens, differences) = checker.totals();
    println!(
        "lexcheck: total: {inputs} inputs, {runs} runs, {tokens} tokens compared, \
         {differences} differences in {:.1}s ({})",
        started.elapsed().as_secs_f64(),
        pg_oracle::pin()
    );
    if differences > 0 {
        return Err(format!("{differences} difference(s) from the oracle"));
    }
    Ok(())
}

/// Every input of the lexer's golden files.
fn golden_inputs() -> Result<Vec<String>, String> {
    let dir = workspace_root()?.join("crates/pg-lexer/tests/golden");
    let mut inputs = Vec::new();
    for name in [
        "core_yylex_cases.txt",
        "base_yylex_core_cases.txt",
        "base_yylex_filter_cases.txt",
    ] {
        let path = dir.join(name);
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("lexcheck: {}: {e}", path.display()))?;
        let cases = read_golden(&text).map_err(|e| format!("lexcheck: {name}: {e}"))?;
        inputs.extend(cases.into_iter().map(|case| case.input));
    }
    Ok(inputs)
}

fn workspace_root() -> Result<PathBuf, String> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .map(Path::to_path_buf)
        .ok_or_else(|| "lexcheck: cannot find the workspace root".into())
}

/// `src/test/regress/sql` of the source tree the oracle was built from
/// (crates/pg-oracle/scripts/build-pg.sh puts it in the cache).
fn regress_dir() -> Result<PathBuf, String> {
    let cache = match std::env::var_os("TURSO_PG_PARSER_CACHE") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME").ok_or("lexcheck: HOME is not set")?)
            .join(".cache/turso-pg-parser"),
    };
    let pin = pg_oracle::pin().replace(' ', "-");
    let dir = cache
        .join("postgres")
        .join(pin)
        .join("src/test/regress/sql");
    if dir.is_dir() {
        Ok(dir)
    } else {
        Err(format!(
            "lexcheck: no regression scripts at {} (build the oracle first)",
            dir.display()
        ))
    }
}

/// Call `f` on every string of `0..=max_len` symbols of [`ALPHABET`].
fn enumerate(max_len: usize, mut f: impl FnMut(&str)) {
    let mut digits = Vec::with_capacity(max_len);
    let mut input = String::new();
    loop {
        input.clear();
        for &d in &digits {
            input.push_str(ALPHABET[d]);
        }
        f(&input);
        // Odometer: increment the last digit, carrying leftwards; when every
        // digit wraps, grow by one.
        let mut i = digits.len();
        loop {
            if i == 0 {
                if digits.len() == max_len {
                    return;
                }
                digits.insert(0, 0);
                break;
            }
            i -= 1;
            digits[i] += 1;
            if digits[i] < ALPHABET.len() {
                break;
            }
            digits[i] = 0;
        }
    }
}

/// Call `f` on every sequence of one to three [`FRAGMENTS`] joined by a
/// space, then on every pair joined by nothing and by a newline.
fn fragments(mut f: impl FnMut(&str)) {
    let mut input = String::new();
    for a in FRAGMENTS {
        f(a);
        for b in FRAGMENTS {
            for separator in [" ", "", "\n"] {
                input.clear();
                input.extend([a, separator, b]);
                f(&input);
            }
            for c in FRAGMENTS {
                input.clear();
                input.extend([a, " ", b, " ", c]);
                f(&input);
            }
        }
    }
}

/// A lexer run rendered item by item in the golden format, so that the two
/// sides compare as strings and a difference prints readably.
#[derive(PartialEq, Eq)]
struct Rendered {
    tokens: Vec<String>,
    error: Option<String>,
    notices: Vec<String>,
}

#[derive(Default)]
struct Checker {
    inputs: u64,
    runs: u64,
    tokens: u64,
    differences: u64,
    show: usize,
}

impl Checker {
    fn totals(&self) -> (u64, u64, u64, u64) {
        (self.inputs, self.runs, self.tokens, self.differences)
    }

    fn report(&self, label: &str, before: (u64, u64, u64, u64), started: Instant) {
        let (inputs, runs, tokens, differences) = self.totals();
        println!(
            "lexcheck: {label}: {} inputs, {} runs, {} tokens compared, {} differences in {:.1}s",
            inputs - before.0,
            runs - before.1,
            tokens - before.2,
            differences - before.3,
            started.elapsed().as_secs_f64()
        );
    }

    /// The file as one input, then each of its lines.
    fn check_file(&mut self, path: &Path) -> Result<(), String> {
        let bytes =
            std::fs::read(path).map_err(|e| format!("lexcheck: {}: {e}", path.display()))?;
        let text = String::from_utf8_lossy(&bytes);
        self.check(&text);
        for line in text.lines() {
            self.check(line);
        }
        Ok(())
    }

    fn check(&mut self, input: &str) {
        self.inputs += 1;
        let configs = if input.contains('\'') {
            &CONFIGS[..]
        } else {
            &CONFIGS[..1]
        };
        for config in configs {
            for level in [LexLevel::Core, LexLevel::Filtered] {
                self.runs += 1;
                let ours = ours(input, level, config.ours);
                let oracle = oracle(pg_oracle::lex(input, level, config.oracle));
                self.tokens += ours.tokens.len().min(oracle.tokens.len()) as u64;
                if ours != oracle {
                    self.differences += 1;
                    if self.differences <= self.show as u64 {
                        print_difference(input, level, config, &ours, &oracle);
                    }
                }
            }
        }
    }
}

fn ours(input: &str, level: LexLevel, cfg: LexConfig) -> Rendered {
    let mut buf = Vec::new();
    let mut notices = Vec::new();
    let lexer = Lexer::new(input, cfg);
    let source = lexer.source();
    let mut tokens: Box<dyn TokenSource + '_> = match level {
        LexLevel::Core => Box::new(lexer),
        LexLevel::Filtered => Box::new(Filter::new(lexer)),
    };
    let mut rendered = Rendered {
        tokens: Vec::new(),
        error: None,
        notices: Vec::new(),
    };
    loop {
        let mut sink = Sink {
            buf: &mut buf,
            notices: &mut notices,
        };
        match tokens.next_token(&mut sink) {
            Ok(token) => {
                let mut item = String::new();
                write_token(&mut item, &token, source, &buf);
                rendered.tokens.push(item);
                if token.code == 0 {
                    break;
                }
            }
            Err(err) => {
                let mut item = String::new();
                write_error(&mut item, &err, source);
                rendered.error = Some(item);
                break;
            }
        }
    }
    rendered.notices = notices.iter().map(|n| our_notice(n, source)).collect();
    rendered
}

fn our_notice(notice: &Notice, source: &str) -> String {
    let severity = match notice.severity {
        Severity::Notice => "NOTICE",
        Severity::Warning => "WARNING",
    };
    let cursor = notice.position.map_or(0, |p| {
        let bytes = source.as_bytes();
        char_count(&bytes[..(p as usize).min(bytes.len())]) + 1
    });
    let mut out = String::new();
    write_message(
        &mut out,
        severity,
        notice.sqlstate.as_str(),
        &notice.message,
        cursor as i64,
        notice.detail.as_deref(),
        notice.hint.as_deref(),
    );
    out
}

/// The oracle's run in the same rendering. Its input stops at the first NUL,
/// as ours does, so offsets refer to the same text.
fn oracle(run: LexRun) -> Rendered {
    let tokens = run
        .tokens
        .iter()
        .map(|token| {
            let mut out = format!("{}@{}..{}", token_name(token.code), token.start, token.end);
            match &token.value {
                TokenValue::None => {}
                TokenValue::Int(i) => {
                    let _ = write!(out, " i={i}");
                }
                TokenValue::Str(bytes) => {
                    out.push_str(" s=");
                    write_quoted(&mut out, bytes);
                }
                TokenValue::Keyword(keyword) => {
                    out.push_str(" k=");
                    write_quoted(&mut out, keyword.as_bytes());
                }
            }
            out
        })
        .collect();
    let message = |m: &Message| {
        let mut out = String::new();
        write_message(
            &mut out,
            m.severity,
            &m.sqlstate,
            &m.message,
            i64::from(m.cursor),
            m.detail.as_deref(),
            m.hint.as_deref(),
        );
        out
    };
    Rendered {
        tokens,
        error: run.error.as_ref().map(message),
        notices: run.notices.iter().map(message).collect(),
    }
}

/// `<SEVERITY> <sqlstate> "<message>" cursor=<n>[ detail="..."][ hint="..."]`;
/// for errors this is what `pg_lexer::dump::write_error` writes.
fn write_message(
    out: &mut String,
    severity: &str,
    sqlstate: &str,
    message: &str,
    cursor: i64,
    detail: Option<&str>,
    hint: Option<&str>,
) {
    let _ = write!(out, "{severity} {sqlstate} ");
    write_quoted(out, message.as_bytes());
    let _ = write!(out, " cursor={cursor}");
    if let Some(detail) = detail {
        out.push_str(" detail=");
        write_quoted(out, detail.as_bytes());
    }
    if let Some(hint) = hint {
        out.push_str(" hint=");
        write_quoted(out, hint.as_bytes());
    }
}

fn print_difference(
    input: &str,
    level: LexLevel,
    config: &Config,
    ours: &Rendered,
    oracle: &Rendered,
) {
    let mut quoted = String::new();
    let shown = if input.len() > 300 {
        let mut end = 300;
        while !input.is_char_boundary(end) {
            end -= 1;
        }
        &input[..end]
    } else {
        input
    };
    write_quoted(&mut quoted, shown.as_bytes());
    let level = match level {
        LexLevel::Core => "core_yylex",
        LexLevel::Filtered => "base_yylex",
    };
    println!(
        "DIFFERENCE {level} {} input={quoted}{}",
        config.name,
        if shown.len() < input.len() {
            " (truncated)"
        } else {
            ""
        }
    );
    let first = ours
        .tokens
        .iter()
        .zip(&oracle.tokens)
        .position(|(a, b)| a != b)
        .unwrap_or(ours.tokens.len().min(oracle.tokens.len()));
    let from = first.saturating_sub(2);
    let window = |tokens: &[String]| {
        tokens
            .get(from..)
            .unwrap_or_default()
            .iter()
            .take(5)
            .cloned()
            .collect::<Vec<_>>()
            .join(" ")
    };
    if ours.tokens != oracle.tokens {
        println!("  tokens from #{from}:");
        println!("    ours:   {}", window(&ours.tokens));
        println!("    oracle: {}", window(&oracle.tokens));
    }
    if ours.error != oracle.error {
        println!("  error:");
        println!("    ours:   {}", ours.error.as_deref().unwrap_or("none"));
        println!("    oracle: {}", oracle.error.as_deref().unwrap_or("none"));
    }
    if ours.notices != oracle.notices {
        println!("  notices:");
        println!("    ours:   {}", ours.notices.join(" | "));
        println!("    oracle: {}", oracle.notices.join(" | "));
    }
}
