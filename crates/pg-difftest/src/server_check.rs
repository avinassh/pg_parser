//! `server-check`: the oracle's level-L1 verdicts against a real server
//! built from the same commit (decision D22).
//!
//! ```text
//! cargo run --release -p pg-difftest --features oracle -- server-check
//!     [--user NAME] [--golden] [--inputs] [--keywords] [--depth] [--multibyte]
//!     [--corpus] [--corpus-file FILE] [--comments] [--multibyte-text]
//!     [--prefixes] [--edits]
//!     [--corpus-set contrib|pl|modules|isolation|docs|ext-NAME]
//!     [--collected DIR]
//!     [--sentences rules|actions|depth|mutations|splices|errors|contexts|walks|
//!                  accepted|spellings|operands|chains|all]
//!     [--count N] [--seed N] [--timeout SECONDS] [--jobs N] [SCRIPT...]
//! ```
//!
//! The oracle runs PostgreSQL's `raw_parser` on its own terms (decision
//! D27): in a process of this binary, on a thread with a 64 MiB stack,
//! with `max_stack_depth` set to 2048 kB through its assign hook, with the
//! real elog.c and with stubs for the code a parse cannot reach. A server
//! could disagree with any of those choices. So, once per pin, this
//! command starts a real server built from the same source and checks a
//! sample of the oracle's verdicts against it: where the oracle rejects,
//! the server must report the same error (severity, SQLSTATE, message,
//! detail, hint and cursor); where it accepts, the server's raw parser
//! must accept too; and in both cases the server must send the WARNINGs
//! and NOTICEs of raw parsing that the oracle captured, in the same order.
//!
//! ## The server
//!
//! The oracle's build is a full PostgreSQL `make` in the cache.
//! `crates/pg-oracle/scripts/install-pg.sh` installs it, once per pin, into
//! the prefix it was configured with (`install/` next to the tree), without
//! touching what the oracle links. Each run creates a cluster in a new
//! temporary directory (`initdb --auth=trust --encoding=UTF8 --locale=C`)
//! and starts `postgres` on a Unix socket there, with no TCP
//! (`listen_addresses = ''`), `fsync = off` and a log of LOG lines and
//! worse; every other setting keeps its default. A guard stops the server
//! and removes the directory at the end, also after an error or a panic,
//! and the server stops by itself if this process dies (the `server`
//! module).
//!
//! `initdb` and `postgres` refuse to run as root. As root, pass `--user
//! NAME`, and both run as that user (`useradd -m pgcheck` creates one).
//!
//! ## Parse, never execute
//!
//! A minimal client of protocol 3.0 (the `protocol` module, no
//! dependencies) sends each input as the extended protocol's Parse
//! message, then Sync. `exec_parse_message` (postgres.c) runs `raw_parser`
//! on the whole string, refuses more than one statement ("cannot insert
//! multiple commands into a prepared statement"), then runs parse analysis
//! and the rewriter; it never executes anything. The session sets
//! `client_encoding` to UTF8, `lc_messages` to C and a `statement_timeout`
//! (`--timeout`, 60 s), and sets the scanner settings an input names
//! (`standard_conforming_strings`, `backslash_quote`,
//! `escape_string_warning`; only `backslash_quote` for PostgreSQL 19,
//! whose server has no other) with `SET` before it.
//!
//! ## A parser error or an analysis error
//!
//! Where the oracle rejects an input, the server's raw parser has to fail
//! too, before anything else runs, so the server's answer to the input is
//! the raw parser's, and it is compared as it is.
//!
//! Where the oracle accepts, the server's answer to the input would mix in
//! parse analysis (`relation "t" does not exist`), which can even run the
//! raw parser again (a `'...'::regtype` literal is read with
//! `parseTypeString`). So the input goes as a probe instead, followed by
//! `"\n;SELECT 1;SELECT 1"`: raw parsing runs on the whole probe, and the
//! server then refuses it for holding several statements, before analysis
//! can start. "cannot insert multiple commands" therefore means that the
//! raw parser accepted, and the notices before it are raw parsing's alone.
//! The oracle parses the probe as well, and has to give it the input's
//! verdict and notices; an input whose probe does not is not comparable.
//!
//! ```text
//!  oracle rejects:  Parse(input)  -> notices, ERROR: compared field by field
//!  oracle accepts:  Parse(input "\n;SELECT 1;SELECT 1")
//!                                 -> notices, ERROR 42601 "cannot insert
//!                                    multiple commands into a prepared statement"
//! ```
//!
//! One more comparison concerns the stack. Where the oracle accepts a tree
//! too deep for its writer (54001, "stack depth limit exceeded", from
//! `outNode`; decision D21), the input is also sent as it is, and if the
//! server's parse analysis runs out of stack on it, the error has to be the
//! same, `max_stack_depth` in its hint included.
//!
//! ## The sample
//!
//! The sets of `check` (`check::inputs`), with its flags, but one, and
//! one more. Without flags, every set below, as `check` runs them by
//! default, and the multibyte inputs. `check`'s `multi` set is left out,
//! and `--multi` refused: each of its inputs is several statements, and
//! the sample is of inputs that a Parse message holds, one statement each
//! (decision D103).
//!
//! * `--golden`: every input of the golden files of pg-lexer, pg-parser
//!   and pg-node-text, with the settings their `INPUT` lines name;
//! * `--inputs`: `crates/pg-difftest/inputs/recognizer.txt` (not
//!   `inputs/modes.txt`, whose parse modes a Parse message cannot ask for);
//! * `--keywords`: every keyword in every position of its category;
//! * `--depth`: for eleven kinds of nesting, the depths around the one
//!   where Bison's stack runs out ("memory exhausted"), found with the
//!   oracle; a 1,000,000-term `+` chain, which raw parsing accepts and only
//!   a tree walk with `check_stack_depth` refuses; and the 2,500,000-term
//!   statement on which the oracle crashes in `exprLocation`
//!   (`known-differences/<major>.tsv`);
//! * `--multibyte`: errors and notices after characters of two, three and
//!   four bytes, whose cursors count characters, and an error position
//!   inside a character, which raises 22021 instead (AGENT.md open
//!   question 4);
//! * `--corpus` (or `--corpus-file FILE`): the regression corpus. A server
//!   answers its 51,936 statements in under a second, so all of them go;
//!   `--count N` sends every statement that the oracle rejects, reports
//!   a notice for or cannot answer, and a sample of the others, `N` in
//!   all, drawn with `--seed` (0);
//! * `--comments` and `--multibyte-text`: statements of the regression
//!   corpus with comments and newlines between the tokens that parser.c's
//!   filter reads together, and with their names, strings and comments
//!   in characters of 2 to 4 bytes, some names cut inside a character
//!   with a NOTICE (TODO.md item 30, decision D120); each input is one
//!   statement of the corpus, so all of them go, whatever `--count` says;
//! * `--prefixes` and `--edits`: statements of the regression corpus cut
//!   short at each token boundary, and with one token deleted, repeated
//!   or swapped with the next (TODO.md item 23, decision D124); all of
//!   them go, whatever `--count` says, but only when named: the run
//!   without flags leaves them out;
//! * `--corpus-set contrib|pl|modules|isolation|docs|ext-NAME`: the
//!   corpus of contrib's, the procedural languages' or
//!   `src/test/modules`' scripts, of the isolation tests' or the
//!   documentation's SQL blocks (TODO.md item 1), or of a source of SQL
//!   from outside PostgreSQL that `corpus/external.tsv` lists (TODO.md
//!   item 4), every statement, whatever `--count` says; not in the default
//!   run;
//! * `--collected DIR`: the inputs that PostgreSQL's own tests gave
//!   `raw_parser`, which `crates/pg-oracle/scripts/collect-pg.sh` wrote
//!   down (TODO.md item 2, decision D95);
//! * `--sentences rules|actions|depth|mutations|splices|errors|contexts|walks|
//!   accepted|spellings|operands|chains|all`:
//!   the automaton-derived statements, the corpus mutations and splices,
//!   and the walks (decisions D41, D46, D87, D90, D92 and D93); not the
//!   four sets for the deparser, unless a flag names them;
//! * psql scripts given as arguments, split as the corpus is.
//!
//! Of every set, only the inputs in the default parse mode go: it is the
//! one `pg_parse_query` runs (postgres.c L613 at the pin). A server runs
//! the other modes only from inside parse analysis or execution
//! (`typeStringToTypeName` for a `'...'::regtype` literal, PL/pgSQL),
//! where its answer is no longer raw parsing's alone.
//!
//! Before the sample, the settings the oracle assumes are compared with
//! the server's: its version, encoding, `max_stack_depth`,
//! `client_min_messages` and the scanner settings' defaults.
//!
//! ## Output
//!
//! Every difference prints the input as an `INPUT` line, which a golden
//! file takes as it is (cut after 2,000 characters), then both outcomes,
//! each server message with where the server raised it (`F:L R`). An input
//! the oracle cannot answer (its process dies), or that the server does
//! not answer in time, is "not comparable" and printed the same way, with
//! what the server did. Then a table by set: inputs, how many the oracle
//! rejects, how many it reports a NOTICE or WARNING for, compared, equal,
//! different, not comparable, and a line that counts the inputs that were
//! not comparable by why. The command fails on any difference, in the
//! settings or in the sample, and on any input that was not comparable
//! but one whose oracle process died as a `crash` entry of
//! `known-differences/<major>.tsv` explains, as `check` allows it: the
//! `--depth` set's `exprLocation` statement (TODO.md item 28, decision
//! D113). The first 20 of the others are printed. It never writes
//! expected results.

mod protocol;
mod server;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use pg_lexer::dump::{write_input, write_message};
use pg_oracle::{BackslashQuote, Gucs, Message, ParseVerdict, RawParseMode};

use crate::check::inputs::{self, Input, Selection};
use crate::check::known::{self, Entry, Kind};
use crate::check::lex_config;
use crate::golden;
use crate::paths;
use crate::pool::{Crash, Oracle, Pool, Unanswered};
use crate::rng::Rng;
use crate::sentences::Mode;
use protocol::{Connection, Failure, ParseReply, QueryReply, Report};
use server::{RunAs, Server};

/// What the probe puts after an accepted input (module docs).
const PROBE: &str = "\n;SELECT 1;SELECT 1";

/// The error a Parse of several statements gets once raw parsing has
/// accepted them all (postgres.c, `exec_parse_message`).
const MULTIPLE_COMMANDS: &str = "cannot insert multiple commands into a prepared statement";

/// The statement timeout, in seconds, unless `--timeout` says otherwise.
const TIMEOUT: u64 = 60;

/// How long a reconnection may wait for the server, which restarts after
/// a backend dies.
const RECONNECT: Duration = Duration::from_secs(60);

/// How much of a long `INPUT` line or message the report shows, in
/// characters (as `check` cuts them).
const SHOWN: usize = 2_000;

/// How many inputs that are not comparable, beyond those that the known
/// differences explain, the report prints; the rest are counted.
const LISTED: usize = 20;

/// What the server runs with besides its defaults: no fsync, since the
/// cluster is thrown away, and a log of LOG lines and worse, without the
/// statements, which can be megabytes long. Neither changes what a client
/// receives.
const SERVER_OPTIONS: [&str; 3] = [
    "fsync=off",
    "log_min_messages=log",
    "log_min_error_statement=panic",
];

struct Options {
    user: Option<String>,
    selection: Selection,
    multibyte: bool,
    /// `--count`: how many corpus statements; `None` for every one.
    count: Option<usize>,
    seed: u64,
    timeout: Duration,
    jobs: usize,
}

impl Options {
    fn parse(args: &[String]) -> Result<Options, String> {
        let mut opts = Options {
            user: None,
            selection: Selection::default(),
            multibyte: false,
            count: None,
            seed: 0,
            timeout: Duration::from_secs(TIMEOUT),
            jobs: Pool::default_jobs(),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            if arg == "--multi" {
                // A Parse message holds one statement (module docs).
                return Err("server-check: --multi is check's alone: \
                            its inputs hold several statements, and a Parse message one"
                    .into());
            }
            if opts.selection.take(arg, &mut args)? {
                continue;
            }
            let mut value = || args.next().map(String::as_str);
            match arg.as_str() {
                "--user" => opts.user = Some(value().ok_or("--user needs a name")?.to_owned()),
                "--multibyte" => opts.multibyte = true,
                "--count" => opts.count = Some(number(value(), "--count")?),
                "--seed" => opts.seed = number(value(), "--seed")?,
                "--timeout" => {
                    opts.timeout = Duration::from_secs(number::<u64>(value(), "--timeout")?.max(1));
                }
                "--jobs" => opts.jobs = number(value(), "--jobs")?,
                other if other.starts_with("--") => {
                    return Err(format!("server-check: unknown argument {other:?}"));
                }
                script => opts.selection.scripts.push(PathBuf::from(script)),
            }
        }
        if opts.selection.is_empty() && !opts.multibyte {
            opts.selection = Selection {
                golden: true,
                inputs: true,
                keywords: true,
                depth: true,
                corpus: true,
                comments: true,
                multibyte_text: true,
                sentences: inputs::SENTENCES.to_vec(),
                ..Selection::default()
            };
            opts.multibyte = true;
        }
        Ok(opts)
    }
}

fn number<T: std::str::FromStr>(value: Option<&str>, flag: &str) -> Result<T, String> {
    value
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("{flag} needs a number"))
}

pub fn run(args: &[String]) -> super::CmdResult {
    if !cfg!(feature = "oracle") {
        return Err("server-check runs the oracle: \
                    cargo run -p pg-difftest --features oracle -- server-check"
            .into());
    }
    let opts = Options::parse(args)?;
    let started = Instant::now();
    let run_as = RunAs::choose(opts.user.as_deref())?;

    let t = Instant::now();
    let prefix = server::install()?;
    let install = t.elapsed();
    let mut server = Server::start(&prefix, run_as.as_ref(), &SERVER_OPTIONS)?;
    let times = server.times;
    println!(
        "server: {}{}; install {:.1?}, {}initdb {:.1?}, start {:.1?}",
        prefix.display(),
        run_as
            .as_ref()
            .map_or(String::new(), |u| format!(", as {}", u.name)),
        install,
        if run_as.is_some() {
            format!("copy {:.1?}, ", times.copy)
        } else {
            String::new()
        },
        times.initdb,
        times.start
    );

    let pool = Pool::new(opts.jobs)?;
    let mut session = Session::new(&mut server, opts.timeout);
    let mut differences = check_settings(&mut session, &pool)?;

    let t = Instant::now();
    let Sample {
        inputs,
        sides,
        corpus,
        collected,
    } = oracle_sides(&pool, &opts)?;
    let oracle_time = t.elapsed();
    for line in [corpus, collected].into_iter().flatten() {
        println!("{line}");
    }

    let t = Instant::now();
    let mut results = Vec::with_capacity(inputs.len());
    for (input, side) in inputs.iter().zip(&sides) {
        results.push(compare(&mut session, input, side)?);
    }
    let server_time = t.elapsed();
    let (parses, reconnections) = (session.parses, session.connections.saturating_sub(1));
    session.close();
    let stopped = server.stop();

    // The oracle's crashes that a `crash` entry of the known differences
    // explains are allowed, as in `check`; any other input that is not
    // comparable fails the run (TODO.md item 28, decision D113).
    let crashes: Vec<Entry> = known::read()?
        .into_iter()
        .filter(|e| e.kind == Kind::Crash)
        .collect();
    let mut crashes_known = 0;
    let mut unanswered = Unanswered::default();
    for ((input, side), result) in inputs.iter().zip(&sides).zip(&results) {
        if let (Verdict::Equal, Some(note)) = (&result.verdict, &result.note) {
            println!("stack: {} {}: {}", input.set, input.label, cut(note));
        }
        let heading = match &result.verdict {
            Verdict::Equal => continue,
            Verdict::Different(why) => {
                differences += 1;
                format!("DIFFERENCE {} {}: {why}", input.set, input.label)
            }
            Verdict::NotComparable(why) => {
                let config = lex_config(input.gucs);
                if side.verdict.is_err() && crashes.iter().any(|e| e.matches(&input.sql, config)) {
                    crashes_known += 1;
                    format!(
                        "NOT COMPARABLE {} {}: {why}, as {} explains",
                        input.set,
                        input.label,
                        known::PATH
                    )
                } else {
                    unanswered.add(why);
                    if unanswered.count() > LISTED {
                        continue;
                    }
                    format!("NOT COMPARABLE {} {}: {why}", input.set, input.label)
                }
            }
        };
        println!("{heading}\n{}", input_line(input));
        for line in &result.lines {
            println!("  {}", cut(line));
        }
    }
    if unanswered.count() > LISTED {
        println!(
            "... and {} more not comparable",
            unanswered.count() - LISTED
        );
    }
    print_table(&inputs, &sides, &results);
    println!("server: {stopped}");
    println!(
        "server-check: {} inputs in {:.1?} (oracle {:.1?}; server {:.1?}, {parses} Parse \
         messages, {reconnections} reconnection(s)): {differences} difference(s), \
         {} not comparable",
        inputs.len(),
        started.elapsed(),
        oracle_time,
        server_time,
        crashes_known + unanswered.count()
    );
    println!(
        "server-check: not comparable: {crashes_known} whose oracle process died, as a crash \
         entry of {} explains; {}",
        known::PATH,
        match unanswered.count() {
            0 => "none else".to_owned(),
            _ => format!(
                "and, failing, {}",
                unanswered.line().replacen("not comparable: ", "", 1)
            ),
        }
    );
    if differences > 0 {
        return Err(format!(
            "{differences} difference(s) between the oracle and a server built from the same commit"
        ));
    }
    if unanswered.count() > 0 {
        return Err(format!(
            "{} input(s) not comparable that no crash entry of {} explains",
            unanswered.count(),
            known::PATH
        ));
    }
    crate::pool::any_input(inputs.len(), "inputs")
}

/// The oracle's verdict on an input, without the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Oracled {
    Accept(Vec<Message>),
    Reject(Message, Vec<Message>),
}

impl Oracled {
    fn notices(&self) -> &[Message] {
        match self {
            Oracled::Accept(notices) | Oracled::Reject(_, notices) => notices,
        }
    }
}

/// The oracle's side of one input.
struct Side {
    verdict: Result<Oracled, Crash>,
    /// The writer's error when the oracle accepts a tree too deep for it
    /// to print (54001).
    too_deep: Option<Message>,
    /// The verdict on the probe, for an input the oracle accepts.
    probe: Option<Result<Oracled, Crash>>,
}

/// `raw_parser`'s verdict on `sql` in the oracle, and the writer's 54001.
fn oracle_parse(
    oracle: &mut Oracle,
    sql: &str,
    gucs: Gucs,
) -> (Result<Oracled, Crash>, Option<Message>) {
    match oracle.parse(sql, RawParseMode::Default, gucs) {
        Err(crash) => (Err(crash), None),
        Ok(ParseVerdict::Accept {
            node_text, notices, ..
        }) => (
            Ok(Oracled::Accept(notices)),
            node_text.err().filter(|m| m.sqlstate == "54001"),
        ),
        Ok(ParseVerdict::Reject { error, notices }) => (Ok(Oracled::Reject(error, notices)), None),
    }
}

/// What a server can be sent of `sql`: the text before the first NUL,
/// where PostgreSQL stops reading (decision D6).
fn sent(sql: &str) -> &str {
    sql.split('\0').next().unwrap_or("")
}

fn probe(sql: &str) -> String {
    format!("{}{PROBE}", sent(sql))
}

/// The inputs to send, and the oracle's side of each.
struct Sample {
    inputs: Vec<Input>,
    sides: Vec<Side>,
    /// With `--count`, how the corpus was sampled.
    corpus: Option<String>,
    /// With `--collected`, the collection's summary.
    collected: Option<String>,
}

/// The sample (module docs, "The sample") and the oracle's side of each
/// input.
fn oracle_sides(pool: &Pool, opts: &Options) -> Result<Sample, String> {
    let read = inputs::read(&opts.selection, Some(&mut pool.oracle()))?;
    let collected = read.collection.as_ref().map(|c| c.summary());
    let mut list: Vec<Input> = read
        .list
        .into_iter()
        .filter(|input| input.mode == Mode::Default)
        .collect();
    if opts.multibyte {
        list.extend(multibyte_inputs());
    }
    let verdicts = pool.map(&list, |oracle, input| {
        oracle_parse(oracle, &input.sql, input.gucs)
    });
    let (keep, corpus) = sample(&list, &verdicts, opts.count, opts.seed);
    let (list, verdicts): (Vec<Input>, Vec<_>) = list
        .into_iter()
        .zip(verdicts)
        .zip(keep)
        .filter_map(|(pair, keep)| keep.then_some(pair))
        .unzip();
    let accepted: Vec<usize> = (0..list.len())
        .filter(|&i| matches!(verdicts[i].0, Ok(Oracled::Accept(_))))
        .collect();
    let probes = pool.map(&accepted, |oracle, &i| {
        oracle_parse(oracle, &probe(&list[i].sql), list[i].gucs).0
    });
    let mut probes = accepted.into_iter().zip(probes).peekable();
    let sides = verdicts
        .into_iter()
        .enumerate()
        .map(|(i, (verdict, too_deep))| Side {
            verdict,
            too_deep,
            probe: probes.next_if(|(j, _)| *j == i).map(|(_, p)| p),
        })
        .collect();
    Ok(Sample {
        inputs: list,
        sides,
        corpus,
        collected,
    })
}

/// Which inputs to send: all of them without `--count`. With it, every
/// one outside set `corpus`, and of the corpus every statement the oracle
/// rejects, reports a notice for or cannot answer, then a sample of the
/// others drawn with `seed`, `count` in all. Also returns a line that says
/// so.
fn sample(
    list: &[Input],
    verdicts: &[(Result<Oracled, Crash>, Option<Message>)],
    count: Option<usize>,
    seed: u64,
) -> (Vec<bool>, Option<String>) {
    let mut keep = vec![true; list.len()];
    let corpus: Vec<usize> = (0..list.len())
        .filter(|&i| list[i].set == "corpus")
        .collect();
    let Some(count) = count.filter(|_| !corpus.is_empty()) else {
        return (keep, None);
    };
    let mut plain: Vec<usize> = corpus
        .iter()
        .copied()
        .filter(|&i| matches!(&verdicts[i].0, Ok(Oracled::Accept(n)) if n.is_empty()))
        .collect();
    let others = corpus.len() - plain.len();
    let k = count.saturating_sub(others).min(plain.len());
    let all = plain.len();
    Rng::new(seed).shuffle(&mut plain);
    for &i in &plain[k..] {
        keep[i] = false;
    }
    let line = format!(
        "corpus: {} of {} statements: the {others} the oracle rejects, reports a notice for \
         or cannot answer, and {k} of the {all} it accepts without a notice (seed {seed})",
        others + k,
        corpus.len(),
    );
    (keep, Some(line))
}

/// Errors and notices after characters of two, three and four bytes,
/// whose cursors count characters (`PgError::cursor`), and an error
/// position inside a character, which raises 22021 instead (AGENT.md open
/// question 4). The oracle gives the expected outcome of each.
fn multibyte_inputs() -> Vec<Input> {
    let default = Gucs::default();
    // Under a setting other than the default: PostgreSQL 18's warning for
    // a backslash in a nonstandard string, or, since PostgreSQL 19's
    // scanner reads only backslash_quote, its error for `\'`.
    #[cfg(feature = "pg18")]
    let other = (
        "a nonstandard escape after 2 bytes",
        "SELECT 'é', 'a\\nb'",
        Gucs {
            standard_conforming_strings: false,
            ..Gucs::default()
        },
    );
    #[cfg(not(feature = "pg18"))]
    let other = (
        "an unsafe \\' after 2 bytes",
        "SELECT 'é', E'a\\'b'",
        Gucs {
            backslash_quote: pg_oracle::BackslashQuote::Off,
            ..Gucs::default()
        },
    );
    let cases = [
        (
            "3 bytes, then a syntax error",
            "SELECT '日本' 日本 2".to_owned(),
            default,
        ),
        (
            "4 bytes, then an unterminated comment",
            "SELECT '😀' /* x".to_owned(),
            default,
        ),
        (
            "every width, then an unterminated quoted identifier",
            "SELECT 'é', '日', '😀' FROM \"x".to_owned(),
            default,
        ),
        (
            "an identifier of 3 bytes, then a number",
            "SELECT 1 ✓ 2".to_owned(),
            default,
        ),
        (
            "quoted identifiers of 4 bytes",
            "SELECT \"𝄞\" \"𝄞\"".to_owned(),
            default,
        ),
        (
            "a string after 2 bytes, without a newline",
            "SELECT 'é' 'x'".to_owned(),
            default,
        ),
        (
            "an invalid escape in E'' after 2 bytes",
            "SELECT E'é\\u00zz'".to_owned(),
            default,
        ),
        (
            "an invalid escape in U&'' after 2 bytes",
            "SELECT U&'é\\z'".to_owned(),
            default,
        ),
        (
            "a lone surrogate in U&'' after 2 bytes",
            "SELECT U&'é\\D800'".to_owned(),
            default,
        ),
        (
            "an error position inside a character (22021)",
            "SELECT U&'''é\\z'".to_owned(),
            default,
        ),
        (
            "a UESCAPE character of 3 bytes",
            "SELECT U&'日' UESCAPE '日'".to_owned(),
            default,
        ),
        (other.0, other.1.to_owned(), other.2),
        (
            "an identifier truncated before a character of 2 bytes",
            format!("SELECT {}é FROM", "a".repeat(62)),
            default,
        ),
        (
            "a dollar quote tagged with 4 bytes, then the end of input",
            "SELECT $😀$x$😀$ +".to_owned(),
            default,
        ),
        (
            "an unterminated dollar quote after 2 bytes",
            "SELECT 'é', $$x".to_owned(),
            default,
        ),
    ];
    cases
        .into_iter()
        .map(|(label, sql, gucs)| Input {
            set: "multibyte",
            label: label.to_owned(),
            sql,
            gucs,
            mode: Mode::Default,
        })
        .collect()
}

enum Verdict {
    Equal,
    Different(String),
    NotComparable(String),
}

/// The verdict on one input, and both sides as printable lines.
struct Compared {
    verdict: Verdict,
    lines: Vec<String>,
    /// What the run says about the input even when it is equal: the stack
    /// depth comparison (module docs).
    note: Option<String>,
}

/// Sends `input` to the server and compares its answer with the oracle's.
/// `Err` means the run cannot go on (the server is gone).
fn compare(session: &mut Session<'_>, input: &Input, side: &Side) -> Result<Compared, String> {
    let mut lines = Vec::new();
    let mut note = None;
    let verdict = match &side.verdict {
        Err(crash) => {
            // What the server does is worth seeing all the same.
            lines.push(format!("oracle: {crash}"));
            let answer = session.parse(sent(&input.sql), input.gucs)?;
            answer_lines(&mut lines, "server", &answer);
            Verdict::NotComparable(format!("the oracle process {}", crash.reason))
        }
        Ok(oracled @ Oracled::Reject(error, notices)) => {
            oracle_lines(&mut lines, "oracle", oracled);
            let answer = session.parse(sent(&input.sql), input.gucs)?;
            answer_lines(&mut lines, "server", &answer);
            rejected(error, notices, &answer)
        }
        Ok(oracled @ Oracled::Accept(notices)) => {
            oracle_lines(&mut lines, "oracle", oracled);
            match &side.probe {
                Some(Ok(probed)) if probed == oracled => {
                    let answer = session.parse(&probe(&input.sql), input.gucs)?;
                    answer_lines(&mut lines, "probe", &answer);
                    match (accepted(notices, &answer), &side.too_deep) {
                        (Verdict::Equal, Some(writer)) => {
                            lines.push(format!("oracle: too deep to print: {}", render(writer)));
                            let answer = session.parse(sent(&input.sql), input.gucs)?;
                            answer_lines(&mut lines, "server", &answer);
                            note = Some(match &answer {
                                Answer::Reply(reply) if reply.result.is_err() => format!(
                                    "the oracle's writer: {}; the server's parse analysis: {}",
                                    render(writer),
                                    reply
                                        .result
                                        .as_ref()
                                        .err()
                                        .map_or(String::new(), |e| render_report(e))
                                ),
                                _ => "the server's parse analysis gives no error".to_owned(),
                            });
                            too_deep(writer, &answer)
                        }
                        (verdict, _) => verdict,
                    }
                }
                Some(Ok(probed)) => {
                    oracle_lines(&mut lines, "oracle on the probe", probed);
                    Verdict::NotComparable(
                        "the oracle's verdict on the probe is not the input's".into(),
                    )
                }
                Some(Err(crash)) => {
                    lines.push(format!("oracle on the probe: {crash}"));
                    Verdict::NotComparable(format!(
                        "the oracle process {} on the probe",
                        crash.reason
                    ))
                }
                None => Verdict::NotComparable("no probe".into()),
            }
        }
    };
    Ok(Compared {
        verdict,
        lines,
        note,
    })
}

/// Where the oracle rejects: the same error and notices.
fn rejected(error: &Message, notices: &[Message], answer: &Answer) -> Verdict {
    let reply = match answer {
        Answer::Reply(reply) => reply,
        Answer::Died(_) => {
            return Verdict::Different(
                "the server's backend died where the oracle reports an error".into(),
            );
        }
        Answer::Timeout => {
            return Verdict::NotComparable("no answer from the server in time".into());
        }
    };
    match &reply.result {
        Err(e) if is_timeout(e) => Verdict::NotComparable("statement timeout".into()),
        Ok(()) => Verdict::Different("the server accepts it".into()),
        Err(e) if !same(error, e) => Verdict::Different("the error differs".into()),
        Err(_) if !same_all(notices, &reply.notices) => {
            Verdict::Different("the notices differ".into())
        }
        Err(_) => Verdict::Equal,
    }
}

/// Where the oracle accepts: the probe's answer (module docs, "A parser
/// error or an analysis error").
fn accepted(notices: &[Message], answer: &Answer) -> Verdict {
    let reply = match answer {
        Answer::Reply(reply) => reply,
        Answer::Died(_) => {
            return Verdict::Different(
                "the server's backend died in raw parsing, where the oracle accepts".into(),
            );
        }
        Answer::Timeout => {
            return Verdict::NotComparable("no answer from the server in time".into());
        }
    };
    match &reply.result {
        Err(e) if is_timeout(e) => Verdict::NotComparable("statement timeout".into()),
        Err(e) if e.sqlstate == "42601" && e.message == MULTIPLE_COMMANDS => {
            if same_all(notices, &reply.notices) {
                Verdict::Equal
            } else {
                Verdict::Different("the notices differ".into())
            }
        }
        Err(_) => Verdict::Different("the server's raw parser rejects it".into()),
        Ok(()) => Verdict::Different("the server took the probe for one statement".into()),
    }
}

/// Where the oracle's writer runs out of stack: if the server's parse
/// analysis does too, the same error.
fn too_deep(writer: &Message, answer: &Answer) -> Verdict {
    let reply = match answer {
        Answer::Reply(reply) => reply,
        Answer::Died(_) => {
            return Verdict::NotComparable("the server's backend died in parse analysis".into());
        }
        Answer::Timeout => {
            return Verdict::NotComparable("no answer from the server in time".into());
        }
    };
    match &reply.result {
        Err(e) if e.sqlstate == "54001" => {
            if same(writer, e) {
                Verdict::Equal
            } else {
                Verdict::Different("the stack depth error differs".into())
            }
        }
        Err(e) if is_timeout(e) => {
            Verdict::NotComparable("statement timeout in parse analysis".into())
        }
        // Analysis stopped at another error, or got through.
        _ => Verdict::Equal,
    }
}

fn is_timeout(e: &Report) -> bool {
    e.sqlstate == "57014"
}

/// The oracle's message and the server's are the same at level L1.
fn same(m: &Message, r: &Report) -> bool {
    m.severity == r.severity
        && m.sqlstate == r.sqlstate
        && m.message == r.message
        && m.detail == r.detail
        && m.hint == r.hint
        && m.cursor == r.position
}

fn same_all(ms: &[Message], rs: &[Report]) -> bool {
    ms.len() == rs.len() && ms.iter().zip(rs).all(|(m, r)| same(m, r))
}

fn oracle_lines(lines: &mut Vec<String>, who: &str, verdict: &Oracled) {
    for m in verdict.notices() {
        lines.push(format!("{who}: {}", render(m)));
    }
    match verdict {
        Oracled::Accept(_) => lines.push(format!("{who}: OK")),
        Oracled::Reject(error, _) => lines.push(format!("{who}: {}", render(error))),
    }
}

fn answer_lines(lines: &mut Vec<String>, who: &str, answer: &Answer) {
    match answer {
        Answer::Died(how) => lines.push(format!("{who}: the connection closed: {how}")),
        Answer::Timeout => lines.push(format!("{who}: no answer in time")),
        Answer::Reply(reply) => {
            for r in &reply.notices {
                lines.push(format!("{who}: {}", render_report(r)));
            }
            match &reply.result {
                Ok(()) => lines.push(format!("{who}: OK (ParseComplete)")),
                Err(e) => lines.push(format!("{who}: {}", render_report(e))),
            }
        }
    }
}

fn render(m: &Message) -> String {
    let mut out = String::new();
    golden::render_message(&mut out, m);
    out
}

/// A server message as a golden line, then where the server raised it.
fn render_report(r: &Report) -> String {
    let mut out = String::new();
    write_message(
        &mut out,
        &r.severity,
        &r.sqlstate,
        &r.message,
        r.position,
        r.detail.as_deref(),
        r.hint.as_deref(),
    );
    out.push_str(&format!(" ({})", r.location()));
    out
}

/// The `INPUT` line of an input, cut as `check` cuts it.
fn input_line(input: &Input) -> String {
    let mut line = String::new();
    write_input(&mut line, &input.sql, input.parse_options().lex);
    match line.char_indices().nth(SHOWN) {
        Some((at, _)) => format!(
            "INPUT {} ... ({} bytes; the label says how to make it)",
            &line[..at],
            input.sql.len()
        ),
        None => format!("INPUT {line}"),
    }
}

fn cut(line: &str) -> String {
    match line.char_indices().nth(SHOWN) {
        Some((at, _)) => format!("{} ... ({} bytes)", &line[..at], line.len()),
        None => line.to_owned(),
    }
}

/// The server's answer to a Parse.
enum Answer {
    Reply(ParseReply),
    /// The connection closed without an answer: the backend died, and with
    /// it every other one while the server restarted. What the server
    /// logged about it.
    Died(String),
    /// No answer within the statement timeout and a margin.
    Timeout,
}

/// One connection at a time to the server, with the scanner settings of
/// the last input.
struct Session<'a> {
    server: &'a mut Server,
    conn: Option<Connection>,
    gucs: Gucs,
    params: Vec<(&'static str, String)>,
    /// For each read and write: the statement timeout and a margin.
    timeout: Duration,
    /// How much of the server's log has been read.
    log_read: u64,
    connections: usize,
    parses: usize,
}

impl<'a> Session<'a> {
    fn new(server: &'a mut Server, statement_timeout: Duration) -> Session<'a> {
        let log_read = server.log_from(0).1;
        Session {
            server,
            conn: None,
            gucs: Gucs::default(),
            params: vec![
                ("user", server::SUPERUSER.to_owned()),
                ("database", "postgres".to_owned()),
                ("application_name", "pg-difftest server-check".to_owned()),
                ("client_encoding", "UTF8".to_owned()),
                ("lc_messages", "C".to_owned()),
                (
                    "statement_timeout",
                    format!("{}s", statement_timeout.as_secs()),
                ),
            ],
            timeout: statement_timeout + Duration::from_secs(30),
            log_read,
            connections: 0,
            parses: 0,
        }
    }

    /// A Parse of `sql` under `gucs`. `Err` means the run cannot go on.
    fn parse(&mut self, sql: &str, gucs: Gucs) -> Result<Answer, String> {
        self.set(gucs)?;
        let Some(conn) = self.conn.as_mut() else {
            return Err("server-check: no connection".into());
        };
        self.parses += 1;
        let failure = match conn.parse(sql) {
            Ok(reply) => return Ok(Answer::Reply(reply)),
            Err(failure) => failure,
        };
        self.conn = None;
        match failure {
            Failure::Io(e) if protocol::timed_out(&e) => Ok(Answer::Timeout),
            // Wait for the server to restart, then read what it logged.
            Failure::Io(_) | Failure::Refused(_) => {
                self.connect()?;
                let (log, end) = self.server.log_from(self.log_read);
                self.log_read = end;
                Ok(Answer::Died(format!("{failure}; {}", exits(&log))))
            }
            Failure::Protocol(_) => Err(format!("server-check: {failure}")),
        }
    }

    /// Runs `sql` with the simple query protocol, which executes: for
    /// settings only.
    fn query(&mut self, sql: &str) -> Result<QueryReply, String> {
        self.set(Gucs::default())?;
        let Some(conn) = self.conn.as_mut() else {
            return Err("server-check: no connection".into());
        };
        conn.simple_query(sql)
            .map_err(|e| format!("server-check: {sql}: {e}"))
    }

    /// Connects if need be, and sets the scanner settings to `gucs`.
    fn set(&mut self, gucs: Gucs) -> Result<(), String> {
        if self.conn.is_none() {
            self.connect()?;
        }
        if self.gucs == gucs {
            return Ok(());
        }
        // PostgreSQL 19 refuses standard_conforming_strings = off and has
        // no escape_string_warning; the oracle never asks for either there.
        let sql = if cfg!(feature = "pg18") {
            format!(
                "SET standard_conforming_strings = {}; SET backslash_quote = {}; \
                 SET escape_string_warning = {}",
                on_off(gucs.standard_conforming_strings),
                backslash_quote(gucs.backslash_quote),
                on_off(gucs.escape_string_warning)
            )
        } else {
            format!(
                "SET backslash_quote = {}",
                backslash_quote(gucs.backslash_quote)
            )
        };
        let Some(conn) = self.conn.as_mut() else {
            return Err("server-check: no connection".into());
        };
        match conn.simple_query(&sql) {
            Ok(QueryReply { error: None, .. }) => {
                self.gucs = gucs;
                Ok(())
            }
            Ok(QueryReply { error: Some(e), .. }) => {
                Err(format!("server-check: {sql}: {} {}", e.sqlstate, e.message))
            }
            Err(e) => Err(format!("server-check: {sql}: {e}")),
        }
    }

    /// Connects, waiting while the server starts or restarts after a
    /// backend died (FATAL 57P03).
    fn connect(&mut self) -> Result<(), String> {
        let params: Vec<(&str, &str)> = self
            .params
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        let started = Instant::now();
        loop {
            match Connection::connect(self.server.socket(), &params, self.timeout) {
                Ok(conn) => {
                    self.conn = Some(conn);
                    // A new session has the server's defaults, which
                    // `check_settings` compares with the oracle's.
                    self.gucs = Gucs::default();
                    self.connections += 1;
                    return Ok(());
                }
                Err(Failure::Io(_) | Failure::Refused(_))
                    if started.elapsed() < RECONNECT && self.server.is_running() =>
                {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => {
                    return Err(format!(
                        "server-check: cannot connect to the server: {e}\nits log ends:\n{}",
                        self.server.log_tail()
                    ));
                }
            }
        }
    }

    fn close(&mut self) {
        if let Some(conn) = self.conn.take() {
            conn.terminate();
        }
    }
}

/// What the server logged about backends that ended, such as "server
/// process (PID 7) was terminated by signal 11: Segmentation fault".
fn exits(log: &str) -> String {
    let lines: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("terminated by signal") || l.contains("exited with exit code"))
        .map(|l| l.split_once("LOG:  ").map_or(l, |(_, m)| m))
        .collect();
    if lines.is_empty() {
        "the server logged no backend exit".into()
    } else {
        format!("the server logged: {}", lines.join("; "))
    }
}

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

fn backslash_quote(b: BackslashQuote) -> &'static str {
    match b {
        BackslashQuote::Off => "off",
        BackslashQuote::On => "on",
        BackslashQuote::SafeEncoding => "safe_encoding",
    }
}

/// The settings the oracle assumes (`pg-oracle`'s `oracle.c`), against the
/// server's. Returns how many differ.
fn check_settings(session: &mut Session<'_>, pool: &Pool) -> Result<usize, String> {
    let pin = pool
        .oracle()
        .pin()
        .map_err(|c| format!("server-check: {c}"))?;
    let (_, tag, _) = paths::pin()?;
    let defaults = Gucs::default();
    let expected = [
        (
            "server_version",
            tag.strip_prefix("REL_").unwrap_or(&tag).replace('_', "."),
            "the pin",
        ),
        ("server_encoding", "UTF8".to_owned(), "SetDatabaseEncoding"),
        (
            "max_stack_depth",
            pg_oracle::max_stack_depth_kb().to_string(),
            "assign_max_stack_depth",
        ),
        (
            "client_min_messages",
            "notice".to_owned(),
            "INFO, NOTICE and WARNING reach the client",
        ),
        (
            "standard_conforming_strings",
            on_off(defaults.standard_conforming_strings).to_owned(),
            "Gucs::default()",
        ),
        (
            "backslash_quote",
            backslash_quote(defaults.backslash_quote).to_owned(),
            "Gucs::default()",
        ),
        (
            "escape_string_warning",
            // PostgreSQL 19 has no such setting.
            if cfg!(feature = "pg18") {
                on_off(defaults.escape_string_warning)
            } else {
                "(none)"
            }
            .to_owned(),
            "Gucs::default()",
        ),
    ];
    println!("settings: the oracle ({pin}) against the server");
    let mut differences = 0;
    for (name, oracle, source) in expected {
        let sql = format!("SELECT setting FROM pg_settings WHERE name = '{name}'");
        let reply = session.query(&sql)?;
        let server = match (&reply.error, reply.rows.first()) {
            (Some(e), _) => format!("{} {}", e.sqlstate, e.message),
            (None, Some(Some(value))) => value.clone(),
            (None, _) => "(none)".to_owned(),
        };
        let mark = if server == oracle {
            ""
        } else {
            differences += 1;
            "  DIFFERENT"
        };
        println!("  {name:<28} {oracle:<14} {server:<14} ({source}){mark}");
    }
    Ok(differences)
}

fn print_table(inputs: &[Input], sides: &[Side], results: &[Compared]) {
    let header = [
        "inputs",
        "rejected",
        "notices",
        "compared",
        "equal",
        "different",
        "not comparable",
    ];
    println!("{:<20} {}", "set", header.join("  "));
    let mut sets: Vec<&str> = Vec::new();
    for input in inputs {
        if !sets.contains(&input.set) {
            sets.push(input.set);
        }
    }
    let mut total = [0usize; 7];
    for set in sets {
        let mut row = [0usize; 7];
        for ((input, side), result) in inputs.iter().zip(sides).zip(results) {
            if input.set != set {
                continue;
            }
            row[0] += 1;
            if let Ok(verdict) = &side.verdict {
                row[1] += usize::from(matches!(verdict, Oracled::Reject(..)));
                row[2] += usize::from(!verdict.notices().is_empty());
            }
            let column = match result.verdict {
                Verdict::Equal => 4,
                Verdict::Different(_) => 5,
                Verdict::NotComparable(_) => 6,
            };
            row[3] += usize::from(column != 6);
            row[column] += 1;
        }
        print_row(set, &header, &row);
        for (t, r) in total.iter_mut().zip(row) {
            *t += r;
        }
    }
    print_row("total", &header, &total);
}

/// A row of the table, each number right-aligned under its heading.
fn print_row(name: &str, header: &[&str; 7], row: &[usize; 7]) {
    let cells: Vec<String> = header
        .iter()
        .zip(row)
        .map(|(h, n)| format!("{n:>width$}", width = h.len()))
        .collect();
    println!("{name:<20} {}", cells.join("  "));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(severity: &'static str, cursor: i32) -> Message {
        Message {
            severity,
            sqlstate: "42601".into(),
            message: "syntax error at end of input".into(),
            detail: None,
            hint: Some("h".into()),
            cursor,
            filename: "scan.l".into(),
            lineno: 1228,
        }
    }

    fn report(severity: &str, position: i32, file: &str) -> Report {
        Report {
            severity: severity.into(),
            sqlstate: "42601".into(),
            message: "syntax error at end of input".into(),
            hint: Some("h".into()),
            position,
            file: Some(file.into()),
            ..Report::default()
        }
    }

    fn reply(notices: Vec<Report>, result: Result<(), Report>) -> Answer {
        Answer::Reply(ParseReply {
            notices,
            result: result.map_err(Box::new),
        })
    }

    fn multiple_commands() -> Report {
        Report {
            severity: "ERROR".into(),
            sqlstate: "42601".into(),
            message: MULTIPLE_COMMANDS.into(),
            file: Some("postgres.c".into()),
            ..Report::default()
        }
    }

    #[test]
    fn l1_compares_every_field_but_where_the_server_raised_it() {
        let m = message("ERROR", 14);
        assert!(same(&m, &report("ERROR", 14, "scan.l")));
        assert!(same(&m, &report("ERROR", 14, "gram.y")));
        assert!(!same(&m, &report("ERROR", 15, "scan.l")));
        assert!(!same(&m, &report("WARNING", 14, "scan.l")));
        let mut r = report("ERROR", 14, "scan.l");
        r.detail = Some("d".into());
        assert!(!same(&m, &r));
        assert!(same_all(
            std::slice::from_ref(&m),
            &[report("ERROR", 14, "x")]
        ));
        assert!(!same_all(&[m.clone(), m], &[report("ERROR", 14, "x")]));
    }

    #[test]
    fn a_rejected_input_needs_the_same_error_and_notices() {
        let error = message("ERROR", 3);
        let warning = message("WARNING", 1);
        let answer = reply(
            vec![report("WARNING", 1, "gram.y")],
            Err(report("ERROR", 3, "scan.l")),
        );
        assert!(matches!(
            rejected(&error, std::slice::from_ref(&warning), &answer),
            Verdict::Equal
        ));
        assert!(matches!(
            rejected(&error, &[], &answer),
            Verdict::Different(_)
        ));
        assert!(matches!(
            rejected(&error, &[], &reply(vec![], Ok(()))),
            Verdict::Different(_)
        ));
        assert!(matches!(
            rejected(&error, &[], &Answer::Died("x".into())),
            Verdict::Different(_)
        ));
        assert!(matches!(
            rejected(&error, &[], &Answer::Timeout),
            Verdict::NotComparable(_)
        ));
        let mut timeout = report("ERROR", 0, "postgres.c");
        timeout.sqlstate = "57014".into();
        assert!(matches!(
            rejected(&error, &[], &reply(vec![], Err(timeout))),
            Verdict::NotComparable(_)
        ));
    }

    #[test]
    fn an_accepted_input_needs_the_multiple_commands_error_on_its_probe() {
        let warning = message("WARNING", 8);
        let server_warning = report("WARNING", 8, "gram.y");
        let probe = reply(vec![server_warning.clone()], Err(multiple_commands()));
        assert!(matches!(
            accepted(std::slice::from_ref(&warning), &probe),
            Verdict::Equal
        ));
        // A missing or extra notice.
        assert!(matches!(accepted(&[], &probe), Verdict::Different(_)));
        // The raw parser fails on the probe, or the backend dies in it.
        let failed = reply(vec![], Err(report("ERROR", 20, "scan.l")));
        assert!(matches!(accepted(&[], &failed), Verdict::Different(_)));
        assert!(matches!(
            accepted(&[], &Answer::Died("x".into())),
            Verdict::Different(_)
        ));
        assert!(matches!(
            accepted(&[], &Answer::Timeout),
            Verdict::NotComparable(_)
        ));
    }

    #[test]
    fn a_tree_too_deep_to_print_needs_the_same_stack_error_if_any() {
        let mut writer = message("ERROR", 0);
        writer.sqlstate = "54001".into();
        writer.message = "stack depth limit exceeded".into();
        let mut analysis = report("ERROR", 0, "stack_depth.c");
        analysis.sqlstate = "54001".into();
        analysis.message = "stack depth limit exceeded".into();
        assert!(matches!(
            too_deep(&writer, &reply(vec![], Err(analysis.clone()))),
            Verdict::Equal
        ));
        analysis.hint = Some("(currently 100kB)".into());
        assert!(matches!(
            too_deep(&writer, &reply(vec![], Err(analysis))),
            Verdict::Different(_)
        ));
        // Analysis stopped somewhere else: nothing to compare.
        let other = reply(vec![], Err(report("ERROR", 8, "parse_func.c")));
        assert!(matches!(too_deep(&writer, &other), Verdict::Equal));
    }

    #[test]
    fn the_probe_follows_the_text_before_a_nul() {
        assert_eq!(sent("SELECT 1\0garbage"), "SELECT 1");
        assert_eq!(probe("SELECT 1\0garbage"), "SELECT 1\n;SELECT 1;SELECT 1");
        // A comment at the end of the input ends at the newline.
        assert_eq!(probe("SELECT 1 -- c"), "SELECT 1 -- c\n;SELECT 1;SELECT 1");
    }

    #[test]
    fn the_sample_keeps_what_the_oracle_rejects_or_reports_notices_for() {
        let input = |set: &'static str, n: usize| Input {
            set,
            label: n.to_string(),
            sql: String::new(),
            gucs: Gucs::default(),
            mode: Mode::Default,
        };
        let list: Vec<Input> = (0..10)
            .map(|n| input(if n < 8 { "corpus" } else { "golden" }, n))
            .collect();
        let accept = (Ok(Oracled::Accept(vec![])), None);
        let mut verdicts: Vec<_> = (0..10).map(|_| accept.clone()).collect();
        verdicts[1] = (Ok(Oracled::Reject(message("ERROR", 1), vec![])), None);
        verdicts[2] = (Ok(Oracled::Accept(vec![message("WARNING", 1)])), None);
        let (keep, line) = sample(&list, &verdicts, Some(4), 7);
        assert_eq!(keep.iter().filter(|&&k| k).count(), 6);
        assert!(keep[1] && keep[2] && keep[8] && keep[9]);
        assert!(
            line.expect("a corpus")
                .starts_with("corpus: 4 of 8 statements")
        );
        // The same seed draws the same sample; all keeps every statement.
        assert_eq!(sample(&list, &verdicts, Some(4), 7).0, keep);
        assert!(sample(&list, &verdicts, None, 7).0.iter().all(|&k| k));
        assert!(sample(&list, &verdicts, Some(0), 7).0[1]);
    }

    #[test]
    fn exits_are_read_from_the_log() {
        let log = "2026-12-20 10:00:00.000 UTC [7] LOG:  server process (PID 9) was \
                   terminated by signal 11: Segmentation fault\n\
                   2026-12-20 10:00:00.000 UTC [7] LOG:  terminating any other active \
                   server processes\n";
        assert_eq!(
            exits(log),
            "the server logged: server process (PID 9) was terminated by signal 11: \
             Segmentation fault"
        );
        assert_eq!(exits(""), "the server logged no backend exit");
    }

    #[test]
    fn options_select_check_s_sets_and_the_multibyte_one() {
        let args =
            |words: &[&str]| -> Vec<String> { words.iter().map(|w| (*w).to_owned()).collect() };
        let opts = Options::parse(&[]).expect("no arguments");
        assert!(opts.multibyte && opts.selection.golden && opts.selection.corpus);
        assert_eq!(opts.selection.sentences, inputs::SENTENCES);
        // check's set of several statements per input is not one of them,
        // and its sets of single statements made from the corpus are.
        assert!(!opts.selection.multi);
        assert!(opts.selection.comments && opts.selection.multibyte_text);
        // The cuts and the edits go only when named (decision D124).
        assert!(!opts.selection.prefixes && !opts.selection.edits);
        let named = Options::parse(&args(&["--prefixes", "--edits"])).expect("two sets");
        assert!(named.selection.prefixes && named.selection.edits && !named.selection.corpus);
        assert_eq!(opts.count, None);
        let opts = Options::parse(&args(&["--multibyte", "--count", "300", "--user", "u"]))
            .expect("arguments");
        assert!(opts.multibyte && opts.selection.is_empty());
        assert_eq!((opts.count, opts.user.as_deref()), (Some(300), Some("u")));
        let opts = Options::parse(&args(&["--golden", "x.sql"])).expect("arguments");
        assert!(!opts.multibyte && opts.selection.golden);
        assert_eq!(opts.selection.scripts, [PathBuf::from("x.sql")]);
        assert!(Options::parse(&args(&["--count", "all"])).is_err());
        assert!(Options::parse(&args(&["--write"])).is_err());
        let refused = Options::parse(&args(&["--golden", "--multi"])).err();
        assert!(
            refused
                .as_ref()
                .is_some_and(|e| e.contains("Parse message")),
            "{refused:?}"
        );
    }
}
