//! # pg-deparse
//!
//! Prints a raw parse tree as SQL text that parses back to the same tree
//! (TODO-TASKS.md item 10, decision D101).
//!
//! ```
//! use pg_parser::{ParseOptions, parse};
//!
//! let out = parse("select a+b*c from t where x not in (1,2)", &ParseOptions::default()).unwrap();
//! let text = pg_deparse::deparse(&out.ast, out.stmts, Default::default()).unwrap();
//! assert_eq!(text, "SELECT a + b * c FROM t WHERE x NOT IN (1, 2)");
//! ```
//!
//! ## What "the same tree" means
//!
//! [`deparse`]'s text, parsed again in the same parse mode, gives a tree
//! that [`pg_ast::walk::equal_except_locations`] calls equal to the one
//! printed: every field but the locations, which say where in the source
//! a node was and so cannot survive a new text. That holds under every
//! setting of the scanner (`standard_conforming_strings` and the rest):
//! a string with a backslash prints as `E'...'`, which reads the same
//! under each. Printing is stable: the text of the reparsed tree is the
//! text again. `pg-difftest deparse` checks both on every input set that
//! `check` reads (TODO.md item 22).
//!
//! One exception: the text can need more of the parser's stack than the
//! statement did, and that stack has a limit (`YYMAXDEPTH`, 10,000
//! entries). So the text can fail to parse ("memory exhausted") when the
//! statement itself takes a third of that stack or more, which several
//! hundred levels of nesting can, or when it chains thousands of
//! operators written as `OPERATOR(op)`, such as `a OPERATOR(=) b
//! OPERATOR(=) c ...` (decision D101).
//!
//! The text is the printer's own spelling, not the source's: keywords in
//! upper case, and one spelling for the trees that several spellings build
//! (`int` and `integer` are both `pg_catalog.int4`; `x::t` and `CAST(x AS
//! t)` are both a `TypeCast`, printed as the first where it fits). Its
//! quotes, parentheses and spaces are a style, and more than the parser
//! needs: the name `a$b` prints as `"a$b"`, as PostgreSQL's
//! `quote_identifier` writes it, and `CREATE INDEX i ON t (lower(a))` as
//! `CREATE INDEX i ON t ((lower(a)))`.
//!
//! ## How
//!
//! - **No recursion** (AGENT.md rule 5): a tree is as deep as its input is
//!   long, so the printer keeps a stack of work (`machine.rs`), and a
//!   million-level chain prints on a small thread.
//! - **Parentheses** around an operand come from gram.y's precedence
//!   declarations, decided per node from its parent's context
//!   (`prec.rs`).
//! - **Names** are bare where the word has only lower-case ASCII letters,
//!   digits and `_`, does not start with a digit, and is no keyword that
//!   the position refuses (`Class` in `out.rs`). Every other name is
//!   quoted, and so is one that the parser would read as syntax together
//!   with the word beside it, as the lookahead filter does with `NULLS
//!   FIRST` and `WITH TIME`.
//! - **Trees no parse builds** are refused where the printer can see that
//!   no text would give them back ([`DeparseError`]). Every node type
//!   that a parse builds has a printer (decision D102), so [`deparse`]
//!   refuses nothing else. Text written as the tree holds it, an
//!   operator's name, a Float's digits, a bit string, must be what the
//!   scanner would have made, so a tree that a program builds cannot
//!   print as more tokens than it holds.
//!
//! ## One node of a tree
//!
//! [`deparse`] prints the result of a parse. Three functions print one
//! node of a tree, wherever it stands, and only borrow the tree:
//!
//! | Function | Prints |
//! |---|---|
//! | [`deparse_stmt`] | a statement: one of a script, the query of a PREPARE or a view, an element of CREATE SCHEMA |
//! | [`deparse_expr`] | an expression: a column's DEFAULT, the condition of a policy or a WHERE |
//! | [`deparse_type`] | a type: a column's, a cast's |
//!
//! Each refuses a node of another kind. The text is the node's alone, so
//! it can need parentheses where a caller puts it, or not fit there at
//! all: each function's doc says where. `tests/alone.rs` reads texts
//! back with pg-parser alone, where their nodes stood or in a WHERE, and
//! pg-difftest's `tests/deparse_alone.rs` reads the text of each node of
//! about fifty inputs with PostgreSQL too, in a place that the function's
//! doc names. `pg-difftest deparse` checks [`deparse`] alone on every
//! input set (decision D101).
//!
//! ## Status
//!
//! By the statement classes of `pg-difftest check` (decision D47):
//!
//! | Class | Status |
//! |---|---|
//! | Expressions and SELECT, PL/pgSQL's expressions and assignments, type names | printed |
//! | DML: INSERT, UPDATE and DELETE | printed |
//! | MERGE and WITH | printed |
//! | Table DDL: CREATE TABLE, CREATE FOREIGN TABLE, CREATE TABLE AS and MATERIALIZED VIEW, CREATE INDEX, ALTER TABLE and the ALTERs that share its commands | printed |
//! | Other DDL | printed: the statements on an object of any type (DROP, COMMENT ON, SECURITY LABEL, ALTER EXTENSION's ADD and DROP, and ALTER's RENAME, SET SCHEMA, OWNER TO and DEPENDS ON EXTENSION), functions and their kin (CREATE and ALTER FUNCTION, PROCEDURE and ROUTINE, with their SET and RESET, CREATE CAST, CREATE CONVERSION, CREATE TRANSFORM and CREATE LANGUAGE), types and their kin (CREATE TYPE and DOMAIN, CREATE AGGREGATE, OPERATOR and COLLATION, CREATE TEXT SEARCH PARSER, DICTIONARY, TEMPLATE and CONFIGURATION, ALTER TYPE, DOMAIN and OPERATOR, ALTER TEXT SEARCH DICTIONARY and CONFIGURATION, and ALTER COLLATION), operator classes and families (CREATE OPERATOR CLASS and FAMILY, and ALTER OPERATOR FAMILY), sequences, views and rules (CREATE and ALTER SEQUENCE, CREATE VIEW, CREATE RULE), schemas and triggers (CREATE SCHEMA, CREATE TRIGGER, CREATE and ALTER EVENT TRIGGER), roles, policies and statistics (CREATE, ALTER and DROP ROLE, USER and GROUP, ALTER ROLE's SET and RESET, CREATE and ALTER POLICY, CREATE and ALTER STATISTICS), extensions and foreign data (CREATE EXTENSION, ALTER EXTENSION's UPDATE, CREATE ACCESS METHOD, CREATE and ALTER FOREIGN DATA WRAPPER and SERVER, CREATE, ALTER and DROP USER MAPPING, IMPORT FOREIGN SCHEMA), databases and tablespaces (CREATE, ALTER and DROP DATABASE, ALTER DATABASE's SET and RESET and REFRESH COLLATION VERSION, CREATE and DROP TABLESPACE, ALTER TABLESPACE's SET and RESET), and publications and subscriptions (CREATE and ALTER PUBLICATION, CREATE, ALTER and DROP SUBSCRIPTION): every statement of the class |
//! | Utility statements | printed: GRANT and REVOKE, of privileges and of roles, ALTER DEFAULT PRIVILEGES, SET, RESET and SHOW, ALTER SYSTEM, SET CONSTRAINTS, DISCARD, the statements that control transactions (BEGIN, START TRANSACTION, COMMIT, ROLLBACK, SAVEPOINT, RELEASE SAVEPOINT, ROLLBACK TO SAVEPOINT, PREPARE TRANSACTION, COMMIT PREPARED and ROLLBACK PREPARED), cursors (DECLARE, FETCH, MOVE and CLOSE), prepared statements (PREPARE, EXECUTE and DEALLOCATE), and the statements that maintain a database's data (VACUUM and ANALYZE, CLUSTER, REINDEX, LOCK, TRUNCATE, REFRESH MATERIALIZED VIEW, CHECKPOINT, LOAD, DROP OWNED and REASSIGN OWNED, and PostgreSQL 19's REPACK and WAIT FOR LSN), CALL and DO, LISTEN, NOTIFY and UNLISTEN, EXPLAIN, and COPY: every statement of the class |
//! | JSON and XML | printed: XML's expressions and XMLTABLE, and SQL/JSON's predicate, constructors, functions and aggregates (IS JSON, JSON_OBJECT, JSON_ARRAY, JSON(), JSON_SCALAR, JSON_SERIALIZE, JSON_QUERY, JSON_VALUE, JSON_EXISTS, JSON_OBJECTAGG and JSON_ARRAYAGG), and JSON_TABLE: every statement of the class |

// Rule 6: no panic on any input. Outside tests the constructs that can
// panic are refused (decision D88); `cargo xtask panics` checks the
// compiled code as well.
#![cfg_attr(
    not(test),
    deny(
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_used
    )
)]

mod call;
mod copy;
mod cursor;
mod database;
mod define;
mod dml;
mod explain;
mod expr;
mod extension;
mod foreign;
mod func;
mod grant;
mod json;
mod machine;
mod maint;
mod merge;
mod notify;
mod object;
mod opclass;
mod out;
mod parts;
mod policy;
mod prec;
mod publication;
mod relation;
mod role;
mod schema;
mod select;
mod session;
mod stats;
mod stmt;
mod subscription;
mod table;
mod tablespace;
mod trigger;
mod xmltable;

use std::fmt;

use pg_ast::view::NodeRef;
use pg_ast::{Ast, ListId, ListRef, NodeId, NodeTag};
use pg_parser::RawParseMode;

use crate::machine::{Printer, R, Role, Sel, invalid};
use crate::out::Punct;

/// A tree that [`deparse`] cannot print: no parse builds it, and no text
/// gives it back. Or a node that is not of the kind that
/// [`deparse_stmt`], [`deparse_expr`] or [`deparse_type`] prints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DeparseError {
    /// The node that the printer stopped at. `None` if it got to no node, or
    /// came to an id in a list that this tree does not have.
    pub node: Option<NodeId>,
    /// The type of the node at fault: `node`'s, or that of a node below it,
    /// which `node`'s printer reads itself. For a NULL, or for a node of
    /// another type than gram.y puts there, it can be the type that belongs
    /// there.
    pub tag: Option<NodeTag>,
    /// What is wrong with it.
    pub detail: &'static str,
}

impl DeparseError {
    /// The error, from the printer of `node`.
    fn at(self, node: NodeRef<'_>) -> DeparseError {
        DeparseError {
            node: Some(node.id()),
            tag: self.tag.or(Some(node.tag())),
            ..self
        }
    }
}

impl fmt::Display for DeparseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.tag {
            // The type's name. The tag's `Debug` spells nine otherwise, and
            // Rust 1.101 derives it with an `unwrap`, which `cargo xtask
            // panics` lists (decision D88).
            Some(tag) => write!(f, "invalid tree: {}: {}", tag.meta().rust_name, self.detail),
            None => write!(f, "invalid tree: {}", self.detail),
        }
    }
}

impl std::error::Error for DeparseError {}

/// Prints the result list of a parse in `mode`: the statements of the
/// `Default` mode joined by `; `, the expression of `PlpgsqlExpr`, the
/// assignment of `PlpgsqlAssign1`-`3`, or the type of `TypeName`.
///
/// No node may be its own descendant, as none is in the tree of a parse.
/// The printer does not check it, and neither do the walks of
/// [`pg_ast::walk`]: with such a node it runs until the memory ends.
///
/// The keywords of this build's major decide which names print bare. A
/// later major can reserve a word that this one does not, so print a text
/// with the build of the major that reads it.
///
/// # Errors
///
/// If the printer sees that no parse builds the tree. It checks each id
/// that it reads: the id must name a node, a list or a string of `ast`,
/// an `Id<T>` must name a `T`, and a string's bytes must be UTF-8. An id
/// of another [`Ast`] fails the check, unless `ast` has such a thing with
/// the same number. The printer cannot tell that from the right one, and
/// prints it.
pub fn deparse(ast: &Ast, stmts: ListId, mode: RawParseMode) -> Result<String, DeparseError> {
    let mut p = Printer::new(ast);
    let list = ListRef::new(ast, stmts);
    let one = || -> Result<NodeRef<'_>, DeparseError> {
        match (list.len(), list.first()) {
            (1, Some(Some(node))) => Ok(node),
            _ => Err(invalid(
                None,
                "a parse mode that gives one node, with another number",
            )),
        }
    };
    match mode {
        RawParseMode::Default => {
            for (i, node) in list.iter().enumerate() {
                if i > 0 {
                    p.p(Punct::Semi);
                }
                let node = node.ok_or_else(|| invalid(None, "a NULL statement"))?;
                p.node(raw_stmt(node)?, Role::Stmt);
            }
        }
        RawParseMode::TypeName => type_name(&mut p, one()?)?,
        RawParseMode::PlpgsqlExpr => p.node(raw_stmt(one()?)?, Role::Select(Sel::Plpgsql)),
        RawParseMode::PlpgsqlAssign1 => pl_assign(&mut p, one()?, 1)?,
        RawParseMode::PlpgsqlAssign2 => pl_assign(&mut p, one()?, 2)?,
        RawParseMode::PlpgsqlAssign3 => pl_assign(&mut p, one()?, 3)?,
    }
    p.finish()
}

/// The assignment of `PlpgsqlAssign1`-`3`, whose number is `nnames`.
fn pl_assign<'a>(p: &mut Printer<'a>, node: NodeRef<'a>, nnames: i32) -> R {
    let stmt = raw_stmt(node)?;
    p.print(stmt, |p| select::pl_assign(p, stmt, nnames))
}

/// The statement of a `RawStmt`.
fn raw_stmt(node: NodeRef<'_>) -> Result<NodeRef<'_>, DeparseError> {
    match node {
        NodeRef::RawStmt(r) => r
            .stmt()
            .ok_or_else(|| invalid(None, "a RawStmt without a statement").at(node)),
        _ => Err(invalid(None, "a statement that is not in a RawStmt").at(node)),
    }
}

/// The type of the `TypeName` mode, `MODE_TYPE_NAME Typename` (gram.y
/// L920).
fn type_name<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    p.print(node, |p| match node {
        NodeRef::TypeName(t) => parts::typename(p, t),
        _ => Err(invalid(None, "a type that is not a TypeName")),
    })
}

/// Prints the statement `node` alone, without a semicolon: a `RawStmt`,
/// or a statement from anywhere in the tree, as `PrepareStmt.query` or
/// `CreateSchemaStmt.schema_elts` holds it.
///
/// ```
/// use pg_ast::view::NodeRef;
/// use pg_parser::{ParseOptions, parse};
///
/// let sql = "prepare p (int) as select a from t where b = $1";
/// let out = parse(sql, &ParseOptions::default()).unwrap();
/// let stmt = out.statements().next().unwrap().stmt();
/// let Some(NodeRef::PrepareStmt(prepare)) = stmt else {
///     panic!("{stmt:?}");
/// };
/// let query = prepare.query().unwrap().id();
/// let text = pg_deparse::deparse_stmt(&out.ast, query).unwrap();
/// assert_eq!(text, "SELECT a FROM t WHERE b = $1");
/// ```
///
/// The text reads back in the `Default` mode. The result of a PL/pgSQL
/// mode is for [`deparse`] in that mode: an expression's is a SELECT here,
/// or a refusal.
///
/// Inside another statement, a query can need parentheses that the text
/// does not have: in a WITH, a FROM, a COPY or an expression, as an
/// operand of UNION, and before a WITH that its last expression would
/// take, as in `CREATE VIEW v AS (SELECT a IS JSON) WITH CHECK OPTION`.
///
/// # Errors
///
/// If no parse builds the statement, or `node` is no id of a statement of
/// `ast`. Four kinds of statement do not stand alone, and are refused:
/// the RETURN of a function's body, the GRANT or REVOKE of ALTER DEFAULT
/// PRIVILEGES, the assignment of a PL/pgSQL mode, and the expression of
/// one with DISTINCT and no target, as in `DISTINCT FROM t`, which no
/// SELECT has (gram.y L12952).
pub fn deparse_stmt(ast: &Ast, node: NodeId) -> Result<String, DeparseError> {
    let mut p = Printer::new(ast);
    let node = node_at(ast, node)?;
    let stmt = match node {
        NodeRef::RawStmt(_) => raw_stmt(node)?,
        _ => node,
    };
    p.node(stmt, Role::Stmt);
    p.finish()
}

/// Prints the expression `node` alone, as a WHERE clause would hold it:
/// an expression from anywhere in the tree, or the `CURRENT OF c` of an
/// UPDATE or a DELETE.
///
/// ```
/// use pg_ast::view::NodeRef;
/// use pg_parser::{ParseOptions, parse};
///
/// let sql = "create policy p on t using (a > 0 or b)";
/// let out = parse(sql, &ParseOptions::default()).unwrap();
/// let stmt = out.statements().next().unwrap().stmt();
/// let Some(NodeRef::CreatePolicyStmt(policy)) = stmt else {
///     panic!("{stmt:?}");
/// };
/// let condition = policy.qual().unwrap().id();
/// let text = pg_deparse::deparse_expr(&out.ast, condition).unwrap();
/// assert_eq!(text, "a > 0 OR b");
/// ```
///
/// The text has no parentheses around it. Write them where gram.y takes
/// less than an `a_expr`: around an operand, the `x` of `x::t`, or a
/// column's DEFAULT, which is a `b_expr` (gram.y L4005), as in `DEFAULT
/// (a AND b)`. Write them too where gram.y would read the next word
/// together with the text, as in `JSON((a IS JSON) WITH UNIQUE KEYS)` and
/// `OVER (ROWS (unbounded) PRECEDING)`: without them, both parse as
/// another tree.
///
/// The function of a FROM or a CALL and the value of a SET take no
/// parentheses, and less than an expression: a function's call
/// (`func_table`, gram.y L14032, and `CallStmt`, L1150) and a constant
/// (`var_value`, L1816). The text of a call fits in a FROM and a CALL as
/// it is, and a constant's after `SET a TO`. A cast's does not: it prints
/// as `x::t`, which none of them takes, where a FROM writes `CAST(1 AS
/// int)` (L15887) and a SET `INTERVAL '1' HOUR` (`zone_value`, L1848), as
/// in `SET TIME ZONE INTERVAL '1' HOUR`. And a word that SET keeps as a
/// constant prints as the constant: the `DOCUMENT` of `SET XML OPTION
/// DOCUMENT` (L1783) prints as `'DOCUMENT'`.
///
/// A target that is a lone `*` prints as `*`, though a WHERE clause does
/// not take it, so that a caller can print a target list one value at a
/// time.
///
/// # Errors
///
/// If no parse builds the expression, or `node` is no id of an expression
/// of `ast`. A node that holds one is refused too, such as a `ResTarget`
/// or a function's `NamedArgExpr`.
pub fn deparse_expr(ast: &Ast, node: NodeId) -> Result<String, DeparseError> {
    let mut p = Printer::new(ast);
    let node = node_at(ast, node)?;
    // The `*` of a target list is no expression: it prints here, and the
    // printer of expressions refuses it inside one.
    if expr::is_star(node) {
        p.p(Punct::Star);
    } else {
        p.print(node, |p| dml::condition(p, node))?;
    }
    p.finish()
}

/// Prints the type `node`, a `TypeName`, alone: a column's, a cast's, a
/// function argument's.
///
/// ```
/// use pg_ast::view::NodeRef;
/// use pg_parser::{ParseOptions, parse};
///
/// let sql = "create table t (a numeric(10, 2)[] not null)";
/// let out = parse(sql, &ParseOptions::default()).unwrap();
/// let stmt = out.statements().next().unwrap().stmt();
/// let Some(NodeRef::CreateStmt(table)) = stmt else {
///     panic!("{stmt:?}");
/// };
/// let Some(Some(NodeRef::ColumnDef(column))) = table.table_elts().first() else {
///     panic!("no column");
/// };
/// let ty = column.type_name().unwrap().id().node();
/// let text = pg_deparse::deparse_type(&out.ast, ty).unwrap();
/// assert_eq!(text, "pg_catalog.numeric(10, 2)[]");
/// ```
///
/// The text reads back in the `TypeName` mode, and in a statement where
/// gram.y takes a `Typename`. It needs no parentheses there.
///
/// # Errors
///
/// If no parse builds the type, or `node` is no id of a `TypeName` of
/// `ast`. A type written with `%TYPE`, as in `CREATE FUNCTION f(a
/// t.b%TYPE)`, is refused too: only a `func_type` (gram.y L8595-L8609)
/// has it, and the mode reads a `Typename`.
pub fn deparse_type(ast: &Ast, node: NodeId) -> Result<String, DeparseError> {
    let mut p = Printer::new(ast);
    type_name(&mut p, node_at(ast, node)?)?;
    p.finish()
}

/// The node that a caller asks for.
fn node_at(ast: &Ast, node: NodeId) -> Result<NodeRef<'_>, DeparseError> {
    ast.view(node)
        .ok_or_else(|| invalid(None, "a node id outside the tree"))
}
