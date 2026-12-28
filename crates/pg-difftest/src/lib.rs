//! `pg-difftest`: the merge gate's engine.
//!
//! ```text
//! cargo run -p pg-difftest -- <command> [args]
//! ```
//!
//! | Command | Milestone | What it does |
//! |---|---|---|
//! | `corpus` | M1, TODO.md item 1 | split psql scripts (`pg-psql-split`) into a frozen corpus, keyed by git blob id: the regression scripts, or those of contrib, the procedural languages or `src/test/modules`, or the SQL blocks of the isolation tests' specs or the documentation's examples, or the test SQL of a project outside PostgreSQL that `corpus/external.tsv` pins, fetched into the cache, such as pgvector's (`--set`, TODO.md item 4); a manifest in `corpus/` pins it |
//! | `baseline` | M1, TODO.md item 1 | run `pg-oracle` over a corpus (`--set`) and record the L0-L3 outcome per statement; a summary in `baselines/` pins it |
//! | `recognizer-check` | M1, M2 | `Parser::recognize` vs the oracle's action-free parser, on the oracle's own tokens, then on `pg_lexer`'s |
//! | `golden` | M1 | check the golden files of `pg-lexer` and `pg-parser` against the oracle, or write their expected lines from it (`--write`) |
//! | `lexcheck` | M2 | token streams of `pg-lexer` vs the oracle (`core_yylex` and `base_yylex`) |
//! | `check` | M3/M4 | `Parser::parse` vs the oracle at levels L0-L3 and in the notices, per statement class, on its input sets (the corpus against its baseline), and on the corpora of contrib, the procedural languages, `src/test/modules`, the isolation tests, the documentation or a source outside PostgreSQL, each against its own (`--corpus-set`, TODO.md items 1 and 4), honouring `known-differences/<major>.tsv`; a difference at any level fails the run, L1 (M4) included, unless `--level` leaves it out; `--collected DIR` adds every distinct input that PostgreSQL's own tests gave `raw_parser` (TODO.md item 2, decision D95), or that the test suites of client drivers and ORMs sent (decision D100); `--reuse` parses with one reused `Parser` per thread, recycling each output (TODO.md item 7, decision D110); on every tree, our copy, `equal` and walkers must agree with the node text, or the statement fails as `trees` (TODO.md item 27, decision D112) |
//! | `sentences` | M3 | generate the automaton-derived sentence corpus: one short statement per rule (`--set rules`), per (state, lookahead) action, resolved conflicts included (`--set actions`), or on either side of the stack's depth limit for each nesting cycle (`--set depth`), or each state's path, then each token that the tables reject after the reductions it causes (`--set errors`), or each context of a rule that `Parser::parse` can reach, its items, goto edges and the rules that build its nonterminals (`--set contexts`); or corpus statements with one keyword swapped for another (`--set mutations [--seed N] [--count N]`), or with one node of their derivation replaced by another statement's fragment for the same nonterminal (`--set splices [--seed N] [--count N]`, TODO.md item 31); or statements that seeded walks of the tables write, a token at a time among those they shift next (`--set walks [--seed N] [--count N]`, TODO.md item 6); or the actions set for the (state, lookahead) actions that a file of `cargo xtask automaton-diff` names, those that changed between two grammars (`--set actions --states FILE`, TODO.md item 34); or the sets for `deparse`: statements written by hand for the rules whose derived one an action rejects, and for names and operands that the others may lack (`--set accepted`), the derived ones again with names that need quotes and operators of every shape (`--set spellings`), each form of an expression in place of `$1` (`--set operands`) and a long chain of each left-recursive rule (`--set chains`); `--out` writes it, `--check` runs it through the oracle and our driver, on the oracle's tokens and on ours |
//! | `coverage` | M3/M4, TODO.md items 26 and 29 | the rules of gram.y that `Parser::parse` reduces (one action arm runs per reduction), the error sites of the parser's C (`pg_lexer::site`) it hits with the oracle's message and site, the keywords it sees in each position of their category, the contexts of rules it reaches (items, goto edges, the rule that built each nonterminal) against an analysis of what can be reached, and the fields of node types that its trees set and the values of enum fields they hold; fails if a rule, a site, a keyword pair or a context that `baselines/<major>-coverage.txt` does not list is not covered, a message names the wrong site, an input reaches a context that the analysis calls unreachable, or the fields and values that no tree sets are not exactly those that `baselines/<major>-field-coverage.txt` lists |
//! | `bench` | M5 | same-run ratio against the C parser (`raw_parser`) and scanners (`core_yylex`, `base_yylex`), timed inside C, in one process with the order rotated each round: median and p25-p75 of the ratio and of the time per statement, for a reused and a fresh `Parser`, over the corpus and, from the same rounds, by statement class, by size and on deep expressions; built with `count-allocations`, allocation counts instead, ours and PostgreSQL's, and no timing |
//! | `scale` | TODO.md item 15 | our parse and `raw_parser` on inputs of growing size, n doubling for each of 15 shapes (lists, chains, a long literal, many statements, dotted names, near-matches of longer tokens), once both agree at every level that `check` compares; times, or with `count-allocations` allocations and pallocs, or under callgrind (`--callgrind`) instructions, with each side's growth per doubling; fails where ours grows faster than PostgreSQL's (decision D107) |
//! | `server-check` | M4 | once per pin, compare a sample of the oracle's L1 outcomes (errors, cursors, details, hints, notices, depth limits) with a real server built from the same commit, through Parse messages that never execute; `--user NAME` when run as root; `--collected DIR` as for `check` |
//! | `reduce` | TODO.md item 33 | make a finding, a text on which `Parser::parse` and the oracle differ (or our parser panics, or our tree code gets its trees wrong), smaller while its difference stays, by its derivation by gram.y's tables (hierarchical delta debugging, with the shortest text of each nonterminal and nested fragments of the same nonterminal put in place of fragments), then by tokens, spellings, white space and characters; from an `INPUT` line, an input of the `diff` or `walk` fuzz target or a line of `check --failures` |
//! | `deparse` | TODO.md item 22 | print each statement that the oracle accepts with `pg_deparse::deparse`, parse the text again, and require the same tree without its locations (`walk::equal_except_locations`), the same text when the new tree prints, and no difference between the oracle and `Parser::parse` on the text; a tree that the deparser refuses fails too (decisions D101 and D117) |
//! | `fuzz-seeds` | TODO.md item 25 | write the golden inputs, the regression corpus and the eight sets of sentences as inputs of the `lex`, `parse` and `diff` fuzz targets, one file each, named by its SHA-1, which `cargo fuzz cmin` minimizes into `fuzz/seeds/` (decision D109) |
//! | `fuzz-allocations` | TODO.md item 24 | built with `count-allocations`: the bytes that each statement of the golden files, the regression corpus and the rules sentences allocates in the `lex` and the `parse` fuzz target's checks, and each target's findings and shapes of 4,096 bytes in its own, the limit `a·len + b` that twice their largest values give, and whether every one is under the targets' limits (decision D114) |
//! | `stack` | TODO.md item 9 | the most native stack that `pg_parser::parse`, a reused `Parser` and `pg_lexer::scan`, with the reads of their output, and `pg_deparse`'s functions, on the trees that the parser builds, use below their caller, on each of `check`'s input sets and on fuzz corpora (`--fuzz DIR`): the smallest thread stack on which every input runs, by bisection in worker processes; fails above the build's budget (decision D89) |
//!
//! Every command is written. Commands that run the oracle need the
//! `oracle` feature: `cargo run -p pg-difftest --features oracle --
//! <command>`; `coverage` needs the `coverage` feature, which turns on
//! `pg-parser`'s counters and the oracle. The `count-allocations` feature
//! turns on the oracle too, and makes `bench` and `scale` count
//! allocations instead of timing.
//!
//! The oracle runs in a pool of subprocesses (`src/pool.rs`), so a crash
//! inside PostgreSQL (deep input on an unguarded path, for instance) is
//! reported as "not comparable" for that statement instead of ending the
//! run (decision D22). The run then fails unless its input sets allow
//! that crash, so that a worker that died on every input cannot let it
//! pass having compared nothing: `check`, `server-check` and `deparse`
//! allow the crashes that a `crash` entry of the known differences
//! explains, and `check` the trees too deep for the oracle to print;
//! every other command allows none, and each report says how many inputs
//! were not comparable, and why (TODO.md item 28, decision D113). Each
//! worker is this same binary, started with the hidden command
//! `oracle-worker`. `baseline`, `recognizer-check`, `lexcheck`,
//! `sentences --check`, `check`, `coverage`, `reduce` and `server-check`
//! run on the pool. So does `deparse`, which leaves out a statement that
//! kills the worker only when a `crash` entry explains it, and fails when
//! the text that it printed does. `stack` runs its own workers, this
//! binary with the hidden command `stack-worker`: a worker that
//! overflows its thread's stack aborts, which tells the size it needed
//! (`src/stack.rs`). `server-check` also starts a throwaway
//! PostgreSQL server, built from the oracle's source tree, and talks to it
//! over a Unix socket (`src/server_check.rs`).
//!
//! Exit status 0 means "no new differences". Every difference prints the
//! statement, both outcomes, and the first differing byte of node text.
//!
//! The commands live in this library, and `src/main.rs` only calls
//! [`run`], so that the `diff` fuzz target (`fuzz/fuzz_targets/diff.rs`)
//! can compare one input at a time as `check` does, with the oracle in a
//! worker process of this binary ([`fuzz`]), and splice fragments of the
//! regression corpus into its inputs ([`splice`]), the `walk` target
//! (`fuzz/fuzz_targets/walk.rs`) can compare the statements that walks of
//! gram.y's tables write ([`walk`]), the `cost` target
//! (`fuzz/fuzz_targets/cost.rs`) can time `pg_parser::parse` against
//! `raw_parser` in the same worker ([`fuzz::Cost`], decision D97), and
//! the `deparse` target (`fuzz/fuzz_targets/deparse.rs`) can run
//! `deparse`'s round trip ([`fuzz::reprint`], [`fuzz::Diff::round_trip`],
//! decision D118). The last two splice as `diff` does.
//! Nothing else is public.

mod bench;
mod check;
mod collected;
mod corpus;
mod coverage;
mod deparse;
pub mod fuzz;
mod golden;
mod hash;
mod json;
mod lexcheck;
mod paths;
mod pool;
mod reduce;
mod rng;
mod scale;
mod sentences;
mod server_check;
pub mod splice;
mod stack;
pub mod walk;

use std::process::ExitCode;

type CmdResult = Result<(), String>;

/// Run the command that `args` names (the arguments without the program's
/// name), as `pg-difftest <command> [args]` does.
pub fn run(args: &[String]) -> ExitCode {
    let Some((cmd, rest)) = args.split_first() else {
        eprintln!("{}", USAGE);
        return ExitCode::from(2);
    };
    let result = match cmd.as_str() {
        "corpus" => corpus::run(rest),
        "baseline" => check::baseline(rest),
        "recognizer-check" => check::recognizer(rest),
        "golden" => golden::run(rest),
        "lexcheck" => lexcheck::run(rest),
        "check" => check::run(rest),
        "sentences" => sentences::run(rest),
        "coverage" => coverage::run(rest),
        "bench" => bench::run(rest),
        "scale" => scale::run(rest),
        "server-check" => server_check::run(rest),
        "reduce" => reduce::run(rest),
        "stack" => stack::run(rest),
        "deparse" => deparse::run(rest),
        "fuzz-seeds" => fuzz::seeds::run(rest),
        "fuzz-allocations" => fuzz::allocations::run(rest),
        pool::WORKER_COMMAND => pool::worker(rest),
        stack::WORKER_COMMAND => stack::worker(rest),
        "help" | "--help" | "-h" => {
            println!("{}", USAGE);
            Ok(())
        }
        other => Err(format!("unknown command {other:?}\n{USAGE}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pg-difftest: {e}");
            ExitCode::FAILURE
        }
    }
}

const USAGE: &str = "usage: pg-difftest <corpus|baseline|recognizer-check|golden|lexcheck|check|sentences|coverage|bench|scale|server-check|reduce|stack|fuzz-seeds|deparse|fuzz-allocations> [args]
see crates/pg-difftest/src/lib.rs for what each command does";
