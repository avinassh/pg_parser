//! The splitter takes any bytes without panicking or looping (AGENT.md rule
//! 6). Scripts are glued from pieces that steer psql's lexers into their
//! corners: quotes, comments, variables, backslash commands, COPY data,
//! `\if` nesting, encodings, invalid UTF-8 and NUL bytes.

use pg_psql_split::{SplitOptions, split_bytes};

const PIECES: &[&[u8]] = &[
    b" ",
    b"\n",
    b"\r\n",
    b"\t",
    b";",
    b"\\;",
    b"\\:",
    b"\\",
    b"\\\\",
    b"'",
    b"''",
    b"\"",
    b"$$",
    b"$a$",
    b"$1",
    b"E'",
    b"e'\\'",
    b"U&'",
    b"U&\"",
    b"B'",
    b"X'",
    b"--",
    b"/*",
    b"*/",
    b"(",
    b")",
    b"[",
    b"]",
    b"{",
    b"}",
    b":",
    b"::",
    b":x",
    b":'x'",
    b":\"x\"",
    b":{?x}",
    b":{?",
    b"*",
    b"`",
    b"`echo",
    b"|",
    b"0x",
    b"1_0",
    b"1.e",
    b"1e+",
    b"..",
    b"=",
    b"<>",
    b"SELECT",
    b"COPY",
    b"copy",
    b"FROM",
    b"STDIN",
    b"stdin",
    b"TO",
    b"STDOUT",
    b"BINARY",
    b"BEGIN",
    b"ATOMIC",
    b"END",
    b"CASE",
    b"CREATE",
    b"OR",
    b"REPLACE",
    b"FUNCTION",
    b"PROCEDURE",
    b"SET",
    b"RESET",
    b"standard_conforming_strings",
    b"client_encoding",
    b"off",
    b"LATIN1",
    b"WIN1252",
    b"SJIS",
    b"\\.",
    b"\\.\n",
    b"\\if",
    b"\\elif",
    b"\\else",
    b"\\endif",
    b"true",
    b"false",
    b"\\set",
    b"\\unset",
    b"\\gset",
    b"\\g",
    b"\\gx",
    b"\\gexec",
    b"\\gdesc",
    b"\\copy",
    b"\\echo",
    b"\\qecho",
    b"\\warn",
    b"\\i",
    b"\\c",
    b"\\connect",
    b"\\encoding",
    b"\\bind",
    b"\\bind_named",
    b"\\parse",
    b"\\close_prepared",
    b"\\startpipeline",
    b"\\endpipeline",
    b"\\syncpipeline",
    b"\\sendpipeline",
    b"\\flushrequest",
    b"\\getresults",
    b"\\watch",
    b"\\d",
    b"\\r",
    b"\\p",
    b"\\w",
    b"\\o",
    b"\\q",
    b"\\quit",
    b"\\getenv",
    b"\\setenv",
    b"\\restrict",
    b"\\unrestrict",
    b"\\lo_import",
    b"\\lo_export",
    b"\\crosstabview",
    b"\\pset",
    b"ON_ERROR_STOP",
    b"AUTOCOMMIT",
    b"SINGLELINE",
    b"PGDMP",
    b"\xef\xbb\xbf",
    b"\x00",
    b"\xff",
    b"\xc3",
    b"\xa9",
    b"\xe2\x82",
    b"\x80",
    b"x",
    b"_",
    b"1",
];

/// xorshift64*: deterministic, so a failure names a reproducible case.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
}

#[test]
fn random_scripts_do_not_panic() {
    let cases: u64 = std::env::var("PSQL_SPLIT_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let opts = SplitOptions {
        variables: vec![
            ("x".into(), "it's".into()),
            ("ON_ERROR_STOP".into(), "on".into()),
        ],
        ..SplitOptions::default()
    };
    for case in 0..cases {
        let mut rng = Rng(case.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let len = 1 + rng.next() % 60;
        let mut script = Vec::new();
        for _ in 0..len {
            script.extend_from_slice(PIECES[(rng.next() % PIECES.len() as u64) as usize]);
            if rng.next() % 4 == 0 {
                script.push(b' ');
            }
        }
        let out = std::panic::catch_unwind(|| split_bytes(&script, &opts));
        assert!(
            out.is_ok(),
            "case {case} panicked on {:?}",
            String::from_utf8_lossy(&script)
        );
    }
}
