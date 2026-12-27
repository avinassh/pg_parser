//! Our side of the comparison: `Parser::parse` on one input, in this
//! process, with the input's parse mode and scanner settings.
//!
//! In `check`, a panic is caught ([`catching`]) and becomes the
//! statement's result, so the run goes on. Library code must not panic on
//! any input (AGENT.md rule 6), so every panic is a bug. A fresh
//! [`Parser`] parses each statement, so one that panicked leaves nothing
//! behind. The `diff` fuzz target calls [`render`] instead, so that a
//! panic reaches libFuzzer, which saves the input.
//!
//! `check --reuse` parses with a [`Reused`] parser instead: one `Parser`
//! per thread of the pool, which parses each input after the one before,
//! and gets each output back with [`Parser::recycle`], as a caller that
//! parses many statements does (TODO.md item 7). After a panic a new
//! `Parser` takes its place.
//!
//! With `trees`, an accepted parse's trees also go through our tree code
//! ([`trees`], TODO.md item 27): its problems are part of [`Ours`], and a
//! panic there is one of them, `panic at <file>:<line>:<column>`, not a
//! panic of the parser.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::panic::{self, AssertUnwindSafe};
use std::sync::Once;

use pg_lexer::dump::{write_error, write_notice};
use pg_parser::Parser;

use super::classes;
use super::compare::{OurVerdict, Ours};
use super::inputs::Input;
use super::trees::{self, Problem};

/// Parse `input`; `want_text` says whether L2 needs our tree's text
/// (`compare::wants_text`), and `trees` whether our tree code runs on the
/// trees ([`trees`]). `Err` holds a panic's message and location.
pub fn parse(input: &Input, want_text: bool, trees: bool) -> Result<Ours, String> {
    catching(|| render(input, want_text, trees))
}

/// [`parse`], without catching a panic of the parser.
pub fn render(input: &Input, want_text: bool, trees: bool) -> Ours {
    render_with(&mut Parser::new(), input, want_text, trees)
}

/// [`render`] with `parser`, which gets its output back.
fn render_with(parser: &mut Parser, input: &Input, want_text: bool, trees: bool) -> Ours {
    // Like the oracle, the parser stops at the first NUL (decision D6);
    // cursors count from there.
    let source = input.sql.split('\0').next().unwrap_or("");
    let opts = input.parse_options();
    let lines = |notices: &[pg_lexer::Notice]| {
        notices
            .iter()
            .map(|notice| {
                let mut line = String::new();
                write_notice(&mut line, notice, source);
                line
            })
            .collect()
    };
    match parser.parse(&input.sql, &opts) {
        Ok(mut out) => {
            let text =
                (want_text || trees).then(|| pg_node_text::list_to_string(&out.ast, out.stmts));
            let spans = out.stmt_spans();
            let class = classes::of_tree(&out.ast, out.stmts);
            let notices = lines(&out.notices);
            let problems = match &text {
                Some(text) if trees => {
                    let (ast, stmts) = (&mut out.ast, out.stmts);
                    catching(|| trees::check(ast, stmts, text)).unwrap_or_else(|message| {
                        vec![Problem {
                            what: format!("panic at {}", panic_place(&message)),
                            detail: message,
                        }]
                    })
                }
                _ => Vec::new(),
            };
            parser.recycle(out);
            Ours {
                verdict: OurVerdict::Accept {
                    text: text.filter(|_| want_text),
                    spans,
                    class,
                },
                notices,
                trees: problems,
            }
        }
        Err(failure) => {
            let mut error = String::new();
            write_error(&mut error, &failure.error, source);
            Ours {
                verdict: OurVerdict::Reject { error },
                notices: lines(&failure.notices),
                trees: Vec::new(),
            }
        }
    }
}

/// One `Parser` that parses input after input and gets each output back
/// with [`Parser::recycle`] (`check --reuse`, TODO.md item 7): the
/// stacks, the action context and the arena that the last parse used are
/// the next parse's.
#[derive(Default)]
pub struct Reused<'a> {
    parser: Parser,
    /// What [`Reused::parse`] parsed last since this parser was new.
    last: Option<&'a Input>,
}

impl<'a> Reused<'a> {
    /// [`parse`] `input` with this parser. Also returns the input that it
    /// parsed just before, `None` when it was new. After a panic, a new
    /// `Parser` takes its place.
    pub fn parse(
        &mut self,
        input: &'a Input,
        want_text: bool,
        trees: bool,
    ) -> (Result<Ours, String>, Option<&'a Input>) {
        let before = self.last.replace(input);
        let ours = catching(|| render_with(&mut self.parser, input, want_text, trees));
        if ours.is_err() {
            *self = Reused::default();
        }
        (ours, before)
    }
}

thread_local! {
    /// Whether this thread is inside [`catching`].
    static CATCHING: Cell<bool> = const { Cell::new(false) };
    /// What the panic hook saw of the last panic caught on this thread.
    static CAUGHT: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Run `f`, and turn a panic into `Err` with the panic's message and
/// location. Inside, the panic hook records the panic instead of printing
/// it; elsewhere it does what it did before.
pub fn catching<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if CATCHING.with(Cell::get) {
                let mut caught = payload_text(info.payload());
                if let Some(at) = info.location() {
                    caught = format!("{caught} at {}:{}:{}", at.file(), at.line(), at.column());
                }
                CAUGHT.with(|c| *c.borrow_mut() = Some(caught));
            } else {
                previous(info);
            }
        }));
    });
    let outer = CATCHING.with(|c| c.replace(true));
    let result = panic::catch_unwind(AssertUnwindSafe(f));
    CATCHING.with(|c| c.set(outer));
    result.map_err(|payload| {
        CAUGHT
            .with(|c| c.borrow_mut().take())
            .unwrap_or_else(|| payload_text(&*payload))
    })
}

/// Where a panic was raised: what follows the last ` at ` of the message
/// that [`catching`] builds, `<message> at <file>:<line>:<column>`.
pub fn panic_place(message: &str) -> &str {
    message.rsplit_once(" at ").map_or(message, |(_, at)| at)
}

fn payload_text(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "a panic without a message".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sentences::Mode;
    use pg_oracle::Gucs;

    fn input(sql: &str, mode: Mode) -> Input {
        Input {
            set: "inputs",
            label: sql.into(),
            sql: sql.into(),
            gucs: Gucs::default(),
            mode,
        }
    }

    /// A reused parser gives what a new one gives, after an accepted
    /// parse, a rejected one, another parse mode and a NOTICE, and says
    /// what it parsed before.
    #[test]
    fn a_reused_parser_parses_as_a_new_one() {
        let inputs = [
            input(
                "SELECT 1 + 2, 'x' AS y FROM t WHERE a IN (1, 2)",
                Mode::Default,
            ),
            input("SELECT 1 +", Mode::Default),
            input("int[3]", Mode::TypeName),
            input("CREATE TABLE t (a int, b text); SELECT 1", Mode::Default),
            // scansup.c's NOTICE: an identifier longer than NAMEDATALEN - 1.
            input(&format!("SELECT {}", "a".repeat(70)), Mode::Default),
            input("x := y + 1", Mode::PlpgsqlAssign1),
            input("SELECT 1", Mode::Default),
        ];
        let mut reused = Reused::default();
        let mut before = None;
        for input in &inputs {
            let (ours, last) = reused.parse(input, true, true);
            assert_eq!(ours, Ok(render(input, true, true)), "{:?}", input.sql);
            assert_eq!(ours.map(|o| o.trees), Ok(Vec::new()), "{:?}", input.sql);
            assert_eq!(last.map(|i| &i.sql), before.map(|i: &Input| &i.sql));
            before = Some(input);
        }
        assert!(matches!(
            render(&inputs[1], true, true).verdict,
            OurVerdict::Reject { .. }
        ));
        assert_eq!(render(&inputs[4], true, true).notices.len(), 1);
    }

    #[test]
    fn a_panic_becomes_its_message_and_location() {
        let caught = catching(|| -> u8 { panic!("boom {}", 7) }).expect_err("a panic");
        assert!(caught.starts_with("boom 7 at "), "{caught}");
        assert!(caught.contains("ours.rs:"), "{caught}");
        assert_eq!(catching(|| 7), Ok(7));
        // Nested: the inner call leaves the outer one catching.
        let outer = catching::<u8>(|| {
            assert_eq!(catching(|| 1), Ok(1));
            panic!("outer")
        });
        assert!(outer.expect_err("a panic").starts_with("outer at "));
    }
}
