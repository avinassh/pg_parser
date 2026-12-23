//! Type-directed translation of one action from C to Rust.
//!
//! Every C expression gets a [`Ty`]: the C type it has, and how its value
//! is represented in Rust (`Option<NodeId>` or `Id<T>`, in an `Option` or
//! not). Assignments and calls convert values to the type the target needs
//! ([`Fx::conv`]), as C converts implicitly, except that a node pointer
//! converted to a concrete node type is checked (`cast`) rather than
//! trusted. Whatever the translator does not understand is an error, and
//! the action is then left to a hand port: it never guesses.
//!
//! Calls that need `&mut Cx` are evaluated into temporaries in C's order,
//! because Rust does not allow `f(cx, g(cx))`. Operands that C evaluates
//! only sometimes (the right of `&&` and `||`, the arms of `?:`) keep their
//! calls inside the branch that runs them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write as _;

use super::cparse::{CType, Expr, Stmt};
use super::env::{Env, ExtraConst, Helper};
use crate::gen_ast::{FieldKind, NodeModel};

type R<T> = Result<T, String>;

/// The type of a value: its C type and its Rust representation.
#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    /// A node pointer. `of` is the concrete C node type when known
    /// (`None` for `Node *` and `Expr *`); `typed` means the Rust value is
    /// an `Id<T>` rather than a `NodeId`; `null` means it is an `Option`.
    Node {
        of: Option<String>,
        typed: bool,
        null: bool,
    },
    /// `void *` from `linitial`, `lfirst` and friends: an
    /// `Option<NodeId>` that converts to any pointer type, as in C.
    Elem,
    List,
    /// `char *`: `Option<StrId>`, or `StrId` where it cannot be NULL.
    Str {
        null: bool,
    },
    /// A C string literal; its code is a Rust `&'static str` literal.
    Lit,
    /// A `<keyword>` value: `KeywordId`.
    Kw,
    /// A Rust integer type (`"i32"`, `"u8"`, ...).
    Int(&'static str),
    /// An integer constant expression, which adapts to the other side.
    IntLit(i64),
    Bool,
    /// A C enum, by C name.
    Enum(String),
    Loc,
    /// `ListCell *`.
    Cell,
    /// A pointer to a gram.y private struct, by C name:
    /// `Option<PrivId<T>>`.
    Priv(String),
    /// `NULL` or `NIL`.
    Null,
    Void,
}

impl Ty {
    fn node(of: Option<&str>, typed: bool, null: bool) -> Ty {
        Ty::Node {
            of: of.map(str::to_string),
            typed,
            null,
        }
    }

    fn any_node() -> Ty {
        Ty::node(None, false, true)
    }
}

/// A translated expression.
#[derive(Clone, Debug)]
pub struct Val {
    pub code: String,
    pub ty: Ty,
}

impl Val {
    fn new(code: impl Into<String>, ty: Ty) -> Val {
        Val {
            code: code.into(),
            ty,
        }
    }
}

/// One `%union` member as the translator sees it.
#[derive(Clone, Debug)]
pub struct Member {
    pub name: String,
    /// The Rust name of its slot accessors: `Slot::<accessor>(v)`,
    /// `slot.as_<accessor>()`, `rhs.<accessor>(k)`.
    pub accessor: String,
    pub ty: Ty,
    pub c_type: CType,
}

/// The Rust name of a member's accessors.
pub fn accessor(member: &str) -> String {
    match member {
        // `rhs.into(k)` would read as the `Into` trait.
        "into" => "into_".to_string(),
        m => m.to_string(),
    }
}

/// The [`Ty`] of a `%union` member.
pub fn member_ty(env: &Env, c: &CType) -> R<Ty> {
    Ok(match (c.base.as_str(), c.ptr) {
        ("Node", 1) => Ty::any_node(),
        ("List", 1) => Ty::List,
        ("char", 1) if c.is_const => Ty::Kw,
        ("char", 1) => Ty::Str { null: true },
        ("int", 0) => Ty::Int("i32"),
        ("bool", 0) => Ty::Bool,
        ("char", 0) => Ty::Int("u8"),
        (t, 1) if env.node(t).is_some() => Ty::node(Some(t), false, true),
        (t, 1) if env.private.contains_key(t) => Ty::Priv(t.to_string()),
        (t, 0) if env.enum_c(t).is_some() => Ty::Enum(t.to_string()),
        _ => return Err(format!("%union member of type {c}")),
    })
}

/// The Rust type of a value of type `ty`.
pub fn rust_type(env: &Env, ty: &Ty) -> R<String> {
    Ok(match ty {
        Ty::Node {
            of,
            typed: true,
            null,
        } => {
            let t = of.as_deref().ok_or("typed node without a type")?;
            let r = &env
                .node(t)
                .ok_or_else(|| format!("no node type {t}"))?
                .rust_name;
            if *null {
                format!("Option<Id<{r}>>")
            } else {
                format!("Id<{r}>")
            }
        }
        Ty::Node { null: true, .. } | Ty::Elem => "Option<NodeId>".into(),
        Ty::Node { null: false, .. } => "NodeId".into(),
        Ty::List => "ListId".into(),
        Ty::Str { null: true } => "Option<StrId>".into(),
        Ty::Str { null: false } => "StrId".into(),
        Ty::Lit => "&'static str".into(),
        Ty::Kw => "KeywordId".into(),
        Ty::Int(t) => (*t).into(),
        Ty::IntLit(_) => "i32".into(),
        Ty::Bool => "bool".into(),
        Ty::Enum(e) => env
            .enum_c(e)
            .ok_or_else(|| format!("no enum {e}"))?
            .rust_name
            .clone(),
        Ty::Loc => "Loc".into(),
        Ty::Cell => "Cell".into(),
        Ty::Priv(s) => format!("Option<PrivId<{s}>>"),
        Ty::Null | Ty::Void => return Err(format!("no Rust type for {ty:?}")),
    })
}

/// The zero value of a type, for a C local declared without a value.
fn zero(env: &Env, ty: &Ty) -> R<String> {
    Ok(match ty {
        Ty::Node { null: true, .. } | Ty::Elem | Ty::Str { null: true } | Ty::Priv(_) => {
            "None".into()
        }
        Ty::List => "ListId::NIL".into(),
        Ty::Int(_) | Ty::IntLit(_) => "0".into(),
        Ty::Bool => "false".into(),
        Ty::Enum(_) => format!("{}::default()", rust_type(env, ty)?),
        Ty::Loc => "Loc(0)".into(),
        Ty::Cell => "Cell::default()".into(),
        _ => return Err(format!("no zero value for {ty:?}")),
    })
}

/// A C local.
#[derive(Clone, Debug)]
struct Local {
    rust: String,
    ty: Ty,
}

/// Where an assignment stores.
#[derive(Clone, Debug)]
enum Place {
    Yyval(String),
    Local(String, Ty),
    /// A node field: `cx.ast.get_mut(<base>).<path>`.
    Field {
        base: String,
        path: String,
        ty: Ty,
    },
    /// A private struct's field: `priv_mut(cx, <base>)?.<field>`.
    PrivField {
        base: String,
        field: String,
        ty: Ty,
    },
    Parsetree,
}

/// How the generated function declares `yyval` (C's `$$`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YyvalDecl {
    /// The action never assigns `$$`: Bison's default is the result.
    Never,
    /// The first statement that touches `$$` assigns it, at the top level,
    /// and nothing assigns it again: `let yyval;`.
    Deferred,
    /// As [`YyvalDecl::Deferred`], with later assignments: `let mut yyval;`.
    DeferredMut,
    /// `$$` is first assigned inside a branch or loop: start from Bison's
    /// default, `let mut yyval = rhs.default_yyval();`.
    Default,
}

/// What the translation of one action produced.
pub struct ActionCode {
    /// The statements, indented for a function body.
    pub body: String,
    pub yyval: YyvalDecl,
    /// The body always returns an error (C's `ereport(ERROR)` at the top
    /// level), so nothing follows it.
    pub diverges: bool,
    /// String literals stored with `cx.const_str`.
    pub interned: Vec<String>,
}

/// The translation of one action.
pub struct Fx<'a, 'm> {
    env: &'a Env<'m>,
    members: &'a HashMap<String, Member>,
    /// Lines of the block being written, indented.
    out: Vec<String>,
    depth: usize,
    scopes: Vec<HashMap<String, Local>>,
    /// C locals assigned after their declaration.
    assigned: HashSet<String>,
    tmp: usize,
    /// `$$ = makeNode(T)` was bound to a typed local: reads of `$$` use it.
    yyval_local: Option<(String, Ty)>,
    nrhs: usize,
    /// Inside a `foreach`, where `break` is Rust's `break`.
    loops: usize,
    /// `let ` or `let mut `: the next write of `$$` declares `yyval`.
    yyval_let: Option<&'static str>,
    interned: Vec<String>,
    /// The gram.y lines of the error sites not yet written.
    error_sites: VecDeque<String>,
}

/// Names a C local must not take in Rust: reserved words, and the names
/// the generated code itself uses.
const RESERVED: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for",
    "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return",
    "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where",
    "while", "async", "await", "dyn", "abstract", "become", "box", "do", "final", "macro",
    "override", "priv", "typeof", "unsized", "virtual", "yield", "try", "gen", "cx", "rhs",
    "yyval", "yyval_n", "nn", "cast", "text",
];

impl<'a, 'm> Fx<'a, 'm> {
    pub fn new(env: &'a Env<'m>, members: &'a HashMap<String, Member>, nrhs: usize) -> Self {
        Fx {
            env,
            members,
            out: Vec::new(),
            depth: 1,
            scopes: vec![HashMap::new()],
            assigned: HashSet::new(),
            tmp: 0,
            yyval_local: None,
            nrhs,
            loops: 0,
            yyval_let: None,
            interned: Vec::new(),
            error_sites: VecDeque::new(),
        }
    }

    /// The constants of the action's `ereport(` and `parser_yyerror(`
    /// calls, in order (`L19041`; decision D74): each error names its site.
    pub fn with_error_sites(mut self, names: Vec<String>) -> Self {
        self.error_sites = names.into();
        self
    }

    /// The next error site, `gram_y::L<line>`: the constant of
    /// `pg_lexer::site` that the error carries, for the coverage gate.
    fn error_site(&mut self) -> R<String> {
        let name = self
            .error_sites
            .pop_front()
            .ok_or("more error sites than gram.y lines with one")?;
        Ok(format!("gram_y::{name}"))
    }

    /// Translate the action `body` into the statements of a Rust function
    /// body.
    pub fn action(mut self, body: &Stmt) -> R<ActionCode> {
        let Stmt::Block(stmts) = body else {
            return Err("an action that is not a block".into());
        };
        collect_assigned(body, &mut self.assigned);
        let yyval_writes = count_yyval_writes(body);
        // The first top-level statement that mentions `$$`.
        let first = stmts.iter().find(|s| count_yyval_mentions(s) > 0);
        let top_write = matches!(first, Some(Stmt::Expr(Expr::Assign("", l, r)))
            if matches!(&**l, Expr::Dollar(None, _)) && count_yyval_mentions_expr(r) == 0);
        let yyval = match (yyval_writes, top_write) {
            (0, _) => YyvalDecl::Never,
            (1, true) => YyvalDecl::Deferred,
            (_, true) => YyvalDecl::DeferredMut,
            (_, false) => YyvalDecl::Default,
        };
        let first_index = stmts.iter().position(|s| count_yyval_mentions(s) > 0);
        let mut diverged = false;
        for (i, s) in stmts.iter().enumerate() {
            if diverged {
                break;
            }
            if Some(i) == first_index {
                self.yyval_let = match yyval {
                    YyvalDecl::Deferred => Some("let "),
                    YyvalDecl::DeferredMut => Some("let mut "),
                    _ => None,
                };
            }
            // `$$ = makeNode(T);` with more statements after it, and `$$`
            // never assigned again: later reads of `$$` use a typed local
            // rather than casting the slot each time.
            if yyval_writes == 1 && i + 1 < stmts.len() {
                if let Stmt::Expr(Expr::Assign("", lhs, rhs)) = s {
                    if let (Expr::Dollar(None, member), Expr::Call(f, args)) = (&**lhs, &**rhs) {
                        if let ("makeNode", [Expr::Ident(t)]) = (f.as_str(), args.as_slice()) {
                            self.bind_yyval(member, t)?;
                            continue;
                        }
                    }
                }
            }
            diverged = self.stmt(s)?;
        }
        if !self.error_sites.is_empty() {
            return Err("fewer error sites than gram.y lines with one".into());
        }
        Ok(ActionCode {
            body: self.out.join("\n"),
            yyval,
            diverges: diverged,
            interned: self.interned,
        })
    }

    fn bind_yyval(&mut self, member: &str, t: &str) -> R<()> {
        let node = self
            .env
            .node(t)
            .ok_or_else(|| format!("makeNode of unknown type {t}"))?;
        let m = self.member(member)?.clone();
        let local = "yyval_n".to_string();
        self.line(format!(
            "let {local} = cx.ast.alloc({}::default());",
            node.rust_name
        ));
        let ty = Ty::node(Some(t), true, false);
        let v = self.conv(Val::new(local.clone(), ty.clone()), &m.ty)?;
        let decl = self.yyval_let.take().unwrap_or("");
        self.line(format!("{decl}yyval = Slot::{}({});", m.accessor, bare(&v)));
        self.yyval_local = Some((local, ty));
        Ok(())
    }

    fn member(&self, name: &str) -> R<&'a Member> {
        self.members
            .get(name)
            .ok_or_else(|| format!("unknown %union member {name}"))
    }

    fn line(&mut self, s: impl AsRef<str>) {
        let pad = "    ".repeat(self.depth);
        for l in s.as_ref().lines() {
            self.out.push(format!("{pad}{l}"));
        }
    }

    fn fresh(&mut self) -> String {
        self.tmp += 1;
        format!("tmp{}", self.tmp)
    }

    /// Bind `code` to a fresh local and return the local.
    fn hoist(&mut self, code: String, ty: Ty) -> Val {
        let t = self.fresh();
        self.line(format!("let {t} = {};", bare(&code)));
        Val::new(t, ty)
    }

    /// `cx.const_str(lit)`, where `lit` is a literal or chooses between
    /// literals.
    fn intern(&mut self, lit: &str) -> Val {
        self.interned.extend(string_literals(lit));
        self.hoist(format!("cx.const_str({lit})"), Ty::Str { null: false })
    }

    fn lookup(&self, name: &str) -> Option<&Local> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    // ---------------------------------------------------------------
    // Statements

    /// Translate one statement; `true` if it always returns.
    fn stmt(&mut self, s: &Stmt) -> R<bool> {
        match s {
            Stmt::Empty => Ok(false),
            Stmt::Block(stmts) => {
                self.line("{");
                self.depth += 1;
                let d = self.block(stmts)?;
                self.depth -= 1;
                self.line("}");
                Ok(d)
            }
            Stmt::Decl(base, decls) => {
                for d in decls {
                    self.decl(base, d.ptr, &d.name, d.init.as_ref())?;
                }
                Ok(false)
            }
            Stmt::Expr(e) => self.expr_stmt(e),
            Stmt::If(c, then, els) => {
                let cond = self.cond(c)?;
                self.line(format!("if {} {{", bare(&cond)));
                self.depth += 1;
                let d1 = self.scoped(then)?;
                self.depth -= 1;
                let d2 = match els {
                    Some(e) => {
                        self.line("} else {");
                        self.depth += 1;
                        let d = self.scoped(e)?;
                        self.depth -= 1;
                        d
                    }
                    None => false,
                };
                self.line("}");
                Ok(d1 && d2)
            }
            Stmt::Foreach(cell, list, body) => {
                let local = self
                    .lookup(cell)
                    .cloned()
                    .ok_or_else(|| format!("foreach over undeclared cell {cell}"))?;
                if local.ty != Ty::Cell {
                    return Err(format!("foreach cell {cell} is not a ListCell"));
                }
                let l = self.expr(list)?;
                let l = self.conv(l, &Ty::List)?;
                let lt = self.fresh();
                let it = self.fresh();
                self.line(format!("let {lt} = {l};"));
                self.line(format!("let mut {it} = 0;"));
                // C's foreach reads the length on every iteration.
                self.line(format!("while {it} < cx.ast.lists().len({lt}) {{"));
                self.depth += 1;
                self.line(format!("{} = Cell::new({lt}, {it});", local.rust));
                self.line(format!("{it} += 1;"));
                self.loops += 1;
                let r = self.scoped(body);
                self.loops -= 1;
                r?;
                self.depth -= 1;
                self.line("}");
                Ok(false)
            }
            Stmt::Switch(e, arms) => self.switch(e, arms),
            Stmt::Break => {
                if self.loops == 0 {
                    return Err("break outside a loop".into());
                }
                self.line("break;");
                Ok(true)
            }
        }
    }

    /// A statement in its own scope (a branch or a loop body).
    fn scoped(&mut self, s: &Stmt) -> R<bool> {
        match s {
            Stmt::Block(stmts) => self.block(stmts),
            other => {
                self.scopes.push(HashMap::new());
                let d = self.stmt(other);
                self.scopes.pop();
                d
            }
        }
    }

    fn block(&mut self, stmts: &[Stmt]) -> R<bool> {
        self.scopes.push(HashMap::new());
        let mut diverged = false;
        let mut result = Ok(());
        for s in stmts {
            if diverged {
                break;
            }
            match self.stmt(s) {
                Ok(d) => diverged = d,
                Err(e) => {
                    result = Err(e);
                    break;
                }
            }
        }
        self.scopes.pop();
        result.map(|()| diverged)
    }

    fn switch(&mut self, e: &Expr, arms: &[(Option<Expr>, Vec<Stmt>)]) -> R<bool> {
        let v = self.expr(e)?;
        let Ty::Enum(ename) = v.ty.clone() else {
            return Err("switch on a non-enum".into());
        };
        let en = self.env.enum_c(&ename).ok_or("switch on an unknown enum")?;
        self.line(format!("match {} {{", v.code));
        self.depth += 1;
        let mut has_default = false;
        let mut covered = 0;
        let mut labels: Vec<String> = Vec::new();
        for (label, body) in arms {
            match label {
                Some(Expr::Ident(name)) => {
                    let (e2, variant, _) = self
                        .env
                        .enumerator(name)
                        .ok_or_else(|| format!("case label {name} is not an enumerator"))?;
                    if e2.c_name != ename {
                        return Err(format!("case label {name} of another enum"));
                    }
                    labels.push(format!("{}::{variant}", e2.rust_name));
                    covered += 1;
                }
                None => {
                    has_default = true;
                    labels.push("_".into());
                }
                Some(other) => return Err(format!("case label {other:?}")),
            }
            if body.is_empty() {
                // Shares the next label's statements.
                continue;
            }
            let mut body: Vec<Stmt> = body.clone();
            let ends_in_break = matches!(body.last(), Some(Stmt::Break));
            if ends_in_break {
                body.pop();
            }
            self.line(format!("{} => {{", labels.join(" | ")));
            labels.clear();
            self.depth += 1;
            let d = self.block(&body)?;
            self.depth -= 1;
            self.line("}");
            if !ends_in_break && !d {
                return Err("a case that falls through".into());
            }
        }
        if !labels.is_empty() {
            return Err("case labels without statements at the end of a switch".into());
        }
        if !has_default && covered < en.variants.len() {
            self.line("_ => {}");
        }
        self.depth -= 1;
        self.line("}");
        Ok(false)
    }

    fn decl(&mut self, base: &CType, ptr: u8, name: &str, init: Option<&Expr>) -> R<()> {
        let ct = CType {
            base: base.base.clone(),
            ptr,
            is_const: base.is_const,
        };
        let mut ty = self.c_type(&ct)?;
        let reassigned = self.assigned.contains(name);
        let init_val = match init {
            Some(e) => Some(self.expr_top(e)?),
            None => None,
        };
        // `T *n = makeNode(T);`, never reassigned: an `Id<T>`, not an
        // `Option`.
        if let (
            Ty::Node {
                of, typed: true, ..
            },
            Some(v),
        ) = (&ty, &init_val)
        {
            if !reassigned && matches!(&v.ty, Ty::Node { of: o2, null: false, .. } if o2 == of) {
                ty = Ty::node(of.as_deref(), true, false);
            }
        }
        let code = match init_val {
            Some(v) => self.conv(v, &ty)?,
            None => zero(self.env, &ty)?,
        };
        let rust = if RESERVED.contains(&name) {
            format!("{name}_")
        } else if name.bytes().any(|b| b.is_ascii_uppercase()) {
            // `frameOptions` is `frame_options`.
            crate::gen_ast::snake(name)
        } else {
            name.to_string()
        };
        let m = if reassigned { "mut " } else { "" };
        let rt = rust_type(self.env, &ty)?;
        self.line(format!("let {m}{rust}: {rt} = {};", bare(&code)));
        self.scopes
            .last_mut()
            .ok_or("no scope")?
            .insert(name.to_string(), Local { rust, ty });
        Ok(())
    }

    /// The [`Ty`] of a declared C type.
    fn c_type(&self, c: &CType) -> R<Ty> {
        Ok(match (c.base.as_str(), c.ptr) {
            ("Node" | "Expr", 1) => Ty::any_node(),
            ("List", 1) => Ty::List,
            ("ListCell", 1) => Ty::Cell,
            ("char", 1) => Ty::Str { null: true },
            ("int" | "int32", 0) => Ty::Int("i32"),
            ("int16", 0) => Ty::Int("i16"),
            ("int64" | "long", 0) => Ty::Int("i64"),
            ("Oid", 0) => Ty::Int("u32"),
            ("char", 0) => Ty::Int("u8"),
            ("bool", 0) => Ty::Bool,
            (t, 1) if self.env.node(t).is_some() => Ty::node(Some(t), true, true),
            (t, 1) if self.env.private.contains_key(t) => Ty::Priv(t.to_string()),
            (t, 0) if self.env.enum_c(t).is_some() => Ty::Enum(t.to_string()),
            _ => return Err(format!("unsupported C type {c}")),
        })
    }

    /// An expression statement; `true` if it always returns.
    fn expr_stmt(&mut self, e: &Expr) -> R<bool> {
        match e {
            Expr::Cast(t, inner) if t.base == "void" && t.ptr == 0 => {
                // `(void) yynerrs;` silences a C compiler warning.
                if matches!(&**inner, Expr::Ident(n) if n == "yynerrs") {
                    return Ok(false);
                }
                Err("a cast to void".into())
            }
            Expr::Assign(op, lhs, rhs) => {
                self.assign(op, lhs, rhs, true)?;
                Ok(false)
            }
            Expr::Postfix(op, inner) | Expr::Unary(op @ ("++" | "--"), inner) => {
                let one = Expr::Int(1);
                let op = if *op == "++" { "+" } else { "-" };
                self.assign(op, inner, &one, true)?;
                Ok(false)
            }
            Expr::Call(name, args) if name == "ereport" => self.ereport(args),
            Expr::Call(name, args) if name == "parser_yyerror" => {
                let [Expr::Str(msg)] = args.as_slice() else {
                    return Err("parser_yyerror without a literal".into());
                };
                let msg = rust_str(msg)?;
                let site = self.error_site()?;
                self.line(format!(
                    "return Err(cx.parser_yyerror({site}, {msg}).into());"
                ));
                Ok(true)
            }
            Expr::Call(..) => {
                let v = self.expr_top(e)?;
                if v.ty == Ty::Void {
                    if v.code != "()" {
                        self.line(format!("{};", v.code));
                    }
                } else if !v.code.starts_with("tmp") {
                    self.line(format!("let _ = {};", v.code));
                }
                Ok(false)
            }
            other => Err(format!("unsupported expression statement {other:?}")),
        }
    }

    // ---------------------------------------------------------------
    // ereport

    fn ereport(&mut self, args: &[Expr]) -> R<bool> {
        let site = self.error_site()?;
        let (level, rest) = args.split_first().ok_or("ereport without arguments")?;
        let Expr::Ident(level) = level else {
            return Err("ereport level".into());
        };
        let mut aux: Vec<&Expr> = Vec::new();
        for a in rest {
            match a {
                Expr::Comma(xs) => aux.extend(xs.iter()),
                x => aux.push(x),
            }
        }
        let mut code: Option<String> = None;
        let mut msg: Option<Msg> = None;
        let mut detail = "None".to_string();
        let mut hint = "None".to_string();
        let mut loc = "Loc::UNKNOWN".to_string();
        for a in aux {
            let Expr::Call(f, fargs) = a else {
                return Err("ereport argument that is not a call".into());
            };
            match f.as_str() {
                "errcode" => {
                    let [Expr::Ident(c)] = fargs.as_slice() else {
                        return Err("errcode argument".into());
                    };
                    if !self.env.errcode_consts.contains(c) {
                        return Err(format!("{c} is not an error code of errcodes.txt"));
                    }
                    code = Some(c.clone());
                }
                "errmsg" => msg = Some(self.format(fargs)?),
                "errdetail" => detail = format!("Some({})", self.format(fargs)?.as_str()),
                "errhint" => hint = format!("Some({})", self.format(fargs)?.as_str()),
                "parser_errposition" => {
                    let [p] = fargs.as_slice() else {
                        return Err("parser_errposition arity".into());
                    };
                    let v = self.expr(p)?;
                    let l = self.conv(v, &Ty::Loc)?;
                    loc = self.guard(l);
                }
                other => return Err(format!("ereport with {other}")),
            }
        }
        let msg = msg.ok_or("ereport without errmsg")?.owned();
        match level.as_str() {
            "ERROR" => {
                let code = code.unwrap_or_else(|| "ERRCODE_INTERNAL_ERROR".into());
                self.line(format!(
                    "return Err(cx.error({site}, {code}, {msg}, {detail}, {hint}, {loc}).into());"
                ));
                Ok(true)
            }
            "WARNING" | "NOTICE" => {
                let (sev, default) = if level == "WARNING" {
                    ("Warning", "ERRCODE_WARNING")
                } else {
                    ("Notice", "ERRCODE_SUCCESSFUL_COMPLETION")
                };
                let code = code.unwrap_or_else(|| default.into());
                self.line(format!(
                    "cx.notice({site}, Severity::{sev}, {code}, {msg}, {detail}, {hint}, {loc})?;"
                ));
                Ok(false)
            }
            other => Err(format!("ereport level {other}")),
        }
    }

    /// `errmsg(fmt, args...)` and `psprintf(fmt, args...)`: a literal, or
    /// a temporary holding the formatted `String`.
    fn format(&mut self, args: &[Expr]) -> R<Msg> {
        let (fmt, rest) = args.split_first().ok_or("format without a format string")?;
        let Expr::Str(fmt) = fmt else {
            return Err("format string is not a literal".into());
        };
        let fmt = std::str::from_utf8(fmt).map_err(|_| "non-UTF-8 message")?;
        if rest.is_empty() && !fmt.contains('%') {
            return Ok(Msg::Lit(rust_str(fmt.as_bytes())?));
        }
        let mut out = String::new();
        let mut vals = Vec::new();
        let mut it = rest.iter();
        let mut chars = fmt.chars();
        while let Some(c) = chars.next() {
            match c {
                '{' => out.push_str("{{"),
                '}' => out.push_str("}}"),
                '%' => match chars.next() {
                    Some('%') => out.push('%'),
                    Some(spec @ ('s' | 'd' | 'u')) => {
                        let a = it.next().ok_or("too few format arguments")?;
                        let v = self.expr(a)?;
                        let code = match (&v.ty, spec) {
                            (Ty::Lit, 's') => v.code,
                            (Ty::Str { .. }, 's') => {
                                let s = self.conv(v, &Ty::Str { null: true })?;
                                let s = self.guard(s);
                                format!("cx.percent_s({s})")
                            }
                            (Ty::Int(_) | Ty::IntLit(_), 'd' | 'u') => v.code,
                            (Ty::Enum(_), 'd') => format!("({} as i32)", v.code),
                            _ => return Err(format!("format %{spec} of {:?}", v.ty)),
                        };
                        out.push_str("{}");
                        vals.push(code);
                    }
                    other => return Err(format!("format %{other:?}")),
                },
                c => out.push(c),
            }
        }
        if it.next().is_some() {
            return Err("too many format arguments".into());
        }
        let lit = rust_str(out.as_bytes())?;
        let code = if vals.is_empty() {
            format!("{lit}.to_string()")
        } else {
            format!("format!({lit}, {})", vals.join(", "))
        };
        Ok(Msg::Owned(self.hoist(code, Ty::Void).code))
    }

    /// `psprintf(fmt, ...)` into the string heap without a `String` of
    /// its own: `Cx::push_fmt` for numbers, `Cx::push_built` (which lends
    /// the heap) when a `%s` copies a string the tree holds, and
    /// `Cx::push_after` when the format starts with that `%s`, so that the
    /// heap can make the result on the string's own bytes (decision D96).
    /// gram.y has only `"%s.%s"`, `"%d"` and `"$%d"`.
    fn psprintf(&mut self, args: &[Expr]) -> R<Val> {
        let (fmt, rest) = args
            .split_first()
            .ok_or("psprintf without a format string")?;
        let Expr::Str(fmt) = fmt else {
            return Err("psprintf format is not a literal".into());
        };
        let fmt = std::str::from_utf8(fmt).map_err(|_| "non-UTF-8 format")?;
        // The format split at its conversions: literal text, then `%s` or
        // `%d` with the argument's code, in order.
        let mut pieces: Vec<(String, Option<(char, String)>)> = vec![(String::new(), None)];
        let mut it = rest.iter();
        let mut chars = fmt.chars();
        while let Some(c) = chars.next() {
            if c != '%' {
                pieces.last_mut().ok_or("no piece")?.0.push(c);
                continue;
            }
            match chars.next() {
                Some('%') => pieces.last_mut().ok_or("no piece")?.0.push('%'),
                Some(spec @ ('s' | 'd')) => {
                    let a = it.next().ok_or("too few psprintf arguments")?;
                    let v = self.expr(a)?;
                    let code = match (&v.ty, spec) {
                        (Ty::Str { .. }, 's') => self.conv(v, &Ty::Str { null: true })?,
                        (Ty::Int(_) | Ty::IntLit(_), 'd') => v.code,
                        _ => return Err(format!("psprintf %{spec} of {:?}", v.ty)),
                    };
                    // Into a local: the closure below must not use `cx`.
                    let code = if is_simple(&code) && !mentions(&code, "cx") {
                        code
                    } else {
                        self.hoist(code, Ty::Void).code
                    };
                    pieces.last_mut().ok_or("no piece")?.1 = Some((spec, code));
                    pieces.push((String::new(), None));
                }
                other => return Err(format!("psprintf %{other:?}")),
            }
        }
        if it.next().is_some() {
            return Err("too many psprintf arguments".into());
        }
        let strings = pieces.iter().any(|(_, c)| matches!(c, Some(('s', _))));
        let code = if strings {
            let (prefix, pieces) = match pieces.split_first() {
                Some(((lit, Some(('s', s))), rest)) if lit.is_empty() => (Some(s), rest),
                _ => (None, &pieces[..]),
            };
            let mut body = Vec::new();
            for (lit, conv) in pieces {
                let mut lit_chars = lit.chars();
                match (lit_chars.next(), lit_chars.next()) {
                    (None, _) => {}
                    (Some(c), None) if c.is_ascii() => {
                        body.push(format!("out.push({});", rust_char(c as u8)));
                    }
                    _ => body.push(format!("out.push_str({});", rust_str(lit.as_bytes())?)),
                }
                match conv {
                    Some(('s', s)) => body.push(format!("out.push_str(percent_s(strs, {s}));")),
                    Some((_, _)) => return Err("psprintf mixing %s and %d".into()),
                    None => {}
                }
            }
            let body = body.join(" ");
            match prefix {
                Some(s) => format!("cx.push_after({s}, |strs, out| {{ {body} }})?"),
                None => format!("cx.push_built(|strs, out| {{ {body} }})?"),
            }
        } else {
            let mut lit = String::new();
            let mut vals = Vec::new();
            for (text, conv) in &pieces {
                lit.push_str(&text.replace('{', "{{").replace('}', "}}"));
                if let Some((_, v)) = conv {
                    lit.push_str("{}");
                    vals.push(v.clone());
                }
            }
            let lit = rust_str(lit.as_bytes())?;
            if vals.is_empty() {
                format!("cx.push_str({lit})?")
            } else {
                format!("cx.push_fmt(format_args!({lit}, {}))?", vals.join(", "))
            }
        };
        Ok(self.hoist(code, Ty::Str { null: false }))
    }

    // ---------------------------------------------------------------
    // Assignments

    /// `lhs op= rhs`; returns the value stored, for `a = b = v`.
    fn assign(&mut self, op: &str, lhs: &Expr, rhs: &Expr, stmt: bool) -> R<Val> {
        let place = self.place(lhs)?;
        let target = self.place_ty(&place)?;
        // `x |= v` on an int stays a compound assignment (clippy's
        // assign_op_pattern); the arithmetic ones wrap and cannot.
        if matches!(op, "|" | "&" | "^") && matches!(target, Ty::Int(_)) && stmt {
            if let Place::Local(rust, _) = &place {
                let v = self.expr(rhs)?;
                let v = self.conv(v, &target)?;
                let rust = rust.clone();
                self.line(format!("{rust} {op}= {};", bare(&v)));
                return Ok(Val::new(rust, target));
            }
        }
        let value = if op.is_empty() {
            let v = match rhs {
                // `a = b = v`: the inner assignment first.
                Expr::Assign(op2, l2, r2) => self.assign(op2, l2, r2, false)?,
                _ => self.expr_top(rhs)?,
            };
            self.conv(v, &target)?
        } else {
            // `x op= v` is `x = x op v`.
            let current = self.read_place(&place)?;
            let v = self.expr(rhs)?;
            let combined = self.binary(op, current, v)?;
            self.conv(combined, &target)?
        };
        let value = if stmt || is_simple(&value) {
            value
        } else {
            self.hoist(value, target.clone()).code
        };
        let v = bare(&value);
        let written = match &place {
            Place::Yyval(member) => {
                let m = self.member(member)?;
                let decl = self.yyval_let.take().unwrap_or("");
                format!("{decl}yyval = Slot::{}({v});", m.accessor)
            }
            Place::Local(rust, _) => format!("{rust} = {v};"),
            Place::Field { base, path, .. } => {
                format!("cx.ast.get_mut({base}).{path} = {v};")
            }
            Place::PrivField { base, field, .. } => {
                format!("priv_mut(cx, {base})?.{field} = {v};")
            }
            Place::Parsetree => format!("cx.parsetree = {v};"),
        };
        self.line(written);
        Ok(Val::new(value, target))
    }

    fn place_ty(&self, p: &Place) -> R<Ty> {
        Ok(match p {
            Place::Yyval(m) => self.member(m)?.ty.clone(),
            Place::Local(_, ty) | Place::Field { ty, .. } | Place::PrivField { ty, .. } => {
                ty.clone()
            }
            Place::Parsetree => Ty::List,
        })
    }

    fn read_place(&mut self, p: &Place) -> R<Val> {
        Ok(match p {
            Place::Yyval(m) => self.read_yyval(m)?,
            Place::Local(rust, ty) => Val::new(rust.clone(), ty.clone()),
            Place::Field { base, path, ty } => {
                Val::new(format!("cx.ast.get({base}).{path}"), ty.clone())
            }
            Place::PrivField { base, field, ty } => {
                Val::new(format!("priv_get(cx, {base})?.{field}"), ty.clone())
            }
            Place::Parsetree => Val::new("cx.parsetree", Ty::List),
        })
    }

    fn place(&mut self, e: &Expr) -> R<Place> {
        match e {
            Expr::Dollar(None, member) => {
                if self.yyval_local.is_some() {
                    return Err("$$ assigned again after being bound".into());
                }
                Ok(Place::Yyval(member.clone()))
            }
            Expr::Dollar(Some(_), _) => Err("assignment to $n".into()),
            Expr::Ident(name) => {
                let l = self
                    .lookup(name)
                    .ok_or_else(|| format!("assignment to unknown {name}"))?;
                Ok(Place::Local(l.rust.clone(), l.ty.clone()))
            }
            Expr::Field(base, field, arrow) => {
                if is_parsetree(base, field) {
                    return Ok(Place::Parsetree);
                }
                let (b, path, ty) = self.field(base, field, *arrow)?;
                Ok(match b {
                    FieldBase::Node(base) => Place::Field { base, path, ty },
                    FieldBase::Priv(base) => Place::PrivField {
                        base,
                        field: path,
                        ty,
                    },
                })
            }
            other => Err(format!("unsupported assignment target {other:?}")),
        }
    }

    /// Resolve `base->field` (or `base->a.b`): the node id or private
    /// handle, the Rust path of the field, and its type.
    fn field(&mut self, base: &Expr, field: &str, arrow: bool) -> R<(FieldBase, String, Ty)> {
        if !arrow {
            // `n->base.relation`: a field of an embedded supertype.
            if let Expr::Field(inner, first, true) = base {
                let v = self.expr(inner)?;
                return self.node_field(v, &format!("{first}.{field}"));
            }
            return Err(format!("unsupported `.{field}`"));
        }
        let v = self.expr(base)?;
        if let Ty::Priv(s) = &v.ty {
            let fields = self.env.private.get(s).ok_or("unknown private struct")?;
            let f = fields
                .iter()
                .find(|f| f.c_name == field)
                .ok_or_else(|| format!("{s} has no field {field}"))?;
            let ty = self.priv_field_ty(&f.c_type)?;
            let rust_name = f.rust_name.clone();
            let base = self.guard(v.code);
            return Ok((FieldBase::Priv(base), rust_name, ty));
        }
        self.node_field(v, field)
    }

    fn node_field(&mut self, v: Val, c_field: &str) -> R<(FieldBase, String, Ty)> {
        let of = match &v.ty {
            Ty::Node { of: Some(t), .. } => t.clone(),
            other => return Err(format!("field {c_field} of {other:?}")),
        };
        let node = self.env.node(&of).ok_or_else(|| format!("no node {of}"))?;
        let (path, ty) = node_field(self.env, node, c_field)?;
        let id = Ty::node(Some(&of), true, false);
        let base = self.conv(v, &id)?;
        let base = if is_simple(&base) {
            base
        } else {
            self.hoist(base, id).code
        };
        Ok((FieldBase::Node(base), path, ty))
    }

    /// A private struct field's type: as C declares it, except that enums
    /// are stored as their `i32` value (`runtime::gram_private`).
    fn priv_field_ty(&self, c: &CType) -> R<Ty> {
        Ok(match (c.base.as_str(), c.ptr) {
            ("Node", 1) => Ty::any_node(),
            ("List", 1) => Ty::List,
            ("bool", 0) => Ty::Bool,
            ("char", 0) => Ty::Int("u8"),
            ("ParseLoc", 0) => Ty::Loc,
            (t, 0) if self.env.enum_c(t).is_some() => Ty::Int("i32"),
            (t, 1) if self.env.private.contains_key(t) => Ty::Priv(t.to_string()),
            _ => return Err(format!("private field of type {c}")),
        })
    }

    // ---------------------------------------------------------------
    // Expressions

    /// An expression whose value a statement uses directly: a call that
    /// needs `&mut Cx` need not go into a temporary.
    fn expr_top(&mut self, e: &Expr) -> R<Val> {
        match e {
            Expr::Call(name, args) => self.call(name, args, true),
            Expr::Cast(t, inner) => {
                if let Expr::Call(name, args) = &**inner {
                    let v = self.call(name, args, true)?;
                    return self.cast(t, v);
                }
                self.expr(e)
            }
            _ => self.expr(e),
        }
    }

    fn expr(&mut self, e: &Expr) -> R<Val> {
        match e {
            Expr::Int(i) => Ok(Val::new(i.to_string(), Ty::IntLit(*i))),
            Expr::Char(c) => Ok(Val::new(format!("b{}", rust_char(*c)), Ty::Int("u8"))),
            Expr::Str(s) => Ok(Val::new(rust_str(s)?, Ty::Lit)),
            Expr::Dollar(None, member) => {
                if let Some((local, ty)) = &self.yyval_local {
                    return Ok(Val::new(local.clone(), ty.clone()));
                }
                self.read_yyval(member)
            }
            Expr::Dollar(Some(k), member) => {
                let m = self.member(member)?;
                if *k == 0 || *k as usize > self.nrhs {
                    return Err(format!("${k} out of range"));
                }
                Ok(Val::new(format!("rhs.{}({k})", m.accessor), m.ty.clone()))
            }
            Expr::At(Some(k)) => {
                if *k == 0 || *k as usize > self.nrhs {
                    return Err(format!("@{k} out of range"));
                }
                Ok(Val::new(format!("rhs.loc({k})"), Ty::Loc))
            }
            Expr::At(None) => Err("@$".into()),
            Expr::Ident(name) => self.ident(name),
            Expr::Call(name, args) => self.call(name, args, false),
            Expr::Field(base, field, arrow) => {
                if is_parsetree(base, field) {
                    return Ok(Val::new("cx.parsetree", Ty::List));
                }
                let (b, path, ty) = self.field(base, field, *arrow)?;
                Ok(match b {
                    FieldBase::Node(base) => Val::new(format!("cx.ast.get({base}).{path}"), ty),
                    FieldBase::Priv(base) => Val::new(format!("priv_get(cx, {base})?.{path}"), ty),
                })
            }
            Expr::Cast(t, inner) => {
                let v = self.expr(inner)?;
                self.cast(t, v)
            }
            Expr::Unary(op, inner) => self.unary(op, inner),
            Expr::Binary(op @ ("&&" | "||"), a, b) => {
                let a = self.cond(a)?;
                let b = self.cond_branch(b)?;
                Ok(Val::new(format!("({a} {op} {b})"), Ty::Bool))
            }
            Expr::Binary(op, a, b) => {
                let a = self.expr(a)?;
                let b = self.expr(b)?;
                self.binary(op, a, b)
            }
            Expr::Cond(c, a, b) => self.ternary(c, a, b),
            Expr::Index(base, idx) => {
                let s = self.expr(base)?;
                if !matches!(s.ty, Ty::Str { .. }) {
                    return Err("indexing a non-string".into());
                }
                let s = self.conv(s, &Ty::Str { null: true })?;
                let s = self.guard(s);
                let i = self.expr(idx)?;
                let i = self.conv(i, &Ty::Int("i32"))?;
                let i = self.guard(i);
                Ok(Val::new(format!("str_byte(cx, {s}, {i})?"), Ty::Int("u8")))
            }
            Expr::Assign(op, l, r) => self.assign(op, l, r, false),
            Expr::Postfix(..) => Err("postfix ++/-- inside an expression".into()),
            Expr::Sizeof(_) => Err("sizeof outside palloc".into()),
            Expr::Comma(_) => Err("comma operator".into()),
        }
    }

    fn read_yyval(&mut self, member: &str) -> R<Val> {
        let m = self.member(member)?;
        Ok(Val::new(format!("yyval.as_{}()", m.accessor), m.ty.clone()))
    }

    fn ident(&mut self, name: &str) -> R<Val> {
        if let Some(l) = self.lookup(name) {
            return Ok(Val::new(l.rust.clone(), l.ty.clone()));
        }
        match name {
            "NULL" | "NIL" => return Ok(Val::new("None", Ty::Null)),
            "true" => return Ok(Val::new("true", Ty::Bool)),
            "false" => return Ok(Val::new("false", Ty::Bool)),
            _ => {}
        }
        if let Some((e, variant, _)) = self.env.enumerator(name) {
            return Ok(Val::new(
                format!("{}::{variant}", e.rust_name),
                Ty::Enum(e.c_name.clone()),
            ));
        }
        if let Some((rt, v)) = self.env.constant(name) {
            return Ok(match rt {
                "u8" => Val::new(name, Ty::Int("u8")),
                "i64" => Val::new(name, Ty::Int("i64")),
                _ => Val::new(name, Ty::IntLit(v)),
            });
        }
        if let Some(k) = self.env.extra_const(name) {
            return Ok(match k {
                ExtraConst::Char => Val::new(name, Ty::Int("u8")),
                ExtraConst::Int => Val::new(name, Ty::Int("i32")),
                ExtraConst::Oid => Val::new(name, Ty::Int("u32")),
                ExtraConst::Str => Val::new(name, Ty::Lit),
            });
        }
        Err(format!("unknown name {name}"))
    }

    fn unary(&mut self, op: &str, inner: &Expr) -> R<Val> {
        match op {
            "!" => {
                let c = self.cond(inner)?;
                Ok(Val::new(format!("!{}", paren(&c)), Ty::Bool))
            }
            "-" => {
                let v = self.expr(inner)?;
                match v.ty {
                    Ty::IntLit(i) => Ok(Val::new((-i).to_string(), Ty::IntLit(-i))),
                    Ty::Int(t) => {
                        let t = promote(t);
                        let c = self.conv(v, &Ty::Int(t))?;
                        Ok(Val::new(
                            format!("{}.wrapping_neg()", paren(&c)),
                            Ty::Int(t),
                        ))
                    }
                    _ => Err(format!("unary minus of {:?}", v.ty)),
                }
            }
            "~" => {
                let v = self.expr(inner)?;
                match v.ty {
                    Ty::IntLit(i) => Ok(Val::new(format!("(!{i})"), Ty::IntLit(!i))),
                    Ty::Int(t) => {
                        let t = promote(t);
                        let c = self.conv(v, &Ty::Int(t))?;
                        Ok(Val::new(format!("!{}", paren(&c)), Ty::Int(t)))
                    }
                    _ => Err(format!("~ of {:?}", v.ty)),
                }
            }
            "+" => {
                let v = self.expr(inner)?;
                match v.ty {
                    Ty::IntLit(_) => Ok(v),
                    Ty::Int(t) => {
                        let t = promote(t);
                        let c = self.conv(v, &Ty::Int(t))?;
                        Ok(Val::new(c, Ty::Int(t)))
                    }
                    _ => Err(format!("unary plus of {:?}", v.ty)),
                }
            }
            "&" => Err("address-of outside an out-parameter".into()),
            "*" => Err("pointer dereference".into()),
            _ => Err(format!("unary {op}")),
        }
    }

    fn binary(&mut self, op: &str, a: Val, b: Val) -> R<Val> {
        match op {
            "==" | "!=" => return self.equality(op, a, b),
            "<" | ">" | "<=" | ">=" => {
                let (a, b, _) = self.arith_operands(a, b)?;
                return Ok(Val::new(format!("({a} {op} {b})"), Ty::Bool));
            }
            _ => {}
        }
        if let (Ty::IntLit(x), Ty::IntLit(y)) = (&a.ty, &b.ty) {
            let v = match op {
                "+" => x.wrapping_add(*y),
                "-" => x.wrapping_sub(*y),
                "*" => x.wrapping_mul(*y),
                "|" => x | y,
                "&" => x & y,
                "^" => x ^ y,
                "<<" => x << y,
                ">>" => x >> y,
                _ => return Err(format!("constant {op}")),
            };
            return Ok(Val::new(
                format!("({} {op} {})", a.code, b.code),
                Ty::IntLit(v),
            ));
        }
        let b_lit = match b.ty {
            Ty::IntLit(n) if (0..32).contains(&n) => Some(n),
            _ => None,
        };
        let (ca, cb, t) = self.arith_operands(a, b)?;
        let code = match op {
            // gram.y is compiled with -fwrapv: signed arithmetic wraps.
            "+" => format!("{}.wrapping_add({cb})", paren(&ca)),
            "-" => format!("{}.wrapping_sub({cb})", paren(&ca)),
            "*" => format!("{}.wrapping_mul({cb})", paren(&ca)),
            "|" | "&" | "^" => format!("({ca} {op} {cb})"),
            // gcc shifts a signed int as its bits (`frameOptions << 1`).
            "<<" | ">>" => {
                let method = if op == "<<" {
                    "wrapping_shl"
                } else {
                    "wrapping_shr"
                };
                let by = match b_lit {
                    Some(n) => n.to_string(),
                    None => format!("{} as u32", paren(&cb)),
                };
                format!("{}.{method}({by})", paren(&ca))
            }
            _ => return Err(format!("binary {op}")),
        };
        Ok(Val::new(code, Ty::Int(t)))
    }

    /// Bring two scalar operands to one Rust integer type, as C's usual
    /// arithmetic conversions do.
    fn arith_operands(&mut self, a: Val, b: Val) -> R<(String, String, &'static str)> {
        let ka = scalar_kind(&a.ty).ok_or_else(|| format!("arithmetic on {:?}", a.ty))?;
        let kb = scalar_kind(&b.ty).ok_or_else(|| format!("arithmetic on {:?}", b.ty))?;
        let t = match (ka, kb) {
            (None, None) => "i32",
            (Some(x), None) => promote(x),
            (None, Some(y)) => promote(y),
            (Some(x), Some(y)) => wider(promote(x), promote(y)),
        };
        let ca = self.conv_scalar(a, t)?;
        let cb = self.conv_scalar(b, t)?;
        Ok((ca, cb, t))
    }

    fn conv_scalar(&mut self, v: Val, t: &'static str) -> R<String> {
        match v.ty {
            Ty::Bool => Ok(format!("i32::from({})", v.code)),
            Ty::Loc => Ok(format!("{}.0", paren(&v.code))),
            _ => self.conv(v, &Ty::Int(t)),
        }
    }

    fn equality(&mut self, op: &str, a: Val, b: Val) -> R<Val> {
        let neg = op == "!=";
        let null_test = |v: &Val| -> Option<String> {
            match &v.ty {
                Ty::Node { null: true, .. } | Ty::Elem | Ty::Str { null: true } | Ty::Priv(_) => {
                    Some(format!(
                        "{}.is_{}()",
                        paren(&v.code),
                        if neg { "some" } else { "none" }
                    ))
                }
                Ty::List => Some(format!(
                    "{}{}.is_nil()",
                    if neg { "!" } else { "" },
                    paren(&v.code)
                )),
                _ => None,
            }
        };
        if a.ty == Ty::Null {
            return null_test(&b)
                .map(|c| Val::new(c, Ty::Bool))
                .ok_or_else(|| format!("comparison of NULL with {:?}", b.ty));
        }
        if b.ty == Ty::Null {
            return null_test(&a)
                .map(|c| Val::new(c, Ty::Bool))
                .ok_or_else(|| format!("comparison of {:?} with NULL", a.ty));
        }
        match (&a.ty, &b.ty) {
            (Ty::Enum(x), Ty::Enum(y)) if x == y => {
                Ok(Val::new(format!("({} {op} {})", a.code, b.code), Ty::Bool))
            }
            (Ty::Node { .. } | Ty::Elem, Ty::Node { .. } | Ty::Elem) => {
                let ca = self.conv(a, &Ty::any_node())?;
                let cb = self.conv(b, &Ty::any_node())?;
                Ok(Val::new(format!("({ca} {op} {cb})"), Ty::Bool))
            }
            (Ty::List, Ty::List) => Ok(Val::new(format!("({} {op} {})", a.code, b.code), Ty::Bool)),
            _ => {
                let (ca, cb, _) = self.arith_operands(a, b)?;
                Ok(Val::new(format!("({ca} {op} {cb})"), Ty::Bool))
            }
        }
    }

    fn ternary(&mut self, c: &Expr, a: &Expr, b: &Expr) -> R<Val> {
        let cond = self.cond(c)?;
        let (pa, va) = self.capture(|s| s.expr(a))?;
        let (pb, vb) = self.capture(|s| s.expr(b))?;
        // Two literals stay a `&'static str` (a message argument).
        if va.ty == Ty::Lit && vb.ty == Ty::Lit && pa.is_empty() && pb.is_empty() {
            return Ok(Val::new(
                format!("if {cond} {{ {} }} else {{ {} }}", va.code, vb.code),
                Ty::Lit,
            ));
        }
        let ty =
            unify(&va.ty, &vb.ty).ok_or_else(|| format!("?: of {:?} and {:?}", va.ty, vb.ty))?;
        let (pa2, ca) = self.capture(|s| s.conv(va, &ty))?;
        let (pb2, cb) = self.capture(|s| s.conv(vb, &ty))?;
        let ea = block_expr(&[pa, pa2].concat(), &ca);
        let eb = block_expr(&[pb, pb2].concat(), &cb);
        let rt = rust_type(self.env, &ty)?;
        let t = self.fresh();
        self.line(format!("let {t}: {rt} = if {cond} {ea} else {eb};"));
        Ok(Val::new(t, ty))
    }

    /// Run `f` with its output going to a separate buffer; return the
    /// lines it wrote.
    fn capture<T>(&mut self, f: impl FnOnce(&mut Self) -> R<T>) -> R<(Vec<String>, T)> {
        let saved = std::mem::take(&mut self.out);
        let depth = self.depth;
        self.depth = 0;
        let r = f(self);
        self.depth = depth;
        let lines = std::mem::replace(&mut self.out, saved);
        r.map(|v| (lines, v))
    }

    /// A condition C evaluates only sometimes (the right of `&&`/`||`).
    fn cond_branch(&mut self, e: &Expr) -> R<String> {
        let (pre, c) = self.capture(|s| s.cond(e))?;
        Ok(block_expr(&pre, &c))
    }

    /// C's truth value of `e`, as a Rust `bool` expression.
    fn cond(&mut self, e: &Expr) -> R<String> {
        let v = self.expr(e)?;
        truth(&v)
    }

    fn cast(&mut self, t: &CType, v: Val) -> R<Val> {
        let target = match (t.base.as_str(), t.ptr) {
            ("Node" | "Expr", 1) => {
                // `(Node *) list`: a List node, or NULL for NIL.
                if v.ty == Ty::List {
                    let l = self.guard(v.code);
                    return Ok(self.hoist(format!("cx.ast.list_node({l})"), Ty::any_node()));
                }
                let null = !matches!(v.ty, Ty::Node { null: false, .. });
                Ty::node(None, false, null)
            }
            ("List", 1) => {
                return match v.ty {
                    Ty::List => Ok(v),
                    Ty::Node { .. } | Ty::Elem => {
                        let c = self.conv(v, &Ty::any_node())?;
                        let c = self.guard(c);
                        Ok(Val::new(format!("as_list(cx, {c})?"), Ty::List))
                    }
                    other => Err(format!("(List *) of {other:?}")),
                };
            }
            ("char", 1) => {
                return match v.ty {
                    Ty::Str { .. } | Ty::Lit => Ok(v),
                    other => Err(format!("(char *) of {other:?}")),
                };
            }
            (n, 1) if self.env.node(n).is_some() => {
                let null = !matches!(v.ty, Ty::Node { null: false, .. });
                Ty::node(Some(n), true, null)
            }
            _ => self.c_type(t)?,
        };
        let code = self.conv(v, &target)?;
        Ok(Val::new(code, target))
    }

    // ---------------------------------------------------------------
    // Conversions

    /// Convert `v` to type `to`, as C's implicit conversion (or the cast
    /// around it) would.
    pub fn conv(&mut self, v: Val, to: &Ty) -> R<String> {
        if &v.ty == to {
            return Ok(v.code);
        }
        let c = v.code.clone();
        Ok(match (&v.ty, to) {
            (
                Ty::Null,
                Ty::Node { null: true, .. } | Ty::Elem | Ty::Str { null: true } | Ty::Priv(_),
            ) => "None".into(),
            (Ty::Null, Ty::List) => "ListId::NIL".into(),
            (Ty::Node { .. } | Ty::Elem, Ty::Node { .. } | Ty::Elem) => self.node_conv(v, to)?,
            (Ty::Elem, Ty::List) => {
                let c = self.guard(c);
                format!("as_list(cx, {c})?")
            }
            (Ty::List, Ty::Elem) => {
                let c = self.guard(c);
                self.hoist(format!("cx.ast.list_node({c})"), Ty::Elem).code
            }
            (Ty::Str { null: false }, Ty::Str { null: true }) => format!("Some({c})"),
            (Ty::Str { null: true }, Ty::Str { null: false }) => format!("nn({c})?"),
            (Ty::Lit, Ty::Str { null }) => {
                let s = self.intern(&c);
                if *null {
                    format!("Some({})", s.code)
                } else {
                    s.code
                }
            }
            (Ty::IntLit(n), Ty::Int(t)) => int_literal(*n, t, &c)?,
            (Ty::IntLit(n), Ty::Loc) => format!("Loc({n})"),
            (Ty::IntLit(n), Ty::Bool) => (*n != 0).to_string(),
            (Ty::IntLit(n), Ty::Enum(e)) => {
                let en = self.env.enum_c(e).ok_or("unknown enum")?;
                let var = en
                    .variants
                    .iter()
                    .find(|x| x.value == *n)
                    .ok_or_else(|| format!("{e} has no value {n}"))?;
                format!("{}::{}", en.rust_name, var.rust_name)
            }
            (Ty::Int(a), Ty::Int(b)) => {
                if a == b {
                    c
                } else {
                    format!("({} as {b})", paren(&c))
                }
            }
            (Ty::Int(_), Ty::Loc) => {
                let i = self.conv(v, &Ty::Int("i32"))?;
                format!("Loc({i})")
            }
            (Ty::Loc, Ty::Int(t)) => {
                if *t == "i32" {
                    format!("{}.0", paren(&c))
                } else {
                    format!("({}.0 as {t})", paren(&c))
                }
            }
            (Ty::Int(_), Ty::Enum(e)) => {
                let i = self.conv(v, &Ty::Int("i32"))?;
                let r = rust_type(self.env, &Ty::Enum(e.clone()))?;
                format!("enum_value({r}::from_c({i}))?")
            }
            (Ty::Enum(_), Ty::Int(t)) => {
                if *t == "i32" {
                    format!("({c} as i32)")
                } else {
                    format!("({c} as i32 as {t})")
                }
            }
            (Ty::Enum(_), Ty::Enum(e)) => {
                let r = rust_type(self.env, &Ty::Enum(e.clone()))?;
                format!("enum_value({r}::from_c({c} as i32))?")
            }
            (Ty::Bool, Ty::Int(t)) => format!("({c} as {t})"),
            (Ty::Int(_), Ty::Bool) => format!("({c} != 0)"),
            // `linitial_node(List, castNode(List, x))` read as a List.
            (Ty::Node { .. }, Ty::List) => {
                let n = self.conv(v, &Ty::any_node())?;
                let n = self.guard(n);
                format!("as_list(cx, {n})?")
            }
            (from, to) => return Err(format!("cannot convert {from:?} to {to:?}")),
        })
    }

    fn node_conv(&mut self, v: Val, to: &Ty) -> R<String> {
        let (of_a, typed_a, null_a) = match &v.ty {
            Ty::Node { of, typed, null } => (of.clone(), *typed, *null),
            _ => (None, false, true),
        };
        let (of_b, typed_b, null_b) = match to {
            Ty::Node { of, typed, null } => (of.clone(), *typed, *null),
            _ => (None, false, true),
        };
        let c = v.code;
        // The same representation: only nullability changes.
        if typed_a == typed_b
            && (!typed_b || of_a == of_b)
            && (typed_b || of_b.is_none() || of_a == of_b)
        {
            return Ok(match (null_a, null_b) {
                (false, true) => format!("Some({})", bare(&c)),
                (true, false) => format!("nn({})?", bare(&c)),
                _ => c,
            });
        }
        // Through an untyped `NodeId` (or `Option<NodeId>`).
        let (dyn_code, dyn_null) = match (typed_a, null_a) {
            (true, true) => (format!("{}.map(Id::node)", paren(&c)), true),
            (true, false) => (format!("{}.node()", paren(&c)), false),
            (false, null) => (c, null),
        };
        let check = match (&of_b, typed_b) {
            // An `Id<T>` comes only from the arena's check, unless the
            // value already is one.
            (Some(_), true) => !(typed_a && of_a == of_b),
            // An untyped slot or field of a concrete type: check a value
            // of another (or unknown) type.
            (Some(_), false) => of_a != of_b,
            (None, _) => false,
        };
        if !check {
            return Ok(match (dyn_null, null_b) {
                (false, true) => format!("Some({})", bare(&dyn_code)),
                (true, false) => format!("nn({})?", bare(&dyn_code)),
                _ => dyn_code,
            });
        }
        let dyn_opt = if dyn_null {
            dyn_code
        } else {
            format!("Some({})", bare(&dyn_code))
        };
        let t = of_b.as_deref().unwrap_or_default();
        let r = &self
            .env
            .node(t)
            .ok_or_else(|| format!("no node {t}"))?
            .rust_name
            .clone();
        let inner = self.guard(dyn_opt);
        Ok(match (typed_b, null_b) {
            (true, true) => format!("cast_opt::<{r}>(cx, {inner})?"),
            (true, false) => format!("cast::<{r}>(cx, {inner})?"),
            (false, true) => format!("cast_opt::<{r}>(cx, {inner})?.map(Id::node)"),
            (false, false) => format!("nn(cast_opt::<{r}>(cx, {inner})?.map(Id::node))?"),
        })
    }

    /// An argument of a call that takes `cx`: in a temporary first if
    /// evaluating it needs `&mut Cx`, which the call's own borrow of `cx`
    /// excludes. Shared uses of `cx` may stay (two-phase borrows).
    fn guard(&mut self, code: String) -> String {
        if self.needs_mut(&code) {
            self.hoist(code, Ty::Void).code
        } else {
            bare(&code).to_string()
        }
    }

    /// An argument of `cx.ast.lists_mut().list_make(..)`, which holds
    /// `cx.ast` mutably while its arguments are evaluated, or of the list
    /// calls that can fail (`cx.lappend(..)?`): in a temporary first if it
    /// uses `cx` at all.
    fn guard_all(&mut self, code: String) -> String {
        if mentions(&code, "cx") {
            self.hoist(code, Ty::Void).code
        } else {
            bare(&code).to_string()
        }
    }

    /// Does evaluating `code` need `&mut Cx`?
    fn needs_mut(&self, code: &str) -> bool {
        const MUT: &[&str] = &[
            "cx.ast.alloc(",
            "cx.ast.lists_mut()",
            "cx.lappend(",
            "cx.lcons(",
            "cx.list_concat(",
            "cx.ast.get_mut(",
            "cx.ast.list_node(",
            "cx.ast.strs_mut()",
            "cx.const_str(",
            "cx.push_str(",
            "cx.notice(",
            "priv_new::<",
            "priv_mut(",
            "keyword_str(",
        ];
        if MUT.iter().any(|m| code.contains(m)) {
            return true;
        }
        self.env
            .helpers
            .values()
            .filter(|h| h.cx == Some(true))
            .any(|h| {
                let short = h.path.rsplit("::").next().unwrap_or(&h.path);
                code.contains(&format!("{short}(cx"))
            })
    }

    // ---------------------------------------------------------------
    // Calls

    /// A call. `top`: a statement uses its value directly, so it need not
    /// go into a temporary.
    fn call(&mut self, name: &str, args: &[Expr], top: bool) -> R<Val> {
        match name {
            "makeNode" => {
                let [Expr::Ident(t)] = args else {
                    return Err("makeNode argument".into());
                };
                let node = self
                    .env
                    .node(t)
                    .ok_or_else(|| format!("makeNode of unknown type {t}"))?;
                if node.hand_written {
                    return Err(format!("makeNode({t})"));
                }
                let code = format!("cx.ast.alloc({}::default())", node.rust_name);
                Ok(self.result(code, Ty::node(Some(t), true, false), top))
            }
            "castNode" | "linitial_node" | "lsecond_node" | "llast_node" | "lfirst_node" => {
                let [Expr::Ident(t), x] = args else {
                    return Err(format!("{name} arguments"));
                };
                if self.env.node(t).is_none() {
                    return Err(format!("{name}({t})"));
                }
                let v = if name == "castNode" {
                    self.expr(x)?
                } else {
                    let base = name.trim_end_matches("_node");
                    self.call(base, std::slice::from_ref(x), false)?
                };
                let target = Ty::node(Some(t), true, true);
                let code = self.conv(v, &target)?;
                Ok(Val::new(code, target))
            }
            "IsA" => {
                let [x, Expr::Ident(t)] = args else {
                    return Err("IsA arguments".into());
                };
                let node = self.env.node(t).ok_or_else(|| format!("IsA(.., {t})"))?;
                let v = self.expr(x)?;
                // A `T *` that C tests with IsA may point at another node
                // type, as `(NamedArgExpr *) lfirst(lc)` does in gram.y
                // L17401; an `Id<T>` cannot hold one.
                if let Ty::Node { of: Some(of), .. } = &v.ty {
                    return Err(format!("IsA(.., {t}) on a {of} *"));
                }
                let c = self.conv(v, &Ty::any_node())?;
                let c = self.guard(c);
                Ok(Val::new(
                    format!("is_a::<{}>(cx, {c})?", node.rust_name),
                    Ty::Bool,
                ))
            }
            "list_make1" | "list_make2" | "list_make3" | "list_make4" => {
                let mut items = Vec::new();
                for a in args {
                    let v = self.expr(a)?;
                    let e = self.elem(v)?;
                    items.push(e);
                }
                let items: Vec<String> = items.into_iter().map(|e| self.guard_all(e)).collect();
                let code = format!("cx.ast.lists_mut().list_make(&[{}])", items.join(", "));
                Ok(self.result(code, Ty::List, top))
            }
            "lappend" => {
                let [l, x] = args else {
                    return Err("lappend arity".into());
                };
                let l = self.expr(l)?;
                let l = self.conv(l, &Ty::List)?;
                let l = self.guard_all(l);
                let x = self.expr(x)?;
                let x = self.elem(x)?;
                let x = self.guard_all(x);
                // list.c fails past 2^26 cells (decision D79).
                let code = format!("cx.lappend({l}, {x})?");
                Ok(self.result(code, Ty::List, top))
            }
            "lcons" => {
                let [x, l] = args else {
                    return Err("lcons arity".into());
                };
                let x = self.expr(x)?;
                let x = self.elem(x)?;
                let x = self.guard_all(x);
                let l = self.expr(l)?;
                let l = self.conv(l, &Ty::List)?;
                let l = self.guard_all(l);
                let code = format!("cx.lcons({x}, {l})?");
                Ok(self.result(code, Ty::List, top))
            }
            "list_concat" => {
                let [a, b] = args else {
                    return Err("list_concat arity".into());
                };
                let a = self.expr(a)?;
                let a = self.conv(a, &Ty::List)?;
                let a = self.guard_all(a);
                let b = self.expr(b)?;
                let b = self.conv(b, &Ty::List)?;
                let b = self.guard_all(b);
                let code = format!("cx.list_concat({a}, {b})?");
                Ok(self.result(code, Ty::List, top))
            }
            "list_length" => {
                let [l] = args else {
                    return Err("list_length arity".into());
                };
                let l = self.expr(l)?;
                let l = self.conv(l, &Ty::List)?;
                let l = self.guard(l);
                Ok(Val::new(format!("list_length(cx, {l})"), Ty::Int("i32")))
            }
            "linitial" | "lsecond" | "lthird" | "llast" => {
                let [l] = args else {
                    return Err(format!("{name} arity"));
                };
                let l = self.expr(l)?;
                let l = self.conv(l, &Ty::List)?;
                let l = self.guard(l);
                Ok(Val::new(format!("{name}(cx, {l})?"), Ty::Elem))
            }
            "lfirst" => {
                let [c] = args else {
                    return Err("lfirst arity".into());
                };
                let c = self.expr(c)?;
                if c.ty != Ty::Cell {
                    return Err("lfirst of a non-cell".into());
                }
                Ok(Val::new(format!("lfirst(cx, {})?", c.code), Ty::Elem))
            }
            "pstrdup" => {
                let [x] = args else {
                    return Err("pstrdup arity".into());
                };
                let v = self.expr(x)?;
                match v.ty {
                    // Nothing changes a string in place, so the copy can
                    // share the original.
                    Ty::Str { .. } => Ok(v),
                    Ty::Lit => Ok(self.intern(&v.code)),
                    Ty::Kw => Ok(self.hoist(
                        format!("keyword_str(cx, {})", v.code),
                        Ty::Str { null: false },
                    )),
                    other => Err(format!("pstrdup of {other:?}")),
                }
            }
            "psprintf" => self.psprintf(args),
            "strcmp" | "pg_strcasecmp" => {
                let [a, b] = args else {
                    return Err(format!("{name} arity"));
                };
                let a = self.expr(a)?;
                let a = self.str_arg(a)?;
                let b = self.expr(b)?;
                let b = self.str_arg(b)?;
                Ok(Val::new(format!("{name}(cx, {a}, {b})?"), Ty::Int("i32")))
            }
            "palloc" => {
                let [Expr::Sizeof(t)] = args else {
                    return Err("palloc of something other than sizeof".into());
                };
                if t.ptr != 0 || !self.env.private.contains_key(&t.base) {
                    return Err(format!("palloc(sizeof({t}))"));
                }
                Ok(self.hoist(
                    format!("priv_new::<{}>(cx)", t.base),
                    Ty::Priv(t.base.clone()),
                ))
            }
            // PostgreSQL 19 writes `palloc(sizeof(T))` as `palloc_object(T)`
            // (palloc.h: `((type *) palloc(sizeof(type)))`).
            "palloc_object" => {
                let [Expr::Ident(t)] = args else {
                    return Err("palloc_object of something other than a type".into());
                };
                if !self.env.private.contains_key(t) {
                    return Err(format!("palloc_object({t})"));
                }
                Ok(self.hoist(format!("priv_new::<{t}>(cx)"), Ty::Priv(t.clone())))
            }
            _ => self.helper_call(name, args, top),
        }
    }

    /// A string argument of `strcmp`: `CStr::Lit` or `CStr::Heap`.
    fn str_arg(&mut self, v: Val) -> R<String> {
        match v.ty {
            Ty::Lit => Ok(format!("CStr::Lit({})", v.code)),
            Ty::Str { .. } => {
                let c = self.conv(v, &Ty::Str { null: true })?;
                let c = self.guard(c);
                Ok(format!("CStr::Heap({c})"))
            }
            other => Err(format!("strcmp of {other:?}")),
        }
    }

    /// A value stored as a list element: `Option<NodeId>`.
    fn elem(&mut self, v: Val) -> R<String> {
        match v.ty {
            Ty::List => {
                let l = self.guard(v.code);
                Ok(self.hoist(format!("cx.ast.list_node({l})"), Ty::Elem).code)
            }
            Ty::Node { .. } | Ty::Elem | Ty::Null => self.conv(v, &Ty::Elem),
            other => Err(format!("list element of {other:?}")),
        }
    }

    /// A call's value: in a temporary unless `top`.
    fn result(&mut self, code: String, ty: Ty, top: bool) -> Val {
        if top {
            Val::new(code, ty)
        } else {
            self.hoist(code, ty)
        }
    }

    fn helper_call(&mut self, name: &str, args: &[Expr], top: bool) -> R<Val> {
        let h: Helper = self
            .env
            .helpers
            .get(name)
            .cloned()
            .ok_or_else(|| format!("no runtime helper for {name}"))?;
        // C passes `yyscanner` to some; Rust does not.
        let args: Vec<&Expr> = args
            .iter()
            .filter(|a| !matches!(a, Expr::Ident(y) if y == "yyscanner"))
            .collect();
        if args.len() != h.params.len() {
            return Err(format!(
                "{name}: C passes {} arguments, Rust takes {}",
                args.len(),
                h.params.len()
            ));
        }
        let mut codes = Vec::new();
        let mut writebacks: Vec<(Place, String, Ty)> = Vec::new();
        for (a, (_, pt)) in args.iter().zip(&h.params) {
            // Out-parameters: `&n->field`, or NULL for an optional one.
            let out_inner = pt.strip_prefix("&mut ").or_else(|| {
                pt.strip_prefix("Option<&mut ")
                    .and_then(|s| s.strip_suffix('>'))
            });
            if let Some(inner) = out_inner {
                let optional = pt.starts_with("Option<");
                match a {
                    Expr::Ident(n) if n == "NULL" && optional => {
                        codes.push("None".to_string());
                    }
                    Expr::Unary("&", target) => {
                        let place = self.place(target)?;
                        let want = self.rust_param_ty(inner)?;
                        let cur = self.read_place(&place)?;
                        let c = self.conv(cur, &want)?;
                        let t = self.fresh();
                        self.line(format!("let mut {t} = {c};"));
                        codes.push(if optional {
                            format!("Some(&mut {t})")
                        } else {
                            format!("&mut {t}")
                        });
                        writebacks.push((place, t, want));
                    }
                    _ => return Err(format!("{name}: out-parameter {a:?}")),
                }
                continue;
            }
            if pt == "&str" || pt == "&'static str" {
                let Expr::Str(s) = a else {
                    return Err(format!("{name}: &str parameter without a literal"));
                };
                codes.push(rust_str(s)?);
                continue;
            }
            if let Some(s) = pt.strip_prefix("Option<").and_then(|s| s.strip_suffix('>')) {
                if self.env.private.contains_key(s) {
                    // A private struct passed by value.
                    let v = self.expr(a)?;
                    if v.ty == Ty::Null {
                        codes.push("None".to_string());
                        continue;
                    }
                    let c = self.conv(v, &Ty::Priv(s.to_string()))?;
                    let c = self.guard(c);
                    codes.push(format!("priv_value(cx, {c})?"));
                    continue;
                }
            }
            let want = self.rust_param_ty(pt)?;
            let v = self.expr(a)?;
            let c = self.conv(v, &want)?;
            let c = if h.cx.is_some() { self.guard(c) } else { c };
            codes.push(bare(&c).to_string());
        }
        let short = h.path.rsplit("::").next().unwrap_or(&h.path).to_string();
        let cx = if h.cx.is_some() { "cx, " } else { "" };
        let mut code = format!("{short}({cx}{})", codes.join(", "));
        if code.ends_with(", )") {
            code = code.replace(", )", ")");
        }
        if h.fallible {
            code.push('?');
        }
        let ret = if h.ret == "()" {
            Ty::Void
        } else {
            self.rust_param_ty(&h.ret)?
        };
        if !writebacks.is_empty() {
            if ret != Ty::Void {
                return Err(format!("{name}: out-parameters and a result"));
            }
            self.line(format!("{code};"));
            for (place, t, ty) in writebacks {
                let target = self.place_ty(&place)?;
                let v = self.conv(Val::new(t, ty), &target)?;
                let w = match &place {
                    Place::Field { base, path, .. } => {
                        format!("cx.ast.get_mut({base}).{path} = {v};")
                    }
                    Place::Local(rust, _) => format!("{rust} = {v};"),
                    _ => return Err("out-parameter into an unsupported place".into()),
                };
                self.line(w);
            }
            return Ok(Val::new("()", Ty::Void));
        }
        if ret == Ty::Void {
            if !top {
                return Err(format!("{name} returns nothing"));
            }
            return Ok(Val::new(code, Ty::Void));
        }
        // Helpers that take `&Cx` or no context can stay inline.
        if h.cx != Some(true) {
            return Ok(Val::new(code, ret));
        }
        Ok(self.result(code, ret, top))
    }

    /// The [`Ty`] of a helper's Rust parameter or return type.
    fn rust_param_ty(&self, t: &str) -> R<Ty> {
        Ok(match t {
            "NodeId" => Ty::node(None, false, false),
            "Option<NodeId>" => Ty::any_node(),
            "ListId" => Ty::List,
            "StrId" => Ty::Str { null: false },
            "Option<StrId>" => Ty::Str { null: true },
            "Loc" => Ty::Loc,
            "bool" => Ty::Bool,
            "i32" => Ty::Int("i32"),
            "i64" => Ty::Int("i64"),
            "u32" => Ty::Int("u32"),
            "u8" => Ty::Int("u8"),
            "i16" => Ty::Int("i16"),
            _ => {
                if let Some(inner) = t
                    .strip_prefix("Option<Id<")
                    .and_then(|s| s.strip_suffix(">>"))
                {
                    let n = self
                        .env
                        .node_by_rust(inner)
                        .ok_or_else(|| format!("unknown node type {inner}"))?;
                    return Ok(Ty::node(Some(&n.c_name), true, true));
                }
                if let Some(inner) = t.strip_prefix("Id<").and_then(|s| s.strip_suffix('>')) {
                    let n = self
                        .env
                        .node_by_rust(inner)
                        .ok_or_else(|| format!("unknown node type {inner}"))?;
                    return Ok(Ty::node(Some(&n.c_name), true, false));
                }
                if let Some(e) = self.env.enum_by_rust(t) {
                    return Ok(Ty::Enum(e.c_name.clone()));
                }
                return Err(format!("helper type {t}"));
            }
        })
    }
}

/// A message: a string literal, or a temporary holding a `String`.
enum Msg {
    Lit(String),
    Owned(String),
}

impl Msg {
    /// As `impl Into<String>`.
    fn owned(self) -> String {
        match self {
            Msg::Lit(l) | Msg::Owned(l) => l,
        }
    }

    /// As `&str`.
    fn as_str(&self) -> String {
        match self {
            Msg::Lit(l) => l.clone(),
            Msg::Owned(t) => format!("{t}.as_str()"),
        }
    }
}

/// What a field access goes through.
enum FieldBase {
    Node(String),
    Priv(String),
}

/// `pg_yyget_extra(yyscanner)->parsetree`.
fn is_parsetree(base: &Expr, field: &str) -> bool {
    matches!(base, Expr::Call(f, args)
        if f == "pg_yyget_extra"
            && matches!(args.as_slice(), [Expr::Ident(y)] if y == "yyscanner"))
        && field == "parsetree"
}

/// A field of a node type: its Rust path and type.
fn node_field(env: &Env, node: &NodeModel, c_field: &str) -> R<(String, Ty)> {
    if node.hand_written {
        return Err(format!("field {c_field} of hand-written {}", node.c_name));
    }
    let f = node
        .fields
        .iter()
        .find(|f| f.c_name == c_field)
        .ok_or_else(|| format!("{} has no field {c_field}", node.c_name))?;
    let ty = match &f.kind {
        FieldKind::Node => Ty::any_node(),
        FieldKind::NodeOf(t) => {
            if env.node(t).is_none() {
                return Err(format!("field of unknown node type {t}"));
            }
            Ty::node(Some(t), true, true)
        }
        FieldKind::List => Ty::List,
        FieldKind::Str => Ty::Str { null: true },
        FieldKind::Loc => Ty::Loc,
        FieldKind::Bool => Ty::Bool,
        FieldKind::Scalar(s) => Ty::Int(s.rust),
        FieldKind::Enum(e) => Ty::Enum(e.clone()),
    };
    Ok((f.rust_path.clone(), ty))
}

/// Collect the locals assigned anywhere after their declaration.
fn collect_assigned(s: &Stmt, out: &mut HashSet<String>) {
    fn expr(e: &Expr, out: &mut HashSet<String>) {
        match e {
            Expr::Assign(_, l, r) => {
                if let Expr::Ident(n) = &**l {
                    out.insert(n.clone());
                }
                expr(l, out);
                expr(r, out);
            }
            Expr::Postfix(_, x) | Expr::Unary("++" | "--", x) => {
                if let Expr::Ident(n) = &**x {
                    out.insert(n.clone());
                }
            }
            Expr::Unary("&", x) => {
                if let Expr::Ident(n) = &**x {
                    out.insert(n.clone());
                }
                expr(x, out);
            }
            Expr::Unary(_, x) | Expr::Cast(_, x) => expr(x, out),
            Expr::Call(_, args) | Expr::Comma(args) => args.iter().for_each(|a| expr(a, out)),
            Expr::Field(b, _, _) => expr(b, out),
            Expr::Index(a, b) | Expr::Binary(_, a, b) => {
                expr(a, out);
                expr(b, out);
            }
            Expr::Cond(a, b, c) => {
                expr(a, out);
                expr(b, out);
                expr(c, out);
            }
            _ => {}
        }
    }
    match s {
        Stmt::Block(xs) => xs.iter().for_each(|x| collect_assigned(x, out)),
        Stmt::Decl(_, ds) => ds
            .iter()
            .filter_map(|d| d.init.as_ref())
            .for_each(|e| expr(e, out)),
        Stmt::Expr(e) => expr(e, out),
        Stmt::If(c, a, b) => {
            expr(c, out);
            collect_assigned(a, out);
            if let Some(b) = b {
                collect_assigned(b, out);
            }
        }
        Stmt::Foreach(c, l, b) => {
            out.insert(c.clone());
            expr(l, out);
            collect_assigned(b, out);
        }
        Stmt::Switch(e, arms) => {
            expr(e, out);
            for (_, body) in arms {
                body.iter().for_each(|x| collect_assigned(x, out));
            }
        }
        Stmt::Break | Stmt::Empty => {}
    }
}

/// How many assignments to `$$` the action makes.
fn count_yyval_writes(s: &Stmt) -> usize {
    fn expr(e: &Expr) -> usize {
        match e {
            Expr::Assign(_, l, r) => {
                usize::from(matches!(&**l, Expr::Dollar(None, _))) + expr(l) + expr(r)
            }
            Expr::Unary(_, x) | Expr::Cast(_, x) | Expr::Postfix(_, x) => expr(x),
            Expr::Call(_, args) | Expr::Comma(args) => args.iter().map(expr).sum(),
            Expr::Field(b, _, _) => expr(b),
            Expr::Index(a, b) | Expr::Binary(_, a, b) => expr(a) + expr(b),
            Expr::Cond(a, b, c) => expr(a) + expr(b) + expr(c),
            _ => 0,
        }
    }
    match s {
        Stmt::Block(xs) => xs.iter().map(count_yyval_writes).sum(),
        Stmt::Decl(_, ds) => ds.iter().filter_map(|d| d.init.as_ref()).map(expr).sum(),
        Stmt::Expr(e) => expr(e),
        Stmt::If(c, a, b) => {
            expr(c) + count_yyval_writes(a) + b.as_deref().map_or(0, count_yyval_writes)
        }
        Stmt::Foreach(_, l, b) => expr(l) + count_yyval_writes(b),
        Stmt::Switch(e, arms) => {
            expr(e)
                + arms
                    .iter()
                    .flat_map(|(_, b)| b.iter())
                    .map(count_yyval_writes)
                    .sum::<usize>()
        }
        Stmt::Break | Stmt::Empty => 0,
    }
}

/// How many times the statement mentions `$$`, read or written.
fn count_yyval_mentions(s: &Stmt) -> usize {
    match s {
        Stmt::Block(xs) => xs.iter().map(count_yyval_mentions).sum(),
        Stmt::Decl(_, ds) => ds
            .iter()
            .filter_map(|d| d.init.as_ref())
            .map(count_yyval_mentions_expr)
            .sum(),
        Stmt::Expr(e) => count_yyval_mentions_expr(e),
        Stmt::If(c, a, b) => {
            count_yyval_mentions_expr(c)
                + count_yyval_mentions(a)
                + b.as_deref().map_or(0, count_yyval_mentions)
        }
        Stmt::Foreach(_, l, b) => count_yyval_mentions_expr(l) + count_yyval_mentions(b),
        Stmt::Switch(e, arms) => {
            count_yyval_mentions_expr(e)
                + arms
                    .iter()
                    .flat_map(|(_, b)| b.iter())
                    .map(count_yyval_mentions)
                    .sum::<usize>()
        }
        Stmt::Break | Stmt::Empty => 0,
    }
}

fn count_yyval_mentions_expr(e: &Expr) -> usize {
    match e {
        Expr::Dollar(None, _) => 1,
        Expr::Assign(_, l, r) | Expr::Index(l, r) | Expr::Binary(_, l, r) => {
            count_yyval_mentions_expr(l) + count_yyval_mentions_expr(r)
        }
        Expr::Unary(_, x) | Expr::Cast(_, x) | Expr::Postfix(_, x) | Expr::Field(x, _, _) => {
            count_yyval_mentions_expr(x)
        }
        Expr::Call(_, args) | Expr::Comma(args) => args.iter().map(count_yyval_mentions_expr).sum(),
        Expr::Cond(a, b, c) => {
            count_yyval_mentions_expr(a)
                + count_yyval_mentions_expr(b)
                + count_yyval_mentions_expr(c)
        }
        _ => 0,
    }
}

/// C's truth value of a translated expression.
fn truth(v: &Val) -> R<String> {
    Ok(match &v.ty {
        Ty::Bool => v.code.clone(),
        Ty::Int(_) => format!("({} != 0)", v.code),
        Ty::IntLit(n) => (*n != 0).to_string(),
        Ty::Node { null: true, .. } | Ty::Elem | Ty::Str { null: true } | Ty::Priv(_) => {
            format!("{}.is_some()", paren(&v.code))
        }
        Ty::Node { null: false, .. } | Ty::Str { null: false } | Ty::Lit => "true".into(),
        Ty::List => format!("!{}.is_nil()", paren(&v.code)),
        Ty::Enum(_) => format!("({} as i32 != 0)", v.code),
        Ty::Null => "false".into(),
        other => return Err(format!("truth value of {other:?}")),
    })
}

/// The integer kind of a scalar: `Some(Some(rust type))`, `Some(None)`
/// for an integer constant, `None` if not a scalar.
fn scalar_kind(t: &Ty) -> Option<Option<&'static str>> {
    match t {
        Ty::Int(t) => Some(Some(t)),
        Ty::IntLit(_) => Some(None),
        Ty::Enum(_) | Ty::Bool | Ty::Loc => Some(Some("i32")),
        _ => None,
    }
}

/// C's integer promotion.
fn promote(t: &'static str) -> &'static str {
    match t {
        "u8" | "i16" | "u16" | "i32" => "i32",
        t => t,
    }
}

fn wider(a: &'static str, b: &'static str) -> &'static str {
    let rank = |t: &str| match t {
        "i32" => 0,
        "u32" => 1,
        "i64" => 2,
        _ => 3,
    };
    if rank(a) >= rank(b) { a } else { b }
}

/// The common type of the two arms of `?:`.
fn unify(a: &Ty, b: &Ty) -> Option<Ty> {
    if a == b {
        return Some(a.clone());
    }
    Some(match (a, b) {
        (Ty::Null, t) | (t, Ty::Null) => match t {
            Ty::Node { of, typed, .. } => Ty::Node {
                of: of.clone(),
                typed: *typed,
                null: true,
            },
            Ty::Str { .. } | Ty::Lit => Ty::Str { null: true },
            Ty::List | Ty::Elem | Ty::Priv(_) => t.clone(),
            _ => return None,
        },
        (Ty::IntLit(_), Ty::Int(t)) | (Ty::Int(t), Ty::IntLit(_)) => Ty::Int(t),
        (Ty::IntLit(_), Ty::IntLit(_)) => Ty::Int("i32"),
        (Ty::Node { .. } | Ty::Elem, Ty::Node { .. } | Ty::Elem) => Ty::any_node(),
        (Ty::Str { .. } | Ty::Lit, Ty::Str { .. } | Ty::Lit) => Ty::Str { null: true },
        _ => return None,
    })
}

/// An integer constant as Rust type `t`.
fn int_literal(n: i64, t: &str, code: &str) -> R<String> {
    let fits = match t {
        "i32" => i32::try_from(n).is_ok(),
        "i64" => true,
        "u32" => u32::try_from(n).is_ok(),
        "u8" => u8::try_from(n).is_ok(),
        "i16" => i16::try_from(n).is_ok(),
        "u16" => u16::try_from(n).is_ok(),
        _ => false,
    };
    if !fits {
        return Err(format!("{n} does not fit {t}"));
    }
    // Keep the constant's name where there is one.
    Ok(if code.chars().all(|c| c == '-' || c.is_ascii_digit()) {
        n.to_string()
    } else if t == "i32" {
        code.to_string()
    } else {
        format!("({code} as {t})")
    })
}

/// `{ lines; code }`, or just `code` without lines.
fn block_expr(lines: &[String], code: &str) -> String {
    if lines.is_empty() {
        return code.to_string();
    }
    let mut s = String::from("{ ");
    for l in lines {
        s.push_str(l.trim());
        s.push(' ');
    }
    let _ = write!(s, "{code} }}");
    s
}

/// Parenthesize unless the code binds at least as tightly as a method
/// call: a path, a call, a field or method chain, or code already in
/// parentheses.
fn paren(c: &str) -> String {
    if binds_tightly(c) {
        c.to_string()
    } else {
        format!("({c})")
    }
}

/// No operator outside brackets and string literals, and no prefix
/// operator.
fn binds_tightly(c: &str) -> bool {
    if c.is_empty() || c.starts_with(['!', '-', '*', '&']) || c.starts_with("if ") {
        return false;
    }
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escaped = false;
    for ch in c.chars() {
        if in_str {
            match (escaped, ch) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_str = false,
                _ => {}
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ' ' if depth == 0 => return false,
            _ => {}
        }
    }
    true
}

fn balanced_outer(c: &str) -> bool {
    let mut depth = 0;
    for (i, ch) in c.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && i + 1 != c.len() {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

/// `code` without parentheses around all of it.
fn bare(code: &str) -> &str {
    let mut c = code;
    while c.starts_with('(') && c.ends_with(')') && balanced_outer(c) {
        c = &c[1..c.len() - 1];
    }
    c
}

/// Does `code` use the identifier `name`?
fn mentions(code: &str, name: &str) -> bool {
    let b = code.as_bytes();
    let mut from = 0;
    while let Some(i) = code[from..].find(name) {
        let s = from + i;
        let e = s + name.len();
        let before = s == 0 || !(b[s - 1].is_ascii_alphanumeric() || b[s - 1] == b'_');
        let after = e == b.len() || !(b[e].is_ascii_alphanumeric() || b[e] == b'_');
        if before && after {
            return true;
        }
        from = e;
    }
    false
}

/// A path, a literal or a slot read: safe to repeat and to call methods on.
fn is_simple(c: &str) -> bool {
    let plain = c
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' || ch == ':');
    let slot = (c.starts_with("rhs.") || c.starts_with("yyval.as_"))
        && c.ends_with(')')
        && !c.contains(' ')
        && c.matches('(').count() == 1;
    plain || slot
}

/// The Rust string literals in `code`.
fn string_literals(code: &str) -> Vec<String> {
    let b = code.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' {
            let start = i;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            out.push(code[start..=i.min(b.len() - 1)].to_string());
        }
        i += 1;
    }
    out
}

/// A Rust string literal for C's bytes.
pub fn rust_str(s: &[u8]) -> R<String> {
    let s = std::str::from_utf8(s).map_err(|_| "non-UTF-8 string literal")?;
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_ascii_graphic() || c == ' ' => out.push(c),
            c => {
                let _ = write!(out, "\\u{{{:x}}}", c as u32);
            }
        }
    }
    out.push('"');
    Ok(out)
}

fn rust_char(c: u8) -> String {
    match c {
        b'\'' => "'\\''".into(),
        b'\\' => "'\\\\'".into(),
        0 => "'\\0'".into(),
        c if c.is_ascii_graphic() || c == b' ' => format!("'{}'", c as char),
        c => format!("'\\x{c:02x}'"),
    }
}
