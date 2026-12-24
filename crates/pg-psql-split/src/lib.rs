//! # pg-psql-split
//!
//! Turns a psql script (PostgreSQL's `src/test/regress/sql/*.sql`, contrib
//! tests, ...) into the exact sequence of strings psql would send to the
//! server. The regression suite is the primary test corpus, so this decides
//! what "a statement" is for every corpus run.
//!
//! Why exactness matters: pgtk's lenient splitter produced 43,474
//! statements; its psql-faithful splitter produced 44,428 submissions and
//! revealed a real grammar bug the old split had hidden (`MERGE ... INSERT`
//! inside `BEGIN ATOMIC`). Splitting differently from psql tests a
//! different language (docs/design.md, "Corpora, generators and coverage
//! counters").
//!
//! Milestone **M1**. A port of psql 18's own code, at the pin in
//! `/pins.tsv`, citing the vendored files:
//!
//! * `scan` is `src/fe_utils/psqlscan.l`: the lexer tracks quotes, dollar
//!   quotes, comments and parentheses so a `;` only ends a statement at top
//!   level, and not inside `BEGIN ... END` of `CREATE [OR REPLACE]
//!   FUNCTION|PROCEDURE`, which it tracks by keyword (counting `CASE ...
//!   END` inside it). It interpolates `:var`, `:'var'`, `:"var"` and
//!   `:{?var}`, and counts `COPY ... FROM STDIN` commands;
//! * `slash` is `src/bin/psql/psqlscanslash.l`: backslash command names and
//!   arguments;
//! * `mainloop` is `MainLoop` (`src/bin/psql/mainloop.c`), `HandleSlashCmds`
//!   and every command's argument handling (`src/bin/psql/command.c`), and
//!   what `SendQuery` (`src/bin/psql/common.c`) sends and how much of the
//!   script COPY data takes (`handleCopyIn`, `src/bin/psql/copy.c`);
//! * `copy` builds the `COPY` that `\copy` sends (`copy.c`, `strtokx` from
//!   `stringutils.c`);
//! * `vars` holds psql's variables (`variables.c`, `startup.c`).
//!
//! In short: `\;` puts a literal `;` into the buffer without sending; `\g`,
//! `\gx`, `\gset`, `\gdesc`, ... send the buffer (or, if it is empty, the
//! previous query); other backslash commands are meta-commands, some of
//! which take the rest of the line; `\if`/`\elif`/`\else`/`\endif` skip
//! inactive branches (their text accumulates and is then discarded);
//! `COPY ... FROM STDIN` is followed by data lines up to `\.`.
//!
//! ## What a script cannot tell
//!
//! psql runs the script against a server, and some of what it sends
//! depends on the answers. The splitter assumes every statement succeeds,
//! and models the server only where splitting depends on it:
//!
//! * `standard_conforming_strings` decides whether `\'` ends a string, so
//!   `SET`/`RESET` of it (and of `escape_string_warning`, `backslash_quote`
//!   and `client_encoding`, which the server's parser reads) are applied
//!   after each statement that executes ([`Settings`]), as the server's
//!   version allows ([`SplitOptions::server_version_num`]: PostgreSQL 19
//!   refuses to turn the first off and has no second). Not modelled: the
//!   rollback of a `SET` by `ROLLBACK`, `SET LOCAL`, and settings from
//!   `ALTER ROLE`/`ALTER DATABASE`;
//! * values only a real run knows (`\gset` results, `ROW_COUNT`,
//!   `LAST_ERROR_MESSAGE`, `LASTOID`, `\prompt`, backticks) are not
//!   invented: a reference to one stays as written (or keeps the value set
//!   before a `\gset` that may have replaced it) and the submission gets a
//!   [`Note`]. A `\gset` sets no variable here, so `\if :var` on its result
//!   takes the branch psql takes for the text as written, usually the false
//!   one, and says so with [`Unmodeled::Condition`]: a real run may quit
//!   there instead (`\if :skip_test \quit \endif`);
//! * COPY data is read in text mode, up to a `\.` line, for every
//!   `COPY ... FROM STDIN` psql counts, whether or not the server accepts
//!   it (psql reads it either way; common.c L2321-L2330). A binary
//!   `COPY FROM STDIN` the server accepts would take the rest of the script.
//!   psql quits at a `COPY` that it did not count: so does the splitter for
//!   one that follows the `COPY` of a `\copy`, but it does not see one that
//!   `\bind_named` runs, or that psql's scanner takes for a part of the
//!   statement before it, as after `CREATE FUNCTION begin() ...;`;
//! * in a pipeline, libpq refuses the `BEGIN` and `SAVEPOINT` that psql
//!   sends itself (`AUTOCOMMIT off`, `ON_ERROR_ROLLBACK`), and psql then
//!   sends nothing more, not even the end of the pipeline. A `COPY` there
//!   makes psql exit, which is modelled for one in the script's text and
//!   not for one that `\parse` prepared;
//! * `\i`, `\ir`, `\e`, `\ef`, `\ev`, `\prompt`, `\password`, `\watch`
//!   repetitions and the statements `\gexec` generates are reported as
//!   [`Submission::Unmodeled`].
//!
//! Statements psql makes up itself (`BEGIN` under `AUTOCOMMIT off`,
//! `SAVEPOINT`s under `ON_ERROR_ROLLBACK`, the queries of `\d` and friends,
//! `\lo_*`, `\encoding`'s `SET client_encoding`) are not submissions: the
//! script did not write them.
//!
//! ## Checked against psql
//!
//! On 2026-12-20, PostgreSQL 18.7's own regression suite (all 237 scripts
//! of `src/test/regress/sql`, `pg_regress --encoding=UTF8 --no-locale`,
//! built without ICU, libxml or NUMA) ran against a server with
//! `log_statement = all` and `log_min_duration_statement = 0`, and the
//! statements it logged were aligned with this crate's output for the same
//! scripts, variables and environment. Of 51,936 submissions:
//!
//! | | Submissions |
//! |---|---|
//! | logged with the same text | 50,421 |
//! | logged with a `\gset` value where the splitter kept `:var` ([`Note::UnknownValue`]) | 152 |
//! | not sent: the real run quit at `\if :skip_test` (collate.icu.utf8, collate.linux.utf8, collate.windows.win1252, xml, numa; [`Unmodeled::Condition`]) | 1,347 |
//! | sent, but skipped by the server after an error earlier in the same pipeline, up to the next sync (psql_pipeline) | 16 |
//!
//! The server also logged 7,287 statements psql makes up itself (the
//! queries of `\d` and friends, `\lo_*` calls, `BEGIN`/`SAVEPOINT` under
//! `AUTOCOMMIT off` and `ON_ERROR_ROLLBACK`, `\gexec` output) and one from
//! the branch numa.sql takes when NUMA is missing. Nothing else differed.
//! `tests/spec_split.rs` holds smaller scripts checked the same way.
//!
//! To repeat the check (after moving the pin, say): give pg_regress a
//! `--temp-config` with those two settings and `log_destination =
//! csvlog`, take each test's rows by `application_name`
//! (`pg_regress/<test>`, pg_regress_main.c L83-L84), and align its
//! `statement:` and `duration: ... parse` lines, plus the `query` of
//! errors raised before a statement was logged, with [`split_bytes`] on
//! the same script, under the variables and environment pg_regress
//! gives psql (pg_regress_main.c L74-L81, pg_regress.c L734-L737).
//!
//! ## Status
//!
//! | Part | Milestone | State |
//! |---|---|---|
//! | [`Submission`], [`SplitOptions`], [`split`], [`split_bytes`] | M1 | done |
//! | `tests/spec_split.rs` | M1 | done; confirmed with psql 18.7 against a server's statement log |
//! | `tests/no_panic.rs` | M1 | done |

mod copy;
mod mainloop;
mod scan;
mod slash;
mod vars;

pub use vars::PsqlVersion;

/// What psql does with one piece of the script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Submission {
    /// SQL sent to the server: what the parser must handle.
    Sql {
        /// The text as the server's parser sees it: the bytes psql sent,
        /// converted from the client encoding to UTF-8.
        text: String,
        /// The script line its first byte came from (for text recalled from
        /// the previous query, or built by `\copy`, the command's line).
        line: u32,
        /// How psql sent it.
        protocol: Protocol,
        /// The meta-command that sent it (`g`, `gset`, `copy`, ...), or
        /// `None` for a semicolon or the end of the script.
        sent_by: Option<String>,
        /// The server settings its parse depends on, when it was sent.
        settings: Settings,
        /// Where the text may differ from what a real run sends.
        notes: Vec<Note>,
    },
    /// A backslash meta-command psql ran (not sent; recorded for context).
    Meta { command: String, line: u32 },
    /// Data lines of `COPY ... FROM STDIN` (not SQL), from `line` on.
    CopyData { line: u32, lines: u32 },
    /// A statement in an inactive `\if` branch (never sent): the line of
    /// its terminating semicolon.
    Skipped { line: u32 },
    /// Something psql would do that the splitter does not model.
    Unmodeled {
        command: String,
        line: u32,
        what: Unmodeled,
    },
}

/// How psql sent a [`Submission::Sql`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// `PQsendQuery`: the simple query protocol.
    Simple,
    /// `PQsendQueryParams`: the extended protocol (`\bind`, or any query
    /// inside a pipeline). The server rejects more than one statement.
    Extended,
    /// `PQsendPrepare` (`\parse`): parsed, not executed.
    Parse,
    /// `PQprepare` from `\gdesc`: parsed and described, not executed.
    Describe,
}

/// `backslash_quote` (parser.h's `BackslashQuoteType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackslashQuote {
    Off,
    On,
    SafeEncoding,
}

/// The server settings that change how a statement is parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub standard_conforming_strings: bool,
    pub escape_string_warning: bool,
    pub backslash_quote: BackslashQuote,
    /// The client encoding's canonical name, such as `UTF8`.
    pub client_encoding: String,
}

impl Default for Settings {
    /// PostgreSQL's defaults (18's and 19's), with a UTF-8 client.
    fn default() -> Self {
        Settings {
            standard_conforming_strings: true,
            escape_string_warning: true,
            backslash_quote: BackslashQuote::SafeEncoding,
            client_encoding: "UTF8".to_string(),
        }
    }
}

/// Where the text of a [`Submission::Sql`] may differ from a real run's,
/// or keeps a variable reference as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// `:name`, `:'name'`, `:"name"` or `:{?name}` named a variable that is
    /// not set and that no `\gset` can have set, so psql kept the reference
    /// as written, as a real run does too (array slices such as `a[1:n]`
    /// do this).
    UnsetVariable(String),
    /// The text needed a variable whose value only a real run knows (a
    /// `\gset` result, `ROW_COUNT`, `LASTOID`, a backtick, ...). The
    /// reference is kept as written, or, where a `\gset` may have replaced
    /// a value set earlier, that earlier value is used.
    UnknownValue(String),
    /// The bytes are not valid in the client encoding (or have no UTF-8
    /// equivalent), so the server rejects the message before parsing it;
    /// the text holds U+FFFD in their place.
    InvalidEncoding,
    /// The client encoding is one whose conversion is not implemented here
    /// and the text is not ASCII: the text is a lossy UTF-8 reading.
    UnconvertedEncoding(String),
    /// The client encoding is not "safe" (SJIS, BIG5, ...): psql lexes it
    /// with multibyte trailing bytes masked, which is not modelled.
    UnsafeEncoding(String),
}

/// What [`Submission::Unmodeled`] stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unmodeled {
    /// `\i`, `\ir`: the included file is not read.
    Include,
    /// `\e`, `\ef`, `\ev`: an editor would change the query buffer.
    Editor,
    /// A backtick shell command in an argument was not run; its output
    /// would replace it.
    Backtick,
    /// `\prompt`, `\password`: input from the terminal.
    Prompt,
    /// `\watch` sends the query repeatedly; it appears once.
    Watch,
    /// `\gexec` sends each value of the result as a statement.
    Gexec,
    /// The script starts with `PGDMP`: psql refuses a custom-format dump
    /// and sends nothing.
    CustomDump,
    /// psql stops here: a meta-command failed with `ON_ERROR_STOP` on, or
    /// psql read the result of a `COPY` in a pipeline or of one that it did
    /// not count, at which it exits.
    Stopped,
    /// An `\if` or `\elif` condition used a value only a real run knows
    /// (a `\gset` result, `ROW_COUNT`, a backtick, ...). The splitter took
    /// the branch psql takes for the text as written, usually the false
    /// one; a real run may take the other, and may `\quit` inside it.
    Condition,
}

/// The state psql starts in.
#[derive(Clone, Debug, Default)]
pub struct SplitOptions {
    /// psql variables, set in order before the script runs, as psql's own
    /// startup and `-v name=value` set them ([`psql_startup_variables`]).
    pub variables: Vec<(String, String)>,
    /// The environment `\getenv` reads.
    pub environment: Vec<(String, String)>,
    /// The server's settings when the session starts, and again after
    /// each `\connect`.
    pub settings: Settings,
    /// The server's `server_version_num`, which decides which settings it
    /// has. From 190000 (PostgreSQL 19) it refuses
    /// `standard_conforming_strings = off` (variable.c,
    /// `check_standard_conforming_strings`) and has no
    /// `escape_string_warning`, so a `SET` that turns either off fails and
    /// leaves [`Settings`] as they were. The default, 0, is a server that
    /// has both, as PostgreSQL 18 does.
    pub server_version_num: u32,
}

/// The variables psql sets before it reads its first line: those of
/// startup.c L190-L211 and the defaults its hooks leave, then the ones
/// `SyncVariables` sets after connecting (command.c L4583-L4625), from
/// `connection` (`DBNAME`, `USER`, `HOST`, `PORT`, `ENCODING`,
/// `SERVER_VERSION_NAME`, `SERVER_VERSION_NUM`, ...).
pub fn psql_startup_variables(
    version: &PsqlVersion,
    connection: &[(&str, &str)],
) -> Vec<(String, String)> {
    let mut space = vars::VarSpace::default();
    vars::startup_variables(&mut space, version);
    let mut out: Vec<(String, String)> = space
        .known()
        .map(|(k, v)| {
            (
                String::from_utf8_lossy(k).into_owned(),
                String::from_utf8_lossy(v).into_owned(),
            )
        })
        .collect();
    out.extend(
        connection
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string())),
    );
    out
}

/// Split `script` as psql would.
pub fn split(script: &str, opts: &SplitOptions) -> Vec<Submission> {
    split_bytes(script.as_bytes(), opts)
}

/// Split a script that need not be UTF-8 (psql reads bytes; one
/// regression script is in WIN1252).
pub fn split_bytes(script: &[u8], opts: &SplitOptions) -> Vec<Submission> {
    mainloop::Psql::new(script, opts).run()
}
