//! The statements that run code: CALL, a procedure's call, and DO, a
//! block of code in a procedural language.

use pg_ast::view::{NodeRef, View};
use pg_ast::{CallStmt, DoStmt, NodeTag};

use crate::expr;
use crate::machine::{Printer, R, invalid};
use crate::parts::plain_def_elem;

/// `CALL func_application` (`CallStmt`, gram.y L1150-L1157). The parser
/// sets the call alone; parse analysis fills `funcexpr` and `outargs`.
pub(crate) fn call_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CallStmt>) -> R {
    let tag = NodeTag::CallStmt;
    if s.funcexpr().is_some() || !s.outargs().is_empty() {
        return Err(invalid(Some(tag), "a call that parse analysis transformed"));
    }
    let f = s
        .funccall()
        .ok_or_else(|| invalid(Some(tag), "CALL without a call"))?;
    p.kw("CALL");
    expr::func_application(p, f)
}

/// `DO` and its items (`DoStmt`, gram.y L9145-L9168): one at least, each
/// the code, a string, or `LANGUAGE` and the language's name. The
/// grammar takes any number of each, in any order. `ExecuteDoStmt`
/// checks, when the statement runs, that there is one code and at most
/// one language (functioncmds.c L2089-L2134 at the pin, not vendored).
/// The name is a
/// `NonReservedWord_or_Sconst`, which gives the same String for a word
/// as for a string, so it prints as a string.
pub(crate) fn do_stmt<'a>(p: &mut Printer<'a>, s: View<'a, DoStmt>) -> R {
    let tag = NodeTag::DoStmt;
    if s.args().is_empty() {
        return Err(invalid(Some(tag), "DO without its code or a language"));
    }
    p.kw("DO");
    for node in s.args().iter() {
        let node = node.ok_or_else(|| invalid(Some(tag), "an item of DO that is NULL"))?;
        let d = plain_def_elem(node, "an item of DO that is not a DefElem")?;
        match (d.defname(), d.arg()) {
            (Some("as"), Some(NodeRef::String(code))) => p.string(code.sval()),
            (Some("language"), Some(NodeRef::String(language))) => {
                p.kw("LANGUAGE");
                p.string(language.sval());
            }
            _ => {
                return Err(invalid(
                    Some(NodeTag::DefElem),
                    "an item of DO that dostmt_opt_item does not give",
                ));
            }
        }
    }
    Ok(())
}
