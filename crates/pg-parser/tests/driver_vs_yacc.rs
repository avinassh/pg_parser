//! The Rust driver against Bison's own C parser for gram.y (milestone M1).
//!
//! Bison 3.8.2 turns the vendored gram.y into C with its stock `yacc.c`
//! skeleton, with the actions removed and a hook on every reduction
//! (`tests/yacc/skeleton.c`). `tests/yacc/harness.c` feeds it token codes
//! and prints, for each stream: the verdict, the token the error was
//! reported at, how many tokens were fetched, and the count and a hash of all
//! reductions with their `@$`. The driver must report the same for the same
//! tokens. That covers the order of reductions, YYLLOC_DEFAULT, when tokens
//! are fetched (the `pact == NINF` states), and where the stack runs out.
//!
//! The streams: the nesting depths around the stack limit, sentences
//! derived at random from the grammar's rules, the same sentences with one
//! token dropped, added, replaced or swapped, prefixes of them, and random
//! token sequences.
//!
//! Needs Bison 3.8.2 and a C compiler (`cc`). Without them the test prints a
//! note and passes, unless `TURSO_PG_PARSER_REQUIRE_BISON` is set, as in CI.

mod common;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{Replay, Rng, Tracer};
use pg_grammar_tables::Active;
use pg_grammar_tables::active::tok;
use pg_grammar_tables::{Grammar, RuleId, SymbolKind, TokenCode};
use pg_parser::driver::{self, Stacks};

/// What one parse did, as the harness prints it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Outcome {
    /// 0 accept, 1 syntax error, 2 memory exhausted.
    verdict: u8,
    /// Index of the token the error was reported at; -1 on accept.
    error_token: i64,
    fetched: u64,
    reductions: u64,
    hash: u64,
}

#[test]
fn driver_matches_yacc_c() {
    let Some(dir) = build_c_parser() else {
        return;
    };
    let streams = streams();
    let input = dir.path.join("streams.bin");
    std::fs::write(&input, encode(&streams)).expect("write streams");
    let output = Command::new(dir.path.join("harness"))
        .arg(&input)
        .output()
        .expect("run harness");
    assert!(output.status.success(), "harness failed: {output:?}");
    let expected: Vec<Outcome> = String::from_utf8(output.stdout)
        .expect("harness output")
        .lines()
        .map(parse_outcome)
        .collect();
    assert_eq!(expected.len(), streams.len(), "one line per stream");

    let mut stacks = Stacks::default();
    let mut mismatches = Vec::new();
    let mut verdicts = [0usize; 3];
    let mut reductions = 0;
    for (i, (codes, c)) in streams.iter().zip(&expected).enumerate() {
        let rust = run_rust(&mut stacks, codes);
        verdicts[usize::from(c.verdict.min(2))] += 1;
        reductions += c.reductions;
        if rust != *c && mismatches.len() < 20 {
            mismatches.push(format!(
                "stream {i} ({} tokens): C {c:?}, Rust {rust:?}\n  codes {:?}",
                codes.len(),
                &codes[..codes.len().min(40)]
            ));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    let [accepted, syntax, exhausted] = verdicts;
    eprintln!(
        "compared {} streams with Bison's C parser: {accepted} accepted, {syntax} syntax \
         errors, {exhausted} exhausted; {reductions} reductions",
        streams.len()
    );
    // The generator must produce accepted sentences, or the comparison
    // proves little.
    assert!(
        accepted > streams.len() / 10,
        "only {accepted} of {} streams accepted",
        streams.len()
    );
}

fn run_rust(stacks: &mut Stacks, codes: &[TokenCode]) -> Outcome {
    let mut replay = Replay::codes(codes);
    let mut tracer = Tracer::default();
    let result = driver::parse::<Active, _, _>(stacks, &mut replay, &mut tracer);
    let (verdict, error_token) = match result {
        Ok(()) => (0, -1),
        Err(e) => {
            let verdict = if e.message.starts_with("syntax error") {
                1
            } else if e.message.starts_with("memory exhausted") {
                2
            } else {
                panic!("unexpected error {e}");
            };
            (verdict, e.position.map_or(-2, i64::from))
        }
    };
    Outcome {
        verdict,
        error_token,
        fetched: replay.fetched as u64,
        reductions: tracer.reductions,
        hash: tracer.hash,
    }
}

fn parse_outcome(line: &str) -> Outcome {
    let f: Vec<&str> = line.split(' ').collect();
    assert_eq!(f.len(), 5, "harness line {line:?}");
    Outcome {
        verdict: f[0].parse().expect("verdict"),
        error_token: f[1].parse().expect("error token"),
        fetched: f[2].parse().expect("fetched"),
        reductions: f[3].parse().expect("reductions"),
        hash: f[4].parse().expect("hash"),
    }
}

/// The harness's input format (see `tests/yacc/harness.c`).
fn encode(streams: &[Vec<TokenCode>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(streams.len() as u32).to_le_bytes());
    for codes in streams {
        out.extend_from_slice(&(codes.len() as u32).to_le_bytes());
        for &c in codes {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    out
}

fn streams() -> Vec<Vec<TokenCode>> {
    let g = GrammarData::new();
    let mut rng = Rng(0x00c0_ffee);
    let mut streams = Vec::new();

    // spike/probe/depth_bison382_noact.txt swept these depths.
    let (lp, rp, minus) = (u16::from(b'('), u16::from(b')'), u16::from(b'-'));
    for d in 9_985..=10_002 {
        let mut parens = vec![tok::SELECT];
        parens.extend(std::iter::repeat_n(lp, d));
        parens.push(tok::ICONST);
        parens.extend(std::iter::repeat_n(rp, d));
        streams.push(parens);
        let mut nots = vec![tok::SELECT];
        nots.extend(std::iter::repeat_n(tok::NOT, d));
        nots.push(tok::TRUE_P);
        streams.push(nots);
        let mut minuses = vec![tok::SELECT];
        minuses.extend(std::iter::repeat_n(minus, d));
        minuses.push(tok::ICONST);
        streams.push(minuses);
    }

    for _ in 0..1_500 {
        let budget = 10 + rng.below(150);
        let sentence = g.derive(&mut rng, budget);
        for _ in 0..4 {
            streams.push(g.mutate(&mut rng, &sentence));
        }
        streams.push(sentence);
    }

    for _ in 0..2_000 {
        let len = rng.below(30);
        streams.push((0..len).map(|_| g.random_terminal(&mut rng)).collect());
    }
    streams
}

/// The grammar's rules as symbol lists, read back from the generated tables.
struct GrammarData {
    /// Right-hand sides, indexed by rule (rules 0 and 1 are empty here).
    rhs: Vec<Vec<SymbolKind>>,
    /// Rules of each nonterminal, indexed by `kind - YYNTOKENS`.
    rules_of: Vec<Vec<RuleId>>,
    /// For each nonterminal, a rule of the lowest derivation height: always
    /// choosing these finishes a derivation.
    shortest: Vec<RuleId>,
    /// External code of each terminal kind that has one.
    code_of: Vec<Option<TokenCode>>,
    /// Every external code a lexer can return, except 256 (`YYerror`; see
    /// the driver's module docs).
    codes: Vec<TokenCode>,
    start: SymbolKind,
}

impl GrammarData {
    fn new() -> Self {
        let ntokens = Active::YYNTOKENS;
        let nsyms = ntokens + Active::YYNNTS;
        let kind_of = |name: &str| {
            (0..nsyms)
                .find(|&k| Active::symbol_name(k) == name)
                .unwrap_or_else(|| panic!("no symbol {name}"))
        };
        let mut rhs = vec![Vec::new(); usize::from(Active::YYNRULES) + 1];
        let mut rules_of = vec![Vec::new(); usize::from(Active::YYNNTS)];
        let names: std::collections::HashMap<&str, SymbolKind> =
            (0..nsyms).map(|k| (Active::symbol_name(k), k)).collect();
        for rule in 2..=Active::YYNRULES {
            let signature = Active::rule_signature(rule);
            let (lhs, right) = signature.split_once(": ").expect("signature");
            assert_eq!(names[lhs], Active::r1(rule), "{signature}");
            let symbols: Vec<SymbolKind> = if right == "%empty" {
                Vec::new()
            } else {
                right.split(' ').map(|n| names[n]).collect()
            };
            assert_eq!(symbols.len(), usize::from(Active::r2(rule)), "{signature}");
            rules_of[usize::from(Active::r1(rule) - ntokens)].push(rule);
            rhs[usize::from(rule)] = symbols;
        }

        // Derivation heights by fixpoint: a terminal is 0, a rule is one more
        // than its highest nonterminal.
        let mut height = vec![u32::MAX; usize::from(Active::YYNNTS)];
        let mut shortest = vec![0; usize::from(Active::YYNNTS)];
        let mut changed = true;
        while changed {
            changed = false;
            for rule in 2..=Active::YYNRULES {
                let h = rhs[usize::from(rule)]
                    .iter()
                    .filter(|&&s| s >= ntokens)
                    .map(|&s| height[usize::from(s - ntokens)])
                    .max()
                    .unwrap_or(0)
                    .saturating_add(1);
                let lhs = usize::from(Active::r1(rule) - ntokens);
                if h < height[lhs] {
                    height[lhs] = h;
                    shortest[lhs] = rule;
                    changed = true;
                }
            }
        }
        // Index 0 is `$accept`, whose only rule (1) is left out above.
        assert!(
            height[1..].iter().all(|&h| h < u32::MAX),
            "every nonterminal derives a sentence"
        );

        let mut code_of = vec![None; usize::from(ntokens)];
        let mut codes = Vec::new();
        for code in 0..=Active::YYMAXUTOK {
            let kind = Active::translate(code);
            if kind != Active::YYUNDEF_KIND && code != tok::YYerror {
                code_of[usize::from(kind)].get_or_insert(code);
                codes.push(code);
            }
        }
        GrammarData {
            rhs,
            rules_of,
            shortest,
            code_of,
            codes,
            start: kind_of("parse_toplevel"),
        }
    }

    /// A leftmost derivation from `parse_toplevel` that picks rules at random
    /// for `budget` expansions, then the shortest ones. Iterative, like
    /// everything that follows the input's shape (AGENT.md rule 5).
    fn derive(&self, rng: &mut Rng, budget: usize) -> Vec<TokenCode> {
        let ntokens = Active::YYNTOKENS;
        let mut out = Vec::new();
        let mut pending = vec![self.start];
        let mut expansions = 0;
        while let Some(symbol) = pending.pop() {
            if symbol < ntokens {
                out.push(self.code_of[usize::from(symbol)].expect("terminal with a code"));
                continue;
            }
            let nt = usize::from(symbol - ntokens);
            let rule = if expansions < budget {
                let rules = &self.rules_of[nt];
                rules[rng.below(rules.len())]
            } else {
                self.shortest[nt]
            };
            expansions += 1;
            pending.extend(self.rhs[usize::from(rule)].iter().rev());
        }
        out
    }

    fn random_terminal(&self, rng: &mut Rng) -> TokenCode {
        match rng.below(50) {
            // Codes that name nothing the grammar uses.
            0 => [1, 2, 255, tok::YYUNDEF, Active::YYMAXUTOK + 1][rng.below(5)],
            _ => self.codes[rng.below(self.codes.len())],
        }
    }

    /// One token dropped, added, replaced or swapped with its neighbour, or
    /// the sentence cut short.
    fn mutate(&self, rng: &mut Rng, sentence: &[TokenCode]) -> Vec<TokenCode> {
        let mut s = sentence.to_vec();
        let at = rng.below(s.len() + 1);
        match rng.below(5) {
            0 if at < s.len() => {
                s.remove(at);
            }
            1 => s.insert(at, self.random_terminal(rng)),
            2 if at < s.len() => s[at] = self.random_terminal(rng),
            3 if at + 1 < s.len() => s.swap(at, at + 1),
            _ => s.truncate(at),
        }
        s
    }
}

/// A temporary directory, removed when dropped.
struct TempDir {
    path: PathBuf,
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Generate the C parser and compile the harness, or say why not.
fn build_c_parser() -> Option<TempDir> {
    let required = std::env::var_os("TURSO_PG_PARSER_REQUIRE_BISON").is_some();
    let skip = |why: &str| {
        assert!(!required, "TURSO_PG_PARSER_REQUIRE_BISON is set, but {why}");
        eprintln!("note: skipping the comparison with Bison's C parser: {why}");
        None
    };
    let bison = Command::new("bison").arg("--version").output();
    match bison {
        Ok(out)
            if String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .is_some_and(|l| l.ends_with(" 3.8.2")) => {}
        Ok(_) => return skip("bison is not version 3.8.2"),
        Err(_) => return skip("bison is not installed"),
    }
    if Command::new("cc").arg("--version").output().is_err() {
        return skip("no C compiler (cc)");
    }

    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let yacc = manifest.join("tests/yacc");
    let gram_y = manifest.join(format!(
        "../../vendor/postgres/{}/src/backend/parser/gram.y",
        pg_grammar_tables::active::FEATURE
    ));
    let mut name = String::new();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let _ = write!(name, "turso-pg-parser-yacc-{}-{nanos}", std::process::id());
    let dir = TempDir {
        path: std::env::temp_dir().join(name),
    };
    std::fs::create_dir_all(&dir.path).expect("temp dir");

    let run = |cmd: &mut Command| {
        let out = cmd.output().expect("spawn");
        assert!(
            out.status.success(),
            "{cmd:?} failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(Command::new("bison")
        .args(["-Wno-deprecated", "--no-lines", "-S"])
        .arg(yacc.join("skeleton.c"))
        .arg("-o")
        .arg(dir.path.join("parser.c"))
        .arg(&gram_y));
    run(Command::new("cc")
        .args(["-O1", "-w", "-include"])
        .arg(yacc.join("stubs.h"))
        .arg("-I")
        .arg(&dir.path)
        .arg(yacc.join("harness.c"))
        .arg("-o")
        .arg(dir.path.join("harness")));
    Some(dir)
}
