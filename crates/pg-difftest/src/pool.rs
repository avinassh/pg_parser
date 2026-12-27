//! The oracle in a pool of subprocesses (decision D22).
//!
//! PostgreSQL can crash on input it should only reject: at the pin,
//! `exprLocation` recurses without a stack check, and 2,500,000 nested
//! levels overflow even the oracle thread's 64 MiB stack, which aborts the
//! process (decision D27, `known-differences/<major>.tsv`). In process, that would
//! end the run. So the commands that run the oracle over many inputs call
//! it through [`Oracle`]: each of their threads owns one `pg-difftest
//! oracle-worker` process and sends it requests over a pipe. When the
//! process dies, the call that killed it returns a [`Crash`], which makes
//! that input "not comparable", and the next call starts a new process.
//!
//! ```text
//!  pg-difftest baseline                         pg-difftest oracle-worker
//!  +---------------------------+   request     +-------------------------+
//!  | thread 1: Oracle ---------+-------------> | pg_oracle::parse/lex/.. |
//!  |                   <-------+-------------  |                         |
//!  | thread 2: Oracle ---------+---> ...       +-------------------------+
//!  |   ...  (Pool::map)        |   reply        one process per thread;
//!  +---------------------------+                restarted after a crash
//! ```
//!
//! ## Protocol
//!
//! Integers are little-endian. A request is a `u32` length and then:
//!
//! | Op | Arguments | Reply payload |
//! |---|---|---|
//! | 1 parse | mode `u8` ([`RawParseMode`]), gucs, sql | [`ParseVerdict`] |
//! | 2 lex | level `u8` (0 `core_yylex`, 1 `base_yylex`), gucs, sql | [`LexRun`] |
//! | 3 recognize | gucs, sql | `Result<(), Message>` |
//! | 4 pin | | the pin |
//! | 5 lex each | `u32` count, then per call: level, gucs, `u32` length, sql | `u32` count, then a [`LexRun`] per call |
//! | 6 time | mode `u8`, gucs, runs `u8`, sql | [`Timing`]: our time and `raw_parser`'s in nanoseconds (`u64` each), then a `u8` of flags: 1 we accept, 2 `raw_parser` accepts, 4 a debug build |
//!
//! `gucs` is three bytes: `standard_conforming_strings`, `backslash_quote`
//! (0 off, 1 on, 2 safe_encoding) and `escape_string_warning`; `sql` is the
//! rest of the request. Op 6 times our parser and `raw_parser` in the
//! worker, the fastest of `runs` each (`crate::fuzz::time`), for the `cost`
//! fuzz target. A reply is `PGO1`, a `u32` length and the payload, whose
//! encoding [`Encoder`] and [`Decoder`] define. The magic catches anything
//! else that writes to the worker's stdout.
//!
//! ## Many calls in one request
//!
//! A round trip to a worker costs more than lexing a short input, and
//! `lexcheck` lexes millions of them. [`Oracle::lex_each`] sends many
//! `lex` calls in one request (op 5). If the worker dies on one of them,
//! the reply for all of them is lost, so each call is then sent again on
//! its own: the crash is reported for the call that causes it, and the
//! others still get their answers.
//!
//! ```text
//!  lex_each([a, b, c])  --- op 5 [a b c] --->  worker dies on b
//!                       --- op 2 a ---------->  new worker: run(a)
//!                       --- op 2 b ---------->  dies again: Crash for b
//!                       --- op 2 c ---------->  new worker: run(c)
//!  = [Ok(run(a)), Err(Crash), Ok(run(c))]
//! ```
//!
//! ## A crash on demand
//!
//! No input is known to crash PostgreSQL's scanner at the pin, so the
//! tests of `lexcheck`'s crash path make the worker crash themselves: a
//! worker whose environment sets [`ABORT_ON`] aborts, as a crash inside
//! PostgreSQL would, before it runs any call whose SQL is exactly that
//! value (`tests/lexcheck.rs`). The test of `deparse`'s crash path does the
//! same with a printed text (`tests/deparse.rs`).
//!
//! A worker whose environment sets [`ABORT_ALL`] (to anything) aborts
//! before every call that takes an input: a worker that has stopped
//! working. It still answers the pin, which takes none, so a command
//! gets as far as its inputs. Every command that runs on the pool then
//! fails, since none passes with more inputs not comparable than its
//! input sets allow ([`Unanswered`]; TODO.md item 28), and every fuzz
//! target that runs a worker stops before its first input
//! (`tests/dead_oracle.rs` and `tests/fuzz.rs`). Both variables are test
//! hooks. A run with no input at all compares nothing too, and fails
//! the same way ([`any_input`]).

use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use pg_oracle::{
    BackslashQuote, Gucs, LexLevel, LexRun, Message, ParseVerdict, RawParseMode, Token, TokenValue,
};

use crate::fuzz::Timing;
use crate::sentences::Mode;

/// The hidden command that runs a worker (`lib.rs`, [`crate::run`]).
pub const WORKER_COMMAND: &str = "oracle-worker";

/// The environment variable that makes a worker abort on one input (module
/// docs, "A crash on demand"). For tests only.
pub const ABORT_ON: &str = "PG_DIFFTEST_WORKER_ABORT_ON";

/// The environment variable that makes a worker abort on every input
/// (module docs, "A crash on demand"). For tests only.
pub const ABORT_ALL: &str = "PG_DIFFTEST_WORKER_ABORT_ALL";

const MAGIC: [u8; 4] = *b"PGO1";
const OP_PARSE: u8 = 1;
const OP_LEX: u8 = 2;
const OP_RECOGNIZE: u8 = 3;
const OP_PIN: u8 = 4;
const OP_LEX_EACH: u8 = 5;
const OP_TIME: u8 = 6;

/// How much of a worker's stderr is kept for the crash report.
const STDERR_TAIL: usize = 16 * 1024;

/// Why an oracle call has no answer: its process died, or answered
/// something that is not a reply. The input is "not comparable".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crash {
    /// How the process ended, such as "was killed by signal 6 (SIGABRT)":
    /// what baselines record, since it does not depend on the toolchain.
    pub reason: String,
    /// The last line the process wrote to stderr, if any, such as Rust's
    /// "fatal runtime error: stack overflow". For people, not baselines.
    pub stderr: String,
}

impl std::fmt::Display for Crash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.stderr.is_empty() {
            write!(f, "the oracle process {}", self.reason)
        } else {
            write!(f, "the oracle process {} ({})", self.reason, self.stderr)
        }
    }
}

/// The inputs of a run that the oracle had no answer for, by why: what a
/// command's report says of them, and its verdict (TODO.md item 28).
///
/// An input whose oracle process died is not comparable (decision D22):
/// nothing is compared on it. A worker that died on every input would
/// let a command pass having compared nothing, so a command fails when
/// more of its inputs are not comparable than its input sets allow:
/// `check` and `server-check` allow the crashes that a `crash` entry of
/// `known-differences/<major>.tsv` explains, and `check` the trees too
/// deep for the oracle to print as well; every other command allows
/// none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unanswered {
    /// How many inputs, by why, in the order first seen.
    reasons: Vec<(String, usize)>,
}

impl Unanswered {
    /// Count one input, not comparable because of `why`: how the oracle's
    /// process died, without its stderr, so that crashes alike count
    /// together (`format!("the oracle process {}", crash.reason)`).
    pub fn add(&mut self, why: &str) {
        match self.reasons.iter_mut().find(|(r, _)| r == why) {
            Some((_, n)) => *n += 1,
            None => self.reasons.push((why.to_owned(), 1)),
        }
    }

    /// Count one input whose oracle process died.
    pub fn crash(&mut self, crash: &Crash) {
        self.add(&format!("the oracle process {}", crash.reason));
    }

    /// Count the inputs that `other` counts.
    pub fn merge(&mut self, other: Unanswered) {
        for (why, n) in other.reasons {
            match self.reasons.iter_mut().find(|(r, _)| *r == why) {
                Some((_, m)) => *m += n,
                None => self.reasons.push((why, n)),
            }
        }
    }

    /// How many inputs.
    pub fn count(&self) -> usize {
        self.reasons.iter().map(|(_, n)| n).sum()
    }

    /// A report's line: `not comparable: 0`, or the count and each
    /// reason with its count.
    pub fn line(&self) -> String {
        let mut line = format!("not comparable: {}", self.count());
        for (i, (why, n)) in self.reasons.iter().enumerate() {
            line.push_str(if i == 0 { " (" } else { "; " });
            line.push_str(&format!("{n} because {why}"));
        }
        if !self.reasons.is_empty() {
            line.push(')');
        }
        line
    }

    /// `Err` when any input was not comparable, for a command whose input
    /// sets allow none.
    pub fn verdict(&self, what: &str) -> Result<(), String> {
        match self.count() {
            0 => Ok(()),
            n => Err(format!(
                "the oracle had no answer for {n} {what}, and none may go uncompared \
                 ({})",
                self.line()
            )),
        }
    }
}

/// `Err` when a run has no input at all, `inputs` being 0: an empty file,
/// corpus or collection, or a set or a filter that kept nothing. Such a
/// run compares nothing, as one whose every input goes unanswered does,
/// and must not pass either (TODO.md item 28, decision D113). `what`
/// names the inputs, as in "no statements to compare".
pub fn any_input(inputs: usize, what: &str) -> Result<(), String> {
    match inputs {
        0 => Err(format!(
            "no {what} to compare in the input sets, and a run that compares nothing does not \
             pass"
        )),
        _ => Ok(()),
    }
}

/// A pool of oracle processes for [`Pool::map`].
pub struct Pool {
    exe: PathBuf,
    jobs: usize,
}

impl Pool {
    /// A pool of `jobs` workers (at least one), running this executable.
    pub fn new(jobs: usize) -> Result<Pool, String> {
        let exe = std::env::current_exe().map_err(|e| format!("cannot find pg-difftest: {e}"))?;
        Ok(Pool {
            exe,
            jobs: jobs.max(1),
        })
    }

    /// One oracle process of this pool's kind, for calls outside
    /// [`Pool::map`].
    pub fn oracle(&self) -> Oracle {
        Oracle::new(&self.exe)
    }

    /// The number of workers when `--jobs` is not given: one per CPU.
    pub fn default_jobs() -> usize {
        std::thread::available_parallelism().map_or(1, usize::from)
    }

    /// Runs `f` on every item, on `jobs` threads that each own an
    /// [`Oracle`], and returns the results in the order of `items`.
    pub fn map<T, R, F>(&self, items: &[T], f: F) -> Vec<R>
    where
        T: Sync,
        R: Send,
        F: Fn(&mut Oracle, &T) -> R + Sync,
    {
        self.map_with(items, || (), |oracle, (), item| f(oracle, item))
    }

    /// [`Pool::map`], with a state of each thread's own, which `state`
    /// makes when the thread starts and `f` changes: `check --reuse`
    /// keeps a `Parser` per thread in it. The threads take the items in
    /// no fixed order, so what a state saw before an item can change from
    /// one run to the next.
    pub fn map_with<T, S, R, I, F>(&self, items: &[T], state: I, f: F) -> Vec<R>
    where
        T: Sync,
        R: Send,
        I: Fn() -> S + Sync,
        F: Fn(&mut Oracle, &mut S, &T) -> R + Sync,
    {
        let next = AtomicUsize::new(0);
        let threads = self.jobs.min(items.len()).max(1);
        let mut slots: Vec<Option<R>> = items.iter().map(|_| None).collect();
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..threads)
                .map(|_| {
                    scope.spawn(|| {
                        let mut oracle = Oracle::new(&self.exe);
                        let mut state = state();
                        let mut done = Vec::new();
                        loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            let Some(item) = items.get(i) else {
                                return done;
                            };
                            done.push((i, f(&mut oracle, &mut state, item)));
                        }
                    })
                })
                .collect();
            for handle in handles {
                match handle.join() {
                    Ok(done) => {
                        for (i, r) in done {
                            slots[i] = Some(r);
                        }
                    }
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
        });
        // Every slot is filled: the threads took every index once.
        slots.into_iter().flatten().collect()
    }
}

/// One oracle process, started on the first call and again after a crash.
pub struct Oracle {
    exe: PathBuf,
    process: Option<Process>,
    /// How many processes died under this handle.
    pub crashes: usize,
}

impl Oracle {
    pub fn new(exe: &Path) -> Oracle {
        Oracle {
            exe: exe.to_path_buf(),
            process: None,
            crashes: 0,
        }
    }

    /// `pg_oracle::parse`.
    pub fn parse(
        &mut self,
        sql: &str,
        mode: RawParseMode,
        gucs: Gucs,
    ) -> Result<ParseVerdict, Crash> {
        let mut request = Encoder::default();
        request.u8(OP_PARSE);
        request.u8(mode as u8);
        request.gucs(gucs);
        request.raw(sql.as_bytes());
        self.call(&request.0, |d| d.parse_verdict())
    }

    /// `pg_oracle::lex`.
    pub fn lex(&mut self, sql: &str, level: LexLevel, gucs: Gucs) -> Result<LexRun, Crash> {
        let mut request = Encoder::default();
        request.u8(OP_LEX);
        request.level(level);
        request.gucs(gucs);
        request.raw(sql.as_bytes());
        self.call(&request.0, |d| d.lex_run())
    }

    /// [`Oracle::lex`] for each call, in one request and one reply. If the
    /// process dies, each call is sent again on its own, so a crash is
    /// reported for the call that causes it (module docs, "Many calls in
    /// one request").
    pub fn lex_each(&mut self, calls: &[(&str, LexLevel, Gucs)]) -> Vec<Result<LexRun, Crash>> {
        let mut request = Encoder::default();
        request.lex_each(calls);
        let runs = self.call(&request.0, |d| d.lex_runs(calls.len()));
        match runs {
            Ok(runs) => runs.into_iter().map(Ok).collect(),
            Err(_) => calls
                .iter()
                .map(|&(sql, level, gucs)| self.lex(sql, level, gucs))
                .collect(),
        }
    }

    /// `pg_oracle::recognize`.
    pub fn recognize(&mut self, sql: &str, gucs: Gucs) -> Result<Result<(), Message>, Crash> {
        let mut request = Encoder::default();
        request.u8(OP_RECOGNIZE);
        request.gucs(gucs);
        request.raw(sql.as_bytes());
        self.call(&request.0, |d| d.recognized())
    }

    /// `pg_oracle::pin`.
    pub fn pin(&mut self) -> Result<String, Crash> {
        self.call(&[OP_PIN], |d| d.string())
    }

    /// `crate::fuzz::time`: both parsers' times on `sql`, in the worker.
    pub fn time(&mut self, sql: &str, mode: Mode, gucs: Gucs, runs: u8) -> Result<Timing, Crash> {
        let mut request = Encoder::default();
        request.u8(OP_TIME);
        request.u8(mode.oracle() as u8);
        request.gucs(gucs);
        request.u8(runs);
        request.raw(sql.as_bytes());
        self.call(&request.0, |d| d.timing())
    }

    fn call<T>(
        &mut self,
        request: &[u8],
        decode: impl FnOnce(&mut Decoder<'_>) -> Result<T, String>,
    ) -> Result<T, Crash> {
        let process = match &mut self.process {
            Some(process) => process,
            slot => slot.insert(Process::spawn(&self.exe).map_err(|reason| Crash {
                reason,
                stderr: String::new(),
            })?),
        };
        let failure = match process.exchange(request) {
            Ok(reply) => {
                let mut decoder = Decoder::new(&reply);
                match decode(&mut decoder).and_then(|v| decoder.end().map(|()| v)) {
                    Ok(v) => return Ok(v),
                    Err(e) => Failure::Protocol(format!("unreadable reply: {e}")),
                }
            }
            Err(e) if e.kind() == io::ErrorKind::InvalidData => Failure::Protocol(e.to_string()),
            Err(e) => Failure::Died(e),
        };
        self.crashes += 1;
        Err(match self.process.take() {
            Some(process) => process.reap(failure),
            None => Crash {
                reason: "is gone".to_owned(),
                stderr: String::new(),
            },
        })
    }
}

enum Failure {
    /// The pipe broke or closed: the process ended.
    Died(io::Error),
    /// The process is alive but said something that is not a reply.
    Protocol(String),
}

struct Process {
    child: Child,
    stdin: Option<BufWriter<ChildStdin>>,
    stdout: BufReader<ChildStdout>,
    stderr: Option<JoinHandle<Vec<u8>>>,
}

impl Process {
    fn spawn(exe: &Path) -> Result<Process, String> {
        let mut child = Command::new(exe)
            .arg(WORKER_COMMAND)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot start {} {WORKER_COMMAND}: {e}", exe.display()))?;
        let (Some(stdin), Some(stdout), Some(mut stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("the oracle process has no pipes".into());
        };
        // Drain stderr so the worker never blocks on it, keeping the end
        // for the crash report.
        let stderr = std::thread::spawn(move || {
            let mut tail = Vec::new();
            let mut buf = [0u8; 4096];
            while let Ok(n @ 1..) = stderr.read(&mut buf) {
                tail.extend_from_slice(&buf[..n]);
                if tail.len() > 2 * STDERR_TAIL {
                    tail.drain(..tail.len() - STDERR_TAIL);
                }
            }
            tail
        });
        Ok(Process {
            child,
            stdin: Some(BufWriter::new(stdin)),
            stdout: BufReader::new(stdout),
            stderr: Some(stderr),
        })
    }

    fn exchange(&mut self, request: &[u8]) -> io::Result<Vec<u8>> {
        let len = u32::try_from(request.len()).map_err(|_| io::Error::other("request too long"))?;
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| io::Error::other("stdin closed"))?;
        stdin.write_all(&len.to_le_bytes())?;
        stdin.write_all(request)?;
        stdin.flush()?;
        let mut head = [0u8; 8];
        self.stdout.read_exact(&mut head)?;
        if head[..4] != MAGIC {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("a reply starts with {:?}", String::from_utf8_lossy(&head)),
            ));
        }
        let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let mut reply = vec![0u8; len];
        self.stdout.read_exact(&mut reply)?;
        Ok(reply)
    }

    /// Ends the process and says why it failed.
    fn reap(mut self, failure: Failure) -> Crash {
        self.stdin = None;
        let what = match &failure {
            Failure::Protocol(e) => {
                let _ = self.child.kill();
                e.clone()
            }
            Failure::Died(e) => e.to_string(),
        };
        let status = self.wait(Duration::from_secs(10));
        let stderr = self
            .stderr
            .take()
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        let stderr = String::from_utf8_lossy(&stderr)
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .map(|l| l.trim().to_owned())
            .unwrap_or_default();
        let reason = match (failure, status) {
            (Failure::Died(_), Some(status)) => describe(status),
            _ => format!("failed: {what}"),
        };
        Crash { reason, stderr }
    }

    /// Waits for the process to exit, killing it after `limit`.
    fn wait(&mut self, limit: Duration) -> Option<ExitStatus> {
        let start = Instant::now();
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(5)),
                Ok(None) => {
                    let _ = self.child.kill();
                    return self.child.wait().ok();
                }
                Err(_) => return None,
            }
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // Closing stdin ends the worker's loop.
        self.stdin = None;
        let _ = self.wait(Duration::from_secs(10));
        if let Some(h) = self.stderr.take() {
            let _ = h.join();
        }
    }
}

fn describe(status: ExitStatus) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            let name = match signal {
                4 => " (SIGILL)",
                6 => " (SIGABRT)",
                7 => " (SIGBUS)",
                9 => " (SIGKILL)",
                11 => " (SIGSEGV)",
                _ => "",
            };
            return format!("was killed by signal {signal}{name}");
        }
    }
    match status.code() {
        Some(code) => format!("exited with status {code}"),
        None => format!("ended ({status})"),
    }
}

/// `pg-difftest oracle-worker`: answers requests on stdin until it closes.
pub fn worker(args: &[String]) -> super::CmdResult {
    if !args.is_empty() {
        return Err(format!("{WORKER_COMMAND} takes no arguments"));
    }
    let abort_on = std::env::var(ABORT_ON).ok();
    let abort_all = std::env::var_os(ABORT_ALL).is_some();
    let mut input = BufReader::new(io::stdin().lock());
    let mut output = BufWriter::new(io::stdout().lock());
    let mut request = Vec::new();
    loop {
        let mut len = [0u8; 4];
        match input.read_exact(&mut len) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(format!("{WORKER_COMMAND}: {e}")),
        }
        request.resize(u32::from_le_bytes(len) as usize, 0);
        input
            .read_exact(&mut request)
            .map_err(|e| format!("{WORKER_COMMAND}: {e}"))?;
        let reply = serve(&request, abort_on.as_deref(), abort_all)
            .map_err(|e| format!("{WORKER_COMMAND}: {e}"))?;
        let len = u32::try_from(reply.len()).map_err(|_| "reply too long")?;
        output
            .write_all(&MAGIC)
            .and_then(|()| output.write_all(&len.to_le_bytes()))
            .and_then(|()| output.write_all(&reply))
            .and_then(|()| output.flush())
            .map_err(|e| format!("{WORKER_COMMAND}: {e}"))?;
    }
}

/// Answers one request. `abort_on` is the value of [`ABORT_ON`], if set,
/// and `abort_all` whether [`ABORT_ALL`] is.
fn serve(request: &[u8], abort_on: Option<&str>, abort_all: bool) -> Result<Vec<u8>, String> {
    let check = |sql: &str| {
        if abort_on == Some(sql) {
            eprintln!("{WORKER_COMMAND}: aborting on this input, as {ABORT_ON} asks");
            std::process::abort();
        }
        if abort_all {
            eprintln!("{WORKER_COMMAND}: aborting on every input, as {ABORT_ALL} asks");
            std::process::abort();
        }
    };
    let mut r = Decoder::new(request);
    let mut out = Encoder::default();
    match r.u8()? {
        OP_PARSE => {
            let mode = r.mode()?.oracle();
            let gucs = r.gucs()?;
            let sql = r.rest_str()?;
            check(sql);
            out.parse_verdict(&pg_oracle::parse(sql, mode, gucs));
        }
        OP_LEX => {
            let level = r.level()?;
            let gucs = r.gucs()?;
            let sql = r.rest_str()?;
            check(sql);
            out.lex_run(&pg_oracle::lex(sql, level, gucs));
        }
        OP_LEX_EACH => {
            let n = r.len()?;
            out.len(n);
            for _ in 0..n {
                let level = r.level()?;
                let gucs = r.gucs()?;
                let sql = std::str::from_utf8(r.bytes()?)
                    .map_err(|e| format!("SQL is not UTF-8: {e}"))?;
                check(sql);
                out.lex_run(&pg_oracle::lex(sql, level, gucs));
            }
            r.end()?;
        }
        OP_RECOGNIZE => {
            let gucs = r.gucs()?;
            let sql = r.rest_str()?;
            check(sql);
            match pg_oracle::recognize(sql, gucs) {
                Ok(()) => out.u8(0),
                Err(error) => {
                    out.u8(1);
                    out.message(&error);
                }
            }
        }
        OP_PIN => {
            r.end()?;
            out.str(pg_oracle::pin());
        }
        OP_TIME => {
            let mode = r.mode()?;
            let gucs = r.gucs()?;
            let runs = r.u8()?;
            let sql = r.rest_str()?;
            check(sql);
            let config = crate::check::lex_config(gucs);
            out.timing(&crate::fuzz::time(sql, mode.parse_mode(), config, runs));
        }
        other => return Err(format!("unknown request {other}")),
    }
    Ok(out.0)
}

/// Writes the protocol's values.
#[derive(Default)]
pub struct Encoder(pub Vec<u8>);

impl Encoder {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }

    fn i32(&mut self, v: i32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }

    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }

    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }

    fn len(&mut self, n: usize) {
        // Nothing the oracle returns comes near 4 GiB (decision D25 caps
        // its input at 1 GiB).
        self.u32(u32::try_from(n).unwrap_or(u32::MAX));
    }

    fn raw(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.len(bytes.len());
        self.raw(bytes);
    }

    fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }

    fn opt_str(&mut self, s: Option<&str>) {
        match s {
            None => self.u8(0),
            Some(s) => {
                self.u8(1);
                self.str(s);
            }
        }
    }

    fn level(&mut self, level: LexLevel) {
        self.u8(match level {
            LexLevel::Core => 0,
            LexLevel::Filtered => 1,
        });
    }

    fn gucs(&mut self, gucs: Gucs) {
        self.u8(u8::from(gucs.standard_conforming_strings));
        self.u8(match gucs.backslash_quote {
            BackslashQuote::Off => 0,
            BackslashQuote::On => 1,
            BackslashQuote::SafeEncoding => 2,
        });
        self.u8(u8::from(gucs.escape_string_warning));
    }

    fn message(&mut self, m: &Message) {
        self.str(m.severity);
        self.str(&m.sqlstate);
        self.str(&m.message);
        self.opt_str(m.detail.as_deref());
        self.opt_str(m.hint.as_deref());
        self.i32(m.cursor);
        self.str(&m.filename);
        self.i32(m.lineno);
    }

    fn messages(&mut self, ms: &[Message]) {
        self.len(ms.len());
        for m in ms {
            self.message(m);
        }
    }

    pub fn parse_verdict(&mut self, verdict: &ParseVerdict) {
        match verdict {
            ParseVerdict::Accept {
                node_text,
                stmts,
                notices,
            } => {
                self.u8(0);
                match node_text {
                    Ok(text) => {
                        self.u8(0);
                        self.str(text);
                    }
                    Err(error) => {
                        self.u8(1);
                        self.message(error);
                    }
                }
                self.len(stmts.len());
                for &(location, len) in stmts {
                    self.i32(location);
                    self.i32(len);
                }
                self.messages(notices);
            }
            ParseVerdict::Reject { error, notices } => {
                self.u8(1);
                self.message(error);
                self.messages(notices);
            }
        }
    }

    /// An op 6 reply. A time of 2^64 ns or more, 584 years, is sent as the
    /// largest `u64`.
    pub fn timing(&mut self, t: &Timing) {
        self.u64(u64::try_from(t.ours.as_nanos()).unwrap_or(u64::MAX));
        self.u64(u64::try_from(t.theirs.as_nanos()).unwrap_or(u64::MAX));
        self.u8(u8::from(t.ours_accepted)
            | u8::from(t.theirs_accepted) << 1
            | u8::from(t.debug) << 2);
    }

    /// An op 5 request: `lex` for each call.
    pub fn lex_each(&mut self, calls: &[(&str, LexLevel, Gucs)]) {
        self.u8(OP_LEX_EACH);
        self.len(calls.len());
        for &(sql, level, gucs) in calls {
            self.level(level);
            self.gucs(gucs);
            self.bytes(sql.as_bytes());
        }
    }

    pub fn lex_run(&mut self, run: &LexRun) {
        self.len(run.tokens.len());
        for t in &run.tokens {
            self.0.extend_from_slice(&t.code.to_le_bytes());
            self.i32(t.start);
            self.i32(t.end);
            match &t.value {
                TokenValue::None => self.u8(0),
                TokenValue::Int(i) => {
                    self.u8(1);
                    self.i32(*i);
                }
                TokenValue::Str(bytes) => {
                    self.u8(2);
                    self.bytes(bytes);
                }
                TokenValue::Keyword(k) => {
                    self.u8(3);
                    self.str(k);
                }
            }
        }
        match &run.error {
            None => self.u8(0),
            Some(error) => {
                self.u8(1);
                self.message(error);
            }
        }
        self.messages(&run.notices);
    }
}

/// Reads the protocol's values.
pub struct Decoder<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Decoder<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Decoder { bytes, at: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.bytes.len());
        let end = end.ok_or_else(|| format!("message ends early (byte {})", self.at))?;
        let taken = &self.bytes[self.at..end];
        self.at = end;
        Ok(taken)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn i32(&mut self) -> Result<i32, String> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn len(&mut self) -> Result<usize, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    }

    fn u64(&mut self) -> Result<u64, String> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    /// A parse mode, as `RawParseMode`'s value in C.
    fn mode(&mut self) -> Result<Mode, String> {
        match self.u8()? {
            0 => Ok(Mode::Default),
            1 => Ok(Mode::TypeName),
            2 => Ok(Mode::PlpgsqlExpr),
            3 => Ok(Mode::PlpgsqlAssign1),
            4 => Ok(Mode::PlpgsqlAssign2),
            5 => Ok(Mode::PlpgsqlAssign3),
            other => Err(format!("unknown parse mode {other}")),
        }
    }

    /// An op 6 reply.
    pub fn timing(&mut self) -> Result<Timing, String> {
        let ours = Duration::from_nanos(self.u64()?);
        let theirs = Duration::from_nanos(self.u64()?);
        let flags = self.u8()?;
        if flags > 7 {
            return Err(format!("bad timing flags {flags}"));
        }
        Ok(Timing {
            ours,
            theirs,
            ours_accepted: flags & 1 != 0,
            theirs_accepted: flags & 2 != 0,
            debug: flags & 4 != 0,
        })
    }

    fn bytes(&mut self) -> Result<&'a [u8], String> {
        let n = self.len()?;
        self.take(n)
    }

    fn string(&mut self) -> Result<String, String> {
        let b = self.bytes()?;
        String::from_utf8(b.to_vec()).map_err(|e| format!("not UTF-8: {e}"))
    }

    fn opt_string(&mut self) -> Result<Option<String>, String> {
        match self.u8()? {
            0 => Ok(None),
            1 => self.string().map(Some),
            other => Err(format!("bad option tag {other}")),
        }
    }

    fn rest_str(&mut self) -> Result<&'a str, String> {
        let rest = &self.bytes[self.at..];
        self.at = self.bytes.len();
        std::str::from_utf8(rest).map_err(|e| format!("SQL is not UTF-8: {e}"))
    }

    fn end(&self) -> Result<(), String> {
        if self.at == self.bytes.len() {
            Ok(())
        } else {
            Err(format!("{} bytes too many", self.bytes.len() - self.at))
        }
    }

    fn level(&mut self) -> Result<LexLevel, String> {
        match self.u8()? {
            0 => Ok(LexLevel::Core),
            1 => Ok(LexLevel::Filtered),
            other => Err(format!("unknown lex level {other}")),
        }
    }

    fn gucs(&mut self) -> Result<Gucs, String> {
        let flag = |b: u8| match b {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(format!("bad flag {other}")),
        };
        Ok(Gucs {
            standard_conforming_strings: flag(self.u8()?)?,
            backslash_quote: match self.u8()? {
                0 => BackslashQuote::Off,
                1 => BackslashQuote::On,
                2 => BackslashQuote::SafeEncoding,
                other => return Err(format!("bad backslash_quote {other}")),
            },
            escape_string_warning: flag(self.u8()?)?,
        })
    }

    fn message(&mut self) -> Result<Message, String> {
        // `Message::severity` is a `&'static str`: elog.c's level names.
        let severity = match self.bytes()? {
            b"ERROR" => "ERROR",
            b"WARNING" => "WARNING",
            b"NOTICE" => "NOTICE",
            b"INFO" => "INFO",
            b"LOG" => "LOG",
            b"FATAL" => "FATAL",
            b"PANIC" => "PANIC",
            other => {
                return Err(format!(
                    "unknown severity {:?}",
                    String::from_utf8_lossy(other)
                ));
            }
        };
        Ok(Message {
            severity,
            sqlstate: self.string()?,
            message: self.string()?,
            detail: self.opt_string()?,
            hint: self.opt_string()?,
            cursor: self.i32()?,
            filename: self.string()?,
            lineno: self.i32()?,
        })
    }

    fn messages(&mut self) -> Result<Vec<Message>, String> {
        let n = self.len()?;
        let mut out = Vec::with_capacity(n.min(1024));
        for _ in 0..n {
            out.push(self.message()?);
        }
        Ok(out)
    }

    pub fn parse_verdict(&mut self) -> Result<ParseVerdict, String> {
        match self.u8()? {
            0 => {
                let node_text = match self.u8()? {
                    0 => Ok(self.string()?),
                    1 => Err(self.message()?),
                    other => return Err(format!("bad node text tag {other}")),
                };
                let n = self.len()?;
                let mut stmts = Vec::with_capacity(n.min(1024));
                for _ in 0..n {
                    stmts.push((self.i32()?, self.i32()?));
                }
                Ok(ParseVerdict::Accept {
                    node_text,
                    stmts,
                    notices: self.messages()?,
                })
            }
            1 => Ok(ParseVerdict::Reject {
                error: self.message()?,
                notices: self.messages()?,
            }),
            other => Err(format!("bad verdict tag {other}")),
        }
    }

    pub fn lex_run(&mut self) -> Result<LexRun, String> {
        let n = self.len()?;
        let mut tokens = Vec::with_capacity(n.min(1 << 16));
        for _ in 0..n {
            let code = self.u16()?;
            let start = self.i32()?;
            let end = self.i32()?;
            let value = match self.u8()? {
                0 => TokenValue::None,
                1 => TokenValue::Int(self.i32()?),
                2 => TokenValue::Str(self.bytes()?.to_vec()),
                3 => TokenValue::Keyword(self.string()?),
                other => return Err(format!("bad token value tag {other}")),
            };
            tokens.push(Token {
                code,
                start,
                end,
                value,
            });
        }
        let error = match self.u8()? {
            0 => None,
            1 => Some(self.message()?),
            other => return Err(format!("bad error tag {other}")),
        };
        Ok(LexRun {
            tokens,
            error,
            notices: self.messages()?,
        })
    }

    /// The reply to an op 5 request of `calls` calls.
    pub fn lex_runs(&mut self, calls: usize) -> Result<Vec<LexRun>, String> {
        let n = self.len()?;
        if n != calls {
            return Err(format!("{n} runs for {calls} calls"));
        }
        (0..n).map(|_| self.lex_run()).collect()
    }

    fn recognized(&mut self) -> Result<Result<(), Message>, String> {
        match self.u8()? {
            0 => Ok(Ok(())),
            1 => Ok(Err(self.message()?)),
            other => Err(format!("bad recognize tag {other}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unanswered_inputs_are_counted_by_why_and_fail() {
        let mut none = Unanswered::default();
        assert_eq!(none.line(), "not comparable: 0");
        assert_eq!(none.verdict("statements"), Ok(()));
        let killed = Crash {
            reason: "was killed by signal 6 (SIGABRT)".into(),
            stderr: "oracle-worker: aborting".into(),
        };
        none.crash(&killed);
        none.add("the server did not answer in 10 s");
        none.crash(&killed);
        assert_eq!(none.count(), 3);
        let mut merged = Unanswered::default();
        merged.add("the server did not answer in 10 s");
        merged.merge(none.clone());
        assert_eq!(merged.count(), 4);
        assert!(
            merged
                .line()
                .starts_with("not comparable: 4 (2 because the server did not answer in 10 s; 2 "),
            "{}",
            merged.line()
        );
        assert_eq!(
            none.line(),
            "not comparable: 3 (2 because the oracle process was killed by signal 6 \
             (SIGABRT); 1 because the server did not answer in 10 s)"
        );
        let verdict = none.verdict("statements").unwrap_err();
        assert!(
            verdict.starts_with("the oracle had no answer for 3 statements"),
            "{verdict}"
        );
    }

    #[test]
    fn a_run_without_inputs_fails() {
        assert_eq!(any_input(1, "inputs"), Ok(()));
        assert_eq!(
            any_input(0, "inputs"),
            Err(
                "no inputs to compare in the input sets, and a run that compares nothing does \
                 not pass"
                    .into()
            )
        );
    }

    fn message(severity: &'static str, cursor: i32) -> Message {
        Message {
            severity,
            sqlstate: "42601".into(),
            message: "syntax error at or near \"é\"".into(),
            detail: Some("détail".into()),
            hint: None,
            cursor,
            filename: "scan.l".into(),
            lineno: 1236,
        }
    }

    #[test]
    fn replies_round_trip() {
        let verdicts = [
            ParseVerdict::Accept {
                node_text: Ok("({RAWSTMT :stmt ...})".into()),
                stmts: vec![(0, 8), (9, 0)],
                notices: vec![message("WARNING", 3), message("NOTICE", 0)],
            },
            ParseVerdict::Accept {
                node_text: Err(message("ERROR", 0)),
                stmts: vec![],
                notices: vec![],
            },
            ParseVerdict::Reject {
                error: message("ERROR", 12),
                notices: vec![message("INFO", 1)],
            },
        ];
        for verdict in verdicts {
            let mut e = Encoder::default();
            e.parse_verdict(&verdict);
            let mut d = Decoder::new(&e.0);
            assert_eq!(d.parse_verdict().as_ref(), Ok(&verdict));
            assert_eq!(d.end(), Ok(()));
        }
        let run = LexRun {
            tokens: vec![
                Token {
                    code: 1,
                    start: 0,
                    end: 6,
                    value: TokenValue::Keyword("select".into()),
                },
                Token {
                    code: 2,
                    start: 7,
                    end: 9,
                    value: TokenValue::Str(vec![0xff, b'a']),
                },
                Token {
                    code: 3,
                    start: 10,
                    end: 11,
                    value: TokenValue::Int(-5),
                },
                Token {
                    code: 0,
                    start: 11,
                    end: 11,
                    value: TokenValue::None,
                },
            ],
            error: Some(message("ERROR", 4)),
            notices: vec![message("WARNING", 2)],
        };
        let mut e = Encoder::default();
        e.lex_run(&run);
        assert_eq!(Decoder::new(&e.0).lex_run(), Ok(run));
    }

    #[test]
    fn requests_carry_their_settings() {
        let gucs = Gucs {
            standard_conforming_strings: false,
            backslash_quote: BackslashQuote::On,
            escape_string_warning: false,
        };
        let mut e = Encoder::default();
        e.u8(OP_LEX);
        e.u8(1);
        e.gucs(gucs);
        e.raw("SELECT 'é'".as_bytes());
        let mut d = Decoder::new(&e.0);
        assert_eq!(d.u8(), Ok(OP_LEX));
        assert_eq!(d.u8(), Ok(1));
        assert_eq!(d.gucs(), Ok(gucs));
        assert_eq!(d.rest_str(), Ok("SELECT 'é'"));
        assert_eq!(d.end(), Ok(()));
    }

    #[test]
    fn many_lex_calls_go_in_one_request() {
        let off = Gucs {
            standard_conforming_strings: false,
            ..Gucs::default()
        };
        let calls = [
            ("SELECT 1", LexLevel::Core, Gucs::default()),
            ("SELECT 'é'", LexLevel::Filtered, off),
            ("", LexLevel::Core, off),
        ];
        let mut e = Encoder::default();
        e.lex_each(&calls);
        let mut d = Decoder::new(&e.0);
        assert_eq!(d.u8(), Ok(OP_LEX_EACH));
        assert_eq!(d.len(), Ok(calls.len()));
        for (sql, level, gucs) in calls {
            assert_eq!(d.level(), Ok(level));
            assert_eq!(d.gucs(), Ok(gucs));
            assert_eq!(d.bytes(), Ok(sql.as_bytes()));
        }
        assert_eq!(d.end(), Ok(()));

        let run = |error| LexRun {
            tokens: vec![Token {
                code: 0,
                start: 0,
                end: 0,
                value: TokenValue::None,
            }],
            error,
            notices: vec![],
        };
        let runs = vec![run(None), run(Some(message("ERROR", 1))), run(None)];
        let mut e = Encoder::default();
        e.len(runs.len());
        for r in &runs {
            e.lex_run(r);
        }
        assert_eq!(Decoder::new(&e.0).lex_runs(3), Ok(runs));
        // A reply for another number of calls is not one.
        assert!(Decoder::new(&e.0).lex_runs(2).is_err());
    }

    #[test]
    fn a_timing_goes_whole_and_strange_flags_are_refused() {
        let timing = Timing {
            ours: Duration::from_nanos(1_234_567),
            theirs: Duration::from_nanos(89),
            ours_accepted: true,
            theirs_accepted: false,
            debug: true,
        };
        let mut e = Encoder::default();
        e.timing(&timing);
        assert_eq!(e.0.len(), 17);
        assert_eq!(Decoder::new(&e.0).timing(), Ok(timing));
        for cut in 0..e.0.len() {
            assert!(Decoder::new(&e.0[..cut]).timing().is_err(), "{cut}");
        }
        e.0[16] = 8;
        assert!(Decoder::new(&e.0).timing().is_err());
    }

    /// Op 6 carries the mode, the settings and the runs, and the worker
    /// times both parsers on the text: here they agree that a type name
    /// is one only in its mode.
    #[cfg(feature = "oracle")]
    #[test]
    fn the_worker_times_both_parsers() {
        for (mode, accepted) in [(Mode::TypeName, true), (Mode::Default, false)] {
            let mut request = Encoder::default();
            request.u8(OP_TIME);
            request.u8(mode.oracle() as u8);
            request.gucs(Gucs::default());
            request.u8(3);
            request.raw(b"int[]");
            let reply = serve(&request.0, None, false).expect("a reply");
            let timing = Decoder::new(&reply).timing().expect("a timing");
            assert_eq!(timing.ours_accepted, accepted, "{mode:?}");
            assert_eq!(timing.theirs_accepted, accepted, "{mode:?}");
            assert_eq!(timing.debug, cfg!(debug_assertions));
            assert!(timing.ours > Duration::ZERO && timing.theirs > Duration::ZERO);
        }
        let mut odd = Encoder::default();
        odd.u8(OP_TIME);
        odd.u8(6);
        assert!(serve(&odd.0, None, false).is_err());
    }

    /// The worker answers op 5 as it answers op 2, call by call.
    #[cfg(feature = "oracle")]
    #[test]
    fn the_worker_lexes_each_call() {
        let calls = [
            ("SELECT 'a' || x", LexLevel::Core, Gucs::default()),
            ("not between", LexLevel::Filtered, Gucs::default()),
            ("'unterminated", LexLevel::Filtered, Gucs::default()),
        ];
        let mut request = Encoder::default();
        request.lex_each(&calls);
        let reply = serve(&request.0, None, false).expect("a reply");
        let runs = Decoder::new(&reply).lex_runs(calls.len());
        let expected: Vec<LexRun> = calls
            .iter()
            .map(|&(sql, level, gucs)| pg_oracle::lex(sql, level, gucs))
            .collect();
        assert_eq!(runs, Ok(expected));
    }

    #[test]
    fn short_or_strange_replies_are_errors() {
        let mut e = Encoder::default();
        e.parse_verdict(&ParseVerdict::Reject {
            error: message("ERROR", 1),
            notices: vec![],
        });
        for cut in 0..e.0.len() {
            assert!(Decoder::new(&e.0[..cut]).parse_verdict().is_err(), "{cut}");
        }
        let mut odd = Encoder::default();
        odd.u8(1);
        odd.str("DEBUG9");
        assert!(Decoder::new(&odd.0).parse_verdict().is_err());
    }

    /// Each thread's state starts new and sees that thread's items, and
    /// the results keep the items' order. No oracle starts: an `Oracle`
    /// starts its process on its first call.
    #[test]
    fn each_thread_keeps_its_own_state() {
        let pool = Pool::new(3).expect("a pool");
        let items: Vec<usize> = (0..1000).collect();
        let seen = pool.map_with(
            &items,
            || 0usize,
            |_, count, &item| {
                *count += 1;
                (item, *count)
            },
        );
        assert_eq!(seen.len(), items.len());
        assert!(seen.iter().zip(&items).all(|(&(item, _), &i)| item == i));
        // One item is the first of its thread for each thread that took one.
        let firsts = seen.iter().filter(|&&(_, count)| count == 1).count();
        assert!((1..=3).contains(&firsts), "{firsts}");
        assert_eq!(pool.map(&items, |_, &i| i * 2)[999], 1998);
    }
}
