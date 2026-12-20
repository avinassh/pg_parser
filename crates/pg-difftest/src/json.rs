//! JSON, for the JSON-lines files `corpus` and `baseline` write and read.
//!
//! The workspace takes no dependencies (decision D10), so this is a small
//! reader and writer of RFC 8259 JSON instead of serde. Both walk nested
//! values with an explicit stack, never by recursion (AGENT.md rule 5),
//! since a file read back may be deeper than anything written here.
//!
//! Numbers keep the text they were written with; [`Value::as_i64`] reads
//! the integers these files hold. Object members keep their order, which
//! is also the order they are written in, so a record's line is
//! deterministic.

use std::fmt::Write as _;

/// A JSON value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Null,
    Bool(bool),
    /// The number as written, such as `-12` or `3.5e2`.
    Number(String),
    String(String),
    Array(Vec<Value>),
    /// Members in order; a repeated key is kept twice, and
    /// [`Value::get`] finds the first.
    Object(Vec<(String, Value)>),
}

impl Value {
    /// The member `key` of an object.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(members) => members.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Number(n) => n.parse().ok(),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }

    /// This value as one line of JSON.
    pub fn to_line(&self) -> String {
        let mut out = String::new();
        write(&mut out, self);
        out
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::String(s.to_owned())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::String(s)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}

impl From<i64> for Value {
    fn from(n: i64) -> Self {
        Value::Number(n.to_string())
    }
}

impl From<i32> for Value {
    fn from(n: i32) -> Self {
        Value::Number(n.to_string())
    }
}

impl From<u32> for Value {
    fn from(n: u32) -> Self {
        Value::Number(n.to_string())
    }
}

impl From<usize> for Value {
    fn from(n: usize) -> Self {
        Value::Number(n.to_string())
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(v: Option<T>) -> Self {
        v.map_or(Value::Null, Into::into)
    }
}

impl<T: Into<Value>> From<Vec<T>> for Value {
    fn from(items: Vec<T>) -> Self {
        Value::Array(items.into_iter().map(Into::into).collect())
    }
}

/// An object with these members, in this order.
pub fn object<const N: usize>(members: [(&str, Value); N]) -> Value {
    Value::Object(
        members
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
    )
}

/// Appends `value` to `out` on one line, without spaces.
pub fn write(out: &mut String, value: &Value) {
    enum Frame<'a> {
        Array(std::slice::Iter<'a, Value>, bool),
        Object(std::slice::Iter<'a, (String, Value)>, bool),
    }
    let mut stack: Vec<Frame<'_>> = Vec::new();
    let mut next = Some(value);
    loop {
        match next.take() {
            Some(Value::Null) => out.push_str("null"),
            Some(Value::Bool(b)) => out.push_str(if *b { "true" } else { "false" }),
            Some(Value::Number(n)) => out.push_str(n),
            Some(Value::String(s)) => write_str(out, s),
            Some(Value::Array(items)) => {
                out.push('[');
                stack.push(Frame::Array(items.iter(), true));
            }
            Some(Value::Object(members)) => {
                out.push('{');
                stack.push(Frame::Object(members.iter(), true));
            }
            None => {}
        }
        let Some(top) = stack.last_mut() else {
            return;
        };
        match top {
            Frame::Array(items, first) => match items.next() {
                Some(item) => {
                    if !std::mem::take(first) {
                        out.push(',');
                    }
                    next = Some(item);
                }
                None => {
                    out.push(']');
                    stack.pop();
                }
            },
            Frame::Object(members, first) => match members.next() {
                Some((key, item)) => {
                    if !std::mem::take(first) {
                        out.push(',');
                    }
                    write_str(out, key);
                    out.push(':');
                    next = Some(item);
                }
                None => {
                    out.push('}');
                    stack.pop();
                }
            },
        }
    }
}

/// Appends `s` as a JSON string. Control characters are escaped, so a
/// value never spans lines; everything else is written as it is.
pub fn write_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Parses one JSON text (one line of a JSON-lines file).
pub fn parse(text: &str) -> Result<Value, String> {
    enum Open {
        Array(Vec<Value>),
        /// The members so far and the key of the member being read.
        Object(Vec<(String, Value)>, String),
    }
    let mut p = Reader { text, at: 0 };
    let mut stack: Vec<Open> = Vec::new();
    loop {
        p.blank();
        let mut value = match p.peek() {
            Some(b'[') => {
                p.at += 1;
                p.blank();
                if p.eat(b']') {
                    Value::Array(Vec::new())
                } else {
                    stack.push(Open::Array(Vec::new()));
                    continue;
                }
            }
            Some(b'{') => {
                p.at += 1;
                p.blank();
                if p.eat(b'}') {
                    Value::Object(Vec::new())
                } else {
                    let key = p.key()?;
                    stack.push(Open::Object(Vec::new(), key));
                    continue;
                }
            }
            Some(b'"') => Value::String(p.string()?),
            Some(b't') => p.literal("true", Value::Bool(true))?,
            Some(b'f') => p.literal("false", Value::Bool(false))?,
            Some(b'n') => p.literal("null", Value::Null)?,
            Some(b'-' | b'0'..=b'9') => Value::Number(p.number()?),
            _ => return Err(p.error("expected a value")),
        };
        // Hand the value to the innermost open container, closing every
        // container that ends right after it.
        loop {
            match stack.last_mut() {
                None => {
                    p.blank();
                    if p.at != text.len() {
                        return Err(p.error("text after the value"));
                    }
                    return Ok(value);
                }
                Some(Open::Array(items)) => {
                    items.push(value);
                    p.blank();
                    if p.eat(b',') {
                        break;
                    }
                    if !p.eat(b']') {
                        return Err(p.error("expected ',' or ']'"));
                    }
                    let Some(Open::Array(items)) = stack.pop() else {
                        return Err(p.error("internal: lost an array"));
                    };
                    value = Value::Array(items);
                }
                Some(Open::Object(members, key)) => {
                    members.push((std::mem::take(key), value));
                    p.blank();
                    if p.eat(b',') {
                        p.blank();
                        *key = p.key()?;
                        break;
                    }
                    if !p.eat(b'}') {
                        return Err(p.error("expected ',' or '}'"));
                    }
                    let Some(Open::Object(members, _)) = stack.pop() else {
                        return Err(p.error("internal: lost an object"));
                    };
                    value = Value::Object(members);
                }
            }
        }
    }
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn eat(&mut self, b: u8) -> bool {
        let found = self.peek() == Some(b);
        if found {
            self.at += 1;
        }
        found
    }

    fn blank(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.peek() {
            self.at += 1;
        }
    }

    fn error(&self, what: &str) -> String {
        format!("JSON: {what} at byte {}", self.at)
    }

    fn literal(&mut self, word: &str, value: Value) -> Result<Value, String> {
        if self.text[self.at..].starts_with(word) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(self.error("expected a value"))
        }
    }

    /// A member's key and the colon after it.
    fn key(&mut self) -> Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err(self.error("expected a string key"));
        }
        let key = self.string()?;
        self.blank();
        if !self.eat(b':') {
            return Err(self.error("expected ':'"));
        }
        Ok(key)
    }

    fn number(&mut self) -> Result<String, String> {
        let bytes = self.text.as_bytes();
        let start = self.at;
        let digits = |at: &mut usize| {
            let from = *at;
            while bytes.get(*at).is_some_and(u8::is_ascii_digit) {
                *at += 1;
            }
            *at > from
        };
        let mut at = self.at;
        if bytes.get(at) == Some(&b'-') {
            at += 1;
        }
        if bytes.get(at) == Some(&b'0') {
            at += 1;
        } else if !digits(&mut at) {
            return Err(self.error("bad number"));
        }
        if bytes.get(at) == Some(&b'.') {
            at += 1;
            if !digits(&mut at) {
                return Err(self.error("bad number"));
            }
        }
        if let Some(b'e' | b'E') = bytes.get(at) {
            at += 1;
            if let Some(b'+' | b'-') = bytes.get(at) {
                at += 1;
            }
            if !digits(&mut at) {
                return Err(self.error("bad number"));
            }
        }
        self.at = at;
        Ok(self.text[start..at].to_owned())
    }

    /// A string, starting at its opening quote.
    fn string(&mut self) -> Result<String, String> {
        let bytes = self.text.as_bytes();
        self.at += 1;
        let mut out = String::new();
        loop {
            let run = self.at;
            while let Some(&b) = bytes.get(self.at) {
                if b == b'"' || b == b'\\' || b < 0x20 {
                    break;
                }
                self.at += 1;
            }
            // Only ASCII bytes stop the run, so both ends are on character
            // boundaries.
            out.push_str(&self.text[run..self.at]);
            match self.peek() {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.at += 1;
                    let escape = self
                        .peek()
                        .ok_or_else(|| self.error("unterminated string"))?;
                    self.at += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => out.push(self.unicode_escape()?),
                        _ => return Err(self.error("bad escape")),
                    }
                }
                Some(_) => return Err(self.error("control character in a string")),
                None => return Err(self.error("unterminated string")),
            }
        }
    }

    /// The character of a `\u` escape whose `\u` was just read, joining a
    /// surrogate pair.
    fn unicode_escape(&mut self) -> Result<char, String> {
        let first = self.hex4()?;
        let code = match first {
            0xd800..=0xdbff => {
                if !self.text[self.at..].starts_with("\\u") {
                    return Err(self.error("lone surrogate"));
                }
                self.at += 2;
                let second = self.hex4()?;
                if !(0xdc00..=0xdfff).contains(&second) {
                    return Err(self.error("lone surrogate"));
                }
                0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00)
            }
            0xdc00..=0xdfff => return Err(self.error("lone surrogate")),
            _ => first,
        };
        char::from_u32(code).ok_or_else(|| self.error("bad \\u escape"))
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let digits = self
            .text
            .get(self.at..self.at + 4)
            .filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| self.error("bad \\u escape"))?;
        self.at += 4;
        u32::from_str_radix(digits, 16).map_err(|_| self.error("bad \\u escape"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_round_trip() {
        let v = object([
            ("text", "SELECT 'a\"b\\c'\n\t\u{1}é😀;".into()),
            ("n", 42i64.into()),
            ("neg", (-7i32).into()),
            ("none", Value::Null),
            ("yes", true.into()),
            ("empty", Value::Array(vec![])),
            ("obj", object([])),
            (
                "nested",
                Value::Array(vec![
                    Value::Array(vec![0i32.into(), 8i32.into()]),
                    object([("k", Value::Array(vec![Value::Null]))]),
                ]),
            ),
        ]);
        let line = v.to_line();
        assert_eq!(
            line,
            r#"{"text":"SELECT 'a\"b\\c'\n\t\u0001é😀;","n":42,"neg":-7,"none":null,"yes":true,"empty":[],"obj":{},"nested":[[0,8],{"k":[null]}]}"#
        );
        assert_eq!(parse(&line), Ok(v));
    }

    #[test]
    fn reads_what_others_write() {
        let v =
            parse(" { \"a\" : [ 1 , -0.5e+3 , \"\\u00e9\\ud83d\\ude00\\/\" ] , \"b\" : false } ")
                .expect("valid");
        assert_eq!(v.get("b"), Some(&Value::Bool(false)));
        let a = v.get("a").and_then(Value::as_array).expect("array");
        assert_eq!(a[0].as_i64(), Some(1));
        assert_eq!(a[1], Value::Number("-0.5e+3".into()));
        assert_eq!(a[2].as_str(), Some("é😀/"));
    }

    #[test]
    fn rejects_what_is_not_json() {
        for bad in [
            "",
            "{",
            "[1,]",
            "{\"a\"}",
            "{\"a\":1,}",
            "\"abc",
            "\"a\nb\"",
            "01",
            "1.",
            "-",
            "tru",
            "[1] 2",
            "\"\\ud800\"",
            "\"\\x41\"",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn deep_nesting_does_not_recurse() {
        // Rule 5: deeper than any native stack would allow for a
        // recursive reader on a small thread.
        std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(|| {
                let depth = 200_000;
                let text = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
                let v = parse(&text).expect("valid");
                let mut line = String::new();
                write(&mut line, &v);
                assert_eq!(line, text);
                // Dropping a deep Value recurses in the compiler's drop
                // glue, so take it apart by hand.
                let mut work = vec![v];
                while let Some(v) = work.pop() {
                    if let Value::Array(items) = v {
                        work.extend(items);
                    }
                }
            })
            .expect("spawn")
            .join()
            .expect("no overflow");
    }
}
