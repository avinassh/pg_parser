//! COPY: a table's rows, or a query's, to or from a file, a program or
//! the client.

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{CopyStmt, NodeTag};

use crate::dml::where_clause;
use crate::machine::{Printer, R, Role, Sep, invalid};
use crate::out::{Class, Punct};
use crate::parts::{numeric_only, plain_def_elem};
use crate::select;

/// `COPY` (`CopyStmt`, gram.y L3385-L3441):
///
/// ```text
/// COPY table [(column, ...)] FROM|TO [PROGRAM] 'file'|STDIN|STDOUT [options] [WHERE condition]
/// COPY (query) TO [PROGRAM] 'file'|STDOUT [options]
/// ```
///
/// `STDIN` and `STDOUT` both leave the file NULL (`copy_file_name`,
/// L3458-L3462), so the one that fits the direction prints. The action
/// refuses `PROGRAM` without a file, and `WHERE` with `TO`.
pub(crate) fn copy_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CopyStmt>) -> R {
    let tag = NodeTag::CopyStmt;
    if s.is_program() && s.filename().is_none() {
        return Err(invalid(Some(tag), "PROGRAM without a file"));
    }
    if !s.is_from() && s.where_clause().is_some() {
        return Err(invalid(Some(tag), "COPY TO with WHERE"));
    }
    p.kw("COPY");
    match (s.relation(), s.query()) {
        (Some(rel), None) => {
            select::plain_rel(p, NodeRef::RangeVar(rel))?;
            // `opt_column_list` (L4416-L4419).
            if !s.attlist().is_empty() {
                p.name_list(s.attlist(), Class::ColId);
            }
        }
        (
            None,
            Some(
                query @ (NodeRef::SelectStmt(_)
                | NodeRef::InsertStmt(_)
                | NodeRef::UpdateStmt(_)
                | NodeRef::DeleteStmt(_)
                | NodeRef::MergeStmt(_)),
            ),
        ) => {
            // `PreparableStmt` (L12122-L12128), in parentheses, and only
            // TO, with no columns.
            if s.is_from() || !s.attlist().is_empty() {
                return Err(invalid(Some(tag), "COPY of a query FROM, or with columns"));
            }
            p.p(Punct::Open);
            p.node(query, Role::Stmt);
            p.p(Punct::Close);
        }
        _ => {
            return Err(invalid(
                Some(tag),
                "COPY of no table and no query, of both, or of a statement that PreparableStmt does not take",
            ));
        }
    }
    p.kw(if s.is_from() { "FROM" } else { "TO" });
    if s.is_program() {
        p.kw("PROGRAM");
    }
    match s.filename() {
        Some(file) => p.string(file),
        None => p.kw(if s.is_from() { "STDIN" } else { "STDOUT" }),
    }
    copy_options(p, s.options())?;
    where_clause(p, s.where_clause());
    Ok(())
}

/// COPY's options. In parentheses (`copy_generic_opt_list`,
/// L3561-L3602), `name [value]` gives each option that the words
/// (`copy_opt_list`, L3469-L3535) give, `BINARY` before the table
/// (`opt_binary`, L3539-L3545) and `[USING] DELIMITERS` after the file
/// (`copy_delimiter`, L3547-L3553) among them, but for `FREEZE`'s and
/// `HEADER`'s: those words give the Boolean true, where `freeze true`
/// gives the String `true`. So the options print in parentheses unless
/// one is a Boolean, and as words then.
fn copy_options<'a>(p: &mut Printer<'a>, options: ListRef<'a>) -> R {
    let words = options.iter().any(
        |o| matches!(o, Some(NodeRef::DefElem(d)) if matches!(d.arg(), Some(NodeRef::Boolean(_)))),
    );
    if !words {
        if !options.is_empty() {
            p.paren_list(options, Role::CopyOption);
        }
        return Ok(());
    }
    for node in options.iter() {
        let node =
            node.ok_or_else(|| invalid(Some(NodeTag::CopyStmt), "a COPY option that is NULL"))?;
        copy_opt_item(p, node)?;
    }
    Ok(())
}

/// The words that give a format (`copy_opt_item`'s `BINARY` and `CSV`,
/// and PostgreSQL 19's `JSON`, L3567-L3570 at REL_19_0), by the format.
#[cfg(feature = "pg18")]
const FORMAT_WORDS: [(&str, &str); 2] = [("binary", "BINARY"), ("csv", "CSV")];
#[cfg(not(feature = "pg18"))]
const FORMAT_WORDS: [(&str, &str); 3] = [("binary", "BINARY"), ("csv", "CSV"), ("json", "JSON")];

/// The words that take a string, by the option each gives: `opt_as
/// Sconst`, whose `AS` (L11705-L11707) prints as nothing, or `Sconst`
/// alone after `ENCODING`.
const STRING_WORDS: [(&str, &str); 5] = [
    ("delimiter", "DELIMITER"),
    ("null", "NULL"),
    ("quote", "QUOTE"),
    ("escape", "ESCAPE"),
    ("encoding", "ENCODING"),
];

/// The words that take columns (`columnList`, L4421-L4440) or `*`, by
/// the option each gives.
const COLUMN_WORDS: [(&str, &str); 3] = [
    ("force_quote", "FORCE QUOTE"),
    ("force_not_null", "FORCE NOT NULL"),
    ("force_null", "FORCE NULL"),
];

fn word(words: &[(&str, &'static str)], key: &str) -> Option<&'static str> {
    words.iter().find(|(k, _)| *k == key).map(|(_, w)| *w)
}

/// An option as words (`copy_opt_item`, L3474-L3535).
fn copy_opt_item<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let d = plain_def_elem(node, "a COPY option that is not a DefElem")?;
    let bad = || {
        invalid(
            Some(NodeTag::DefElem),
            "beside FREEZE or HEADER, an option that copy_opt_item does not give",
        )
    };
    let name = d.defname().ok_or_else(bad)?;
    match d.arg() {
        Some(NodeRef::Boolean(b)) if b.boolval() && name == "freeze" => p.kw("FREEZE"),
        Some(NodeRef::Boolean(b)) if b.boolval() && name == "header" => p.kw("HEADER"),
        Some(NodeRef::String(format)) if name == "format" => {
            p.kw(word(&FORMAT_WORDS, format.sval()).ok_or_else(bad)?);
        }
        Some(NodeRef::String(value)) => {
            p.kw(word(&STRING_WORDS, name).ok_or_else(bad)?);
            p.string(value.sval());
        }
        Some(NodeRef::AStar(_)) => {
            p.kw(word(&COLUMN_WORDS, name).ok_or_else(bad)?);
            p.p(Punct::Star);
        }
        Some(NodeRef::List(columns)) if !columns.items().is_empty() => {
            p.kw(word(&COLUMN_WORDS, name).ok_or_else(bad)?);
            p.list(columns.items(), Sep::Comma, Role::Name(Class::ColId));
        }
        _ => return Err(bad()),
    }
    Ok(())
}

/// An option in parentheses (`copy_generic_opt_elem`, L3572-L3577):
/// `name [value]`. PostgreSQL 19's `FORMAT_LA` gives the option that a
/// `ColLabel` named `format` gives (L3648-L3657 at REL_19_0). The value
/// (`copy_generic_opt_arg`, L3579-L3602) is nothing, a number, `*`, a
/// String, which `TRUE`, `FALSE`, `ON`, `DEFAULT`, a word and a string
/// all give, so that it prints as a string, or Strings in parentheses,
/// which print as strings too.
pub(crate) fn copy_generic_opt_elem<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    let tag = NodeTag::DefElem;
    let d = plain_def_elem(node, "a COPY option that is not a DefElem")?;
    p.req_name(d.defname(), tag, Class::ColLabel)?;
    match d.arg() {
        None => {}
        Some(NodeRef::String(value)) => p.string(value.sval()),
        Some(number @ (NodeRef::Integer(_) | NodeRef::Float(_))) => numeric_only(p, number)?,
        Some(NodeRef::AStar(_)) => p.p(Punct::Star),
        Some(NodeRef::List(values)) if !values.items().is_empty() => {
            p.p(Punct::Open);
            for (i, value) in values.items().iter().enumerate() {
                if i > 0 {
                    p.p(Punct::Comma);
                }
                let Some(NodeRef::String(value)) = value else {
                    return Err(invalid(
                        Some(tag),
                        "an element of a COPY option's list that is not a String",
                    ));
                };
                p.string(value.sval());
            }
            p.p(Punct::Close);
        }
        Some(other) => {
            return Err(invalid(
                Some(other.tag()),
                "a COPY option's value that copy_generic_opt_arg does not give",
            ));
        }
    }
    Ok(())
}
