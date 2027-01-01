//! `stack`: the most native stack that the parser's and the deparser's
//! entry points use, on every input set and on fuzz corpora (decision D89).
//!
//! Nothing in either recurses over its input (rule 5, decision D21),
//! so the stack that a call uses depends on the path that its input takes
//! through the code, not on how long or how deep the input is. The number
//! to know is the most that any input needs, and which input that is. For
//! each entry point (an engine) and each input set:
//!
//! 1. A worker, `pg-difftest stack-worker ENGINE SIZE`, reads a batch of
//!    inputs from its standard input and runs the engine on each, on one
//!    thread of `SIZE` bytes of stack, below a frame of [`PAD`] bytes. An
//!    input that needs more stack than is left overflows it, and Rust
//!    aborts the process: the batch fails at that size.
//! 2. The engine's floor is the smallest size on which a worker runs it
//!    with its entry point swapped for a stand-in that returns at once
//!    (`--floor`): the thread, its loop, the padding and the frame of
//!    the function that calls the entry point, which holds the result.
//!    The padding keeps every size tried above the smallest stack that a
//!    thread can have, which the standard library would put in its place.
//! 3. For each set, the floor plus 1 KiB, 2 KiB, 4 KiB and so on, until
//!    every input runs, then bisection down to [`STEP`] bytes, find the
//!    smallest size on which every input of the set runs. When some batch
//!    fails at a size, a batch that runs there holds no input that needs
//!    the most, so only the inputs of the failed batches go on to the next
//!    size, in smaller batches. At the end, the input that needs the most
//!    is alone in its batch, or follows the fewest inputs it needs before
//!    it.
//!
//! The command reports that size less the engine's floor: the stack below
//! the engine's frame, that is, what the entry point uses, its own frame
//! included, or what the reads of its output use after it, whichever is
//! more. The entry points are called through pointers that the compiler
//! cannot see, so that no binary inlines them into the engine, where they
//! would share its frame. Without that, the same parser measured 1.7 KiB
//! less in a binary that inlined `parse`.
//!
//! An input's need can depend on the inputs that ran before it in its
//! worker. The deepest frames are often glibc's `malloc`, under a `Vec`
//! that grows, and whether `realloc` grows a block in place or calls
//! `_int_malloc` depends on the heap that the earlier inputs left. So the
//! batches of each round are the same on every machine ([`BATCHES`]), and
//! when an input needs more after others than alone, the report says after
//! how many.
//!
//! ```text
//!   a thread of SIZE bytes             <- top
//!   +------------------------------+
//!   | the thread's start, TLS      |  \
//!   | padded(): PAD bytes          |   | the engine's floor, with a
//!   | each(): the batch's loop     |   | stand-in for the entry point
//!   | run_parse() or the like      |  /
//!   +------------------------------+
//!   | the entry point and below,   |  <- what is measured
//!   | then the reads of its output |
//!   +------------------------------+
//!   | (unused)                     |
//!   +------------------------------+  guard page: touching it aborts
//! ```
//!
//! | Engine | What it runs on each input |
//! |---|---|
//! | `parse` | `pg_parser::parse`, then what turso reads from its output: each statement's text and a walk of its tree through the view, `max_depth` and a clone of the arena (decision D77); on an error, its text and cursor |
//! | `reused` | the same through a `Parser` that the worker keeps from one input to the next, as a server keeps one per connection: `Parser::parse`, the same reads, then `recycle` |
//! | `scan` | `pg_lexer::scan` (decision D61) and each token's keyword |
//! | `deparse` | `pg_deparse::deparse` on the input's tree, then `deparse_stmt`, `deparse_expr` and `deparse_type`, each on the tree's nodes in turn until it prints one (decision D101). The worker parses its inputs before the measure starts, on another thread; one that the parser rejects has no tree |
//!
//! The sets are `check`'s, chosen with the same flags, and `--fuzz DIR`
//! adds the files of a fuzz corpus, each read as the `parse` fuzz target
//! reads its input (its first byte chooses the scanner settings and the
//! parse mode). Without flags, it measures the sets that `check` reads
//! without flags; the `depth` set needs the oracle, which finds the stack
//! limits.
//!
//! Each size too small for an input aborts a worker: on `check`'s sets,
//! about 7,300 of 22,000 workers in a release build and 21,000 of 37,000
//! in a debug one, before `prefixes` and `edits` (decision D124), which
//! add more. Where the kernel pipes core dumps to a program
//! (`/proc/sys/kernel/core_pattern` starts with `|`, as for
//! systemd-coredump or apport), that program runs for each, which can make
//! the run ten times longer, and the command says so when it starts. With
//! a file name for the pattern instead, as CI's `stack` job sets it, a
//! limit of 0 on core files (`ulimit -c 0`) skips the dump.
//!
//! The measure depends on the compiler, its version and the profile, on
//! the target, and on its C library, whose `malloc` ends the deepest
//! paths: decision D89 gives the numbers, for the toolchain and the runner
//! that CI's `stack` job pins. The run fails when an engine needs more
//! than the budget of the build's profile ([`BUDGET_RELEASE`],
//! [`BUDGET_DEBUG`]), or than `--budget BYTES`.

use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use pg_ast::view::NodeRef;
use pg_ast::{Ast, ListId, ListRef, NodeId};
use pg_deparse::DeparseError;
use pg_lexer::diag::errcodes::ERRCODE_INTERNAL_ERROR;
use pg_lexer::{BackslashQuote, LexConfig, PgError, Scan, ScanFailure, Site};
use pg_parser::{ParseFailure, ParseOptions, ParseOutput, Parser, RawParseMode};

use crate::check::inputs::{self, Selection};
use crate::check::{number_arg, path_arg};
use crate::pool::Pool;

/// The hidden command that runs a worker ([`crate::run`]).
pub const WORKER_COMMAND: &str = "stack-worker";

/// The frame below which a worker runs its engine: large enough that the
/// floor is far above the smallest stack a thread can have (16 KiB and
/// the TLS, on Linux with glibc), so that no size the search tries is
/// raised to it.
pub const PAD: usize = 64 * 1024;

/// The search's resolution, in bytes. glibc rounds a thread's stack size
/// down to a multiple of the alignment of its static TLS, at least 64
/// bytes on x86-64 (glibc 2.39's `nptl/allocatestack.c` L332 and
/// `sysdeps/x86/nptl/pthreaddef.h` L38): the smallest size on which each
/// of a dozen inputs ran alone, found to the byte, was a multiple of 64.
/// A finer step measures nothing more (decision D89).
pub const STEP: usize = 64;

/// The first size above the floor that the search tries, in bytes.
const START: usize = 1024;

/// The most stack above the floor that the search tries, in bytes. An input
/// that needs more recurses, which rule 5 forbids: the run fails.
const CEILING: usize = 64 * 1024 * 1024;

/// The most stack that an engine may use in a release build, in bytes, on
/// x86-64 Linux with the toolchain that CI's `stack` job pins: under twice
/// the most measured, 4,544 bytes, so that a few KiB more fail (decision
/// D89).
pub const BUDGET_RELEASE: usize = 8 * 1024;

/// The same for a debug build, the profile of `cargo test`: half the
/// 256 KiB thread on which the tests parse deep input (`spec_depth.rs`),
/// where the most measured is 97,472 bytes.
pub const BUDGET_DEBUG: usize = 128 * 1024;

/// The most batches in a round of the search. It does not depend on the
/// number of jobs, so that every machine runs the same batches, and an
/// input that needs the heap that the inputs before it leave is measured
/// the same way everywhere.
const BATCHES: usize = 64;

/// An entry point to measure, with what it reads from the output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Parse,
    Reused,
    Scan,
    Deparse,
}

impl Engine {
    /// Every engine, in report order.
    pub const ALL: [Engine; 4] = [Engine::Parse, Engine::Reused, Engine::Scan, Engine::Deparse];

    pub fn name(self) -> &'static str {
        match self {
            Engine::Parse => "parse",
            Engine::Reused => "reused",
            Engine::Scan => "scan",
            Engine::Deparse => "deparse",
        }
    }

    fn from_name(name: &str) -> Option<Engine> {
        Engine::ALL.into_iter().find(|e| e.name() == name)
    }

    fn function(self) -> fn(&mut Kept, &Job) -> usize {
        match self {
            Engine::Parse => run_parse,
            Engine::Reused => run_reused,
            Engine::Scan => run_scan,
            Engine::Deparse => run_deparse,
        }
    }
}

type ParseFn = fn(&str, &ParseOptions) -> Result<ParseOutput, ParseFailure>;
type ReusedFn = fn(&mut Parser, &str, &ParseOptions) -> Result<ParseOutput, ParseFailure>;
type ScanFn = fn(&str, LexConfig) -> Result<Scan<'_>, ScanFailure>;
type DeparseFn = fn(&Ast, ListId, RawParseMode) -> Result<String, DeparseError>;
type DeparseNodeFn = fn(&Ast, NodeId) -> Result<String, DeparseError>;

/// The functions that the engines call: the entry points, or their
/// stand-ins, which find the floor.
#[derive(Clone, Copy)]
struct Calls {
    parse: ParseFn,
    reused: ReusedFn,
    scan: ScanFn,
    deparse: DeparseFn,
}

impl Calls {
    const ENTRY_POINTS: Calls = Calls {
        parse: pg_parser::parse,
        reused: Parser::parse,
        scan: pg_lexer::scan,
        deparse: pg_deparse::deparse,
    };

    const STAND_INS: Calls = Calls {
        parse: parse_nothing,
        reused: parse_nothing_reused,
        scan: scan_nothing,
        deparse: deparse_nothing,
    };
}

/// The functions that print one node, which the `deparse` engine calls
/// after `pg_deparse::deparse`.
const DEPARSE_NODE: [DeparseNodeFn; 3] = [
    pg_deparse::deparse_stmt,
    pg_deparse::deparse_expr,
    pg_deparse::deparse_type,
];

/// What a worker's engine calls, and keeps from one input to the next.
struct Kept<'a> {
    calls: Calls,
    /// Whether `calls` are the stand-ins; the engine then reads nothing.
    floor: bool,
    /// The `reused` engine's parser, built before the measure starts, and
    /// boxed, so that it is in no engine's frame.
    parser: Option<Box<Parser>>,
    /// What the `deparse` engine prints, one for each input in turn.
    trees: std::slice::Iter<'a, Option<Tree>>,
}

/// What the `deparse` engine prints for one input: its parse, and the
/// nodes of its trees, in pre-order.
struct Tree {
    out: ParseOutput,
    nodes: Vec<NodeId>,
}

/// One input for a worker: the text and what to parse it with.
pub struct Job {
    pub sql: String,
    pub opts: ParseOptions,
}

/// One input to measure.
struct Case {
    set: String,
    label: String,
    job: Job,
}

/// The `stack` command.
pub fn run(args: &[String]) -> crate::CmdResult {
    let mut selection = Selection::default();
    let mut fuzz: Vec<PathBuf> = Vec::new();
    let mut engines: Vec<Engine> = Vec::new();
    let mut budget = if cfg!(debug_assertions) {
        BUDGET_DEBUG
    } else {
        BUDGET_RELEASE
    };
    let mut jobs = Pool::default_jobs();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if selection.take(arg, &mut args)? {
            continue;
        }
        match arg.as_str() {
            "--fuzz" => fuzz.push(path_arg(&mut args, "--fuzz")?),
            "--engine" => {
                let name = args.next().map(String::as_str).unwrap_or("");
                let engine = Engine::from_name(name)
                    .ok_or("--engine needs parse, reused, scan or deparse")?;
                if !engines.contains(&engine) {
                    engines.push(engine);
                }
            }
            "--budget" => budget = number_arg(&mut args, "--budget")?,
            "--jobs" => jobs = number_arg(&mut args, "--jobs")?.max(1),
            other if other.starts_with("--") => {
                return Err(format!("stack: unknown argument {other:?}"));
            }
            script => selection.scripts.push(PathBuf::from(script)),
        }
    }
    if selection.is_empty() && fuzz.is_empty() {
        selection = Selection {
            golden: true,
            inputs: true,
            keywords: true,
            depth: true,
            corpus: true,
            multi: true,
            comments: true,
            multibyte_text: true,
            prefixes: true,
            edits: true,
            sentences: inputs::SENTENCES.to_vec(),
            ..Selection::default()
        };
    }
    if engines.is_empty() {
        engines = Engine::ALL.to_vec();
    }
    let started = Instant::now();
    let cases = read_cases(&selection, &fuzz)?;
    let exe = std::env::current_exe().map_err(|e| format!("cannot find pg-difftest: {e}"))?;
    println!(
        "stack: the most stack each engine uses below its own frame ({} build), by input set",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
    );
    if let Some(program) = core_handler() {
        println!(
            "stack: the kernel pipes core dumps to {program}, which runs for each worker that \
             a size too small aborts, thousands in a run, and can make it ten times longer; \
             `sudo sysctl -w kernel.core_pattern=core` and `ulimit -c 0` avoid it"
        );
    }
    println!(
        "{:<8} {:<22} {:>9} {:>8}  deepest input",
        "engine", "set", "inputs", "bytes"
    );
    let mut most: Vec<(Engine, usize)> = Vec::new();
    for &engine in &engines {
        let floor = find_floor(&exe, engine)?;
        let mut engine_most: Option<(usize, String)> = None;
        for (set, range) in sets(&cases) {
            let set_cases = &cases[range];
            let measure = Measure {
                exe: &exe,
                engine,
                floor,
                stand_in: false,
                cases: set_cases,
                jobs,
            };
            let deepest = deepest(set_cases.len(), START, CEILING, BATCHES, |size, batches| {
                measure.fits(size, batches)
            })?;
            let Some(deepest) = deepest else { continue };
            let case = set_cases.get(deepest.input).ok_or("no such input")?;
            let after = match deepest.after {
                0 => String::new(),
                n => format!(" (after {n} other inputs)"),
            };
            println!(
                "{:<8} {:<22} {:>9} {:>8}  {}{after}",
                engine.name(),
                set,
                set_cases.len(),
                deepest.bytes,
                describe(case)
            );
            if engine_most
                .as_ref()
                .is_none_or(|(bytes, _)| deepest.bytes > *bytes)
            {
                engine_most = Some((deepest.bytes, set.to_string()));
            }
        }
        if let Some((bytes, set)) = engine_most {
            println!(
                "{:<8} {:<22} {:>9} {:>8}  (set {set}; the floor, a thread of {floor} bytes, \
                 holds the padding of {PAD})",
                engine.name(),
                "all",
                cases.len(),
                bytes
            );
            most.push((engine, bytes));
        }
    }
    let over: Vec<String> = most
        .iter()
        .filter(|(_, bytes)| *bytes > budget)
        .map(|(engine, bytes)| format!("{} uses {bytes} bytes", engine.name()))
        .collect();
    let summary: Vec<String> = most
        .iter()
        .map(|(engine, bytes)| format!("{} {bytes}", engine.name()))
        .collect();
    println!(
        "stack: {} bytes, against a budget of {budget}, from {} inputs in {:.1?}",
        summary.join(", "),
        cases.len(),
        started.elapsed()
    );
    if over.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "over the budget of {budget} bytes: {}",
            over.join(", ")
        ))
    }
}

/// The inputs of the selected sets, then the files of each fuzz corpus.
/// The program to which the kernel pipes core dumps, if it pipes them
/// (module docs).
fn core_handler() -> Option<String> {
    let pattern = std::fs::read_to_string("/proc/sys/kernel/core_pattern").ok()?;
    let command = pattern.trim().strip_prefix('|')?;
    command.split_whitespace().next().map(str::to_string)
}

fn read_cases(selection: &Selection, fuzz: &[PathBuf]) -> Result<Vec<Case>, String> {
    let mut cases = Vec::new();
    if !selection.is_empty() {
        let pool;
        let mut oracle = None;
        if selection.depth {
            if !cfg!(feature = "oracle") {
                return Err(
                    "the depth set needs the oracle, which finds the stack limits: \
                     cargo run -p pg-difftest --features oracle -- stack"
                        .into(),
                );
            }
            pool = Pool::new(1)?;
            oracle = Some(pool.oracle());
        }
        let read = inputs::read(selection, oracle.as_mut())?;
        for input in read.list {
            let opts = input.parse_options();
            cases.push(Case {
                set: input.set.to_string(),
                label: input.label,
                job: Job {
                    sql: input.sql,
                    opts,
                },
            });
        }
    }
    for dir in fuzz {
        read_fuzz_corpus(dir, &mut cases)?;
    }
    Ok(cases)
}

/// Every file of a fuzz corpus, as the `parse` fuzz target reads it
/// (`fuzz/fuzz_targets/parse.rs`): the first byte chooses the scanner
/// settings (bits 0-3) and the parse mode (bits 4-6), and the rest is the
/// text, made UTF-8 by `String::from_utf8_lossy`.
fn read_fuzz_corpus(dir: &Path, cases: &mut Vec<Case>) -> Result<(), String> {
    let name = dir.file_name().map_or_else(
        || dir.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let set = format!("fuzz-{name}");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<_, _>>()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    paths.sort();
    for path in paths {
        if !path.is_file() {
            continue;
        }
        let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let Some((&flags, sql)) = data.split_first() else {
            continue;
        };
        cases.push(Case {
            set: set.clone(),
            label: path.display().to_string(),
            job: Job {
                sql: String::from_utf8_lossy(sql).into_owned(),
                opts: fuzz_options(flags),
            },
        });
    }
    Ok(())
}

/// The options the `parse` fuzz target takes from its first byte.
fn fuzz_options(flags: u8) -> ParseOptions {
    let lex = LexConfig {
        standard_conforming_strings: flags & 1 == 0,
        backslash_quote: match (flags >> 1) & 3 {
            0 => BackslashQuote::SafeEncoding,
            1 => BackslashQuote::Off,
            _ => BackslashQuote::On,
        },
        escape_string_warning: flags & 8 == 0,
    };
    let mode = match (flags >> 4) & 7 {
        3 => RawParseMode::TypeName,
        4 => RawParseMode::PlpgsqlExpr,
        5 => RawParseMode::PlpgsqlAssign1,
        6 => RawParseMode::PlpgsqlAssign2,
        7 => RawParseMode::PlpgsqlAssign3,
        _ => RawParseMode::Default,
    };
    ParseOptions { mode, lex }
}

/// Each set's name and its range in `cases`, in order: the cases of a set
/// are next to each other.
fn sets(cases: &[Case]) -> Vec<(&str, std::ops::Range<usize>)> {
    let mut sets: Vec<(&str, std::ops::Range<usize>)> = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        match sets.last_mut() {
            Some((set, range)) if *set == case.set => range.end = i + 1,
            _ => sets.push((&case.set, i..i + 1)),
        }
    }
    sets
}

/// A case for the report: its label, and the start of its text on one
/// line.
fn describe(case: &Case) -> String {
    const SHOWN: usize = 60;
    let text: String = case
        .job
        .sql
        .chars()
        .take(SHOWN)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let more = if case.job.sql.chars().nth(SHOWN).is_some() {
        format!("... ({} bytes)", case.job.sql.len())
    } else {
        String::new()
    };
    format!("{}: {text}{more}", case.label)
}

/// The engine's floor: the smallest stack on which a worker runs it on one
/// input, with the stand-in for its entry point.
fn find_floor(exe: &Path, engine: Engine) -> Result<usize, String> {
    let one = [Case {
        set: String::new(),
        label: "the floor".into(),
        job: Job {
            sql: String::new(),
            opts: ParseOptions::default(),
        },
    }];
    let measure = Measure {
        exe,
        engine,
        floor: 0,
        stand_in: true,
        cases: &one,
        jobs: 1,
    };
    // The padding alone overflows PAD bytes, and it is far below the
    // ceiling, so the search's first size fails and a later one runs.
    let found = deepest(1, PAD, PAD + CEILING, 1, |size, batches| {
        measure.fits(size, batches)
    })?;
    found
        .map(|d| d.bytes)
        .ok_or_else(|| "found no floor".to_string())
}

/// What the search found: the most stack that an input needs, in multiples
/// of [`STEP`] bytes, and an input that needs that much.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Deepest {
    bytes: usize,
    input: usize,
    /// How many inputs ran before it in its worker. An input's need can
    /// depend on them: the allocator's path, and so its stack, depends on
    /// the heap they leave (decision D89).
    after: usize,
}

/// The smallest size, a multiple of [`STEP`] no larger than `ceiling`, at
/// which every one of `n` inputs fits, and an input that needs it (module
/// docs, step 3). `fits(size, batches)` says for each batch of input
/// indices whether its inputs, run in order in one worker, fit in `size`;
/// a round makes at most `batches` batches. Sizes are tried from `start`
/// up, doubling, then halved down; `start` must be a multiple of
/// [`STEP`].
fn deepest<F>(
    n: usize,
    start: usize,
    ceiling: usize,
    batches: usize,
    mut fits: F,
) -> Result<Option<Deepest>, String>
where
    F: FnMut(usize, &[&[usize]]) -> Result<Vec<bool>, String>,
{
    if n == 0 {
        return Ok(None);
    }
    let mut candidates: Vec<usize> = (0..n).collect();
    // Every candidate fits at `hi`. Once a round has failed, the first batch
    // that failed in the last round to fail is `failed`, and its size `lo`.
    let mut lo = 0;
    let mut failed: Option<Vec<usize>> = None;
    let mut size = start;
    let mut hi = loop {
        let over = round(size, &candidates, batches, &mut fits)?;
        let Some(first) = over.first() else {
            break size;
        };
        if size >= ceiling {
            return Err(format!(
                "inputs need more than {ceiling} bytes of stack; input {} is one",
                first.first().copied().unwrap_or(0)
            ));
        }
        lo = size;
        failed = Some(first.clone());
        candidates = over.concat();
        size = size.saturating_mul(2).min(ceiling);
    };
    while hi - lo > STEP {
        let mid = lo + (hi - lo) / 2 / STEP * STEP;
        let over = round(mid, &candidates, batches, &mut fits)?;
        match over.first() {
            None => hi = mid,
            Some(first) => {
                lo = mid;
                failed = Some(first.clone());
                candidates = over.concat();
            }
        }
    }
    let batch = match failed {
        Some(batch) => batch,
        // No size below `hi` was seen to fail: try the one left.
        None => match round(lo, &candidates, batches, &mut fits)?.first() {
            Some(first) => first.clone(),
            None => {
                return Ok(Some(Deepest {
                    bytes: lo,
                    input: candidates.first().copied().unwrap_or(0),
                    after: 0,
                }));
            }
        },
    };
    let (input, after) = isolate(lo, batch, batches, &mut fits)?;
    Ok(Some(Deepest {
        bytes: hi,
        input,
        after,
    }))
}

/// An input of `batch`, which fails at `size`, that fails there in a batch
/// of its own, or else after the fewest inputs before it in `batch`: the
/// input and how many ran before it.
fn isolate<F>(
    size: usize,
    mut batch: Vec<usize>,
    batches: usize,
    fits: &mut F,
) -> Result<(usize, usize), String>
where
    F: FnMut(usize, &[&[usize]]) -> Result<Vec<bool>, String>,
{
    while batch.len() > 1 {
        if let Some(first) = round(size, &batch, batches.max(2), fits)?
            .into_iter()
            .next()
        {
            batch = first;
            continue;
        }
        // No part fails alone, so an input needs the heap that the ones
        // before it leave. A prefix that fails stays failing when it grows:
        // find the shortest.
        let (mut fit, mut fail) = (0, batch.len());
        while fail - fit > 1 {
            let mid = fit + (fail - fit) / 2;
            let prefix = batch.get(..mid).ok_or("no such prefix")?;
            if fits(size, &[prefix])?.first() == Some(&true) {
                fit = mid;
            } else {
                fail = mid;
            }
        }
        let input = *batch.get(fail - 1).ok_or("no such input")?;
        return Ok((input, fail - 1));
    }
    let input = *batch.first().ok_or("an empty batch failed")?;
    Ok((input, 0))
}

/// One round of the search: split the candidates into at most `batches`
/// batches, try them at `size`, and return the batches that do not fit.
fn round<F>(
    size: usize,
    candidates: &[usize],
    batches: usize,
    fits: &mut F,
) -> Result<Vec<Vec<usize>>, String>
where
    F: FnMut(usize, &[&[usize]]) -> Result<Vec<bool>, String>,
{
    let per = candidates.len().div_ceil(batches.max(1)).max(1);
    let chunks: Vec<&[usize]> = candidates.chunks(per).collect();
    let result = fits(size, &chunks)?;
    Ok(chunks
        .iter()
        .zip(result)
        .filter(|(_, fit)| !fit)
        .map(|(chunk, _)| chunk.to_vec())
        .collect())
}

/// Workers that run one engine on the cases of one set.
struct Measure<'a> {
    exe: &'a Path,
    engine: Engine,
    /// Added to every size the search tries.
    floor: usize,
    /// Whether the workers call the stand-in for the entry point.
    stand_in: bool,
    cases: &'a [Case],
    jobs: usize,
}

impl Measure<'_> {
    /// Whether each batch runs on a stack of `floor + size` bytes, a
    /// worker each, `jobs` at a time.
    fn fits(&self, size: usize, batches: &[&[usize]]) -> Result<Vec<bool>, String> {
        let stack = self.floor + size;
        let next = AtomicUsize::new(0);
        let results: Mutex<Vec<Option<Result<bool, String>>>> =
            Mutex::new((0..batches.len()).map(|_| None).collect());
        std::thread::scope(|scope| {
            for _ in 0..self.jobs.min(batches.len()) {
                scope.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(batch) = batches.get(i) else { break };
                        let result = self.run_worker(stack, batch);
                        if let Ok(mut results) = results.lock() {
                            if let Some(slot) = results.get_mut(i) {
                                *slot = Some(result);
                            }
                        }
                    }
                });
            }
        });
        let results = results
            .into_inner()
            .map_err(|_| "a worker thread panicked")?;
        results
            .into_iter()
            .map(|r| r.unwrap_or_else(|| Err("a batch was not run".into())))
            .collect()
    }

    /// Run one batch in a new worker: `Ok(false)` if it overflowed the stack.
    fn run_worker(&self, stack: usize, batch: &[usize]) -> Result<bool, String> {
        let mut input = Vec::new();
        for &i in batch {
            let case = self.cases.get(i).ok_or("no such input")?;
            encode(&case.job, &mut input)?;
        }
        let mut child = Command::new(self.exe)
            .arg(WORKER_COMMAND)
            .arg(self.engine.name())
            .arg(stack.to_string())
            .args(self.stand_in.then_some("--floor"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot start {WORKER_COMMAND}: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            // A worker that dies before it has read its input closes the
            // pipe; its status says why.
            match stdin.write_all(&input) {
                Err(e) if e.kind() != ErrorKind::BrokenPipe => {
                    return Err(format!("cannot write to {WORKER_COMMAND}: {e}"));
                }
                _ => {}
            }
        }
        let output = child
            .wait_with_output()
            .map_err(|e| format!("{WORKER_COMMAND}: {e}"))?;
        if output.status.success() {
            return Ok(true);
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("has overflowed its stack") {
            return Ok(false);
        }
        let first = batch
            .first()
            .and_then(|&i| self.cases.get(i))
            .map_or_else(String::new, describe);
        Err(format!(
            "{WORKER_COMMAND} {} {stack} failed ({}) on a batch of {} inputs from {first}: {}",
            self.engine.name(),
            output.status,
            batch.len(),
            stderr.trim()
        ))
    }
}

/// A job as a worker reads it: the text's length (`u32`, little-endian),
/// the parse mode, the scanner settings, then the text.
fn encode(job: &Job, out: &mut Vec<u8>) -> Result<(), String> {
    let len = u32::try_from(job.sql.len()).map_err(|_| "an input of 4 GiB or more")?;
    out.extend_from_slice(&len.to_le_bytes());
    out.push(match job.opts.mode {
        RawParseMode::Default => 0,
        RawParseMode::TypeName => 1,
        RawParseMode::PlpgsqlExpr => 2,
        RawParseMode::PlpgsqlAssign1 => 3,
        RawParseMode::PlpgsqlAssign2 => 4,
        RawParseMode::PlpgsqlAssign3 => 5,
    });
    let lex = job.opts.lex;
    out.push(
        u8::from(lex.standard_conforming_strings)
            | match lex.backslash_quote {
                BackslashQuote::Off => 0,
                BackslashQuote::On => 2,
                BackslashQuote::SafeEncoding => 4,
            }
            | u8::from(lex.escape_string_warning) << 3,
    );
    out.extend_from_slice(job.sql.as_bytes());
    Ok(())
}

/// The jobs that [`encode`] wrote.
fn decode(mut bytes: &[u8]) -> Result<Vec<Job>, String> {
    let mut jobs = Vec::new();
    while !bytes.is_empty() {
        let (head, rest) = bytes.split_at_checked(6).ok_or("a job cut short")?;
        let [a, b, c, d, mode, lex] = *head else {
            return Err("a job cut short".into());
        };
        let len = usize::try_from(u32::from_le_bytes([a, b, c, d])).map_err(|e| e.to_string())?;
        let (text, rest) = rest.split_at_checked(len).ok_or("a job cut short")?;
        let mode = match mode {
            0 => RawParseMode::Default,
            1 => RawParseMode::TypeName,
            2 => RawParseMode::PlpgsqlExpr,
            3 => RawParseMode::PlpgsqlAssign1,
            4 => RawParseMode::PlpgsqlAssign2,
            5 => RawParseMode::PlpgsqlAssign3,
            other => return Err(format!("no parse mode {other}")),
        };
        let lex = LexConfig {
            standard_conforming_strings: lex & 1 != 0,
            backslash_quote: match (lex >> 1) & 3 {
                0 => BackslashQuote::Off,
                1 => BackslashQuote::On,
                _ => BackslashQuote::SafeEncoding,
            },
            escape_string_warning: lex & 8 != 0,
        };
        let sql = String::from_utf8(text.to_vec()).map_err(|e| e.to_string())?;
        jobs.push(Job {
            sql,
            opts: ParseOptions { mode, lex },
        });
        bytes = rest;
    }
    Ok(jobs)
}

/// The hidden `stack-worker ENGINE SIZE [--floor]` command: run the
/// engine on every job of the standard input, on a thread of `SIZE` bytes
/// of stack, below [`padded`]'s frame; with `--floor`, through the
/// stand-in for its entry point. It prints a sum of what the engine read,
/// so that nothing is optimised away. An overflow aborts it.
pub fn worker(args: &[String]) -> crate::CmdResult {
    let (engine, size, floor) = match args {
        [engine, size] => (engine, size, false),
        [engine, size, flag] if flag == "--floor" => (engine, size, true),
        _ => return Err(format!("usage: {WORKER_COMMAND} ENGINE SIZE [--floor]")),
    };
    let engine = Engine::from_name(engine).ok_or_else(|| format!("no engine {engine:?}"))?;
    let size: usize = size
        .parse()
        .map_err(|e| format!("{WORKER_COMMAND}: size {size:?}: {e}"))?;
    let mut bytes = Vec::new();
    std::io::stdin()
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{WORKER_COMMAND}: {e}"))?;
    let jobs = decode(&bytes)?;
    let trees = match engine {
        Engine::Deparse => jobs.iter().map(parse_tree).collect(),
        _ => Vec::new(),
    };
    let function = engine.function();
    let thread = std::thread::Builder::new()
        .name(WORKER_COMMAND.into())
        .stack_size(size)
        .spawn(move || {
            // Here, above the padding, the parser's construction uses no
            // stack that the measure sees.
            let mut kept = Kept {
                calls: if floor {
                    Calls::STAND_INS
                } else {
                    Calls::ENTRY_POINTS
                },
                floor,
                parser: (engine == Engine::Reused).then(new_parser),
                trees: trees.iter(),
            };
            padded(&mut || each(function, &mut kept, &jobs))
        })
        .map_err(|e| format!("{WORKER_COMMAND}: no thread of {size} bytes: {e}"))?;
    let sum = thread
        .join()
        .map_err(|_| format!("{WORKER_COMMAND}: the engine {} panicked", engine.name()))?;
    println!("{sum}");
    Ok(())
}

/// Run `body` below a frame of [`PAD`] bytes, which stays live across the
/// call. `body` is a trait object, so that every engine runs below the
/// same frame.
#[inline(never)]
fn padded(body: &mut dyn FnMut() -> usize) -> usize {
    let mut pad = [0u8; PAD];
    std::hint::black_box(&mut pad);
    let sum = body();
    std::hint::black_box(&mut pad);
    sum
}

/// The batch's loop: the engine through a function pointer, so that the
/// loop's frame is the same for every engine.
#[inline(never)]
fn each(engine: fn(&mut Kept, &Job) -> usize, kept: &mut Kept, jobs: &[Job]) -> usize {
    jobs.iter().fold(0usize, |sum, job| {
        sum.wrapping_add(engine(kept, std::hint::black_box(job)))
    })
}

// Each engine calls its entry point through a pointer that the compiler
// cannot see, so that the entry point is never inlined into the engine,
// and its frame is the same in every binary. Under `--floor` the pointer
// is the stand-in's, and the engine returns before it reads anything; what
// the stand-in returns owns nothing, and is forgotten so that no drop runs
// below the engine's frame.

/// `pg_parser::parse` and what turso reads from its output.
#[inline(never)]
fn run_parse(kept: &mut Kept, job: &Job) -> usize {
    let parse = std::hint::black_box(kept.calls.parse);
    let result = parse(&job.sql, &job.opts);
    if kept.floor {
        std::mem::forget(result);
        return 0;
    }
    match result {
        Ok(out) => read_output(&out),
        Err(failure) => read_failure(&failure, &job.sql),
    }
}

/// A `Parser` kept from one input to the next: its `parse`, what turso
/// reads from the output, and `recycle`.
#[inline(never)]
fn run_reused(kept: &mut Kept, job: &Job) -> usize {
    let parse = std::hint::black_box(kept.calls.reused);
    let Some(parser) = kept.parser.as_deref_mut() else {
        return 0;
    };
    let result = parse(parser, &job.sql, &job.opts);
    if kept.floor {
        std::mem::forget(result);
        return 0;
    }
    match result {
        Ok(out) => {
            let sum = read_output(&out);
            parser.recycle(out);
            sum
        }
        Err(failure) => read_failure(&failure, &job.sql),
    }
}

/// `pg_lexer::scan` and each token's keyword.
#[inline(never)]
fn run_scan(kept: &mut Kept, job: &Job) -> usize {
    let scan = std::hint::black_box(kept.calls.scan);
    let result = scan(&job.sql, job.opts.lex);
    if kept.floor {
        std::mem::forget(result);
        return 0;
    }
    match result {
        Ok(scan) => scan
            .tokens()
            .iter()
            .map(|t| t.keyword().map_or(1, |k| k.name.len()))
            .sum(),
        Err(failure) => failure.error.to_string().len(),
    }
}

/// `pg_deparse::deparse` on the input's tree, then each function that
/// prints one node, on the nodes in turn until it takes one.
#[inline(never)]
fn run_deparse(kept: &mut Kept, job: &Job) -> usize {
    let deparse = std::hint::black_box(kept.calls.deparse);
    let Some(Some(tree)) = kept.trees.next() else {
        return 0;
    };
    let result = deparse(&tree.out.ast, tree.out.stmts, job.opts.mode);
    if kept.floor {
        std::mem::forget(result);
        return 0;
    }
    let mut sum = result.map_or(0, |text| text.len());
    for deparse_node in std::hint::black_box(DEPARSE_NODE) {
        for &node in &tree.nodes {
            if let Ok(text) = deparse_node(&tree.out.ast, node) {
                sum += text.len();
                break;
            }
        }
    }
    sum
}

/// A parser for the `reused` engine, on the heap.
fn new_parser() -> Box<Parser> {
    Box::new(Parser::new())
}

/// The `deparse` engine's tree for one input, if the parser takes it.
fn parse_tree(job: &Job) -> Option<Tree> {
    let out = pg_parser::parse(&job.sql, &job.opts).ok()?;
    let nodes = ListRef::new(&out.ast, out.stmts)
        .iter()
        .flatten()
        .flat_map(NodeRef::descendants)
        .map(NodeRef::id)
        .collect();
    Some(Tree { out, nodes })
}

/// What turso reads from a parse: each statement's text and a walk of its
/// tree through the view, the depth, and a clone of the arena, in which
/// its translator builds (decision D77). Out of line, so that its locals
/// are not in the engine's frame.
#[inline(never)]
fn read_output(out: &ParseOutput) -> usize {
    let mut sum = out.max_depth() + out.notices.len() + out.stmt_spans().len();
    for stmt in out.statements() {
        sum += stmt.text().map_or(0, str::len);
        if let Some(node) = out.ast.view(stmt.id().node()) {
            sum += node.descendants().count();
        }
    }
    let copy = out.ast.clone();
    sum + copy.len()
}

/// What turso reads from a parse's error: its text and cursor.
#[inline(never)]
fn read_failure(failure: &ParseFailure, sql: &str) -> usize {
    failure.error.to_string().len()
        + usize::try_from(failure.error.cursor(sql)).unwrap_or(0)
        + failure.notices.len()
}

/// The stand-ins, which find each engine's floor. Each returns a constant
/// that owns nothing, and so needs almost no stack: the measure
/// is short by what it does need, at most 24 bytes in a release build and
/// 56 in a debug one (decision D89).
fn parse_nothing(_: &str, _: &ParseOptions) -> Result<ParseOutput, ParseFailure> {
    NOTHING_PARSED
}

fn parse_nothing_reused(
    _: &mut Parser,
    _: &str,
    _: &ParseOptions,
) -> Result<ParseOutput, ParseFailure> {
    NOTHING_PARSED
}

fn scan_nothing(_: &str, _: LexConfig) -> Result<Scan<'_>, ScanFailure> {
    NOTHING_SCANNED
}

fn deparse_nothing(_: &Ast, _: ListId, _: RawParseMode) -> Result<String, DeparseError> {
    NOTHING_PRINTED
}

const NOTHING_PARSED: Result<ParseOutput, ParseFailure> = Err(ParseFailure {
    error: NO_ERROR,
    notices: Vec::new(),
});

const NOTHING_SCANNED: Result<Scan<'static>, ScanFailure> = Err(ScanFailure {
    error: NO_ERROR,
    notices: Vec::new(),
});

const NOTHING_PRINTED: Result<String, DeparseError> = Ok(String::new());

const NO_ERROR: PgError = PgError {
    sqlstate: ERRCODE_INTERNAL_ERROR,
    message: String::new(),
    detail: None,
    hint: None,
    position: None,
    site: Site::PORT,
};

#[cfg(test)]
mod tests {
    use super::*;

    /// A search over inputs that need `needs[i]` bytes, and `extra` more
    /// when one of the inputs `context` ran before them in their batch, as
    /// `fits` would see them; and the number of batches it ran.
    fn search_with(
        needs: &[usize],
        context: &[usize],
        extra: usize,
        batches: usize,
    ) -> (Option<Deepest>, usize) {
        let mut runs = 0;
        let found = deepest(needs.len(), START, CEILING, batches, |size, chunks| {
            runs += chunks.len();
            Ok(chunks
                .iter()
                .map(|chunk| {
                    chunk.iter().enumerate().all(|(k, &i)| {
                        let after = chunk.iter().take(k).any(|j| context.contains(j));
                        needs[i] + if after { extra } else { 0 } <= size
                    })
                })
                .collect())
        })
        .unwrap();
        (found, runs)
    }

    fn search(needs: &[usize], batches: usize) -> (Option<Deepest>, usize) {
        search_with(needs, &[], 0, batches)
    }

    fn found(bytes: usize, input: usize, after: usize) -> Option<Deepest> {
        Some(Deepest {
            bytes,
            input,
            after,
        })
    }

    #[test]
    fn the_search_finds_the_most_and_who_needs_it() {
        let mut needs = vec![3_000; 10_000];
        needs[1234] = 5_210;
        needs[777] = 5_100;
        let (result, runs) = search(&needs, 16);
        // 5,210 rounded up to a multiple of STEP.
        assert_eq!(result, found(5_248, 1234, 0));
        // Far fewer than a search per input would run.
        assert!(runs < 400, "{runs} batches");
    }

    #[test]
    fn the_search_starts_low_and_ends_on_a_step() {
        assert_eq!(search(&[0, 10], 4).0, found(STEP, 1, 0));
        assert_eq!(search(&[0, 0], 4).0, found(0, 0, 0));
        assert_eq!(search(&[], 4).0, None);
        assert_eq!(search(&[START * 8 + 1], 1).0, found(START * 8 + STEP, 0, 0));
    }

    #[test]
    fn an_input_that_needs_what_others_leave_is_found_after_them() {
        // An input needs 200 bytes more when input 7 ran before it in its
        // batch, as when a heap that input 7 left sends malloc down a
        // deeper path. Alone, every input needs 2,000 bytes.
        let needs = vec![2_000; 100];
        let (result, _) = search_with(&needs, &[7], 200, 4);
        let result = result.unwrap();
        // 2,200 rounded up to a multiple of STEP.
        assert_eq!(result.bytes, 2_240);
        // Every input after input 7 in its batch needs as much. The search
        // narrows the batch down to inputs 7 and 8, neither of which fails
        // alone, and reports input 8, after one other.
        assert_eq!((result.input, result.after), (8, 1));
    }

    #[test]
    fn an_input_past_the_ceiling_fails_the_search() {
        let result = deepest(2, START, 4 * START, 2, |size, chunks| {
            Ok(chunks
                .iter()
                .map(|c| c.iter().all(|&i| i == 0 || size > 1 << 40))
                .collect())
        });
        assert!(result.unwrap_err().contains("need more than 4096 bytes"));
    }

    #[test]
    fn jobs_survive_the_trip_to_a_worker() {
        let jobs = [
            Job {
                sql: "SELECT 1".into(),
                opts: ParseOptions::default(),
            },
            Job {
                sql: "int[]".into(),
                opts: fuzz_options(0b0011_0110),
            },
        ];
        let mut bytes = Vec::new();
        for job in &jobs {
            encode(job, &mut bytes).unwrap();
        }
        let back = decode(&bytes).unwrap();
        assert_eq!(back.len(), 2);
        for (a, b) in jobs.iter().zip(&back) {
            assert_eq!(a.sql, b.sql);
            assert_eq!(a.opts.mode, b.opts.mode);
            assert_eq!(a.opts.lex, b.opts.lex);
        }
        assert_eq!(back[1].opts.mode, RawParseMode::TypeName);
        assert!(decode(&bytes[..bytes.len() - 1]).is_err());
    }
}
