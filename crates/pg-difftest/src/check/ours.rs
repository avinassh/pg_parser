//! Our side of the comparison: `Parser::parse` on one input, in this
//! process, with the input's parse mode and scanner settings.
//!
//! In `check`, a panic is caught ([`catching`]) and becomes the
//! statement's result, so the run goes on. Library code must not panic on
//! any input (AGENT.md rule 6), so every panic is a bug. A fresh
//! [`Parser`] parses each statement, so one that panicked leaves nothing
//! behind. The `diff` fuzz target calls [`render`] instead, so that a
//! panic reaches libFuzzer, which saves the input.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::panic::{self, AssertUnwindSafe};
use std::sync::Once;

use pg_lexer::dump::{write_error, write_notice};
use pg_parser::Parser;

use super::classes;
use super::compare::{OurVerdict, Ours};
use super::inputs::Input;

/// Parse `input`; `want_text` says whether L2 needs our tree's text
/// (`compare::wants_text`). `Err` holds a panic's message and location.
pub fn parse(input: &Input, want_text: bool) -> Result<Ours, String> {
    catching(|| render(input, want_text))
}

/// [`parse`], without catching a panic.
pub fn render(input: &Input, want_text: bool) -> Ours {
    // Like the oracle, the parser stops at the first NUL (decision D6);
    // cursors count from there.
    let source = input.sql.split('\0').next().unwrap_or("");
    let opts = input.parse_options();
    let (verdict, notices) = match Parser::new().parse(&input.sql, &opts) {
        Ok(out) => {
            let verdict = OurVerdict::Accept {
                text: want_text.then(|| pg_node_text::list_to_string(&out.ast, out.stmts)),
                spans: out.stmt_spans(),
                class: classes::of_tree(&out.ast, out.stmts),
            };
            (verdict, out.notices)
        }
        Err(failure) => {
            let mut error = String::new();
            write_error(&mut error, &failure.error, source);
            (OurVerdict::Reject { error }, failure.notices)
        }
    };
    let notices = notices
        .iter()
        .map(|notice| {
            let mut line = String::new();
            write_notice(&mut line, notice, source);
            line
        })
        .collect();
    Ours { verdict, notices }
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
