//! `Cx`: everything an action can touch.
//!
//! In C, actions reach their state through `yyscanner` (`pg_yyget_extra`):
//! the scanner, the `parsetree` result slot, and the error-position helpers.
//! Here it is one struct passed by `&mut`, because actions run strictly in
//! sequence; no `RefCell`, no globals.

use pg_ast::{Ast, ListId};
use pg_lexer::{Notice, Sink, Token};

use crate::runtime::gram_private::{KeyAction, SelectLimit};

/// Action context for one parse.
pub struct Cx {
    /// The tree being built. It holds its own copy of the source
    /// (`ast.source()`), which error text and `stmt_len` use.
    pub ast: Ast,
    /// `pg_yyget_extra(yyscanner)->parsetree`: six `parse_toplevel`
    /// alternatives stash their result here instead of in `$$`.
    pub parsetree: ListId,
    /// NOTICEs and WARNINGs, in emission order. The lexer writes here too,
    /// through the `Sink` that [`Cx::sink`] builds for each token (decision
    /// D18), so lexer and action notices interleave correctly.
    pub notices: Vec<Notice>,
    /// The last token the driver fetched, whether or not it has been
    /// shifted yet: C's `*yylloc` and the end of flex's current match, which
    /// `parser_yyerror` reports ("at or near", gram.y L150, scan.l
    /// L1222-L1241). Set by `Reducer::fetched` (decision D18).
    pub last_token: Option<Token>,
    /// Side vector for gram.y's `SelectLimit`, which does not fit in an
    /// 8-byte slot; a slot holds its index
    /// ([`crate::runtime::gram_private`]).
    pub select_limits: Vec<SelectLimit>,
    /// Side vector for the two `KeyAction`s of a `KeyActions`, whose slot
    /// holds their indices.
    pub key_actions: Vec<KeyAction>,
}

impl Cx {
    /// A context around an arena (fresh, or with recycled buffers).
    pub fn new(ast: Ast) -> Self {
        Cx {
            ast,
            parsetree: ListId::NIL,
            notices: Vec::new(),
            last_token: None,
            select_limits: Vec::new(),
            key_actions: Vec::new(),
        }
    }

    /// The lexer's output channels for one `next_token` call: the arena's
    /// string buffer and the notice list (decision D18).
    pub fn sink(&mut self) -> Sink<'_> {
        Sink {
            buf: self.ast.strs_mut().buf_mut(),
            notices: &mut self.notices,
        }
    }
}
