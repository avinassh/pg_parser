//! psql's variables: `src/bin/psql/variables.c`, the hooks of
//! `src/bin/psql/startup.c`, and the quoting of interpolated values
//! (`psql_get_variable`, common.c L189-L274; `PQescapeInternal`, fe-exec.c
//! L4244-L4410).

use std::collections::BTreeMap;

/// A variable's value as far as the splitter knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Value {
    Known(Vec<u8>),
    /// Set by psql from something only a real run knows: a query result
    /// (`ROW_COUNT`, `LAST_ERROR_MESSAGE`, ...), a shell command or the
    /// terminal.
    Unknown,
}

/// How psql treats a variable with hooks (`EstablishVariableSpace`,
/// startup.c L1217-L1291): the substitute hook rewrites a new value
/// (`None` for `\unset`), then the assign hook may reject it.
#[derive(Clone, Copy)]
enum Hook {
    /// `bool_substitute_hook` (startup.c L862-L877): `\unset` gives `off`,
    /// an empty value `on`; then `ParseVariableBool`, or the one extra
    /// word that `echo_hidden_hook` (`noexec`, L1017-L1036) and
    /// `on_error_rollback_hook` (`interactive`, L1038-L1057) accept.
    Bool(Option<&'static str>),
    /// An integer (`ParseVariableNum`, variables.c L157-L182), `default`
    /// when unset (FETCH_COUNT, HISTSIZE: startup.c L909-L945).
    Int(&'static str),
    /// IGNOREEOF (startup.c L962-L987): `0` when unset, `10` when not an
    /// integer.
    IgnoreEof,
    /// One of `words`, ignoring case, `default` when unset (ECHO,
    /// COMP_KEYWORD_CASE, HISTCONTROL, VERBOSITY, SHOW_CONTEXT).
    Enum(&'static str, &'static [&'static str]),
    /// WATCH_INTERVAL (startup.c L947-L960): a number from 0 to
    /// `DEFAULT_WATCH_INTERVAL_MAX`, `DEFAULT_WATCH_INTERVAL` when unset
    /// (settings.h L30-L35).
    WatchInterval,
    /// An assign hook only (PROMPT1-3, HISTFILE): any value.
    Plain,
}

fn hook(name: &[u8]) -> Option<Hook> {
    Some(match name {
        b"AUTOCOMMIT"
        | b"ON_ERROR_STOP"
        | b"QUIET"
        | b"SINGLELINE"
        | b"SINGLESTEP"
        | b"SHOW_ALL_RESULTS"
        | b"HIDE_TOAST_COMPRESSION"
        | b"HIDE_TABLEAM" => Hook::Bool(None),
        b"ECHO_HIDDEN" => Hook::Bool(Some("noexec")),
        b"ON_ERROR_ROLLBACK" => Hook::Bool(Some("interactive")),
        b"FETCH_COUNT" => Hook::Int("0"),
        b"HISTSIZE" => Hook::Int("500"),
        b"IGNOREEOF" => Hook::IgnoreEof,
        b"ECHO" => Hook::Enum("none", &["queries", "errors", "all", "none"]),
        b"COMP_KEYWORD_CASE" => Hook::Enum(
            "preserve-upper",
            &["preserve-upper", "preserve-lower", "upper", "lower"],
        ),
        b"HISTCONTROL" => Hook::Enum("none", &["ignorespace", "ignoredups", "ignoreboth", "none"]),
        b"VERBOSITY" => Hook::Enum("default", &["default", "verbose", "terse", "sqlstate"]),
        b"SHOW_CONTEXT" => Hook::Enum("errors", &["never", "errors", "always"]),
        b"WATCH_INTERVAL" => Hook::WatchInterval,
        b"PROMPT1" | b"PROMPT2" | b"PROMPT3" | b"HISTFILE" => Hook::Plain,
        _ => return None,
    })
}

/// The hooked variables, in the order startup.c L1222-L1290 registers
/// them.
const HOOKED: &[&str] = &[
    "AUTOCOMMIT",
    "ON_ERROR_STOP",
    "QUIET",
    "SINGLELINE",
    "SINGLESTEP",
    "FETCH_COUNT",
    "HISTFILE",
    "HISTSIZE",
    "IGNOREEOF",
    "ECHO",
    "ECHO_HIDDEN",
    "ON_ERROR_ROLLBACK",
    "COMP_KEYWORD_CASE",
    "HISTCONTROL",
    "PROMPT1",
    "PROMPT2",
    "PROMPT3",
    "VERBOSITY",
    "SHOW_ALL_RESULTS",
    "SHOW_CONTEXT",
    "HIDE_TOAST_COMPRESSION",
    "HIDE_TABLEAM",
    "WATCH_INTERVAL",
];

/// C's `isspace` in the C locale.
pub(crate) fn is_c_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

/// `strtol(value, &end, base)` with the checks its callers make: the
/// whole string is a number that fits in an `int`. Base 0 also reads `0x`
/// (hexadecimal) and a leading `0` (octal).
pub(crate) fn parse_c_int(value: &[u8], base: u32) -> Option<i32> {
    let mut i = value.iter().take_while(|&&c| is_c_space(c)).count();
    let negative = match value.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    let mut radix = if base == 0 { 10 } else { base };
    let hex_prefix = value.get(i) == Some(&b'0') && matches!(value.get(i + 1), Some(b'x' | b'X'));
    if (base == 0 || base == 16)
        && hex_prefix
        && value.get(i + 2).is_some_and(|c| c.is_ascii_hexdigit())
    {
        i += 2;
        radix = 16;
    } else if base == 0 && value.get(i) == Some(&b'0') {
        radix = 8;
    }
    let digits = value.get(i..).unwrap_or(&[]);
    if digits.is_empty() {
        return None;
    }
    let mut n: i64 = 0;
    for &c in digits {
        let d = char::from(c).to_digit(radix)?;
        n = n.checked_mul(i64::from(radix))?.checked_add(i64::from(d))?;
        if n > i64::from(i32::MAX) + 1 {
            return None;
        }
    }
    i32::try_from(if negative { -n } else { n }).ok()
}

/// `strtod(value, &end)` with the checks psql makes: the whole string is a
/// number, `errno` is not `ERANGE`, and it is between `min` and `max`. The
/// number is out of range if it is not 0 and too large for a `double`, or
/// too small for a normal one. (glibc takes one of the latter too, if the
/// `double` holds it exactly.)
pub(crate) fn parse_c_double(value: &[u8], min: f64, max: f64) -> Option<f64> {
    let spaces = value.iter().take_while(|&&c| is_c_space(c)).count();
    let text = std::str::from_utf8(&value[spaces..]).ok()?;
    let text = text.to_ascii_lowercase();
    let number = text.strip_prefix(['-', '+']).unwrap_or(&text);
    let v = if let Some(hex) = number.strip_prefix("0x") {
        parse_hex_double(hex)?
    } else if number.starts_with("nan(") && number.ends_with(')') {
        let chars = &number.as_bytes()[4..number.len() - 1];
        let ok = |c: &u8| c.is_ascii_alphanumeric() || *c == b'_';
        chars.iter().all(ok).then_some(f64::NAN)?
    } else {
        if number.starts_with(['-', '+']) {
            // a second sign, which Rust would take
            return None;
        }
        let v: f64 = number.parse().ok()?;
        // so has 0, and so have inf and nan
        let no_digit = |s: &str| !s.contains(|c| matches!(c, '1'..='9'));
        (v.is_normal() || number.split('e').next().is_some_and(no_digit)).then_some(v)?
    };
    let v = if text.starts_with('-') { -v } else { v };
    // a NaN passes, as in C
    (!(v < min || v > max)).then_some(v)
}

/// What `strtod` reads after `0x`: hexadecimal digits with a point among
/// them, then `p` and a power of two. `None` if it is out of range, too.
fn parse_hex_double(hex: &str) -> Option<f64> {
    let (mantissa, mut exponent) = match hex.split_once('p') {
        None => (hex, 0),
        Some((mantissa, power)) => {
            let digits = power.strip_prefix(['-', '+']).unwrap_or(power);
            if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let n = digits.parse().unwrap_or(1i64 << 60);
            (mantissa, if power.starts_with('-') { -n } else { n })
        }
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    // the number is m * 2^exponent
    let mut m = 0u64;
    for (i, c) in whole.chars().chain(fraction.chars()).enumerate() {
        let digit = u64::from(c.to_digit(16)?);
        if i >= whole.len() {
            exponent -= 4;
        }
        if m >> 60 == 0 {
            m = m << 4 | digit;
        } else {
            // past a double's precision, only whether it is 0 matters
            m |= u64::from(digit != 0);
            exponent += 4;
        }
    }
    if m == 0 {
        return Some(0.0);
    }
    // in two steps, as 2^exponent alone may be out of range
    let half = i32::try_from(exponent / 2).ok()?;
    let rest = i32::try_from(exponent - exponent / 2).ok()?;
    let v = m as f64 * 2f64.powi(half) * 2f64.powi(rest);
    v.is_normal().then_some(v)
}

/// A hooked variable's substitute hook, then its assign hook: the value
/// psql stores, or `None` if the assign hook rejects it.
fn substitute_and_assign(hook: Hook, value: Option<Vec<u8>>) -> Option<Vec<u8>> {
    let or = |v: Option<Vec<u8>>, d: &str| v.unwrap_or_else(|| d.as_bytes().to_vec());
    match hook {
        Hook::Bool(extra) => {
            let v = match value {
                None => b"off".to_vec(),
                Some(v) if v.is_empty() => b"on".to_vec(),
                Some(v) => v,
            };
            let ok = extra.is_some_and(|w| v.eq_ignore_ascii_case(w.as_bytes()))
                || parse_variable_bool(&v).is_some();
            ok.then_some(v)
        }
        Hook::Int(default) => {
            let v = or(value, default);
            parse_c_int(&v, 0).map(|_| v)
        }
        Hook::IgnoreEof => Some(match value {
            None => b"0".to_vec(),
            Some(v) if parse_c_int(&v, 0).is_none() => b"10".to_vec(),
            Some(v) => v,
        }),
        Hook::Enum(default, words) => {
            let v = or(value, default);
            words
                .iter()
                .any(|w| v.eq_ignore_ascii_case(w.as_bytes()))
                .then_some(v)
        }
        Hook::WatchInterval => {
            let v = or(value, "2");
            // ParseVariableDouble rejects the empty string itself
            (!v.is_empty() && parse_c_double(&v, 0.0, 1_000_000.0).is_some()).then_some(v)
        }
        Hook::Plain => value,
    }
}

/// `valid_variable_name` (variables.c L23-L43).
pub(crate) fn valid_variable_name(name: &[u8]) -> bool {
    !name.is_empty()
        && name
            .iter()
            .all(|&c| c >= 0x80 || c.is_ascii_alphanumeric() || c == b'_')
}

/// `ParseVariableBool` (variables.c L108-L146): true, false, yes, no,
/// on, off, 1, 0, or a unique prefix of one of them.
pub(crate) fn parse_variable_bool(value: &[u8]) -> Option<bool> {
    let len = value.len();
    // pg_strncasecmp(value, word, n) == 0, on NUL-terminated strings
    let ncase = |word: &[u8], n: usize| {
        for i in 0..n {
            let a = value.get(i).copied().unwrap_or(0);
            let b = word.get(i).copied().unwrap_or(0);
            if !a.eq_ignore_ascii_case(&b) {
                return false;
            }
            if a == 0 {
                return true;
            }
        }
        true
    };
    if len > 0 && ncase(b"true", len) {
        Some(true)
    } else if len > 0 && ncase(b"false", len) {
        Some(false)
    } else if len > 0 && ncase(b"yes", len) {
        Some(true)
    } else if len > 0 && ncase(b"no", len) {
        Some(false)
    } else if ncase(b"on", len.max(2)) {
        // 'o' is not unique enough
        Some(true)
    } else if ncase(b"off", len.max(2)) {
        Some(false)
    } else if value == b"1" {
        Some(true)
    } else if value == b"0" {
        Some(false)
    } else {
        None
    }
}

/// A name's value (`None` once deleted) and when it last changed.
#[derive(Clone, Debug)]
struct Entry {
    value: Option<Value>,
    changed: u64,
}

/// `VariableSpace` (variables.c), ordered by name as psql keeps it. It
/// also counts changes, deletions included, so that the main loop can
/// tell whether a `\gset` ran after a name last changed.
#[derive(Clone, Debug, Default)]
pub(crate) struct VarSpace {
    vars: BTreeMap<Vec<u8>, Entry>,
    clock: u64,
}

impl VarSpace {
    pub fn get(&self, name: &[u8]) -> Option<&Value> {
        self.vars.get(name).and_then(|e| e.value.as_ref())
    }

    /// The change count when `name` was last set or deleted (0 if never).
    pub fn changed_at(&self, name: &[u8]) -> u64 {
        self.vars.get(name).map_or(0, |e| e.changed)
    }

    /// The number of changes so far.
    pub fn clock(&self) -> u64 {
        self.clock
    }

    /// `SetVariable` (variables.c L281-L366), with `value = None` meaning
    /// `\unset`. Returns `false` where psql reports an error and keeps the
    /// old value.
    pub fn set(&mut self, name: &[u8], value: Option<Value>) -> bool {
        if !valid_variable_name(name) {
            // Deletion of non-existent variable is not an error
            return value.is_none();
        }
        let new = match (hook(name), value) {
            (_, Some(Value::Unknown)) => Some(Value::Unknown),
            (None | Some(Hook::Plain), v) => v,
            (Some(h), v) => {
                let v = match v {
                    Some(Value::Known(v)) => Some(v),
                    _ => None,
                };
                match substitute_and_assign(h, v) {
                    Some(v) => Some(Value::Known(v)),
                    None => return false,
                }
            }
        };
        self.clock += 1;
        self.vars.insert(
            name.to_vec(),
            Entry {
                value: new,
                changed: self.clock,
            },
        );
        true
    }

    /// The variables whose values are known, in name order.
    pub fn known(&self) -> impl Iterator<Item = (&[u8], &[u8])> {
        self.vars.iter().filter_map(|(k, e)| match &e.value {
            Some(Value::Known(v)) => Some((k.as_slice(), v.as_slice())),
            _ => None,
        })
    }

    /// A boolean variable's value, `None` if the splitter cannot tell.
    pub fn bool_value(&self, name: &str) -> Option<bool> {
        match self.get(name.as_bytes()) {
            Some(Value::Known(v)) => parse_variable_bool(v),
            _ => None,
        }
    }
}

/// The variables psql sets before it reads a script: the defaults that
/// registering each hook leaves (startup.c L1217-L1291), then those of
/// startup.c L192-L211.
pub(crate) fn startup_variables(space: &mut VarSpace, version: &PsqlVersion) {
    let known = |s: &str| Some(Value::Known(s.as_bytes().to_vec()));
    // SetVariableHooks runs each substitute hook on the unset value
    for name in HOOKED {
        space.set(name.as_bytes(), None);
    }
    space.set(b"VERSION", known(&version.version));
    space.set(b"VERSION_NAME", known(&version.version_name));
    space.set(b"VERSION_NUM", known(&version.version_num));
    space.set(b"LAST_ERROR_MESSAGE", known(""));
    space.set(b"LAST_ERROR_SQLSTATE", known("00000"));
    space.set(b"AUTOCOMMIT", known("on"));
    space.set(b"PROMPT1", known("%/%R%x%# "));
    space.set(b"PROMPT2", known("%/%R%x%# "));
    space.set(b"PROMPT3", known(">> "));
    space.set(b"SHOW_ALL_RESULTS", known("on"));
    space.set(b"PIPELINE_SYNC_COUNT", known("0"));
    space.set(b"PIPELINE_COMMAND_COUNT", known("0"));
    space.set(b"PIPELINE_RESULT_COUNT", known("0"));
}

/// The psql build whose variables `VERSION`, `VERSION_NAME` and
/// `VERSION_NUM` a script can read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PsqlVersion {
    /// `PG_VERSION_STR`, which names the compiler and platform.
    pub version: String,
    /// `PG_VERSION`, such as `18.7`.
    pub version_name: String,
    /// `PG_VERSION_NUM`, such as `180007`.
    pub version_num: String,
}

/// `PQescapeLiteral` and `PQescapeIdentifier` (`PQescapeInternal`,
/// fe-exec.c L4244-L4410) for a UTF-8 or single-byte client encoding.
/// `None` where libpq fails: invalid UTF-8.
pub(crate) fn escape_internal(value: &[u8], as_ident: bool, utf8: bool) -> Option<Vec<u8>> {
    if utf8 && std::str::from_utf8(value).is_err() {
        return None;
    }
    let quote = if as_ident { b'"' } else { b'\'' };
    let backslashes = value.iter().filter(|&&c| c == b'\\').count();
    let mut out = Vec::with_capacity(value.len() + 4);
    if !as_ident && backslashes > 0 {
        out.extend_from_slice(b" E");
    }
    out.push(quote);
    for &c in value {
        if c == quote || (!as_ident && c == b'\\') {
            out.push(c);
        }
        out.push(c);
    }
    out.push(quote);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_variable_bool_accepts_unique_prefixes() {
        for (v, want) in [
            ("t", Some(true)),
            ("TRUE", Some(true)),
            ("tr", Some(true)),
            ("truex", None),
            ("f", Some(false)),
            ("y", Some(true)),
            ("n", Some(false)),
            ("on", Some(true)),
            ("o", None),
            ("of", Some(false)),
            ("OFF", Some(false)),
            ("offf", None),
            ("1", Some(true)),
            ("0", Some(false)),
            ("", None),
            (":skip_test", None),
        ] {
            assert_eq!(parse_variable_bool(v.as_bytes()), want, "{v}");
        }
    }

    #[test]
    fn bool_hooks_substitute_and_validate() {
        let mut s = VarSpace::default();
        assert!(s.set(b"SINGLELINE", Some(Value::Known(Vec::new()))));
        assert_eq!(s.bool_value("SINGLELINE"), Some(true));
        assert!(!s.set(b"SINGLELINE", Some(Value::Known(b"foo".to_vec()))));
        assert_eq!(s.bool_value("SINGLELINE"), Some(true));
        assert!(s.set(b"SINGLELINE", None));
        assert_eq!(s.get(b"SINGLELINE"), Some(&Value::Known(b"off".to_vec())));
        assert!(!s.set(b"bad name", Some(Value::Known(Vec::new()))));
        assert!(s.set(b"bad name", None));
    }

    #[test]
    fn other_hooks() {
        // psql.sql L14-L22 echo off, on, on, off (expected/psql.out)
        let mut s = VarSpace::default();
        startup_variables(
            &mut s,
            &PsqlVersion {
                version: String::new(),
                version_name: String::new(),
                version_num: String::new(),
            },
        );
        let k = |v: &str| Some(Value::Known(v.as_bytes().to_vec()));
        assert_eq!(s.get(b"ON_ERROR_ROLLBACK").cloned(), k("off"));
        assert!(s.set(b"ON_ERROR_ROLLBACK", k("")));
        assert_eq!(s.get(b"ON_ERROR_ROLLBACK").cloned(), k("on"));
        assert!(!s.set(b"ON_ERROR_ROLLBACK", k("foo")));
        assert_eq!(s.get(b"ON_ERROR_ROLLBACK").cloned(), k("on"));
        assert!(s.set(b"ON_ERROR_ROLLBACK", k("interactive")));
        assert!(s.set(b"ON_ERROR_ROLLBACK", None));
        assert_eq!(s.get(b"ON_ERROR_ROLLBACK").cloned(), k("off"));
        assert!(!s.set(b"FETCH_COUNT", k("x")));
        assert!(s.set(b"FETCH_COUNT", k("0x10")));
        assert!(s.set(b"FETCH_COUNT", None));
        assert_eq!(s.get(b"FETCH_COUNT").cloned(), k("0"));
        assert!(s.set(b"IGNOREEOF", k("x")));
        assert_eq!(s.get(b"IGNOREEOF").cloned(), k("10"));
        assert!(s.set(b"ECHO", k("ALL")));
        assert!(!s.set(b"ECHO", k("some")));
        assert!(!s.set(b"WATCH_INTERVAL", k("")));
        assert!(!s.set(b"WATCH_INTERVAL", k("-1")));
        assert!(s.set(b"WATCH_INTERVAL", k(" 0.5")));
        assert!(s.set(b"PROMPT1", None));
        assert_eq!(s.get(b"PROMPT1"), None);
        assert_eq!(s.get(b"AUTOCOMMIT").cloned(), k("on"));
        assert_eq!(s.get(b"HISTSIZE").cloned(), k("500"));
    }

    #[test]
    fn c_numbers() {
        assert_eq!(parse_c_int(b" 42", 0), Some(42));
        assert_eq!(parse_c_int(b"010", 0), Some(8));
        assert_eq!(parse_c_int(b"0x1f", 0), Some(31));
        assert_eq!(parse_c_int(b"-7", 10), Some(-7));
        assert_eq!(parse_c_int(b"2147483648", 10), None);
        assert_eq!(parse_c_int(b"-2147483648", 10), Some(i32::MIN));
        assert_eq!(parse_c_int(b"", 10), None);
        assert_eq!(parse_c_int(b"1x", 10), None);
        assert_eq!(parse_c_double(b"1e999", 0.0, f64::INFINITY), None);
        assert_eq!(parse_c_double(b"2.5", 0.0, 10.0), Some(2.5));
        // as glibc's strtod gives them
        let strtod = |s: &str| parse_c_double(s.as_bytes(), f64::NEG_INFINITY, f64::INFINITY);
        for (text, value) in [
            ("0x10", 16.0),
            (" -0X1.8p1", -3.0),
            ("0x.8", 0.5),
            ("0x0p-99999999999999999999", 0.0),
            ("0x1.fffffffffffffp1023", f64::MAX),
            ("0x1p-1022", f64::MIN_POSITIVE),
            ("0x123456789abcdef01", 20_988_295_479_420_645_121.0),
            ("0e-400", 0.0),
            ("+inf", f64::INFINITY),
        ] {
            assert_eq!(strtod(text), Some(value), "{text}");
        }
        assert!(strtod("nan").is_some_and(f64::is_nan) && strtod("-NAN(1)").is_some());
        for text in [
            "1e-400",
            "0x1p1024",
            "0x1p-1080",
            "0x",
            "0x.p1",
            "0x1p",
            "0x1.8.1",
            "+-1",
            "nan(-)",
            "infinit",
            "1 ",
            "",
        ] {
            assert_eq!(strtod(text), None, "{text}");
        }
    }

    #[test]
    fn escaping() {
        assert_eq!(
            escape_internal(b"it's", false, true).unwrap(),
            b"'it''s'".to_vec()
        );
        assert_eq!(
            escape_internal(br"a\b", false, true).unwrap(),
            br" E'a\\b'".to_vec()
        );
        assert_eq!(
            escape_internal(br#"a"b\"#, true, true).unwrap(),
            br#""a""b\""#.to_vec()
        );
        assert_eq!(escape_internal(b"\xff", false, true), None);
    }
}
