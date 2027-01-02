//! `check-cites` (TODO.md item 11): each citation of PostgreSQL's source in
//! the hand-written code and docs names a vendored file and lines that exist
//! in it (AGENT.md rule 9). A pin bump moves lines, so this finds the
//! citations that it moved.
//!
//! A citation is a file's name and a line or a range of lines, as in
//! `scan.l L1140-L1152`. It may list more lines of the same file
//! (`copy.c L112-L123, L163`) and may end with a tag: `at REL_19_0` names
//! PostgreSQL 19's copy of the file, and a citation with no tag names
//! PostgreSQL 18's (decision D68). Another tag is counted and not checked.
//! A C function named beside a citation, before it (`check_uescapechar
//! (parser.c L351-L362)`) or after it (`scansup.c L92-L105 (`truncate_identifier`)`),
//! must appear in the cited lines when the cited file defines or calls it.
//! Names of variables and fields are not checked.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::pin;
use crate::vendored;

/// The major of a citation with no tag: the oldest, which the crates'
/// default feature builds (`DEFAULT_MAJOR` in `main.rs`).
const DEFAULT_FEATURE: &str = "pg18";

/// Cited files that `vendor/postgres/FILES` does not vendor, each with the
/// reason. Their citations are counted and skipped. Any other cited file
/// that is not vendored fails the check.
const NOT_VENDORED: &[(&str, &str)] = &[
    // PostgreSQL headers that the port's own code cites (the actions' C
    // types and node fields, gen_actions/env.rs and actions/support.rs).
    (
        "lockdefs.h",
        "PostgreSQL's src/include/storage/lockdefs.h, which FILES does not list",
    ),
    (
        "pg_trigger.h",
        "PostgreSQL's src/include/catalog/pg_trigger.h, which FILES does not list",
    ),
    (
        "pg_attribute.h",
        "PostgreSQL's src/include/catalog/pg_attribute.h, which FILES does not list",
    ),
    (
        "pg_am.h",
        "PostgreSQL's src/include/catalog/pg_am.h, which FILES does not list",
    ),
    (
        "pg_type_d.h",
        "PostgreSQL's src/include/catalog/pg_type_d.h, which FILES does not list",
    ),
    (
        "index.h",
        "PostgreSQL's src/include/catalog/index.h, which FILES does not list",
    ),
    (
        "trigger.h",
        "PostgreSQL's src/include/commands/trigger.h, which FILES does not list",
    ),
    (
        "xml.h",
        "PostgreSQL's src/include/utils/xml.h, which FILES does not list",
    ),
    (
        "c.h",
        "PostgreSQL's src/include/c.h, which FILES does not list",
    ),
    (
        "postgres_ext.h",
        "PostgreSQL's src/include/postgres_ext.h, which FILES does not list",
    ),
    (
        "relpath.h",
        "PostgreSQL's src/include/common/relpath.h, which FILES does not list",
    ),
    (
        "pg_wchar.h",
        "PostgreSQL's src/include/mb/pg_wchar.h, which FILES does not list",
    ),
    (
        "pgstrcasecmp.c",
        "PostgreSQL's src/port/pgstrcasecmp.c, which FILES does not list",
    ),
    // Files that a build makes, which are not in PostgreSQL's tree: the C
    // records of `cargo xtask c-coverage` and inputs/recognizer.txt cite
    // their lines, as gcov counts them.
    (
        "gram.c",
        "the parser that Bison generates from gram.y when PostgreSQL builds; not in the tree at the pin",
    ),
    (
        "scan.c",
        "the scanner that flex generates from scan.l when PostgreSQL builds; not in the tree at the pin",
    ),
    // This repository's own C, which the C records cite as `csrc/`.
    (
        "oracle.c",
        "this repository's crates/pg-oracle/csrc/oracle.c, not PostgreSQL's",
    ),
    // Other PostgreSQL sources, cited by the notes on the server and the oracle
    // (crates/pg-difftest, crates/pg-oracle, pg-parser's tests).
    (
        "postgres.c",
        "PostgreSQL's src/backend/tcop/postgres.c, which FILES does not list",
    ),
    (
        "postmaster.c",
        "PostgreSQL's src/backend/postmaster/postmaster.c, which FILES does not list",
    ),
    (
        "guc.c",
        "PostgreSQL's src/backend/utils/misc/guc.c, which FILES does not list",
    ),
    (
        "guc_tables.c",
        "PostgreSQL's src/backend/utils/misc/guc_tables.c, which FILES does not list",
    ),
    (
        "ruleutils.c",
        "PostgreSQL's src/backend/utils/adt/ruleutils.c, which FILES does not list",
    ),
    // Other grammars of PostgreSQL, cited by TODO-TASKS.md (the PL/pgSQL and
    // JSON path grammars, which the port does not reproduce).
    (
        "pl_gram.y",
        "PostgreSQL's src/pl/plpgsql/src/pl_gram.y, which FILES does not list",
    ),
    (
        "pl_scanner.c",
        "PostgreSQL's src/pl/plpgsql/src/pl_scanner.c, which FILES does not list",
    ),
    (
        "pl_funcs.c",
        "PostgreSQL's src/pl/plpgsql/src/pl_funcs.c, which FILES does not list",
    ),
    (
        "pl_comp.c",
        "PostgreSQL's src/pl/plpgsql/src/pl_comp.c, which FILES does not list",
    ),
    (
        "jsonpath_gram.y",
        "PostgreSQL's src/backend/utils/adt/jsonpath_gram.y, which FILES does not list",
    ),
    (
        "stack_depth.c",
        "PostgreSQL's src/backend/utils/misc/stack_depth.c, which FILES does not list",
    ),
    // The isolation tester, whose scanner pg-difftest's isolation corpus
    // follows; the corpus reads the specs and these files from the oracle's
    // tree in the cache (decision D115).
    (
        "specscanner.l",
        "PostgreSQL's src/test/isolation/specscanner.l, which FILES does not list",
    ),
    (
        "specparse.y",
        "PostgreSQL's src/test/isolation/specparse.y, which FILES does not list",
    ),
    (
        "isolationtester.c",
        "PostgreSQL's src/test/isolation/isolationtester.c, which FILES does not list",
    ),
    // Code that runs a statement, which pg-deparse cites for checks that
    // come after the raw parse (crates/pg-deparse).
    (
        "functioncmds.c",
        "PostgreSQL's src/backend/commands/functioncmds.c, which FILES does not list",
    ),
    (
        "aclchk.c",
        "PostgreSQL's src/backend/catalog/aclchk.c, which FILES does not list",
    ),
    (
        "user.c",
        "PostgreSQL's src/backend/commands/user.c, which FILES does not list",
    ),
    (
        "quote.c",
        "PostgreSQL's src/backend/utils/adt/quote.c, which FILES does not list",
    ),
    // Files of other projects, cited where this repository compares with them.
    (
        "pg_query_scan.c",
        "libpg_query's src/pg_query_scan.c, cited at libpg_query 18.1.0 (decision D61)",
    ),
    (
        "allocatestack.c",
        "glibc's nptl/allocatestack.c, cited at glibc 2.39 (pg-difftest stack)",
    ),
    (
        "pthreaddef.h",
        "glibc's sysdeps/x86/nptl/pthreaddef.h, cited at glibc 2.39 (pg-difftest stack)",
    ),
];

/// The directories whose files are checked (`generated/` folders aside).
const CHECKED_DIRS: &[&str] = &["crates", "xtask", "fuzz/fuzz_targets"];

/// The files at the root, and under `docs/`, that are checked.
const CHECKED_FILES: &[&str] = &[
    "README.md",
    "AGENT.md",
    "TODO.md",
    "TODO-TASKS.md",
    "docs/design.md",
    "docs/decisions.md",
];

/// One citation: a file name, the lines it cites and what follows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cite {
    /// The name as written, such as `scan.l` or `utils/timestamp.h`.
    pub name: String,
    /// The first and last line cited, 1-based; equal for one line.
    pub start: usize,
    pub end: usize,
    /// The tag after `at`, such as `REL_19_0`, if there is one.
    pub tag: Option<String>,
    /// C function names beside the citation.
    pub funcs: Vec<String>,
}

fn is_name_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'/' | b'-')
}

fn is_ident_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The extension of a file name (`l` for `scan.l`), if it has one.
fn extension(name: &str) -> Option<&str> {
    let (stem, ext) = name.rsplit_once('.')?;
    let well_formed =
        !stem.is_empty() && !ext.is_empty() && ext.bytes().all(|c| c.is_ascii_alphabetic());
    well_formed.then_some(ext)
}

/// Every citation on one line, in order. A citation's `L` follows a space,
/// which follows the name.
#[cfg(test)]
pub fn scan_line(line: &str) -> Vec<Cite> {
    scan_line_ends(line)
        .into_iter()
        .map(|(cite, _)| cite)
        .collect()
}

/// Every citation on one line, with the byte index where its text ends.
fn scan_line_ends(line: &str) -> Vec<(Cite, usize)> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    for j in 1..b.len().saturating_sub(1) {
        if b[j] != b'L' || b[j - 1] != b' ' || !b[j + 1].is_ascii_digit() {
            continue;
        }
        // The name ends at the space, or at a backtick before it, when the
        // name is in backticks (`` `utils/memutils.h` L40 ``).
        let backticked = j >= 2 && b[j - 2] == b'`';
        let name_end = if backticked { j - 2 } else { j - 1 };
        let mut name_start = name_end;
        while name_start > 0 && is_name_byte(b[name_start - 1]) {
            name_start -= 1;
        }
        if backticked && (name_start == 0 || b[name_start - 1] != b'`') {
            continue;
        }
        let name = &line[name_start..name_end];
        if extension(name).is_none() {
            continue;
        }
        // Where the name's text starts, its opening backtick included.
        let outer_start = if backticked {
            name_start - 1
        } else {
            name_start
        };
        let Some((start, end, mut next)) = parse_range(b, j) else {
            continue;
        };
        let mut ranges = vec![(start, end)];
        while let Some((s, e, after)) = continuation(b, next).or_else(|| {
            // A note between two ranges of a list, which is not a function:
            // `L328-L330 (definitions), L443-L485`.
            paren_ident(b, next)
                .is_none()
                .then(|| note_end(b, next))
                .flatten()
                .and_then(|after_note| continuation(b, after_note))
        }) {
            ranges.push((s, e));
            next = after;
        }
        // A function after the citation comes before its tag, if both are there.
        let (right_func, after_func) = match paren_ident(b, next) {
            Some((f, after)) => (Some(f), after),
            None => (None, next),
        };
        let tag = at_tag(b, after_func);
        let right_funcs: Vec<String> = right_func.into_iter().collect();
        // A function before the citation names only its first line range.
        let left_func =
            (outer_start >= 2 && b[outer_start - 1] == b'(' && b[outer_start - 2] == b' ')
                .then(|| ident_before(b, outer_start - 2))
                .flatten();
        let cite_end = tag.as_ref().map_or(after_func, |(_, after)| *after);
        for (i, (start, end)) in ranges.into_iter().enumerate() {
            let mut funcs = Vec::new();
            if i == 0 {
                funcs.extend(left_func.clone());
            }
            funcs.extend(right_funcs.iter().cloned());
            out.push((
                Cite {
                    name: name.to_owned(),
                    start,
                    end,
                    tag: tag.as_ref().map(|(t, _)| t.clone()),
                    funcs,
                },
                cite_end,
            ));
        }
    }
    out
}

/// Every citation of `text`, with its 1-based line number. A citation
/// that a comment wraps is read whole: when a name, or a list's comma or
/// `and`, ends a line and the next line starts with its `L` (`(list.c`
/// then `//! L339-L351)`), the lines are read as one, numbered as the
/// first. A tag that a comment wraps onto the next line belongs to the
/// citation before it: `(nodeFuncs.c L1740-L1742` then `// at REL_19_0)`,
/// or `(makefuncs.c L986-L1001 at` then `/// REL_19_0)`.
pub fn scan_text(text: &str) -> Vec<(usize, Cite)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut n = 0;
    while let Some(first) = lines.get(n) {
        let mut joined = (*first).to_owned();
        let mut last = n;
        while let Some(next) = lines.get(last + 1) {
            let rest = strip_comment_marker(next);
            let starts_with_range =
                rest.len() >= 2 && rest.starts_with('L') && rest.as_bytes()[1].is_ascii_digit();
            if !starts_with_range || !dangles(&joined) {
                break;
            }
            joined.truncate(joined.trim_end().len());
            joined.push(' ');
            joined.push_str(rest);
            last += 1;
        }
        let next = lines.get(last + 1).copied();
        for (mut cite, end) in scan_line_ends(&joined) {
            if cite.tag.is_none() {
                cite.tag = next.and_then(|next| wrapped_tag(joined.get(end..)?, next));
            }
            out.push((n + 1, cite));
        }
        n = last + 1;
    }
    out
}

/// Whether `text` ends where a citation goes on, on the next line with its
/// `L`: after a name with an extension (`(list.c`, `` `gram.y` ``), or
/// after a line range and a list's `,`, `and` or `or` (`scan.l L764,`),
/// with a note between them or not (`L328-L330 (definitions),`).
fn dangles(text: &str) -> bool {
    let t = text.trim_end();
    for sep in [",", " and", " or"] {
        if let Some(before) = t.strip_suffix(sep) {
            return ends_with_range(without_note(before));
        }
    }
    let (t, backticked) = match t.strip_suffix('`') {
        Some(inner) => (inner, true),
        None => (t, false),
    };
    let b = t.as_bytes();
    let mut s = b.len();
    while s > 0 && is_name_byte(b[s - 1]) {
        s -= 1;
    }
    if backticked && (s == 0 || b[s - 1] != b'`') {
        return false;
    }
    t.get(s..).and_then(extension).is_some()
}

/// Whether `text` ends with a line range: `L12`, `L12-L15` or `L12-15`.
fn ends_with_range(text: &str) -> bool {
    let is_digit = |c: char| c.is_ascii_digit();
    let rest = text.trim_end_matches(is_digit);
    if rest.len() == text.len() {
        return false;
    }
    match rest.strip_suffix('-') {
        // `L12-15`: the first line's `L` is before its digits.
        Some(first) => {
            let before = first.trim_end_matches(is_digit);
            before.len() < first.len() && before.ends_with('L')
        }
        None => rest.ends_with('L'),
    }
}

/// `text` without the note in parentheses that ends it, if one does.
fn without_note(text: &str) -> &str {
    if !text.ends_with(')') {
        return text;
    }
    let mut depth = 0usize;
    for (i, c) in text.bytes().enumerate().rev() {
        match c {
            b')' => depth += 1,
            b'(' => {
                depth -= 1;
                if depth == 0 {
                    return text[..i].trim_end();
                }
            }
            _ => {}
        }
    }
    text
}

/// The tag on the next line of a citation that ends its line: either the
/// citation ends the line and the next starts with `at REL_…`, or the line
/// ends with ` at` and the next starts with `REL_…`. The next line's
/// comment marker (`//`, `///`, `//!`, `*`, `--` or `#`) is skipped.
fn wrapped_tag(rest: &str, next: &str) -> Option<String> {
    let next = strip_comment_marker(next);
    let token = match rest.trim() {
        "" => next.strip_prefix("at ")?,
        "at" => next,
        _ => return None,
    };
    let n = token
        .bytes()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'.')
        .count();
    let tag = token.get(..n)?.trim_end_matches('.');
    tag.starts_with("REL_").then(|| tag.to_owned())
}

fn strip_comment_marker(line: &str) -> &str {
    let line = line.trim_start();
    ["//!", "///", "//", "--", "*", "#"]
        .iter()
        .find_map(|marker| line.strip_prefix(marker))
        .unwrap_or(line)
        .trim_start()
}

/// The line range that starts at `b[j]`, an `L`: `L12`, or `L12-L15` (or
/// `L12-15`). Returns the range and the index after it.
fn parse_range(b: &[u8], j: usize) -> Option<(usize, usize, usize)> {
    let (start, mut k) = digits(b, j + 1)?;
    let mut end = start;
    if b.get(k) == Some(&b'-') {
        let p = if b.get(k + 1) == Some(&b'L') {
            k + 2
        } else {
            k + 1
        };
        if let Some((e, after)) = digits(b, p) {
            end = e;
            k = after;
        }
    }
    if b.get(k).is_some_and(|c| is_ident_byte(*c)) {
        return None;
    }
    Some((start, end, k))
}

/// The number at `b[p..]`, and the index after it.
fn digits(b: &[u8], p: usize) -> Option<(usize, usize)> {
    let n = b
        .get(p..)?
        .iter()
        .take_while(|c| c.is_ascii_digit())
        .count();
    if n == 0 {
        return None;
    }
    let value = std::str::from_utf8(&b[p..p + n]).ok()?.parse().ok()?;
    Some((value, p + n))
}

/// Another line range of the same file after a comma, `and` or `or`.
fn continuation(b: &[u8], k: usize) -> Option<(usize, usize, usize)> {
    [", L", " and L", " or L"].into_iter().find_map(|prefix| {
        b.get(k..)?
            .starts_with(prefix.as_bytes())
            .then(|| parse_range(b, k + prefix.len() - 1))
            .flatten()
    })
}

/// ` at REL_…` at `b[k..]`: the tag, and the index after it.
fn at_tag(b: &[u8], k: usize) -> Option<(String, usize)> {
    let rest = b.get(k..)?.strip_prefix(b" at ")?;
    let n = rest
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric() || **c == b'_' || **c == b'.')
        .count();
    let token = std::str::from_utf8(&rest[..n]).ok()?.trim_end_matches('.');
    token
        .starts_with("REL_")
        .then(|| (token.to_owned(), k + 4 + token.len()))
}

/// ` (`name`)` at `b[k..]`: the name, and the index after the `)`. The
/// name can be written as a call (`` (`f(x)`) ``), and other text can
/// follow it in the parentheses (`` (`f`, which …) ``), after which the
/// index is the one after their `)`, where a tag goes, or the comma's or
/// semicolon's when they close on a later line.
fn paren_ident(b: &[u8], k: usize) -> Option<(String, usize)> {
    let rest = b.get(k..)?.strip_prefix(b" (`")?;
    let n = rest.iter().take_while(|c| is_ident_byte(**c)).count();
    if n == 0 || rest[0].is_ascii_digit() {
        return None;
    }
    let close = if rest.get(n) == Some(&b'(') {
        balanced_end(rest, n)?
    } else {
        n
    };
    if rest.get(close) != Some(&b'`') {
        return None;
    }
    let after = match rest.get(close + 1) {
        Some(b')') => k + 3 + close + 2,
        Some(b',' | b';') => paren_end(b, k + 1).unwrap_or(k + 3 + close + 1),
        _ => return None,
    };
    let name = std::str::from_utf8(&rest[..n]).ok()?.to_owned();
    Some((name, after))
}

/// The index after the `)` that closes the `(` at `b[open]`, on this line.
fn paren_end(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in b.iter().enumerate().skip(open) {
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// The index after the `)` that closes the `(` at `b[open]`, within one
/// span of code: a backtick before it ends the search.
fn balanced_end(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in b.iter().enumerate().skip(open) {
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            b'`' => return None,
            _ => {}
        }
    }
    None
}

/// The index after a note in parentheses at `b[k..]`, ` (definitions)`,
/// that holds no line range of its own.
fn note_end(b: &[u8], k: usize) -> Option<usize> {
    if !b.get(k..)?.starts_with(b" (") {
        return None;
    }
    let mut depth = 0usize;
    for (i, c) in b.iter().enumerate().skip(k + 1) {
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            b'L' if b[i - 1] == b' ' && b.get(i + 1).is_some_and(u8::is_ascii_digit) => {
                return None;
            }
            _ => {}
        }
    }
    None
}

/// The C name that ends just before `b[end]`: an identifier, or one in
/// backticks, which can be written as a call (`` `equal(a, b)` ``).
fn ident_before(b: &[u8], end: usize) -> Option<String> {
    let backticked = end > 0 && b[end - 1] == b'`';
    let mut e = if backticked { end - 1 } else { end };
    if backticked && e > 0 && b[e - 1] == b')' {
        // Back over the call's arguments to its `(`.
        let mut depth = 0usize;
        let mut open = None;
        for i in (0..e).rev() {
            match b[i] {
                b')' => depth += 1,
                b'(' => {
                    depth -= 1;
                    if depth == 0 {
                        open = Some(i);
                        break;
                    }
                }
                b'`' => return None,
                _ => {}
            }
        }
        e = open?;
    }
    let mut s = e;
    while s > 0 && is_ident_byte(b[s - 1]) {
        s -= 1;
    }
    if s == e || b[s].is_ascii_digit() {
        return None;
    }
    if backticked && (s == 0 || b[s - 1] != b'`') {
        return None;
    }
    std::str::from_utf8(&b[s..e]).ok().map(str::to_owned)
}

/// The byte offsets of the whole-word occurrences of `word` in `line`.
fn word_starts<'a>(line: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    let b = line.as_bytes();
    line.match_indices(word).filter_map(move |(i, _)| {
        let end = i + word.len();
        let whole =
            (i == 0 || !is_ident_byte(b[i - 1])) && (end == b.len() || !is_ident_byte(b[end]));
        whole.then_some(i)
    })
}

/// `text` with its comments and preprocessor lines blanked, line by line,
/// so that a name in a comment, or a macro such as `#define yyextra (...)`,
/// is not taken for a function. Line numbers are kept.
fn code_only(text: &str) -> String {
    let mut in_block = false;
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let mut b = line.as_bytes().to_vec();
        if !in_block && line.trim_start().starts_with('#') {
            b.iter_mut().for_each(|c| *c = b' ');
        } else {
            let mut i = 0;
            while i < b.len() {
                if in_block {
                    if b[i..].starts_with(b"*/") {
                        b[i] = b' ';
                        b[i + 1] = b' ';
                        i += 2;
                        in_block = false;
                    } else {
                        b[i] = b' ';
                        i += 1;
                    }
                } else if b[i..].starts_with(b"/*") {
                    b[i] = b' ';
                    b[i + 1] = b' ';
                    i += 2;
                    in_block = true;
                } else if b[i..].starts_with(b"//") {
                    b[i..].iter_mut().for_each(|c| *c = b' ');
                    break;
                } else {
                    i += 1;
                }
            }
        }
        // Only ASCII bytes were overwritten with spaces, so this is UTF-8.
        out.push_str(&String::from_utf8_lossy(&b));
        out.push('\n');
    }
    out
}

/// Whether `ident` is defined or called in `code` (the output of
/// [`code_only`]): followed by `(`.
fn defines_or_calls(code: &str, ident: &str) -> bool {
    code.lines().any(|line| {
        word_starts(line, ident).any(|i| line[i + ident.len()..].trim_start().starts_with('('))
    })
}

/// Whether `word` occurs as a whole word in lines `start..=end` (1-based).
fn word_in_lines(text: &str, start: usize, end: usize, word: &str) -> bool {
    text.lines()
        .skip(start - 1)
        .take(end + 1 - start)
        .any(|line| word_starts(line, word).next().is_some())
}

/// Why the lines `start..=end` do not exist in a file of `line_count`
/// lines, if they do not.
fn range_problem(line_count: usize, start: usize, end: usize) -> Option<String> {
    if start == 0 || start > end {
        Some(format!("L{start}-L{end} is not a range"))
    } else if end > line_count {
        Some(format!("L{start}-L{end} is past its {line_count} lines"))
    } else {
        None
    }
}

/// One vendored major: its feature, its release tag and its files.
struct Major {
    feature: String,
    tag: String,
    files: Vec<String>,
}

/// The major a citation names: `None` for another tag, which is not checked.
/// A citation with no tag names `untagged`, the file's default.
fn feature_of<'a>(
    majors: &'a [Major],
    tag: Option<&str>,
    untagged: Option<&'a str>,
) -> Option<&'a str> {
    match tag {
        None => untagged,
        Some(t) => majors
            .iter()
            .find(|m| m.tag == t)
            .map(|m| m.feature.as_str()),
    }
}

/// The major that a citation with no tag names in `text`. A record that
/// states its pin, as the coverage records do (`pin<TAB>REL_19_0<TAB>…`,
/// or `# pin REL_19_0 …` in the lists of field gaps), cites that major's
/// files: the major whose pin has the same major version, so that a
/// record left at an older pin of the major is still checked against the
/// files that replaced it. Any other file names PostgreSQL 18's; a record
/// of a major with no pin, none.
fn untagged_feature<'a>(majors: &'a [Major], text: &str) -> Option<&'a str> {
    let Some(tag) = text.lines().find_map(|l| {
        l.strip_prefix("pin\t")
            .map(|rest| rest.split('\t'))
            .or_else(|| l.strip_prefix("# pin ").map(|rest| rest.split(' ')))?
            .next()
    }) else {
        return Some(DEFAULT_FEATURE);
    };
    let version = |t: &str| t.split('_').nth(1).map(str::to_owned);
    majors
        .iter()
        .find(|m| version(&m.tag).is_some() && version(&m.tag) == version(tag))
        .map(|m| m.feature.as_str())
}

/// The vendored paths that a cited name can mean: the same path, or one
/// that ends with `/name`.
fn resolve<'a>(files: &'a [String], name: &str) -> Vec<&'a str> {
    let suffix = format!("/{name}");
    files
        .iter()
        .filter(|f| *f == name || f.ends_with(&suffix))
        .map(String::as_str)
        .collect()
}

/// Every file to check, sorted, with paths under `root`.
fn scanned_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out: Vec<PathBuf> = CHECKED_FILES
        .iter()
        .map(|f| root.join(f))
        .filter(|p| p.is_file())
        .collect();
    // A work list, not recursion, as AGENT.md rule 5 asks for trees.
    let mut pending: Vec<PathBuf> = CHECKED_DIRS
        .iter()
        .map(|d| root.join(d))
        .filter(|p| p.is_dir())
        .collect();
    while let Some(dir) = pending.pop() {
        let entries =
            std::fs::read_dir(&dir).map_err(|e| format!("reading {}: {e}", dir.display()))?;
        for entry in entries {
            let path = entry
                .map_err(|e| format!("reading {}: {e}", dir.display()))?
                .path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.is_dir() {
                if name != "generated" && name != "target" {
                    pending.push(path);
                }
            } else {
                out.push(path);
            }
        }
    }
    out.sort();
    Ok(out)
}

#[derive(Default)]
struct Stats {
    citations: usize,
    checked: usize,
    functions: usize,
    other_extension: usize,
    other_tag: usize,
}

/// What one run of the check found.
struct Report {
    stats: Stats,
    /// One line per citation that does not match, and per stale entry.
    problems: Vec<String>,
    /// The citations of each `NOT_VENDORED` name.
    skipped: BTreeMap<String, usize>,
}

/// `cargo xtask check-cites`: every citation of the checked files must name
/// a vendored file and lines that exist in it.
pub fn run(root: &Path) -> super::CmdResult {
    let Report {
        stats,
        problems,
        skipped,
    } = check(root)?;
    for problem in &problems {
        eprintln!("{problem}");
    }
    println!(
        "check-cites: {} citations: {} checked, {} C functions among them, {} skipped as not vendored, {} with another tag, {} in other file types",
        stats.citations,
        stats.checked,
        stats.functions,
        skipped.values().sum::<usize>(),
        stats.other_tag,
        stats.other_extension,
    );
    for (name, count) in &skipped {
        println!("  skipped {name} ({count}): not vendored");
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} citation(s) do not match the vendored files",
            problems.len()
        ))
    }
}

/// Every citation of the files under `root` against the vendored files.
fn check(root: &Path) -> Result<Report, String> {
    let pins = pin::parse(
        &std::fs::read_to_string(root.join("pins.tsv"))
            .map_err(|e| format!("reading pins.tsv: {e}"))?,
    )?;
    let majors = pins
        .iter()
        .map(|p| -> Result<Major, String> {
            Ok(Major {
                feature: p.feature.clone(),
                tag: p.tag.clone(),
                files: vendored::sums(root, &p.feature)?
                    .into_iter()
                    .map(|(_, file)| file)
                    .collect(),
            })
        })
        .collect::<Result<Vec<Major>, String>>()?;
    if !majors.iter().any(|m| m.feature == DEFAULT_FEATURE) {
        return Err(format!("pins.tsv has no {DEFAULT_FEATURE} line"));
    }

    let mut stats = Stats::default();
    let mut problems = Vec::new();
    let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
    // Each vendored file's text, and the same text with its comments blanked.
    let mut texts: HashMap<(String, String), (String, String)> = HashMap::new();
    for file in scanned_files(root)? {
        // Files that are not UTF-8 are not code or docs.
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let shown = file
            .strip_prefix(root)
            .unwrap_or(&file)
            .display()
            .to_string();
        let untagged = untagged_feature(&majors, &text);
        for (n, cite) in scan_text(&text) {
            stats.citations += 1;
            let here = |msg: String| {
                format!(
                    "{shown}:{}: {} L{}-L{} {msg}",
                    n, cite.name, cite.start, cite.end
                )
            };
            let Some(ext) = extension(&cite.name) else {
                stats.other_extension += 1;
                continue;
            };
            if !matches!(ext, "c" | "h" | "y" | "l") {
                stats.other_extension += 1;
                continue;
            }
            let Some(feature) = feature_of(&majors, cite.tag.as_deref(), untagged) else {
                stats.other_tag += 1;
                continue;
            };
            let major = majors
                .iter()
                .find(|m| m.feature == feature)
                .ok_or_else(|| format!("no major {feature}"))?;
            let paths = resolve(&major.files, &cite.name);
            let path = match paths.as_slice() {
                [] => {
                    let base = cite.name.rsplit('/').next().unwrap_or(&cite.name);
                    match NOT_VENDORED.iter().find(|(name, _)| *name == base) {
                            Some(_) => *skipped.entry(base.to_owned()).or_default() += 1,
                            None => problems.push(here(format!(
                                "is not vendored in vendor/postgres/{feature}, and is not in NOT_VENDORED"
                            ))),
                        }
                    continue;
                }
                [path] => (*path).to_owned(),
                many => {
                    problems.push(here(format!("matches {}", many.join(" and "))));
                    continue;
                }
            };
            let key = (feature.to_owned(), path.clone());
            if !texts.contains_key(&key) {
                let full = vendored::dir(root, feature).join(&path);
                let raw = std::fs::read_to_string(&full)
                    .map_err(|e| format!("reading {}: {e}", full.display()))?;
                let code = code_only(&raw);
                texts.insert(key.clone(), (raw, code));
            }
            let (vendored_text, vendored_code) = &texts[&key];
            stats.checked += 1;
            if let Some(msg) = range_problem(vendored_text.lines().count(), cite.start, cite.end) {
                problems.push(here(format!("in {feature}/{path}: {msg}")));
                continue;
            }
            for func in &cite.funcs {
                if defines_or_calls(vendored_code, func) {
                    stats.functions += 1;
                    if !word_in_lines(vendored_text, cite.start, cite.end, func) {
                        problems.push(here(format!(
                                "cites {func}, which {feature}/{path} defines or calls, but L{}-L{} do not contain it",
                                cite.start, cite.end
                            )));
                    }
                }
            }
        }
    }

    for (name, _) in NOT_VENDORED {
        if majors.iter().all(|m| !resolve(&m.files, name).is_empty()) {
            problems.push(format!(
                "NOT_VENDORED lists {name}, which every major vendors; remove the entry"
            ));
        }
    }
    Ok(Report {
        stats,
        problems,
        skipped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cite(name: &str, start: usize, end: usize) -> Cite {
        Cite {
            name: name.to_owned(),
            start,
            end,
            tag: None,
            funcs: Vec::new(),
        }
    }

    #[test]
    fn a_range_and_a_single_line() {
        assert_eq!(
            scan_line("see scan.l L1140-L1152 for"),
            vec![cite("scan.l", 1140, 1152)]
        );
        assert_eq!(scan_line("`gram.y L924`"), vec![cite("gram.y", 924, 924)]);
        assert_eq!(
            scan_line("(gram.y L924-928)"),
            vec![cite("gram.y", 924, 928)]
        );
    }

    #[test]
    fn a_tag_names_its_major() {
        let mut c = cite("nodeFuncs.c", 1740, 1742);
        c.tag = Some("REL_19_0".to_owned());
        assert_eq!(scan_line("nodeFuncs.c L1740-L1742 at REL_19_0`;"), vec![c]);
        // The tag's full stop ends the sentence, not the tag.
        let mut c = cite("scan.l", 69, 69);
        c.tag = Some("REL_19_0".to_owned());
        assert_eq!(scan_line("(scan.l L69 at REL_19_0)."), vec![c]);
    }

    #[test]
    fn a_list_of_lines_of_one_file() {
        assert_eq!(
            scan_line("copy.c L112-L123, L163"),
            vec![cite("copy.c", 112, 123), cite("copy.c", 163, 163)]
        );
        assert_eq!(
            scan_line("gram.y L19356 and L19396"),
            vec![cite("gram.y", 19356, 19356), cite("gram.y", 19396, 19396)]
        );
    }

    #[test]
    fn a_function_before_or_after_the_citation() {
        let mut c = cite("parser.c", 351, 362);
        c.funcs = vec!["check_uescapechar".to_owned()];
        assert_eq!(scan_line("check_uescapechar (parser.c L351-L362)"), vec![c]);
        let mut c = cite("scansup.c", 92, 105);
        c.funcs = vec!["truncate_identifier".to_owned()];
        assert_eq!(
            scan_line("scansup.c L92-L105 (`truncate_identifier`)"),
            vec![c]
        );
        let mut c = cite("scan.l", 1140, 1152);
        c.funcs = vec!["scanner_errposition".to_owned()];
        assert_eq!(
            scan_line("`scanner_errposition` (scan.l L1140-L1152)"),
            vec![c]
        );
    }

    #[test]
    fn a_name_in_backticks() {
        assert_eq!(
            scan_line("as `utils/memutils.h` L40 says"),
            vec![cite("utils/memutils.h", 40, 40)]
        );
        // A backtick that opens nothing is not a name's.
        assert!(scan_line("utils/memutils.h` L40").is_empty());
    }

    #[test]
    fn a_tag_wrapped_onto_the_next_comment_line() {
        let mut c = cite("nodeFuncs.c", 1740, 1742);
        c.tag = Some("REL_19_0".to_owned());
        // The citation ends its line, and the next starts with the tag.
        let text = concat!(
            "        // `IndexElem` (nodeFuncs.c L1740-L1742\n",
            "        // at REL_19_0);\n"
        );
        let mut named = c.clone();
        named.funcs = vec!["IndexElem".to_owned()];
        assert_eq!(scan_text(text), vec![(1, named)]);
        // The line ends with ` at`, and the next starts with the tag's name.
        let text = concat!("/// see nodeFuncs.c L1740-L1742 at\n", "/// REL_19_0).\n");
        assert_eq!(scan_text(text), vec![(1, c)]);
        // Prose on the next line is not a tag.
        let text = concat!("/// see nodeFuncs.c L1740-L1742\n", "/// at the pin.\n");
        assert_eq!(scan_text(text), vec![(1, cite("nodeFuncs.c", 1740, 1742))]);
    }

    #[test]
    fn prose_and_other_forms_are_not_citations() {
        assert!(scan_line("gram.y and L3 of the list").is_empty());
        assert!(scan_line("gram_y::L19041 is a site").is_empty());
        assert!(scan_line("gram.y L19041_PG19 is a call").is_empty());
        assert!(scan_line("scan.l L1140-L1152x").is_empty());
        assert!(scan_line("at REL_19_0 with no name").is_empty());
        // Not a file name: no extension.
        assert!(scan_line("step L3 of the plan").is_empty());
        // The other file types are scanned, so that they can be counted.
        assert_eq!(
            scan_line("errcodes.txt L12"),
            vec![cite("errcodes.txt", 12, 12)]
        );
    }

    #[test]
    fn a_range_is_checked_against_the_file_length() {
        assert_eq!(range_problem(10, 1, 10), None);
        assert_eq!(
            range_problem(10, 9, 11),
            Some("L9-L11 is past its 10 lines".to_owned())
        );
        assert_eq!(
            range_problem(10, 0, 3),
            Some("L0-L3 is not a range".to_owned())
        );
        assert_eq!(
            range_problem(10, 5, 4),
            Some("L5-L4 is not a range".to_owned())
        );
    }

    #[test]
    fn a_function_must_appear_in_the_cited_lines_only_when_defined_or_called() {
        let text = "int f(int x)\n{\n    return g(x);\n}\nint g(int x)\n{\n    return x;\n}\n";
        assert!(defines_or_calls(text, "f"));
        assert!(defines_or_calls(text, "g"));
        assert!(!defines_or_calls(text, "x"));
        assert!(word_in_lines(text, 1, 1, "f"));
        assert!(!word_in_lines(text, 1, 1, "g"));
        // Whole words only: `f` is not in `ff`.
        assert!(!word_in_lines("ff(1);\n", 1, 1, "f"));
    }

    #[test]
    fn comments_and_macros_are_not_code() {
        let text =
            "/* f(x) */\n#define g(x) x\n// h(x)\n/*\n * m(x)\n */ int k(int y) { return y; }\n";
        let code = code_only(text);
        assert_eq!(code.lines().count(), text.lines().count());
        for name in ["f", "g", "h", "m"] {
            assert!(
                !defines_or_calls(&code, name),
                "{name} is in a comment or a macro"
            );
        }
        assert!(defines_or_calls(&code, "k"));
        assert!(
            word_in_lines(text, 4, 6, "m"),
            "comments still count as lines"
        );
    }

    #[test]
    fn a_name_matches_by_basename_or_path_suffix() {
        let files = vec![
            "src/include/datatype/timestamp.h".to_owned(),
            "src/include/utils/timestamp.h".to_owned(),
            "src/backend/parser/gram.y".to_owned(),
        ];
        assert_eq!(resolve(&files, "gram.y"), vec!["src/backend/parser/gram.y"]);
        assert_eq!(
            resolve(&files, "utils/timestamp.h"),
            vec!["src/include/utils/timestamp.h"]
        );
        assert_eq!(resolve(&files, "timestamp.h").len(), 2);
        assert!(resolve(&files, "ram.y").is_empty());
    }

    #[test]
    fn a_tag_selects_pg19_and_another_tag_is_not_checked() {
        let majors = vec![
            Major {
                feature: "pg18".to_owned(),
                tag: "REL_18_7".to_owned(),
                files: Vec::new(),
            },
            Major {
                feature: "pg19".to_owned(),
                tag: "REL_19_0".to_owned(),
                files: Vec::new(),
            },
        ];
        assert_eq!(feature_of(&majors, None, Some("pg18")), Some("pg18"));
        assert_eq!(feature_of(&majors, Some("REL_18_7"), None), Some("pg18"));
        assert_eq!(feature_of(&majors, Some("REL_19_0"), None), Some("pg19"));
        assert_eq!(feature_of(&majors, Some("REL_18_STABLE"), None), None);
        // A file's citations with no tag name 18's copy, unless the file is a
        // record that states its pin: then they name that pin's major, even
        // at an older pin of it.
        assert_eq!(untagged_feature(&majors, "gram.y L12\n"), Some("pg18"));
        let record = "# header\npin\tREL_19_0\t5c839a2a08b9\nrules\t3476\n";
        assert_eq!(untagged_feature(&majors, record), Some("pg19"));
        let old_pin = "pin\tREL_19_BETA1\t0123\n";
        assert_eq!(untagged_feature(&majors, old_pin), Some("pg19"));
        assert_eq!(untagged_feature(&majors, "pin\tREL_20_0\tabc\n"), None);
        // The lists of field gaps state theirs in a comment.
        let list = "# header\n# pin REL_19_0 5c839a2a08b9\nA.b\tno rule sets it\n";
        assert_eq!(untagged_feature(&majors, list), Some("pg19"));
        assert_eq!(untagged_feature(&majors, "# pinned\n"), Some("pg18"));
        let tagged = feature_of(&majors, Some("REL_18_7"), untagged_feature(&majors, record));
        assert_eq!(tagged, Some("pg18"));
    }

    #[test]
    fn a_citation_that_a_comment_wraps_is_read_whole() {
        // The name ends one line, and its range starts the next.
        let text = concat!("//! `lappend` (list.c\n", "//! L339-L351), and more.\n");
        let mut c = cite("list.c", 339, 351);
        c.funcs = vec!["lappend".to_owned()];
        assert_eq!(scan_text(text), vec![(1, c)]);
        // A list goes on after its comma, the tag on the line after that.
        let text = concat!(
            "/// see scan.l L764,\n",
            "/// L809, L817\n",
            "/// at REL_19_0.\n"
        );
        let tagged = |start| {
            let mut c = cite("scan.l", start, start);
            c.tag = Some("REL_19_0".to_owned());
            (1, c)
        };
        assert_eq!(scan_text(text), vec![tagged(764), tagged(809), tagged(817)]);
        // A name in backticks, and a range after ` and`.
        let text = concat!("/// `gram.y`\n", "/// L12 and\n", "/// L14-L15 (more)\n");
        assert_eq!(
            scan_text(text),
            vec![(1, cite("gram.y", 12, 12)), (1, cite("gram.y", 14, 15))]
        );
        // A list goes on after a note, and after a range written `L12-15`.
        let text = concat!("/// scan.l L208-L215 (definitions),\n", "/// L443-L485.\n");
        let both = vec![(1, cite("scan.l", 208, 215)), (1, cite("scan.l", 443, 485))];
        assert_eq!(scan_text(text), both);
        let text = concat!("/// scan.l L208-215 and\n", "/// L443-L485.\n");
        assert_eq!(scan_text(text), both);
        // A line that ends with a name, before one that does not start with
        // a range, is read alone; so is a line that ends with prose.
        let text = concat!("/// see gram.y\n", "/// Later, L12 of a list.\n");
        assert!(scan_text(text).is_empty());
        let text = concat!("/// words, and\n", "/// L12 of a list.\n");
        assert!(scan_text(text).is_empty());
        // Each line is read once.
        let text = concat!("/// scan.l\n", "/// L1 and gram.y L2\n");
        assert_eq!(
            scan_text(text),
            vec![(1, cite("scan.l", 1, 1)), (1, cite("gram.y", 2, 2))]
        );
    }

    #[test]
    fn a_note_inside_a_list_does_not_end_it() {
        assert_eq!(
            scan_line("scan.l L208-L215 and L328-L330 (definitions), L443-L485 (rules)."),
            vec![
                cite("scan.l", 208, 215),
                cite("scan.l", 328, 330),
                cite("scan.l", 443, 485)
            ]
        );
        // A note that cites lines of its own is not skipped.
        assert_eq!(
            scan_line("scan.l L1 (as gram.y L2), L3"),
            vec![cite("scan.l", 1, 1), cite("gram.y", 2, 2)]
        );
        // A function in the parentheses is a function, and ends the list.
        let mut c = cite("parser.c", 351, 362);
        c.funcs = vec!["check_uescapechar".to_owned()];
        assert_eq!(
            scan_line("parser.c L351-L362 (`check_uescapechar`), L409"),
            vec![c]
        );
    }

    #[test]
    fn a_function_written_as_a_call() {
        // Before the citation.
        let mut c = cite("equalfuncs.c", 223, 234);
        c.funcs = vec!["equal".to_owned()];
        assert_eq!(scan_line("`equal(a, b)` (equalfuncs.c L223-L234)"), vec![c]);
        let mut c = cite("list.c", 339, 351);
        c.funcs = vec!["lappend".to_owned()];
        assert_eq!(
            scan_line("`lappend(list, f(x))` (list.c L339-L351)"),
            vec![c.clone()]
        );
        // After it, as a call, or with more text in the parentheses.
        assert_eq!(
            scan_line("list.c L339-L351 (`lappend(l, x)`)"),
            vec![c.clone()]
        );
        assert_eq!(
            scan_line("list.c L339-L351 (`lappend`, which grows the list)"),
            vec![c.clone()]
        );
        // A tag after those parentheses is the citation's, on its line or
        // on the next.
        let mut tagged = c.clone();
        tagged.tag = Some("REL_19_0".to_owned());
        assert_eq!(
            scan_line("list.c L339-L351 (`lappend`, which grows the list) at REL_19_0"),
            vec![tagged.clone()]
        );
        let text = concat!(
            "// list.c L339-L351 (`lappend`, which grows it)\n",
            "// at REL_19_0.\n"
        );
        assert_eq!(scan_text(text), vec![(1, tagged)]);
        assert_eq!(
            scan_line("list.c L339-L351 (`lappend`; see above)"),
            vec![c]
        );
        // Unbalanced parentheses name nothing.
        assert_eq!(
            scan_line("`equal(a, b` (equalfuncs.c L227)"),
            vec![cite("equalfuncs.c", 227, 227)]
        );
        assert_eq!(
            scan_line("list.c L339 (`lappend(l`)"),
            vec![cite("list.c", 339, 339)]
        );
    }

    /// xorshift64*, so that the generated tests need no crate (D10) and
    /// a failure names the seed that makes it again.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.0 = x;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }

        fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
            xs[self.below(xs.len())]
        }

        /// True one time in `n`.
        fn one_in(&mut self, n: usize) -> bool {
            self.below(n) == 0
        }
    }

    /// A citation written out in one of the forms that the module's docs
    /// and `scan_text` accept, with the citations it must read back.
    struct Rendered {
        text: String,
        cites: Vec<Cite>,
    }

    /// One citation, in pieces: each piece is text that a comment can
    /// wrap before (`true`) or not (`false`).
    fn render(rng: &mut Rng) -> Rendered {
        let name = rng.pick(&[
            "scan.l",
            "gram.y",
            "parser.c",
            "utils/memutils.h",
            "kwlist.h",
        ]);
        let func = rng.pick(&["make_a_expr", "check_uescapechar", "equal"]);
        let written_func = |rng: &mut Rng| match rng.below(3) {
            0 => func.to_owned(),
            1 => format!("`{func}`"),
            _ => format!("`{func}(a, b)`"),
        };
        // Where the function goes: none, before, after, or both.
        let (left, right) = match rng.below(4) {
            0 => (false, false),
            1 => (true, false),
            2 => (false, true),
            _ => (true, true),
        };
        let tag = rng.one_in(3).then(|| rng.pick(&["REL_19_0", "REL_18_7"]));

        // (text, whether a line may end before it)
        let mut pieces: Vec<(String, bool)> = Vec::new();
        pieces.push((rng.pick(&["See", "As in", "Ported from"]).to_owned(), false));
        if left {
            // A plain name is taken only before the citation.
            let f = written_func(rng);
            pieces.push((format!(" {f} ("), false));
        } else {
            pieces.push((" ".to_owned(), false));
        }
        let shown = if rng.one_in(3) {
            format!("`{name}`")
        } else {
            name.to_owned()
        };
        pieces.push((shown, false));
        let mut ranges = Vec::new();
        for i in 0..1 + rng.below(3) {
            let start = 1 + rng.below(20_000);
            let end = if rng.one_in(2) {
                start
            } else {
                start + 1 + rng.below(50)
            };
            ranges.push((start, end));
            let range = if start == end {
                format!("L{start}")
            } else if rng.one_in(4) {
                format!("L{start}-{end}")
            } else {
                format!("L{start}-L{end}")
            };
            if i == 0 {
                pieces.push((" ".to_owned(), false));
            } else {
                if rng.one_in(4) {
                    let note = rng.pick(&[" (definitions)", " (the `ELSE` arm)", " (twice)"]);
                    pieces.push((note.to_owned(), false));
                }
                let sep = rng.pick(&[",", " and", " or"]);
                pieces.push((sep.to_owned(), false));
                pieces.push((" ".to_owned(), false));
            }
            // A line can end before any range: after the name, or after
            // a list's comma, `and` or `or`.
            pieces.push((range, true));
        }
        let mut funcs_first = Vec::new();
        let mut funcs_rest = Vec::new();
        if left {
            funcs_first.push(func.to_owned());
        }
        if right {
            let f = match rng.below(3) {
                0 => format!(" (`{func}`)"),
                1 => format!(" (`{func}(x)`)"),
                _ => format!(" (`{func}`, which reads it)"),
            };
            pieces.push((f, false));
            funcs_first.push(func.to_owned());
            funcs_rest.push(func.to_owned());
        }
        if let Some(tag) = tag {
            // A line can end before ` at`, or after it, but not both.
            let before_at = rng.one_in(2);
            pieces.push((" at".to_owned(), before_at));
            pieces.push((format!(" {tag}"), !before_at));
        }
        if left {
            pieces.push((")".to_owned(), false));
        }
        let suffix = rng.pick(&[
            ".",
            ", which is the rule.",
            " (level L1).",
            "; see gram_y::L19041.",
        ]);
        pieces.push((suffix.to_owned(), false));

        // Wrap the text the way a comment or a Markdown paragraph does.
        let marker = rng.pick(&["// ", "/// ", "//! ", "# ", " * ", "-- ", ""]);
        let mut text = marker.to_owned();
        for (piece, breakable) in pieces {
            if breakable && rng.one_in(3) {
                text.push('\n');
                text.push_str(marker);
                text.push_str(piece.trim_start());
            } else {
                text.push_str(&piece);
            }
        }
        text.push('\n');

        let cites = ranges
            .into_iter()
            .enumerate()
            .map(|(i, (start, end))| Cite {
                name: name.to_owned(),
                start,
                end,
                tag: tag.map(str::to_owned),
                funcs: if i == 0 {
                    funcs_first.clone()
                } else {
                    funcs_rest.clone()
                },
            })
            .collect();
        Rendered { text, cites }
    }

    /// Every form that the docs above give a citation, in every
    /// combination, wrapped at each place that a comment can wrap it, is
    /// read back as the citations it writes. The bugs that reviews found
    /// in this scanner were each one such form read wrongly or not at
    /// all: a name in backticks, a tag or a range on the next comment
    /// line, a note inside a list, a function written as a call.
    #[test]
    fn every_written_form_of_a_citation_is_read_back() {
        for seed in 1..=20_000u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let rendered = render(&mut rng);
            let read: Vec<Cite> = scan_text(&rendered.text)
                .into_iter()
                .map(|(n, cite)| {
                    assert_eq!(
                        n, 1,
                        "seed {seed}: numbered as line {n}:\n{}",
                        rendered.text
                    );
                    cite
                })
                .collect();
            assert_eq!(
                read, rendered.cites,
                "seed {seed} read the citations of\n{}",
                rendered.text
            );
        }
    }

    /// `text` with the file names that `{scan}` and the others stand for.
    /// A fixture's citations are written so, since this file's own check
    /// would read them as citations of the real files.
    fn fill(text: &str) -> String {
        text.replace("{scan}", "scan.l")
            .replace("{parser}", "parser.c")
            .replace("{wchar}", "pg_wchar.h")
            .replace("{nowhere}", "nowhere.c")
    }

    /// Writes `files` under `root`, making their folders.
    fn write_tree(root: &Path, files: &[(&str, &str)]) {
        for (path, text) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, fill(text)).unwrap();
        }
    }

    /// A vendored file of `lines` lines, which defines `scanner_init` on
    /// lines `at` to `at + 2`, and calls `other_call` inside it.
    fn c_file(lines: usize, at: usize) -> String {
        (1..=lines)
            .map(|n| match n.checked_sub(at) {
                Some(0) => "static void\n".to_owned(),
                Some(1) => "scanner_init(void)\n".to_owned(),
                Some(2) => "{ other_call(); }\n".to_owned(),
                _ => format!("int x{n};\n"),
            })
            .collect()
    }

    /// The whole check, on a tree of its own: two majors whose copies of
    /// scan.l differ, citations of each, and the wrong ones it must find.
    #[test]
    fn the_check_finds_the_citations_that_do_not_match() {
        let dir = crate::tmp::TempDir::new("check-cites").unwrap();
        let root = dir.path();
        let hash = "0".repeat(64);
        let sums =
            |files: &[&str]| -> String { files.iter().map(|f| format!("{hash}  {f}\n")).collect() };
        let pg18_scan = c_file(9, 3);
        let pg19_scan = c_file(20, 14);
        let pins = format!(
            "pg18\tREL_18_7\t{}\npg19\tREL_19_0\t{}\n",
            "a".repeat(40),
            "b".repeat(40)
        );
        let pg18_sums = sums(&[
            "src/backend/parser/scan.l",
            "src/backend/parser/parser.c",
            "src/include/c.h",
        ]);
        let pg19_sums = sums(&["src/backend/parser/scan.l", "src/include/c.h"]);
        let parser_c = c_file(9, 3);
        write_tree(
            root,
            &[
                ("pins.tsv", &pins),
                ("vendor/postgres/pg18/SHA256SUMS", &pg18_sums),
                ("vendor/postgres/pg18/src/backend/parser/scan.l", &pg18_scan),
                (
                    "vendor/postgres/pg18/src/backend/parser/parser.c",
                    &parser_c,
                ),
                ("vendor/postgres/pg18/src/include/c.h", "int c;\n"),
                ("vendor/postgres/pg19/SHA256SUMS", &pg19_sums),
                ("vendor/postgres/pg19/src/backend/parser/scan.l", &pg19_scan),
                ("vendor/postgres/pg19/src/include/c.h", "int c;\n"),
                (
                    "crates/demo/src/lib.rs",
                    concat!(
                        "// {scan} L3-L5 (`scanner_init`) is right.\n",
                        "// {scan} L12 is past PostgreSQL 18's nine lines.\n",
                        "// {scan} L14-L16 (`scanner_init`) at REL_19_0 is right.\n",
                        "// `scanner_init` ({scan}\n",
                        "// L14-L16 at REL_19_0) is right, wrapped.\n",
                        "// ({scan} L14-L16\n",
                        "// at REL_19_0) is right, its tag wrapped.\n",
                        "// {scan} L1-L2 (`scanner_init`) misses the function.\n",
                        "// {scan} L8 (`not_in_the_file`) is right: only names the file\n",
                        "// defines or calls are checked.\n",
                        "// {wchar} L5 is skipped: NOT_VENDORED lists it.\n",
                        "// {nowhere} L5 is not vendored.\n",
                        "// {scan} L50 at REL_17_0 is another major's, not checked.\n",
                        "// {parser} L1 at REL_19_0 is in PostgreSQL 18 only.\n",
                    ),
                ),
                // A record that states its pin cites that major's lines.
                (
                    "crates/demo/baselines/pg19-c-coverage.tsv",
                    "pin\tREL_19_0\tgcc 13\nscanner_init\t{scan} L14-L16\nother\t{scan} L25\n",
                ),
                ("crates/demo/generated/pg18/tables.rs", "// {scan} L999\n"),
                (
                    "docs/decisions.md",
                    "## D1. A decision\n\n{scan} L9 and L10.\n",
                ),
            ],
        );

        let Report {
            stats,
            mut problems,
            skipped,
        } = check(root).unwrap();
        problems.sort();
        let expected = [
            "NOT_VENDORED lists c.h, which every major vendors; remove the entry",
            "crates/demo/baselines/pg19-c-coverage.tsv:3: {scan} L25-L25 in pg19/src/backend/parser/scan.l: L25-L25 is past its 20 lines",
            "crates/demo/src/lib.rs:12: {nowhere} L5-L5 is not vendored in vendor/postgres/pg18, and is not in NOT_VENDORED",
            "crates/demo/src/lib.rs:14: {parser} L1-L1 is not vendored in vendor/postgres/pg19, and is not in NOT_VENDORED",
            "crates/demo/src/lib.rs:2: {scan} L12-L12 in pg18/src/backend/parser/scan.l: L12-L12 is past its 9 lines",
            "crates/demo/src/lib.rs:8: {scan} L1-L2 cites scanner_init, which pg18/src/backend/parser/scan.l defines or calls, but L1-L2 do not contain it",
            "docs/decisions.md:3: {scan} L10-L10 in pg18/src/backend/parser/scan.l: L10-L10 is past its 9 lines",
        ];
        assert_eq!(problems, expected.map(fill));
        assert_eq!(stats.citations, 15);
        // Those whose file their major vendors.
        assert_eq!(stats.checked, 11);
        // The four beside `scanner_init`, which scan.l defines.
        assert_eq!(stats.functions, 4);
        assert_eq!(stats.other_tag, 1);
        assert_eq!(stats.other_extension, 0);
        assert_eq!(skipped, BTreeMap::from([("pg_wchar.h".to_owned(), 1)]));
    }
}
