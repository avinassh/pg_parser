//! `cargo xtask <command>`: code generation and repository maintenance.
//!
//! | Command | Milestone | Writes |
//! |---|---|---|
//! | `gen-grammar --pg 18` | M0 (done) | `crates/pg-grammar-tables/generated/pg18/*` by running the pinned Bison 3.8.2 with `xtask/skeleton/rust.m4` on the vendored gram.y |
//! | `gen-keywords --pg 18` | M2 (done) | `crates/pg-lexer/src/generated/pg18/keywords.rs` from kwlist.h, with PostgreSQL's own perfect hash (`PerfectHash.pm` algorithm) |
//! | `gen-ast --pg 18` | M3 (done) | `crates/pg-ast/generated/pg18/*`: the node types gram.y can construct, from the vendored node headers, gram.y and makefuncs.c (`c_header.rs` reads the headers as gen_node_support.pl does) |
//! | `gen-node-text --pg 18` | M3 (done) | `crates/pg-node-text/generated/pg18/fields.rs`: field access by position (`get`, `make`) for pg-node-text's table-driven writer and reader, from gen-ast's model |
//! | `gen-errors --pg 18` | M4 (done) | `crates/pg-lexer/src/generated/pg18/errcodes.rs`: a constant per SQLSTATE of errcodes.txt, named as errcodes.h names it; `sites.rs`: a constant per error site (`ereport`, `elog` or yyerror-style call) of gram.y, scan.l, parser.c and the helpers of other files the port reproduces, named by file and line, and `SITES`, the table of them |
//! | `gen-actions --pg 18` | M3 (done) | `crates/pg-parser/src/actions/generated/pg18/*`: gram.y's actions translated to Rust from `actions.manifest` (`gen_actions.rs`), with the dispatcher, the registry, the slot accessors and the list of actions left to port by hand |
//! | `check-fresh` | M0 (done) | nothing: checks `vendor/` against its SHA256SUMS, regenerates everything into a temp dir and fails on any diff (CI) |
//! | `check-cites` | TODO item 11 | nothing: checks each citation of PostgreSQL's source (`scan.l L1140-L1152`) in the code and docs against the vendored file it names and the lines it cites (`cites.rs`; CI's check-fresh job) |
//! | `vendor --pg 18` | done | runs `scripts/vendor-pg.sh pg18` |
//! | `bump-pin --pg 18 <tag>` | M7 (done) | `pins.tsv`, `vendor/postgres/pg18/` and every generator's output for another release of the same major (the tag's commit from `git ls-remote`), and when that major is the oldest, the other majors' `gen-errors` and `gen-actions` output, whose site names are its lines; prints the vendored files and the actions whose C changed, hand ports marked, the error sites renamed, added or removed, and the checks to run next (`bump.rs`) |
//! | `add-major --pg 19 <tag>` | M7 (done) | the same for a major `pins.tsv` does not have yet, compared with the newest major before it; the hand-written side is a checklist (AGENT.md) |
//! | `automaton-diff <old> <new> [--states FILE]` | TODO.md item 34 (done) | nothing but `FILE`: runs Bison on two gram.y files, each a major's vendored one (`18`) or a path, matches their automata's states, and prints the states, rules and symbols that changed, with `FILE` the (state, lookahead) actions of the new one that differ, for `pg-difftest sentences --set actions --states` (`automaton.rs`, decision D94); `bump-pin` and `add-major` print the same and write both under `target/xtask/` |
//! | `panics --pg 18 [--list]` | TODO.md item 10 (done) | nothing: builds pg-parser's `panic_probe` example with line tables in `target/panics/`, finds every call in the compiled code of the four parser crates and pg-deparse that can panic, and fails unless each matches a reason in `xtask/panics.tsv` and each entry matches a call (CI; `panics.rs`, decision D88) |
//! | `stack-sizes --pg 18 [--dev] [--top N] [--toolchain NAME]` | TODO.md item 9 (done) | nothing: builds the same example with `-Z emit-stack-sizes` on a pinned nightly, through rustup, in `target/stack-sizes/`, and prints the largest frames of the functions of the four parser crates and pg-deparse, as `llvm-readobj --stack-sizes` reads them (CI; `stack_sizes.rs`, decision D89) |
//! | `c-coverage --pg 18 [--write] [--no-run]` | TODO.md item 12 (done for PostgreSQL's C) | `target/c-coverage/` (and with `--write`, `crates/pg-difftest/baselines/pg18-c-coverage.tsv`): builds a copy of the oracle's tree with gcc's gcov counters and call graphs (`crates/pg-oracle/scripts/coverage-pg.sh`), runs `pg-difftest check` against it, gathers the counts with lcov, and fails unless each line and branch of the C that `raw_parser` reaches and check does not run matches an entry of the record, which gives each a reason (CI; `c_coverage.rs`, decision D99) |
//!
//! Generators must be deterministic (sorted output, no timestamps, no
//! absolute paths) so `check-fresh` can diff byte for byte.

mod automaton;
mod bison;
mod bump;
mod c_coverage;
mod c_header;
mod cfg;
mod cites;
mod fresh;
mod gen_actions;
mod gen_ast;
mod gen_errors;
mod gen_grammar;
mod gen_keywords;
mod gen_node_text;
mod panics;
mod pin;
mod sha256;
mod stack_sizes;
mod tmp;
mod vendored;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

type CmdResult = Result<(), String>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, rest)) = args.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let root = repo_root();
    let result = match cmd.as_str() {
        "gen-grammar" => pg_feature(rest).and_then(|pg| gen_grammar::run(&root, &pg)),
        "gen-keywords" => pg_feature(rest).and_then(|pg| gen_keywords::run(&root, &pg)),
        "gen-ast" => pg_feature(rest).and_then(|pg| gen_ast::run(&root, &pg)),
        "gen-node-text" => pg_feature(rest).and_then(|pg| gen_node_text::run(&root, &pg)),
        "gen-errors" => pg_feature(rest).and_then(|pg| gen_errors::run(&root, &pg)),
        "gen-actions" => pg_feature(rest).and_then(|pg| gen_actions::run(&root, &pg)),
        "check-fresh" => fresh::run(&root),
        "check-cites" => cites::run(&root),
        "vendor" => pg_feature(rest).and_then(|pg| vendor(&root, &pg)),
        "bump-pin" => bump::bump_pin(&root, rest),
        "add-major" => bump::add_major(&root, rest),
        "automaton-diff" => automaton::run(&root, rest),
        "panics" => panics::run(&root, rest),
        "stack-sizes" => stack_sizes::run(&root, rest),
        "c-coverage" => c_coverage::run(&root, rest),
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        other => Err(format!("unknown command {other:?}\n{USAGE}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}

const USAGE: &str = "usage: cargo xtask <gen-grammar|gen-keywords|gen-ast|gen-node-text|gen-errors|gen-actions|check-fresh|check-cites|vendor> [--pg 18]
       cargo xtask <bump-pin|add-major> --pg <major> <tag>
       cargo xtask automaton-diff <old> <new> [--states FILE]
       cargo xtask panics [--pg 18] [--list]
       cargo xtask stack-sizes [--pg 18] [--dev] [--top N] [--toolchain NAME]
       cargo xtask c-coverage [--pg 18] [--write] [--no-run]";

/// The major that `--pg` defaults to: the crates' default feature.
const DEFAULT_MAJOR: u32 = 18;

/// The repository root (the parent of `xtask/`).
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the repository root")
        .to_path_buf()
}

/// Parse `--pg <major>` (default [`DEFAULT_MAJOR`]) into a feature name
/// such as `pg18`.
fn pg_feature(args: &[String]) -> Result<String, String> {
    match args {
        [] => Ok(format!("pg{DEFAULT_MAJOR}")),
        [flag, major] if flag == "--pg" && major.chars().all(|c| c.is_ascii_digit()) => {
            Ok(format!("pg{major}"))
        }
        _ => Err(format!("expected `--pg <major>`, got {args:?}")),
    }
}

/// `vendor --pg 18`: refresh `vendor/postgres/pg18` from the pin.
fn vendor(root: &Path, feature: &str) -> CmdResult {
    let status = std::process::Command::new(root.join("scripts/vendor-pg.sh"))
        .arg(feature)
        .status()
        .map_err(|e| format!("running scripts/vendor-pg.sh: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("scripts/vendor-pg.sh failed: {status}"))
    }
}
