//! `golden`: check the golden files against the oracle, or write their
//! expected lines from it.
//!
//! ```text
//! cargo run -p pg-difftest --features oracle -- golden [--write] [<file>...]
//! ```
//!
//! Without files it takes all of them: the three token-stream files in
//! `crates/pg-lexer/tests/golden/` and `crates/pg-parser/tests/golden/parse.txt`.
//! The file name says what runs: `core_yylex*` runs `pg_oracle::lex` at
//! [`LexLevel::Core`], `base_yylex*` at [`LexLevel::Filtered`], and `parse*`
//! runs `pg_oracle::parse`, all with PostgreSQL's default settings.
//!
//! Without `--write` it prints every case whose expected line differs from
//! the oracle's, and fails if there is one. With `--write` it replaces each
//! expected line with the oracle's and adds one after any `INPUT` line that
//! has none, so a new case is written as its `INPUT` line alone. Comment
//! lines are kept as they are; the provenance they state is the writer's to
//! keep true.
//!
//! The rendering is the canonical format of `pg_lexer::dump` and, for
//! `parse.txt`, the format in `crates/pg-parser/tests/golden/README.md`.
//! Neither has NOTICEs yet (TODO(M2), `pg_lexer::dump`).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use pg_lexer::dump::{read_quoted, token_name, write_quoted};
use pg_oracle::{Gucs, LexLevel, LexRun, Message, ParseVerdict, RawParseMode, TokenValue};

pub fn run(args: &[String]) -> super::CmdResult {
    let mut write = false;
    let mut files = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--write" => write = true,
            flag if flag.starts_with('-') => return Err(format!("golden: unknown flag {flag:?}")),
            file => files.push(PathBuf::from(file)),
        }
    }
    if !cfg!(feature = "oracle") {
        return Err("golden needs the oracle: \
             cargo run -p pg-difftest --features oracle -- golden"
            .into());
    }
    if files.is_empty() {
        // Relative to the workspace root, which is where cargo runs tests and
        // where the commands in AGENT.md are run.
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .ok_or("golden: cannot find the workspace root")?;
        files = DEFAULT_FILES
            .iter()
            .map(|f| match std::env::current_dir() {
                Ok(cwd) if cwd == root => PathBuf::from(f),
                _ => root.join(f),
            })
            .collect();
    }
    let mut differences = 0;
    for file in &files {
        differences += golden_file(file, write)?;
    }
    if differences > 0 {
        return Err(format!(
            "{differences} expected line(s) differ from the oracle ({})",
            pg_oracle::pin()
        ));
    }
    Ok(())
}

const DEFAULT_FILES: [&str; 4] = [
    "crates/pg-lexer/tests/golden/core_yylex_cases.txt",
    "crates/pg-lexer/tests/golden/base_yylex_core_cases.txt",
    "crates/pg-lexer/tests/golden/base_yylex_filter_cases.txt",
    "crates/pg-parser/tests/golden/parse.txt",
];

#[derive(Clone, Copy)]
enum Kind {
    Lex(LexLevel),
    Parse,
}

fn kind_of(file: &Path) -> Result<Kind, String> {
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if name.starts_with("core_yylex") {
        Ok(Kind::Lex(LexLevel::Core))
    } else if name.starts_with("base_yylex") {
        Ok(Kind::Lex(LexLevel::Filtered))
    } else if name.starts_with("parse") {
        Ok(Kind::Parse)
    } else {
        Err(format!(
            "{}: the name must start with core_yylex, base_yylex or parse",
            file.display()
        ))
    }
}

/// Checks or writes one file; returns how many expected lines differed (in
/// check mode) or were missing.
fn golden_file(file: &Path, write: bool) -> Result<usize, String> {
    let kind = kind_of(file)?;
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut out = String::with_capacity(text.len());
    let mut cases = 0;
    let mut differences = 0;
    let mut lines = text.lines().enumerate().peekable();
    while let Some((n, line)) = lines.next() {
        if line.starts_with("  ") {
            return Err(format!(
                "{}:{}: a result line must follow its INPUT line directly",
                file.display(),
                n + 1
            ));
        }
        out.push_str(line);
        out.push('\n');
        let Some(quoted) = line.strip_prefix("INPUT ") else {
            continue;
        };
        let (input, rest) =
            read_quoted(quoted).map_err(|e| format!("{}:{}: {e}", file.display(), n + 1))?;
        if !rest.is_empty() {
            return Err(format!(
                "{}:{}: trailing text {rest:?}",
                file.display(),
                n + 1
            ));
        }
        let input = String::from_utf8(input)
            .map_err(|e| format!("{}:{}: input is not UTF-8: {e}", file.display(), n + 1))?;
        cases += 1;
        let oracle = render(kind, &input);
        let expected = match lines.peek() {
            Some((_, next)) if next.starts_with("  ") => {
                let expected = &next[2..];
                lines.next();
                Some(expected)
            }
            _ => None,
        };
        if expected != Some(oracle.as_str()) {
            differences += 1;
            if !write {
                println!(
                    "{}:{}: INPUT {quoted}\n  expected {}\n  oracle   {oracle}",
                    file.display(),
                    n + 1,
                    expected.unwrap_or("(none)")
                );
            }
        }
        let _ = writeln!(out, "  {oracle}");
    }
    if write {
        if out != text {
            std::fs::write(file, out).map_err(|e| format!("{}: {e}", file.display()))?;
        }
        println!(
            "{}: {cases} cases, {differences} expected line(s) written",
            file.display()
        );
        return Ok(0);
    }
    println!(
        "{}: {cases} cases, {differences} differ from the oracle",
        file.display()
    );
    Ok(differences)
}

fn render(kind: Kind, input: &str) -> String {
    match kind {
        Kind::Lex(level) => render_lex(&pg_oracle::lex(input, level, Gucs::default())),
        Kind::Parse => render_parse(&pg_oracle::parse(
            input,
            RawParseMode::Default,
            Gucs::default(),
        )),
    }
}

/// One line in the canonical token-dump format (`pg_lexer::dump`).
fn render_lex(run: &LexRun) -> String {
    let mut out = String::new();
    for token in &run.tokens {
        if !out.is_empty() {
            out.push(' ');
        }
        let _ = write!(
            out,
            "{}@{}..{}",
            token_name(token.code),
            token.start,
            token.end
        );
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
    }
    if let Some(error) = &run.error {
        if !out.is_empty() {
            out.push(' ');
        }
        render_error(&mut out, error);
    }
    out
}

/// `OK stmts=[loc:len ...]` or the error, as in `parse.txt`.
fn render_parse(verdict: &ParseVerdict) -> String {
    let mut out = String::new();
    match verdict {
        ParseVerdict::Accept { stmts, .. } => {
            out.push_str("OK stmts=[");
            for (i, (location, len)) in stmts.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                let _ = write!(out, "{location}:{len}");
            }
            out.push(']');
        }
        ParseVerdict::Reject { error, .. } => render_error(&mut out, error),
    }
    out
}

/// `ERROR <sqlstate> "<message>" cursor=<n>[ detail="..."][ hint="..."]`, as
/// `pg_lexer::dump::write_error` writes our own errors.
fn render_error(out: &mut String, error: &Message) {
    let _ = write!(out, "ERROR {} ", error.sqlstate);
    write_quoted(out, error.message.as_bytes());
    let _ = write!(out, " cursor={}", error.cursor);
    if let Some(detail) = &error.detail {
        out.push_str(" detail=");
        write_quoted(out, detail.as_bytes());
    }
    if let Some(hint) = &error.hint {
        out.push_str(" hint=");
        write_quoted(out, hint.as_bytes());
    }
}
