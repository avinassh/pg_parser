//! What the passes of `reduce` cut: a text's tokens, and its derivation by
//! gram.y's tables.
//!
//! The derivation comes from the LR driver on `pg_lexer`'s filtered tokens,
//! with a reducer that runs no action and keeps each reduction: its rule,
//! and the pieces it pops, tokens and the nodes of earlier reductions. So
//! it is the derivation that `Parser::parse` runs its actions on, and it
//! exists for a text that an action rejects. Where the tables reject the
//! text, or the lexer does, the derivation stops: its top is what the stack
//! holds then, followed by the tokens that were not shifted and the text
//! that the lexer could not read.
//!
//! ```text
//!  SELECT a , b FROM FROM t
//!  [parse_toplevel ...]            the tables accept: one node at the top
//!  [SELECT] [target_list] [FROM] FROM t
//!                                  they reject the second FROM: the stack's
//!                                  pieces, then the tokens after them
//! ```
//!
//! [`Live`] keeps the spans true while the passes cut: after each change
//! to the text, a piece after it moves, a piece around it shrinks or
//! grows, and a piece inside it or across its edge is gone.

use pg_grammar_tables::{Active, Grammar, RuleId, SymbolKind, TokenCode};
use pg_lexer::{Filter, LexConfig, Lexer, Notice, PgResult, Sink, Token};
use pg_parser::driver::{self, Reducer, Stacks};
use pg_parser::slot::Slot;

use crate::sentences::Mode;

/// A range of bytes of the text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn len(self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(self) -> bool {
        self.start == self.end
    }
}

/// A token, as the core scanner (`core_yylex`) returns it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lexed {
    pub code: TokenCode,
    pub span: Span,
    /// Whether it is a keyword of kwlist.h.
    pub keyword: bool,
}

/// A text's tokens from the core scanner, to its end or to its first
/// error, and the text after the last token that the scanner could not
/// read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
    pub list: Vec<Lexed>,
    /// From the first byte after the last token that is not white space
    /// to the end of the text, when the scanner raised an error there.
    pub unread: Option<Span>,
}

/// `sql`'s tokens under the scanner settings `config`.
pub fn tokens(sql: &str, config: LexConfig) -> Tokens {
    let mut lexer = Lexer::new(sql, config);
    let (mut buf, mut notices) = (Vec::new(), Vec::new());
    let mut out = Tokens::default();
    loop {
        let mut sink = Sink {
            buf: &mut buf,
            notices: &mut notices,
        };
        match lexer.next_token(&mut sink) {
            Ok(token) if token.code == 0 => return out,
            Ok(token) => out.list.push(Lexed {
                code: token.code,
                span: span_of(&token),
                keyword: token.keyword().is_some(),
            }),
            Err(_) => {
                let end = out.list.last().map_or(0, |t| t.span.end);
                let blank = sql[end..].len() - sql[end..].trim_start().len();
                let start = end + blank;
                out.unread = (start < sql.len()).then_some(Span {
                    start,
                    end: sql.len(),
                });
                return out;
            }
        }
    }
}

/// A reduction of the derivation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// The rule's left-hand side.
    pub symbol: SymbolKind,
    pub rule: RuleId,
    /// Its pieces, as [`Tree::items`] indexes them, left to right.
    pub children: Vec<usize>,
    /// How far below the top it is: 0 for a node at the top.
    pub depth: u32,
}

/// The derivation of a text, as far as the tables get.
///
/// Its items are the nodes, then the tokens and texts that no node holds
/// or that a node holds as a token, each with its span: an item `i <
/// nodes.len()` is node `i`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    pub nodes: Vec<Node>,
    /// Each item's span: a node's runs from its first token's start to its
    /// last token's end; a node without tokens is empty, at the end of
    /// the token before it.
    pub items: Vec<Span>,
    /// The items at the top, left to right.
    pub top: Vec<usize>,
    /// Whether the tables accept the text.
    pub accepted: bool,
}

impl Tree {
    /// How the tables parse `sql` in `mode`, under the scanner settings
    /// `config`.
    pub fn of(sql: &str, config: LexConfig, mode: Mode) -> Tree {
        let lexer = Lexer::new(sql, config);
        let mut filter = match mode.parse_mode().mode_token() {
            Some(code) => Filter::with_mode_token(lexer, code),
            None => Filter::new(lexer),
        };
        let mut recorder = Recorder::default();
        let result =
            driver::parse::<Active, _, _>(&mut Stacks::default(), &mut filter, &mut recorder);
        let Recorder {
            mut nodes,
            spans,
            stack,
            ..
        } = recorder;
        // Nodes and tokens were numbered apart, in the order they came;
        // the items put the nodes first.
        let nnodes = nodes.len();
        let mut items: Vec<Span> = spans.iter().map(|_| Span::default()).collect();
        let mut index = vec![0; spans.len()];
        let (mut node, mut text) = (0, nnodes);
        for (i, kind) in spans.iter().enumerate() {
            match kind {
                Entry::Node(span) => {
                    index[i] = node;
                    items[node] = *span;
                    node += 1;
                }
                Entry::Text(span) => {
                    index[i] = text;
                    items[text] = *span;
                    text += 1;
                }
            }
        }
        for n in &mut nodes {
            for c in &mut n.children {
                *c = index[*c];
            }
        }
        // The end of input, which the driver shifts before it accepts, is
        // no text.
        let mut top: Vec<usize> = stack
            .iter()
            .map(|&i| index[i])
            .filter(|&i| i < nnodes || !items[i].is_empty())
            .collect();
        let accepted = result.is_ok();
        if !accepted {
            // What the stack does not hold: the tokens from the end of its
            // last piece, then the text the scanner could not read.
            let end = top.last().map_or(0, |&i| items[i].end);
            let rest = tokens(sql, config);
            let mut add = |span: Span| {
                top.push(items.len());
                items.push(span);
            };
            for t in rest.list.iter().filter(|t| t.span.start >= end) {
                add(t.span);
            }
            if let Some(unread) = rest.unread {
                let start = unread.start.max(end);
                if start < unread.end {
                    add(Span {
                        start,
                        end: unread.end,
                    });
                }
            }
        }
        // Depths, from the top down, without recursion (AGENT.md rule 5).
        let mut work: Vec<(usize, u32)> = top
            .iter()
            .filter(|&&i| i < nnodes)
            .map(|&i| (i, 0))
            .collect();
        while let Some((n, depth)) = work.pop() {
            nodes[n].depth = depth;
            for &c in &nodes[n].children {
                if c < nnodes {
                    work.push((c, depth + 1));
                }
            }
        }
        Tree {
            nodes,
            items,
            top,
            accepted,
        }
    }

    /// The nodes from the top down, level by level, and left to right in
    /// each: the order in which hierarchical delta debugging visits them.
    pub fn levels(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.nodes.len()).collect();
        order.sort_by_key(|&n| (self.nodes[n].depth, self.items[n].start, n));
        order
    }
}

/// An entry of the recorder's numbering: a node or a token, with its span.
enum Entry {
    Node(Span),
    Text(Span),
}

/// The driver's reducer for [`Tree::of`]: no action runs; each shift and
/// each reduction is numbered, and the stack holds the numbers.
#[derive(Default)]
struct Recorder {
    buf: Vec<u8>,
    notices: Vec<Notice>,
    nodes: Vec<Node>,
    /// By number, in the order shifted or reduced.
    spans: Vec<Entry>,
    stack: Vec<usize>,
}

impl Recorder {
    fn span(&self, i: usize) -> Span {
        match self.spans[i] {
            Entry::Node(span) | Entry::Text(span) => span,
        }
    }
}

impl Reducer for Recorder {
    fn sink(&mut self) -> Sink<'_> {
        Sink {
            buf: &mut self.buf,
            notices: &mut self.notices,
        }
    }

    fn fetched(&mut self, _token: &Token) {}

    fn shift(&mut self, token: &Token) -> Slot {
        self.stack.push(self.spans.len());
        self.spans.push(Entry::Text(span_of(token)));
        Slot::UNSET
    }

    fn reduce(&mut self, rule: u16, values: &[Slot], _locs: &[i32], _loc: i32) -> PgResult<Slot> {
        let below = self.stack.len().saturating_sub(values.len());
        let children = self.stack.split_off(below);
        let mut spans = children
            .iter()
            .map(|&c| self.span(c))
            .filter(|s| !s.is_empty());
        let first = spans.next();
        let last = spans.next_back().or(first);
        let span = match (first, last) {
            (Some(first), Some(last)) => Span {
                start: first.start,
                end: last.end,
            },
            _ => {
                let at = self.stack.last().map_or(0, |&i| self.span(i).end);
                Span { start: at, end: at }
            }
        };
        self.nodes.push(Node {
            symbol: Active::r1(rule),
            rule,
            children,
            depth: 0,
        });
        self.stack.push(self.spans.len());
        self.spans.push(Entry::Node(span));
        Ok(Slot::UNSET)
    }
}

fn span_of(token: &Token) -> Span {
    Span {
        start: token.start as usize,
        end: token.end as usize,
    }
}

/// The spans of a set of items while the text changes under them.
pub struct Live {
    pub spans: Vec<Span>,
    pub alive: Vec<bool>,
}

impl Live {
    pub fn new(spans: Vec<Span>) -> Live {
        let alive = vec![true; spans.len()];
        Live { spans, alive }
    }

    /// The text's bytes `cut` have become `len` bytes: an item after them
    /// moves, an item around them changes its end, and an item inside
    /// them, across one of their edges or equal to them is gone. An empty
    /// item at either edge stays outside them.
    pub fn replaced(&mut self, cut: Span, len: usize) {
        for (span, alive) in self.spans.iter_mut().zip(&mut self.alive) {
            if !*alive {
                continue;
            }
            if span.end <= cut.start {
                continue;
            }
            if span.start >= cut.end {
                span.start = span.start - cut.end + cut.start + len;
                span.end = span.end - cut.end + cut.start + len;
            } else if span.start <= cut.start && span.end >= cut.end && *span != cut {
                span.end = span.end - cut.end + cut.start + len;
            } else {
                *alive = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text<'a>(sql: &'a str, tree: &Tree, item: usize) -> &'a str {
        &sql[tree.items[item].start..tree.items[item].end]
    }

    fn name(symbol: SymbolKind) -> &'static str {
        Active::symbol_name(symbol)
    }

    /// The node of `symbol` with the longest text.
    fn widest(tree: &Tree, symbol: &str) -> usize {
        (0..tree.nodes.len())
            .filter(|&n| name(tree.nodes[n].symbol) == symbol)
            .max_by_key(|&n| tree.items[n].len())
            .unwrap_or_else(|| panic!("no {symbol}"))
    }

    #[test]
    fn an_accepted_text_has_one_node_at_the_top() {
        let sql = "SELECT a, b + 1 FROM t; SELECT 2";
        let tree = Tree::of(sql, LexConfig::default(), Mode::Default);
        assert!(tree.accepted);
        assert_eq!(tree.top.len(), 1);
        let root = tree.top[0];
        assert_eq!(name(tree.nodes[root].symbol), "parse_toplevel");
        assert_eq!(text(sql, &tree, root), sql);
        assert_eq!(tree.nodes[root].depth, 0);
        let list = widest(&tree, "target_list");
        assert_eq!(text(sql, &tree, list), "a, b + 1");
        // `target_list: target_list ',' target_el`: the list before the
        // comma, the comma, then the element.
        let pieces: Vec<&str> = tree.nodes[list]
            .children
            .iter()
            .map(|&c| text(sql, &tree, c))
            .collect();
        assert_eq!(pieces, ["a", ",", "b + 1"]);
        let order = tree.levels();
        assert_eq!(order[0], root);
        assert!(
            order
                .windows(2)
                .all(|w| tree.nodes[w[0]].depth <= tree.nodes[w[1]].depth)
        );
    }

    #[test]
    fn a_rejected_text_ends_with_the_tokens_after_the_stack() {
        let sql = "SELECT a FROM FROM t";
        let tree = Tree::of(sql, LexConfig::default(), Mode::Default);
        assert!(!tree.accepted);
        let top: Vec<&str> = tree.top.iter().map(|&i| text(sql, &tree, i)).collect();
        assert_eq!(top.last(), Some(&"t"));
        assert!(top.contains(&"FROM"));
        assert_eq!(top.concat().replace(' ', ""), sql.replace(' ', ""));
        // Text the scanner cannot read is one piece.
        let sql = "SELECT 1, 'unterminated";
        let tree = Tree::of(sql, LexConfig::default(), Mode::Default);
        let last = *tree.top.last().expect("a piece");
        assert_eq!(text(sql, &tree, last), "'unterminated");
    }

    #[test]
    fn other_modes_start_with_their_token() {
        let sql = "int[3]";
        let tree = Tree::of(sql, LexConfig::default(), Mode::TypeName);
        assert!(tree.accepted);
        assert_eq!(text(sql, &tree, tree.top[0]), sql);
        assert_eq!(text(sql, &tree, widest(&tree, "Typename")), sql);
    }

    #[test]
    fn tokens_stop_at_the_scanners_error() {
        let sql = "SELECT 'a', \"b";
        let t = tokens(sql, LexConfig::default());
        let texts: Vec<&str> = t
            .list
            .iter()
            .map(|l| &sql[l.span.start..l.span.end])
            .collect();
        assert_eq!(texts, ["SELECT", "'a'", ","]);
        assert_eq!(t.unread, Some(Span { start: 12, end: 14 }));
        assert_eq!(tokens("", LexConfig::default()), Tokens::default());
    }

    #[test]
    fn live_spans_follow_the_text() {
        let s = |start, end| Span { start, end };
        // 0123456789
        // ab cd ef g
        let mut live = Live::new(vec![s(0, 10), s(3, 5), s(6, 8), s(3, 4), s(5, 5), s(2, 4)]);
        // "cd" (3..5) becomes "x".
        live.replaced(s(3, 5), 1);
        assert_eq!(live.alive, [true, false, true, false, true, false]);
        assert_eq!(live.spans[0], s(0, 9));
        assert_eq!(live.spans[2], s(5, 7));
        // The empty item at the cut's end moves with what follows it.
        assert_eq!(live.spans[4], s(4, 4));
    }
}
