//! What `\copy` sends: `parse_slash_copy` and `do_copy` (copy.c L88-L408),
//! with `strtokx` and `strip_quotes` (stringutils.c L51-L271).
//!
//! `\copy` builds a `COPY ... FROM STDIN` or `COPY ... TO STDOUT` from its
//! arguments, one token at a time, so the text the server parses is not
//! the text of the script: whitespace between tokens becomes one space.

/// One `\copy` as `parse_slash_copy` understands it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SlashCopy {
    /// The query `do_copy` sends (copy.c L357-L370).
    pub query: Vec<u8>,
    /// `FROM`, as opposed to `TO`.
    pub from: bool,
    /// Data comes from psql's own input: `stdin`, or `pstdin`, which is
    /// the same stream when the script is psql's standard input, as under
    /// pg_regress.
    pub from_script: bool,
    /// `options->file` is set: the data is a file's or a program's.
    pub file: bool,
    /// `PROGRAM`.
    pub program: bool,
}

/// `strtokx`'s static state: the string and where the next call starts.
struct Tokenizer {
    s: Vec<u8>,
    pos: usize,
    done: bool,
    utf8: bool,
}

/// `PQmblenBounded` for a UTF-8 or single-byte client encoding.
fn mblen(s: &[u8], utf8: bool) -> usize {
    let n = match s.first() {
        None => 0,
        Some(&c) if !utf8 || c & 0x80 == 0 => 1,
        Some(&c) if c & 0xe0 == 0xc0 => 2,
        Some(&c) if c & 0xf0 == 0xe0 => 3,
        Some(&c) if c & 0xf8 == 0xf0 => 4,
        Some(_) => 1,
    };
    n.min(s.len()).max(1)
}

impl Tokenizer {
    fn new(s: &[u8], utf8: bool) -> Tokenizer {
        Tokenizer {
            s: s.to_vec(),
            pos: 0,
            done: false,
            utf8,
        }
    }

    /// Where the next call starts after a token ending at `p`: psql writes a
    /// NUL over a whitespace terminator, and keeps any other terminator
    /// for the next call (`memmove`, stringutils.c L112-L123, L163-L174, L212-L223).
    fn finish(&mut self, start: usize, p: usize, whitespace: &[u8]) -> Vec<u8> {
        let token = self.s[start..p].to_vec();
        self.pos = match self.s.get(p) {
            Some(c) if whitespace.contains(c) => p + 1,
            _ => p,
        };
        token
    }

    /// `strtokx` (stringutils.c L51-L226), without `del_quotes`, which
    /// `parse_slash_copy` never asks for.
    fn next(
        &mut self,
        whitespace: &[u8],
        delim: Option<&[u8]>,
        quote: Option<&[u8]>,
        escape: u8,
        e_strings: bool,
    ) -> Option<Vec<u8>> {
        if self.done {
            return None;
        }
        let s = &self.s;
        let mut start = self.pos;
        while start < s.len() && whitespace.contains(&s[start]) {
            start += 1;
        }
        if start >= s.len() {
            self.done = true;
            return None;
        }
        if delim.is_some_and(|d| d.contains(&s[start])) {
            return Some(self.finish(start, start + 1, whitespace));
        }
        let mut p = start;
        let mut quote = quote;
        let mut escape = escape;
        if e_strings && matches!(s[p], b'E' | b'e') && s.get(p + 1) == Some(&b'\'') {
            quote = Some(b"'");
            escape = b'\\';
            p += 1;
        }
        if quote.is_some_and(|q| q.contains(&s[p])) {
            let thisquote = s[p];
            p += 1;
            while p < s.len() {
                // An escaped character, or a doubled quote: skip one more.
                if (s[p] == escape && escape != 0 && p + 1 < s.len())
                    || (s[p] == thisquote && s.get(p + 1) == Some(&thisquote))
                {
                    p += 1;
                } else if s[p] == thisquote {
                    p += 1;
                    break;
                }
                p += mblen(&s[p..], self.utf8);
            }
            let p = p.min(s.len());
            return Some(self.finish(start, p, whitespace));
        }
        let stop = |set: &[u8]| {
            s[start..]
                .iter()
                .position(|c| set.contains(c))
                .unwrap_or(s.len() - start)
        };
        let mut offset = stop(whitespace);
        if let Some(d) = delim {
            offset = offset.min(stop(d));
        }
        if let Some(q) = quote {
            offset = offset.min(stop(q));
        }
        Some(self.finish(start, start + offset, whitespace))
    }
}

/// `parse_slash_copy` (copy.c L88-L259). `None` where psql reports
/// "\copy: parse error" (or "arguments required").
pub(crate) fn parse_slash_copy(
    args: Option<&[u8]>,
    standard_strings: bool,
    utf8: bool,
) -> Option<SlashCopy> {
    let args = args?;
    const WS: &[u8] = b" \t\n\r";
    let nonstd_backslash = if standard_strings { 0 } else { b'\\' };
    let mut t = Tokenizer::new(args, utf8);
    let mut before: Vec<u8> = Vec::new();
    let mut token = t.next(WS, Some(b".,()"), Some(b"\""), 0, false)?;
    if token.eq_ignore_ascii_case(b"binary") {
        before.extend_from_slice(&token);
        token = t.next(WS, Some(b".,()"), Some(b"\""), 0, false)?;
    }
    // a parenthesized query
    if token.first() == Some(&b'(') {
        let mut parens = 1;
        while parens > 0 {
            before.push(b' ');
            before.extend_from_slice(&token);
            token = t.next(WS, Some(b"()"), Some(b"\"'"), nonstd_backslash, true)?;
            if token.first() == Some(&b'(') {
                parens += 1;
            } else if token.first() == Some(&b')') {
                parens -= 1;
            }
        }
    }
    before.push(b' ');
    before.extend_from_slice(&token);
    token = t.next(WS, Some(b".,()"), Some(b"\""), 0, false)?;
    // a schema-qualified table name
    if token.first() == Some(&b'.') {
        before.extend_from_slice(&token);
        token = t.next(WS, Some(b".,()"), Some(b"\""), 0, false)?;
        before.extend_from_slice(&token);
        token = t.next(WS, Some(b".,()"), Some(b"\""), 0, false)?;
    }
    // a column list
    if token.first() == Some(&b'(') {
        loop {
            before.push(b' ');
            before.extend_from_slice(&token);
            token = t.next(WS, Some(b"()"), Some(b"\""), 0, false)?;
            if token.first() == Some(&b')') {
                break;
            }
        }
        before.push(b' ');
        before.extend_from_slice(&token);
        token = t.next(WS, Some(b".,()"), Some(b"\""), 0, false)?;
    }
    let from = if token.eq_ignore_ascii_case(b"from") {
        true
    } else if token.eq_ignore_ascii_case(b"to") {
        false
    } else {
        return None;
    };
    token = t.next(WS, Some(b";"), Some(b"'"), 0, false)?;
    let is = |word: &[u8]| token.eq_ignore_ascii_case(word);
    let file = !(is(b"stdin") || is(b"stdout") || is(b"pstdin") || is(b"pstdout"));
    let program = is(b"program");
    let mut from_script = false;
    if program {
        let file = t.next(WS, Some(b";"), Some(b"'"), 0, false)?;
        if file.first() != Some(&b'\'') || file.len() < 2 || file.last() != Some(&b'\'') {
            return None;
        }
    } else if token.eq_ignore_ascii_case(b"stdin") || token.eq_ignore_ascii_case(b"pstdin") {
        from_script = from;
    }
    let after = t.next(b"", None, None, 0, false);

    let mut query = b"COPY ".to_vec();
    query.extend_from_slice(&before);
    query.extend_from_slice(if from {
        b" FROM STDIN "
    } else {
        b" TO STDOUT "
    });
    if let Some(after) = after {
        query.extend_from_slice(&after);
    }
    Some(SlashCopy {
        query,
        from,
        from_script,
        file,
        program,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(args: &str) -> Option<(String, bool)> {
        parse_slash_copy(Some(args.as_bytes()), true, true)
            .map(|c| (String::from_utf8(c.query).unwrap(), c.from_script))
    }

    #[test]
    fn tokens_are_joined_by_single_spaces() {
        assert_eq!(
            q("y TO stdout (FORMAT CSV)"),
            Some(("COPY  y TO STDOUT (FORMAT CSV)".to_string(), false))
        );
        assert_eq!(
            q("no_such_table from stdin"),
            Some(("COPY  no_such_table FROM STDIN ".to_string(), true))
        );
        assert_eq!(
            q("(insert into t (t) values ('f') returning id) to stdout;"),
            Some((
                "COPY  ( insert into t ( t ) values ( 'f' ) returning id ) TO STDOUT ;".to_string(),
                false
            ))
        );
        assert_eq!(
            q("s.t(a,b) from 'x.data' with csv"),
            Some(("COPY  s.t ( a,b ) FROM STDIN with csv".to_string(), false))
        );
    }

    #[test]
    fn parse_errors() {
        assert_eq!(q("t into stdin"), None);
        assert_eq!(q("t from"), None);
        assert_eq!(parse_slash_copy(None, true, true), None);
    }
}
