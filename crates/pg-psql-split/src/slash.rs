//! psql's backslash-command lexer: a port of `src/bin/psql/psqlscanslash.l`.
//!
//! After the SQL lexer stops at a backslash, psql lexes the command name
//! and then each argument the command asks for, with the same buffer stack
//! (a backslash inside an interpolated variable value starts a command
//! too). What matters for splitting is where an argument ends and how
//! much of the line each kind of argument consumes:
//!
//! * `OT_NORMAL` (and `OT_SQLID`, `OT_SQLIDHACK`, which differ only in the
//!   value returned) stops at unquoted whitespace or a backslash;
//! * `OT_FILEPIPE` is the same, except that an argument starting with `|`
//!   takes the rest of the line;
//! * `OT_WHOLE_LINE` takes the rest of the line, backslashes included.
//!
//! Backticks are not run. psql runs them as shell commands only in an
//! active `\if` branch (psqlscanslash.l L361-L367); here they are replaced
//! by nothing, and the caller records [`crate::Unmodeled::Backtick`].

use crate::scan::{Quote, Scanner, Variables, is_space, is_variable_char};

/// `enum slash_option_type` (psqlscanslash.h L15-L22).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OptionType {
    Normal,
    SqlId,
    SqlIdHack,
    FilePipe,
    WholeLine,
}

/// The states of psqlscanslash.l (L93-L98) that lex arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArgState {
    ArgStart,
    Arg,
    Quote,
    Backquote,
    Dquote,
    WholeLine,
}

/// One argument as `psql_scan_slash_option` returns it, with the last
/// quote character used (its `quote` out-parameter, 0 for none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SlashOption {
    pub value: Vec<u8>,
    pub quote: u8,
}

/// What the slash lexer needs besides the scanner: variable lookup and
/// whether a backtick would run.
pub(crate) trait SlashContext: Variables {
    /// `conditional_active` of the passthrough stack.
    fn active(&self) -> bool;
    /// A backtick command psql would run (not run here).
    fn backtick(&mut self, command: &[u8]);
}

fn other(c: u8) -> bool {
    c != b'\n'
}

/// `psql_scan_slash_command` (psqlscanslash.l L479-L528): the command name
/// ends at whitespace or a backslash.
pub(crate) fn scan_slash_command(sc: &mut Scanner) -> Vec<u8> {
    let mut name = Vec::new();
    while !sc.at_eof() {
        let s = sc.rest();
        let c = s[0];
        if is_space(c) || c == b'\\' {
            break;
        }
        name.push(c);
        sc.advance(1);
    }
    sc.start_state = crate::scan::State::Initial;
    name
}

/// `psql_scan_slash_command_end` (psqlscanslash.l L699-L727): eat a
/// trailing `\\`, but nothing else.
pub(crate) fn scan_slash_command_end(sc: &mut Scanner) {
    if !sc.at_eof() && sc.rest().starts_with(b"\\\\") {
        sc.advance(2);
    }
    sc.start_state = crate::scan::State::Initial;
}

/// `psql_scan_slash_option` (psqlscanslash.l L550-L694): the next argument,
/// or `None` at the end of the command (or after an unterminated quote).
pub(crate) fn scan_slash_option(
    sc: &mut Scanner,
    otype: OptionType,
    semicolon: bool,
    cx: &mut dyn SlashContext,
) -> Option<SlashOption> {
    let mut out: Vec<u8> = Vec::new();
    let mut quote: u8 = 0;
    let mut unquoted_option_chars: i64 = 0;
    let mut backtick_start_offset = 0usize;
    let mut state = if otype == OptionType::WholeLine {
        ArgState::WholeLine
    } else {
        ArgState::ArgStart
    };
    loop {
        if sc.at_eof() {
            break;
        }
        let s = sc.rest();
        let c = s[0];
        let c1 = s.get(1).copied();
        match state {
            ArgState::ArgStart => {
                if is_space(c) {
                    let n = s.iter().take_while(|&&b| is_space(b)).count();
                    sc.advance(n);
                } else if c == b'|' && otype == OptionType::FilePipe {
                    out.push(c);
                    sc.advance(1);
                    state = ArgState::WholeLine;
                } else {
                    state = ArgState::Arg;
                }
            }
            ArgState::Arg => {
                if is_space(c) || c == b'\\' {
                    break;
                }
                match c {
                    b'\'' => {
                        quote = b'\'';
                        unquoted_option_chars = 0;
                        state = ArgState::Quote;
                        sc.advance(1);
                    }
                    b'`' => {
                        backtick_start_offset = out.len();
                        quote = b'`';
                        unquoted_option_chars = 0;
                        state = ArgState::Backquote;
                        sc.advance(1);
                    }
                    b'"' => {
                        out.push(c);
                        quote = b'"';
                        unquoted_option_chars = 0;
                        state = ArgState::Dquote;
                        sc.advance(1);
                    }
                    b':' => {
                        let n = s[1..].iter().take_while(|&&b| is_variable_char(b)).count();
                        let closed = |q: u8| {
                            let m = s.get(2..).map_or(0, |t| {
                                t.iter().take_while(|&&b| is_variable_char(b)).count()
                            });
                            (m > 0 && s.get(2 + m) == Some(&q)).then_some(3 + m)
                        };
                        if n > 0 {
                            // :{variable_char}+ (L230-L265)
                            let name = s[1..1 + n].to_vec();
                            match cx.get_variable(&name, Quote::Plain) {
                                Some(value) => out.extend_from_slice(&value),
                                None => out.extend_from_slice(&s[..1 + n]),
                            }
                            quote = b':';
                            unquoted_option_chars = 0;
                            sc.advance(1 + n);
                        } else if let (Some(b'\''), Some(len)) = (c1, closed(b'\'')) {
                            sc.escape_variable(&mut out, len, Quote::SqlLiteral, cx);
                            quote = b':';
                            unquoted_option_chars = 0;
                        } else if let (Some(b'"'), Some(len)) = (c1, closed(b'"')) {
                            sc.escape_variable(&mut out, len, Quote::SqlIdent, cx);
                            quote = b':';
                            unquoted_option_chars = 0;
                        } else if c1 == Some(b'{') && s.get(2) == Some(&b'?') && {
                            let m = s.get(3..).map_or(0, |t| {
                                t.iter().take_while(|&&b| is_variable_char(b)).count()
                            });
                            m > 0 && s.get(3 + m) == Some(&b'}')
                        } {
                            let m = s[3..].iter().take_while(|&&b| is_variable_char(b)).count();
                            sc.test_variable(&mut out, 4 + m, cx);
                        } else {
                            // the fallback rules and {other}: echo the colon
                            unquoted_option_chars += 1;
                            out.push(c);
                            sc.advance(1);
                        }
                    }
                    _ => {
                        // {other}: `.` never sees `\n` here, {space} took it
                        unquoted_option_chars += 1;
                        out.push(c);
                        sc.advance(1);
                    }
                }
            }
            ArgState::Quote => {
                // psqlscanslash.l L321-L353
                match (c, c1) {
                    (b'\'', Some(b'\'')) => {
                        out.push(b'\'');
                        sc.advance(2);
                    }
                    (b'\'', _) => {
                        state = ArgState::Arg;
                        sc.advance(1);
                    }
                    (b'\\', Some(d)) => {
                        let simple = match d {
                            b'n' => Some(b'\n'),
                            b't' => Some(b'\t'),
                            b'b' => Some(0x08),
                            b'r' => Some(b'\r'),
                            b'f' => Some(0x0c),
                            _ => None,
                        };
                        if let Some(ch) = simple {
                            out.push(ch);
                            sc.advance(2);
                        } else if (b'0'..=b'7').contains(&d) {
                            // {xeoctesc}: [\\][0-7]{1,3}
                            let n = s[1..]
                                .iter()
                                .take(3)
                                .take_while(|b| (b'0'..=b'7').contains(b))
                                .count();
                            let v = s[1..1 + n]
                                .iter()
                                .fold(0u32, |a, &b| a * 8 + u32::from(b - b'0'));
                            out.push((v & 0xff) as u8);
                            sc.advance(1 + n);
                        } else if d == b'x' && s.get(2).is_some_and(|b| b.is_ascii_hexdigit()) {
                            // {xehexesc}: [\\]x[0-9A-Fa-f]{1,2}
                            let n = s[2..]
                                .iter()
                                .take(2)
                                .take_while(|b| b.is_ascii_hexdigit())
                                .count();
                            let v = s[2..2 + n]
                                .iter()
                                .fold(0u32, |a, &b| a * 16 + u32::from(hex_value(b)));
                            out.push((v & 0xff) as u8);
                            sc.advance(2 + n);
                        } else if other(d) {
                            // "\\". : the next character, literally
                            out.push(d);
                            sc.advance(2);
                        } else {
                            out.push(c);
                            sc.advance(1);
                        }
                    }
                    _ => {
                        out.push(c);
                        sc.advance(1);
                    }
                }
            }
            ArgState::Backquote => {
                // psqlscanslash.l L355-L409
                if c == b'`' {
                    if cx.active() {
                        let command = out.get(backtick_start_offset..).unwrap_or(&[]).to_vec();
                        cx.backtick(&command);
                        out.truncate(backtick_start_offset);
                    }
                    state = ArgState::Arg;
                    sc.advance(1);
                } else if c == b':' {
                    let n = s[1..].iter().take_while(|&&b| is_variable_char(b)).count();
                    if n > 0 {
                        let name = s[1..1 + n].to_vec();
                        match cx.get_variable(&name, Quote::Plain) {
                            Some(value) => out.extend_from_slice(&value),
                            None => out.extend_from_slice(&s[..1 + n]),
                        }
                        sc.advance(1 + n);
                    } else if c1 == Some(b'\'') {
                        let m = s[2..].iter().take_while(|&&b| is_variable_char(b)).count();
                        if m > 0 && s.get(2 + m) == Some(&b'\'') {
                            sc.escape_variable(&mut out, 3 + m, Quote::ShellArg, cx);
                        } else {
                            out.push(c);
                            sc.advance(1);
                        }
                    } else {
                        out.push(c);
                        sc.advance(1);
                    }
                } else {
                    out.push(c);
                    sc.advance(1);
                }
            }
            ArgState::Dquote => {
                out.push(c);
                sc.advance(1);
                if c == b'"' {
                    state = ArgState::Arg;
                }
            }
            ArgState::WholeLine => {
                if is_space(c) {
                    let n = s.iter().take_while(|&&b| is_space(b)).count();
                    if !out.is_empty() {
                        out.extend_from_slice(&s[..n]);
                    }
                    sc.advance(n);
                } else {
                    out.push(c);
                    sc.advance(1);
                }
            }
        }
    }
    sc.start_state = crate::scan::State::Initial;

    match state {
        ArgState::ArgStart => {}
        ArgState::Arg => {
            if semicolon {
                while unquoted_option_chars > 0 && out.last() == Some(&b';') {
                    unquoted_option_chars -= 1;
                    out.pop();
                }
            }
            if otype == OptionType::SqlId || otype == OptionType::SqlIdHack {
                out = dequote_downcase_identifier(&out, otype != OptionType::SqlIdHack);
            }
        }
        ArgState::Quote | ArgState::Backquote | ArgState::Dquote => {
            // "unterminated quoted string"
            return None;
        }
        ArgState::WholeLine => {
            if semicolon {
                while out
                    .last()
                    .is_some_and(|&c| c == b';' || (c.is_ascii() && is_c_space(c)))
                {
                    out.pop();
                }
            }
        }
    }
    if out.is_empty() && quote == 0 {
        return None;
    }
    // The caller gets a C string (psqlscanslash.l L692-L693), which a NUL
    // written as '\0' or '\x00' ends.
    if let Some(nul) = out.iter().position(|&c| c == 0) {
        out.truncate(nul);
    }
    Some(SlashOption { value: out, quote })
}

fn hex_value(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => 0,
    }
}

/// C's `isspace` in the C locale.
fn is_c_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

/// `dequote_downcase_identifier` (psqlscanslash.l L804-L832), for a safe
/// encoding, where every byte of a multibyte character is non-ASCII.
pub(crate) fn dequote_downcase_identifier(s: &[u8], downcase: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut inquotes = false;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c == b'"' {
            if inquotes && s.get(i + 1) == Some(&b'"') {
                // keep the first quote, remove the second
                out.push(b'"');
                i += 2;
                continue;
            }
            inquotes = !inquotes;
            i += 1;
        } else {
            out.push(if downcase && !inquotes {
                c.to_ascii_lowercase()
            } else {
                c
            });
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Cx;
    impl Variables for Cx {
        fn get_variable(&mut self, name: &[u8], _: Quote) -> Option<Vec<u8>> {
            (name == b"v").then(|| b"VALUE".to_vec())
        }
    }
    impl SlashContext for Cx {
        fn active(&self) -> bool {
            true
        }
        fn backtick(&mut self, _: &[u8]) {}
    }

    fn options(line: &str, otype: OptionType) -> (String, Vec<String>, String) {
        let mut sc = Scanner::new();
        sc.setup(line.as_bytes(), true);
        // the SQL lexer has eaten the backslash
        sc.advance(1);
        let name = String::from_utf8(scan_slash_command(&mut sc)).unwrap();
        let mut args = Vec::new();
        while let Some(o) = scan_slash_option(&mut sc, otype, false, &mut Cx) {
            args.push(String::from_utf8_lossy(&o.value).into_owned());
            if otype == OptionType::WholeLine {
                break;
            }
        }
        scan_slash_command_end(&mut sc);
        (name, args, String::from_utf8_lossy(sc.rest()).into_owned())
    }

    #[test]
    fn arguments_stop_at_whitespace_and_backslashes() {
        let (n, a, rest) = options(r"\set x 'a b'c:v \\ SELECT 1", OptionType::Normal);
        assert_eq!(n, "set");
        assert_eq!(a, vec!["x", "a bcVALUE"]);
        assert_eq!(rest, " SELECT 1");
        let (_, a, rest) = options(r"\echo a\g", OptionType::Normal);
        assert_eq!(a, vec!["a"]);
        assert_eq!(rest, r"\g");
    }

    #[test]
    fn whole_line_takes_backslashes_too() {
        let (_, a, rest) = options(r"\copy t from stdin \\ x", OptionType::WholeLine);
        assert_eq!(a, vec![r"t from stdin \\ x"]);
        assert_eq!(rest, "");
    }

    #[test]
    fn a_pipe_takes_the_rest_of_the_line() {
        let (_, a, _) = options(r"\g |cat \g", OptionType::FilePipe);
        assert_eq!(a, vec![r"|cat \g"]);
    }

    #[test]
    fn quote_escapes() {
        let (_, a, _) = options(r"\echo 'a\tb\x41\101\q'''", OptionType::Normal);
        assert_eq!(a, vec!["a\tbAAq'"]);
    }

    #[test]
    fn unterminated_quotes_eat_the_line() {
        let (_, a, rest) = options(r"\echo 'abc \g", OptionType::Normal);
        assert!(a.is_empty());
        assert_eq!(rest, "");
    }

    #[test]
    fn identifiers_are_dequoted_and_downcased() {
        assert_eq!(
            dequote_downcase_identifier(br#"FOO"BAR""x"BAZ"#, true),
            br#"fooBAR"xbaz"#.to_vec()
        );
        assert_eq!(dequote_downcase_identifier(b"Foo", false), b"Foo".to_vec());
    }
}
