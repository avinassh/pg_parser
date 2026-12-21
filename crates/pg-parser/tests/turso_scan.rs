//! turso's ten uses of pg_query.rs's scanner, ported to `pg_lexer::scan`
//! (decision D61).
//!
//! turso (tursodatabase/turso at `1fcf62e9`, the head of 2026-12-20)
//! scans SQL in ten places, all in `postgres/parser/`:
//!
//! | turso | What it reads | Here |
//! |---|---|---|
//! | `type_name.rs` L82-L96 | `(` and `)` of a type name | [`closes_a_parenthesis_it_did_not_open`] |
//! | `prepared.rs` L162-L181 | each `$n`: span and number | [`parameters_of`] |
//! | `lib.rs` L912-L952 | a string constant's end, `UESCAPE` included | [`replace_string_constant`] |
//! | `lib.rs` L966-L1000 | the end of `IDENTITY (...)` | [`identity_constraint_end`] |
//! | `lib.rs` L1002-L1018 | the third word of `CREATE TYPE` (comments filtered) | [`type_statement_target_location`] |
//! | `lib.rs` L1028-L1053 | the end of `name` or `schema.name` | [`qualified_name_end`] |
//! | `lib.rs` L1055-L1068 | whether a word is a keyword that needs quotes | [`keyword_requires_quoting`] |
//! | `translator.rs` L9196-L9229 | `RENAME VALUE`, `BEFORE`/`AFTER` a string (comments filtered) | [`unsupported_alter_enum`], and the view |
//! | `translator.rs` L10707-L10716 | the last `ON` before the table of `CREATE INDEX` | [`on_location`] |
//! | `copy.rs` L55-L70 | the word after `TO` (comments filtered) | [`copies_to_stdout`], and the view |
//!
//! Each is ported below as a function that does what turso's does, with
//! the changes `pg_lexer::scan`'s docs list ("Porting turso's `scan`
//! sites"): `tok::` codes for token names, `keyword_category()` for
//! `keyword_kind()`, no comment tokens to filter out. Its test runs it on
//! the SQL turso gives it. Two sites scan only because pg_query.rs's
//! protobuf tree writes a NULL string as `""`; the view keeps them apart,
//! and their tests show that too. The last test ports turso's
//! `split_statements` and its reads of the statement list in catalog.rs
//! and copy.rs to `ParseOutput::statements`. turso's other reads take
//! the first statement, the only one (as `only_statement` here does) or
//! each in turn.
//!
//! Where pg_query 18.1.0 gives turso other tokens, a test shows our
//! answer and says what pg_query gave a small program linked with it on
//! 2026-12-21. They differ where a comment sits between the tokens a site
//! reads, and there ours is the answer turso's code means; and on `$1abc`,
//! which libpg_query scans and PostgreSQL does not, where turso ends with
//! the same error either way.
//!
//! With the `oracle` feature, every scan here is also compared with
//! PostgreSQL's `core_yylex`: each token's code, span and value, then the
//! error and the notices.

use pg_ast::view::{NodeRef, View};
use pg_ast::{ConstrType, RawStmt};
use pg_grammar_tables::TokenCode;
use pg_grammar_tables::active::tok;
use pg_lexer::keywords::{self, KeywordCategory};
use pg_lexer::{LexConfig, Scan, ScanFailure, TokenValue};
use pg_parser::{ParseOptions, ParseOutput};

const LPAREN: TokenCode = b'(' as TokenCode;
const RPAREN: TokenCode = b')' as TokenCode;
const DOT: TokenCode = b'.' as TokenCode;

/// `pg_lexer::scan` with PostgreSQL's default settings, which are
/// libpg_query's.
fn scan(sql: &str) -> Result<Scan<'_>, ScanFailure> {
    let result = pg_lexer::scan(sql, LexConfig::default());
    #[cfg(feature = "oracle")]
    oracle::same_as_core_yylex(sql, &result);
    result
}

fn parse(sql: &str) -> ParseOutput {
    pg_parser::parse(sql, &ParseOptions::default())
        .unwrap_or_else(|f| panic!("{sql}: {}", f.error.message))
}

/// The statement of a one-statement parse.
fn only_statement(out: &ParseOutput) -> NodeRef<'_> {
    let mut statements = out.statements();
    let (Some(raw), None) = (statements.next(), statements.next()) else {
        panic!("not one statement");
    };
    raw.stmt().expect("a statement")
}

#[cfg(feature = "oracle")]
mod oracle {
    use pg_lexer::dump::{write_error, write_message, write_notice, write_token};
    use pg_lexer::keywords;
    use pg_lexer::{Scan, ScanFailure, StrSpan, Token, TokenValue};
    use pg_oracle::{Gucs, LexLevel, TokenValue as Value};

    /// `result`, a scan of `sql`, is what `core_yylex` gives: its tokens
    /// before end of input, or its error, and its notices, all written in
    /// the golden files' format.
    pub fn same_as_core_yylex(sql: &str, result: &Result<Scan<'_>, ScanFailure>) {
        let source = sql.split('\0').next().unwrap_or_default();
        let mut ours = String::new();
        let notices = match result {
            Ok(out) => {
                for token in out.tokens() {
                    write_token(&mut ours, token, source, out.buf());
                    ours.push(' ');
                }
                out.notices()
            }
            Err(failure) => {
                write_error(&mut ours, &failure.error, source);
                ours.push(' ');
                &failure.notices[..]
            }
        };
        for notice in notices {
            write_notice(&mut ours, notice, source);
            ours.push(' ');
        }

        let run = pg_oracle::lex(sql, LexLevel::Core, Gucs::default());
        let mut theirs = String::new();
        let mut buf = Vec::new();
        match &run.error {
            None => {
                let (eof, tokens) = run.tokens.split_last().expect("an end of input");
                assert_eq!(eof.code, 0, "{sql:?}: the oracle's last token");
                for t in tokens {
                    let value = match &t.value {
                        Value::None => TokenValue::None,
                        Value::Int(i) => TokenValue::Int(*i),
                        Value::Str(bytes) => {
                            let start = u32::try_from(buf.len()).unwrap();
                            buf.extend_from_slice(bytes);
                            let len = u32::try_from(bytes.len()).unwrap();
                            TokenValue::Str(StrSpan::Buffer { start, len })
                        }
                        Value::Keyword(k) => {
                            TokenValue::Keyword(keywords::lookup(k.as_bytes()).expect("a keyword"))
                        }
                    };
                    let token = Token {
                        code: t.code,
                        start: u32::try_from(t.start).unwrap(),
                        end: u32::try_from(t.end).unwrap(),
                        value,
                    };
                    write_token(&mut theirs, &token, source, &buf);
                    theirs.push(' ');
                }
            }
            Some(e) => {
                let (detail, hint) = (e.detail.as_deref(), e.hint.as_deref());
                write_message(
                    &mut theirs,
                    e.severity,
                    &e.sqlstate,
                    &e.message,
                    e.cursor,
                    detail,
                    hint,
                );
                theirs.push(' ');
            }
        }
        for n in &run.notices {
            let (detail, hint) = (n.detail.as_deref(), n.hint.as_deref());
            write_message(
                &mut theirs,
                n.severity,
                &n.sqlstate,
                &n.message,
                n.cursor,
                detail,
                hint,
            );
            theirs.push(' ');
        }
        assert_eq!(ours, theirs, "{sql:?}: pg_lexer::scan against core_yylex");
    }
}

/// `type_name.rs` L82-L96: whether the text of a type name closes a
/// parenthesis it did not open, which turso refuses before it parses
/// `SELECT CAST(NULL AS <text>)`; `None` when the scanner cannot read it.
fn closes_a_parenthesis_it_did_not_open(text: &str) -> Option<bool> {
    let mut depth = 0i32;
    for token in scan(text).ok()?.tokens() {
        match token.code {
            LPAREN => depth += 1,
            RPAREN => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return Some(true);
        }
    }
    Some(false)
}

#[test]
fn a_type_name_does_not_close_a_parenthesis_it_did_not_open() {
    for (text, closes) in [
        ("int", Some(false)),
        ("numeric(10, 2)", Some(false)),
        ("varchar(10", Some(false)),
        ("int) FROM t; SELECT (1", Some(true)),
        ("int /* ) */", Some(false)),
        ("text -- )", Some(false)),
        ("\")\"", Some(false)),
        ("int ')'", Some(false)),
        ("int '", None),
        // pg_query 18.1.0 scans this (`IntP Param Ident`, patch 09), and
        // turso then fails to parse the cast; here the scan fails first.
        // Either way it is turso's "invalid type name".
        ("int $1abc", None),
    ] {
        assert_eq!(closes_a_parenthesis_it_did_not_open(text), closes, "{text}");
    }
}

/// `prepared.rs` L162-L181: the byte span and the number of each `$n` of a
/// prepared query, after each of which turso writes `::pg_catalog.oid`
/// (prepared.rs L111-L124). The scanner finds every one, also where the
/// tree does not list them, as in the rows of a VALUES list.
fn parameters_of(query: &str) -> Result<Vec<(usize, usize, i32)>, String> {
    let scan = scan(query).map_err(|f| f.error.message)?;
    scan.tokens()
        .iter()
        .filter(|token| token.code == tok::PARAM)
        .map(|token| {
            let (start, end) = (token.start as usize, token.end as usize);
            query
                .get(start + 1..end)
                .and_then(|digits| digits.parse::<i32>().ok())
                .map(|number| (start, end, number))
                .ok_or_else(|| "a parameter is not $ and a number".to_owned())
        })
        .collect()
}

#[test]
fn the_parameters_of_a_prepared_query() {
    let query = "INSERT INTO t VALUES ($1, '$2'), ($10, $01) -- $3\nRETURNING $1 /* $4 */";
    assert_eq!(
        parameters_of(query),
        Ok(vec![(22, 24, 1), (34, 37, 10), (39, 42, 1), (60, 62, 1)])
    );
    // The scanner's value is the number already (`yylval->ival`, scan.l
    // L994-L1004).
    let scan = scan(query).unwrap();
    let numbers: Vec<i32> = scan
        .tokens()
        .iter()
        .filter_map(|t| match t.value {
            TokenValue::Int(n) if t.code == tok::PARAM => Some(n),
            _ => None,
        })
        .collect();
    assert_eq!(numbers, [1, 10, 1, 1]);
    assert_eq!(parameters_of("SELECT 1"), Ok(vec![]));
    // PostgreSQL's `{param_junk}` (scan.l L424, L1005-L1008). pg_query
    // 18.1.0 gives `Param@7..9 Ident@9..12` (libpg_query's patch 09); the
    // statement cannot parse in PostgreSQL, so PREPARE never gets here.
    assert_eq!(
        parameters_of("SELECT $1abc"),
        Err("trailing junk after parameter at or near \"$1abc\"".to_owned())
    );
    assert_eq!(
        parameters_of("SELECT $2147483648"),
        Err("parameter number too large at or near \"$2147483648\"".to_owned())
    );
}

/// `lib.rs` L912-L952: `sql` with the string constant that starts at byte
/// `location` replaced by the constant `text`. turso stores a `regclass`
/// or `regtype` constant of a view, a default or a check as the OID it
/// names, as PostgreSQL does (`reg_constants_to_resolve`, lib.rs
/// L712-L740; `frontend/session.rs` L2000).
fn replace_string_constant(sql: &str, location: usize, text: &str) -> Result<String, String> {
    let scan = scan(sql).map_err(|f| f.error.message)?;
    let mut tokens = scan
        .tokens()
        .iter()
        .skip_while(|token| (token.start as usize) < location)
        .peekable();
    let first = tokens
        .next()
        .filter(|token| {
            token.start as usize == location
                && (token.code == tok::SCONST || token.code == tok::USCONST)
        })
        .ok_or("no string constant at the location")?;
    let mut end = first.end as usize;
    // U&'...' UESCAPE '!' is one constant: the escape character is part of it.
    if first.code == tok::USCONST && tokens.next_if(|token| token.code == tok::UESCAPE).is_some() {
        let escape = tokens
            .next_if(|token| token.code == tok::SCONST)
            .ok_or("UESCAPE has no character")?;
        end = escape.end as usize;
    }
    Ok(format!(
        "{}'{}'{}",
        &sql[..location],
        text.replace('\'', "''"),
        &sql[end..]
    ))
}

/// The location of the string constant cast to `regclass` in `sql`.
fn regclass_constant(sql: &str) -> usize {
    let out = parse(sql);
    let root = out.statements().next().unwrap().stmt().unwrap();
    let location = root.descendants().find_map(|n| match n {
        NodeRef::TypeCast(c) => match c.arg() {
            Some(NodeRef::AConst(a)) => Some(a.location()),
            _ => None,
        },
        _ => None,
    });
    usize::try_from(location.expect("a cast constant")).unwrap()
}

#[test]
fn a_string_constant_is_replaced_whole() {
    for (sql, replaced) in [
        ("SELECT 'public.t'::regclass", "SELECT '16384'::regclass"),
        (
            "SELECT * FROM pg_class WHERE oid = 'it''s' :: regclass",
            "SELECT * FROM pg_class WHERE oid = '16384' :: regclass",
        ),
        ("SELECT 'a'\n'b'::regclass", "SELECT '16384'::regclass"),
        ("SELECT E'\\x74'::regclass", "SELECT '16384'::regclass"),
        (
            "SELECT U&'d!0061t' UESCAPE '!'::regclass",
            "SELECT '16384'::regclass",
        ),
        // pg_query 18.1.0 gives `Usconst@7..18 CComment@19..26
        // Uescape@27..34 Sconst@35..38` here, so turso's code stops at
        // `U&'d!0061t'` and leaves `/* c */ UESCAPE '!'` after the new
        // constant, which PostgreSQL cannot parse.
        (
            "SELECT U&'d!0061t' /* c */ UESCAPE '!'::regclass",
            "SELECT '16384'::regclass",
        ),
    ] {
        let location = regclass_constant(sql);
        let got = replace_string_constant(sql, location, "16384");
        assert_eq!(got.as_deref(), Ok(replaced), "{sql}");
        parse(replaced);
    }
    assert_eq!(
        replace_string_constant("SELECT 'x'", 7, "it's").as_deref(),
        Ok("SELECT 'it''s'")
    );
    assert_eq!(
        replace_string_constant("SELECT 1, 'x'", 7, "y"),
        Err("no string constant at the location".to_owned())
    );
}

/// `lib.rs` L966-L1000: the byte just past the identity constraint at
/// byte `location` of `sql`, with the options in parentheses after it.
/// turso writes `GENERATED ... AS IDENTITY (SEQUENCE NAME s)` there
/// (lib.rs L394-L408).
fn identity_constraint_end(sql: &str, location: usize) -> Result<usize, String> {
    let scan = scan(sql).map_err(|f| f.error.message)?;
    let mut tokens = scan
        .tokens()
        .iter()
        .skip_while(|token| (token.start as usize) < location)
        .skip_while(|token| token.code != tok::IDENTITY_P);
    let identity = tokens.next().ok_or("no IDENTITY at the location")?;
    let mut end = identity.end as usize;
    let mut rest = tokens.peekable();
    if rest.peek().is_some_and(|token| token.code == LPAREN) {
        let mut depth = 0;
        for token in rest {
            if token.code == LPAREN {
                depth += 1;
            } else if token.code == RPAREN {
                depth -= 1;
            }
            end = token.end as usize;
            if depth == 0 {
                break;
            }
        }
    }
    Ok(end)
}

/// The text of the identity constraint of the column of `sql`, a
/// `CREATE TABLE` of one column, as turso finds it.
fn identity_constraint(sql: &str) -> &str {
    let out = parse(sql);
    let NodeRef::CreateStmt(create) = only_statement(&out) else {
        panic!("{sql}: not CREATE TABLE");
    };
    let Some(Some(NodeRef::ColumnDef(column))) = create.table_elts().first() else {
        panic!("{sql}: no column");
    };
    let identity = column
        .constraints()
        .iter()
        .find_map(|c| match c {
            Some(NodeRef::Constraint(c)) if c.contype() == ConstrType::ConstrIdentity => Some(c),
            _ => None,
        })
        .expect("an identity constraint");
    let start = usize::try_from(identity.location()).unwrap();
    &sql[start..identity_constraint_end(sql, start).unwrap()]
}

#[test]
fn an_identity_constraint_ends_after_its_options() {
    for (sql, constraint) in [
        (
            "CREATE TABLE t (id int GENERATED ALWAYS AS IDENTITY PRIMARY KEY)",
            "GENERATED ALWAYS AS IDENTITY",
        ),
        (
            "CREATE TABLE t (id int GENERATED BY DEFAULT AS IDENTITY \
             (START WITH 10 INCREMENT BY 2 SEQUENCE NAME s.\"(\") NOT NULL)",
            "GENERATED BY DEFAULT AS IDENTITY \
             (START WITH 10 INCREMENT BY 2 SEQUENCE NAME s.\"(\")",
        ),
        // pg_query 18.1.0 gives `IdentityP@43..51 CComment@52..59
        // Ascii40@60..61`: the token after `IDENTITY` is not `(`, so
        // turso's code ends at `IDENTITY` and leaves the options after the
        // constraint it writes.
        (
            "CREATE TABLE t (id int GENERATED ALWAYS AS IDENTITY /* c */ (START 1))",
            "GENERATED ALWAYS AS IDENTITY /* c */ (START 1)",
        ),
    ] {
        assert_eq!(identity_constraint(sql), constraint, "{sql}");
    }
}

/// `lib.rs` L1002-L1018: where the name that `CREATE TYPE`, `CREATE
/// DOMAIN` or `ALTER TYPE` makes or changes starts: the token after the
/// first two. turso filters out libpg_query's comment tokens first; there
/// are none to filter.
fn type_statement_target_location(sql: &str) -> Option<usize> {
    let scan = scan(sql).ok()?;
    let mut tokens = scan.tokens().iter();
    let first = tokens.next()?.code;
    let second = tokens.next()?.code;
    let makes_or_changes = first == tok::CREATE || first == tok::ALTER;
    let is_type = second == tok::TYPE_P || second == tok::DOMAIN_P;
    (makes_or_changes && is_type)
        .then(|| tokens.next().map(|token| token.start as usize))
        .flatten()
}

#[test]
fn the_name_that_create_type_makes() {
    for (sql, location) in [
        ("CREATE TYPE s.t AS ENUM ('a')", Some(12)),
        ("create domain d as int", Some(14)),
        ("ALTER TYPE t RENAME TO u", Some(11)),
        (
            "/* c */ CREATE -- d\n TYPE /* e */ \"T\" AS (a int)",
            Some(34),
        ),
        ("CREATE TABLE t (a int)", None),
        ("ALTER DOMAIN", None),
        ("CREATE TYPE 'x", None),
    ] {
        assert_eq!(type_statement_target_location(sql), location, "{sql}");
    }
}

/// `lib.rs` L1028-L1053: the byte just past the name at byte `location` of
/// `sql`, with the schema that may stand before it. turso replaces a name
/// with it (`name_at`, L954-L964), and reads back a name that pg_query cut
/// at 63 bytes (L191-L211, L1020-L1026).
fn qualified_name_end(sql: &str, location: usize) -> Result<usize, String> {
    let scan = scan(sql).map_err(|f| f.error.message)?;
    let mut tokens = scan
        .tokens()
        .iter()
        .skip_while(|token| (token.start as usize) < location);
    let first = tokens.next().ok_or("no name at the location")?;
    let mut end = first.end as usize;
    let mut rest = tokens.peekable();
    if rest.peek().is_some_and(|token| token.code == DOT) {
        rest.next();
        if let Some(ident) = rest.next() {
            end = ident.end as usize;
        }
    }
    Ok(end)
}

/// `lib.rs` L954-L964: `sql` with the name at byte `location` replaced by
/// `name` alone.
fn name_at(sql: &str, location: usize, name: &str) -> Result<String, String> {
    let end = qualified_name_end(sql, location)?;
    Ok(format!(
        "{}{}{}",
        &sql[..location],
        quote_identifier(name),
        &sql[end..]
    ))
}

#[test]
fn a_qualified_name_ends_after_its_last_part() {
    for (sql, renamed) in [
        ("CREATE TABLE s.t (a int)", "CREATE TABLE u (a int)"),
        ("CREATE TABLE t(a int)", "CREATE TABLE u(a int)"),
        (
            "CREATE TABLE \"S\" . \"T\" (a int)",
            "CREATE TABLE u (a int)",
        ),
        // pg_query 18.1.0 gives `Ident@13..14 CComment@15..22 Ascii46@23..24
        // Ident@25..26`: turso's code ends at `s` and leaves `/* c */ . t`
        // after the new name.
        (
            "CREATE TABLE s /* c */ . t (a int)",
            "CREATE TABLE u (a int)",
        ),
        // pg_query 18.1.0 gives `Ascii46@15..16 CComment@17..24`: turso's
        // code ends after the comment and leaves `t`.
        (
            "CREATE TABLE s . /* c */ t (a int)",
            "CREATE TABLE u (a int)",
        ),
    ] {
        let out = parse(sql);
        let NodeRef::CreateStmt(create) = only_statement(&out) else {
            panic!("{sql}: not CREATE TABLE");
        };
        let location = create.relation().expect("a table").location();
        let location = usize::try_from(location).unwrap();
        assert_eq!(name_at(sql, location, "u").as_deref(), Ok(renamed), "{sql}");
    }
    assert_eq!(
        name_at("CREATE TABLE t (a int)", 13, "select").as_deref(),
        Ok("CREATE TABLE \"select\" (a int)")
    );
}

/// `lib.rs` L1055-L1068: whether `ident`, a bare lower-case identifier,
/// is a keyword that is not unreserved.
fn keyword_requires_quoting(ident: &str) -> bool {
    let scan = scan(ident).expect("scanning a bare lower-case ASCII identifier cannot fail");
    match scan.tokens() {
        [token] => !matches!(
            token.keyword_category(),
            None | Some(KeywordCategory::Unreserved)
        ),
        _ => false,
    }
}

/// `lib.rs` L302-L317: PostgreSQL's `quote_identifier` (ruleutils.c
/// L13161-L13218 at the pin; not vendored).
fn quote_identifier(ident: &str) -> String {
    let safe_chars = !ident.is_empty()
        && !ident.starts_with(|c: char| c.is_ascii_digit())
        && ident
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if safe_chars && !keyword_requires_quoting(ident) {
        return ident.to_string();
    }
    format!("\"{}\"", ident.replace('"', "\"\""))
}

/// `quote_identifier` quotes a keyword "except for unreserved ones"
/// (ruleutils.c L13201-L13215): `ScanKeywordLookup`, then the keyword's
/// category, which is `keywords::lookup` here. The scan agrees on every
/// keyword: pg_query 18.1.0's `keyword_kind` is kwlist.h's category for
/// all 494, and so is `keyword_category`.
#[test]
fn the_keywords_that_need_quotes_are_the_reserved_ones() {
    let mut quoted = 0;
    for kw in keywords::all() {
        let by_lookup = keywords::lookup(kw.name.as_bytes())
            .map(keywords::keyword)
            .is_some_and(|k| k.category != KeywordCategory::Unreserved);
        assert_eq!(keyword_requires_quoting(kw.name), by_lookup, "{}", kw.name);
        quoted += usize::from(by_lookup);
    }
    // 63 col_name, 23 type_func_name and 78 reserved keywords.
    assert_eq!(quoted, 164);
    for (ident, written) in [
        ("abort", "abort"),
        ("select", "\"select\""),
        ("int", "\"int\""),
        ("left", "\"left\""),
        ("t_1", "t_1"),
        ("_x", "_x"),
        ("1a", "\"1a\""),
        ("Ab", "\"Ab\""),
        ("a\"b", "\"a\"\"b\""),
        ("", "\"\""),
    ] {
        assert_eq!(quote_identifier(ident), written, "{ident}");
    }
}

/// `translator.rs` L9196-L9229: the reason turso cannot run an `ALTER TYPE
/// ... ADD VALUE` or `RENAME VALUE`, when pg_query.rs's tree cannot tell
/// what it says. The protobuf writes a NULL string as `""`, so `RENAME
/// VALUE '' TO 'x'` reads like `ADD VALUE 'x'`, and `ADD VALUE 'x' BEFORE
/// ''` like `ADD VALUE 'x'`; turso looks at the tokens instead.
/// `has_position` says whether the tree has a label to put the new one
/// next to. turso filters out comment tokens first.
fn unsupported_alter_enum(sql: &str, has_position: bool) -> Option<&'static str> {
    let scan = scan(sql).ok()?;
    let tokens = scan.tokens();
    if tokens
        .windows(2)
        .any(|pair| pair[0].code == tok::RENAME && pair[1].code == tok::VALUE_P)
    {
        return Some("ALTER TYPE ... RENAME VALUE of an empty label is not supported");
    }
    let is_string = |code| code == tok::SCONST || code == tok::USCONST;
    if !has_position
        && tokens.windows(2).any(|pair| {
            (pair[0].code == tok::BEFORE || pair[0].code == tok::AFTER) && is_string(pair[1].code)
        })
    {
        return Some("ALTER TYPE ... ADD VALUE next to an empty label is not supported");
    }
    None
}

/// The view keeps NULL and `""` apart, so the tree says what turso scans
/// for: `old_val()` is `None` for `ADD VALUE` and `Some("")` for `RENAME
/// VALUE ''`, and `new_val_neighbor()` is `Some("")` for `BEFORE ''`.
/// turso asks the tokens only about a statement its tree reads as `ADD
/// VALUE` (`frontend/session.rs` L749-L756), with `has_position` true
/// when the tree's neighbour is not empty; there the tokens and the view
/// give the same reason.
#[test]
fn alter_enum_s_empty_labels_are_in_the_tree() {
    const RENAME: &str = "ALTER TYPE ... RENAME VALUE of an empty label is not supported";
    const NEXT_TO: &str = "ALTER TYPE ... ADD VALUE next to an empty label is not supported";
    for (sql, old_val, neighbor) in [
        ("ALTER TYPE e ADD VALUE 'x'", None, None),
        ("ALTER TYPE e ADD VALUE 'x' AFTER 'y'", None, Some("y")),
        ("ALTER TYPE e RENAME VALUE 'y' TO 'x'", Some("y"), None),
        (
            "ALTER TYPE e RENAME /* c */ VALUE '' TO 'x'",
            Some(""),
            None,
        ),
        (
            "ALTER TYPE e ADD VALUE 'x' BEFORE -- c\n ''",
            None,
            Some(""),
        ),
        (
            "ALTER TYPE e ADD VALUE IF NOT EXISTS 'x' AFTER U&''",
            None,
            Some(""),
        ),
    ] {
        let out = parse(sql);
        let NodeRef::AlterEnumStmt(alter) = only_statement(&out) else {
            panic!("{sql}: not ALTER TYPE");
        };
        assert_eq!(alter.new_val(), Some("x"), "{sql}");
        assert_eq!(alter.old_val(), old_val, "{sql}");
        assert_eq!(alter.new_val_neighbor(), neighbor, "{sql}");
        let by_view = match (alter.old_val(), alter.new_val_neighbor()) {
            (Some(""), _) => Some(RENAME),
            (_, Some("")) => Some(NEXT_TO),
            _ => None,
        };
        // What pg_query.rs's tree says: `""` for NULL.
        let read_as_add = alter.old_val().unwrap_or_default().is_empty();
        let has_position = !alter.new_val_neighbor().unwrap_or_default().is_empty();
        if read_as_add {
            assert_eq!(unsupported_alter_enum(sql, has_position), by_view, "{sql}");
        }
    }
}

/// `translator.rs` L10707-L10716, in `unnamed_index_name`: where the name
/// of a `CREATE INDEX` without one goes, the last `ON` before its table.
fn on_location(sql: &str, relation_location: i32) -> usize {
    scan(sql)
        .expect("a statement that parses also scans")
        .tokens()
        .iter()
        .rfind(|token| {
            token.code == tok::ON && i64::from(token.start) < i64::from(relation_location)
        })
        .expect("CREATE INDEX has ON before its table")
        .start as usize
}

#[test]
fn an_unnamed_index_s_name_goes_before_on() {
    for (sql, on) in [
        ("CREATE INDEX ON t (a)", 13),
        (
            "CREATE UNIQUE INDEX CONCURRENTLY ON ONLY s.t USING btree (a)",
            33,
        ),
        ("CREATE INDEX /* ON */ ON \"on\" (a)", 22),
    ] {
        let out = parse(sql);
        let NodeRef::IndexStmt(index) = only_statement(&out) else {
            panic!("{sql}: not CREATE INDEX");
        };
        assert_eq!(index.idxname(), None);
        let relation = index.relation().expect("a table").location();
        assert_eq!(on_location(sql, relation), on, "{sql}");
        assert_eq!(&sql[on..][..2], "ON");
    }
}

/// `copy.rs` L55-L70: whether `COPY ... TO` writes to `STDOUT`: the token
/// after `TO`, comment tokens filtered out. The protobuf writes `TO
/// STDOUT` (a NULL file name) and `TO ''` alike, so turso scans.
fn copies_to_stdout(sql: &str) -> Result<bool, String> {
    let scanned = scan(sql).map_err(|f| f.error.message)?;
    let destination = scanned
        .tokens()
        .iter()
        .map(|token| token.code)
        .skip_while(|code| *code != tok::TO)
        .nth(1);
    Ok(destination == Some(tok::STDOUT))
}

/// The view's `filename()` is `None` for `STDOUT` and `Some("")` for `''`,
/// so the tree answers what turso scans for.
#[test]
fn copy_to_stdout_is_in_the_tree() {
    for (sql, stdout) in [
        ("COPY t TO STDOUT", true),
        ("COPY t (a, b) TO /* c */ stdout WITH (FORMAT csv)", true),
        ("COPY t TO ''", false),
        ("COPY t TO 'stdout'", false),
        ("COPY t TO PROGRAM 'cat'", false),
    ] {
        let out = parse(sql);
        let NodeRef::CopyStmt(copy) = only_statement(&out) else {
            panic!("{sql}: not COPY");
        };
        assert!(!copy.is_from());
        assert_eq!(copy.filename().is_none(), stdout, "{sql}");
        assert_eq!(copies_to_stdout(sql), Ok(stdout), "{sql}");
    }
}

/// Every statement's text through the view (`View<RawStmt>::text`) is
/// the piece libpg_query's `split_with_parser` cuts, and turso's
/// `split_statements` (lib.rs L265-L278), which trims the pieces, ported:
/// its own cases (`tests/parse_valid.rs` L414-L440 in turso) and
/// comments.
#[test]
fn turso_s_statements_are_the_parse_s() {
    // What pg_query 18.1.0's `split_with_parser` gave on 2026-12-21.
    for (sql, pieces) in [
        (
            "/* a */ SELECT 1 /* b */ ;; -- c\n SELECT 2 -- d",
            &["SELECT 1 /* b */ ", "SELECT 2 -- d"][..],
        ),
        ("SELECT 1;  SELECT 2;", &["SELECT 1", "SELECT 2"]),
        ("SELECT 1; /* c */ SELECT 2 ;", &["SELECT 1", "SELECT 2 "]),
        (" ; -- c", &[]),
    ] {
        let out = parse(sql);
        let texts: Vec<_> = out.statements().map(View::<RawStmt>::text).collect();
        let pieces: Vec<_> = pieces.iter().copied().map(Some).collect();
        assert_eq!(texts, pieces, "{sql:?}");
    }

    fn split_statements(sql: &str) -> Vec<String> {
        parse(sql)
            .statements()
            .filter_map(View::<RawStmt>::text)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }
    assert_eq!(split_statements("SELECT 1; SELECT 2; SELECT 3").len(), 3);
    assert_eq!(
        split_statements(
            "CREATE TABLE users (id INTEGER); INSERT INTO users VALUES (1); SELECT * FROM users"
        )
        .len(),
        3
    );
    assert_eq!(
        split_statements("INSERT INTO t VALUES ('a;b'); SELECT 1"),
        ["INSERT INTO t VALUES ('a;b')", "SELECT 1"]
    );
    assert_eq!(
        split_statements(
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql BEGIN ATOMIC SELECT 1; END; SELECT 2"
        ),
        [
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql BEGIN ATOMIC SELECT 1; END",
            "SELECT 2"
        ]
    );
    assert_eq!(
        split_statements("/* a */ SELECT 1 /* b */ ;; -- c\n SELECT 2 -- d"),
        ["SELECT 1 /* b */", "SELECT 2 -- d"]
    );
    assert!(split_statements(" ; -- c").is_empty());

    // frontend/catalog.rs L135-L146: how much of the input the first
    // statement takes, up to where the next one starts.
    let sql = "SELECT 1;  SELECT 2;";
    let out = parse(sql);
    let consumed = match out.statements().nth(1) {
        Some(next) => usize::try_from(next.stmt_location()).unwrap(),
        None => sql.len(),
    };
    assert_eq!(&sql[consumed..], "SELECT 2;");
    // copy.rs L14: more than one statement.
    assert!(out.statements().len() > 1);
}
