//! The LR driver and the recognizer on hand-tokenized input (milestone M1).
//!
//! Tokens are replayed (`common::tokenize`), so that each test feeds the
//! driver an exact stream; `tokenize` checks every stream against the lexer.
//! Expected verdicts, messages and cursors come from PostgreSQL:
//! `tests/golden/pg18/parse.txt` and the depth measurements cited in
//! `tests/spec_depth.rs`. `tests/driver_vs_yacc.rs` compares the driver with
//! Bison's own C parser on many more streams.

mod common;

use common::{Event, Recorder, Replay, Rng, code, token, tokenize};
use pg_grammar_tables::Active;
use pg_grammar_tables::active::tok;
use pg_grammar_tables::{Grammar, TokenCode};
use pg_parser::driver::{self, Recognizer, Stacks, YYMAXDEPTH};
use pg_parser::errors::ERRCODE_SYNTAX_ERROR;
use pg_parser::{Parser, PgError, RawParseMode};

fn recognize(replay: &mut Replay) -> Result<(), PgError> {
    Parser::new().recognize(replay)
}

/// Rejected by the grammar itself, with PostgreSQL's message and cursor
/// (`tests/golden/pg18/parse.txt`).
#[test]
fn golden_syntax_errors() {
    let cases: &[(&str, &[&str], &str, i32)] = &[
        (
            "SELECT 1 U&'x' UESCAPE '!'",
            &["SELECT", "ICONST=1", "SCONST=U&'x' UESCAPE '!'"],
            "syntax error at or near \"U&'x' UESCAPE '!'\"",
            10,
        ),
        (
            "SELECT 1 'a'\n'b'",
            &["SELECT", "ICONST=1", "SCONST='a'\n'b'"],
            "syntax error at or near \"'a'\n'b'\"",
            10,
        ),
        (
            "SELECT a not between",
            &["SELECT", "IDENT=a", "NOT_LA=not", "BETWEEN"],
            "syntax error at end of input",
            21,
        ),
        (
            "CREATE ROLE r SYSID 2147483648",
            &["CREATE", "ROLE", "IDENT=r", "SYSID", "FCONST=2147483648"],
            "syntax error at or near \"2147483648\"",
            21,
        ),
        (
            "SELECT 1 FROM",
            &["SELECT", "ICONST=1", "FROM"],
            "syntax error at end of input",
            14,
        ),
        (
            "SELEC 1",
            &["IDENT=SELEC", "ICONST=1"],
            "syntax error at or near \"SELEC\"",
            1,
        ),
        (
            "SELECT 1 +",
            &["SELECT", "ICONST=1", "'+'"],
            "syntax error at end of input",
            11,
        ),
        // The cursor counts characters: é is two bytes.
        (
            "SELECT é FROM",
            &["SELECT", "IDENT=é", "FROM"],
            "syntax error at end of input",
            14,
        ),
    ];
    for &(sql, items, message, cursor) in cases {
        let err = recognize(&mut tokenize(sql, items)).expect_err(sql);
        assert_eq!(err.sqlstate, ERRCODE_SYNTAX_ERROR, "{sql}");
        assert_eq!(err.message, message, "{sql}");
        assert_eq!(err.cursor(sql), cursor, "{sql}");
    }
}

/// Accepted by PostgreSQL (`tests/golden/pg18/parse.txt`).
#[test]
fn golden_accepts() {
    let cases: &[(&str, &[&str])] = &[
        ("SELECT 2147483648", &["SELECT", "FCONST=2147483648"]),
        (
            "SELECT -2147483649",
            &["SELECT", "'-'", "FCONST=2147483649"],
        ),
        ("SELECT 0x100000000", &["SELECT", "FCONST=0x100000000"]),
        (
            "CREATE DATABASE d OID = 3000000000",
            &[
                "CREATE",
                "DATABASE",
                "IDENT=d",
                "IDENT=OID",
                "'='",
                "FCONST=3000000000",
            ],
        ),
        (
            "SELECT 1;;SELECT 2",
            &["SELECT", "ICONST=1", "';'", "';'", "SELECT", "ICONST=2"],
        ),
        ("", &[]),
        (";", &["';'"]),
        (
            " SELECT 1 ; SELECT 2 ",
            &["SELECT", "ICONST=1", "';'", "SELECT", "ICONST=2"],
        ),
        (
            "SELECT 1; /* c */ SELECT 2;",
            &["SELECT", "ICONST=1", "';'", "SELECT", "ICONST=2", "';'"],
        ),
        (
            "select x from t where a not like b",
            &[
                "SELECT",
                "IDENT=x",
                "FROM",
                "IDENT=t",
                "WHERE",
                "IDENT=a",
                "NOT_LA=not",
                "LIKE",
                "IDENT=b",
            ],
        ),
    ];
    for &(sql, items) in cases {
        assert_eq!(recognize(&mut tokenize(sql, items)), Ok(()), "{sql}");
    }
}

/// Errors and warnings that gram.y's actions raise cannot happen without
/// actions, so the recognizer accepts these (`tests/golden/pg18/parse.txt` has
/// PostgreSQL's errors for the first three, and a WARNING for the last).
#[test]
fn recognizer_accepts_what_only_actions_reject() {
    let cases: &[(&str, &[&str])] = &[
        (
            "(SELECT 1 ORDER BY 1) ORDER BY 2",
            &[
                "'('", "SELECT", "ICONST=1", "ORDER", "BY", "ICONST=1", "')'", "ORDER", "BY",
                "ICONST=2",
            ],
        ),
        (
            "SELECT 1 FROM t FETCH FIRST 1 ROW WITH TIES",
            &[
                "SELECT",
                "ICONST=1",
                "FROM",
                "IDENT=t",
                "FETCH",
                "FIRST_P=FIRST",
                "ICONST=1",
                "ROW",
                "WITH",
                "TIES",
            ],
        ),
        (
            "CREATE TEMP TABLE t (a int) PARTITION BY FOO (a)",
            &[
                "CREATE",
                "TEMP",
                "TABLE",
                "IDENT=t",
                "'('",
                "IDENT=a",
                "INT_P=int",
                "')'",
                "PARTITION",
                "BY",
                "IDENT=FOO",
                "'('",
                "IDENT=a",
                "')'",
            ],
        ),
        (
            "CREATE GLOBAL TEMP TABLE t (a int)",
            &[
                "CREATE",
                "GLOBAL",
                "TEMP",
                "TABLE",
                "IDENT=t",
                "'('",
                "IDENT=a",
                "INT_P=int",
                "')'",
            ],
        ),
    ];
    for &(sql, items) in cases {
        assert_eq!(recognize(&mut tokenize(sql, items)), Ok(()), "{sql}");
    }
}

fn parens(n: usize) -> Replay {
    let sql = format!("SELECT {}1{}", "(".repeat(n), ")".repeat(n));
    let mut items = vec!["SELECT"];
    items.extend(std::iter::repeat_n("'('", n));
    items.push("ICONST=1");
    items.extend(std::iter::repeat_n("')'", n));
    tokenize(&sql, &items)
}

fn nots(n: usize) -> Replay {
    let sql = format!("SELECT {}TRUE", "NOT ".repeat(n));
    let mut items = vec!["SELECT"];
    // NOT stays NOT unless BETWEEN, IN, LIKE, ILIKE or SIMILAR follows.
    items.extend(std::iter::repeat_n("NOT", n));
    items.push("TRUE_P=TRUE");
    tokenize(&sql, &items)
}

fn minuses(n: usize) -> Replay {
    let sql = format!("SELECT {}1", "- ".repeat(n));
    let mut items = vec!["SELECT"];
    items.extend(std::iter::repeat_n("'-'", n));
    items.push("ICONST=1");
    tokenize(&sql, &items)
}

fn assert_exhausted(mut replay: Replay, near: &str, cursor: i32) {
    let err = recognize(&mut replay).expect_err("memory exhausted");
    assert_eq!(err.sqlstate, ERRCODE_SYNTAX_ERROR);
    assert_eq!(
        err.message,
        format!("memory exhausted at or near \"{near}\"")
    );
    assert_eq!(err.cursor(&replay.source), cursor);
}

// The thresholds are Bison 3.8.2's (spike/probe/depth_bison382_noact.txt);
// the thresholds, the "at or near" text and the cursors are vanilla
// PostgreSQL's too (crates/pg-oracle/tests/depth.rs).

#[test]
fn parentheses_exhaust_at_9994() {
    assert_eq!(recognize(&mut parens(9_993)), Ok(()));
    assert_exhausted(parens(9_994), ")", 10_003);
    assert_exhausted(parens(9_995), ")", 10_004);
    assert_exhausted(parens(9_996), "1", 10_004);
    assert_exhausted(parens(10_000), "(", 10_004);
}

#[test]
fn not_exhausts_at_9996() {
    assert_eq!(recognize(&mut nots(9_995)), Ok(()));
    assert_exhausted(nots(9_996), "TRUE", 39_992);
    assert_exhausted(nots(10_000), "NOT", 39_992);
}

#[test]
fn minus_exhausts_at_9996() {
    assert_eq!(recognize(&mut minuses(9_995)), Ok(()));
    assert_exhausted(minuses(9_996), "1", 20_000);
    assert_exhausted(minuses(10_000), "-", 20_000);
}

/// The stack never grows past `YYMAXDEPTH` entries, so its memory is
/// bounded whatever the input.
#[test]
fn stacks_stay_within_yymaxdepth() {
    let mut stacks = Stacks::default();
    let mut replay = parens(20_000);
    let result =
        driver::parse::<Active, _, _>(&mut stacks, &mut replay, &mut Recognizer::default());
    assert!(result.is_err());
    assert_eq!(stacks.states.len(), YYMAXDEPTH);
    assert_eq!(stacks.values.len(), YYMAXDEPTH);
    assert_eq!(stacks.locs.len(), YYMAXDEPTH);
}

/// A statement that the first 64 entries hold leaves the vectors alone
/// (decision D85). A deeper one moves to them, with room for 128, and
/// they double from there, as yacc.c's do from its local arrays
/// (`YYSTACK_RELOCATE`). Code outside may leave the three of different
/// lengths, as their fields are public, and the next parse evens them.
#[test]
fn stacks_grow_by_doubling_from_the_first_entries() {
    let parse = |stacks: &mut Stacks, n: usize| {
        driver::parse::<Active, _, _>(stacks, &mut parens(n), &mut Recognizer::default())
    };
    let lengths = |stacks: &Stacks| (stacks.states.len(), stacks.values.len(), stacks.locs.len());
    let mut stacks = Stacks::default();
    assert!(parse(&mut stacks, 20).is_ok());
    assert_eq!(lengths(&stacks), (0, 0, 0));
    assert!(parse(&mut stacks, 100).is_ok());
    assert_eq!(lengths(&stacks), (128, 128, 128));
    assert!(parse(&mut stacks, 300).is_ok());
    assert_eq!(lengths(&stacks), (512, 512, 512));
    stacks.values.truncate(10);
    assert!(parse(&mut stacks, 300).is_ok());
    assert_eq!(lengths(&stacks), (512, 512, 512));
    stacks.locs.truncate(10);
    assert!(parse(&mut stacks, 300).is_ok());
    assert_eq!(lengths(&stacks), (512, 512, 512));
}

/// The driver asks for a token only in states that need one, so it never
/// reads past the token it fails at, and never asks again after end of
/// input.
#[test]
fn tokens_are_fetched_only_when_needed() {
    let mut replay = tokenize("SELECT 1", &["SELECT", "ICONST=1"]);
    assert_eq!(recognize(&mut replay), Ok(()));
    assert_eq!(replay.fetched, 3, "SELECT, ICONST, end of input");

    let mut replay = tokenize(
        "SELEC 1 2 3",
        &["IDENT=SELEC", "ICONST=1", "ICONST=2", "ICONST=3"],
    );
    assert!(recognize(&mut replay).is_err());
    assert_eq!(replay.fetched, 1);
}

/// A lexer error is returned as it is, when the driver asks for the token.
/// `SELECT 1 <error>`: everything up to the error is still parsed, and the
/// error wins over the syntax error the next token would cause.
#[test]
fn lexer_errors_pass_through_when_fetched() {
    let lex_error = PgError {
        sqlstate: ERRCODE_SYNTAX_ERROR,
        message: "unterminated quoted string at or near \"'abc\"".into(),
        detail: None,
        hint: None,
        position: Some(9),
        site: pg_lexer::site::scan_l::L742,
    };
    let mut replay = tokenize("SELEC 1", &["IDENT=SELEC", "ICONST=1"]);
    replay.source.push_str(" 'abc");
    replay.fail_at = Some((1, lex_error.clone()));
    // The syntax error at IDENT comes first: the bad token is never fetched.
    assert_eq!(
        recognize(&mut replay).map_err(|e| e.message),
        Err("syntax error at or near \"SELEC\"".to_owned())
    );

    let mut replay = tokenize("SELECT 1", &["SELECT", "ICONST=1"]);
    replay.source.push_str(" 'abc");
    replay.fail_at = Some((2, lex_error.clone()));
    assert_eq!(recognize(&mut replay), Err(lex_error));
    assert_eq!(replay.fetched, 3);
}

/// The calls a reducer sees (decision D18): `sink` right before each fetch,
/// `fetched` right after it and before anything else, then shifts and
/// reductions, with `@$` from YYLLOC_DEFAULT.
#[test]
fn reducer_sees_fetches_before_reductions() {
    let mut replay = tokenize("SELECT 1", &["SELECT", "ICONST=1"]);
    let mut recorder = Recorder::default();
    let result = driver::parse::<Active, _, _>(&mut Stacks::default(), &mut replay, &mut recorder);
    assert_eq!(result, Ok(()));
    let events = &recorder.events;
    let fetches: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::Fetched(c) => Some(*c),
            _ => None,
        })
        .collect();
    assert_eq!(fetches, [tok::SELECT, tok::ICONST, 0]);
    for (i, event) in events.iter().enumerate() {
        match event {
            Event::Sink => assert!(matches!(events.get(i + 1), Some(Event::Fetched(_)))),
            Event::Fetched(_) => assert_eq!(events[i - 1], Event::Sink),
            Event::Shift(c) => {
                // Only the latest fetched token can be shifted.
                let last_fetch = events[..i].iter().rev().find_map(|e| match e {
                    Event::Fetched(f) => Some(*f),
                    _ => None,
                });
                assert_eq!(last_fetch, Some(*c));
            }
            Event::Reduce(..) => {}
        }
    }
    // `Iconst: ICONST` (and the rules above it) reduce with @$ = 7, the
    // location of `1`; nothing reduces with a location past the input.
    let iconst = (2..=Active::YYNRULES)
        .find(|&r| Active::rule_signature(r) == "Iconst: ICONST")
        .expect("rule Iconst: ICONST");
    assert!(events.contains(&Event::Reduce(iconst, 7)));
    assert!(
        events
            .iter()
            .all(|e| !matches!(e, Event::Reduce(_, l) if *l > 8))
    );
    assert_eq!(
        events.last(),
        Some(&Event::Shift(0)),
        "end of input is shifted, then accepted"
    );
}

#[test]
fn mode_tokens_select_parse_toplevel_alternatives() {
    assert_eq!(RawParseMode::Default.mode_token(), None);
    let modes = [
        (RawParseMode::TypeName, tok::MODE_TYPE_NAME),
        (RawParseMode::PlpgsqlExpr, tok::MODE_PLPGSQL_EXPR),
        (RawParseMode::PlpgsqlAssign1, tok::MODE_PLPGSQL_ASSIGN1),
        (RawParseMode::PlpgsqlAssign2, tok::MODE_PLPGSQL_ASSIGN2),
        (RawParseMode::PlpgsqlAssign3, tok::MODE_PLPGSQL_ASSIGN3),
    ];
    for (mode, token) in modes {
        assert_eq!(mode.mode_token(), Some(token));
    }
    // parser.c injects the mode token at location 0, before the first real
    // token: a type name in RAW_PARSE_TYPE_NAME mode.
    let with_mode = |mode: RawParseMode, sql: &str, items: &[&str]| {
        let mut replay = tokenize(sql, items);
        replay
            .tokens
            .insert(0, token(mode.mode_token().unwrap(), 0, 0));
        replay
    };
    let mut type_name = with_mode(RawParseMode::TypeName, "int", &["INT_P=int"]);
    assert_eq!(recognize(&mut type_name), Ok(()));
    let mut expr = with_mode(
        RawParseMode::PlpgsqlExpr,
        "1 + 2",
        &["ICONST=1", "'+'", "ICONST=2"],
    );
    assert_eq!(recognize(&mut expr), Ok(()));
    // A statement is not a type name.
    let mut stmt = with_mode(RawParseMode::TypeName, "SELECT 1", &["SELECT", "ICONST=1"]);
    assert!(recognize(&mut stmt).is_err());
}

/// One `Parser` runs many statements; its stacks are cleared between them.
#[test]
fn a_parser_is_reusable() {
    let mut parser = Parser::new();
    for _ in 0..3 {
        assert!(parser.recognize(&mut parens(9_994)).is_err());
        let mut ok = tokenize("SELECT 1", &["SELECT", "ICONST=1"]);
        assert_eq!(parser.recognize(&mut ok), Ok(()));
    }
}

/// No token stream makes the driver panic, including codes no lexer
/// returns (256 `YYerror`, 257 `YYUNDEF`, codes above `YYMAXUTOK`) and spans
/// outside the source (AGENT.md rule 6).
#[test]
fn arbitrary_tokens_never_panic() {
    let named: Vec<TokenCode> = (0..=Active::YYMAXUTOK)
        .filter(|&c| Active::translate(c) != Active::YYUNDEF_KIND)
        .collect();
    let mut rng = Rng(0x5eed);
    let source = "SELECT é";
    for _ in 0..20_000 {
        let len = rng.below(40);
        let tokens = (0..len)
            .map(|_| {
                let code = match rng.below(10) {
                    0 => [1, 255, 256, 257, Active::YYMAXUTOK + 1, u16::MAX][rng.below(6)],
                    _ => named[rng.below(named.len())],
                };
                let start = [0, 1, 7, 8, 9, 10, u32::MAX][rng.below(7)];
                let end = [0, 1, 7, 8, 9, 10, u32::MAX][rng.below(7)];
                token(code, start, end)
            })
            .collect();
        let _ = recognize(&mut Replay::new(source, tokens));
    }
}

/// Every name `common::code` resolves is a real token, so the streams above
/// mean what they say.
#[test]
fn tokenizer_names_resolve() {
    assert_eq!(code("SELECT"), tok::SELECT);
    assert_eq!(code("'('"), TokenCode::from(b'('));
    assert_eq!(code("EOF"), 0);
}
