//! psql's SQL lexer: a port of `src/fe_utils/psqlscan.l`.
//!
//! psqlscan.l copies scan.l's flex patterns but only echoes what it matches
//! (`ECHO`). What it adds is what decides where a statement ends: the
//! parenthesis depth, the `BEGIN ... END` depth of a SQL-standard routine
//! body, the `;` and `\;` rules, the backslash that starts a meta-command,
//! and the interpolation of psql variables (`:name`, `:'name'`, `:"name"`,
//! `:{?name}`). Every rule is ported; rules whose action is only `ECHO` are
//! kept too, because the length flex matches decides where the next token
//! starts.
//!
//! flex picks the longest match, and among matches of the same length the
//! rule that comes first in the file (psqlscan.l L406-L955). Each state
//! below computes the length of every rule that can match at the current
//! position, in file order, and keeps the first longest one. A match never
//! crosses the end of a buffer: psql scans each input line, and each
//! variable value it interpolates, as a separate flex buffer (`<<EOF>>`,
//! psqlscan.l L942-L955).
//!
//! Not ported: the replacement of multibyte trailing bytes by `0xFF` for
//! client encodings that are not "safe" (SJIS, BIG5, GBK, UHC, GB18030,
//! JOHAB; `psqlscan_prepare_buffer`, psqlscan.l L1602-L1633). The
//! regression scripts never select one; [`crate::Note::UnsafeEncoding`]
//! marks text scanned under one.

/// A flex start condition of psqlscan.l (L124-L133) or psqlscanslash.l
/// (L92-L99). Both lexers share `start_state` in C; the slash lexer's
/// states live in `crate::slash`, and only [`State::Initial`] is shared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Initial,
    Xb,
    Xc,
    Xd,
    Xh,
    Xq,
    Xqs,
    Xe,
    Xdolq,
    Xui,
    Xus,
}

/// What `yylex` returned (psqlscan.l L57-L59).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LexRes {
    Eol,
    Semi,
    Backslash,
}

/// `PsqlScanResult` (psqlscan.h L33-L39).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScanResult {
    Semicolon,
    Backslash,
    Incomplete,
    Eol,
}

/// `PsqlScanQuoteType` (psqlscan.h L55-L61).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Quote {
    Plain,
    SqlLiteral,
    SqlIdent,
    ShellArg,
}

/// The `get_variable` callback (psqlscan.h L64-L70): psql's is
/// `psql_get_variable` (common.c L189-L274), implemented by the main loop.
pub(crate) trait Variables {
    fn get_variable(&mut self, name: &[u8], quote: Quote) -> Option<Vec<u8>>;

    /// Whether `get_variable(name, Quote::Plain)` would return a value, for
    /// `:{?name}`; differs only for values the splitter cannot know.
    fn is_set(&mut self, name: &[u8]) -> bool {
        self.get_variable(name, Quote::Plain).is_some()
    }
}

/// One flex input buffer: the current line, or the value of a variable
/// being interpolated (`StackElem`, psqlscan_int.h L69-L76).
#[derive(Debug)]
pub(crate) struct Buffer {
    pub data: Vec<u8>,
    pub pos: usize,
    /// The variable whose value this is; `None` for the line itself.
    pub varname: Option<Vec<u8>>,
}

/// The lexer state that `\if` saves and restores (`PsqlScanStateSave`,
/// psqlscan_int.h L149-L156).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LexStateSave {
    paren_depth: i32,
    begin_depth: i32,
    copy_stdin_count: i32,
    init_idents_count: i32,
    init_idents: [u8; 8],
}

/// `PsqlScanStateData` (psqlscan_int.h L84-L138), with the flex buffer stack
/// as a vector: `buffers[0]` is the line, the rest are variable values.
#[derive(Debug)]
pub(crate) struct Scanner {
    pub buffers: Vec<Buffer>,
    pub start_state: State,
    state_before_str_stop: State,
    pub paren_depth: i32,
    xcdepth: i32,
    dolqstart: Option<Vec<u8>>,
    pub begin_depth: i32,
    copy_stdin_count: i32,
    init_idents_count: i32,
    init_idents: [u8; 8],
    std_strings: bool,
    /// Warnings psql prints that change nothing sent, kept for tests.
    pub recursion_warnings: u32,
}

/// The longest match found so far at one position: `(rule, length)`.
/// Rules are numbered in file order, so a tie keeps the earlier rule.
#[derive(Clone, Copy)]
struct Best {
    rule: Rule,
    len: usize,
}

impl Best {
    fn consider(&mut self, rule: Rule, len: usize) {
        if len > self.len {
            *self = Best { rule, len };
        }
    }
}

/// The INITIAL-state rules of psqlscan.l, in file order (L406-L941).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rule {
    None,
    Whitespace,
    XcStart,
    XbStart,
    XhStart,
    XnStart,
    XqStart,
    XeStart,
    XusStart,
    DolqDelim,
    DolqFailed,
    XdStart,
    XuiStart,
    XuFailed,
    Typecast,
    DotDot,
    ColonEquals,
    EqualsGreater,
    LessEquals,
    GreaterEquals,
    LessGreater,
    NotEquals,
    LParen,
    RParen,
    Semicolon,
    BackslashSemiColon,
    Backslash,
    Variable,
    VariableLiteral,
    VariableIdent,
    VariableTest,
    VariableLiteralFail,
    VariableIdentFail,
    VariableTestFail,
    VariableBraceFail,
    SelfChar,
    Operator,
    Param,
    ParamJunk,
    DecInteger,
    HexInteger,
    OctInteger,
    BinInteger,
    HexFail,
    OctFail,
    BinFail,
    Numeric,
    NumericFail,
    Real,
    RealFail,
    IntegerJunk,
    NumericJunk,
    RealJunk,
    Identifier,
    Other,
}

// Character classes (psqlscan.l L153-L374).

/// `{space}`: `[ \t\n\r\f\v]`.
pub(crate) fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0c | 0x0b)
}

/// `{non_newline_space}`: `[ \t\f\v]`.
fn is_non_newline_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | 0x0c | 0x0b)
}

/// `{newline}`: `[\n\r]`.
fn is_newline(c: u8) -> bool {
    c == b'\n' || c == b'\r'
}

/// `{op_chars}`.
fn is_op_char(c: u8) -> bool {
    matches!(
        c,
        b'~' | b'!'
            | b'@'
            | b'#'
            | b'^'
            | b'&'
            | b'|'
            | b'`'
            | b'?'
            | b'+'
            | b'-'
            | b'*'
            | b'/'
            | b'%'
            | b'<'
            | b'>'
            | b'='
    )
}

/// `{self}`.
fn is_self(c: u8) -> bool {
    matches!(
        c,
        b',' | b'('
            | b')'
            | b'['
            | b']'
            | b'.'
            | b';'
            | b':'
            | b'+'
            | b'-'
            | b'*'
            | b'/'
            | b'%'
            | b'^'
            | b'<'
            | b'>'
            | b'='
    )
}

/// `{ident_start}` and `{dolq_start}`: `[A-Za-z\200-\377_]`.
pub(crate) fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c >= 0x80 || c == b'_'
}

/// `{ident_cont}`: `[A-Za-z\200-\377_0-9\$]`.
pub(crate) fn is_ident_cont(c: u8) -> bool {
    is_ident_start(c) || c.is_ascii_digit() || c == b'$'
}

/// `{dolq_cont}` and `{variable_char}`: `[A-Za-z\200-\377_0-9]`.
pub(crate) fn is_variable_char(c: u8) -> bool {
    is_ident_start(c) || c.is_ascii_digit()
}

fn count_while(s: &[u8], from: usize, f: impl Fn(u8) -> bool) -> usize {
    s.get(from..)
        .map_or(0, |t| t.iter().take_while(|&&c| f(c)).count())
}

fn at(s: &[u8], i: usize) -> Option<u8> {
    s.get(i).copied()
}

/// `{decinteger}`: `{decdigit}(_?{decdigit})*`, greedy; 0 if no match.
fn decinteger(s: &[u8], from: usize) -> usize {
    if !at(s, from).is_some_and(|c| c.is_ascii_digit()) {
        return 0;
    }
    let mut i = from + 1;
    loop {
        match (at(s, i), at(s, i + 1)) {
            (Some(c), _) if c.is_ascii_digit() => i += 1,
            (Some(b'_'), Some(d)) if d.is_ascii_digit() => i += 2,
            _ => return i - from,
        }
    }
}

/// `0[xX](_?{hexdigit})+` and its octal and binary siblings.
fn prefixed_integer(s: &[u8], marker: u8, digit: fn(u8) -> bool) -> usize {
    if at(s, 0) != Some(b'0') || !at(s, 1).is_some_and(|c| c.eq_ignore_ascii_case(&marker)) {
        return 0;
    }
    let mut i = 2;
    let mut digits = 0;
    loop {
        match (at(s, i), at(s, i + 1)) {
            (Some(c), _) if digit(c) => i += 1,
            (Some(b'_'), Some(d)) if digit(d) => i += 2,
            _ => break,
        }
        digits += 1;
    }
    if digits > 0 { i } else { 0 }
}

/// `{hexfail}`, `{octfail}`, `{binfail}`: `0[xX]_?`.
fn prefixed_fail(s: &[u8], marker: u8) -> usize {
    if at(s, 0) != Some(b'0') || !at(s, 1).is_some_and(|c| c.eq_ignore_ascii_case(&marker)) {
        return 0;
    }
    if at(s, 2) == Some(b'_') { 3 } else { 2 }
}

/// A match of `{numeric}` or `{real}`: its length and where its trailing
/// `{decinteger}` starts, if it has one.
#[derive(Clone, Copy)]
struct NumMatch {
    len: usize,
    tail: Option<usize>,
}

/// `{numeric}`: `(({decinteger}\.{decinteger}?)|(\.{decinteger}))`.
fn numeric(s: &[u8]) -> Option<NumMatch> {
    let d = decinteger(s, 0);
    if d > 0 {
        if at(s, d) != Some(b'.') {
            return None;
        }
        let t = decinteger(s, d + 1);
        return Some(NumMatch {
            len: d + 1 + t,
            tail: (t > 0).then_some(d + 1),
        });
    }
    if at(s, 0) == Some(b'.') {
        let t = decinteger(s, 1);
        if t > 0 {
            return Some(NumMatch {
                len: 1 + t,
                tail: Some(1),
            });
        }
    }
    None
}

/// The bases of `{real}` and `{realfail}`: `({decinteger}|{numeric})`.
fn real_bases(s: &[u8]) -> [usize; 2] {
    [decinteger(s, 0), numeric(s).map_or(0, |m| m.len)]
}

/// `{real}`: `({decinteger}|{numeric})[Ee][-+]?{decinteger}`, longest.
fn real(s: &[u8]) -> Option<NumMatch> {
    let mut best: Option<NumMatch> = None;
    for base in real_bases(s) {
        if base == 0 || !matches!(at(s, base), Some(b'e' | b'E')) {
            continue;
        }
        let mut k = base + 1;
        if matches!(at(s, k), Some(b'-' | b'+')) {
            k += 1;
        }
        let e = decinteger(s, k);
        if e > 0 && best.is_none_or(|b| k + e > b.len) {
            best = Some(NumMatch {
                len: k + e,
                tail: Some(k),
            });
        }
    }
    best
}

/// `{realfail}`: `({decinteger}|{numeric})[Ee][-+]`.
fn realfail(s: &[u8]) -> usize {
    real_bases(s)
        .into_iter()
        .filter(|&b| {
            b > 0
                && matches!(at(s, b), Some(b'e' | b'E'))
                && matches!(at(s, b + 1), Some(b'-' | b'+'))
        })
        .map(|b| b + 2)
        .max()
        .unwrap_or(0)
}

/// `{base}{identifier}` (the `*_junk` patterns, psqlscan.l L366-L369),
/// where `{base}` matched `s[..m.len]`. flex may also end `{base}` early,
/// at an underscore inside its trailing `{decinteger}`, and start the
/// identifier there (`1_2$` is one `{integer_junk}`, not `1_2` and `$`):
/// the identifier then runs over the rest of the digits, to the same end.
fn junk(s: &[u8], m: NumMatch) -> usize {
    let underscore = m
        .tail
        .is_some_and(|t| s.get(t..m.len).is_some_and(|d| d.contains(&b'_')));
    let ident_follows = at(s, m.len).is_some_and(is_ident_start);
    if !(underscore || ident_follows) {
        return 0;
    }
    m.len + count_while(s, m.len, is_ident_cont)
}

/// `{dolqdelim}`: `\$({dolq_start}{dolq_cont}*)?\$`.
pub(crate) fn dolqdelim(s: &[u8]) -> usize {
    if at(s, 0) != Some(b'$') {
        return 0;
    }
    let mut i = 1;
    if at(s, 1).is_some_and(is_ident_start) {
        i = 2 + count_while(s, 2, is_variable_char);
    }
    if at(s, i) == Some(b'$') { i + 1 } else { 0 }
}

/// `{dolqfailed}`: `\${dolq_start}{dolq_cont}*`.
fn dolqfailed(s: &[u8]) -> usize {
    if at(s, 0) == Some(b'$') && at(s, 1).is_some_and(is_ident_start) {
        2 + count_while(s, 2, is_variable_char)
    } else {
        0
    }
}

/// `{comment}`: `"--"{non_newline}*`.
fn comment(s: &[u8], from: usize) -> usize {
    if s.get(from..from + 2) == Some(b"--".as_slice()) {
        2 + count_while(s, from + 2, |c| !is_newline(c))
    } else {
        0
    }
}

/// `{quotecontinue}`: `{whitespace_with_newline}{quote}` (psqlscan.l
/// L169-L175). At most one length can match, because only a quote ends it
/// and `{special_whitespace}` cannot contain one outside a whole comment.
fn quotecontinue(s: &[u8]) -> usize {
    let mut i = 0;
    // {non_newline_whitespace}*
    loop {
        if at(s, i).is_some_and(is_non_newline_space) {
            i += 1;
        } else if comment(s, i) > 0 {
            i += comment(s, i);
        } else {
            break;
        }
    }
    if !at(s, i).is_some_and(is_newline) {
        return 0;
    }
    i += 1;
    // {special_whitespace}*: ({space}+|{comment}{newline})*
    loop {
        if at(s, i).is_some_and(is_space) {
            i += 1;
        } else if comment(s, i) > 0 && at(s, i + comment(s, i)).is_some_and(is_newline) {
            i += comment(s, i) + 1;
        } else {
            break;
        }
    }
    if at(s, i) == Some(b'\'') { i + 1 } else { 0 }
}

/// The `{operator}` rule's action (psqlscan.l L813-L878): how many
/// characters of an `{op_chars}+` match it keeps.
fn operator_keep(op: &[u8]) -> usize {
    let mut nchars = op.len();
    let slashstar = op.windows(2).position(|w| w == b"/*");
    let dashdash = op.windows(2).position(|w| w == b"--");
    let cut = match (slashstar, dashdash) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    if let Some(cut) = cut {
        nchars = cut;
    }
    if nchars > 1 && matches!(op.get(nchars - 1), Some(b'+' | b'-')) {
        let qualifying = op[..nchars - 1].iter().any(|c| {
            matches!(
                c,
                b'~' | b'!' | b'@' | b'#' | b'^' | b'&' | b'|' | b'`' | b'?' | b'%'
            )
        });
        if !qualifying {
            loop {
                nchars -= 1;
                if !(nchars > 1 && matches!(op.get(nchars - 1), Some(b'+' | b'-'))) {
                    break;
                }
            }
        }
    }
    nchars
}

/// `psqlscan_record_initial_keyword` (psqlscan.l L970-L1000).
fn record_initial_keyword(identifier: &[u8], idents: &mut [u8; 8], count: &mut i32) {
    let Ok(n) = usize::try_from(*count) else {
        return;
    };
    if n < idents.len() {
        let is = |w: &str| identifier.eq_ignore_ascii_case(w.as_bytes());
        let first = identifier.first().copied().unwrap_or(0);
        if is("create") || is("function") || is("procedure") || is("or") || is("replace") {
            idents[n] = first.to_ascii_lowercase();
        } else if is("copy") || is("from") || is("stdin") || is("stdout") {
            idents[n] = first.to_ascii_uppercase();
        }
        *count += 1;
    }
}

/// `psqlscan_is_create_routine` (psqlscan.l L1005-L1012).
fn is_create_routine(idents: &[u8; 8]) -> bool {
    idents[0] == b'c'
        && (idents[1] == b'f'
            || idents[1] == b'p'
            || (idents[1] == b'o' && idents[2] == b'r' && (idents[3] == b'f' || idents[3] == b'p')))
}

/// `psqlscan_is_copy_from_stdin` (psqlscan.l L1017-L1041). It reads the
/// array even when no identifier of the current statement has been
/// recorded, so it can see the previous statement's words, as psql does.
fn is_copy_from_stdin(idents: &[u8; 8]) -> bool {
    if idents[0] != b'C' {
        return false;
    }
    for i in 1..idents.len() - 1 {
        if idents[i] != b'F' {
            continue;
        }
        return idents[i + 1] == b'S';
    }
    false
}

impl Scanner {
    /// `psql_scan_create` (psqlscan.l L1107-L1123).
    pub fn new() -> Scanner {
        Scanner {
            buffers: Vec::new(),
            start_state: State::Initial,
            state_before_str_stop: State::Initial,
            paren_depth: 0,
            xcdepth: 0,
            dolqstart: None,
            begin_depth: 0,
            copy_stdin_count: 0,
            init_idents_count: 0,
            init_idents: [0; 8],
            std_strings: true,
            recursion_warnings: 0,
        }
    }

    /// `psql_scan_setup` (psqlscan.l L1165-L1193), for a safe encoding.
    pub fn setup(&mut self, line: &[u8], std_strings: bool) {
        self.std_strings = std_strings;
        self.buffers.clear();
        self.buffers.push(Buffer {
            data: line.to_vec(),
            pos: 0,
            varname: None,
        });
    }

    /// `psql_scan_finish` (psqlscan.l L1354-L1368).
    pub fn finish(&mut self) {
        self.buffers.clear();
    }

    /// `psql_scan_reset` (psqlscan.l L1380-L1392).
    pub fn reset(&mut self) {
        self.start_state = State::Initial;
        self.paren_depth = 0;
        self.xcdepth = 0;
        self.dolqstart = None;
        self.begin_depth = 0;
        self.copy_stdin_count = 0;
        self.init_idents_count = 0;
    }

    /// `psql_scan_count_copy_from_stdin` (psqlscan.l L1421-L1433).
    pub fn count_copy_from_stdin(&mut self) -> i32 {
        if self.init_idents_count > 0 {
            if is_copy_from_stdin(&self.init_idents) {
                self.copy_stdin_count += 1;
            }
            self.init_idents_count = 0;
        }
        self.copy_stdin_count
    }

    /// `psql_scan_in_quote` (psqlscan.l L1442-L1447).
    pub fn in_quote(&self) -> bool {
        self.start_state != State::Initial && self.start_state != State::Xqs
    }

    /// `psql_scan_get_lex_state` (psqlscanslash.l L735-L749).
    pub fn get_lex_state(&self) -> LexStateSave {
        LexStateSave {
            paren_depth: self.paren_depth,
            begin_depth: self.begin_depth,
            copy_stdin_count: self.copy_stdin_count,
            init_idents_count: self.init_idents_count,
            init_idents: self.init_idents,
        }
    }

    /// `psql_scan_set_lex_state` (psqlscanslash.l L754-L764).
    pub fn set_lex_state(&mut self, s: &LexStateSave) {
        self.paren_depth = s.paren_depth;
        self.begin_depth = s.begin_depth;
        self.copy_stdin_count = s.copy_stdin_count;
        self.init_idents_count = s.init_idents_count;
        self.init_idents = s.init_idents;
    }

    /// `psqlscan_push_new_buffer` (psqlscan.l L1500-L1530).
    pub fn push_new_buffer(&mut self, value: Vec<u8>, varname: Option<Vec<u8>>) {
        self.buffers.push(Buffer {
            data: value,
            pos: 0,
            varname,
        });
    }

    /// `psqlscan_var_is_current_source` (psqlscan.l L1580-L1593).
    pub fn var_is_current_source(&self, varname: &[u8]) -> bool {
        self.buffers
            .iter()
            .any(|b| b.varname.as_deref() == Some(varname))
    }

    /// The unread rest of the innermost buffer.
    pub fn rest(&self) -> &[u8] {
        match self.buffers.last() {
            Some(b) => b.data.get(b.pos..).unwrap_or(&[]),
            None => &[],
        }
    }

    pub fn advance(&mut self, n: usize) {
        if let Some(b) = self.buffers.last_mut() {
            b.pos = (b.pos + n).min(b.data.len());
        }
    }

    /// The `<<EOF>>` rule (psqlscan.l L942-L955): `true` at the end of the
    /// line itself; otherwise pops the finished variable value.
    pub fn at_eof(&mut self) -> bool {
        loop {
            let Some(top) = self.buffers.last() else {
                return true;
            };
            if top.pos < top.data.len() {
                return false;
            }
            if self.buffers.len() <= 1 {
                return true;
            }
            self.buffers.pop();
        }
    }

    /// `psql_scan` (psqlscan.l L1227-L1343): lex SQL text into `out` until
    /// a command-ending semicolon, a backslash or the end of the line.
    pub fn scan(&mut self, out: &mut Vec<u8>, vars: &mut dyn Variables) -> ScanResult {
        match self.yylex(out, vars) {
            LexRes::Eol => match self.start_state {
                State::Initial | State::Xqs => {
                    if self.paren_depth > 0 || self.begin_depth > 0 || out.is_empty() {
                        ScanResult::Incomplete
                    } else {
                        ScanResult::Eol
                    }
                }
                _ => ScanResult::Incomplete,
            },
            LexRes::Semi => ScanResult::Semicolon,
            LexRes::Backslash => ScanResult::Backslash,
        }
    }

    fn yylex(&mut self, out: &mut Vec<u8>, vars: &mut dyn Variables) -> LexRes {
        loop {
            if self.at_eof() {
                return LexRes::Eol;
            }
            let r = match self.start_state {
                State::Initial => self.lex_initial(out, vars),
                State::Xc => {
                    self.lex_xc(out);
                    None
                }
                State::Xb | State::Xh => {
                    self.lex_xb_xh(out);
                    None
                }
                State::Xq | State::Xus | State::Xe => {
                    self.lex_quoted(out);
                    None
                }
                State::Xqs => {
                    self.lex_xqs(out);
                    None
                }
                State::Xdolq => {
                    self.lex_xdolq(out);
                    None
                }
                State::Xd | State::Xui => {
                    self.lex_xd(out);
                    None
                }
            };
            if let Some(r) = r {
                return r;
            }
        }
    }

    /// `ECHO`: copy `n` bytes of the input to the output and consume them.
    fn echo(&mut self, out: &mut Vec<u8>, n: usize) {
        let rest = self.rest();
        let n = n.min(rest.len());
        out.extend_from_slice(&rest[..n]);
        self.advance(n);
    }

    /// psqlscan.l L418-L453.
    fn lex_xc(&mut self, out: &mut Vec<u8>) {
        let s = self.rest();
        let n = if s.starts_with(b"/*") {
            // {xcstart}, with yyless(2)
            self.xcdepth += 1;
            2
        } else if at(s, 0) == Some(b'*') {
            let stars = count_while(s, 0, |c| c == b'*');
            if at(s, stars) == Some(b'/') {
                // {xcstop}
                if self.xcdepth <= 0 {
                    self.start_state = State::Initial;
                } else {
                    self.xcdepth -= 1;
                }
                stars + 1
            } else {
                // {op_chars} for one star, \*+ for more: both ECHO
                stars
            }
        } else if at(s, 0) == Some(b'/') {
            1
        } else {
            // {xcinside}: [^*/]+
            count_while(s, 0, |c| c != b'*' && c != b'/')
        };
        self.echo(out, n);
    }

    /// psqlscan.l L455-L473 (and the `{quote}` rule, L496-L508).
    fn lex_xb_xh(&mut self, out: &mut Vec<u8>) {
        let s = self.rest();
        if at(s, 0) == Some(b'\'') {
            self.state_before_str_stop = self.start_state;
            self.start_state = State::Xqs;
            self.echo(out, 1);
        } else {
            let n = count_while(s, 0, |c| c != b'\'');
            self.echo(out, n);
        }
    }

    /// `<xq,xe,xus>` (psqlscan.l L496-L557). In `<xe>` a backslash takes
    /// the next byte with it ({xeescape} and its longer siblings consume
    /// only hex or octal digits beyond that, which `{xeinside}` would
    /// echo the same way); a backslash that ends the buffer is `<xe>.`.
    fn lex_quoted(&mut self, out: &mut Vec<u8>) {
        let s = self.rest();
        let n = match at(s, 0) {
            Some(b'\'') if at(s, 1) == Some(b'\'') => 2,
            Some(b'\'') => {
                self.state_before_str_stop = self.start_state;
                self.start_state = State::Xqs;
                1
            }
            Some(b'\\') if self.start_state == State::Xe => {
                if s.len() >= 2 {
                    2
                } else {
                    1
                }
            }
            _ if self.start_state == State::Xe => count_while(s, 0, |c| c != b'\\' && c != b'\''),
            _ => count_while(s, 0, |c| c != b'\''),
        };
        self.echo(out, n);
    }

    /// `<xqs>` (psqlscan.l L509-L528).
    fn lex_xqs(&mut self, out: &mut Vec<u8>) {
        let n = quotecontinue(self.rest());
        if n > 0 {
            self.start_state = self.state_before_str_stop;
            self.echo(out, n);
        } else {
            // {quotecontinuefail} or {other}: yyless(0)
            self.start_state = State::Initial;
        }
    }

    /// `<xdolq>` (psqlscan.l L559-L596).
    fn lex_xdolq(&mut self, out: &mut Vec<u8>) {
        let s = self.rest();
        if at(s, 0) != Some(b'$') {
            let n = count_while(s, 0, |c| c != b'$');
            self.echo(out, n);
            return;
        }
        let delim = dolqdelim(s);
        if delim > 0 {
            if self.dolqstart.as_deref() == Some(&s[..delim]) {
                self.dolqstart = None;
                self.start_state = State::Initial;
                self.echo(out, delim);
            } else {
                // put back the final $ for rescanning: $delim$...$junk$delim$
                self.echo(out, delim - 1);
            }
            return;
        }
        let failed = dolqfailed(s);
        self.echo(out, failed.max(1));
    }

    /// `<xd>` and `<xui>` (psqlscan.l L598-L625).
    fn lex_xd(&mut self, out: &mut Vec<u8>) {
        let s = self.rest();
        let n = match at(s, 0) {
            Some(b'"') if at(s, 1) == Some(b'"') => 2,
            Some(b'"') => {
                self.start_state = State::Initial;
                1
            }
            _ => count_while(s, 0, |c| c != b'"'),
        };
        self.echo(out, n);
    }

    /// The INITIAL state: every rule without a start condition.
    fn lex_initial(&mut self, out: &mut Vec<u8>, vars: &mut dyn Variables) -> Option<LexRes> {
        let s = self.rest();
        let c = at(s, 0)?;
        let c1 = at(s, 1);
        let c2 = at(s, 2);
        let mut best = Best {
            rule: Rule::None,
            len: 0,
        };
        // {whitespace}: {space}+ | {comment}
        if is_space(c) {
            best.consider(Rule::Whitespace, count_while(s, 0, is_space));
        } else {
            best.consider(Rule::Whitespace, comment(s, 0));
        }
        if c == b'/' && c1 == Some(b'*') {
            best.consider(Rule::XcStart, 2 + count_while(s, 2, is_op_char));
        }
        let lower = c.to_ascii_lowercase();
        if c1 == Some(b'\'') {
            match lower {
                b'b' => best.consider(Rule::XbStart, 2),
                b'x' => best.consider(Rule::XhStart, 2),
                b'n' => best.consider(Rule::XnStart, 2),
                b'e' => best.consider(Rule::XeStart, 2),
                _ => {}
            }
        }
        if c == b'\'' {
            best.consider(Rule::XqStart, 1);
        }
        if lower == b'u' && c1 == Some(b'&') && c2 == Some(b'\'') {
            best.consider(Rule::XusStart, 3);
        }
        if c == b'$' {
            best.consider(Rule::DolqDelim, dolqdelim(s));
            best.consider(Rule::DolqFailed, dolqfailed(s));
        }
        if c == b'"' {
            best.consider(Rule::XdStart, 1);
        }
        if lower == b'u' && c1 == Some(b'&') {
            if c2 == Some(b'"') {
                best.consider(Rule::XuiStart, 3);
            }
            best.consider(Rule::XuFailed, 2);
        }
        let two = |a: u8, b: u8| c == a && c1 == Some(b);
        if two(b':', b':') {
            best.consider(Rule::Typecast, 2);
        }
        if two(b'.', b'.') {
            best.consider(Rule::DotDot, 2);
        }
        if two(b':', b'=') {
            best.consider(Rule::ColonEquals, 2);
        }
        if two(b'=', b'>') {
            best.consider(Rule::EqualsGreater, 2);
        }
        if two(b'<', b'=') {
            best.consider(Rule::LessEquals, 2);
        }
        if two(b'>', b'=') {
            best.consider(Rule::GreaterEquals, 2);
        }
        if two(b'<', b'>') {
            best.consider(Rule::LessGreater, 2);
        }
        if two(b'!', b'=') {
            best.consider(Rule::NotEquals, 2);
        }
        match c {
            b'(' => best.consider(Rule::LParen, 1),
            b')' => best.consider(Rule::RParen, 1),
            b';' => best.consider(Rule::Semicolon, 1),
            b'\\' => {
                if matches!(c1, Some(b';' | b':')) {
                    best.consider(Rule::BackslashSemiColon, 2);
                }
                best.consider(Rule::Backslash, 1);
            }
            b':' => {
                let vars_at = |from: usize| count_while(s, from, is_variable_char);
                let n = vars_at(1);
                if n > 0 {
                    best.consider(Rule::Variable, 1 + n);
                }
                if c1 == Some(b'\'') {
                    let n = vars_at(2);
                    if n > 0 && at(s, 2 + n) == Some(b'\'') {
                        best.consider(Rule::VariableLiteral, 3 + n);
                    }
                }
                if c1 == Some(b'"') {
                    let n = vars_at(2);
                    if n > 0 && at(s, 2 + n) == Some(b'"') {
                        best.consider(Rule::VariableIdent, 3 + n);
                    }
                }
                if c1 == Some(b'{') && c2 == Some(b'?') {
                    let n = vars_at(3);
                    if n > 0 && at(s, 3 + n) == Some(b'}') {
                        best.consider(Rule::VariableTest, 4 + n);
                    }
                }
                if c1 == Some(b'\'') {
                    best.consider(Rule::VariableLiteralFail, 2 + vars_at(2));
                }
                if c1 == Some(b'"') {
                    best.consider(Rule::VariableIdentFail, 2 + vars_at(2));
                }
                if c1 == Some(b'{') && c2 == Some(b'?') {
                    best.consider(Rule::VariableTestFail, 3 + vars_at(3));
                }
                if c1 == Some(b'{') {
                    best.consider(Rule::VariableBraceFail, 2);
                }
            }
            _ => {}
        }
        if is_self(c) {
            best.consider(Rule::SelfChar, 1);
        }
        if is_op_char(c) {
            best.consider(Rule::Operator, count_while(s, 0, is_op_char));
        }
        if c == b'$' && c1.is_some_and(|d| d.is_ascii_digit()) {
            let p = 1 + count_while(s, 1, |d| d.is_ascii_digit());
            best.consider(Rule::Param, p);
            if at(s, p).is_some_and(is_ident_start) {
                best.consider(Rule::ParamJunk, p + count_while(s, p, is_ident_cont));
            }
        }
        if c.is_ascii_digit() || c == b'.' {
            let d = decinteger(s, 0);
            best.consider(Rule::DecInteger, d);
            best.consider(
                Rule::HexInteger,
                prefixed_integer(s, b'x', |d| d.is_ascii_hexdigit()),
            );
            best.consider(
                Rule::OctInteger,
                prefixed_integer(s, b'o', |d| (b'0'..=b'7').contains(&d)),
            );
            best.consider(
                Rule::BinInteger,
                prefixed_integer(s, b'b', |d| d == b'0' || d == b'1'),
            );
            best.consider(Rule::HexFail, prefixed_fail(s, b'x'));
            best.consider(Rule::OctFail, prefixed_fail(s, b'o'));
            best.consider(Rule::BinFail, prefixed_fail(s, b'b'));
            let num = numeric(s);
            best.consider(Rule::Numeric, num.map_or(0, |m| m.len));
            if d > 0 && s.get(d..d + 2) == Some(b"..".as_slice()) {
                best.consider(Rule::NumericFail, d + 2);
            }
            let re = real(s);
            best.consider(Rule::Real, re.map_or(0, |m| m.len));
            best.consider(Rule::RealFail, realfail(s));
            if d > 0 {
                best.consider(
                    Rule::IntegerJunk,
                    junk(
                        s,
                        NumMatch {
                            len: d,
                            tail: Some(0),
                        },
                    ),
                );
            }
            if let Some(m) = num {
                best.consider(Rule::NumericJunk, junk(s, m));
            }
            if let Some(m) = re {
                best.consider(Rule::RealJunk, junk(s, m));
            }
        }
        if is_ident_start(c) {
            best.consider(Rule::Identifier, 1 + count_while(s, 1, is_ident_cont));
        }
        if c != b'\n' {
            best.consider(Rule::Other, 1);
        }
        self.initial_action(best, out, vars)
    }

    fn initial_action(
        &mut self,
        best: Best,
        out: &mut Vec<u8>,
        vars: &mut dyn Variables,
    ) -> Option<LexRes> {
        let len = best.len;
        match best.rule {
            Rule::None => {
                // Unreachable: `\n` is whitespace, everything else {other}.
                self.echo(out, 1);
            }
            Rule::Whitespace => {
                // Suppress whitespace until there is data (L406-L416).
                if out.is_empty() {
                    self.advance(len);
                } else {
                    self.echo(out, len);
                }
            }
            Rule::XcStart => {
                self.xcdepth = 0;
                self.start_state = State::Xc;
                self.echo(out, 2);
            }
            Rule::XbStart => {
                self.start_state = State::Xb;
                self.echo(out, len);
            }
            Rule::XhStart => {
                self.start_state = State::Xh;
                self.echo(out, len);
            }
            Rule::XnStart | Rule::DolqFailed | Rule::XuFailed => {
                // yyless(1): eat only the first character this time
                self.echo(out, 1);
            }
            Rule::XqStart => {
                self.start_state = if self.std_strings {
                    State::Xq
                } else {
                    State::Xe
                };
                self.echo(out, len);
            }
            Rule::XeStart => {
                self.start_state = State::Xe;
                self.echo(out, len);
            }
            Rule::XusStart => {
                self.start_state = State::Xus;
                self.echo(out, len);
            }
            Rule::DolqDelim => {
                self.dolqstart = Some(self.rest()[..len].to_vec());
                self.start_state = State::Xdolq;
                self.echo(out, len);
            }
            Rule::XdStart => {
                self.start_state = State::Xd;
                self.echo(out, len);
            }
            Rule::XuiStart => {
                self.start_state = State::Xui;
                self.echo(out, len);
            }
            Rule::LParen => {
                self.paren_depth += 1;
                self.echo(out, len);
            }
            Rule::RParen => {
                if self.paren_depth > 0 {
                    self.paren_depth -= 1;
                }
                self.echo(out, len);
            }
            Rule::Semicolon => {
                self.echo(out, len);
                if self.paren_depth == 0 && self.begin_depth == 0 {
                    if is_copy_from_stdin(&self.init_idents) {
                        self.copy_stdin_count += 1;
                    }
                    self.init_idents_count = 0;
                    return Some(LexRes::Semi);
                }
            }
            Rule::BackslashSemiColon => {
                let ch = self.rest()[1];
                out.push(ch);
                self.advance(2);
                if ch == b';' && self.paren_depth == 0 && self.begin_depth == 0 {
                    if is_copy_from_stdin(&self.init_idents) {
                        self.copy_stdin_count += 1;
                    }
                    self.init_idents_count = 0;
                }
            }
            Rule::Backslash => {
                self.advance(1);
                return Some(LexRes::Backslash);
            }
            Rule::Variable => {
                let name = self.rest()[1..len].to_vec();
                match vars.get_variable(&name, Quote::Plain) {
                    Some(value) => {
                        if self.var_is_current_source(&name) {
                            // "skipping recursive expansion of variable"
                            self.recursion_warnings += 1;
                            self.echo(out, len);
                        } else {
                            self.advance(len);
                            self.push_new_buffer(value, Some(name));
                        }
                    }
                    None => self.echo(out, len),
                }
            }
            Rule::VariableLiteral => self.escape_variable(out, len, Quote::SqlLiteral, vars),
            Rule::VariableIdent => self.escape_variable(out, len, Quote::SqlIdent, vars),
            Rule::VariableTest => self.test_variable(out, len, vars),
            Rule::VariableLiteralFail
            | Rule::VariableIdentFail
            | Rule::VariableTestFail
            | Rule::VariableBraceFail => {
                // throw back everything but the colon
                self.echo(out, 1);
            }
            Rule::Operator => {
                let keep = operator_keep(&self.rest()[..len]);
                self.echo(out, keep);
            }
            Rule::NumericFail => {
                // throw back the .., and treat as integer
                self.echo(out, len - 2);
            }
            Rule::Identifier => {
                let ident = self.rest()[..len].to_vec();
                self.track_identifier(&ident);
                self.echo(out, len);
            }
            Rule::Typecast
            | Rule::DotDot
            | Rule::ColonEquals
            | Rule::EqualsGreater
            | Rule::LessEquals
            | Rule::GreaterEquals
            | Rule::LessGreater
            | Rule::NotEquals
            | Rule::SelfChar
            | Rule::Param
            | Rule::ParamJunk
            | Rule::DecInteger
            | Rule::HexInteger
            | Rule::OctInteger
            | Rule::BinInteger
            | Rule::HexFail
            | Rule::OctFail
            | Rule::BinFail
            | Rule::Numeric
            | Rule::Real
            | Rule::RealFail
            | Rule::IntegerJunk
            | Rule::NumericJunk
            | Rule::RealJunk
            | Rule::Other => self.echo(out, len),
        }
        None
    }

    /// `psqlscan_escape_variable` (psqlscan.l L1711-L1738), for `:'name'`
    /// and `:"name"`.
    pub fn escape_variable<V: Variables + ?Sized>(
        &mut self,
        out: &mut Vec<u8>,
        len: usize,
        quote: Quote,
        vars: &mut V,
    ) {
        let name = self.rest()[2..len - 1].to_vec();
        match vars.get_variable(&name, quote) {
            Some(value) => {
                out.extend_from_slice(&value);
                self.advance(len);
            }
            None => self.echo(out, len),
        }
    }

    /// `psqlscan_test_variable` (psqlscan.l L1740-L1763), for `:{?name}`.
    pub fn test_variable<V: Variables + ?Sized>(
        &mut self,
        out: &mut Vec<u8>,
        len: usize,
        vars: &mut V,
    ) {
        let name = self.rest()[3..len - 1].to_vec();
        let set = vars.is_set(&name);
        out.extend_from_slice(if set { b"TRUE" } else { b"FALSE" });
        self.advance(len);
    }

    /// `psqlscan_track_identifier` (psqlscan.l L1059-L1098).
    fn track_identifier(&mut self, identifier: &[u8]) {
        if self.paren_depth != 0 {
            return;
        }
        if self.init_idents_count == 0 {
            self.init_idents = [0; 8];
        }
        record_initial_keyword(
            identifier,
            &mut self.init_idents,
            &mut self.init_idents_count,
        );
        if is_create_routine(&self.init_idents) {
            if identifier.eq_ignore_ascii_case(b"begin") {
                self.begin_depth += 1;
            } else if identifier.eq_ignore_ascii_case(b"case") {
                // CASE also ends with END; track it only inside BEGIN
                if self.begin_depth >= 1 {
                    self.begin_depth += 1;
                }
            } else if identifier.eq_ignore_ascii_case(b"end") && self.begin_depth > 0 {
                self.begin_depth -= 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoVars;
    impl Variables for NoVars {
        fn get_variable(&mut self, _: &[u8], _: Quote) -> Option<Vec<u8>> {
            None
        }
    }

    /// Scan one line; return each piece of output and how it ended.
    fn scan_line(line: &str, std_strings: bool) -> Vec<(String, ScanResult)> {
        let mut s = Scanner::new();
        s.setup(line.as_bytes(), std_strings);
        let mut res = Vec::new();
        loop {
            let mut out = Vec::new();
            let r = s.scan(&mut out, &mut NoVars);
            res.push((String::from_utf8_lossy(&out).into_owned(), r));
            match r {
                ScanResult::Semicolon => s.reset(),
                ScanResult::Backslash => break,
                ScanResult::Incomplete | ScanResult::Eol => break,
            }
        }
        res
    }

    #[test]
    fn junk_can_start_at_an_underscore_inside_the_digits() {
        // flex matches {integer_junk} as decinteger "1" + identifier "_2$".
        assert_eq!(
            junk(
                b"1_2$;",
                NumMatch {
                    len: 3,
                    tail: Some(0)
                }
            ),
            4
        );
        assert_eq!(
            junk(
                b"1_2$$",
                NumMatch {
                    len: 3,
                    tail: Some(0)
                }
            ),
            5
        );
        assert_eq!(
            junk(
                b"12abc;",
                NumMatch {
                    len: 2,
                    tail: Some(0)
                }
            ),
            5
        );
        assert_eq!(
            junk(
                b"12;",
                NumMatch {
                    len: 2,
                    tail: Some(0)
                }
            ),
            0
        );
    }

    #[test]
    fn numbers() {
        assert_eq!(decinteger(b"1_000_", 0), 5);
        assert_eq!(decinteger(b"1__0", 0), 1);
        assert_eq!(numeric(b"1.5e").map(|m| m.len), Some(3));
        assert_eq!(numeric(b".5").map(|m| m.len), Some(2));
        assert_eq!(real(b"1.5e-3x").map(|m| m.len), Some(6));
        assert_eq!(realfail(b"1e+x"), 3);
        assert_eq!(
            prefixed_integer(b"0x_1F", b'x', |d| d.is_ascii_hexdigit()),
            5
        );
        assert_eq!(prefixed_fail(b"0x_g", b'x'), 3);
    }

    #[test]
    fn operator_trimming() {
        // psqlscan.l L813-L878 (the same logic as scan.l's operator rule)
        assert_eq!(operator_keep(b"=-"), 1);
        assert_eq!(operator_keep(b"?-"), 2);
        assert_eq!(operator_keep(b"+/*"), 1);
        assert_eq!(operator_keep(b"<--"), 1);
        assert_eq!(operator_keep(b"@-"), 2);
    }

    #[test]
    fn quote_continuation_needs_a_newline() {
        assert_eq!(quotecontinue(b"\n 'x'"), 3);
        assert_eq!(quotecontinue(b" -- c\n-- d\n'x'"), 12);
        assert_eq!(quotecontinue(b" 'x'"), 0);
        assert_eq!(quotecontinue(b"\n-- c"), 0);
    }

    #[test]
    fn semicolons_split_only_at_top_level() {
        let r = scan_line("SELECT ';' ; SELECT (1;2); x", true);
        assert_eq!(r[0], ("SELECT ';' ;".to_string(), ScanResult::Semicolon));
        assert_eq!(r[1], ("SELECT (1;2);".to_string(), ScanResult::Semicolon));
        assert_eq!(r[2], ("x".to_string(), ScanResult::Eol));
    }

    #[test]
    fn leading_whitespace_and_dash_comments_are_dropped() {
        let r = scan_line("  -- c", true);
        assert_eq!(r, vec![(String::new(), ScanResult::Incomplete)]);
        let r = scan_line("  /* c */ SELECT 1 -- d", true);
        assert_eq!(
            r,
            vec![("/* c */ SELECT 1 -- d".to_string(), ScanResult::Eol)]
        );
    }

    #[test]
    fn backslash_quote_depends_on_standard_conforming_strings() {
        let r = scan_line(r"SELECT 'a\'; b';", false);
        assert_eq!(
            r[0],
            (r"SELECT 'a\'; b';".to_string(), ScanResult::Semicolon)
        );
        let r = scan_line(r"SELECT 'a\'; b';", true);
        assert_eq!(r[0], (r"SELECT 'a\';".to_string(), ScanResult::Semicolon));
    }

    #[test]
    fn dollar_quotes_with_tags() {
        let r = scan_line("SELECT $a$ $b$ ; $a$; $1;", true);
        assert_eq!(r[0].0, "SELECT $a$ $b$ ; $a$;");
        assert_eq!(r[1].0, "$1;");
    }

    #[test]
    fn begin_atomic_bodies_count_begin_and_end() {
        let r = scan_line(
            "CREATE OR REPLACE PROCEDURE p() BEGIN ATOMIC SELECT CASE WHEN true THEN 1 END; END; SELECT 1;",
            true,
        );
        assert_eq!(
            r[0].0,
            "CREATE OR REPLACE PROCEDURE p() BEGIN ATOMIC SELECT CASE WHEN true THEN 1 END; END;"
        );
        assert_eq!(r[1].0, "SELECT 1;");
    }

    #[test]
    fn copy_from_stdin_is_counted_at_semicolons() {
        let mut s = Scanner::new();
        s.setup(b"COPY t (a) FROM STDIN \\; COPY \"x\".y FROM stdin;", true);
        let mut out = Vec::new();
        assert_eq!(s.scan(&mut out, &mut NoVars), ScanResult::Semicolon);
        assert_eq!(s.count_copy_from_stdin(), 2);
    }

    #[test]
    fn a_backslash_stops_the_lexer() {
        let r = scan_line(r"SELECT 1 \g", true);
        assert_eq!(r, vec![("SELECT 1 ".to_string(), ScanResult::Backslash)]);
        let r = scan_line(r"SELECT 1 \; SELECT 2 \: x", true);
        assert_eq!(
            r,
            vec![("SELECT 1 ; SELECT 2 : x".to_string(), ScanResult::Eol)]
        );
    }
}
