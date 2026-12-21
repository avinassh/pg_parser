//! The golden file `tests/golden/<major>/node_text.txt` of the build's
//! major (`pg18/`, `pg19/`), shared by the tests that read it (`golden.rs`)
//! and the one that checks and writes it against the oracle
//! (`oracle_roundtrip.rs`). `tests/golden/README.md` describes it.

#![allow(dead_code)]

use std::path::PathBuf;

use pg_lexer::LexConfig;
use pg_lexer::dump::{read_golden, read_input, read_quoted, write_quoted};

/// The golden file of the build's major, relative to the repository root.
pub fn golden() -> String {
    golden_file("crates/pg-node-text", "node_text.txt")
}

/// `<crate>/tests/golden/<major>/<name>` for the build's major.
pub fn golden_file(krate: &str, name: &str) -> String {
    format!(
        "{krate}/tests/golden/{}/{name}",
        pg_grammar_tables::active::FEATURE
    )
}

pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// One case: the SQL, its settings and the text the oracle printed.
pub struct Case {
    pub line: usize,
    pub input: String,
    pub config: LexConfig,
    pub expected: String,
}

/// The golden file's header lines and cases.
pub fn read() -> (Vec<String>, Vec<Case>) {
    let text = std::fs::read_to_string(repo_root().join(golden())).expect("reading node_text.txt");
    let header = text
        .lines()
        .take_while(|l| l.starts_with('#'))
        .map(str::to_owned)
        .collect();
    let cases = read_golden(&text)
        .expect("node_text.txt parses")
        .into_iter()
        .map(|c| Case {
            line: c.line,
            input: c.input,
            config: c.config,
            expected: decode(&c.expected)
                .unwrap_or_else(|e| panic!("node_text.txt line {}: {e}", c.line + 1)),
        })
        .collect();
    (header, cases)
}

/// The header lines and the `INPUT` lines alone, for rewriting the file:
/// an `INPUT` line need not have its expected line yet.
pub fn inputs() -> (Vec<String>, Vec<(usize, String, LexConfig)>) {
    let text = std::fs::read_to_string(repo_root().join(golden())).expect("reading node_text.txt");
    let header = text
        .lines()
        .take_while(|l| l.starts_with('#'))
        .map(str::to_owned)
        .collect();
    let mut inputs = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if let Some(quoted) = line.strip_prefix("INPUT ") {
            let (input, config) =
                read_input(quoted).unwrap_or_else(|e| panic!("node_text.txt line {}: {e}", n + 1));
            inputs.push((n + 1, input, config));
        } else if !(line.starts_with('#') || line.starts_with("  ") || line.trim().is_empty()) {
            panic!("node_text.txt line {}: expected INPUT or a result", n + 1);
        }
    }
    (header, inputs)
}

/// An expected line: the text itself, or, if the text holds a control
/// character (outToken writes a newline as `\` and a newline), the text
/// quoted as `INPUT` lines are. Node text never starts with `"`.
pub fn encode(text: &str) -> String {
    if text.bytes().any(|b| b < 0x20 || b == 0x7f) {
        let mut out = String::new();
        write_quoted(&mut out, text.as_bytes());
        out
    } else {
        text.to_owned()
    }
}

fn decode(line: &str) -> Result<String, String> {
    if !line.starts_with('"') {
        return Ok(line.to_owned());
    }
    let (bytes, rest) = read_quoted(line)?;
    if !rest.is_empty() {
        return Err(format!("text after the quoted result: {rest:?}"));
    }
    String::from_utf8(bytes).map_err(|e| e.to_string())
}
