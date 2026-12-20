//! Faithful port of PostgreSQL 18 scan.l (core_yylex) and parser.c's
//! base_yylex lookahead filter, as a hand-written byte-level state machine.
//! Assumes standard_conforming_strings=on, backslash_quote=safe_encoding,
//! escape_string_warning=on, server/client encoding UTF8.  Warnings and
//! NOTICEs (identifier truncation) are not reported.
use crate::kw;
use crate::tables::tok;

pub const NAMEDATALEN: usize = 64;

/// String value: a span of the source, a span of the side buffer, or a
/// static string id.  Packed into 8 bytes (tag:2 | len:30 | off:32).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Str(pub u64);
const TAG_SRC: u64 = 0;
const TAG_BUF: u64 = 1;
const TAG_STATIC: u64 = 2;
const TAG_KW: u64 = 3;
impl Str {
    pub const NULL: Str = Str(u64::MAX);
    #[inline(always)]
    pub fn src(off: usize, len: usize) -> Str { Str((TAG_SRC << 62) | ((len as u64) << 32) | off as u64) }
    #[inline(always)]
    pub fn buf(off: usize, len: usize) -> Str { Str((TAG_BUF << 62) | ((len as u64) << 32) | off as u64) }
    #[inline(always)]
    pub fn stat(id: u32) -> Str { Str((TAG_STATIC << 62) | id as u64) }
    #[inline(always)]
    pub fn kw(idx: i32) -> Str { Str((TAG_KW << 62) | idx as u32 as u64) }
    #[inline(always)]
    pub fn is_null(self) -> bool { self.0 == u64::MAX }
    #[inline(always)]
    pub fn len(self) -> usize {
        if (self.0 >> 62) == TAG_STATIC { crate::ast::STATIC_STRS[self.0 as u32 as usize].len() } else if (self.0 >> 62) == TAG_KW { crate::kw::KW_NAME[self.0 as u32 as usize].len() } else { ((self.0 >> 32) & 0x3fff_ffff) as usize }
    }
    #[inline]
    pub fn get<'a>(self, src: &'a [u8], sb: &'a [u8]) -> &'a [u8] {
        let off = self.0 as u32 as usize;
        let len = ((self.0 >> 32) & 0x3fff_ffff) as usize;
        match self.0 >> 62 {
            TAG_SRC => &src[off..off + len],
            TAG_BUF => &sb[off..off + len],
            TAG_STATIC => crate::ast::STATIC_STRS[off].as_bytes(),
            _ => crate::kw::KW_NAME[off].as_bytes(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Tok {
    pub code: u16,
    pub start: u32,
    /// end of token text (exclusive); used for "at or near" text
    pub end: u32,
    /// Str bits, ival (as i32), or keyword index
    pub val: u64,
}

#[derive(Debug, Clone)]
pub struct LexErr {
    pub msg: Vec<u8>,
    /// 1-based character cursor, 0 = none (PG ErrorData.cursorpos)
    pub cursor: i32,
}

#[cold]
#[inline(never)]
fn cursor_at(src: &[u8], loc: usize) -> i32 {
    // pg_mbstrlen_with_len(scanbuf, loc) + 1 (UTF8: count non-continuation bytes)
    let loc = loc.min(src.len());
    src[..loc].iter().filter(|&&b| (b & 0xC0) != 0x80).count() as i32 + 1
}

/// scanner_yyerror(): "%s at or near \"%s\"" / "%s at end of input".
/// `end` = end of the current flex match (where flex put its NUL).
#[cold]
#[inline(never)]
pub fn yyerror(src: &[u8], msg: &str, loc: usize, end: usize) -> Box<LexErr> {
    let m = if loc >= src.len() {
        format!("{} at end of input", msg).into_bytes()
    } else {
        let e = end.max(loc).min(src.len());
        let mut m = format!("{} at or near \"", msg).into_bytes();
        m.extend_from_slice(&src[loc..e]);
        m.push(b'"');
        m
    };
    Box::new(LexErr { msg: m, cursor: cursor_at(src, loc) })
}
#[cold]
#[inline(never)]
fn errpos(src: &[u8], msg: &str, loc: usize) -> Box<LexErr> {
    Box::new(LexErr { msg: msg.as_bytes().to_vec(), cursor: cursor_at(src, loc) })
}

// byte classes
const C_OTHER: u8 = 0;
const C_SPACE: u8 = 1;
const C_IDENT: u8 = 2; // ident_start (letters, _, >=0x80) excluding special prefixes
const C_DIGIT: u8 = 3;
const C_SELF: u8 = 4; // self chars that are not op chars: , ( ) [ ] ;
const C_OP: u8 = 5; // op chars (incl. + - * / % ^ < > = which are also self)
const C_QUOTE: u8 = 6;
const C_DQUOTE: u8 = 7;
const C_DOLLAR: u8 = 8;
const C_DOT: u8 = 9;
const C_COLON: u8 = 10;
const C_PFX: u8 = 11; // b B x X n N e E u U

static CLASS: [u8; 256] = {
    let mut t = [C_OTHER; 256];
    let mut i = 0;
    while i < 256 {
        let c = i as u8;
        t[i] = if c == b' ' || c == b'\t' || c == b'\n' || c == b'\r' || c == 0x0c || c == 0x0b {
            C_SPACE
        } else if c == b'b' || c == b'B' || c == b'x' || c == b'X' || c == b'n' || c == b'N' || c == b'e' || c == b'E' || c == b'u' || c == b'U' {
            C_PFX
        } else if c.is_ascii_alphabetic() || c == b'_' || c >= 0x80 {
            C_IDENT
        } else if c.is_ascii_digit() {
            C_DIGIT
        } else if c == b',' || c == b'(' || c == b')' || c == b'[' || c == b']' || c == b';' {
            C_SELF
        } else if c == b'~' || c == b'!' || c == b'@' || c == b'#' || c == b'^' || c == b'&' || c == b'|' || c == b'`' || c == b'?' || c == b'+' || c == b'-' || c == b'*' || c == b'/' || c == b'%' || c == b'<' || c == b'>' || c == b'=' {
            C_OP
        } else if c == b'\'' {
            C_QUOTE
        } else if c == b'"' {
            C_DQUOTE
        } else if c == b'$' {
            C_DOLLAR
        } else if c == b'.' {
            C_DOT
        } else if c == b':' {
            C_COLON
        } else {
            C_OTHER
        };
        i += 1;
    }
    t
};

#[inline(always)]
fn is_ident_start(c: u8) -> bool { c.is_ascii_alphabetic() || c == b'_' || c >= 0x80 }
#[inline(always)]
fn is_ident_cont(c: u8) -> bool { c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80 || c == b'$' }
#[inline(always)]
fn is_dolq_cont(c: u8) -> bool { c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80 }
#[inline(always)]
fn is_op_char(c: u8) -> bool { CLASS[c as usize] == C_OP }
#[inline(always)]
fn is_space(c: u8) -> bool { CLASS[c as usize] == C_SPACE }

/// pg_utf_mblen
#[inline]
fn utf_mblen(c: u8) -> usize {
    if c & 0x80 == 0 { 1 } else if c & 0xe0 == 0xc0 { 2 } else if c & 0xf0 == 0xe0 { 3 } else if c & 0xf8 == 0xf0 { 4 } else { 1 }
}
/// pg_mbcliplen(s, len, limit) for UTF8
fn mbcliplen(s: &[u8], limit: usize) -> usize {
    let mut clen = 0;
    while clen < s.len() {
        let l = utf_mblen(s[clen]);
        if clen + l > limit { break; }
        clen += l;
        if clen == limit { break; }
    }
    clen
}
/// pg_utf8_islegal
fn utf8_islegal(s: &[u8]) -> bool {
    let len = s.len();
    let a;
    match len {
        4 => {
            a = s[3];
            if !(0x80..=0xBF).contains(&a) { return false; }
        }
        _ => {}
    }
    if len >= 3 {
        let a = s[2];
        if !(0x80..=0xBF).contains(&a) { return false; }
    }
    if len >= 2 {
        let a = s[1];
        match s[0] {
            0xE0 => if !(0xA0..=0xBF).contains(&a) { return false; },
            0xED => if !(0x80..=0x9F).contains(&a) { return false; },
            0xF0 => if !(0x90..=0xBF).contains(&a) { return false; },
            0xF4 => if !(0x80..=0x8F).contains(&a) { return false; },
            _ => if !(0x80..=0xBF).contains(&a) { return false; },
        }
    }
    let a = s[0];
    if (0x80..0xC2).contains(&a) { return false; }
    if a > 0xF4 { return false; }
    true
}
/// pg_verifymbstr(..., noError=false) for UTF8: Ok or the PG error.
fn verify_utf8(s: &[u8]) -> Result<(), Box<LexErr>> {
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        let l;
        if c & 0x80 == 0 {
            if c == 0 { return Err(bad_encoding(&s[i..])); }
            l = 1;
        } else {
            l = utf_mblen(c);
            if s.len() - i < l || !utf8_islegal(&s[i..i + l]) { return Err(bad_encoding(&s[i..])); }
        }
        i += l;
    }
    Ok(())
}
#[cold]
fn bad_encoding(s: &[u8]) -> Box<LexErr> {
    let l = utf_mblen(s[0]).min(s.len()).min(8);
    let hex: Vec<String> = s[..l].iter().map(|b| format!("0x{:02x}", b)).collect();
    Box::new(LexErr { msg: format!("invalid byte sequence for encoding \"UTF8\": {}", hex.join(" ")).into_bytes(), cursor: 0 })
}
fn push_utf8(sb: &mut Vec<u8>, c: u32) {
    let ch = char::from_u32(c).unwrap_or('\u{FFFD}');
    let mut b = [0u8; 4];
    sb.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
}
#[inline]
fn hexval(c: u8) -> u32 { (c as char).to_digit(16).unwrap_or(0) }

/// pg_strtoint32_safe on a lexer-validated integer literal (dec/0x/0o/0b, '_').
fn strtoint32(t: &[u8]) -> Option<i32> {
    let (radix, digits) = if t.len() > 2 && t[0] == b'0' {
        match t[1] {
            b'x' | b'X' => (16u64, &t[2..]),
            b'o' | b'O' => (8, &t[2..]),
            b'b' | b'B' => (2, &t[2..]),
            _ => (10, t),
        }
    } else { (10, t) };
    let mut v: u64 = 0;
    for &c in digits {
        if c == b'_' { continue; }
        v = v * radix + hexval(c) as u64;
        if v > i32::MAX as u64 { return None; }
    }
    Some(v as i32)
}

pub struct Lexer<'a> {
    pub src: &'a [u8],
    pub pos: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum StrKind { B, X, Q, E, US }

impl<'a> Lexer<'a> {
    pub fn new(src: &'a [u8]) -> Self {
        // PG stops at the first NUL (strlen)
        let n = memchr0(src);
        Lexer { src: &src[..n], pos: 0 }
    }

    #[inline(always)]
    fn at(&self, i: usize) -> u8 { if i < self.src.len() { self.src[i] } else { 0 } }

    /// After a closing quote at position `p` (p = index after the quote):
    /// xqs lookahead.  Returns Some(index after the continuation quote).
    fn quote_continue(&self, p: usize) -> Option<usize> {
        let s = self.src;
        let n = s.len();
        let mut i = p;
        // {non_newline_whitespace}*
        loop {
            if i < n && (s[i] == b' ' || s[i] == b'\t' || s[i] == 0x0c || s[i] == 0x0b) { i += 1; continue; }
            if i + 1 < n && s[i] == b'-' && s[i + 1] == b'-' {
                i += 2;
                while i < n && s[i] != b'\n' && s[i] != b'\r' { i += 1; }
                continue;
            }
            break;
        }
        if i < n && (s[i] == b'\n' || s[i] == b'\r') { i += 1; } else { return None; }
        // {special_whitespace}*
        loop {
            if i < n && is_space(s[i]) { i += 1; continue; }
            if i + 1 < n && s[i] == b'-' && s[i + 1] == b'-' {
                let mut j = i + 2;
                while j < n && s[j] != b'\n' && s[j] != b'\r' { j += 1; }
                if j < n { i = j + 1; continue; }
                return None;
            }
            break;
        }
        if i < n && s[i] == b'\'' { Some(i + 1) } else { None }
    }

    /// core_yylex
    pub fn next(&mut self, sb: &mut Vec<u8>) -> Result<Tok, Box<LexErr>> {
        let s = self.src;
        let n = s.len();
        loop {
            let p = self.pos;
            if p >= n {
                return Ok(Tok { code: 0, start: n as u32, end: n as u32, val: 0 });
            }
            let c = s[p];
            match CLASS[c as usize] {
                C_SPACE => {
                    let mut i = p + 1;
                    while i < n && is_space(s[i]) { i += 1; }
                    self.pos = i;
                    continue;
                }
                C_IDENT => return self.ident(p, sb),
                C_PFX => {
                    let c1 = self.at(p + 1);
                    match c {
                        b'b' | b'B' if c1 == b'\'' => return self.string(p, p + 2, StrKind::B, sb),
                        b'x' | b'X' if c1 == b'\'' => return self.string(p, p + 2, StrKind::X, sb),
                        b'e' | b'E' if c1 == b'\'' => return self.string(p, p + 2, StrKind::E, sb),
                        b'n' | b'N' if c1 == b'\'' => {
                            // yyless(1); NCHAR keyword
                            self.pos = p + 1;
                            let k = kw::lookup(b"nchar");
                            return Ok(Tok { code: kw::KW_TOK[k as usize], start: p as u32, end: (p + 1) as u32, val: Str::kw(k).0 });
                        }
                        b'u' | b'U' if c1 == b'&' => {
                            let c2 = self.at(p + 2);
                            if c2 == b'\'' { return self.string(p, p + 3, StrKind::US, sb); }
                            if c2 == b'"' { return self.qident(p, p + 3, true, sb); }
                            // xufailed: yyless(1), IDENT "u"
                            self.pos = p + 1;
                            let off = sb.len();
                            sb.push(c.to_ascii_lowercase());
                            return Ok(Tok { code: tok::IDENT, start: p as u32, end: (p + 1) as u32, val: Str::buf(off, 1).0 });
                        }
                        _ => return self.ident(p, sb),
                    }
                }
                C_DIGIT => return self.number(p, sb),
                C_SELF => {
                    self.pos = p + 1;
                    return Ok(Tok { code: c as u16, start: p as u32, end: (p + 1) as u32, val: 0 });
                }
                C_OP => {
                    let c1 = self.at(p + 1);
                    if c == b'-' && c1 == b'-' {
                        // comment to end of line
                        let mut i = p + 2;
                        while i < n && s[i] != b'\n' && s[i] != b'\r' { i += 1; }
                        self.pos = i;
                        continue;
                    }
                    if c == b'/' && c1 == b'*' {
                        self.comment(p)?;
                        continue;
                    }
                    return self.operator(p);
                }
                C_QUOTE => return self.string(p, p + 1, StrKind::Q, sb),
                C_DQUOTE => return self.qident(p, p + 1, false, sb),
                C_DOLLAR => return self.dollar(p, sb),
                C_DOT => {
                    let c1 = self.at(p + 1);
                    if c1.is_ascii_digit() { return self.number(p, sb); }
                    if c1 == b'.' {
                        self.pos = p + 2;
                        return Ok(Tok { code: tok::DOT_DOT, start: p as u32, end: (p + 2) as u32, val: 0 });
                    }
                    self.pos = p + 1;
                    return Ok(Tok { code: b'.' as u16, start: p as u32, end: (p + 1) as u32, val: 0 });
                }
                C_COLON => {
                    let c1 = self.at(p + 1);
                    let (code, l) = if c1 == b':' { (tok::TYPECAST, 2) } else if c1 == b'=' { (tok::COLON_EQUALS, 2) } else { (b':' as u16, 1) };
                    self.pos = p + l;
                    return Ok(Tok { code, start: p as u32, end: (p + l) as u32, val: 0 });
                }
                _ => {
                    self.pos = p + 1;
                    return Ok(Tok { code: c as u16, start: p as u32, end: (p + 1) as u32, val: 0 });
                }
            }
        }
    }

    fn comment(&mut self, p: usize) -> Result<(), Box<LexErr>> {
        let s = self.src;
        let n = s.len();
        let mut depth = 0i32;
        let mut i = p + 2;
        loop {
            // skip [^*/]+
            match memchr::memchr2(b'*', b'/', &s[i..]) {
                None => return Err(yyerror(s, "unterminated /* comment", p, n)),
                Some(k) => i += k,
            }
            if s[i] == b'/' {
                if i + 1 < n && s[i + 1] == b'*' { depth += 1; i += 2; } else { i += 1; }
            } else {
                // \*+ possibly followed by '/'
                while i < n && s[i] == b'*' { i += 1; }
                if i < n && s[i] == b'/' {
                    i += 1;
                    if depth <= 0 { self.pos = i; return Ok(()); }
                    depth -= 1;
                }
            }
        }
    }

    fn operator(&mut self, p: usize) -> Result<Tok, Box<LexErr>> {
        let s = self.src;
        let n = s.len();
        let mut e = p + 1;
        while e < n && is_op_char(s[e]) { e += 1; }
        let yyleng = e - p;
        let t = &s[p..e];
        if yyleng == 1 {
            self.pos = e;
            let c = t[0];
            if matches!(c, b'+' | b'-' | b'*' | b'/' | b'%' | b'^' | b'<' | b'>' | b'=') {
                return Ok(Tok { code: c as u16, start: p as u32, end: e as u32, val: 0 });
            }
            return Ok(Tok { code: tok::Op, start: p as u32, end: e as u32, val: Str::src(p, 1).0 });
        }
        if yyleng == 2 {
            if let Some(code) = two_char_op(t[0], t[1]) {
                self.pos = e;
                return Ok(Tok { code, start: p as u32, end: e as u32, val: 0 });
            }
        }
        // {operator} rule action
        let mut nchars = yyleng;
        for k in 0..yyleng - 1 {
            if (t[k] == b'/' && t[k + 1] == b'*') || (t[k] == b'-' && t[k + 1] == b'-') { nchars = k; break; }
        }
        if nchars > 1 && (t[nchars - 1] == b'+' || t[nchars - 1] == b'-') {
            let blocked = t[..nchars - 1].iter().any(|&c| matches!(c, b'~' | b'!' | b'@' | b'#' | b'^' | b'&' | b'|' | b'`' | b'?' | b'%'));
            if !blocked {
                loop {
                    nchars -= 1;
                    if !(nchars > 1 && (t[nchars - 1] == b'+' || t[nchars - 1] == b'-')) { break; }
                }
            }
        }
        if nchars < yyleng {
            if nchars == 1 && matches!(t[0], b',' | b'(' | b')' | b'[' | b']' | b'.' | b';' | b':' | b'+' | b'-' | b'*' | b'/' | b'%' | b'^' | b'<' | b'>' | b'=') {
                self.pos = p + 1;
                return Ok(Tok { code: t[0] as u16, start: p as u32, end: (p + 1) as u32, val: 0 });
            }
            if nchars == 2 {
                if let Some(code) = two_char_op(t[0], t[1]) {
                    self.pos = p + 2;
                    return Ok(Tok { code, start: p as u32, end: (p + 2) as u32, val: 0 });
                }
            }
        }
        if nchars >= NAMEDATALEN {
            return Err(yyerror(s, "operator too long", p, p + nchars));
        }
        self.pos = p + nchars;
        Ok(Tok { code: tok::Op, start: p as u32, end: (p + nchars) as u32, val: Str::src(p, nchars).0 })
    }

    fn ident(&mut self, p: usize, sb: &mut Vec<u8>) -> Result<Tok, Box<LexErr>> {
        let s = self.src;
        let n = s.len();
        let mut e = p + 1;
        let mut upper = s[p].is_ascii_uppercase();
        while e < n && is_ident_cont(s[e]) {
            upper |= s[e].is_ascii_uppercase();
            e += 1;
        }
        self.pos = e;
        let t = &s[p..e];
        let k = kw::lookup(t);
        if k >= 0 {
            return Ok(Tok { code: kw::KW_TOK[k as usize], start: p as u32, end: e as u32, val: Str::kw(k).0 });
        }
        Ok(Tok { code: tok::IDENT, start: p as u32, end: e as u32, val: downcase_truncate(s, p, e, upper, sb).0 })
    }

    fn number(&mut self, p: usize, sb: &mut Vec<u8>) -> Result<Tok, Box<LexErr>> {
        let s = self.src;
        let at = |i: usize| -> u8 { if i < s.len() { s[i] } else { 0 } };
        let dec = |i: usize| -> Option<usize> {
            if !at(i).is_ascii_digit() { return None; }
            let mut j = i + 1;
            loop {
                if at(j).is_ascii_digit() { j += 1; } else if at(j) == b'_' && at(j + 1).is_ascii_digit() { j += 2; } else { break; }
            }
            Some(j)
        };
        // {X}{identifier} where X ends with a decinteger spanning [a, b): the
        // identifier may start at any '_' inside that decinteger (regex backtracking)
        // or right after it.
        let ident = |a: usize, b: usize| -> Option<usize> {
            let st = match s[a..b].iter().position(|&c| c == b'_') {
                Some(k) => a + k,
                None => if is_ident_start(at(b)) { b } else { return None },
            };
            let mut j = st + 1;
            while j < s.len() && is_ident_cont(s[j]) { j += 1; }
            Some(j)
        };
        // candidate (end, rule) — rule order = flex tie-break
        const DEC: u8 = 0; const RADIX: u8 = 1; const RADIXFAIL: u8 = 2; const NUMERIC: u8 = 3; const NUMFAIL: u8 = 4;
        const REAL: u8 = 5; const REALFAIL: u8 = 6; const IJUNK: u8 = 7; const NJUNK: u8 = 8; const RJUNK: u8 = 9;
        let mut best = (p, 255u8);
        let mut cand = |end: usize, r: u8, best: &mut (usize, u8)| {
            if end > best.0 || (end == best.0 && r < best.1) { *best = (end, r); }
        };
        let d = dec(p);
        let mut radix_kind = 0u8;
        if let Some(d) = d {
            cand(d, DEC, &mut best);
            if s[p] == b'0' {
                let c1 = at(p + 1);
                let isr: Option<fn(u8) -> bool> = match c1 {
                    b'x' | b'X' => Some(|c: u8| c.is_ascii_hexdigit()),
                    b'o' | b'O' => Some(|c: u8| (b'0'..=b'7').contains(&c)),
                    b'b' | b'B' => Some(|c: u8| c == b'0' || c == b'1'),
                    _ => None,
                };
                if let Some(isr) = isr {
                    radix_kind = c1.to_ascii_lowercase();
                    let mut q = p + 2;
                    loop {
                        if isr(at(q)) { q += 1; } else if at(q) == b'_' && isr(at(q + 1)) { q += 2; } else { break; }
                    }
                    if q > p + 2 { cand(q, RADIX, &mut best); }
                    cand(if at(p + 2) == b'_' { p + 3 } else { p + 2 }, RADIXFAIL, &mut best);
                }
            }
            if let Some(j) = ident(p, d) { cand(j, IJUNK, &mut best); }
        }
        // numeric
        let num = match d {
            Some(d) if at(d) == b'.' => {
                if at(d + 1) == b'.' { cand(d + 2, NUMFAIL, &mut best); }
                Some((d + 1, dec(d + 1).unwrap_or(d + 1)))
            }
            Some(_) => None,
            None => dec(p + 1).map(|e| (p + 1, e)), // '.' decinteger
        };
        if let Some((fs, ne)) = num {
            cand(ne, NUMERIC, &mut best);
            if let Some(j) = ident(fs, ne) { cand(j, NJUNK, &mut best); }
        }
        let num = num.map(|x| x.1);
        // real / realfail
        let base = num.or(d);
        if let Some(b) = base {
            if matches!(at(b), b'e' | b'E') {
                let (sgn, q) = if matches!(at(b + 1), b'+' | b'-') { (true, b + 2) } else { (false, b + 1) };
                if let Some(r) = dec(q) {
                    cand(r, REAL, &mut best);
                    if let Some(j) = ident(q, r) { cand(j, RJUNK, &mut best); }
                } else if sgn {
                    cand(q, REALFAIL, &mut best);
                }
            }
        }
        let (end, rule) = best;
        match rule {
            DEC | RADIX => {
                self.pos = end;
                Ok(int_literal(s, p, end))
            }
            NUMFAIL => {
                let e = end - 2;
                self.pos = e;
                Ok(int_literal(s, p, e))
            }
            NUMERIC | REAL => {
                self.pos = end;
                Ok(Tok { code: tok::FCONST, start: p as u32, end: end as u32, val: Str::src(p, end - p).0 })
            }
            RADIXFAIL => {
                let m = match radix_kind { b'x' => "invalid hexadecimal integer", b'o' => "invalid octal integer", _ => "invalid binary integer" };
                Err(yyerror(s, m, p, end))
            }
            _ => {
                let _ = sb;
                Err(yyerror(s, "trailing junk after numeric literal", p, end))
            }
        }
    }

    fn dollar(&mut self, p: usize, sb: &mut Vec<u8>) -> Result<Tok, Box<LexErr>> {
        let s = self.src;
        let n = s.len();
        let c1 = self.at(p + 1);
        if c1.is_ascii_digit() {
            let mut e = p + 1;
            while e < n && s[e].is_ascii_digit() { e += 1; }
            if e < n && is_ident_start(s[e]) {
                // param_junk
                let mut j = e + 1;
                while j < n && is_ident_cont(s[j]) { j += 1; }
                return Err(yyerror(s, "trailing junk after parameter", p, j));
            }
            return match strtoint32(&s[p + 1..e]) {
                Some(v) => {
                    self.pos = e;
                    Ok(Tok { code: tok::PARAM, start: p as u32, end: e as u32, val: v as u32 as u64 })
                }
                None => Err(yyerror(s, "parameter number too large", p, e)),
            };
        }
        // dolqdelim / dolqfailed
        let mut e = p + 1;
        if is_ident_start(c1) {
            e += 1;
            while e < n && is_dolq_cont(s[e]) { e += 1; }
            if e >= n || s[e] != b'$' {
                // dolqfailed: yyless(1), return '$'
                self.pos = p + 1;
                return Ok(Tok { code: b'$' as u16, start: p as u32, end: (p + 1) as u32, val: 0 });
            }
        } else if c1 != b'$' {
            self.pos = p + 1;
            return Ok(Tok { code: b'$' as u16, start: p as u32, end: (p + 1) as u32, val: 0 });
        }
        let tag = &s[p..=e];
        let body = e + 1;
        let mut i = body;
        loop {
            match memchr::memchr(b'$', &s[i..]) {
                None => return Err(yyerror(s, "unterminated dollar-quoted string", p, n)),
                Some(k) => i += k,
            }
            if s[i..].starts_with(tag) {
                self.pos = i + tag.len();
                let _ = sb;
                return Ok(Tok { code: tok::SCONST, start: p as u32, end: self.pos as u32, val: Str::src(body, i - body).0 });
            }
            i += 1;
        }
    }

    /// Quoted identifier "..." (or U&"..." when `uni`)
    fn qident(&mut self, p: usize, body: usize, uni: bool, sb: &mut Vec<u8>) -> Result<Tok, Box<LexErr>> {
        let s = self.src;
        let n = s.len();
        let mut i = body;
        let mut seg_start = body;
        let mut copied: Option<usize> = None; // sb offset if we had to copy
        loop {
            let q = match memchr::memchr(b'"', &s[i..]) {
                None => return Err(yyerror(s, "unterminated quoted identifier", p, n)),
                Some(k) => i + k,
            };
            if q + 1 < n && s[q + 1] == b'"' {
                let off = *copied.get_or_insert(sb.len());
                let _ = off;
                sb.extend_from_slice(&s[seg_start..q]);
                sb.push(b'"');
                i = q + 2;
                seg_start = i;
                continue;
            }
            // closing quote
            let end = q + 1;
            self.pos = end;
            let (val, len) = match copied {
                None => (Str::src(body, q - body), q - body),
                Some(off) => {
                    sb.extend_from_slice(&s[seg_start..q]);
                    (Str::buf(off, sb.len() - off), sb.len() - off)
                }
            };
            if len == 0 {
                return Err(yyerror(s, "zero-length delimited identifier", p, end));
            }
            if uni {
                return Ok(Tok { code: tok::UIDENT, start: p as u32, end: end as u32, val: val.0 });
            }
            let val = if len >= NAMEDATALEN {
                let bytes = val.get(s, sb).to_vec();
                let cl = mbcliplen(&bytes, NAMEDATALEN - 1);
                let off = sb.len();
                sb.extend_from_slice(&bytes[..cl]);
                Str::buf(off, cl)
            } else { val };
            return Ok(Tok { code: tok::IDENT, start: p as u32, end: end as u32, val: val.0 });
        }
    }

    /// All single-quoted string forms.  `p` = token start, `body` = after opening quote.
    fn string(&mut self, p: usize, body: usize, kind: StrKind, sb: &mut Vec<u8>) -> Result<Tok, Box<LexErr>> {
        let s = self.src;
        let n = s.len();
        match kind {
            StrKind::Q | StrKind::US => {
                // fast path: span with no doubling/continuation
                let mut i = body;
                let mut copied: Option<usize> = None;
                let mut seg = body;
                loop {
                    let q = match memchr::memchr(b'\'', &s[i..]) {
                        None => return Err(yyerror(s, "unterminated quoted string", p, n)),
                        Some(k) => i + k,
                    };
                    if q + 1 < n && s[q + 1] == b'\'' {
                        if copied.is_none() { copied = Some(sb.len()); }
                        sb.extend_from_slice(&s[seg..q]);
                        sb.push(b'\'');
                        i = q + 2;
                        seg = i;
                        continue;
                    }
                    if let Some(c) = self.quote_continue(q + 1) {
                        if copied.is_none() { copied = Some(sb.len()); }
                        sb.extend_from_slice(&s[seg..q]);
                        i = c;
                        seg = c;
                        continue;
                    }
                    let end = q + 1;
                    self.pos = end;
                    let val = match copied {
                        None => Str::src(body, q - body),
                        Some(off) => {
                            sb.extend_from_slice(&s[seg..q]);
                            Str::buf(off, sb.len() - off)
                        }
                    };
                    let code = if kind == StrKind::Q { tok::SCONST } else { tok::USCONST };
                    return Ok(Tok { code, start: p as u32, end: end as u32, val: val.0 });
                }
            }
            StrKind::B | StrKind::X => {
                let off = sb.len();
                sb.push(if kind == StrKind::B { b'b' } else { b'x' });
                let mut i = body;
                loop {
                    let q = match memchr::memchr(b'\'', &s[i..]) {
                        None => {
                            let m = if kind == StrKind::B { "unterminated bit string literal" } else { "unterminated hexadecimal string literal" };
                            return Err(yyerror(s, m, p, n));
                        }
                        Some(k) => i + k,
                    };
                    sb.extend_from_slice(&s[i..q]);
                    if let Some(c) = self.quote_continue(q + 1) { i = c; continue; }
                    self.pos = q + 1;
                    let code = if kind == StrKind::B { tok::BCONST } else { tok::XCONST };
                    return Ok(Tok { code, start: p as u32, end: (q + 1) as u32, val: Str::buf(off, sb.len() - off).0 });
                }
            }
            StrKind::E => self.estring(p, body, sb),
        }
    }

    fn estring(&mut self, p: usize, body: usize, sb: &mut Vec<u8>) -> Result<Tok, Box<LexErr>> {
        let s = self.src;
        let n = s.len();
        let off = sb.len();
        let mut saw_non_ascii = false;
        let mut i = body;
        let mut utf16_first: u32 = 0; // nonzero => in xeu state
        loop {
            if utf16_first != 0 {
                // <xeu>: need \uXXXX / \UXXXXXXXX second surrogate
                if i >= n { return Err(yyerror(s, "invalid Unicode surrogate pair", n, n)); }
                if s[i] == b'\\' && matches!(self.at(i + 1), b'u' | b'U') {
                    let need = if s[i + 1] == b'u' { 4 } else { 8 };
                    let mut k = 0;
                    while k < need && self.at(i + 2 + k).is_ascii_hexdigit() { k += 1; }
                    if k == need {
                        let c = u32::from_str_radix(std::str::from_utf8(&s[i + 2..i + 2 + need]).unwrap(), 16).unwrap_or(u32::MAX);
                        let e = i + 2 + need;
                        if !(0xDC00..=0xDFFF).contains(&c) { return Err(yyerror(s, "invalid Unicode surrogate pair", i, e)); }
                        let cp = ((utf16_first & 0x3FF) << 10) + 0x10000 + (c & 0x3FF);
                        if !(cp > 0 && cp <= 0x10FFFF) { return Err(yyerror(s, "invalid Unicode escape value", i, e)); }
                        push_utf8(sb, cp);
                        utf16_first = 0;
                        i = e;
                        continue;
                    }
                    return Err(errpos(s, "invalid Unicode escape", i));
                }
                return Err(yyerror(s, "invalid Unicode surrogate pair", i, i + 1));
            }
            if i >= n { return Err(yyerror(s, "unterminated quoted string", p, n)); }
            let c = s[i];
            if c == b'\'' {
                if i + 1 < n && s[i + 1] == b'\'' { sb.push(b'\''); i += 2; continue; }
                if let Some(cc) = self.quote_continue(i + 1) { i = cc; continue; }
                let end = i + 1;
                if saw_non_ascii { verify_utf8(&sb[off..])?; }
                self.pos = end;
                return Ok(Tok { code: tok::SCONST, start: p as u32, end: end as u32, val: Str::buf(off, sb.len() - off).0 });
            }
            if c != b'\\' {
                // xeinside [^\\']+
                let mut j = i + 1;
                while j < n && s[j] != b'\\' && s[j] != b'\'' { j += 1; }
                sb.extend_from_slice(&s[i..j]);
                i = j;
                continue;
            }
            // backslash escapes
            if i + 1 >= n {
                // <xe>. : the lone backslash
                sb.push(b'\\');
                i += 1;
                continue;
            }
            let c1 = s[i + 1];
            match c1 {
                b'u' | b'U' => {
                    let need = if c1 == b'u' { 4 } else { 8 };
                    let mut k = 0;
                    while k < need && self.at(i + 2 + k).is_ascii_hexdigit() { k += 1; }
                    if k < need { return Err(errpos(s, "invalid Unicode escape", i)); }
                    let e = i + 2 + need;
                    let cv = u64::from_str_radix(std::str::from_utf8(&s[i + 2..e]).unwrap(), 16).unwrap();
                    let cv = cv.min(u32::MAX as u64) as u32;
                    if (0xD800..=0xDBFF).contains(&cv) {
                        utf16_first = cv;
                    } else if (0xDC00..=0xDFFF).contains(&cv) {
                        return Err(yyerror(s, "invalid Unicode surrogate pair", i, e));
                    } else {
                        if !(cv > 0 && cv <= 0x10FFFF) { return Err(yyerror(s, "invalid Unicode escape value", i, e)); }
                        push_utf8(sb, cv);
                    }
                    i = e;
                }
                b'0'..=b'7' => {
                    let mut j = i + 1;
                    let mut v: u32 = 0;
                    while j < n && j < i + 4 && (b'0'..=b'7').contains(&s[j]) { v = v * 8 + (s[j] - b'0') as u32; j += 1; }
                    let b = v as u8;
                    sb.push(b);
                    if b == 0 || b >= 0x80 { saw_non_ascii = true; }
                    i = j;
                }
                b'x' if self.at(i + 2).is_ascii_hexdigit() => {
                    let mut j = i + 2;
                    let mut v: u32 = 0;
                    while j < n && j < i + 4 && s[j].is_ascii_hexdigit() { v = v * 16 + hexval(s[j]); j += 1; }
                    let b = v as u8;
                    sb.push(b);
                    if b == 0 || b >= 0x80 { saw_non_ascii = true; }
                    i = j;
                }
                _ => {
                    // xeescape [\\][^0-7]
                    let b = match c1 { b'b' => 8, b'f' => 0x0c, b'n' => b'\n', b'r' => b'\r', b't' => b'\t', b'v' => 0x0b, o => o };
                    if c1 >= 0x80 { saw_non_ascii = true; }
                    sb.push(b);
                    i += 2;
                }
            }
        }
    }
}

#[inline]
fn two_char_op(a: u8, b: u8) -> Option<u16> {
    match (a, b) {
        (b'=', b'>') => Some(tok::EQUALS_GREATER),
        (b'>', b'=') => Some(tok::GREATER_EQUALS),
        (b'<', b'=') => Some(tok::LESS_EQUALS),
        (b'<', b'>') | (b'!', b'=') => Some(tok::NOT_EQUALS),
        _ => None,
    }
}

fn int_literal(s: &[u8], p: usize, e: usize) -> Tok {
    match strtoint32(&s[p..e]) {
        Some(v) => Tok { code: tok::ICONST, start: p as u32, end: e as u32, val: v as u32 as u64 },
        None => Tok { code: tok::FCONST, start: p as u32, end: e as u32, val: Str::src(p, e - p).0 },
    }
}

/// downcase_truncate_identifier(..., warn=true) for UTF8
#[inline]
fn downcase_truncate(s: &[u8], p: usize, e: usize, upper: bool, sb: &mut Vec<u8>) -> Str {
    let len = e - p;
    if !upper && len < NAMEDATALEN { return Str::src(p, len); }
    let t = &s[p..e];
    let l = if len >= NAMEDATALEN { mbcliplen(t, NAMEDATALEN - 1) } else { len };
    let off = sb.len();
    sb.extend(t[..l].iter().map(|c| c.to_ascii_lowercase()));
    Str::buf(off, l)
}

fn memchr0(s: &[u8]) -> usize { memchr::memchr(0, s).unwrap_or(s.len()) }

// ---------------------------------------------------------------------------
// base_yylex filter

pub struct Scanner<'a> {
    pub core: Lexer<'a>,
    la: Option<Tok>,
}

impl<'a> Scanner<'a> {
    pub fn new(src: &'a [u8]) -> Self { Scanner { core: Lexer::new(src), la: None } }
    #[inline]
    pub fn src(&self) -> &'a [u8] { self.core.src }

    #[inline]
    pub fn next(&mut self, sb: &mut Vec<u8>) -> Result<Tok, Box<LexErr>> {
        let mut cur = match self.la.take() {
            Some(t) => t,
            None => self.core.next(sb)?,
        };
        match cur.code {
            tok::FORMAT | tok::NOT | tok::NULLS_P | tok::WITH | tok::WITHOUT => {
                let nx = self.core.next(sb)?;
                let nc = nx.code;
                cur.code = match cur.code {
                    tok::FORMAT if nc == tok::JSON => tok::FORMAT_LA,
                    tok::NOT if matches!(nc, tok::BETWEEN | tok::IN_P | tok::LIKE | tok::ILIKE | tok::SIMILAR) => tok::NOT_LA,
                    tok::NULLS_P if matches!(nc, tok::FIRST_P | tok::LAST_P) => tok::NULLS_LA,
                    tok::WITH if matches!(nc, tok::TIME | tok::ORDINALITY) => tok::WITH_LA,
                    tok::WITHOUT if nc == tok::TIME => tok::WITHOUT_LA,
                    c => c,
                };
                self.la = Some(nx);
                Ok(cur)
            }
            tok::UIDENT | tok::USCONST => self.unicode(cur, sb),
            _ => Ok(cur),
        }
    }

    #[cold]
    #[inline(never)]
    fn unicode(&mut self, mut cur: Tok, sb: &mut Vec<u8>) -> Result<Tok, Box<LexErr>> {
        let src = self.core.src;
        let nx = self.core.next(sb)?;
        let esc;
        if nx.code == tok::UESCAPE {
            let third = self.core.next(sb)?;
            if third.code != tok::SCONST {
                return Err(yyerror(src, "UESCAPE must be followed by a simple string literal", third.start as usize, third.end as usize));
            }
            let es = Str(third.val).get(src, sb);
            if es.len() != 1 || !check_uescapechar(es[0]) {
                return Err(yyerror(src, "invalid Unicode escape character", third.start as usize, third.end as usize));
            }
            esc = es[0];
            cur.end = third.end;
        } else {
            esc = b'\\';
            self.la = Some(nx);
        }
        let v = str_udeescape(src, Str(cur.val), esc, cur.start as usize, sb)?;
        if cur.code == tok::UIDENT {
            let b = v.get(src, sb);
            let v = if b.len() >= NAMEDATALEN {
                let cl = mbcliplen(b, NAMEDATALEN - 1);
                let o = v.0 as u32 as usize;
                Str::buf(o, cl)
            } else { v };
            cur.val = v.0;
            cur.code = tok::IDENT;
        } else {
            cur.val = v.0;
            cur.code = tok::SCONST;
        }
        Ok(cur)
    }
}

fn check_uescapechar(c: u8) -> bool {
    !(c.is_ascii_hexdigit() || c == b'+' || c == b'\'' || c == b'"' || is_space(c))
}

fn str_udeescape(src: &[u8], val: Str, esc: u8, position: usize, sb: &mut Vec<u8>) -> Result<Str, Box<LexErr>> {
    let input = val.get(src, sb).to_vec();
    let off = sb.len();
    let at = |i: usize| -> u8 { if i < input.len() { input[i] } else { 0 } };
    let mut pair_first: u32 = 0;
    let mut i = 0;
    let errp = |i: usize| -> i32 { cursor_at(src, i + position + 3) };
    let invalid_pair = |i: usize| -> Box<LexErr> { Box::new(LexErr { msg: "invalid Unicode surrogate pair".as_bytes().to_vec(), cursor: errp(i) }) };
    while i < input.len() {
        if input[i] == esc {
            let mut take = |cnt: usize, start: usize, sb: &mut Vec<u8>, pair_first: &mut u32| -> Result<(), Box<LexErr>> {
                let mut u: u32 = 0;
                for k in 0..cnt { u = (u << 4) + hexval(input[start + k]); }
                if !(u > 0 && u <= 0x10FFFF) {
                    return Err(Box::new(LexErr { msg: "invalid Unicode escape value".as_bytes().to_vec(), cursor: errp(i) }));
                }
                if *pair_first != 0 {
                    if (0xDC00..=0xDFFF).contains(&u) {
                        u = ((*pair_first & 0x3FF) << 10) + 0x10000 + (u & 0x3FF);
                        *pair_first = 0;
                    } else { return Err(invalid_pair(i)); }
                } else if (0xDC00..=0xDFFF).contains(&u) { return Err(invalid_pair(i)); }
                if (0xD800..=0xDBFF).contains(&u) { *pair_first = u; } else { push_utf8(sb, u); }
                Ok(())
            };
            if at(i + 1) == esc {
                if pair_first != 0 { return Err(invalid_pair(i)); }
                sb.push(esc);
                i += 2;
            } else if (1..=4).all(|k| at(i + k).is_ascii_hexdigit()) {
                take(4, i + 1, sb, &mut pair_first)?;
                i += 5;
            } else if at(i + 1) == b'+' && (2..=7).all(|k| at(i + k).is_ascii_hexdigit()) {
                take(6, i + 2, sb, &mut pair_first)?;
                i += 8;
            } else {
                return Err(Box::new(LexErr { msg: "invalid Unicode escape".as_bytes().to_vec(), cursor: errp(i) }));
            }
        } else {
            if pair_first != 0 { return Err(invalid_pair(i)); }
            sb.push(input[i]);
            i += 1;
        }
    }
    if pair_first != 0 { return Err(invalid_pair(i)); }
    Ok(Str::buf(off, sb.len() - off))
}
