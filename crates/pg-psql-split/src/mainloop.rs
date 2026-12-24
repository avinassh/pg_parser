//! psql's main loop and meta-commands: `MainLoop` (mainloop.c L32-L665),
//! `HandleSlashCmds` and the `exec_command_*` functions (command.c
//! L230-L3869), and what `SendQuery` (common.c L1125-L1350) and
//! `ExecQueryAndProcessResults` (common.c L1580-L2336) send and read.
//!
//! The loop reads the script a line at a time, lexes each line into the
//! query buffer, and acts at each semicolon and backslash. COPY data is
//! read from the script right after the line whose statement asked for
//! it, before the rest of that line is lexed, because psql reads it from
//! the same stream.
//!
//! Every meta-command reads exactly the arguments psql's reads, of the
//! same kinds, in active and inactive `\if` branches alike, because that
//! decides where the next SQL starts. What a command then does is
//! modelled only where it changes what is sent: the query buffer, the
//! send mode, the pipeline, variables, `\if`, `\copy`, `\connect` and
//! `\encoding`. Commands whose success depends on the server or the file
//! system (`\d`, `\pset`, `\lo_*`, `\o`, ...) are taken to succeed.

use std::collections::{BTreeMap, VecDeque};

use crate::copy::parse_slash_copy;
use crate::scan::{LexStateSave, Quote, ScanResult, Scanner, Variables};
use crate::slash::{
    OptionType, SlashContext, SlashOption, scan_slash_command, scan_slash_command_end,
    scan_slash_option,
};
use crate::vars::{
    Value, VarSpace, escape_internal, parse_c_double, parse_c_int, parse_variable_bool,
};
use crate::{BackslashQuote, Note, Protocol, Settings, SplitOptions, Submission, Unmodeled};

/// `ifState` (conditional.h L29-L44).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IfState {
    True,
    False,
    Ignored,
    ElseTrue,
    ElseFalse,
}

/// `IfStackElem` (conditional.h L57-L64).
#[derive(Clone, Debug)]
struct IfFrame {
    state: IfState,
    query_len: usize,
    lex: LexStateSave,
}

/// `backslashResult` (command.h L15-L24).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Unknown,
    Send,
    SkipLine,
    Terminate,
    Error,
}

/// `PSQL_SEND_MODE` (settings.h L71-L84): what the next send does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SendMode {
    Query,
    ExtendedClose,
    ExtendedParse,
    ExtendedQueryParams,
    ExtendedQueryPrepared,
    PipelineSync,
    StartPipeline,
    EndPipeline,
    Flush,
    FlushRequest,
    GetResults,
}

/// Where the data of a `COPY ... FROM STDIN` comes from: `pset.copyStream`
/// (`do_copy`, copy.c L267-L408).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CopyStream {
    /// The script itself: a plain `COPY`, or `\copy ... from stdin` (and
    /// `pstdin`, which is the script when psql reads it from standard
    /// input, as under pg_regress).
    Script,
    /// A file or program named by `\copy`.
    Elsewhere,
}

/// Where a `\g`, `\o`, `\w` or `\copy` sends output instead of psql's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Output {
    File,
    Pipe,
}

/// What libpq has queued in a pipeline, until psql reads its result.
#[derive(Clone, Debug)]
enum Piped {
    /// A command, whether its result is a `COPY`'s, which ends psql, and
    /// whether it is a status, which sets `LASTOID`.
    Command { copy: bool, status: bool },
    /// A Sync, and the server's settings when it reaches it. The server
    /// reports those that changed just before the Sync's result
    /// (`ReportChangedGUCOptions` and `ReadyForQuery`, postgres.c).
    Sync(Settings),
}

/// The variables psql sets from the last result that it reads for a query
/// (`SetResultVariables`, common.c L477-L506).
const RESULT_VARIABLES: &[&str] = &[
    "ERROR",
    "SQLSTATE",
    "ROW_COUNT",
    "LAST_ERROR_MESSAGE",
    "LAST_ERROR_SQLSTATE",
];

/// The `get_variable` callback with psql's conditional check
/// (`psql_get_variable`, common.c L189-L274).
struct Cx<'b> {
    vars: &'b VarSpace,
    gsets: &'b [Gset],
    active: bool,
    utf8: bool,
    /// Where notes about SQL text go; `None` for meta-command arguments.
    notes: Option<&'b mut Vec<(usize, Note)>>,
    at: usize,
    /// A value only a real run knows was needed.
    unknown: bool,
    /// A backtick would have run.
    backtick: bool,
}

impl Cx<'_> {
    fn note(&mut self, note: Note) {
        let at = self.at;
        if let Some(notes) = self.notes.as_mut() {
            notes.push((at, note));
        }
    }

    /// Whether a `\gset` that ran after `name` last changed may have set
    /// it.
    fn maybe_gset(&self, name: &[u8]) -> bool {
        let changed = self.vars.changed_at(name);
        self.gsets
            .iter()
            .any(|g| g.at >= changed && g.may_set(name))
    }
}

impl Variables for Cx<'_> {
    fn get_variable(&mut self, name: &[u8], quote: Quote) -> Option<Vec<u8>> {
        // In an inactive \if branch, suppress all variable substitutions
        if !self.active {
            return None;
        }
        let text = String::from_utf8_lossy(name).into_owned();
        let maybe_gset = self.maybe_gset(name);
        match self.vars.get(name) {
            None if maybe_gset => {
                self.unknown = true;
                self.note(Note::UnknownValue(text));
                None
            }
            None => {
                self.note(Note::UnsetVariable(text));
                None
            }
            Some(Value::Unknown) => {
                self.unknown = true;
                self.note(Note::UnknownValue(text));
                None
            }
            Some(Value::Known(v)) => {
                if maybe_gset {
                    self.unknown = true;
                    self.note(Note::UnknownValue(text));
                }
                match quote {
                    Quote::Plain | Quote::ShellArg => Some(v.clone()),
                    Quote::SqlLiteral => escape_internal(v, false, self.utf8),
                    Quote::SqlIdent => escape_internal(v, true, self.utf8),
                }
            }
        }
    }

    fn is_set(&mut self, name: &[u8]) -> bool {
        if !self.active {
            return false;
        }
        if self.maybe_gset(name) {
            self.unknown = true;
            self.note(Note::UnknownValue(
                String::from_utf8_lossy(name).into_owned(),
            ));
        }
        self.vars.get(name).is_some()
    }
}

impl SlashContext for Cx<'_> {
    fn active(&self) -> bool {
        self.active
    }

    fn backtick(&mut self, _command: &[u8]) {
        self.backtick = true;
        self.unknown = true;
    }
}

/// `clean_encoding_name` (encnames.c L526-L544) and the alias table it is
/// looked up in (`pg_encname_tbl`, encnames.c L39-L299): the canonical
/// name of an encoding a client can select.
pub(crate) fn canonical_encoding(name: &[u8]) -> Option<&'static str> {
    let clean: Vec<u8> = name
        .iter()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    #[rustfmt::skip]
    const ALIASES: &[(&str, &str)] = &[
        ("abc", "WIN1258"), ("alt", "WIN866"), ("big5", "BIG5"), ("euccn", "EUC_CN"),
        ("eucjis2004", "EUC_JIS_2004"), ("eucjp", "EUC_JP"), ("euckr", "EUC_KR"), ("euctw", "EUC_TW"),
        ("gb18030", "GB18030"), ("gbk", "GBK"), ("iso88591", "LATIN1"), ("iso885910", "LATIN6"),
        ("iso885913", "LATIN7"), ("iso885914", "LATIN8"), ("iso885915", "LATIN9"),
        ("iso885916", "LATIN10"), ("iso88592", "LATIN2"), ("iso88593", "LATIN3"), ("iso88594", "LATIN4"),
        ("iso88595", "ISO_8859_5"), ("iso88596", "ISO_8859_6"), ("iso88597", "ISO_8859_7"),
        ("iso88598", "ISO_8859_8"), ("iso88599", "LATIN5"), ("johab", "JOHAB"), ("koi8", "KOI8R"),
        ("koi8r", "KOI8R"), ("koi8u", "KOI8U"), ("latin1", "LATIN1"), ("latin10", "LATIN10"),
        ("latin2", "LATIN2"), ("latin3", "LATIN3"), ("latin4", "LATIN4"), ("latin5", "LATIN5"),
        ("latin6", "LATIN6"), ("latin7", "LATIN7"), ("latin8", "LATIN8"), ("latin9", "LATIN9"),
        ("mskanji", "SJIS"), ("muleinternal", "MULE_INTERNAL"), ("shiftjis", "SJIS"),
        ("shiftjis2004", "SHIFT_JIS_2004"), ("sjis", "SJIS"), ("sqlascii", "SQL_ASCII"),
        ("tcvn", "WIN1258"), ("tcvn5712", "WIN1258"), ("uhc", "UHC"), ("unicode", "UTF8"),
        ("utf8", "UTF8"), ("vscii", "WIN1258"), ("win", "WIN1251"), ("win1250", "WIN1250"),
        ("win1251", "WIN1251"), ("win1252", "WIN1252"), ("win1253", "WIN1253"), ("win1254", "WIN1254"),
        ("win1255", "WIN1255"), ("win1256", "WIN1256"), ("win1257", "WIN1257"), ("win1258", "WIN1258"),
        ("win866", "WIN866"), ("win874", "WIN874"), ("win932", "SJIS"), ("win936", "GBK"),
        ("win949", "UHC"), ("win950", "BIG5"), ("windows1250", "WIN1250"), ("windows1251", "WIN1251"),
        ("windows1252", "WIN1252"), ("windows1253", "WIN1253"), ("windows1254", "WIN1254"),
        ("windows1255", "WIN1255"), ("windows1256", "WIN1256"), ("windows1257", "WIN1257"),
        ("windows1258", "WIN1258"), ("windows866", "WIN866"), ("windows874", "WIN874"),
        ("windows932", "SJIS"), ("windows936", "GBK"), ("windows949", "UHC"), ("windows950", "BIG5"),
    ];
    ALIASES
        .iter()
        .find(|(k, _)| k.as_bytes() == clean.as_slice())
        .map(|(_, v)| *v)
}

/// Client-only encodings, which psqlscan.l lexes with multibyte trailing
/// bytes masked (`pg_valid_server_encoding_id` is false for them).
fn is_unsafe_encoding(name: &str) -> bool {
    matches!(
        name,
        "SJIS" | "SHIFT_JIS_2004" | "BIG5" | "GBK" | "UHC" | "GB18030" | "JOHAB"
    )
}

/// WIN1252's bytes 0x80-0x9F as code points, 0 where it has none
/// (win1252_to_utf8.map L79-L86); 0xA0-0xFF are Latin-1's.
#[rustfmt::skip]
const WIN1252: [u16; 32] = [
    0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021,
    0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0, 0x017D, 0,
    0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014,
    0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
];

/// What the server's parser sees: the bytes converted from the client
/// encoding to UTF-8 (`pg_client_to_server`).
fn to_server_text(bytes: &[u8], encoding: &str, notes: &mut Vec<Note>) -> String {
    if is_unsafe_encoding(encoding) {
        notes.push(Note::UnsafeEncoding(encoding.to_string()));
    }
    match encoding {
        "UTF8" | "SQL_ASCII" => match std::str::from_utf8(bytes) {
            Ok(s) => s.to_string(),
            Err(_) => {
                notes.push(Note::InvalidEncoding);
                String::from_utf8_lossy(bytes).into_owned()
            }
        },
        "LATIN1" => bytes.iter().map(|&b| char::from(b)).collect(),
        "WIN1252" => {
            let mut s = String::with_capacity(bytes.len());
            let mut invalid = false;
            for &b in bytes {
                let c = match b {
                    0x80..=0x9f => char::from_u32(u32::from(WIN1252[usize::from(b - 0x80)]))
                        .filter(|&c| c != '\0'),
                    _ => Some(char::from(b)),
                };
                s.push(c.unwrap_or_else(|| {
                    invalid = true;
                    '\u{fffd}'
                }));
            }
            if invalid {
                notes.push(Note::InvalidEncoding);
            }
            s
        }
        _ if bytes.is_ascii() => String::from_utf8_lossy(bytes).into_owned(),
        _ => {
            notes.push(Note::UnconvertedEncoding(encoding.to_string()));
            String::from_utf8_lossy(bytes).into_owned()
        }
    }
}

/// The words of one statement, for recognizing `SET`, `RESET` and
/// `DISCARD`: unquoted words lowercased, string and identifier contents
/// without their quotes (flagged), and single punctuation characters.
fn words(stmt: &[u8]) -> Vec<(Vec<u8>, bool)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < stmt.len() {
        let c = stmt[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if stmt[i..].starts_with(b"--") {
            while i < stmt.len() && stmt[i] != b'\n' {
                i += 1;
            }
        } else if stmt[i..].starts_with(b"/*") {
            let mut depth = 0usize;
            while i < stmt.len() {
                if stmt[i..].starts_with(b"/*") {
                    depth += 1;
                    i += 2;
                } else if stmt[i..].starts_with(b"*/") {
                    depth = depth.saturating_sub(1);
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
        } else if c == b'\'' || c == b'"' {
            let mut w = Vec::new();
            i += 1;
            while i < stmt.len() {
                if stmt[i] == c && stmt.get(i + 1) == Some(&c) {
                    w.push(c);
                    i += 2;
                } else if stmt[i] == c {
                    i += 1;
                    break;
                } else {
                    w.push(stmt[i]);
                    i += 1;
                }
            }
            out.push((w, true));
        } else if c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80 {
            let start = i;
            while i < stmt.len()
                && (stmt[i].is_ascii_alphanumeric()
                    || matches!(stmt[i], b'_' | b'$' | b'.' | b'-')
                    || stmt[i] >= 0x80)
            {
                i += 1;
            }
            out.push((stmt[start..i].to_ascii_lowercase(), false));
        } else {
            out.push((vec![c], false));
            i += 1;
        }
    }
    out
}

/// The server settings the parser reads, as statements change them on a
/// server of version `server_version_num`.
fn apply_setting_change(
    settings: &mut Settings,
    stmt: &[u8],
    initial: &Settings,
    server_version_num: u32,
) {
    let w = words(stmt);
    let word = |i: usize| {
        w.get(i)
            .filter(|(_, quoted)| !quoted)
            .map(|(s, _)| s.as_slice())
    };
    match word(0) {
        Some(b"set") => {
            let mut i = 1;
            match word(1) {
                // ends with the transaction, which is not modelled
                Some(b"local") => return,
                Some(b"session")
                    if !matches!(word(2), Some(b"authorization" | b"characteristics")) =>
                {
                    i = 2
                }
                _ => {}
            }
            let Some(name) = word(i) else {
                return;
            };
            if name == b"names" {
                set_setting(
                    settings,
                    b"client_encoding",
                    w.get(i + 1),
                    initial,
                    server_version_num,
                );
            } else if matches!(word(i + 1), Some(b"to" | b"=")) {
                set_setting(settings, name, w.get(i + 2), initial, server_version_num);
            }
        }
        Some(b"reset") => match word(1) {
            Some(b"all") => *settings = initial.clone(),
            Some(name) => reset_setting(settings, name, initial),
            None => {}
        },
        Some(b"discard") if word(1) == Some(b"all") => *settings = initial.clone(),
        _ => {}
    }
}

fn reset_setting(settings: &mut Settings, name: &[u8], initial: &Settings) {
    match name {
        b"standard_conforming_strings" => {
            settings.standard_conforming_strings = initial.standard_conforming_strings
        }
        b"escape_string_warning" => settings.escape_string_warning = initial.escape_string_warning,
        b"backslash_quote" => settings.backslash_quote = initial.backslash_quote,
        b"client_encoding" => settings.client_encoding = initial.client_encoding.clone(),
        _ => {}
    }
}

fn set_setting(
    settings: &mut Settings,
    name: &[u8],
    value: Option<&(Vec<u8>, bool)>,
    initial: &Settings,
    server_version_num: u32,
) {
    let Some((value, quoted)) = value else {
        return;
    };
    if !quoted && value == b"default" {
        reset_setting(settings, name, initial);
        return;
    }
    // PostgreSQL 19 refuses `standard_conforming_strings = off` with 0A000
    // "non-standard string literals are not supported" (variable.c,
    // check_standard_conforming_strings at REL_19_0) and has no
    // `escape_string_warning`: such a SET fails and changes nothing.
    let pg19 = server_version_num >= 190_000;
    match name {
        b"standard_conforming_strings" => {
            if let Some(b) = parse_variable_bool(value).filter(|&b| b || !pg19) {
                settings.standard_conforming_strings = b;
            }
        }
        b"escape_string_warning" if !pg19 => {
            if let Some(b) = parse_variable_bool(value) {
                settings.escape_string_warning = b;
            }
        }
        b"backslash_quote" => {
            let v = if value.eq_ignore_ascii_case(b"safe_encoding") {
                Some(BackslashQuote::SafeEncoding)
            } else {
                parse_variable_bool(value).map(|b| {
                    if b {
                        BackslashQuote::On
                    } else {
                        BackslashQuote::Off
                    }
                })
            };
            if let Some(v) = v {
                settings.backslash_quote = v;
            }
        }
        b"client_encoding" => {
            if let Some(e) = canonical_encoding(value) {
                settings.client_encoding = e.to_string();
            }
        }
        _ => {}
    }
}

/// `recognized_connection_string` (common.c L2845-L2849): a URI or
/// something with an `=`.
fn recognized_connection_string(s: &[u8]) -> bool {
    s.starts_with(b"postgresql://") || s.starts_with(b"postgres://") || s.contains(&b'=')
}

/// A `\gset`, which sets a variable for each column of the one row its
/// query returns, named by the prefix and the column. Which columns the
/// query has is the server's to say; the splitter takes them to be words
/// of the query (`AS name`, `SELECT name`, `SELECT f(...)`), unless it
/// selects `*`.
#[derive(Clone, Debug)]
struct Gset {
    /// The variable change count when it ran.
    at: u64,
    prefix: Vec<u8>,
    /// The query's words; `None` if it selects `*`.
    words: Option<Vec<Vec<u8>>>,
}

impl Gset {
    fn new(at: u64, prefix: Vec<u8>, query: &[u8]) -> Gset {
        let w = words(query);
        let star = w
            .iter()
            .enumerate()
            .any(|(i, (t, quoted))| !quoted && t == b"*" && (i == 0 || w[i - 1].0 != b"("));
        let words = (!star).then(|| w.into_iter().map(|(t, _)| t).collect());
        Gset { at, prefix, words }
    }

    fn may_set(&self, name: &[u8]) -> bool {
        let Some(column) = name.strip_prefix(self.prefix.as_slice()) else {
            return false;
        };
        match &self.words {
            None => true,
            Some(words) => words.iter().any(|w| w.eq_ignore_ascii_case(column)),
        }
    }
}

/// psql reading one script.
pub(crate) struct Psql<'a> {
    script: &'a [u8],
    /// Where the next `fgets` reads.
    pos: usize,
    /// `pset.lineno`: lines read so far, COPY data included.
    lineno: u32,
    opts: &'a SplitOptions,
    sc: Scanner,
    cond: Vec<IfFrame>,
    query_buf: Vec<u8>,
    /// The line of the first byte in `query_buf`.
    query_line: u32,
    /// Notes about `query_buf`, with the buffer length when each was made.
    notes: Vec<(usize, Note)>,
    previous_buf: Vec<u8>,
    previous_notes: Vec<(usize, Note)>,
    vars: VarSpace,
    /// Each `\gset` so far.
    gsets: Vec<Gset>,
    env: BTreeMap<Vec<u8>, Vec<u8>>,
    settings: Settings,
    /// The settings as the server has reported them to libpq
    /// (`PQparameterStatus`, `PQclientEncoding`), which psql goes by:
    /// inside a pipeline, behind the server's.
    known: Settings,
    /// `pset.encoding`.
    encoding: String,
    pipeline: bool,
    piped: VecDeque<Piped>,
    /// `pset.piped_commands`: the last of `piped`, with no Sync or flush
    /// request after them yet, so that their results cannot be read.
    piped_commands: usize,
    /// `pset.requested_results`, 0 for all.
    requested_results: usize,
    /// psql has called `exit`.
    exited: bool,
    send_mode: SendMode,
    gdesc: bool,
    gexec: bool,
    gset_prefix: Option<Vec<u8>>,
    /// `restrict_key` while in `\restrict` mode.
    restricted: Option<Vec<u8>>,
    /// The line of the meta-command being run.
    cmd_line: u32,
    /// An argument of the meta-command being run needed a value only a real
    /// run knows (or a backtick).
    arg_unknown: bool,
    arg_backtick: bool,
    /// The file or pipe that the meta-command being run names.
    arg_output: Option<Output>,
    /// `pset.queryFoutPipe`: the last `\o` opened a pipe.
    out_pipe: bool,
    /// The meta-command being run filled the empty buffer from the
    /// previous query.
    recalled: bool,
    out: Vec<Submission>,
}

impl<'a> Psql<'a> {
    pub fn new(script: &'a [u8], opts: &'a SplitOptions) -> Psql<'a> {
        let mut vars = VarSpace::default();
        for (name, value) in &opts.variables {
            vars.set(
                name.as_bytes(),
                Some(Value::Known(value.as_bytes().to_vec())),
            );
        }
        Psql {
            script,
            pos: 0,
            lineno: 0,
            opts,
            sc: Scanner::new(),
            cond: Vec::new(),
            query_buf: Vec::new(),
            query_line: 0,
            notes: Vec::new(),
            previous_buf: Vec::new(),
            previous_notes: Vec::new(),
            vars,
            gsets: Vec::new(),
            env: opts
                .environment
                .iter()
                .map(|(k, v)| (k.as_bytes().to_vec(), v.as_bytes().to_vec()))
                .collect(),
            settings: opts.settings.clone(),
            known: opts.settings.clone(),
            encoding: opts.settings.client_encoding.clone(),
            pipeline: false,
            piped: VecDeque::new(),
            piped_commands: 0,
            requested_results: 0,
            exited: false,
            send_mode: SendMode::Query,
            gdesc: false,
            gexec: false,
            gset_prefix: None,
            restricted: None,
            cmd_line: 0,
            arg_unknown: false,
            arg_backtick: false,
            arg_output: None,
            out_pipe: false,
            recalled: false,
            out: Vec::new(),
        }
    }

    fn client_is_utf8(&self) -> bool {
        self.known.client_encoding == "UTF8"
    }

    /// `conditional_active` (conditional.c L142-L148).
    fn active(&self) -> bool {
        is_active(&self.cond)
    }

    /// `gets_fromFile` (input.c L185-L242): the next line without its
    /// `\n`. psql reads it with `fgets` in 1023-byte pieces and appends each
    /// as a C string, so a NUL drops the rest of its piece.
    fn gets_from_file(&mut self) -> Option<Vec<u8>> {
        let mut buf = Vec::new();
        let mut read_any = false;
        while self.pos < self.script.len() {
            read_any = true;
            let rest = &self.script[self.pos..];
            let max = rest.len().min(1023);
            let n = rest[..max]
                .iter()
                .position(|&c| c == b'\n')
                .map_or(max, |i| i + 1);
            let piece = &rest[..n];
            let upto = piece.iter().position(|&c| c == 0).unwrap_or(n);
            buf.extend_from_slice(&piece[..upto]);
            self.pos += n;
            if piece.last() == Some(&b'\n') {
                // a NUL may have dropped the newline from the buffer
                if buf.last() == Some(&b'\n') {
                    buf.pop();
                }
                return Some(buf);
            }
        }
        read_any.then_some(buf)
    }

    /// `MainLoop` (mainloop.c L32-L665) for a script that is not
    /// interactive.
    pub fn run(mut self) -> Vec<Submission> {
        let mut terminated = false;
        let mut failed = false;
        while let Some(mut line) = self.gets_from_file() {
            self.lineno += 1;
            // ignore UTF-8 Unicode byte-order mark
            if self.lineno == 1 && self.client_is_utf8() && line.starts_with(b"\xef\xbb\xbf") {
                line.drain(..3);
            }
            if self.lineno == 1 && line.starts_with(b"PGDMP") {
                self.unmodeled(b"", Unmodeled::CustomDump);
                return self.out;
            }
            // no further processing of empty lines, unless within a literal
            if line.is_empty() && !self.sc.in_quote() {
                continue;
            }
            // insert newlines into query buffer between source lines
            let mut added_nl_pos = if self.query_buf.is_empty() {
                None
            } else {
                self.query_buf.push(b'\n');
                Some(self.query_buf.len())
            };
            // Setting this will not have effect until next line.
            let die_on_error = self.vars.bool_value("ON_ERROR_STOP") == Some(true);
            self.sc.setup(&line, self.known.standard_conforming_strings);
            let mut success = true;
            while success || !die_on_error {
                let r = self.scan();
                let singleline = self.vars.bool_value("SINGLELINE") == Some(true);
                if r == ScanResult::Semicolon || (r == ScanResult::Eol && singleline) {
                    if self.active() {
                        let count = self.sc.count_copy_from_stdin();
                        let line = self.query_line;
                        success = self.send_buffer(line, Some(count), None);
                        added_nl_pos = None;
                    } else {
                        // query_buf doesn't change state
                        self.out.push(Submission::Skipped { line: self.lineno });
                        success = true;
                    }
                } else if r == ScanResult::Backslash {
                    // strip the newline added for a line holding only a command
                    if added_nl_pos == Some(self.query_buf.len()) {
                        self.query_buf.pop();
                    }
                    added_nl_pos = None;
                    let (status, cmd) = self.handle_slash_cmds();
                    success = status != Status::Error;
                    match status {
                        Status::Send => {
                            let line = if self.recalled {
                                self.cmd_line
                            } else {
                                self.query_line
                            };
                            let sent_by = String::from_utf8_lossy(&cmd).into_owned();
                            success = self.send_buffer(line, None, Some(sent_by));
                        }
                        Status::Terminate => {
                            terminated = true;
                            break;
                        }
                        _ => {}
                    }
                }
                if self.exited {
                    self.unmodeled(b"", Unmodeled::Stopped);
                    return self.out;
                }
                // fall out of loop if lexer reached EOL
                if r == ScanResult::Incomplete || r == ScanResult::Eol {
                    break;
                }
            }
            self.sc.finish();
            if terminated {
                break;
            }
            if !success && die_on_error {
                self.unmodeled(b"", Unmodeled::Stopped);
                failed = true;
                break;
            }
        }
        // a non-semicolon-terminated query at the end of the file
        if !terminated && !failed && !self.query_buf.is_empty() && self.active() {
            let count = self.sc.count_copy_from_stdin();
            let line = self.query_line;
            self.send_buffer(line, Some(count), None);
        }
        self.out
    }

    /// `psql_scan` into the query buffer, with `psql_get_variable`.
    fn scan(&mut self) -> ScanResult {
        let was_empty = self.query_buf.is_empty();
        let mut cx = Cx {
            vars: &self.vars,
            gsets: &self.gsets,
            active: is_active(&self.cond),
            utf8: self.known.client_encoding == "UTF8",
            notes: Some(&mut self.notes),
            at: self.query_buf.len(),
            unknown: false,
            backtick: false,
        };
        let r = self.sc.scan(&mut self.query_buf, &mut cx);
        if was_empty && !self.query_buf.is_empty() {
            self.query_line = self.lineno;
        }
        r
    }

    /// Send the query buffer, then make it the previous query and reset the
    /// buffer and the lexer, as `MainLoop` does after `SendQuery`.
    fn send_buffer(&mut self, line: u32, count: Option<i32>, sent_by: Option<String>) -> bool {
        let query = std::mem::take(&mut self.query_buf);
        let notes = std::mem::take(&mut self.notes);
        let notes_only: Vec<Note> = notes.iter().map(|(_, n)| n.clone()).collect();
        let ok = self.send_query(&query, line, notes_only, count, sent_by, CopyStream::Script);
        self.previous_buf = query;
        self.previous_notes = notes;
        self.sc.reset();
        ok
    }

    fn unmodeled(&mut self, command: &[u8], what: Unmodeled) {
        self.out.push(Submission::Unmodeled {
            command: String::from_utf8_lossy(command).into_owned(),
            line: self.lineno,
            what,
        });
    }

    /// `psql_scan_slash_option` with `psql_get_variable`.
    fn opt(&mut self, otype: OptionType, semicolon: bool) -> Option<SlashOption> {
        let mut cx = Cx {
            vars: &self.vars,
            gsets: &self.gsets,
            active: is_active(&self.cond),
            utf8: self.known.client_encoding == "UTF8",
            notes: None,
            at: 0,
            unknown: false,
            backtick: false,
        };
        let r = scan_slash_option(&mut self.sc, otype, semicolon, &mut cx);
        self.arg_unknown |= cx.unknown;
        if cx.backtick {
            self.arg_backtick = true;
            self.shell_ran();
        }
        if otype == OptionType::FilePipe {
            self.arg_output = r.as_ref().map(|o| match o.value.first() {
                Some(b'|') => Output::Pipe,
                _ => Output::File,
            });
        }
        r
    }

    /// `SetShellResultVariables` (common.c L508-L526): a shell command ran,
    /// and only a real run knows with what result.
    fn shell_ran(&mut self) {
        for name in ["SHELL_ERROR", "SHELL_EXIT_CODE"] {
            self.vars.set(name.as_bytes(), Some(Value::Unknown));
        }
    }

    fn opt_value(&mut self, otype: OptionType, semicolon: bool) -> Option<Vec<u8>> {
        self.opt(otype, semicolon).map(|o| o.value)
    }

    /// `ignore_slash_options` (command.c L3751-L3759).
    fn ignore_slash_options(&mut self) {
        while self.opt(OptionType::Normal, false).is_some() {}
    }

    /// `ignore_slash_filepipe` (command.c L3768-L3775).
    fn ignore_slash_filepipe(&mut self) {
        self.opt(OptionType::FilePipe, false);
    }

    /// `ignore_slash_whole_line` (command.c L3788-L3795).
    fn ignore_slash_whole_line(&mut self) {
        self.opt(OptionType::WholeLine, false);
    }

    /// `HandleSlashCmds` (command.c L230-L306).
    fn handle_slash_cmds(&mut self) -> (Status, Vec<u8>) {
        let cmd = scan_slash_command(&mut self.sc);
        self.cmd_line = self.lineno;
        self.arg_unknown = false;
        self.arg_backtick = false;
        self.arg_output = None;
        self.recalled = false;
        let active = self.active();
        let status = if self.restricted.is_some() && cmd != b"unrestrict" {
            // backslash commands are restricted; only \unrestrict is allowed
            Status::Error
        } else {
            self.exec_command(&cmd)
        };
        // \g's file or pipe waits for its query
        let output = match status {
            Status::Send => None,
            _ => self.arg_output.take(),
        };
        if active && status == Status::SkipLine {
            let pipe = output == Some(Output::Pipe);
            let ran = match cmd.as_slice() {
                b"!" => true,
                b"w" | b"write" => pipe,
                // setQFout closes the pipe that the last \o opened
                b"o" | b"out" => std::mem::replace(&mut self.out_pipe, pipe),
                _ => false,
            };
            if ran {
                self.shell_ran();
            }
        }
        if active || is_branching_command(&cmd) {
            self.out.push(Submission::Meta {
                command: String::from_utf8_lossy(&cmd).into_owned(),
                line: self.cmd_line,
            });
        }
        // invalid command
        let status = if status == Status::Unknown {
            Status::Error
        } else {
            status
        };
        if status != Status::Error {
            // Eat any remaining arguments after a valid command, without
            // expanding variables or running backticks.
            self.cond.push(IfFrame {
                state: IfState::Ignored,
                query_len: 0,
                lex: LexStateSave::default(),
            });
            self.ignore_slash_options();
            self.cond.pop();
        } else {
            // silently throw away rest of line after an erroneous command
            while self.opt(OptionType::WholeLine, false).is_some() {}
        }
        // if there is a trailing \\, swallow it
        scan_slash_command_end(&mut self.sc);
        if self.arg_backtick {
            self.unmodeled(&cmd, Unmodeled::Backtick);
        }
        (status, cmd)
    }

    /// `exec_command` (command.c L316-L494).
    fn exec_command(&mut self, cmd: &[u8]) -> Status {
        use OptionType::{FilePipe, Normal, SqlId, WholeLine};
        let active = self.active();
        let status = match cmd {
            b"a" | b"conninfo" | b"copyright" | b"errverbose" | b"H" | b"html" | b"p"
            | b"print" => Status::SkipLine,
            b"bind" => {
                if active {
                    self.clean_extended_state();
                    while self.opt(Normal, false).is_some() {}
                    self.send_mode = SendMode::ExtendedQueryParams;
                } else {
                    self.ignore_slash_options();
                }
                Status::SkipLine
            }
            b"bind_named" => {
                if active {
                    self.clean_extended_state();
                    if self.opt(Normal, false).is_none() {
                        // missing required argument
                        Status::Error
                    } else {
                        self.send_mode = SendMode::ExtendedQueryPrepared;
                        while self.opt(Normal, false).is_some() {}
                        Status::SkipLine
                    }
                } else {
                    self.ignore_slash_options();
                    Status::SkipLine
                }
            }
            b"c" | b"connect" => self.exec_command_connect(active),
            b"close_prepared" | b"parse" => {
                if active {
                    let name = self.opt(Normal, false);
                    self.clean_extended_state();
                    if name.is_none() {
                        Status::Error
                    } else {
                        self.send_mode = if cmd == b"parse" {
                            SendMode::ExtendedParse
                        } else {
                            SendMode::ExtendedClose
                        };
                        Status::Send
                    }
                } else {
                    self.ignore_slash_options();
                    Status::SkipLine
                }
            }
            _ if cmd.eq_ignore_ascii_case(b"copy") => {
                if active {
                    let args = self.opt_value(WholeLine, false);
                    self.do_copy(args.as_deref())
                } else {
                    self.ignore_slash_whole_line();
                    Status::SkipLine
                }
            }
            b"crosstabview" => {
                if active {
                    for _ in 0..4 {
                        self.opt(Normal, true);
                    }
                    Status::Send
                } else {
                    self.ignore_slash_options();
                    Status::SkipLine
                }
            }
            _ if cmd.first() == Some(&b'd') => self.exec_command_d(cmd, active),
            b"e" | b"edit" => {
                if active {
                    if self.opt(Normal, true).is_some() {
                        self.opt(Normal, true);
                    }
                    self.unmodeled(cmd, Unmodeled::Editor);
                } else {
                    self.ignore_slash_options();
                }
                Status::SkipLine
            }
            b"ef" | b"ev" => {
                if active {
                    self.opt(WholeLine, true);
                    self.unmodeled(cmd, Unmodeled::Editor);
                } else {
                    self.ignore_slash_whole_line();
                }
                Status::SkipLine
            }
            b"echo" | b"qecho" | b"warn" => {
                self.ignore_slash_options();
                Status::SkipLine
            }
            b"if" => self.exec_command_if(),
            b"elif" => self.exec_command_elif(),
            b"else" => self.exec_command_else(),
            b"endif" => self.exec_command_endif(),
            b"encoding" => {
                if active {
                    if let Some(name) = self.opt_value(Normal, false) {
                        // PQsetClientEncoding sends SET client_encoding
                        // with PQexec, which libpq refuses in a pipeline
                        // (PQexecStart, fe-exec.c)
                        if let Some(e) = canonical_encoding(&name).filter(|_| !self.pipeline) {
                            self.settings.client_encoding = e.to_string();
                            self.known.client_encoding = e.to_string();
                            self.encoding = e.to_string();
                            self.vars
                                .set(b"ENCODING", Some(Value::Known(e.as_bytes().to_vec())));
                        }
                    }
                } else {
                    self.ignore_slash_options();
                }
                Status::SkipLine
            }
            b"f" | b"T" | b"timing" | b"?" => {
                if active {
                    self.opt(Normal, false);
                } else {
                    self.ignore_slash_options();
                }
                Status::SkipLine
            }
            b"C" | b"cd" | b"s" | b"t" | b"x" | b"z" | b"zS" | b"zx" | b"zSx" | b"zxS" => {
                if active {
                    self.opt(Normal, true);
                } else {
                    self.ignore_slash_options();
                }
                Status::SkipLine
            }
            b"l" | b"list" | b"lx" | b"listx" | b"l+" | b"list+" | b"lx+" | b"listx+" | b"l+x"
            | b"list+x" => {
                if active {
                    self.opt(Normal, true);
                } else {
                    self.ignore_slash_options();
                }
                Status::SkipLine
            }
            b"flush" | b"flushrequest" | b"startpipeline" | b"syncpipeline" | b"endpipeline" => {
                if active {
                    self.send_mode = match cmd {
                        b"flush" => SendMode::Flush,
                        b"flushrequest" => SendMode::FlushRequest,
                        b"startpipeline" => SendMode::StartPipeline,
                        b"syncpipeline" => SendMode::PipelineSync,
                        _ => SendMode::EndPipeline,
                    };
                    Status::Send
                } else {
                    self.ignore_slash_options();
                    Status::SkipLine
                }
            }
            b"g" | b"gx" => self.exec_command_g(active),
            b"gdesc" => {
                if active {
                    self.gdesc = true;
                    Status::Send
                } else {
                    Status::SkipLine
                }
            }
            b"getenv" => {
                if active {
                    let myvar = self.opt_value(Normal, false);
                    let envvar = self.opt_value(Normal, false);
                    match (myvar, envvar) {
                        (Some(myvar), Some(envvar)) => {
                            // an unset environment variable leaves it alone
                            let value = self.env.get(&envvar).cloned();
                            if value.is_some_and(|v| !self.vars.set(&myvar, Some(Value::Known(v))))
                            {
                                Status::Error
                            } else {
                                Status::SkipLine
                            }
                        }
                        // missing required argument
                        _ => Status::Error,
                    }
                } else {
                    self.ignore_slash_options();
                    Status::SkipLine
                }
            }
            b"getresults" => {
                if active {
                    let n = self.opt_value(Normal, false).map_or(0, |o| atoi(&o));
                    if n < 0 {
                        Status::Error
                    } else {
                        self.requested_results = n as usize;
                        self.send_mode = SendMode::GetResults;
                        Status::Send
                    }
                } else {
                    self.ignore_slash_options();
                    Status::SkipLine
                }
            }
            b"gexec" => {
                if !active {
                    Status::SkipLine
                } else if self.pipeline {
                    self.clean_extended_state();
                    Status::Error
                } else {
                    self.gexec = true;
                    Status::Send
                }
            }
            b"gset" => {
                if active {
                    let prefix = self.opt_value(Normal, false);
                    if self.pipeline {
                        self.clean_extended_state();
                        Status::Error
                    } else {
                        self.gset_prefix = Some(prefix.unwrap_or_default());
                        Status::Send
                    }
                } else {
                    self.ignore_slash_options();
                    Status::SkipLine
                }
            }
            b"h" | b"help" | b"sf" | b"sf+" | b"sv" | b"sv+" => {
                if active {
                    self.opt(WholeLine, true);
                } else {
                    self.ignore_slash_whole_line();
                }
                Status::SkipLine
            }
            b"!" => {
                if active {
                    self.opt(WholeLine, false);
                } else {
                    self.ignore_slash_whole_line();
                }
                Status::SkipLine
            }
            b"i" | b"include" | b"ir" | b"include_relative" => {
                if active {
                    if self.opt(Normal, true).is_none() {
                        Status::Error
                    } else {
                        self.unmodeled(cmd, Unmodeled::Include);
                        Status::SkipLine
                    }
                } else {
                    self.ignore_slash_options();
                    Status::SkipLine
                }
            }
            _ if cmd.starts_with(b"lo_") => self.exec_command_lo(cmd, active),
            b"o" | b"out" | b"w" | b"write" => {
                if active {
                    self.opt(FilePipe, true);
                } else {
                    self.ignore_slash_filepipe();
                }
                Status::SkipLine
            }
            b"password" => {
                if active {
                    self.opt(SqlId, true);
                    self.unmodeled(cmd, Unmodeled::Prompt);
                } else {
                    self.ignore_slash_options();
                }
                Status::SkipLine
            }
            b"prompt" => {
                if active {
                    let arg1 = self.opt_value(Normal, false);
                    let arg2 = self.opt_value(Normal, false);
                    match arg2.or(arg1) {
                        None => Status::Error,
                        Some(var) => {
                            self.unmodeled(cmd, Unmodeled::Prompt);
                            if self.vars.set(&var, Some(Value::Unknown)) {
                                Status::SkipLine
                            } else {
                                Status::Error
                            }
                        }
                    }
                } else {
                    self.ignore_slash_options();
                    Status::SkipLine
                }
            }
            b"pset" => {
                if active {
                    self.opt(Normal, false);
                    self.opt(Normal, false);
                } else {
                    self.ignore_slash_options();
                }
                Status::SkipLine
            }
            b"q" | b"quit" => {
                if active {
                    Status::Terminate
                } else {
                    Status::SkipLine
                }
            }
            b"r" | b"reset" => {
                if active {
                    self.query_buf.clear();
                    self.notes.clear();
                    self.sc.reset();
                }
                Status::SkipLine
            }
            b"restrict" => {
                if active {
                    match self.opt_value(Normal, true) {
                        Some(key) if !key.is_empty() => {
                            self.restricted = Some(key);
                            Status::SkipLine
                        }
                        _ => Status::Error,
                    }
                } else {
                    self.ignore_slash_options();
                    Status::SkipLine
                }
            }
            b"unrestrict" => {
                if active {
                    match (self.opt_value(WholeLine, true), &self.restricted) {
                        (Some(key), Some(want)) if !key.is_empty() && key == *want => {
                            self.restricted = None;
                            Status::SkipLine
                        }
                        _ => Status::Error,
                    }
                } else {
                    self.ignore_slash_whole_line();
                    Status::SkipLine
                }
            }
            b"sendpipeline" => {
                if active {
                    if self.pipeline
                        && matches!(
                            self.send_mode,
                            SendMode::ExtendedQueryPrepared | SendMode::ExtendedQueryParams
                        )
                    {
                        Status::Send
                    } else {
                        self.clean_extended_state();
                        Status::Error
                    }
                } else {
                    self.ignore_slash_options();
                    Status::SkipLine
                }
            }
            b"set" => self.exec_command_set(active),
            b"setenv" => {
                if active {
                    let envvar = self.opt_value(Normal, false);
                    let envval = self.opt_value(Normal, false);
                    match envvar {
                        None => Status::Error,
                        Some(var) if var.contains(&b'=') => Status::Error,
                        Some(var) => {
                            match envval {
                                None => self.env.remove(&var),
                                Some(val) => self.env.insert(var, val),
                            };
                            Status::SkipLine
                        }
                    }
                } else {
                    self.ignore_slash_options();
                    Status::SkipLine
                }
            }
            b"unset" => {
                if active {
                    match self.opt_value(Normal, false) {
                        Some(name) if self.vars.set(&name, None) => Status::SkipLine,
                        _ => Status::Error,
                    }
                } else {
                    self.ignore_slash_options();
                    Status::SkipLine
                }
            }
            b"watch" => self.exec_command_watch(active),
            _ => Status::Unknown,
        };
        // All the commands that return PSQL_CMD_SEND want to execute
        // previous_buf if query_buf is empty.
        if status == Status::Send {
            self.copy_previous_query();
        }
        status
    }

    /// `copy_previous_query` (command.c L3860-L3869).
    fn copy_previous_query(&mut self) -> bool {
        if self.query_buf.is_empty() {
            self.query_buf.clone_from(&self.previous_buf);
            self.notes.clone_from(&self.previous_notes);
            self.recalled = true;
            return true;
        }
        false
    }

    /// `clean_extended_state` (common.c L2801-L2834).
    fn clean_extended_state(&mut self) {
        self.send_mode = SendMode::Query;
    }

    /// `exec_command_connect` (command.c L639-L687) with `read_connect_arg`
    /// (L3648-L3678). A connection that works is assumed.
    fn exec_command_connect(&mut self, active: bool) -> Status {
        if !active {
            self.ignore_slash_options();
            return Status::SkipLine;
        }
        let mut opt1 = self.read_connect_arg();
        if let Some(o) = opt1.as_ref().filter(|o| o.starts_with(b"-reuse-previous=")) {
            if parse_variable_bool(&o[b"-reuse-previous=".len()..]).is_none() {
                return Status::Error;
            }
            opt1 = self.read_connect_arg();
        }
        let user = self.read_connect_arg();
        let host = self.read_connect_arg();
        let port = self.read_connect_arg();
        // a new session: its settings, no pipeline; SyncVariables updates
        // the connection's variables
        self.settings = self.opts.settings.clone();
        self.known = self.settings.clone();
        self.encoding = self.settings.client_encoding.clone();
        self.pipeline = false;
        self.piped.clear();
        self.piped_commands = 0;
        let encoding = self.encoding.clone();
        self.vars
            .set(b"ENCODING", Some(Value::Known(encoding.into_bytes())));
        let conninfo = opt1.as_deref().is_some_and(recognized_connection_string);
        for (name, value) in [
            (&b"DBNAME"[..], opt1),
            (b"USER", user),
            (b"HOST", host),
            (b"PORT", port),
        ] {
            if conninfo {
                self.vars.set(name, Some(Value::Unknown));
            } else if let Some(v) = value {
                self.vars.set(name, Some(Value::Known(v)));
            }
        }
        Status::SkipLine
    }

    fn read_connect_arg(&mut self) -> Option<Vec<u8>> {
        let o = self.opt(OptionType::SqlIdHack, true)?;
        if o.quote != 0 {
            return Some(o.value);
        }
        if o.value.is_empty() || o.value == b"-" {
            return None;
        }
        Some(o.value)
    }

    /// `do_copy` (copy.c L267-L408): the `COPY` that `\copy` sends, with
    /// its data from the script when it reads standard input. Files are
    /// assumed to open.
    fn do_copy(&mut self, args: Option<&[u8]>) -> Status {
        let utf8 = self.client_is_utf8();
        let Some(copy) = parse_slash_copy(args, self.known.standard_conforming_strings, utf8)
        else {
            return Status::Error;
        };
        let stream = if copy.from_script {
            CopyStream::Script
        } else {
            CopyStream::Elsewhere
        };
        let line = self.cmd_line;
        let count = i32::from(copy.from);
        if copy.file && !copy.from {
            self.arg_output = Some(Output::File);
        }
        self.send_query(
            &copy.query,
            line,
            Vec::new(),
            Some(count),
            Some("copy".to_string()),
            stream,
        );
        if copy.program {
            self.shell_ran();
        }
        Status::SkipLine
    }

    /// `exec_command_d` (command.c L1022-L1303) and `exec_command_dfo`
    /// (L1306-L1342): which names exist and which arguments they read.
    fn exec_command_d(&mut self, cmd: &[u8], active: bool) -> Status {
        use OptionType::Normal;
        if !active {
            self.ignore_slash_options();
            return Status::SkipLine;
        }
        let pattern = self.opt(Normal, true).is_some();
        let c1 = cmd.get(1).copied();
        let c2 = cmd.get(2).copied();
        let ok = match c1 {
            None | Some(b'+' | b'S') => true,
            Some(b'A') => {
                if pattern && !matches!(c2, None | Some(b'+' | b'x')) {
                    self.opt(Normal, true);
                }
                matches!(c2, None | Some(b'+' | b'x' | b'c' | b'f' | b'o' | b'p'))
            }
            Some(
                b'a' | b'b' | b'c' | b'C' | b'd' | b'D' | b'g' | b'l' | b'L' | b'n' | b'O' | b'p'
                | b'T' | b't' | b'v' | b'm' | b'i' | b's' | b'E' | b'u' | b'x' | b'X' | b'y',
            ) => true,
            Some(b'f') => {
                let ok = matches!(
                    c2,
                    None | Some(b'+' | b'S' | b'a' | b'n' | b'p' | b't' | b'w' | b'x')
                );
                if ok {
                    self.exec_command_dfo(pattern);
                }
                ok
            }
            Some(b'o') => {
                self.exec_command_dfo(pattern);
                true
            }
            Some(b'P') => matches!(c2, None | Some(b'+' | b't' | b'i' | b'n' | b'x')),
            Some(b'r') => {
                if c2 == Some(b'd') && cmd.get(3) == Some(&b's') {
                    if pattern {
                        self.opt(Normal, true);
                    }
                    true
                } else {
                    c2 == Some(b'g')
                }
            }
            Some(b'R') => matches!(c2, Some(b'p' | b's')),
            Some(b'F') => matches!(c2, None | Some(b'+' | b'x' | b'p' | b'd' | b't')),
            Some(b'e') => matches!(c2, Some(b's' | b'u' | b'w' | b't')),
            _ => false,
        };
        if ok {
            Status::SkipLine
        } else {
            Status::Unknown
        }
    }

    fn exec_command_dfo(&mut self, pattern: bool) {
        // FUNC_MAX_ARGS argument-type patterns at most
        if pattern {
            let mut n = 0;
            while self.opt(OptionType::Normal, true).is_some() {
                n += 1;
                if n >= 100 {
                    break;
                }
            }
        }
    }

    /// `exec_command_g` (command.c L1740-L1794) and
    /// `process_command_g_options` (L1801-L1871), with the `\pset` options
    /// taken to be valid.
    fn exec_command_g(&mut self, active: bool) -> Status {
        let mut status = Status::SkipLine;
        let fname = self.opt_value(OptionType::FilePipe, false);
        if let Some(first) = fname.filter(|f| f.first() == Some(&b'(')) {
            // Consume pset options through trailing ')' ...
            let mut option = Some(first[1..].to_vec());
            loop {
                let o = match option.take() {
                    Some(o) => o,
                    None => match self.opt_value(OptionType::Normal, false) {
                        Some(o) => o,
                        None => {
                            if active {
                                // missing right parenthesis
                                status = Status::Error;
                            }
                            break;
                        }
                    },
                };
                if o.last() == Some(&b')') {
                    break;
                }
            }
            // ... and again attempt to scan the filename.
            self.opt(OptionType::FilePipe, false);
        }
        if status == Status::SkipLine && active {
            if self.pipeline {
                self.clean_extended_state();
                return Status::Error;
            }
            status = Status::Send;
        }
        status
    }

    /// `exec_command_lo` (command.c L2372-L2458).
    fn exec_command_lo(&mut self, cmd: &[u8], active: bool) -> Status {
        if !active {
            self.ignore_slash_options();
            return Status::SkipLine;
        }
        let opt1 = self.opt_value(OptionType::Normal, true);
        let opt2 = self.opt_value(OptionType::Normal, true);
        match &cmd[3..] {
            b"export" if opt1.is_none() || opt2.is_none() => Status::Error,
            b"import" | b"unlink" if opt1.is_none() => Status::Error,
            b"import" => {
                self.vars.set(b"LASTOID", Some(Value::Unknown));
                Status::SkipLine
            }
            b"export" | b"unlink" => Status::SkipLine,
            rest if rest.starts_with(b"list") => Status::SkipLine,
            _ => Status::Unknown,
        }
    }

    /// `exec_command_set` (command.c L2887-L2935).
    fn exec_command_set(&mut self, active: bool) -> Status {
        if !active {
            self.ignore_slash_options();
            return Status::SkipLine;
        }
        let Some(name) = self.opt_value(OptionType::Normal, false) else {
            // \set with no arguments lists the variables
            return Status::SkipLine;
        };
        let mut value = self
            .opt_value(OptionType::Normal, false)
            .unwrap_or_default();
        while let Some(more) = self.opt_value(OptionType::Normal, false) {
            value.extend_from_slice(&more);
        }
        let value = if self.arg_unknown {
            Value::Unknown
        } else {
            Value::Known(value)
        };
        if self.vars.set(&name, Some(value)) {
            Status::SkipLine
        } else {
            Status::Error
        }
    }

    /// `exec_command_watch` (command.c L3380-L3531). The query is sent
    /// once; psql repeats it.
    fn exec_command_watch(&mut self, active: bool) -> Status {
        if !active {
            self.ignore_slash_options();
            return Status::SkipLine;
        }
        let mut success = true;
        if self.pipeline {
            self.clean_extended_state();
            success = false;
        }
        let (mut have_sleep, mut have_iter, mut have_min_rows) = (false, false, false);
        // strtod: the empty string is 0, a negative interval is refused
        let interval_ok =
            |v: &[u8]| v.is_empty() || parse_c_double(v, 0.0, f64::INFINITY).is_some();
        let count_ok = |v: &[u8]| parse_c_int(v, 10).is_some_and(|n| n > 0);
        while success {
            let Some(opt) = self.opt_value(OptionType::Normal, true) else {
                break;
            };
            match opt.iter().position(|&c| c == b'=') {
                Some(eq) => {
                    let val = &opt[eq + 1..];
                    let (seen, ok) = if opt.starts_with(b"i=") || opt.starts_with(b"interval=") {
                        (std::mem::replace(&mut have_sleep, true), interval_ok(val))
                    } else if opt.starts_with(b"c=") || opt.starts_with(b"count=") {
                        (std::mem::replace(&mut have_iter, true), count_ok(val))
                    } else if opt.starts_with(b"m=") || opt.starts_with(b"min_rows=") {
                        (std::mem::replace(&mut have_min_rows, true), count_ok(val))
                    } else {
                        // unrecognized parameter
                        (false, false)
                    };
                    success = !seen && ok;
                }
                None => {
                    success = !std::mem::replace(&mut have_sleep, true) && interval_ok(&opt);
                }
            }
        }
        if success {
            self.copy_previous_query();
            let query = self.query_buf.clone();
            let notes = self.notes.iter().map(|(_, n)| n.clone()).collect();
            let line = if self.recalled {
                self.cmd_line
            } else {
                self.query_line
            };
            self.send_query(
                &query,
                line,
                notes,
                None,
                Some("watch".to_string()),
                CopyStream::Script,
            );
            self.unmodeled(b"watch", Unmodeled::Watch);
        }
        self.query_buf.clear();
        self.notes.clear();
        self.sc.reset();
        if success {
            Status::SkipLine
        } else {
            Status::Error
        }
    }

    /// `save_query_text_state` (command.c L3816-L3824), into the frame on
    /// top.
    fn save_query_text_state(&mut self) {
        let len = self.query_buf.len();
        let lex = self.sc.get_lex_state();
        if let Some(f) = self.cond.last_mut() {
            f.query_len = len;
            f.lex = lex;
        }
    }

    /// `discard_query_text` (command.c L3834-L3848).
    fn discard_query_text(&mut self) {
        if let Some(f) = self.cond.last() {
            let len = f.query_len.min(self.query_buf.len());
            let lex = f.lex;
            self.query_buf.truncate(len);
            self.notes.retain(|(at, _)| *at < len);
            self.sc.set_lex_state(&lex);
        }
    }

    fn poke(&mut self, state: IfState) {
        if let Some(f) = self.cond.last_mut() {
            f.state = state;
        }
    }

    /// `gather_boolean_expression` and `is_true_boolean_expression`
    /// (command.c L3688-L3727): the arguments joined by spaces, as
    /// `ParseVariableBool` reads them.
    fn is_true_boolean_expression(&mut self, cmd: &[u8]) -> bool {
        self.arg_unknown = false;
        let mut expr = Vec::new();
        let mut n = 0;
        while let Some(v) = self.opt_value(OptionType::Normal, false) {
            if n > 0 {
                expr.push(b' ');
            }
            expr.extend_from_slice(&v);
            n += 1;
        }
        if self.arg_unknown {
            self.unmodeled(cmd, Unmodeled::Condition);
        }
        parse_variable_bool(&expr) == Some(true)
    }

    /// `exec_command_if` (command.c L2108-L2147).
    fn exec_command_if(&mut self) -> Status {
        let active = self.active();
        self.cond.push(IfFrame {
            state: if active {
                IfState::True
            } else {
                IfState::Ignored
            },
            query_len: 0,
            lex: LexStateSave::default(),
        });
        self.save_query_text_state();
        if active {
            if !self.is_true_boolean_expression(b"if") {
                self.poke(IfState::False);
            }
        } else {
            self.ignore_slash_options();
        }
        Status::SkipLine
    }

    /// `exec_command_elif` (command.c L2154-L2221).
    fn exec_command_elif(&mut self) -> Status {
        match self.cond.last().map(|f| f.state) {
            Some(IfState::True) => {
                self.save_query_text_state();
                self.poke(IfState::Ignored);
                self.ignore_slash_options();
            }
            Some(IfState::False) => {
                self.discard_query_text();
                self.poke(IfState::True);
                if !self.is_true_boolean_expression(b"elif") {
                    self.poke(IfState::False);
                }
            }
            Some(IfState::Ignored) => {
                self.discard_query_text();
                self.ignore_slash_options();
            }
            // \elif: cannot occur after \else; \elif: no matching \if
            Some(IfState::ElseTrue | IfState::ElseFalse) | None => return Status::Error,
        }
        Status::SkipLine
    }

    /// `exec_command_else` (command.c L2230-L2290).
    fn exec_command_else(&mut self) -> Status {
        match self.cond.last().map(|f| f.state) {
            Some(IfState::True) => {
                self.save_query_text_state();
                self.poke(IfState::ElseFalse);
            }
            Some(IfState::False) => {
                self.discard_query_text();
                self.poke(IfState::ElseTrue);
            }
            Some(IfState::Ignored) => {
                self.discard_query_text();
                self.poke(IfState::ElseFalse);
            }
            Some(IfState::ElseTrue | IfState::ElseFalse) | None => return Status::Error,
        }
        Status::SkipLine
    }

    /// `exec_command_endif` (command.c L2295-L2330).
    fn exec_command_endif(&mut self) -> Status {
        match self.cond.last().map(|f| f.state) {
            Some(IfState::True | IfState::ElseTrue) => {
                self.cond.pop();
            }
            Some(IfState::False | IfState::Ignored | IfState::ElseFalse) => {
                self.discard_query_text();
                self.cond.pop();
            }
            None => return Status::Error,
        }
        Status::SkipLine
    }

    /// Rescan a query as `ExecQueryAndProcessResults` does to count its
    /// `COPY ... FROM STDIN` commands (common.c L1792-L1827), keeping the
    /// statements it ends at semicolons.
    fn rescan(&self, query: &[u8]) -> (Vec<Vec<u8>>, i32) {
        let mut sc = Scanner::new();
        sc.setup(query, self.known.standard_conforming_strings);
        let mut buf = Vec::new();
        let mut stmts = Vec::new();
        let mut start = 0;
        let mut cx = Cx {
            vars: &self.vars,
            gsets: &self.gsets,
            active: true,
            utf8: self.client_is_utf8(),
            notes: None,
            at: 0,
            unknown: false,
            backtick: false,
        };
        let r = loop {
            let r = sc.scan(&mut buf, &mut cx);
            if r != ScanResult::Semicolon {
                break r;
            }
            stmts.push(buf[start..].to_vec());
            start = buf.len();
        };
        if start < buf.len() {
            stmts.push(buf[start..].to_vec());
        }
        let count = if r == ScanResult::Eol {
            sc.count_copy_from_stdin()
        } else {
            0
        };
        (stmts, count)
    }

    /// What `SendQuery` (common.c L1125-L1350) sends, and what of the
    /// script and the session it changes. Statements are assumed to
    /// succeed.
    fn send_query(
        &mut self,
        query: &[u8],
        line: u32,
        mut notes: Vec<Note>,
        count: Option<i32>,
        sent_by: Option<String>,
        stream: CopyStream,
    ) -> bool {
        let settings = self.settings.clone();
        let is_watch = sent_by.as_deref() == Some("watch");
        let output = self.arg_output.take();
        let mut read = 0;
        let mut has_result = self.gdesc;
        let success;
        let protocol = if self.gdesc {
            // DescribeQuery's PQprepare is refused in a pipeline
            (!self.pipeline).then_some(Protocol::Describe)
        } else {
            match self.send_mode {
                SendMode::Query if self.pipeline => Some(Protocol::Extended),
                SendMode::Query => Some(Protocol::Simple),
                SendMode::ExtendedQueryParams => Some(Protocol::Extended),
                SendMode::ExtendedParse => Some(Protocol::Parse),
                _ => None,
            }
        };
        if let Some(protocol) = protocol {
            let mut seen = Vec::new();
            notes.retain(|n| {
                let new = !seen.contains(n);
                if new {
                    seen.push(n.clone());
                }
                new
            });
            let text = to_server_text(query, &settings.client_encoding, &mut notes);
            self.out.push(Submission::Sql {
                text,
                line,
                protocol,
                sent_by,
                settings: settings.clone(),
                notes,
            });
        }
        if self.gdesc {
            success = !self.pipeline;
        } else {
            // ExecQueryAndProcessResults
            let (stmts, rescanned) = self.rescan(query);
            if matches!(protocol, Some(Protocol::Simple))
                || (matches!(protocol, Some(Protocol::Extended)) && stmts.len() == 1)
            {
                for stmt in &stmts {
                    apply_setting_change(
                        &mut self.settings,
                        stmt,
                        &self.opts.settings,
                        self.opts.server_version_num,
                    );
                }
            }
            // the extended protocol takes a single statement
            let copy = matches!(protocol, Some(Protocol::Extended))
                && matches!(stmts.as_slice(), [stmt] if is_client_copy(stmt));
            let runs = matches!(protocol, Some(Protocol::Simple | Protocol::Extended));
            let mut status = match self.send_mode {
                SendMode::ExtendedParse | SendMode::ExtendedClose => true,
                _ => runs && stmts.iter().any(|s| kind_of_result(s, output).1),
            };
            let results;
            (success, results) = self.send(copy, status);
            if let Some(results) = results {
                read = results;
                // a flush request outside a pipeline has no result
                has_result = read > 0 || self.send_mode != SendMode::FlushRequest;
                for piped in self.piped.drain(..results) {
                    match piped {
                        Piped::Command { copy: true, .. } => {
                            // "COPY in a pipeline is not supported, aborting
                            // connection" (common.c L1940-L1967)
                            self.exited = true;
                            return false;
                        }
                        Piped::Command { status: s, .. } => status |= s,
                        Piped::Sync(settings) => self.known = settings,
                    }
                }
                if status {
                    // INSERT's tag has a 0 where the row's OID was before
                    // PostgreSQL 12 (BuildQueryCompletionString, cmdtag.c)
                    self.vars.set(b"LASTOID", Some(Value::Known(b"0".to_vec())));
                }
                if output == Some(Output::Pipe) && stmts.iter().any(|s| kind_of_result(s, output).0)
                {
                    // CloseGOutput
                    self.shell_ran();
                }
                if !self.pipeline {
                    self.known = self.settings.clone();
                }
                let n = count.unwrap_or(rescanned);
                // Each COPY FROM STDIN reads its data, and one the server
                // refused has it discarded (common.c L2321-L2330), from the
                // script unless \copy named another source.
                if stream == CopyStream::Script {
                    for _ in 0..n.max(0) {
                        self.read_copy_data();
                    }
                }
                if self.send_mode == SendMode::EndPipeline {
                    self.pipeline = false;
                }
            }
        }
        if let Some(prefix) = self.gset_prefix.take() {
            self.gsets.push(Gset::new(self.vars.clock(), prefix, query));
        }
        if self.gexec {
            self.unmodeled(b"gexec", Unmodeled::Gexec);
        }
        if !self.gdesc {
            self.set_pipeline_variables();
        }
        if has_result && !is_watch {
            for name in RESULT_VARIABLES {
                self.vars.set(name.as_bytes(), Some(Value::Unknown));
            }
        }
        // track effects of SET CLIENT_ENCODING
        if self.encoding != self.known.client_encoding {
            self.encoding = self.known.client_encoding.clone();
            let e = self.encoding.clone().into_bytes();
            self.vars.set(b"ENCODING", Some(Value::Known(e)));
        }
        // PrintNotifications has libpq parse what the server sent after the
        // last result that psql read, up to the next: where that is a
        // Sync's, the settings before it
        if let Some(Piped::Sync(settings)) = self.piped.front().filter(|_| read > 0) {
            self.known = settings.clone();
        }
        self.gdesc = false;
        self.gexec = false;
        self.clean_extended_state();
        success
    }

    /// Send in `send_mode` (common.c L1602-L1750): whether that works, and
    /// how many of the results queued in a pipeline psql then reads. `None`
    /// where it returns without looking for a result.
    fn send(&mut self, copy: bool, status: bool) -> (bool, Option<usize>) {
        match self.send_mode {
            // PQflush gives 0 when it works, which psql takes for failure
            SendMode::Flush => return (false, None),
            // libpq refuses a Sync outside a pipeline
            SendMode::PipelineSync | SendMode::EndPipeline if !self.pipeline => {
                return (false, None);
            }
            SendMode::StartPipeline => self.pipeline = true,
            SendMode::PipelineSync | SendMode::EndPipeline => {
                self.piped.push_back(Piped::Sync(self.settings.clone()));
                self.piped_commands = 0;
                if self.send_mode == SendMode::EndPipeline {
                    return (true, Some(self.piped.len()));
                }
            }
            SendMode::FlushRequest => self.piped_commands = 0,
            SendMode::GetResults => {
                let ready = self.piped.len() - self.piped_commands;
                return match self.requested_results {
                    // "No pending results to get"
                    _ if ready == 0 => (false, None),
                    0 => (true, Some(ready)),
                    n => (true, Some(n.min(ready))),
                };
            }
            _ if self.pipeline => {
                self.piped.push_back(Piped::Command { copy, status });
                self.piped_commands += 1;
            }
            _ => {}
        }
        (true, (!self.pipeline).then_some(0))
    }

    /// `SetPipelineVariables` (common.c L535-L546).
    fn set_pipeline_variables(&mut self) {
        let is_sync = |p: &&Piped| matches!(p, Piped::Sync(_));
        let syncs = self.piped.iter().filter(is_sync).count();
        let commands = self.piped_commands;
        for (name, n) in [
            ("PIPELINE_SYNC_COUNT", syncs),
            ("PIPELINE_COMMAND_COUNT", commands),
            ("PIPELINE_RESULT_COUNT", self.piped.len() - syncs - commands),
        ] {
            let n = Value::Known(n.to_string().into_bytes());
            self.vars.set(name.as_bytes(), Some(n));
        }
    }

    /// `handleCopyIn` (copy.c L512-L744) in text mode, reading from the
    /// script: lines up to one that is exactly `\.`, or the end.
    fn read_copy_data(&mut self) {
        let first = self.lineno + 1;
        let mut lines = 0;
        while self.pos < self.script.len() {
            let rest = &self.script[self.pos..];
            let n = rest
                .iter()
                .position(|&c| c == b'\n')
                .map_or(rest.len(), |i| i + 1);
            let line = &rest[..n];
            self.pos += n;
            lines += 1;
            if line.ends_with(b"\n") {
                self.lineno += 1;
            }
            if line == b"\\.\n" || line == b"\\.\r\n" {
                break;
            }
        }
        self.out.push(Submission::CopyData { line: first, lines });
    }
}

/// Whether a statement is a `COPY` whose data the server takes from the
/// client or gives to it: the word after its first `FROM` or `TO` outside
/// brackets is `STDIN` or `STDOUT` (gram.y's copy_file_name).
fn is_client_copy(stmt: &[u8]) -> bool {
    let words = words(stmt);
    let mut words = words
        .iter()
        .map(|(word, quoted)| if *quoted { b"" } else { word.as_slice() });
    if words.next() != Some(b"copy") {
        return false;
    }
    let mut depth = 0i32;
    while let Some(word) = words.next() {
        match word {
            b"(" => depth += 1,
            b")" => depth -= 1,
            b"from" | b"to" if depth == 0 => {
                return matches!(words.next(), Some(b"stdin" | b"stdout"));
            }
            _ => {}
        }
    }
    false
}

/// What psql gets for a statement (`PrintQueryResult`, common.c
/// L1033-L1105): whether rows or `COPY` data, which `\g` may send to a pipe,
/// and whether a status that it prints, which sets `LASTOID`
/// (`PrintQueryStatus`, L989-L1030). `CALL` and `EXECUTE` are taken to give
/// rows, and `SHOW_ALL_RESULTS` to be on.
fn kind_of_result(stmt: &[u8], output: Option<Output>) -> (bool, bool) {
    let words = words(stmt);
    let mut depth = 0i32;
    let mut outer: Vec<&[u8]> = Vec::new();
    for (word, quoted) in &words {
        let word = if *quoted { b"" } else { word.as_slice() };
        depth -= i32::from(word == b")");
        if depth == 0 {
            outer.push(word);
        }
        depth += i32::from(word == b"(");
    }
    let has = |word: &[u8]| outer.contains(&word);
    let writes = has(b"insert") || has(b"update") || has(b"delete") || has(b"merge");
    match outer.first().copied() {
        // an empty statement
        None | Some(b";") => (false, false),
        // no status where the data goes (HandleCopyResult, L957-L967)
        Some(b"copy") if is_client_copy(stmt) && has(b"to") => (true, output.is_some()),
        Some(b"select") => (!has(b"into"), has(b"into")),
        Some(b"with") if !writes => (true, false),
        Some(
            b"(" | b"call" | b"execute" | b"explain" | b"fetch" | b"show" | b"table" | b"values",
        ) => (true, false),
        _ => (has(b"returning"), true),
    }
}

/// `conditional_active` (conditional.c L142-L148).
fn is_active(cond: &[IfFrame]) -> bool {
    matches!(
        cond.last().map(|f| f.state),
        None | Some(IfState::True | IfState::ElseTrue)
    )
}

/// `atoi`: leading space, a sign and digits; 0 if none.
fn atoi(s: &[u8]) -> i32 {
    let start = s
        .iter()
        .take_while(|&&c| crate::vars::is_c_space(c))
        .count();
    let s = &s[start..];
    let sign = usize::from(matches!(s.first(), Some(b'-' | b'+')));
    let end = sign + s[sign..].iter().take_while(|c| c.is_ascii_digit()).count();
    parse_c_int(&s[..end], 10).unwrap_or(0)
}

/// `is_branching_command` (command.c L3800-L3807).
fn is_branching_command(cmd: &[u8]) -> bool {
    matches!(cmd, b"if" | b"elif" | b"else" | b"endif")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_names() {
        assert_eq!(canonical_encoding(b"UTF8"), Some("UTF8"));
        assert_eq!(canonical_encoding(b"utf-8"), Some("UTF8"));
        assert_eq!(canonical_encoding(b"'Win1252'"), Some("WIN1252"));
        assert_eq!(canonical_encoding(b"ISO-8859-1"), Some("LATIN1"));
        assert_eq!(canonical_encoding(b"EUC_JP"), Some("EUC_JP"));
        assert_eq!(canonical_encoding(b"klingon"), None);
    }

    #[test]
    fn win1252_conversion() {
        let mut notes = Vec::new();
        assert_eq!(
            to_server_text(b"\x80 \xe9", "WIN1252", &mut notes),
            "\u{20ac} \u{e9}"
        );
        assert!(notes.is_empty());
        to_server_text(b"\x81", "WIN1252", &mut notes);
        assert_eq!(notes, vec![Note::InvalidEncoding]);
    }

    #[test]
    fn settings_changes() {
        let initial = Settings::default();
        let mut s = initial.clone();
        let apply = |s: &mut Settings, stmt: &[u8]| apply_setting_change(s, stmt, &initial, 0);
        apply(&mut s, b"SET standard_conforming_strings TO off;");
        assert!(!s.standard_conforming_strings);
        apply(&mut s, b"reset standard_conforming_strings");
        assert!(s.standard_conforming_strings);
        apply(&mut s, b"set session backslash_quote = 'on'");
        assert_eq!(s.backslash_quote, BackslashQuote::On);
        apply(&mut s, b"SET client_encoding TO 'LATIN1'");
        assert_eq!(s.client_encoding, "LATIN1");
        apply(&mut s, b"SET NAMES utf8");
        assert_eq!(s.client_encoding, "UTF8");
        apply(&mut s, b"SET LOCAL standard_conforming_strings = off");
        assert!(s.standard_conforming_strings);
        apply(&mut s, b"set escape_string_warning = off");
        assert!(!s.escape_string_warning);
        apply(&mut s, b"DISCARD ALL");
        assert_eq!(s, initial);
    }

    #[test]
    fn postgresql_19_keeps_standard_strings() {
        let initial = Settings::default();
        let mut s = initial.clone();
        let apply =
            |s: &mut Settings, stmt: &[u8]| apply_setting_change(s, stmt, &initial, 190_000);
        apply(&mut s, b"SET standard_conforming_strings TO off;");
        apply(&mut s, b"set escape_string_warning = off");
        assert_eq!(s, initial);
        apply(&mut s, b"SET standard_conforming_strings = on");
        apply(&mut s, b"set session backslash_quote = off");
        assert_eq!(s.backslash_quote, BackslashQuote::Off);
        assert!(s.standard_conforming_strings && s.escape_string_warning);
    }

    #[test]
    fn atoi_reads_a_prefix() {
        assert_eq!(atoi(b" 12abc"), 12);
        assert_eq!(atoi(b"-3"), -3);
        assert_eq!(atoi(b"x"), 0);
    }
}
