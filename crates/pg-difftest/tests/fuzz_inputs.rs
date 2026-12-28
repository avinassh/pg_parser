//! Every committed input of the fuzz targets, replayed through the
//! targets' checks for the build's major (TODO.md item 25, decision
//! D109): the seeds that each run starts from, `fuzz/seeds/<target>/`,
//! and the findings, minimized inputs that once failed,
//! `fuzz/findings/<target>/` (`fuzz/findings/README.md`).
//!
//! | Target | Its inputs | Replayed through |
//! |---|---|---|
//! | `lex` | `seeds/lex/`, `findings/lex/` | `pg_difftest::fuzz::lex`, the target's checks, and `LEX_ALLOCATIONS`, its limit on allocations |
//! | `parse` | `seeds/parse/`, `findings/parse/` | `pg_difftest::fuzz::parse`, the target's checks, and `PARSE_ALLOCATIONS` |
//! | `walk` | `seeds/walk/` | `Walker::walk` and `Walker::check`, then, with the `oracle` feature, `Diff::compare` on the walk |
//! | `diff` | `seeds/diff/`, `findings/diff/` | with the `oracle` feature only, `Diff::compare`, its worker this crate's binary |
//!
//! A reduced walk is no longer a walk, so the `walk` target's findings
//! are kept as the `diff` target's. The `cost` target has no inputs of its
//! own: it starts from the `diff` target's seeds, and a slow input that it
//! finds becomes a shape of `pg-difftest bench` or a test of its own
//! (decision D97). Nothing here is timed. The allocations of the `lex`
//! and `parse` targets' inputs are counted, with alloc-count as this
//! binary's global allocator, as the targets count them (TODO.md item 24,
//! decision D114), and so are those of the two targets' shapes, the
//! inputs of 4,096 bytes that `pg-difftest fuzz-allocations` measures
//! besides the statements (`pg_difftest::fuzz::lex_shapes` and
//! `parse_shapes`).
//!
//! `cargo test -p pg-difftest --test fuzz_inputs`, with `--features
//! oracle` for the `diff` target's inputs; for PostgreSQL 19,
//! `--no-default-features --features pg19` or `pg19,oracle`.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use pg_difftest::fuzz::{LEX_ALLOCATIONS, PARSE_ALLOCATIONS};
use pg_difftest::walk::Walker;

#[cfg(feature = "oracle")]
use pg_difftest::fuzz::{Comparison, Diff, settings};
#[cfg(feature = "oracle")]
use pg_parser::{LexConfig, RawParseMode};

// The `lex` and `parse` targets' global allocator, so that each input's
// allocations are counted as the targets count them. Counts are per
// thread, so the tests that run beside each other do not mix theirs.
#[global_allocator]
static ALLOC: alloc_count::Counting = alloc_count::Counting;

/// The files of `fuzz/<kind>/<target>/`, in the order of their names,
/// with their bytes; none if the folder does not exist.
fn files(kind: &str, target: &str) -> Vec<(PathBuf, Vec<u8>)> {
    // crates/pg-difftest, two levels below the repository's root.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("the repository's root");
    let dir = root.join("fuzz").join(kind).join(target);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .map(|entry| entry.expect("a directory entry").path())
        .filter(|path| path.is_file())
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            (path, bytes)
        })
        .collect()
}

/// The seeds of `target`, which must exist, then its findings.
fn inputs(target: &str) -> Vec<(PathBuf, Vec<u8>)> {
    let mut inputs = files("seeds", target);
    assert!(
        !inputs.is_empty(),
        "fuzz/seeds/{target} is missing or empty"
    );
    inputs.extend(files("findings", target));
    inputs
}

/// Run `check` on each input, and fail with the name of each input on
/// which it panicked, after the panic's message.
fn replay(inputs: &[(PathBuf, Vec<u8>)], mut check: impl FnMut(&[u8])) {
    let mut failed = Vec::new();
    for (path, data) in inputs {
        if catch_unwind(AssertUnwindSafe(|| check(data))).is_err() {
            failed.push(path.display().to_string());
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {} inputs failed, each after its message above:\n{}",
        failed.len(),
        inputs.len(),
        failed.join("\n")
    );
}

/// The shapes that `pg-difftest fuzz-allocations` measures, named by
/// their labels as inputs are by their paths.
fn shapes(shapes: Vec<(&str, Vec<u8>)>) -> Vec<(PathBuf, Vec<u8>)> {
    shapes
        .into_iter()
        .map(|(label, data)| (PathBuf::from(format!("shape: {label}")), data))
        .collect()
}

/// The `lex` target's checks on `data`, and its limit on allocations.
fn lex_within_its_limit(data: &[u8]) {
    let (_, counts) = alloc_count::counting(|| pg_difftest::fuzz::lex(data));
    if let Err(e) = LEX_ALLOCATIONS.check(data.len(), counts.bytes) {
        panic!("lex: {e}");
    }
}

/// The `parse` target's checks on `data`, and its limit on allocations.
fn parse_within_its_limit(data: &[u8]) {
    let (_, counts) = alloc_count::counting(|| pg_difftest::fuzz::parse(data));
    if let Err(e) = PARSE_ALLOCATIONS.check(data.len(), counts.bytes) {
        panic!("parse: {e}");
    }
}

#[test]
fn the_lex_targets_inputs_pass_its_checks() {
    replay(&inputs("lex"), lex_within_its_limit);
}

#[test]
fn the_parse_targets_inputs_pass_its_checks() {
    replay(&inputs("parse"), parse_within_its_limit);
}

/// The shapes of 4,096 bytes that `fuzz-allocations` measures pass the
/// checks within the limits (decision D114): on their long lists, chains
/// and nests, a cost that grows faster than the input goes over a limit
/// that a short input stays under.
#[test]
fn the_lex_targets_shapes_stay_under_its_limit() {
    replay(
        &shapes(pg_difftest::fuzz::lex_shapes()),
        lex_within_its_limit,
    );
}

#[test]
fn the_parse_targets_shapes_stay_under_its_limit() {
    replay(
        &shapes(pg_difftest::fuzz::parse_shapes()),
        parse_within_its_limit,
    );
}

#[test]
fn the_walk_targets_inputs_walk_to_the_statements_they_claim() {
    let walker = Walker::new().expect("gram.y's tables");
    #[cfg(feature = "oracle")]
    let mut diff = diff();
    replay(&inputs("walk"), |data| {
        let walk = walker
            .walk(data)
            .unwrap_or_else(|e| panic!("the walker failed: {e}"));
        if let Err(e) = walker.check(&walk) {
            panic!(
                "the walk is not the statement it claims: {e}; in mode {:?}: {:?}",
                walk.mode, walk.sql
            );
        }
        #[cfg(feature = "oracle")]
        agree(&mut diff, &walk.sql, walk.mode, LexConfig::default());
    });
}

#[cfg(feature = "oracle")]
#[test]
fn the_diff_targets_inputs_agree_with_postgresql() {
    let mut diff = diff();
    replay(&inputs("diff"), |data| {
        let Some((&flags, sql)) = data.split_first() else {
            return;
        };
        let (lex, mode) = settings(flags);
        agree(&mut diff, &String::from_utf8_lossy(sql), mode, lex);
    });
}

/// The oracle in a worker process of this crate's binary, as the `diff`
/// and `walk` targets start it.
#[cfg(feature = "oracle")]
fn diff() -> Diff {
    Diff::new(Path::new(env!("CARGO_BIN_EXE_pg-difftest"))).expect("start the worker")
}

/// Panic unless both parsers agree on `sql`, as the `diff` target
/// compares them.
#[cfg(feature = "oracle")]
fn agree(diff: &mut Diff, sql: &str, mode: RawParseMode, lex: LexConfig) {
    match diff.compare(sql, mode, lex) {
        Comparison::Agree => {}
        Comparison::NotComparable(why) => {
            panic!("the oracle died ({why}) in mode {mode:?}, {lex:?}: {sql:?}")
        }
        Comparison::Differs(report) => {
            panic!("a difference from PostgreSQL {}\n{report}", diff.pin())
        }
    }
}
