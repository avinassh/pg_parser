//! A parser for the C that gram.y's actions are written in, as the
//! manifest gives it: the subset they use and nothing more.
//!
//! The actions are small and regular. Statements are blocks, declarations
//! (`SelectStmt *n = makeNode(SelectStmt);`), expression statements,
//! `if`/`else`, `foreach`, one `switch` (`RoleId: RoleSpec`) and `break`.
//! Expressions are C's, minus what gram.y never writes (no compound
//! literals, no function pointers, no `goto`). Placeholders replace Bison's
//! `$$`, `$n` and `@n` and carry the `%union` member of each value:
//! `«$$:node»`, `«$2:list»`, `«@1»` (`pg-grammar-tables`' README).
//!
//! Anything else is an error naming the construct, and the action is then
//! left to a hand port.

use std::fmt;

/// A C token.
#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    Int(i64),
    /// One string literal, or several adjacent ones joined, with escapes
    /// decoded.
    Str(Vec<u8>),
    Char(u8),
    /// `«$$:member»` (`n == None`) or `«$n:member»`.
    Dollar {
        n: Option<u32>,
        member: String,
    },
    /// `«@$»` (`None`) or `«@n»`.
    At(Option<u32>),
    Punct(&'static str),
}

impl fmt::Display for Tok {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Tok::Ident(s) => write!(f, "{s}"),
            Tok::Int(i) => write!(f, "{i}"),
            Tok::Str(s) => write!(f, "{:?}", String::from_utf8_lossy(s)),
            Tok::Char(c) => write!(f, "'{}'", *c as char),
            Tok::Dollar { n: None, member } => write!(f, "$$:{member}"),
            Tok::Dollar { n: Some(n), member } => write!(f, "${n}:{member}"),
            Tok::At(None) => write!(f, "@$"),
            Tok::At(Some(n)) => write!(f, "@{n}"),
            Tok::Punct(p) => write!(f, "{p}"),
        }
    }
}

/// Punctuators, longest first so that the first match is the longest.
const PUNCTS: &[&str] = &[
    "<<=", ">>=", "...", "->", "++", "--", "&&", "||", "==", "!=", "<=", ">=", "<<", ">>", "+=",
    "-=", "*=", "/=", "%=", "&=", "|=", "^=", "{", "}", "(", ")", "[", "]", ";", ",", "=", "<",
    ">", "+", "-", "*", "/", "%", "&", "|", "^", "!", "~", "?", ":", ".",
];

/// Split action text into tokens, dropping comments.
pub fn tokenize(text: &str) -> Result<Vec<Tok>, String> {
    let b = text.as_bytes();
    let mut i = 0;
    let mut out: Vec<Tok> = Vec::new();
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if b[i..].starts_with(b"/*") {
            let end = text[i + 2..].find("*/").ok_or("unterminated comment")?;
            i += 2 + end + 2;
        } else if b[i..].starts_with(b"//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if text[i..].starts_with('«') {
            let end = text[i..].find('»').ok_or("unterminated placeholder")?;
            let inner = &text[i + '«'.len_utf8()..i + end];
            i += end + '»'.len_utf8();
            out.push(placeholder(inner)?);
        } else if c == b'_' || c.is_ascii_alphabetic() {
            let start = i;
            while i < b.len() && (b[i] == b'_' || b[i].is_ascii_alphanumeric()) {
                i += 1;
            }
            out.push(Tok::Ident(text[start..i].to_string()));
        } else if c.is_ascii_digit() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric()) {
                i += 1;
            }
            out.push(Tok::Int(int_literal(&text[start..i])?));
        } else if c == b'"' {
            let (s, next) = string_literal(b, i)?;
            i = next;
            if let Some(Tok::Str(prev)) = out.last_mut() {
                prev.extend_from_slice(&s);
            } else {
                out.push(Tok::Str(s));
            }
        } else if c == b'\'' {
            let (s, next) = quoted(b, i, b'\'')?;
            i = next;
            if s.len() != 1 {
                return Err(format!("character literal of {} bytes", s.len()));
            }
            out.push(Tok::Char(s[0]));
        } else if let Some(p) = PUNCTS.iter().find(|p| b[i..].starts_with(p.as_bytes())) {
            out.push(Tok::Punct(p));
            i += p.len();
        } else {
            return Err(format!(
                "unexpected character {:?}",
                text[i..].chars().next()
            ));
        }
    }
    Ok(out)
}

fn placeholder(inner: &str) -> Result<Tok, String> {
    let num = |s: &str| -> Result<Option<u32>, String> {
        if s == "$" {
            Ok(None)
        } else {
            s.parse()
                .map(Some)
                .map_err(|_| format!("bad placeholder «{inner}»"))
        }
    };
    if let Some(rest) = inner.strip_prefix('@') {
        Ok(Tok::At(num(rest)?))
    } else if let Some(rest) = inner.strip_prefix('$') {
        let (n, member) = rest
            .split_once(':')
            .ok_or_else(|| format!("placeholder «{inner}» without a %union member"))?;
        Ok(Tok::Dollar {
            n: num(n)?,
            member: member.to_string(),
        })
    } else {
        Err(format!("bad placeholder «{inner}»"))
    }
}

fn int_literal(s: &str) -> Result<i64, String> {
    let digits = s.trim_end_matches(['L', 'l', 'U', 'u']);
    let parsed = if let Some(hex) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        i64::from_str_radix(hex, 16)
    } else if digits.len() > 1 && digits.starts_with('0') {
        i64::from_str_radix(&digits[1..], 8)
    } else {
        digits.parse()
    };
    parsed.map_err(|_| format!("bad integer literal {s}"))
}

fn string_literal(b: &[u8], i: usize) -> Result<(Vec<u8>, usize), String> {
    quoted(b, i, b'"')
}

/// A quoted literal starting at `b[i] == q`, with C's escapes decoded.
fn quoted(b: &[u8], mut i: usize, q: u8) -> Result<(Vec<u8>, usize), String> {
    i += 1;
    let mut out = Vec::new();
    loop {
        let c = *b.get(i).ok_or("unterminated literal")?;
        i += 1;
        if c == q {
            return Ok((out, i));
        }
        if c != b'\\' {
            out.push(c);
            continue;
        }
        let e = *b.get(i).ok_or("unterminated literal")?;
        i += 1;
        out.push(match e {
            b'n' => b'\n',
            b't' => b'\t',
            b'r' => b'\r',
            b'\\' => b'\\',
            b'\'' => b'\'',
            b'"' => b'"',
            b'0' => 0,
            _ => return Err(format!("unsupported escape \\{}", e as char)),
        });
    }
}

/// A C type as declarations and casts spell it: a base name (with
/// `struct` dropped) and the number of `*`s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CType {
    pub base: String,
    pub ptr: u8,
    pub is_const: bool,
}

impl fmt::Display for CType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_const {
            write!(f, "const ")?;
        }
        write!(f, "{}", self.base)?;
        for _ in 0..self.ptr {
            write!(f, " *")?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Ident(String),
    Int(i64),
    Str(Vec<u8>),
    Char(u8),
    /// `$$` (`None`) or `$n`, with its `%union` member.
    Dollar(Option<u32>, String),
    /// `@$` (`None`) or `@n`.
    At(Option<u32>),
    /// A call of a named function or function-like macro. Type arguments
    /// (`makeNode(SelectStmt)`) are `Ident`s.
    Call(String, Vec<Expr>),
    /// `e->field` (`arrow`) or `e.field`.
    Field(Box<Expr>, String, bool),
    Index(Box<Expr>, Box<Expr>),
    Unary(&'static str, Box<Expr>),
    /// `e++` / `e--`.
    Postfix(&'static str, Box<Expr>),
    Cast(CType, Box<Expr>),
    Sizeof(CType),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    /// `a = b`, `a |= b`, ...: the operator without `=` (empty for `=`).
    Assign(&'static str, Box<Expr>, Box<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    /// The comma operator; gram.y only writes it inside `ereport(...)`.
    Comma(Vec<Expr>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    Block(Vec<Stmt>),
    Decl(CType, Vec<Declarator>),
    Expr(Expr),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    /// `foreach(cell, list) body`.
    Foreach(String, Expr, Box<Stmt>),
    /// `switch (e) { case A: ... }`: the case labels (`None` for
    /// `default`) and the statements up to the next label.
    Switch(Expr, Vec<(Option<Expr>, Vec<Stmt>)>),
    Break,
    Empty,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Declarator {
    pub name: String,
    pub ptr: u8,
    pub init: Option<Expr>,
}

/// Parse an action's text (one brace-enclosed block).
pub fn parse_action(text: &str, is_type: &dyn Fn(&str) -> bool) -> Result<Stmt, String> {
    let toks = tokenize(text)?;
    let mut p = Parser {
        toks,
        pos: 0,
        is_type,
    };
    let s = p.stmt()?;
    if p.pos != p.toks.len() {
        return Err(format!("text after the action's block: {}", p.toks[p.pos]));
    }
    match s {
        Stmt::Block(_) => Ok(s),
        _ => Err("an action that is not a block".into()),
    }
}

struct Parser<'a> {
    toks: Vec<Tok>,
    pos: usize,
    is_type: &'a dyn Fn(&str) -> bool,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn peek_at(&self, k: usize) -> Option<&Tok> {
        self.toks.get(self.pos + k)
    }

    fn is_punct(&self, p: &str) -> bool {
        matches!(self.peek(), Some(Tok::Punct(q)) if *q == p)
    }

    fn is_ident(&self, s: &str) -> bool {
        matches!(self.peek(), Some(Tok::Ident(q)) if q == s)
    }

    fn eat(&mut self, p: &str) -> bool {
        if self.is_punct(p) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, p: &str) -> Result<(), String> {
        if self.eat(p) {
            Ok(())
        } else {
            Err(format!(
                "expected `{p}`, found {}",
                self.peek()
                    .map_or("the end".to_string(), |t| format!("`{t}`"))
            ))
        }
    }

    fn ident(&mut self) -> Result<String, String> {
        match self.peek() {
            Some(Tok::Ident(s)) => {
                let s = s.clone();
                self.pos += 1;
                Ok(s)
            }
            other => Err(format!("expected a name, found {other:?}")),
        }
    }

    /// Does a type name start here (`const`, `struct`, or a known type)?
    fn at_type(&self, k: usize) -> bool {
        match self.peek_at(k) {
            Some(Tok::Ident(s)) => s == "const" || s == "struct" || (self.is_type)(s),
            _ => false,
        }
    }

    fn type_name(&mut self) -> Result<CType, String> {
        let mut is_const = false;
        if self.is_ident("const") {
            self.pos += 1;
            is_const = true;
        }
        if self.is_ident("struct") {
            self.pos += 1;
        }
        let base = self.ident()?;
        let mut ptr = 0;
        while self.eat("*") {
            ptr += 1;
        }
        Ok(CType {
            base,
            ptr,
            is_const,
        })
    }

    fn stmt(&mut self) -> Result<Stmt, String> {
        if self.eat("{") {
            let mut body = Vec::new();
            while !self.eat("}") {
                if self.peek().is_none() {
                    return Err("unterminated block".into());
                }
                body.push(self.stmt()?);
            }
            return Ok(Stmt::Block(body));
        }
        if self.eat(";") {
            return Ok(Stmt::Empty);
        }
        if self.is_ident("if") {
            self.pos += 1;
            self.expect("(")?;
            let cond = self.expr()?;
            self.expect(")")?;
            let then = self.stmt()?;
            let els = if self.is_ident("else") {
                self.pos += 1;
                Some(Box::new(self.stmt()?))
            } else {
                None
            };
            return Ok(Stmt::If(cond, Box::new(then), els));
        }
        if self.is_ident("foreach") {
            self.pos += 1;
            self.expect("(")?;
            let cell = self.ident()?;
            self.expect(",")?;
            let list = self.assignment()?;
            self.expect(")")?;
            let body = self.stmt()?;
            return Ok(Stmt::Foreach(cell, list, Box::new(body)));
        }
        if self.is_ident("switch") {
            self.pos += 1;
            self.expect("(")?;
            let e = self.expr()?;
            self.expect(")")?;
            self.expect("{")?;
            let mut arms: Vec<(Option<Expr>, Vec<Stmt>)> = Vec::new();
            while !self.eat("}") {
                if self.is_ident("case") {
                    self.pos += 1;
                    let label = self.conditional()?;
                    self.expect(":")?;
                    arms.push((Some(label), Vec::new()));
                } else if self.is_ident("default") {
                    self.pos += 1;
                    self.expect(":")?;
                    arms.push((None, Vec::new()));
                } else {
                    let s = self.stmt()?;
                    arms.last_mut()
                        .ok_or("a statement before the first case label")?
                        .1
                        .push(s);
                }
            }
            return Ok(Stmt::Switch(e, arms));
        }
        if self.is_ident("break") {
            self.pos += 1;
            self.expect(";")?;
            return Ok(Stmt::Break);
        }
        for kw in [
            "return", "while", "for", "do", "goto", "continue", "else", "case",
        ] {
            if self.is_ident(kw) {
                return Err(format!("unsupported statement `{kw}`"));
            }
        }
        // A declaration starts with a type name followed by a declarator
        // (`T *n`, `T n`), which no expression statement in gram.y does.
        if self.at_type(0)
            && (matches!(self.peek_at(1), Some(Tok::Punct("*")))
                || matches!(self.peek_at(1), Some(Tok::Ident(_))))
        {
            let ty = self.type_name()?;
            let mut decls = Vec::new();
            // `type_name` took the first declarator's `*`s.
            let mut ptr = ty.ptr;
            loop {
                let name = self.ident()?;
                let init = if self.eat("=") {
                    Some(self.assignment()?)
                } else {
                    None
                };
                decls.push(Declarator { name, ptr, init });
                if !self.eat(",") {
                    break;
                }
                ptr = 0;
                while self.eat("*") {
                    ptr += 1;
                }
            }
            self.expect(";")?;
            let base = CType { ptr: 0, ..ty };
            return Ok(Stmt::Decl(base, decls));
        }
        let e = self.expr()?;
        self.expect(";")?;
        Ok(Stmt::Expr(e))
    }

    /// `expr`: assignments joined by the comma operator.
    fn expr(&mut self) -> Result<Expr, String> {
        let first = self.assignment()?;
        if !self.is_punct(",") {
            return Ok(first);
        }
        let mut all = vec![first];
        while self.eat(",") {
            all.push(self.assignment()?);
        }
        Ok(Expr::Comma(all))
    }

    fn assignment(&mut self) -> Result<Expr, String> {
        let lhs = self.conditional()?;
        for (p, op) in [
            ("=", ""),
            ("|=", "|"),
            ("&=", "&"),
            ("+=", "+"),
            ("-=", "-"),
            ("*=", "*"),
            ("<<=", "<<"),
            (">>=", ">>"),
            ("^=", "^"),
        ] {
            if self.eat(p) {
                let rhs = self.assignment()?;
                return Ok(Expr::Assign(op, Box::new(lhs), Box::new(rhs)));
            }
        }
        Ok(lhs)
    }

    fn conditional(&mut self) -> Result<Expr, String> {
        let c = self.binary(0)?;
        if self.eat("?") {
            let a = self.expr()?;
            self.expect(":")?;
            let b = self.conditional()?;
            return Ok(Expr::Cond(Box::new(c), Box::new(a), Box::new(b)));
        }
        Ok(c)
    }

    /// Binary operators by C's precedence, lowest first.
    fn binary(&mut self, level: usize) -> Result<Expr, String> {
        const LEVELS: &[&[&str]] = &[
            &["||"],
            &["&&"],
            &["|"],
            &["^"],
            &["&"],
            &["==", "!="],
            &["<", ">", "<=", ">="],
            &["<<", ">>"],
            &["+", "-"],
            &["*", "/", "%"],
        ];
        if level == LEVELS.len() {
            return self.unary();
        }
        let mut lhs = self.binary(level + 1)?;
        'outer: loop {
            for op in LEVELS[level] {
                if self.is_punct(op) {
                    self.pos += 1;
                    let rhs = self.binary(level + 1)?;
                    lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
                    continue 'outer;
                }
            }
            return Ok(lhs);
        }
    }

    fn unary(&mut self) -> Result<Expr, String> {
        for op in ["!", "-", "~", "*", "&", "++", "--", "+"] {
            if self.is_punct(op) {
                self.pos += 1;
                let e = self.unary()?;
                let op: &'static str = PUNCTS.iter().find(|p| **p == op).copied().unwrap_or("?");
                return Ok(Expr::Unary(op, Box::new(e)));
            }
        }
        if self.is_punct("(") && self.at_type(1) {
            // A cast: `(T *) e`.
            let save = self.pos;
            self.pos += 1;
            let ty = self.type_name()?;
            if self.eat(")") {
                let e = self.unary()?;
                return Ok(Expr::Cast(ty, Box::new(e)));
            }
            self.pos = save;
        }
        if self.is_ident("sizeof") {
            self.pos += 1;
            self.expect("(")?;
            let ty = self.type_name()?;
            self.expect(")")?;
            return Ok(Expr::Sizeof(ty));
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Result<Expr, String> {
        let mut e = self.primary()?;
        loop {
            if self.eat("(") {
                let Expr::Ident(name) = e else {
                    return Err("a call through an expression".into());
                };
                let mut args = Vec::new();
                if !self.eat(")") {
                    loop {
                        args.push(self.assignment()?);
                        if self.eat(")") {
                            break;
                        }
                        self.expect(",")?;
                    }
                }
                e = Expr::Call(name, args);
            } else if self.eat("->") {
                let f = self.ident()?;
                e = Expr::Field(Box::new(e), f, true);
            } else if self.eat(".") {
                let f = self.ident()?;
                e = Expr::Field(Box::new(e), f, false);
            } else if self.eat("[") {
                let i = self.expr()?;
                self.expect("]")?;
                e = Expr::Index(Box::new(e), Box::new(i));
            } else if self.eat("++") {
                e = Expr::Postfix("++", Box::new(e));
            } else if self.eat("--") {
                e = Expr::Postfix("--", Box::new(e));
            } else {
                return Ok(e);
            }
        }
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let t = self.peek().cloned().ok_or("unexpected end of action")?;
        self.pos += 1;
        Ok(match t {
            Tok::Ident(s) => Expr::Ident(s),
            Tok::Int(i) => Expr::Int(i),
            Tok::Str(s) => Expr::Str(s),
            Tok::Char(c) => Expr::Char(c),
            Tok::Dollar { n, member } => Expr::Dollar(n, member),
            Tok::At(n) => Expr::At(n),
            Tok::Punct("(") => {
                let e = self.expr()?;
                self.expect(")")?;
                e
            }
            other => return Err(format!("unexpected `{other}`")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types(s: &str) -> bool {
        matches!(
            s,
            "Node" | "List" | "SelectStmt" | "int" | "ListCell" | "char"
        )
    }

    #[test]
    fn parses_a_typical_action() {
        let text = "{\n\tSelectStmt *n = makeNode(SelectStmt);\n\tn->targetList = «$2:list»; /* c */\n\t«$$:node» = (Node *) n;\n}";
        let s = parse_action(text, &types).unwrap();
        let Stmt::Block(body) = s else { panic!() };
        assert_eq!(body.len(), 3);
        assert_eq!(
            body[0],
            Stmt::Decl(
                CType {
                    base: "SelectStmt".into(),
                    ptr: 0,
                    is_const: false
                },
                vec![Declarator {
                    name: "n".into(),
                    ptr: 1,
                    init: Some(Expr::Call(
                        "makeNode".into(),
                        vec![Expr::Ident("SelectStmt".into())]
                    )),
                }]
            )
        );
        assert!(matches!(&body[2], Stmt::Expr(Expr::Assign("", l, r))
            if **l == Expr::Dollar(None, "node".into())
            && matches!(&**r, Expr::Cast(t, _) if t.base == "Node" && t.ptr == 1)));
    }

    #[test]
    fn precedence_and_adjacent_strings() {
        let s = parse_action("{ x = a | b == c && \"a\" \"b\"[0] ? 1 : 2; }", &types).unwrap();
        let Stmt::Block(body) = s else { panic!() };
        let Stmt::Expr(Expr::Assign(_, _, r)) = &body[0] else {
            panic!()
        };
        let Expr::Cond(c, _, _) = &**r else { panic!() };
        assert!(matches!(&**c, Expr::Binary("&&", _, _)));
    }

    #[test]
    fn ereport_and_foreach() {
        let text = "{ ListCell *lc; foreach(lc, «$1:list») { if (!x) ereport(ERROR, (errcode(E), errmsg(\"m %s\", y), parser_errposition(«@1»))); } }";
        let s = parse_action(text, &types).unwrap();
        let Stmt::Block(body) = s else { panic!() };
        assert!(matches!(&body[1], Stmt::Foreach(c, _, _) if c == "lc"));
    }
}
