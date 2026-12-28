//! The program that `cargo xtask panics` builds and reads (decision D88):
//! it calls what turso calls, and pg-deparse's public functions, so that
//! the release build of this binary holds the code that
//! `pg_parser::parse`, `pg_lexer::scan`, the view and the deparser
//! run, and the scan can list every call in it that can panic.
//! `cargo xtask stack-sizes` reads each function's frame from the same
//! binary (decision D89).
//!
//! It also runs: it parses its standard input and prints a sum of what it
//! read, so that nothing it calls is optimised away. The options and the
//! entry points are opaque to the compiler: no code is specialised for
//! one value of the options, so the binary holds the code for every
//! value, and no entry point is inlined here, so each has its own frame.
//!
//! ```text
//! echo 'SELECT a FROM t' | cargo run --release -p pg-parser --example panic_probe
//! ```

use std::hint::black_box;
use std::io::Read;

use pg_ast::view::NodeRef;
use pg_ast::{Ast, ListId, ListRef, Loc, NodeId};
use pg_deparse::DeparseError;
use pg_lexer::{LexConfig, Scan, ScanFailure};
use pg_parser::{ParseFailure, ParseOptions, ParseOutput, Parser, RawParseMode};

type Parse = fn(&str, &ParseOptions) -> Result<ParseOutput, ParseFailure>;
type ParseReused = fn(&mut Parser, &str, &ParseOptions) -> Result<ParseOutput, ParseFailure>;
type ScanFn = fn(&str, LexConfig) -> Result<Scan<'_>, ScanFailure>;
type Deparse = fn(&Ast, ListId, RawParseMode) -> Result<String, DeparseError>;
type DeparseNode = fn(&Ast, NodeId) -> Result<String, DeparseError>;

fn main() {
    let mut sql = String::new();
    if std::io::stdin().read_to_string(&mut sql).is_err() {
        return;
    }
    let opts = black_box(ParseOptions::default());
    let parse: Parse = black_box(pg_parser::parse);
    let parse_reused: ParseReused = black_box(Parser::parse);
    let scan: ScanFn = black_box(pg_lexer::scan);
    let deparse: Deparse = black_box(pg_deparse::deparse);
    let deparse_node: [DeparseNode; 3] = black_box([
        pg_deparse::deparse_stmt,
        pg_deparse::deparse_expr,
        pg_deparse::deparse_type,
    ]);
    let mut sum = 0usize;

    // `pg_parser::parse` and what turso reads from its output.
    match parse(&sql, &opts) {
        Ok(mut out) => {
            for stmt in out.statements() {
                sum += stmt.text().map_or(0, str::len);
                sum += usize::try_from(stmt.stmt_location()).unwrap_or(0);
                if let Some(node) = out.ast.view(stmt.id().node()) {
                    sum += node.descendants().map(read_node).sum::<usize>();
                }
            }
            sum += out.stmt_spans().len() + out.max_depth() + out.notices.len();
            // The tree's text (D101), and the first statement's through each
            // function that prints one node, or its refusal.
            sum += read_text(deparse(&out.ast, out.stmts, opts.mode));
            if let Some(stmt) = out.statements().next() {
                for print in deparse_node {
                    sum += read_text(print(&out.ast, stmt.id().node()));
                }
            }
            // turso builds trees in a clone of the parse's arena (D77).
            let mut ast = out.ast.clone();
            sum += build(&mut ast, out.stmts);
            if let Some(&Some(first)) = out.ast.lists().items(out.stmts).first() {
                sum += out.ast.copy_subtree(first).map_or(0, NodeId::index);
            }
        }
        Err(failure) => {
            sum += failure.error.to_string().len();
            sum += usize::try_from(failure.error.cursor(&sql)).unwrap_or(0);
            sum += failure.notices.len();
        }
    }

    // A reused parser, as a server keeps one per connection.
    let mut parser = Parser::new();
    for _ in 0..2 {
        match parse_reused(&mut parser, &sql, &opts) {
            Ok(out) => {
                sum += out.ast.len();
                parser.recycle(out);
            }
            Err(failure) => sum += failure.error.message.len(),
        }
    }

    // `pg_lexer::scan`, which turso's ten scan sites use (D61), with each
    // token's keyword.
    match scan(&sql, opts.lex) {
        Ok(scan) => {
            for token in scan.tokens() {
                sum += token.keyword().map_or(0, |k| k.name.len());
                sum += token.keyword_category().map_or(0, |c| c as usize);
            }
        }
        Err(failure) => sum += failure.error.to_string().len(),
    }
    // A word's keyword, as turso's quote_identifier() looks it up.
    for word in sql.split_whitespace() {
        if let Some(id) = pg_lexer::keywords::lookup(word.as_bytes()) {
            sum += pg_lexer::keywords::keyword(id).category as usize;
        }
    }
    println!("{sum}");
}

fn read_text(text: Result<String, DeparseError>) -> usize {
    text.unwrap_or_else(|e| e.to_string()).len()
}

/// Read `node` through the view's helpers for each kind of field: a
/// string, a node, a list and the value nodes.
fn read_node(node: NodeRef<'_>) -> usize {
    let mut sum = node.tag() as usize;
    match node {
        NodeRef::ColumnRef(v) => sum += read_list(v.fields()),
        NodeRef::RangeVar(v) => {
            sum += v.relname().map_or(0, str::len);
            sum += v.alias().map_or(0, |a| read_list(a.colnames()));
        }
        NodeRef::ResTarget(v) => {
            sum += v.name().map_or(0, str::len);
            sum += v.val().map_or(0, |n| n.tag() as usize);
        }
        NodeRef::String(v) => sum += v.sval().len(),
        NodeRef::Integer(v) => sum += v.ival().unsigned_abs() as usize,
        NodeRef::Float(v) => sum += v.fval().len(),
        NodeRef::BitString(v) => sum += v.bsval().len(),
        NodeRef::AConst(v) => sum += usize::from(v.val().is_some()),
        NodeRef::List(v) => sum += read_list(v.items()),
        _ => {}
    }
    sum
}

fn read_list(list: ListRef<'_>) -> usize {
    let ends = list.first().is_some() as usize + list.last().is_some() as usize;
    list.iter()
        .flatten()
        .map(|n| n.tag() as usize)
        .sum::<usize>()
        + list.len()
        + ends
}

/// What turso does to a clone of the arena: new nodes, lists and strings
/// around the parse's own.
fn build(ast: &mut Ast, stmts: pg_ast::ListId) -> usize {
    let name = ast.strs_mut().intern("pg_catalog");
    let Ok(computed) = ast.strs_mut().push("a.b") else {
        return 0;
    };
    let a = ast.alloc(pg_ast::PgString { sval: name }).node();
    let b = ast.alloc(pg_ast::PgString { sval: computed }).node();
    let list = ast.lists_mut().list_make(&[Some(a)]);
    let Ok(list) = ast.lists_mut().lappend(list, Some(b)) else {
        return 0;
    };
    let Ok(list) = ast.lists_mut().list_concat(list, stmts) else {
        return 0;
    };
    let col = ast.alloc(pg_ast::ColumnRef {
        fields: list,
        location: Loc(-1),
    });
    ast.view(col.node()).map_or(0, |n| n.descendants().count())
}
